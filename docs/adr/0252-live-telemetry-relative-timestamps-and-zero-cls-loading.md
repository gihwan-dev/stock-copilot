# ADR 0252: 백엔드 실시간 텔레메트리·기준 시각 DTO 확장 및 디자인 시스템 무변위(Zero-CLS) 기반

- 상태: 제안
- 날짜: 2026-12-09
- 결정한 사람: 항목 163 (1단계 묶음 A+B — 실시간 수신 상태·KST 상대 시각·무변위 카드 로딩 기반)
- 관련 작업: `gihwan-dev/feat-live-telemetry-ux`, 항목 163, ADR 0234, ADR 0242, ADR 0251
- 반영한 코드: `apps/desktop/src-tauri/src/toss_stream.rs`, `apps/desktop/src-tauri/src/ipc.rs`, `apps/desktop/src-tauri/src/ipc/live_telemetry.rs`, `apps/desktop/src-tauri/src/ipc/live_telemetry/tests.rs`, `apps/desktop/src-tauri/src/ipc/data_status.rs`, `apps/desktop/src-tauri/src/ipc/portfolio.rs`, `apps/desktop/src-tauri/src/ipc/instruments.rs`, `apps/desktop/src-tauri/src/ipc/instruments/holding_stops.rs`, `apps/desktop/src-tauri/src/ipc/signals.rs`, `apps/desktop/src-tauri/src/ipc/scorecard.rs`, `apps/desktop/src-tauri/src/ipc/rule_scorecard.rs`, `apps/desktop/src-tauri/src/ipc/important_disclosures.rs`, `apps/desktop/src-tauri/src/ipc/weekly_review.rs`, `apps/desktop/src-tauri/src/ipc/self_check.rs`, `apps/desktop/src-tauri/src/ipc/self_check/board.rs`, `apps/desktop/src-tauri/src/ipc/dashboard_research.rs`, `apps/desktop/src-tauri/src/main.rs`, `apps/desktop/src-tauri/ipc/responses/get_portfolio.json`, `apps/desktop/src-tauri/ipc/responses/get_allocation.json`, `apps/desktop/src-tauri/ipc/responses/get_instruments.json`, `apps/desktop/src/shared/lib/messages.ts`, `apps/desktop/src/shared/lib/reference-time.ts`, `apps/desktop/src/shared/lib/format.ts`, `apps/desktop/src/shared/lib/query-keys.ts`, `apps/desktop/src/shared/lib/index.ts`, `apps/desktop/src/shared/ds/Numbers.tsx`, `apps/desktop/src/shared/ds/Card.tsx`, `apps/desktop/src/shared/ds/CardSurface.tsx`, `apps/desktop/src/shared/ds/Popover.tsx`, `apps/desktop/src/shared/ds/Page.tsx`, `apps/desktop/src/shared/ds/LiveTelemetryPrimitives.test.tsx`, `apps/desktop/src/shared/ipc/live-telemetry.ts`, `apps/desktop/src/shared/ipc/live-telemetry.test.ts`, `apps/desktop/src/shared/ipc/data-status-call.ts`, `apps/desktop/src/shared/ipc/screen-sources.ts`, `apps/desktop/src/shared/ipc/portfolio-views.ts`, `apps/desktop/src/shared/ipc/estimate-views.ts`, `apps/desktop/src/shared/ipc/disclosure-views.ts`, `apps/desktop/src/shared/ipc/rule-views.ts`, `apps/desktop/src/shared/ipc/weekly-review-views.ts`, `apps/desktop/src/shared/ipc/portfolio-schema.ts`, `apps/desktop/src/shared/ipc/holding-stops-schema.ts`, `apps/desktop/src/shared/ipc/instrument-news-schema.ts`, `apps/desktop/src/shared/ipc/instruments-schema.ts`, `apps/desktop/src/shared/ipc/signal-actions-schema.ts`, `apps/desktop/src/shared/ipc/signals-schema.ts`, `apps/desktop/src/shared/ipc/scorecard-schema.ts`, `apps/desktop/src/shared/ipc/rule-scorecard-schema.ts`, `apps/desktop/src/shared/ipc/disclosures-schema.ts`, `apps/desktop/src/shared/ipc/weekly-review-schema.ts`, `apps/desktop/src/shared/ipc/status-schema.ts`, `apps/desktop/src/shared/ipc/dashboard-research.ts`, `apps/desktop/src/shared/ipc/index.ts`

