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

### 1. 우선주 제외를 도메인 정책·저장소·재생 문맥·MCP·IPC까지 실구현하고 스팩은 화면에서 제거한다

- `crates/domain/src/exclusions.rs`에 `NonCommonShareExclusion` (`Include` | `Exclude`, 기본 `Include`)을 `Exclusions`에 추가한다. `ExcludedSecurityType`은 ADR 0039 결정대로 토스 `securityType` 9종만 유지하고 변형을 늘리지 않는다.
- `PolicySecurityFacts`는 `MasterInstrumentFacts::policy_security_facts()`에서 `MasterInstrumentRow.common_share`를 함께 싣는다. `Policy::check_buy`·`Policy::check_current`·`signal_decision`은 `NonCommonShareExclusion::Exclude`가 켜져 있을 때 `CommonShare::Other`를 `PolicyViolation::ExcludedNonCommonShare`(`NoSignalReason::Excluded`)로 차단하고, 보통주 여부 사실이 비어 있으면(`None`) `PolicyViolation::UnknownSecurityType`으로 보수적 차단(fail-closed)한다.
- `HistoricalClassifications`와 `store-sqlite/src/signals/context_codec.rs`는 `NonCommonShareExclusion`과 `common_share` 사실을 선택적 태그로 직렬화·역직렬화해 신호 감사·재생과 기존 DB 하위 호환을 함께 보장한다. `SettingsStore`도 `context_codec`의 `investor_profile` 코덱을 그대로 재사용해 `schema_version = 1` 하위 호환을 유지한다.
- MCP `get_profile` 응답(`crates/mcp-server/src/catalog/estimates.rs`)에도 `non_common_shares` (`"excluded"` | `"included"`)를 포함해 AI가 투자 성향의 우선주 제외 여부를 정확히 읽을 수 있게 한다.
- 스팩(`spac`)은 토스 OpenAPI 종목 마스터에 구분 필드가 없으므로 종목명 추정 같은 억지 판정을 두지 않는다. 기존 IPC 호환과 고정 테스트를 위해 와이어 열거형 `UiExcludableType::Spac`의 거부는 유지하되, `ProfileEditor` 체크박스 목록에서 스팩을 제거하고 제외 유형 영역을 DS `<Section>`으로 묶는다.
- 설정 요약(`ipc/settings.rs`)의 제외 유형 개수는 화면 그룹 기준으로 세어 ETF(`Etf`+`ForeignEtf`)를 1개로 집계한다.
- 투자 성향 저장 시 종목 주의 비중(`instrument_warning`)은 기존 저장값을 유지하고(기본 10%), 사용자가 종목 비중 상한을 그보다 낮추면 상한에 맞춰 내려 불필요한 `InvalidProfile` 거부를 막는다.

### 2. 주문 카드 만료 시간(5분·10분)과 시간당 주문 상한(기본 10건·3건·5건)을 단일 위험 설정 트랜잭션으로 연결한다

