# ADR 0249: 새 종목 후보 정량 비교표 OpenDART 전기 동시 캐시·대상 정제·지연 TTL 단축 및 표 헤더·줄바꿈 UI 개선

- 상태: 제안
- 날짜: 2026-12-08
- 결정한 사람: 항목 155 구현 과제 지시
- 관련 작업: `gihwan-dev/fix-candidate-table`, 항목 155, ADR 0234, ADR 0244, ADR 0248
- 반영한 코드: `crates/adapters/sources/src/dart_fundamentals.rs`(`WireDartFinancialRow.frmtrm_amount`, 연간 전기 재무 인메모리 캐시), `crates/adapters/sources/tests/dart_prior_cache.rs`, `apps/desktop/src-tauri/src/ipc/dashboard_research/deterministic.rs`(`is_kr_stock`, `select_comparison_targets` 후보 우선, `gather_target` 일봉 병렬화, `COMPARISON_BUDGET` 140초), `apps/desktop/src-tauri/src/ipc/dashboard_research.rs`(`has_deferred_comparison_rows`, `DEFERRED_READY_TTL_SECONDS` 60초), `apps/desktop/src-tauri/src/ipc/dashboard_research/throughput_tests.rs`, `apps/desktop/src/shared/ds/Table.tsx`(`z-sticky`, 위젯 표 비고정 헤더, 우측 셀 `whitespace-nowrap`, `wrap="nowrap"`, 밀집 행 `py-space-1`), `apps/desktop/src/shared/ds/TableCells.tsx`, `apps/desktop/src/features/research/ui/DeterministicPanels.tsx`, `apps/desktop/src/features/research/ui/DeterministicPanels.test.tsx`, `apps/desktop/src/features/research/ui/DashboardResearch.tsx`, `apps/desktop/src/features/research/messages.ts`

## 맥락

1. OpenDART `fnlttSinglAcntAll.json` 응답은 당기(`thstrm_amount`)와 전기(`frmtrm_amount`)를 이미 함께 내려주지만, `DartFundamentalsClient`가 당기만 파싱해 `read_pair`가 `year`와 `year - 1`을 별도 HTTP 요청으로 2회 호출하며 종목당 5~10초의 속도 제한 대기를 낭비했다.
2. `select_comparison_targets`가 ETF·ETN(`security_type != "STOCK"`)과 미국 종목(`KnownMarket::Us`)까지 포함해 OpenDART 헛조회를 일으키고 표 상단을 `"보유 중 / 데이터 없음 / 공시된 연간 재무가 없어요"` 행으로 채웠으며, 보유 종목을 먼저 조회해 정작 `새 후보`가 `COMPARISON_BUDGET`(100초) 밖으로 밀려 `Deferred`로 잘렸다. 게다가 `Deferred` 행이 남아 있어도 `Ready` 캐시 TTL이 6시간(21,600초)으로 고정되어 나머지 종목이 자동으로 채워지지 못했다.
3. UI에서는 `Table.Head`가 `z-auto`와 `outline-focus outline-surface`(4면 2px 외곽선)를 써서 스크롤 시 본문 첫 행의 글자·버튼 테두리가 헤더와 겹치거나 위쪽이 잘려 보였고, 우측 정렬 셀에 `whitespace-nowrap`이 없으며 좁은 `종합점수` 열에 긴 `"데이터 없음"` 문자열을 넣어 `"데이터 없 / 음"`으로 꺾였다. 또한 `ComparisonTable`의 `검토 상태`가 `status-sentence`(`overflow-wrap: anywhere`) 영향으로 `"…채워 / 요"`처럼 한 음절 줄바꿈이 생기고 `RowHeader`가 3줄로 늘어졌다.

## 결정