## 맥락

앱이 실시간 웹소켓·정기 동기화·백그라운드 AI 분석을 수행하는 동안 사용자가 "지금 데이터가 최신인지", "어느 채널이 살아 있는지", "어떤 카드가 갱신 중인지"를 화면에서 한눈에 파악하기 어려웠다.

1. **실시간 수신 상태 스냅숏 부재**: `TossStreamRuntime`, `ScheduleIpcState`, `SelfCheckBoard`, `DashboardReader`, `EstimateActivity`에 흩어진 런타임 상태를 외부 네트워크 호출 없이 한 번에 조회할 경량 텔레메트리 스냅숏이 없었다.
2. **프레임별 기준 시각·진행률 누락**: 자산배분·추적 손절선·시세 레일·신호·성적표·중요 공시·주간 점검·리서치 재무 보충 진행률이 응답 DTO에 선택적 타임스탬프와 진행률로 전달되지 않았다.
3. **오늘/어제 구분과 무변위(Zero-CLS) UI 기반 부재**: 절대 시각만 표시되어 전일 종가·과거 시점을 오늘 자료와 구분하기 어려웠고, 카드 갱신 중 헤더 높이가 흔들리거나 글로벌 상태 팝오버를 툴바에 꽂을 슬롯이 없었다.

## 결정

| 결정 | 근거 | 버린 대안 |
| --- | --- | --- |
| 새 Tauri 명령을 늘리지 않고 기존 `get_data_status`의 `DataStatusScope`에 `Telemetry` 변형을 추가해 `UiDataStatusView.telemetry`로 `UiLiveTelemetry`(기준 시각 `server_now`, `market_link`, `kr_market`/`us_market`, `last_checked_at`, `active_tasks`, 6개 고정 채널)를 반환한다. `LiveTelemetryClock`은 `main.rs`에서 주입해 `lib.rs` 기동 순서(U-03)를 건드리지 않는다 | IPC 명령 70개 계약(`commands.txt`·`COMMAND_POLICIES`)과 기존 `get_data_status` 스냅숏 테스트를 100% 보존하면서 외부 네트워크 호출 0회·1ms 이내 인메모리 스냅숏을 제공한다 | 신규 `#[tauri::command]` 추가(70개 정책 표 및 보호 테스트 연쇄 변경 필요) |
| 각 화면 DTO의 신규 타임스탬프(`observed_at`, `recorded_at`, `checked_at`, `quoted_at`, `as_of`, `evaluated_at`)와 리서치 재무 보충 진행률(`UiResearchProgress`)을 모두 `#[serde(default, skip_serializing_if = "Option::is_none")]`으로 추가한다. `ResearchSection`은 `wire::ResearchSection` 직렬화 경계에서 `Deferred` 행 기준 진행률을 파생한다 | 기존 단위 테스트(`xtask test-diff origin/master` = 0)와 `signals`/`scorecard`/`data_status`/`holding_stops` 스냅숏 계약을 깨지 않고 모든 프레임에 기준 시각과 진행률을 공급한다 | `ResearchSection` 구조체 필드 직접 추가(기존 `swr_tests.rs` 구조체 리터럴 컴파일 깨짐), 별도 캐시 필드 중복 저장(불일치 위험) |
| `shared/lib/reference-time.ts`에 `referenceTimestampScope`/`useReferenceTimestamp`를 두고, `shared/lib/format.ts`에 순수 정수 그레고리력(`daysFromCivil`/`civilFromDays`) 기반 KST `formatRelativeTimestamp`를 구현한다. `TimestampText`는 기준 시각이 없으면 기존 절대 포맷을 유지하고, 기준 시각이 있을 때 `오늘 HH:mm`·`어제 HH:mm`·`MM월 DD일 HH:mm`을 `tabular-nums whitespace-nowrap`으로 출력하며 `freshness="market"`의 과거 시점만 `bg-alert-soft text-alert`로 강조한다 | `Date.now()`/`Intl` 없이 결정론적 KST 상대 시각을 계산하며, 보호 경로(`shared/platform/index.ts`·`theme.css`)와 기존 스토리·스냅숏 회귀를 전혀 깨지 않는다 | 브라우저 시계 훅 추가(`shared/platform/index.ts` export 고정 테스트 위반), `Intl.DateTimeFormat` 의존(로캘·런타임 비결정성) |
| `Card` 헤더에 허용된 `min-h-toolbar-height`와 `activity?: { phase: "idle" \| "fetching"; label: UiText }` 인라인 배지(`role="status"` `aria-live="polite"`)를 추가하고, `Popover`를 `<ScrollArea direction="both">`로 감싸며, `Page`에 선택적 `headerOverlay` 슬롯을 추가해 `PageHeader` 안에서 `./Popover`를 직접 렌더링한다 | `theme.css`·`shared/ds/index.ts` 보호 파일을 건드리지 않고 카드 갱신 중 수직 CLS 0px와 작은 창(`960x640`) 팝오버 스크롤 안전성을 보장한다 | `theme.css` 키프레임 추가(`agent-writable.txt` 보호 경로 및 `ds-generation.test.mjs` 원문 단언 충돌), `shared/ds/index.ts` 심볼 추가 |

