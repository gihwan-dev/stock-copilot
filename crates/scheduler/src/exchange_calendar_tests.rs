use crate::fixture_tests::{RecordingJob, code_config, date, kst, runtime, span_secs};
use crate::{
    DisabledAiJobQueue, ExchangeMarketCalendar, JobRegistry, KstTimeOfDay, MarketCalendarSource,
    MarketDayStatus, MissedPolicy, PortfolioSyncJob, PortfolioSyncPort, ScheduleRule, ScheduledJob,
    ScheduledJobId, Scheduler, SchedulerOptions, StartupPolicy, SyncDemand, TransactionSyncPort,
    TransactionSyncTally, TransactionsSyncJob, market_calendar_at, market_day_status,
    trading_status_now, valuation_day_status,
};
use domain::{KnownMarket, MarketState, MarketTradingStatus, TimeSpan, Timestamp};
use std::sync::Arc;
use testkit_ports::SteppedClock;
use tokio::sync::RwLock;

#[test]
fn weekends_are_closed_for_both_markets() {
    let weekends: [(i32, u8, u8); 4] = [(2026, 3, 7), (2026, 3, 8), (2026, 11, 7), (2026, 11, 8)];
    for (year, month, day) in weekends {
        let weekend = date(year, month, day);
        assert_eq!(
            market_day_status(KnownMarket::Kr, weekend),
            MarketDayStatus::Closed
        );
        assert_eq!(
            market_day_status(KnownMarket::Us, weekend),
            MarketDayStatus::Closed
        );
        assert_eq!(valuation_day_status(weekend), MarketDayStatus::Closed);
    }
    let weekday = date(2026, 11, 25);
    assert_eq!(
        market_day_status(KnownMarket::Kr, weekday),
        MarketDayStatus::Open
    );
    assert_eq!(
        market_day_status(KnownMarket::Us, weekday),
        MarketDayStatus::Open
    );
    assert_eq!(valuation_day_status(weekday), MarketDayStatus::Open);
}

#[test]
fn korean_fixed_substitute_lunar_and_year_end_holidays_are_closed() {
    let closed_days: [(i32, u8, u8); 22] = [
        (2026, 1, 1),
        (2026, 2, 16),
        (2026, 2, 17),
        (2026, 2, 18),
        (2026, 3, 2),
        (2026, 5, 1),
        (2026, 5, 5),
        (2026, 5, 25),
        (2026, 6, 3),
        (2026, 8, 17),
        (2026, 9, 24),
        (2026, 9, 25),
        (2026, 10, 5),
        (2026, 10, 9),
        (2026, 12, 25),
        (2026, 12, 31),
        (2027, 2, 8),
        (2027, 2, 9),
        (2027, 5, 13),
        (2027, 9, 15),
        (2027, 12, 31),
        (2028, 12, 29),
    ];
    for (year, month, day) in closed_days {
        let holiday = date(year, month, day);
        assert_eq!(
            market_day_status(KnownMarket::Kr, holiday),
            MarketDayStatus::Closed,
            "KRX 공휴일: {year}-{month:02}-{day:02}"
        );
    }
    assert_eq!(
        market_day_status(KnownMarket::Kr, date(2026, 3, 3)),
        MarketDayStatus::Open
    );
    assert_eq!(
        market_day_status(KnownMarket::Kr, date(2026, 12, 30)),
        MarketDayStatus::Open
    );
    assert_eq!(
        valuation_day_status(date(2026, 9, 24)),
        MarketDayStatus::Open
    );
    assert_eq!(
        valuation_day_status(date(2026, 1, 1)),
        MarketDayStatus::Closed
    );
    assert_eq!(
        valuation_day_status(date(2026, 12, 25)),
        MarketDayStatus::Closed
    );
}

#[test]
fn us_fixed_observed_floating_and_good_friday_holidays_are_closed() {
    let closed_days: [(i32, u8, u8); 14] = [
        (2025, 4, 18),
        (2026, 1, 1),
        (2026, 1, 19),
        (2026, 2, 16),
        (2026, 4, 3),
        (2026, 5, 25),
        (2026, 6, 19),
        (2026, 7, 3),
        (2026, 9, 7),
        (2026, 11, 26),
        (2026, 12, 25),
        (2027, 3, 26),
        (2027, 7, 5),
        (2028, 4, 14),
    ];
    for (year, month, day) in closed_days {
        let holiday = date(year, month, day);
        assert_eq!(
            market_day_status(KnownMarket::Us, holiday),
            MarketDayStatus::Closed,
            "US 공휴일: {year}-{month:02}-{day:02}"
        );
    }
    assert_eq!(
        market_day_status(KnownMarket::Us, date(2026, 7, 2)),
        MarketDayStatus::Open
    );
    assert_eq!(
        market_day_status(KnownMarket::Us, date(2026, 11, 27)),
        MarketDayStatus::Open
    );
    assert_eq!(
        market_day_status(KnownMarket::Us, date(2027, 12, 31)),
        MarketDayStatus::Open
    );
}