| 결정 | 근거 | 버린 대안 |
| --- | --- | --- |
| `DartFundamentalsClient`가 연간(`Annual`) 응답의 `frmtrm_amount`를 함께 파싱해 `domain::extract_annual_financials` 핵심 계정이 모두 채워진 전기 재무제표를 `tokio::sync::Mutex<BTreeMap<(Symbol, CalendarDate, DartReportCode, DartStatementScope), Vec<FinancialStatement>>>`에 보관하고, `fetch_statements_with_scope`·`statements` 조회 시 캐시 적중이면 0ms로 즉시 반환한다. 전기 핵심 계정이 비어 있으면 기존 HTTP 조회로 폴백한다 | `registry.rs`의 5초 `min_interval` 계약과 기존 테스트를 전혀 깨지 않으면서 종목당 OpenDART 호출 횟수와 대기 시간을 절반으로 줄이고, OFS 폴백 기업도 전기 CFS 헛조회를 건너뛴다 | `registry.rs` 5초 `min_interval` 축소(계약·`sources_contract` 테스트 위반), `std::sync::Mutex` 사용(`clippy::disallowed_types` 위반), 핵심 계정 검증 없이 불완전한 전기 캐시 반환 |
| `select_comparison_targets`는 `KnownMarket::Kr`이면서 `security_type.code() == "STOCK"`인 국내 상장 주식(보통주·우선주)만 대상으로 삼고 `QuantPositionRole::Candidate`를 `Held`보다 앞에 둔다. `gather_target`은 `read_annual_fundamentals`의 첫 폴링이 비동기 대기(`Poll::Pending`)에 들어갈 때만 `tokio::join!`으로 토스 일봉 시세를 병렬 조회하고, `COMPARISON_BUDGET`을 `140초`로 넓힌다(`gather_within` 시그니처·동작 유지) | ETF·해외 종목 헛조회와 의미 없는 미산출 행을 제거하고, `새 후보`가 예산을 먼저 쓰도록 보장하며, OpenDART 대기 시간과 일봉 조회 시간을 겹치면서도 DART 미설정·캐시 `NoData` 시 불필요한 브로커 호출을 내지 않는다 | 조건 없는 `tokio::join!`(DART 미설정 시에도 브로커 일봉을 불필요하게 호출하고 기존 스크립트 테스트를 깨뜨림), 보유 종목 우선 조회 유지 |
| `dashboard_research.rs`의 `fresh`와 `already_discovered_today`는 `comparison_rows`에 `UiComparisonData::Deferred` 행이 1개 이상 있으면 `Ready` TTL을 `60초`로 단축하고, `DashboardResearch.tsx`의 `refetchInterval`도 `deferred` 행이 남아 있을 때 `60초`로 줄인다 | 이미 앞 회차에서 읽은 종목은 `RememberedFundamentals` 캐시에 남아 있으므로 60초 뒤 자동 재갱신에서 미완성 `Deferred` 종목만 빠르게 마저 채워 표 전체가 완성된다 | `Deferred` 포함 결과를 6시간 캐시·당일 발굴 완료로 고착, 사용자가 수동 새로고침을 누르게 강제 |
| `Table.tsx`의 `Head`는 카드 자체 세로 스크롤(`widget === undefined`)에서만 `sticky top-border-hairline z-sticky bg-surface-sunken`을 적용하고 4면 `outline-focus outline-surface`를 제거했으며, 위젯 내부 가로 스크롤 표에서는 비고정 `bg-surface-sunken` 헤더를 쓴다. 우측 정렬 셀에 `whitespace-nowrap`, 밀집(`dense`) 셀·행 헤더에 `py-space-1`, 시작 정렬 셀·행 헤더에 `wrap="nowrap"` 옵션을 추가한다 | 보호 파일 `apps/desktop/eslint/ds-classes.mjs`의 허용 유틸리티 계약을 지키면서 `z-sticky`(10)로 헤더 겹침을 없애고, 2px 외곽선으로 첫 행이 가려지던 문제와 좁은 숫자 열 꺾임을 제거한다 | 보호 파일 `ds-classes.mjs`·`theme.css`를 수정해 `top-0`·`break-keep` 추가, `Badge`·`Button` 자체에 `whitespace-nowrap` 강제(`ds23-layout-scroll` 계약 위반) |
| `ComparisonTable`은 미산출 행(`MissingCells`)의 5개 점수 열을 모두 `—`(`researchText.scoreEmpty`, `ink-muted`)로 맞추고 `검토 상태` 열에 `데이터 없음` 중립 배지와 간결한 사유(`다음 갱신 때 자동으로 채워요` 등)를 `wrap="nowrap"` 한 줄로 배치하며, `RowHeader`도 `[배지] 종목명 종목코드 [종목 상세]` 한 줄(`wrap="nowrap"`)로 정리한다 | 점수 열의 `"데이터 없 / 음"` 꺾임과 `검토 상태`의 `"…채워 / 요"` 한 음절 줄바꿈을 없애고, 기존 `r17-r20-deterministic-ux` 테스트(`데이터 없음` 텍스트)와 완전히 호환되며, 좁은 창에서는 `ScrollArea(horizontal)`로 잘림 없이 읽을 수 있다 | `종합점수` 열에 `"데이터 없음"` 유지, `status-sentence`만 둔 채 좁은 열에서 음절 절단 방치 |

