# ADR 0237: 위험 편집 화면 선택지 완결 및 비-HTTPS 공시 링크 강등

- 상태: 확정
- 날짜: 2026-12-08
- 관련 작업: O-14, E-09, O-22, N-21, U-30

## 배경

1. `O-14/E-09` 위험 편집 화면(`ProfileEditor`, `OrderSettingsEditor`)과 IPC(`ipc/risk_editor.rs`) 사이에 불일치가 있었다.
   - 화면은 제외 유형으로 `ETF·ETN·우선주·스팩·리츠`, 주문 카드 만료 시간으로 `5·10·15·30분`, 주문 횟수 상한으로 `두지 않음·3·5·10번`을 노출했지만, 코어는 우선주·스팩을 `UnsupportedExclusion`으로, `10분`·`off` 밖의 모든 주문 설정을 `UnsupportedOrderSetting`으로 거부했다.
   - 반면 도메인·저장소에는 이미 보통주 여부(`MasterInstrumentRow.common_share`, 토스 OpenAPI `isCommonShare`), 초안 유효 시간(`ProposalLifetime`, 1~600초, ADR 0037), 롤링 1시간 주문 상한(`HourlyOrderLimit`, 1~30건, `order_rate_limit` 표, ORD-6/O-22)이 갖춰져 있었다.
2. PR #51 독립 리뷰에서 `disclosures-schema.ts`가 `externalUrlSchema`(`https://` 필수)로 공시 URL을 검증해 KIND 등에서 `http://` 링크가 한 건만 섞여도 중요 공시 카드 전체 응답이 파싱 실패로 무너지는 문제가 이월됐다.
3. Apple Silicon 실측(`d87dc74ba`)에서 `ri_pkg_idle_wkups`가 항상 0으로 기록돼 `docs/measurements/U-30-app-nap.md`의 비교 지표를 인터럽트 깨움 중앙값으로 정정해야 했다.

## 결정

### 1. 우선주 제외를 도메인 정책·저장소·IPC까지 실구현하고 스팩은 화면에서 제거한다

- `crates/domain/src/exclusions.rs`에 `NonCommonShareExclusion` (`Include` | `Exclude`, 기본 `Include`)을 `Exclusions`에 추가한다. `ExcludedSecurityType`은 ADR 0039 결정대로 토스 `securityType` 9종만 유지하고 변형을 늘리지 않는다.
- `PolicySecurityFacts`는 `MasterInstrumentFacts::policy_security_facts()`에서 `MasterInstrumentRow.common_share`를 함께 싣고, `Policy::check_buy`·`Policy::check_current`·`signal_decision`은 `NonCommonShareExclusion::Exclude`가 켜져 있을 때 `CommonShare::Other`를 `PolicyViolation::ExcludedNonCommonShare`(`NoSignalReason::Excluded`)로 차단한다.
- `SettingsStore`는 `settings` 표 `schema_version = 1`을 유지하면서 `investor_profile` 페이로드 끝에 선택적 `"exclude_non_common"` 태그를 붙여 기존 DB와 하위 호환으로 왕복 저장한다.
- 스팩(`spac`)은 토스 OpenAPI 종목 마스터에 구분 필드가 없으므로 종목명 추정 같은 억지 판정을 두지 않는다. 기존 IPC 호환과 고정 테스트를 위해 와이어 열거형 `UiExcludableType::Spac`의 거부는 유지하되, `ProfileEditor` 체크박스 목록에서 스팩을 제거한다.
- 투자 성향 저장 시 종목 주의 비중(`instrument_warning`)은 기존 저장값을 유지하고(기본 10%), 사용자가 종목 비중 상한을 그보다 낮추면 상한에 맞춰 내려 불필요한 `InvalidProfile` 거부를 막는다.

### 2. 주문 카드 만료 시간(5분·10분)과 시간당 주문 상한(3·5·10건·기본 10건)을 실동작으로 연결한다