#[test]
fn kr_regular_session_boundaries_switch_exactly_at_open_and_close() {
    let open = kst(2026, 11, 25, 9, 0);
    let close = kst(2026, 11, 25, 15, 30);
    let before_open = open.checked_sub(span_secs(1)).expect("개장 직전");
    let before_close = close.checked_sub(span_secs(1)).expect("마감 직전");
    let mid = kst(2026, 11, 25, 12, 15);
    let calendar = market_calendar_at(KnownMarket::Kr, mid).expect("국내 달력");
    assert_eq!(calendar.previous_business_day().date(), date(2026, 11, 24));
    assert_eq!(calendar.today().date(), date(2026, 11, 25));
    assert_eq!(calendar.next_business_day().date(), date(2026, 11, 26));
    assert_eq!(calendar.state_at(before_open), MarketState::Closed);
    assert_eq!(calendar.state_at(open), MarketState::RegularMarket);
    assert_eq!(calendar.state_at(mid), MarketState::RegularMarket);
    assert_eq!(calendar.state_at(before_close), MarketState::RegularMarket);
    assert_eq!(calendar.state_at(close), MarketState::Closed);
}

#[test]
fn us_dst_spring_forward_shifts_kst_session_hours() {
    let before_open = kst(2026, 3, 6, 23, 30);
    let before_close = kst(2026, 3, 7, 6, 0);
    let standard_friday = market_calendar_at(KnownMarket::Us, before_open).expect("EST 금요일");
    assert_eq!(
        standard_friday.state_at(before_open.checked_sub(span_secs(1)).expect("직전")),
        MarketState::Closed
    );
    assert_eq!(
        standard_friday.state_at(before_open),
        MarketState::RegularMarket
    );
    assert_eq!(
        standard_friday.state_at(before_close.checked_sub(span_secs(1)).expect("마감 직전")),
        MarketState::RegularMarket
    );
    assert_eq!(standard_friday.state_at(before_close), MarketState::Closed);

    let after_open = kst(2026, 3, 9, 22, 30);
    let after_close = kst(2026, 3, 10, 5, 0);
    let daylight_monday = market_calendar_at(KnownMarket::Us, after_open).expect("EDT 월요일");
    assert_eq!(
        daylight_monday.state_at(after_open.checked_sub(span_secs(1)).expect("직전")),
        MarketState::Closed
    );
    assert_eq!(
        daylight_monday.state_at(after_open),
        MarketState::RegularMarket
    );
    assert_eq!(
        daylight_monday.state_at(after_close.checked_sub(span_secs(1)).expect("마감 직전")),
        MarketState::RegularMarket
    );
    assert_eq!(daylight_monday.state_at(after_close), MarketState::Closed);
}

#[test]
fn us_dst_fall_back_shifts_kst_session_hours() {
    let before_open = kst(2026, 10, 30, 22, 30);
    let before_close = kst(2026, 10, 31, 5, 0);
    let daylight_friday = market_calendar_at(KnownMarket::Us, before_open).expect("EDT 금요일");
    assert_eq!(
        daylight_friday.state_at(before_open),
        MarketState::RegularMarket
    );
    assert_eq!(daylight_friday.state_at(before_close), MarketState::Closed);

    let after_open = kst(2026, 11, 2, 23, 30);
    let after_close = kst(2026, 11, 3, 6, 0);
    let standard_monday = market_calendar_at(KnownMarket::Us, after_open).expect("EST 월요일");
    assert_eq!(
        standard_monday.state_at(kst(2026, 11, 2, 22, 30)),
        MarketState::Closed
    );
    assert_eq!(
        standard_monday.state_at(after_open),
        MarketState::RegularMarket
    );
    assert_eq!(
        standard_monday.state_at(after_close.checked_sub(span_secs(1)).expect("마감 직전")),
        MarketState::RegularMarket
    );
    assert_eq!(standard_monday.state_at(after_close), MarketState::Closed);
}

#[test]
fn trading_status_tracks_kr_us_holidays_weekends_and_overnight_sessions() {
    let status_at = |moment: Timestamp| {
        let clock = Arc::new(SteppedClock::new(moment));
        let source = ExchangeMarketCalendar::new(clock);
        trading_status_now(&source, moment)
    };
    assert_eq!(
        status_at(kst(2026, 11, 25, 10, 0)),
        MarketTradingStatus::Open
    );
    assert_eq!(
        status_at(kst(2026, 11, 25, 18, 0)),
        MarketTradingStatus::Closed
    );
    assert_eq!(
        status_at(kst(2026, 11, 26, 1, 0)),
        MarketTradingStatus::Open
    );
    assert_eq!(
        status_at(kst(2026, 11, 26, 23, 45)),
        MarketTradingStatus::Closed
    );
    assert_eq!(
        status_at(kst(2026, 7, 3, 23, 0)),
        MarketTradingStatus::Closed
    );
    assert_eq!(status_at(kst(2026, 3, 7, 2, 0)), MarketTradingStatus::Open);
    assert_eq!(
        status_at(kst(2026, 3, 7, 14, 0)),
        MarketTradingStatus::Closed
    );
    assert_eq!(
        status_at(kst(2026, 3, 8, 12, 0)),
        MarketTradingStatus::Closed
    );
    assert_eq!(
        status_at(kst(2026, 2, 17, 10, 0)),
        MarketTradingStatus::Closed
    );
}