## 검증

- `crates/adapters/sources/tests/dart_prior_cache.rs` 및 `dart_fundamentals.rs`·`sources_contract.rs`: 단일 연간 CFS/OFS 응답에서 전기 `frmtrm_amount`가 0ms·0회 추가 HTTP로 캐시되고, 전기 핵심 계정 누락 시 기존 HTTP 조회로 폴백하며, 5초 속도 제한 계약이 유지됨을 검증한다.
- `apps/desktop/src-tauri/src/ipc/dashboard_research/throughput_tests.rs` 및 `layer_tests.rs`·`deadline_tests.rs`·`reason_tests.rs`: ETF·미국 종목 제외, 국내 보통주·우선주 유지, `새 후보` 우선 순서, `Deferred` 행 존재 시 60초 TTL 단축 및 완결 시 6시간 TTL 유지를 검증한다.
- `apps/desktop/src/features/research/ui/DeterministicPanels.test.tsx`, `apps/desktop/tests/r17-r20-deterministic-ux.test.mjs`, `research-reasons.test.mjs`, `holdings-table.test.mjs`, `ds-review.test.mjs`, `ds23-layout-scroll.test.mjs`, `screen-dashboard-fill.test.mjs`: 점수 열 대시(`—`), `검토 상태` 단일 줄 배치, `RowHeader` 한 줄 정렬, 고정 헤더와 위젯 표 스크롤을 검증한다.
- RV-19 UI 검수: `screen-window-fill.test.mjs`(`960×640` 최소 창 및 와이드 창, 라이트/다크 테마 전 경로), `ds-contrast.test.mjs`(WCAG 대비), `ds-components-contract.test.mjs`·`ds-components-interaction.test.mjs`(393 스토리·키보드 조작), `ds19-overflow.test.mjs`(넘침 정책), `u25-ux6-terms.test.mjs`(UX-6 금지어 0건)에서 P0·P1 지적 0건을 확인한다.

## 남은 한계

- `top-0`과 `break-keep` 유틸리티가 보호 파일 `apps/desktop/eslint/ds-classes.mjs`의 허용 목록에 없어, 카드 자체 세로 스크롤 표의 고정 헤더는 허용 토큰 `top-border-hairline` + `z-sticky` 조합을 유지하고 위젯 내부 가로 스크롤 표에서는 비고정 헤더 + `wrap="nowrap"` 셀로 겹침과 음절 줄바꿈을 방지했다. 추후 보호 파일 변경을 포함한 디자인 시스템 개편 시 `top-0`·`break-keep` 토큰 추가를 별도 ADR로 검토할 수 있다.
