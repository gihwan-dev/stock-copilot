use crate::{
    JobEnablement, JobKind, JobRunDetail, KstTimeOfDay, MissedPolicy, ResolveRuleSignalsRunner,
    RuleSignalResolutionJob, RuleSignalResolutionPort, RuleSignalResolutionTally, ScheduleRule,
    ScheduledJob, ScheduledJobId, StartupPolicy,
};
use application::{
    PendingRuleSnapshot, PortError, RecordOutcome, RuleOutcomeCandles, RuleOutcomeMarketData,
    RuleSignalSnapshotRepository, SystemPortError,
};
use domain::{
    AdjustmentBasis, BuyRuleVerdict, Candle, CandleObservation, CandlePeriod, CandleStatus,
    CandleTime, Currency, InstrumentId, KnownMarket, Nanosecond, NumericInput, OffsetSeconds,
    Ohlcv, OutcomeHorizon, Price, PriceAdjustment, Quantity, RuleMeasurements, RuleSignalDirection,
    RuleSignalOutcomeRecord, RuleSignalSnapshot, RuleSignalSnapshotId, RuleSignalSnapshotParts,
    RuleStopState, RuleVersion, SpanSeconds, Symbol, TimeSpan, Timestamp, UnixSeconds,
    VolumeOutcome,
};
use std::future::Future;
use std::sync::Arc;