#[derive(Default)]
struct CountingSync {
    portfolio_calls: RwLock<Vec<Timestamp>>,
    transaction_calls: RwLock<Vec<Timestamp>>,
}

impl PortfolioSyncPort for CountingSync {
    async fn sync_all(&self, now: Timestamp) -> Result<u32, crate::JobError> {
        self.portfolio_calls.write().await.push(now);
        Ok(1)
    }
}

impl TransactionSyncPort for CountingSync {
    async fn sync_all(&self, now: Timestamp) -> Result<TransactionSyncTally, crate::JobError> {
        self.transaction_calls.write().await.push(now);
        Ok(TransactionSyncTally {
            recent_synced: 1,
            full_inspections_completed: 0,
        })
    }
}

#[test]
fn exchange_calendar_gates_sync_jobs_by_session() {
    runtime().block_on(async {
        let clock = Arc::new(SteppedClock::new(kst(2026, 3, 7, 14, 0)));
        let calendars: Arc<dyn MarketCalendarSource> =
            Arc::new(ExchangeMarketCalendar::new(Arc::clone(&clock)));
        let sync = Arc::new(CountingSync::default());
        let portfolio_job = PortfolioSyncJob::new(
            Arc::clone(&sync),
            Arc::clone(&calendars),
            Arc::new(SyncDemand::new()),
        );
        let transactions_job = TransactionsSyncJob::new(Arc::clone(&sync), Arc::clone(&calendars));

        let startup_portfolio = portfolio_job
            .run(kst(2026, 3, 7, 14, 0))
            .await
            .expect("시작 동기화");
        assert_eq!(startup_portfolio.summary_code, "portfolio_synced");
        let startup_transactions = transactions_job
            .run(kst(2026, 3, 7, 14, 0))
            .await
            .expect("시작 거래 동기화");
        assert_eq!(startup_transactions.summary_code, "transactions_synced");

        let weekend_portfolio = portfolio_job
            .run(kst(2026, 3, 7, 14, 5))
            .await
            .expect("주말 건너뜀");
        assert_eq!(weekend_portfolio.summary_code, "market_closed");
        let weekend_transactions = transactions_job
            .run(kst(2026, 3, 7, 14, 30))
            .await
            .expect("주말 거래 건너뜀");
        assert_eq!(weekend_transactions.summary_code, "market_closed");

        let monday_open = kst(2026, 3, 9, 9, 5);
        clock.advance_to(monday_open).expect("월요일 장중");
        let open_portfolio = portfolio_job
            .run(monday_open)
            .await
            .expect("월요일 장중 동기화");
        assert_eq!(open_portfolio.summary_code, "portfolio_synced");
        let open_transactions = transactions_job
            .run(monday_open)
            .await
            .expect("월요일 장중 거래 동기화");
        assert_eq!(open_transactions.summary_code, "transactions_synced");
    });
}

#[test]
fn exchange_calendar_schedules_us_close_across_weekend_dst() {
    runtime().block_on(async {
        let saturday_morning = Arc::new(SteppedClock::new(kst(2026, 3, 7, 10, 0)));
        let (job, _runs) = RecordingJob::new(
            ScheduledJobId::UsEstimateResolution,
            code_config(
                ScheduleRule::AfterMarketClose {
                    market: KnownMarket::Us,
                    delay: TimeSpan::try_new(
                        domain::SpanSeconds::new(1_800),
                        domain::Nanosecond::new(0),
                    )
                    .expect("30분"),
                    fallback: KstTimeOfDay::try_new(6, 30).expect("기본 시각"),
                },
                MissedPolicy::CatchUpOnce,
            ),
            StartupPolicy::WaitForSchedule,
        );
        let mut registry = JobRegistry::new();
        registry.register(job).expect("등록");
        let scheduler = Scheduler::with_options(
            Arc::clone(&saturday_morning),
            Arc::new(DisabledAiJobQueue),
            registry,
            SchedulerOptions {
                calendars: Arc::new(ExchangeMarketCalendar::new(Arc::clone(&saturday_morning))),
                ..SchedulerOptions::default()
            },
        )
        .expect("스케줄러");
        let snapshots = scheduler.status_snapshots().await;
        assert_eq!(snapshots[0].next_due, Some(kst(2026, 3, 10, 5, 30)));
    });
}
