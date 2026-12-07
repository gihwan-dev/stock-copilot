# ADR 0238: 동기화 개장일 달력 실배선(U-08)과 일별 평가 스냅샷 빠진 날 백필 연결(J-11)

- 상태: 제안
- 날짜: 2026-12-08
- 결정한 사람: 항목 84 PR-4a 구현 과제 지시
- 관련 작업: `gihwan-dev/gap-pr4a`, `U-08`, `J-11`, ADR 0112, ADR 0127
- 반영한 코드: `crates/scheduler/src/exchange_calendar.rs`(`ExchangeMarketCalendar`, `MarketDayStatus`, `market_calendar_at`, `market_day_status`, `valuation_day_status`), `apps/desktop/src-tauri/src/platform/scheduling.rs`(`start_background`, `register_stored_jobs`, `app_market_calendar`), `apps/desktop/src-tauri/src/performance_book.rs`(`MAX_BACKFILL_LOOKBACK_DAYS`, `BackfillOutcome`, `BackfillError`, `missing_days_for_account`, `PerformanceBook::backfill_day`, `FeedHistory::invalidate_day`), `apps/desktop/src-tauri/src/platform/scheduled_ports.rs`(`AppStoredJobs`의 `DailyValuationPort`)

## 맥락

1. `apps/desktop/src-tauri/src/platform/scheduling.rs`가 `PortfolioSyncJob`, `TransactionsSyncJob`, `SchedulerOptions.calendars` 세 곳 모두에 `NoMarketCalendar`를 넣고 있어 휴장일·주말·야간에도 장중 동기화와 시장 기준 시각 계산이 실제 개장 여부 없이 돌아갔다(`U-08`).
2. `apps/desktop/src-tauri/src/platform/scheduled_ports.rs`의 `DailyValuationPort`가 `missing_days`를 빈 목록 고정 스텁, `recompute_day`를 `JobError::PortUnavailable("valuation-backfill")` 고정 스텁으로 두고 있어 앱이 꺼져 있었거나 누락된 과거 평가일이 채워지지 않았다(`J-11`).

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| `crates/scheduler/src/exchange_calendar.rs`에 `application::Clock`과 `domain::Timestamp::in_exchange_zone`·`domain::MarketCalendar`를 쓰는 `ExchangeMarketCalendar`를 두고 `platform/scheduling.rs`의 `NoMarketCalendar` 자리를 대체한다 | `MarketCalendarSource::calendar`가 동기 인터페이스이고 스케줄러 초기화·틱·`trading_status_now`에서 네트워크 없이 즉시 답해야 한다. `domain::Timestamp::in_exchange_zone`의 미국 서머타임(EDT/EST) 규칙을 그대로 재사용해 중복 계산을 피한다 | 스케줄러 안에서 토스 HTTP 달력을 동기 블로킹 호출(틱 지연·오프라인 장애), `domain`에 공휴일 표를 넣어 도메인 커버리지·원시 타입 경계를 넓힘 |
| 한국(KRX, 09:00~15:30 KST)은 주말·양력 고정 공휴일·대체공휴일(삼일절·어린이날·광복절·개천절·한글날·성탄절)·근로자의 날·연말 휴장일(12월 마지막 평일)·2025~2028년 음력/선거 휴장일 표를 판정하고, 미국(NYSE/NASDAQ, 09:30~16:00 ET, EDT/EST 자동 반영)은 주말·신정(NYSE Rule 7.2)·MLK·대통령의 날·성금요일(그레고리력 부활절 계산)·메모리얼·준틴스·독립기념일·노동절·추수감사절·성탄절 및 토·일 관측 규칙을 판정한다 | 주말·정규 공휴일·서머타임 전환 경계에서 결정적으로 장 상태를 가른다. 두 시장의 개장 여부는 `valuation_day_status`로 평가 대상일 판정과도 단일 기준으로 공유한다 | 주말만 제외(공휴일에 불필요 동기화·허위 누락일 발생) |
| `missing_days_for_account`는 `오늘(KST)`과 미래를 항상 제외하고(`end_date = today - 1일`), 계좌의 첫 정산 거래일·첫 저장 스냅샷 날짜·첫 성공 보유 동기화 날짜 중 가장 이른 날을 기준 시작일로 삼되 최대 `MAX_BACKFILL_LOOKBACK_DAYS`(365일, `PerformanceSpan::OneYear` 일치)로 상한을 둔다. 활동 이력이 전혀 없는 계좌는 빈 목록을 돌려준다 | 계좌 개시 전 무한 과거를 채우거나 오늘 장 마감 전 날짜를 과거 백필로 잡지 않는다 | 고정 기간(예: 최근 30일) 무조건 백필(신규 계좌에 허위 과거 스냅샷 생성) |
| `PerformanceBook::backfill_day`는 `date >= today`를 거부하고, 해당 KST 일자 창에 같은 `settlement_date` 스냅샷이 이미 있으면 재계산 없이 `AlreadyRecorded`로 끝낸다. 재계산은 기존 `ComputePerformance::recompute_day`를 거쳐 `ValuationRepository::append`로 `daily_valuation_snapshots`에 기록하며 `ValuationSnapshotTaken` 이벤트를 발행한다 | `recompute_day` 재호출이나 시계 전진 뒤 재실행에도 중복 행을 쓰지 않아 멱등성을 보장하고, 기존 `TakeValuationSnapshot`·`record_day_from_closes`와 같은 저장소·이벤트 계약을 공유한다 | `daily_valuation_days`에 실패 행을 영구 기록(append-only 트리거가 후속 성공 기록을 막음) |
| 시세·환율 등 필수 입력이 없으면 `PerformanceRunError`를 그대로 오류로 올리고 스냅샷을 쓰지 않는다(거짓 0원 스냅샷 금지). 실패·지연된 날짜는 `FeedHistory::invalidate_day`로 해당 일자 일봉·환율 캐시를 비워 다음 실행에서 다시 조회한다. 브로커 달력이 양 시장 휴장(`NoValuedDays`)을 확인한 경우만 스냅샷 없이 건너뛴다 | 오류를 숨기지 않고(`RV-15`), 시세가 뒤늦게 확정됐을 때 낡은 빈 캐시에 갇혀 영구 실패하는 문제를 막는다 | 시세 누락 때 0원 스냅샷 저장, 실패한 일자 캐시 유지 |

