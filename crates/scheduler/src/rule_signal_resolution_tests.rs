use crate::{
    JobEnablement, JobError, JobKind, JobRunDetail, KstTimeOfDay, MissedPolicy,
    RuleSignalResolutionJob, RuleSignalResolutionPort, RuleSignalResolutionTally, ScheduleRule,
    ScheduledJob, ScheduledJobId, StartupPolicy, resolve_rule_signals,
};
use application::{
    HttpStatus, PendingRuleSnapshot, PortError, PortErrorKind, ReadEndpoint, RecordOutcome,
    RetryDelay, RuleOutcomeCandles, RuleOutcomeMarketData, RuleSignalSnapshotRepository,
    SystemFailure, SystemPort, SystemPortError, UnavailableCause,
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
    ) -> impl Future<Output = Result<RuleSignalResolutionTally, JobError>> + Send {
        std::future::ready(Ok(self.0))
    }
}

struct FakeRepo {
    pending: Vec<PendingRuleSnapshot>,
    record: Result<RecordOutcome, SystemPortError>,
}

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
        std::future::ready(Ok(self.pending.clone()))
    }

    fn record_outcome(
        &self,
        _record: &RuleSignalOutcomeRecord,
    ) -> impl Future<Output = Result<RecordOutcome, SystemPortError>> + Send {
        std::future::ready(self.record)
    }
}

struct FakeData(Result<RuleOutcomeCandles, PortError>);

impl RuleOutcomeMarketData for FakeData {
    fn candles(
        &self,
        _snapshot: &RuleSignalSnapshot,
        _now: Timestamp,
    ) -> impl Future<Output = Result<RuleOutcomeCandles, PortError>> + Send {
        std::future::ready(self.0.clone())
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
        failed: 0,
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

fn pending(id: &str) -> PendingRuleSnapshot {
    PendingRuleSnapshot {
        snapshot: RuleSignalSnapshot::from_parts(RuleSignalSnapshotParts {
            snapshot_id: RuleSignalSnapshotId::try_new(id).expect("ID"),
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
        }),
        missing_horizons: OutcomeHorizon::ALL.to_vec(),
    }
}

fn candles(stock_days: i64, bench_days: i64) -> RuleOutcomeCandles {
    RuleOutcomeCandles {
        bars: (0_i64..=stock_days).map(|day| bar(day, "1000")).collect(),
        benchmark: (0_i64..=bench_days).map(|day| bar(day, "100")).collect(),
    }
}

fn resolve(
    repo: &FakeRepo,
    data: &FakeData,
) -> Option<Result<RuleSignalResolutionTally, JobError>> {
    let runtime = tokio::runtime::Builder::new_current_thread().build().ok()?;
    Some(runtime.block_on(resolve_rule_signals(repo, data, KnownMarket::Kr, at(5))))
}

#[test]
fn shared_resolution_tallies_resolved_pending_and_unavailable_horizons() {
    let repo = FakeRepo {
        pending: vec![pending("snap-sched-1")],
        record: Ok(RecordOutcome::Recorded),
    };
    assert_eq!(
        resolve(&repo, &FakeData(Ok(candles(5, 5)))).expect("런타임"),
        Ok(RuleSignalResolutionTally {
            resolved: 1,
            pending: 2,
            unavailable: 0,
            failed: 0,
        })
    );
    assert_eq!(
        resolve(&repo, &FakeData(Ok(candles(25, 3)))).expect("런타임"),
        Ok(RuleSignalResolutionTally {
            resolved: 0,
            pending: 2,
            unavailable: 1,
            failed: 0,
        })
    );
    let recorded = FakeRepo {
        pending: vec![pending("snap-sched-2")],
        record: Ok(RecordOutcome::AlreadyRecorded),
    };
    assert_eq!(
        resolve(&recorded, &FakeData(Ok(candles(5, 5))))
            .expect("런타임")
            .map(|tally| tally.resolved),
        Ok(1)
    );
}

#[test]
fn read_or_storage_failures_fail_the_job_instead_of_counting_as_unavailable() {
    let repo = FakeRepo {
        pending: vec![pending("snap-sched-3")],
        record: Ok(RecordOutcome::Recorded),
    };
    let read = PortError::new(
        ReadEndpoint::Candles,
        HttpStatus::NotReceived,
        PortErrorKind::Unavailable {
            cause: UnavailableCause::ServerError,
            retry: RetryDelay::Unknown,
        },
    );
    let Err(JobError::PortUnavailable(_)) = resolve(&repo, &FakeData(Err(read))).expect("런타임")
    else {
        panic!("읽기 실패는 작업 실패");
    };
    let failing = FakeRepo {
        pending: vec![pending("snap-sched-4")],
        record: Err(SystemPortError::new(
            SystemPort::Repository,
            SystemFailure::InvalidData,
        )),
    };
    let Err(JobError::PortUnavailable(_)) =
        resolve(&failing, &FakeData(Ok(candles(5, 5)))).expect("런타임")
    else {
        panic!("저장 실패는 작업 실패");
    };
}
