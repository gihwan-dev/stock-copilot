# ADR 0244: 보유 종목 추적 손절선 조회 타임아웃·429 경합 방어 및 보유 표 그룹 병합·줄바꿈 보정

- 상태: 제안
- 날짜: 2026-12-08
- 결정한 사람: 브리프 보유 종목 표 추적 손절선 복원 과제 지시
- 관련 작업: `gihwan-dev/fix-holding-stops`, ADR 0211, ADR 0234
- 반영한 코드: `apps/desktop/src-tauri/src/ipc/instruments.rs`(`CachedBars`), `apps/desktop/src-tauri/src/ipc/instruments/holding_stops.rs`(`StopBudgets`, `lookup_bars`, `cooldown_policy`, `bars_within_budget`, `quotes_within_budget`, `load_holding_stops_with_budgets`), `apps/desktop/src/features/portfolio/model/portfolio.ts`(`holdingStopsPolling`, `useHoldingStops`), `apps/desktop/src/shared/ds/Table.tsx`(`Table.Body`, `PositionCell`), `apps/desktop/src/shared/ds/TableCells.tsx`(`TableSurface`)

## 맥락

1. 보유 종목이 여러 개이고 아침 브리핑 등 다른 캔들 호출과 겹쳐 `429 rate-limit-exceeded`가 발생할 때, `load_holding_stops`가 보유 종목별 400일치 수정 일봉을 직렬(`for ... await`)로 시간 예산 없이 호출해 프런트 IPC 고정 타임아웃(`10,000ms`)을 넘겼고, 그 결과 보유 종목 표의 모든 `추적 손절선` 행이 `"불러오지 못함"`으로 전멸했다.
2. 실패한 캔들 조회(429 한도 초과·미지원 종목)에 짧은 실패 쿨다운 캐시가 없어 재조회마다 느린 재시도 대기가 반복됐고, `useHoldingStops`도 `Result::err`나 `unavailable` 행이 남은 상태에서 자동 재조회하지 않아 초기 지연 뒤 화면이 스스로 복구되지 않았다.
3. 5열 보유 종목 표(`HoldingsCard`, `frame="positions"`)에서 `Table.Body`의 통화 그룹 헤더(`<th scope="rowgroup">`)가 `colSpan={4}`로 고정되어 5번째 `추적 손절선` 열 위의 배경과 구분선이 끊겼고, `PositionCell`에 줄바꿈 방지가 없어 `"불러오지 못함"` 같은 상태 문구가 좁은 열에서 음절 중간에 꺾였다.

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| `load_holding_stops`에서 시세 조회(`quotes_within_budget`, 3초), 체결 이력 조회(`settled_rows`), 수정 일봉 조회(`bars_within_budget`, 전체 6초·종목당 4초, 동시성 상한 `Semaphore(4)`)를 `tokio::join!`으로 병렬 수행한다. 완료된 종목은 즉시 `stop_bars` 30분 캐시에 기록해 예산 안에 끝난 종목만 `Ready`로 반환하고, 시간 초과 종목은 `JoinSet` 드롭으로 취소해 개별 `Unavailable`로 남긴다. 시세가 예산 안에 오지 않으면 저장가(`holding.current_price()`)로 폴백하고 `stored_price_at`을 함께 보낸다 | 전체 응답 시간을 프런트 10초 IPC 타임아웃보다 짧은 6초 안으로 묶어 부분 지연·429 구간에서도 완료된 종목 손절선을 즉시 보여 주고, 백그라운드 태스크 누수를 막는다 | 프런트 IPC 타임아웃 일괄 연장(다른 화면 지연 은폐), 무제한 동시 호출(429 폭주 악화), 부분 실패 시 전체 IPC 오류 반환(표 전멸 재발) |
| `CachedBars`를 `Ready { fetched, bars }`와 `Cooldown { failed_at }` 열거형으로 확장한다. 기존 성공 30분 캐시(`STOP_BARS_REUSE_SECONDS = 1_800`)는 유지하고, `RateLimited`·`RetryDelay::Known`·`NotFound`·`Unsupported`·`InvalidRequest`·`AccessDenied`·`InvalidResponse`·`MasterNotReady` 실패는 `state.clock.now()` 기준 `60초` 쿨다운(`STOP_BARS_FAILURE_COOLDOWN_SECONDS = 60`)을 기록해 만료 후 재시도한다. 힌트 없는 일시 `ServerError`/`Network` 등(`RetryDelay::Unknown`)은 쿨다운에 넣지 않고 다음 조회에서 바로 재시도한다 | 미지원 종목이나 429 구간에서 15초 자동 폴링이 불필요한 API 폭주를 일으키지 않게 하면서, 일시 서버 오류는 다음 조회에서 바로 복구되도록 기존 계약과 테스트(`repeated_loads_reuse_recent_daily_bars_instead_of_fetching_every_holding_again`)를 보존한다 | 모든 오류에 일괄 60초 쿨다운(일시 오류 즉시 재시도 계약 파손), 실패 캐시 미도입(미지원 종목마다 매 폴링 API 소모) |
| `useHoldingStops`에 `holdingStopsPolling` 기반 `refetchInterval`(`15_000ms`)을 연결한다. 응답이 `err`이거나 `unavailable` 행이 하나라도 남아 있으면 15초 간격으로 재조회하고, 모든 행이 `ready` 또는 `no-entry`로 확정되거나 비어 있으면 폴링을 중지한다. `screenKeys.holdingStops`는 `queryKeys.portfolio` 접두를 공유하므로 기존 `retry` 무효화 경로가 손절선 쿼리도 함께 갱신한다 | 초기 429·부분 타임아웃 이후 사용자 조작 없이 손절선이 자동으로 채워지고, 확정 뒤에는 불필요한 배경 폴링을 남기지 않는다 | 짧은 간격(2초) 상시 폴링(429 유발), 수동 새로고침 버튼 추가(단순함 원칙 P-1 위배) |
| `Table.Body`가 `FrameContext`를 읽어 `frame === "positions"`일 때 그룹 헤더 `colSpan`을 `5`, 그 외 4열 표에서는 `4`로 렌더한다. `PositionCell`을 `NOWRAP_FILES` 지정 파일인 `Table.tsx`로 옮겨 `<td>`에 `whitespace-nowrap`을 적용한다 | 5열 보유 표의 원화·달러 그룹 헤더가 `추적 손절선` 열까지 끊김 없이 덮이고, 4열 자산배분 표(`frame="embedded"`)의 `colSpan={4}`도 그대로 유지된다. 보호된 ESLint 허용 목록을 넓히지 않고도 `PositionCell`의 상태·수치 문구 음절 꺾임을 막는다 | `ds-overflow.mjs` 허용 목록에 `TableCells.tsx` 추가(불필요한 보호 규칙 확장), `Table.Body`에 숫자 `colSpan` prop 노출(원시 숫자 prop 금지 규칙 충돌) |