- `RiskSettings`에 `proposal_lifetime: ProposalLifetime`(기본 600초 = 10분)과 `hourly_order_limit: HourlyOrderLimit`(기본 10건)을 함께 둔다. `SettingsStore`는 `schema_version = 1`을 유지하면서 `risk_settings` 페이로드 끝에 선택적 초 값·상한 값을 기록·복원해 기존 DB와 하위 호환을 유지하고, `write_risk` 단일 SQLite 트랜잭션 안에서 `settings`와 `order_rate_limit` 표를 원자적으로 동기화한다.
- `ChangeRiskSettings`는 `hourly_order_limit` 완화(예: 3건 → 5건, 3건 → 10건)를 위험 완화로 판정해 네이티브 확인(`ORD-6`/`SEC-12`)을 요구하고, `ChangeRiskSettings::with_audit`로 확인·변경 감사 로그(`AuditLog`)와 `DomainEvent::SettingsChanged` 발행을 일관되게 처리한다. (기존 `ports_a02.rs`의 `RiskChange` 전체 매치 고정 테스트를 보존하기 위해 확인 종류는 `RiskChange::EnableOrders`를 재사용한다.)
- `DraftProposal::with_lifetime`과 `signal_flow.rs`(`ProductSignalPipeline::draft`, `OrderContexts::redraft`), `ipc/settings.rs`(`card_expiry_minutes`)가 저장된 `proposal_lifetime`을 읽도록 연결하며, `signal_flow.rs`는 `risk_settings()` 읽기 오류를 기본값으로 삼키지 않고 중단·전파한다.
- `15분`·`30분`은 ADR 0037이 정한 `ProposalLifetime` 상한(600초 = 10분, "기본보다 오래 유효하게 하지 않는 보수적 상한")을 넘으므로 코어는 계속 `UnsupportedOrderSetting`으로 거부하고, `OrderSettingsEditor`는 일반 상태에서 `5분`·`10분`만 노출한다(기존 픽스처 테스트가 저장된 `15`를 주입할 때만 현재 값을 선택지에 유지한다).
- 시간당 주문 횟수 상한은 `off`를 정준 기본값(`시간당 10건 (기본)`)으로 삼아 `OrderSettingsEditor`에 중복 없이 `["off", "3", "5"]` 3개 선택지만 노출한다(`ten`이 외부에서 들어오면 `10건`으로 호환 처리하되 읽을 때는 `off`로 정규화해 가짜 변경·무한 저장 루프를 없앤다). 라벨은 `"시간당 주문 횟수 상한"`으로 정정하고 `apps/desktop/tests/e09-risk-settings.test.mjs`도 함께 갱신한다.

### 3. 중요 공시 카드 비-HTTPS 링크 강등 (`SEC-10` 유지)

- `apps/desktop/src/shared/ipc/disclosures-schema.ts`에 `instruments-schema.ts`의 `newsLinkSchema`와 같은 `disclosureLinkSchema`를 도입한다. `https://` 주소만 `ExternalUrl`로 통과시키고, `http://`·`javascript:`·`data:`·빈 문자열·잘못된 URL 등 비-`https` 주소는 `undefined`로 강등한다.
- 카드 `id`는 유효한 `https` 주소가 없을 때 원본 URL과 배열 순번을 포함한 `${symbol}|${recorded_at}|${title}|${rawUrl}|${index}`로 결정적 생성해 같은 종목·시각·제목의 강등 카드가 겹쳐도 React `key` 충돌을 막는다.
- `ImportantDisclosureCards.tsx`는 `url === undefined`일 때 외부 열기 버튼을 그리지 않고 공시 카드 본문(등급·종목·시각·제목)만 단일 헤더 구조로 안전하게 렌더링한다.

### 4. U-30 측정 문서 지표 정정

- `docs/measurements/U-30-app-nap.md`에 Apple Silicon에서 `ri_pkg_idle_wkups`가 항상 0인 실측 메모를 추가하고 결과 표 열 제목을 `분당 인터럽트 깨움 중앙값`으로 정정한다.

## 버린 대안

- **스팩을 종목명 문자열("스팩", "기업인수목적")로 추정 판정**: 원천 데이터 없는 휴리스틱 오판 위험이 있어 배제했다.
- **`ProposalLifetime` 상한을 30분(1800초)으로 완화**: ADR 0037의 보수적 상한과 기존 도메인 고정 테스트(`601초 -> OutOfRange`)에 어긋나 배제했다.
- **`order_rate_limit`을 `SettingsStore` 바깥 별도 포트(`OrderRateLimitWriter`)로 분리 저장**: 위험 설정 저장과 2단계 쓰기가 되어 부분 실패·감사 누락·완화 확인 우회가 생기므로 `RiskSettings` 단일 모델과 단일 SQLite 트랜잭션으로 통합했다.
- **새 SQLite 마이그레이션으로 별도 설정 표 추가**: 보호된 `schema.snapshot.sql` 변경과 병렬 PR 충돌을 유발하며, 기존 `settings` 페이로드 하위 호환 확장과 `order_rate_limit` 표로 충분하므로 배제했다.
- **비-HTTPS 공시 URL을 `http://` 그대로 열기 허용**: `SEC-10`("외부 링크는 코어가 `https`만 연다") 위반이므로 배제했다.