## 검증

- `crates/scheduler/src/exchange_calendar_tests.rs`: 주말, 한국 고정·대체·음력·연말 공휴일, 미국 고정·관측·부동·성금요일 공휴일, 봄·가을 미국 서머타임(EST/EDT) 전환 경계, 개장 직전·장중·마감 직후, `PortfolioSyncJob`·`TransactionsSyncJob`·`Scheduler` 연동을 검증한다.
- `apps/desktop/src-tauri/src/platform/scheduling/tests.rs`: `Ports`가 등록된 앱에서 `app_market_calendar`가 실제 개장일 달력을 연결하는지 검증한다.
- `apps/desktop/src-tauri/src/performance_book/tests.rs`: 이력 없는 계좌·오늘 전용 계좌·주말 제외·365일 상한 경계를 검증한다.
- `apps/desktop/src-tauri/tests/valuation_backfill.rs`: 실제 SQLite(`SqliteRepositories`·`SqlitePortfolioStore`)와 `DailyValuationJob`·`register_stored_jobs`로 주말 동기화 건너뜀, 다일 순차 백필, 채워진 날 제외, 시계 전진 뒤 재실행 멱등성, 시세/환율 누락 시 거짓 스냅샷 미저장 및 복구 후 재시도, 오늘·미래 날짜 거부를 검증한다.

## 남은 한계

- `ExchangeMarketCalendar`의 한국 음력·선거 공휴일 표는 2025~2028년을 고정 수록하며, 임시 공휴일이나 반일장(조기 폐장)은 반영하지 않는다. 2029년 이후 한국 음력 휴장일은 후속 갱신 또는 브로커 달력 캐시 결합이 필요하다.
- `missing_days_for_account`는 `MAX_BACKFILL_LOOKBACK_DAYS`(365일)보다 오래된 구간은 자동 백필하지 않는다.