- `RiskSettings`에 `proposal_lifetime: ProposalLifetime`(기본 600초 = 10분)을 추가한다. `SettingsStore`는 `schema_version = 1`을 유지하면서 `risk_settings` 페이로드 끝에 선택적 초 값을 기록·복원해 기존 DB와 하위 호환을 유지한다.
- `DraftProposal::with_lifetime`과 `signal_flow.rs`(`ProductSignalPipeline::draft`, `OrderContexts::redraft`), `ipc/settings.rs`(`card_expiry_minutes`)가 저장된 `proposal_lifetime`을 읽도록 연결한다.
- `15분`·`30분`은 ADR 0037이 정한 `ProposalLifetime` 상한(600초 = 10분, "기본보다 오래 유효하게 하지 않는 보수적 상한")을 넘으므로 코어는 계속 `UnsupportedOrderSetting`으로 거부하고, `OrderSettingsEditor`는 일반 상태에서 `5분`·`10분`만 노출한다(보호된 픽스처 테스트 `e09-risk-settings.test.mjs`가 저장된 `15`를 주입할 때만 현재 값을 선택지에 유지한다).
- 시간당 주문 횟수 상한은 `store_sqlite::store_hourly_limit`과 `OrderRateRepository::hourly_limit`을 `get_risk_settings`·`save_order_settings`에 연결한다. `3`·`5`·`10`은 `HourlyOrderLimit`으로 저장되어 `approval-command`의 `CheckOrderRateLimit`이 즉시 강제한다. `off`는 ORD-6 규칙상 무제한이 아니라 "별도 축소 상한 없음(기본 코드 상한 시간당 10건)"으로 취급하며, SEC-12 확인 창이 거부·불가일 때는 `order_rate_limit`을 쓰지 않는다.
- 보호 테스트 `e09-risk-settings.test.mjs`가 `"하루 주문 횟수 상한"` 라벨로 선택 상자를 찾으므로 라벨은 유지하고, 각 선택지 문구(`기본 상한 (시간당 10건)`, `시간당 3건/5건/10건`)와 도움말(`hint`)로 실제 제한이 최근 1시간 기준임을 명시한다.

### 3. 중요 공시 카드 비-HTTPS 링크 강등 (`SEC-10` 유지)

- `apps/desktop/src/shared/ipc/disclosures-schema.ts`에 `instruments-schema.ts`의 `newsLinkSchema`와 같은 `disclosureLinkSchema`를 도입한다. `https://` 주소만 `ExternalUrl`로 통과시키고, `http://`·`javascript:` 등 비-`https` 주소는 `undefined`로 강등한다.
- 카드 `id`는 유효한 `https` 주소가 없을 때 `${symbol}|${recorded_at}|${title}`로 결정적 생성한다.
- `ImportantDisclosureCards.tsx`는 `url === undefined`일 때 외부 열기 버튼을 그리지 않고 공시 카드 본문(등급·종목·시각·제목)만 안전하게 렌더링한다.

### 4. U-30 측정 문서 지표 정정

- `docs/measurements/U-30-app-nap.md`에 Apple Silicon에서 `ri_pkg_idle_wkups`가 항상 0인 실측 메모를 추가하고 결과 표 열 제목을 `분당 인터럽트 깨움 중앙값`으로 정정한다.

## 버린 대안

- **스팩을 종목명 문자열("스팩", "기업인수목적")로 추정 판정**: 원천 데이터 없는 휴리스틱 오판 위험이 있어 배제했다.
- **`ProposalLifetime` 상한을 30분(1800초)으로 완화**: ADR 0037의 보수적 상한과 기존 도메인 고정 테스트(`601초 -> OutOfRange`)에 어긋나 배제했다.
- **새 SQLite 마이그레이션으로 별도 설정 표 추가**: 보호된 `schema.snapshot.sql` 변경과 병렬 PR 충돌을 유발하며, 기존 `settings` 페이로드 하위 호환 확장과 `order_rate_limit` 표로 충분하므로 배제했다.
- **비-HTTPS 공시 URL을 `http://` 그대로 열기 허용**: `SEC-10`("외부 링크는 코어가 `https`만 연다") 위반이므로 배제했다.