fn at(day: i64) -> Timestamp {
    let base = 1_749_999_600_i64;
    let shifted = day
        .checked_mul(86_400)
        .and_then(|offset| base.checked_add(offset))
        .expect("시각");
    Timestamp::from_parts(
        UnixSeconds::new(shifted),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

fn bar(day: i64, price: &str) -> Candle {
    let ts = at(day);
    let value =
        Price::parse(&NumericInput::try_new(price).expect("입력"), Currency::Krw).expect("가");
    let volume = Quantity::parse(&NumericInput::try_new("100").expect("입력")).expect("거래량");
    Candle::try_new(
        InstrumentId::try_new("kr:005930").expect("종목"),
        CandleTime::try_new(ts, CandlePeriod::Daily).expect("봉"),
        PriceAdjustment::Adjusted(AdjustmentBasis::new(ts)),
        Ohlcv::try_new(value, value, value, value, volume).expect("OHLC"),
        CandleObservation::new(ts, CandleStatus::Finalized),
    )
    .expect("일봉")
}

struct StubPort(RuleSignalResolutionTally);

impl RuleSignalResolutionPort for StubPort {
    fn resolve_market(
        &self,
        _market: KnownMarket,
        _now: Timestamp,
    ) -> impl Future<Output = Result<RuleSignalResolutionTally, crate::JobError>> + Send {
        std::future::ready(Ok(self.0))
    }
}

struct FakeRepo(Vec<PendingRuleSnapshot>);

impl RuleSignalSnapshotRepository for FakeRepo {
    fn record_snapshot(
        &self,
        _snapshot: &RuleSignalSnapshot,
    ) -> impl Future<Output = Result<RecordOutcome, SystemPortError>> + Send {
        std::future::ready(Ok(RecordOutcome::Recorded))
    }

    fn snapshots_needing_outcome(
        &self,
        _market: KnownMarket,
    ) -> impl Future<Output = Result<Vec<PendingRuleSnapshot>, SystemPortError>> + Send {
        std::future::ready(Ok(self.0.clone()))
    }

    fn record_outcome(
        &self,
        _record: &RuleSignalOutcomeRecord,
    ) -> impl Future<Output = Result<RecordOutcome, SystemPortError>> + Send {
        std::future::ready(Ok(RecordOutcome::Recorded))
    }
}

struct FakeData(RuleOutcomeCandles);

impl RuleOutcomeMarketData for FakeData {
    fn candles(
        &self,
        _snapshot: &RuleSignalSnapshot,
        _now: Timestamp,
    ) -> impl Future<Output = Result<RuleOutcomeCandles, PortError>> + Send {
        std::future::ready(Ok(self.0.clone()))
    }
}

#[test]
fn rule_signal_resolution_jobs_have_expected_codes_schedules_and_startup_policies() {
    assert_eq!(
        ScheduledJobId::from_code(ScheduledJobId::RuleSignalResolution.as_code()),
        Some(ScheduledJobId::RuleSignalResolution)
    );
    assert_eq!(
        ScheduledJobId::from_code(ScheduledJobId::UsRuleSignalResolution.as_code()),
        Some(ScheduledJobId::UsRuleSignalResolution)
    );
    let port = Arc::new(StubPort(RuleSignalResolutionTally {
        resolved: 2,
        pending: 1,
        unavailable: 0,
    }));
    let kr = RuleSignalResolutionJob::domestic(Arc::clone(&port));
    let us = RuleSignalResolutionJob::us(port);
    assert_eq!(kr.id(), ScheduledJobId::RuleSignalResolution);
    assert_eq!(us.id(), ScheduledJobId::UsRuleSignalResolution);
    assert_eq!(kr.startup_policy(), StartupPolicy::RunAtStartup);
    assert_eq!(us.startup_policy(), StartupPolicy::WaitForSchedule);
    assert_eq!(kr.default_config().kind, JobKind::CodeOnly);
    assert_eq!(kr.default_config().missed_policy, MissedPolicy::CatchUpOnce);
    assert_eq!(kr.default_config().enabled, JobEnablement::Enabled);
    assert_eq!(
        kr.default_config().schedule,
        ScheduleRule::AfterMarketClose {
            market: KnownMarket::Kr,
            delay: TimeSpan::try_new(SpanSeconds::new(2_400), Nanosecond::new(0)).expect("지연"),
            fallback: KstTimeOfDay::try_new(16, 10).expect("시각"),
        }
    );
    assert_eq!(
        us.default_config().schedule,
        ScheduleRule::AfterMarketClose {
            market: KnownMarket::Us,
            delay: TimeSpan::try_new(SpanSeconds::new(1_800), Nanosecond::new(0)).expect("지연"),
            fallback: KstTimeOfDay::try_new(6, 30).expect("시각"),
        }
    );
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("런타임");
    let detail = rt.block_on(kr.run(at(5))).expect("실행");
    assert_eq!(detail, JobRunDetail::new("rule_signal_resolved", 2));
}

#[test]
fn resolve_rule_signals_runner_tallies_resolved_and_pending_horizons() {
    let snap = RuleSignalSnapshot::from_parts(RuleSignalSnapshotParts {
        snapshot_id: RuleSignalSnapshotId::try_new("snap-sched-1").expect("ID"),
        occurrence_id: None,
        instrument: InstrumentId::try_new("kr:005930").expect("종목"),
        market: KnownMarket::Kr,
        symbol: Symbol::try_new("005930").expect("코드"),
        direction: RuleSignalDirection::Buy,
        signal_date: at(0).offset_calendar_date(),
        raised_at: at(0),
        rule_version: RuleVersion::current(),
        buy_verdict: BuyRuleVerdict::Met,
        checks: Vec::new(),
        volume: VolumeOutcome::Normal,
        stop_state: RuleStopState::Unavailable,
        measurements: RuleMeasurements::default(),
    });
    let repo = Arc::new(FakeRepo(vec![PendingRuleSnapshot {
        snapshot: snap,
        missing_horizons: OutcomeHorizon::ALL.to_vec(),
    }]));
    let candles = RuleOutcomeCandles {
        bars: (0_i64..=5_i64).map(|day| bar(day, "1000")).collect(),
        benchmark: (0_i64..=5_i64).map(|day| bar(day, "100")).collect(),
    };
    let runner = ResolveRuleSignalsRunner::new(repo, Arc::new(FakeData(candles)));
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("런타임");
    let tally = rt
        .block_on(runner.resolve_market(KnownMarket::Kr, at(5)))
        .expect("집계");
    assert_eq!(
        tally,
        RuleSignalResolutionTally {
            resolved: 1,
            pending: 2,
            unavailable: 0,
        }
    );
}