## 검증

- `apps/desktop/src-tauri/src/ipc/instruments/holding_stops/tests.rs`: 기존 테스트 전량 불변 통과(`xtask test-diff` 위반 0건) 및 `resilience` 모듈 4건(부분 타임아웃 시 완료 종목 `Ready` 유지, 시세 타임아웃 시 저장가 폴백, 동시성 상한 4 제한 병렬 실행, 429·미지원 실패 60초 쿨다운 재사용 및 61초 만료 후 재조회 복구) 검증.
- `apps/desktop/src/features/portfolio/model/portfolio.test.ts`: `holdingStopsPolling`의 로딩·오류·부분 `unavailable`·확정(`ready`/`no-entry`)·빈 목록 분기 검증.
- `apps/desktop/tests/holdings-stop-column.test.mjs`: 혼합 원화·달러 보유 표 그룹 헤더 `colSpan === 5`, 4열 embedded 표 그룹 헤더 `colSpan === 4`, `PositionCell`의 `whitespace-nowrap` 적용 검증.
- `ds-style`, `ds-catalog`, `u09-portfolio`, `holdings-table`, `screen-dashboard-fill`, `screen-window-fill`, `screen-number-width`, `ds23-layout-scroll` 통과.

## 남은 한계

- 매입가가 유효하지 않은(`no-entry`) 종목은 수정 일봉 조회 대상에서 제외한다.
- 미지원 종목이 보유 목록에 남아 있으면 프런트 15초 폴링이 유지되지만, 백엔드 60초 실패 쿨다운과 30분 성공 캐시 덕분에 실제 외부 캔들 호출은 분당 최대 1회로 억제된다.