## 검증

- `apps/desktop/src-tauri/src/ipc/live_telemetry/tests.rs`: `StreamConnected`·`StreamReconnecting`·`Polling`·`MarketClosed`·`Disconnected`, 미국 DST·캐시 캘린더 우선, 6개 채널 전송 방식·건강도·시각, `active_tasks`, `get_data_status(Telemetry)`, `ResearchSection` `progress` 직렬화 유무를 검증한다.
- `apps/desktop/src/shared/ds/LiveTelemetryPrimitives.test.tsx`: `TimestampText` KST 자정 경계·UTC(`Z`)/오프셋 변환·오늘/어제/같은 해 과거/다른 해/미래·`freshness="record"`·`display="absolute"`·기준 시각 없음 폴백, `Card` `activity` 슬롯(`idle`/`fetching`)과 `Page` `headerOverlay` 팝오버를 검증한다.
- `apps/desktop/src/shared/ipc/live-telemetry.test.ts`: `settleLiveTelemetry` 정상/거부 케이스와 신규 선택적 타임스탬프·`progress` 파싱을 검증한다.
- `xtask test-diff origin/master`, `arch-check`, `source-check`, `capability-check`, `disable-check`, `raw-types`, `sql-check`, `clippy --workspace --all-targets -- -D warnings`, `generated-files/check.mjs`, `sync-protected.mjs --check`, `tsc`, `eslint --max-warnings 0`, `knip`, `vitest`, `ds-*.test.mjs` 전수 통과를 확인한다.

## 남은 한계

- `theme.css`가 보호 파일이므로 1단계 카드 갱신 인디케이터는 정적 `refresh-cw` 아이콘과 `bg-primary-soft text-primary` 배지로 표시한다. 회전 애니메이션 키프레임은 보호 파일 검토 단계에서 `theme.css`와 `ds-generation.test.mjs`를 함께 갱신해 승격할 수 있다.
- 2단계 화면 연결(글로벌 상태 캡슐·팝오버 UI, 각 대시보드 카드의 `activity` 및 `TimestampText` 연결)은 후속 묶음에서 본 1단계 계약을 소비한다.
