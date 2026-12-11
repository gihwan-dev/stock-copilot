use std::future::Future;

use crate::{BatchFlow, OutageStreak, PortError, RecordOutcome, SystemPortError};
use domain::{
    Candle, KnownMarket, OutcomeHorizon, ResolvedRuleOutcome, RuleOutcomeUnavailable,
    RuleSignalOutcome, RuleSignalOutcomeInput, RuleSignalOutcomeRecord, RuleSignalSnapshot,
    RuleSignalSnapshotId, StoredRuleOutcomeState, Timestamp, evaluate_rule_signal_outcome,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingRuleSnapshot {
    pub snapshot: RuleSignalSnapshot,
    pub missing_horizons: Vec<OutcomeHorizon>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleOutcomeCandles {
    pub bars: Vec<Candle>,
    pub benchmark: Vec<Candle>,
}

pub trait RuleSignalSnapshotRepository: Send + Sync {
    fn record_snapshot(
        &self,
        snapshot: &RuleSignalSnapshot,
    ) -> impl Future<Output = Result<RecordOutcome, SystemPortError>> + Send;
    fn snapshots_needing_outcome(
        &self,
        market: KnownMarket,
    ) -> impl Future<Output = Result<Vec<PendingRuleSnapshot>, SystemPortError>> + Send;
    fn record_outcome(
        &self,
        record: &RuleSignalOutcomeRecord,
    ) -> impl Future<Output = Result<RecordOutcome, SystemPortError>> + Send;
}

pub trait RuleOutcomeMarketData: Send + Sync {
    fn candles(
        &self,
        snapshot: &RuleSignalSnapshot,
        now: Timestamp,
    ) -> impl Future<Output = Result<RuleOutcomeCandles, PortError>> + Send;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleOutcomeStep {
    Resolved(ResolvedRuleOutcome),
    Unavailable(RuleOutcomeUnavailable),
    Pending,
    AlreadyRecorded,
    ReadFailed(PortError),
    StorageFailed(SystemPortError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleOutcomeReport {
    pub snapshot_id: RuleSignalSnapshotId,
    pub horizon: OutcomeHorizon,
    pub status: RuleOutcomeStep,
}

#[derive(Debug)]
pub struct ResolveRuleSignalOutcomes<'a, Repository, Data> {
    repository: &'a Repository,
    data: &'a Data,
}

impl<'a, Repository: RuleSignalSnapshotRepository, Data: RuleOutcomeMarketData>
    ResolveRuleSignalOutcomes<'a, Repository, Data>
{
    #[must_use]
    pub const fn new(repository: &'a Repository, data: &'a Data) -> Self {
        Self { repository, data }
    }

    pub async fn execute(
        &self,
        market: KnownMarket,
        now: Timestamp,
    ) -> Result<Vec<RuleOutcomeReport>, SystemPortError> {
        let pending = self.repository.snapshots_needing_outcome(market).await?;
        let mut reports = Vec::new();
        let mut streak = OutageStreak::new();
        for item in pending {
            if item.missing_horizons.is_empty() {
                continue;
            }
            let (found, flow) = self.resolve_item(&item, now, &mut streak).await;
            reports.extend(found);
            if flow == BatchFlow::Halt {
                break;
            }
        }
        Ok(reports)
    }

    async fn resolve_item(
        &self,
        item: &PendingRuleSnapshot,
        now: Timestamp,
        streak: &mut OutageStreak,
    ) -> (Vec<RuleOutcomeReport>, BatchFlow) {
        let candles = match self.data.candles(&item.snapshot, now).await {
            Ok(found) => found,
            Err(error) => {
                let failed = item
                    .missing_horizons
                    .iter()
                    .map(|horizon| RuleOutcomeReport {
                        snapshot_id: item.snapshot.snapshot_id().clone(),
                        horizon: *horizon,
                        status: RuleOutcomeStep::ReadFailed(error),
                    })
                    .collect();
                return (failed, streak.after_read(&error));
            }
        };
        streak.after_success();
        let mut reports = Vec::with_capacity(item.missing_horizons.len());
        for horizon in &item.missing_horizons {
            let status = self
                .resolve_horizon(&item.snapshot, *horizon, &candles, now)
                .await;
            reports.push(RuleOutcomeReport {
                snapshot_id: item.snapshot.snapshot_id().clone(),
                horizon: *horizon,
                status,
            });
        }
        (reports, BatchFlow::Continue)
    }

    async fn resolve_horizon(
        &self,
        snapshot: &RuleSignalSnapshot,
        horizon: OutcomeHorizon,
        candles: &RuleOutcomeCandles,
        now: Timestamp,
    ) -> RuleOutcomeStep {
        let outcome = evaluate_rule_signal_outcome(&RuleSignalOutcomeInput {
            market: snapshot.market(),
            direction: snapshot.direction(),
            signal_date: snapshot.signal_date(),
            raised_at: snapshot.raised_at(),
            horizon,
            bars: &candles.bars,
            benchmark: &candles.benchmark,
        });
        let (state, step) = match outcome {
            RuleSignalOutcome::Pending => return RuleOutcomeStep::Pending,
            RuleSignalOutcome::Resolved(resolved) => (
                StoredRuleOutcomeState::Resolved(resolved),
                RuleOutcomeStep::Resolved(resolved),
            ),
            RuleSignalOutcome::Unavailable(reason) => (
                StoredRuleOutcomeState::Unavailable(reason),
                RuleOutcomeStep::Unavailable(reason),
            ),
        };
        let record =
            RuleSignalOutcomeRecord::new(snapshot.snapshot_id().clone(), horizon, now, state);
        match self.repository.record_outcome(&record).await {
            Ok(RecordOutcome::Recorded) => step,
            Ok(RecordOutcome::AlreadyRecorded) => RuleOutcomeStep::AlreadyRecorded,
            Err(error) => RuleOutcomeStep::StorageFailed(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::RwLock;
    use std::task::{Context, Poll, Waker};

    use super::{
        PendingRuleSnapshot, ResolveRuleSignalOutcomes, RuleOutcomeCandles, RuleOutcomeMarketData,
        RuleOutcomeStep, RuleSignalSnapshotRepository,
    };
    use crate::{
        HttpStatus, PortError, PortErrorKind, ReadEndpoint, RecordOutcome, RetryDelay,
        SystemFailure, SystemPort, SystemPortError, UnavailableCause,
    };
    use domain::{
        AdjustmentBasis, BuyRuleVerdict, Candle, CandleObservation, CandlePeriod, CandleStatus,
        CandleTime, Currency, InstrumentId, KnownMarket, Nanosecond, NumericInput, OffsetSeconds,
        Ohlcv, OutcomeHorizon, Price, PriceAdjustment, Quantity, RuleMeasurements,
        RuleOutcomeUnavailable, RuleSignalDirection, RuleSignalOutcomeRecord, RuleSignalSnapshot,
        RuleSignalSnapshotId, RuleSignalSnapshotParts, RuleStopState, RuleVersion, Symbol,
        Timestamp, UnixSeconds, VolumeOutcome,
    };

    fn block_on<F: Future>(future: F) -> F::Output {
        let mut context = Context::from_waker(Waker::noop());
        let mut pinned = Box::pin(future);
        loop {
            match Pin::as_mut(&mut pinned).poll(&mut context) {
                Poll::Ready(value) => return value,
                Poll::Pending => std::thread::yield_now(),
            }
        }
    }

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

    fn snapshot(id: &str) -> RuleSignalSnapshot {
        snapshot_raised(id, at(0))
    }

    fn snapshot_raised(id: &str, raised_at: Timestamp) -> RuleSignalSnapshot {
        RuleSignalSnapshot::from_parts(RuleSignalSnapshotParts {
            snapshot_id: RuleSignalSnapshotId::try_new(id).expect("ID"),
            occurrence_id: None,
            instrument: InstrumentId::try_new("kr:005930").expect("종목"),
            market: KnownMarket::Kr,
            symbol: Symbol::try_new("005930").expect("코드"),
            direction: RuleSignalDirection::Buy,
            signal_date: at(0).offset_calendar_date(),
            raised_at,
            rule_version: RuleVersion::current(),
            buy_verdict: BuyRuleVerdict::Met,
            checks: Vec::new(),
            volume: VolumeOutcome::Normal,
            stop_state: RuleStopState::Unavailable,
            measurements: RuleMeasurements::default(),
        })
    }

    struct FakeRepo {
        pending: Vec<PendingRuleSnapshot>,
        outcome_result: Result<RecordOutcome, SystemPortError>,
        recorded: RwLock<Vec<RuleSignalOutcomeRecord>>,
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
        ) -> impl Future<Output = Result<Vec<PendingRuleSnapshot>, SystemPortError>> + Send
        {
            std::future::ready(Ok(self.pending.clone()))
        }

        fn record_outcome(
            &self,
            record: &RuleSignalOutcomeRecord,
        ) -> impl Future<Output = Result<RecordOutcome, SystemPortError>> + Send {
            if self.outcome_result == Ok(RecordOutcome::Recorded) {
                self.recorded.write().expect("잠금").push(record.clone());
            }
            std::future::ready(self.outcome_result)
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
    fn resolves_matured_horizons_and_keeps_unmatured_ones_pending() {
        let bars: Vec<Candle> = (0_i64..=5_i64).map(|day| bar(day, "1000")).collect();
        let bench: Vec<Candle> = (0_i64..=5_i64).map(|day| bar(day, "100")).collect();
        let repo = FakeRepo {
            pending: vec![PendingRuleSnapshot {
                snapshot: snapshot("snap-1"),
                missing_horizons: OutcomeHorizon::ALL.to_vec(),
            }],
            outcome_result: Ok(RecordOutcome::Recorded),
            recorded: RwLock::new(Vec::new()),
        };
        let data = FakeData(Ok(RuleOutcomeCandles {
            bars,
            benchmark: bench,
        }));
        let reports =
            block_on(ResolveRuleSignalOutcomes::new(&repo, &data).execute(KnownMarket::Kr, at(5)))
                .expect("실행");
        assert_eq!(reports.len(), 3);
        let RuleOutcomeStep::Resolved(_) = reports.first().expect("첫 보고").status else {
            panic!("5일 판정 기대");
        };
        assert_eq!(
            reports.get(1).expect("둘째 보고").status,
            RuleOutcomeStep::Pending
        );
        assert_eq!(
            reports.get(2).expect("셋째 보고").status,
            RuleOutcomeStep::Pending
        );
        assert_eq!(repo.recorded.read().expect("잠금").len(), 1);
    }

    #[test]
    fn read_failure_does_not_persist_unavailable() {
        let read_err = PortError::new(
            ReadEndpoint::Candles,
            HttpStatus::NotReceived,
            PortErrorKind::Unavailable {
                cause: UnavailableCause::ServerError,
                retry: RetryDelay::Unknown,
            },
        );
        let repo = FakeRepo {
            pending: vec![PendingRuleSnapshot {
                snapshot: snapshot("snap-read-fail"),
                missing_horizons: vec![OutcomeHorizon::Five],
            }],
            outcome_result: Ok(RecordOutcome::Recorded),
            recorded: RwLock::new(Vec::new()),
        };
        let reports = block_on(
            ResolveRuleSignalOutcomes::new(&repo, &FakeData(Err(read_err)))
                .execute(KnownMarket::Kr, at(5)),
        )
        .expect("실행");
        assert_eq!(reports.len(), 1);
        assert_eq!(
            reports.first().expect("보고").status,
            RuleOutcomeStep::ReadFailed(read_err)
        );
        assert!(repo.recorded.read().expect("잠금").is_empty());
    }

    #[test]
    fn duplicate_unavailable_and_storage_errors_report_cleanly() {
        let empty = FakeData(Ok(RuleOutcomeCandles {
            bars: (0_i64..=25_i64).map(|day| bar(day, "1000")).collect(),
            benchmark: Vec::new(),
        }));
        let dup_repo = FakeRepo {
            pending: vec![PendingRuleSnapshot {
                snapshot: snapshot("snap-dup"),
                missing_horizons: vec![OutcomeHorizon::Five],
            }],
            outcome_result: Ok(RecordOutcome::AlreadyRecorded),
            recorded: RwLock::new(Vec::new()),
        };
        let dup_reports = block_on(
            ResolveRuleSignalOutcomes::new(&dup_repo, &empty).execute(KnownMarket::Kr, at(5)),
        )
        .expect("실행");
        assert_eq!(
            dup_reports.first().expect("보고").status,
            RuleOutcomeStep::AlreadyRecorded
        );

        let store_err = SystemPortError::new(
            SystemPort::Repository,
            SystemFailure::Unavailable(RetryDelay::Unknown),
        );
        let fail_repo = FakeRepo {
            pending: vec![PendingRuleSnapshot {
                snapshot: snapshot("snap-store-fail"),
                missing_horizons: vec![OutcomeHorizon::Five],
            }],
            outcome_result: Err(store_err),
            recorded: RwLock::new(Vec::new()),
        };
        let fail_reports = block_on(
            ResolveRuleSignalOutcomes::new(&fail_repo, &empty).execute(KnownMarket::Kr, at(5)),
        )
        .expect("실행");
        assert_eq!(
            fail_reports.first().expect("보고").status,
            RuleOutcomeStep::StorageFailed(store_err)
        );

        let unavail_repo = FakeRepo {
            pending: vec![PendingRuleSnapshot {
                snapshot: snapshot("snap-unavail"),
                missing_horizons: vec![OutcomeHorizon::Five],
            }],
            outcome_result: Ok(RecordOutcome::Recorded),
            recorded: RwLock::new(Vec::new()),
        };
        let unavail_reports = block_on(
            ResolveRuleSignalOutcomes::new(&unavail_repo, &empty).execute(KnownMarket::Kr, at(5)),
        )
        .expect("실행");
        assert_eq!(
            unavail_reports.first().expect("보고").status,
            RuleOutcomeStep::Unavailable(RuleOutcomeUnavailable::MissingBenchmark)
        );
        assert_eq!(unavail_repo.recorded.read().expect("잠금").len(), 1);
    }

    #[test]
    fn snapshot_raised_time_moves_the_entry_past_the_session_it_was_raised_in() {
        let during = at(1)
            .checked_add(
                domain::TimeSpan::try_new(domain::SpanSeconds::new(39_600), Nanosecond::new(0))
                    .expect("간격"),
            )
            .expect("장중");
        let repo = FakeRepo {
            pending: vec![
                PendingRuleSnapshot {
                    snapshot: snapshot("snap-after-close"),
                    missing_horizons: vec![OutcomeHorizon::Five],
                },
                PendingRuleSnapshot {
                    snapshot: snapshot_raised("snap-intraday", during),
                    missing_horizons: vec![OutcomeHorizon::Five],
                },
            ],
            outcome_result: Ok(RecordOutcome::Recorded),
            recorded: RwLock::new(Vec::new()),
        };
        let data = FakeData(Ok(RuleOutcomeCandles {
            bars: (0_i64..=5_i64).map(|day| bar(day, "1000")).collect(),
            benchmark: (0_i64..=5_i64).map(|day| bar(day, "100")).collect(),
        }));
        let reports =
            block_on(ResolveRuleSignalOutcomes::new(&repo, &data).execute(KnownMarket::Kr, at(5)))
                .expect("실행");
        let RuleOutcomeStep::Resolved(_) = reports.first().expect("첫 보고").status else {
            panic!("장 마감 뒤 신호는 판정");
        };
        assert_eq!(
            reports.get(1).expect("둘째 보고").status,
            RuleOutcomeStep::Pending
        );
    }

    #[test]
    fn empty_candles_stay_pending_without_recording() {
        let repo = FakeRepo {
            pending: vec![PendingRuleSnapshot {
                snapshot: snapshot("snap-empty"),
                missing_horizons: OutcomeHorizon::ALL.to_vec(),
            }],
            outcome_result: Ok(RecordOutcome::Recorded),
            recorded: RwLock::new(Vec::new()),
        };
        let data = FakeData(Ok(RuleOutcomeCandles {
            bars: Vec::new(),
            benchmark: Vec::new(),
        }));
        let reports =
            block_on(ResolveRuleSignalOutcomes::new(&repo, &data).execute(KnownMarket::Kr, at(5)))
                .expect("실행");
        assert_eq!(reports.len(), 3);
        assert!(
            reports
                .iter()
                .all(|report| report.status == RuleOutcomeStep::Pending)
        );
        assert!(repo.recorded.read().expect("잠금").is_empty());
    }

    struct CountingData {
        result: Result<RuleOutcomeCandles, PortError>,
        calls: std::sync::atomic::AtomicUsize,
    }

    impl RuleOutcomeMarketData for CountingData {
        fn candles(
            &self,
            _snapshot: &RuleSignalSnapshot,
            _now: Timestamp,
        ) -> impl Future<Output = Result<RuleOutcomeCandles, PortError>> + Send {
            let _seen = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            std::future::ready(self.result.clone())
        }
    }

    fn three_pending() -> FakeRepo {
        FakeRepo {
            pending: ["snap-a", "snap-b", "snap-c"]
                .into_iter()
                .map(|id| PendingRuleSnapshot {
                    snapshot: snapshot(id),
                    missing_horizons: vec![OutcomeHorizon::Five, OutcomeHorizon::Twenty],
                })
                .collect(),
            outcome_result: Ok(RecordOutcome::Recorded),
            recorded: RwLock::new(Vec::new()),
        }
    }

    fn failing_reads(cause: UnavailableCause) -> CountingData {
        CountingData {
            result: Err(PortError::new(
                ReadEndpoint::Candles,
                HttpStatus::NotReceived,
                PortErrorKind::Unavailable {
                    cause,
                    retry: RetryDelay::Unknown,
                },
            )),
            calls: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    #[test]
    fn network_or_rate_limit_failures_on_two_snapshots_in_a_row_stop_the_round() {
        for cause in [UnavailableCause::Network, UnavailableCause::RateLimited] {
            let repo = three_pending();
            let data = failing_reads(cause);
            let error = data.result.clone().expect_err("실패 대본");
            let reports = block_on(
                ResolveRuleSignalOutcomes::new(&repo, &data).execute(KnownMarket::Kr, at(30)),
            )
            .expect("실행");
            assert_eq!(data.calls.load(std::sync::atomic::Ordering::SeqCst), 2);
            assert_eq!(
                reports
                    .iter()
                    .map(|report| report.snapshot_id.clone())
                    .collect::<Vec<_>>(),
                ["snap-a", "snap-a", "snap-b", "snap-b"]
                    .into_iter()
                    .map(|id| RuleSignalSnapshotId::try_new(id).expect("ID"))
                    .collect::<Vec<_>>()
            );
            assert!(
                reports
                    .iter()
                    .all(|report| report.status == RuleOutcomeStep::ReadFailed(error))
            );
            assert!(repo.recorded.read().expect("잠금").is_empty());
        }
    }

    struct OneBrokenSnapshot {
        broken: RuleSignalSnapshotId,
        calls: std::sync::atomic::AtomicUsize,
    }

    impl RuleOutcomeMarketData for OneBrokenSnapshot {
        fn candles(
            &self,
            snapshot: &RuleSignalSnapshot,
            _now: Timestamp,
        ) -> impl Future<Output = Result<RuleOutcomeCandles, PortError>> + Send {
            let _seen = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            std::future::ready(if snapshot.snapshot_id() == &self.broken {
                failing_reads(UnavailableCause::Network).result
            } else {
                Ok(RuleOutcomeCandles {
                    bars: Vec::new(),
                    benchmark: Vec::new(),
                })
            })
        }
    }

    #[test]
    fn one_snapshot_that_keeps_failing_does_not_hold_back_the_ones_after_it() {
        for broken in ["snap-a", "snap-b"] {
            let data = OneBrokenSnapshot {
                broken: RuleSignalSnapshotId::try_new(broken).expect("ID"),
                calls: std::sync::atomic::AtomicUsize::new(0),
            };
            let reports = block_on(
                ResolveRuleSignalOutcomes::new(&three_pending(), &data)
                    .execute(KnownMarket::Kr, at(30)),
            )
            .expect("실행");
            assert_eq!(
                data.calls.load(std::sync::atomic::Ordering::SeqCst),
                3,
                "{broken}"
            );
            assert_eq!(reports.len(), 6, "{broken}");
        }
    }

    #[test]
    fn other_read_failures_and_successes_keep_reading_every_snapshot() {
        let repo = three_pending();
        let data = failing_reads(UnavailableCause::ServerError);
        let reports =
            block_on(ResolveRuleSignalOutcomes::new(&repo, &data).execute(KnownMarket::Kr, at(30)))
                .expect("실행");
        assert_eq!(data.calls.load(std::sync::atomic::Ordering::SeqCst), 3);
        assert_eq!(reports.len(), 6);

        let answered = CountingData {
            result: Ok(RuleOutcomeCandles {
                bars: Vec::new(),
                benchmark: Vec::new(),
            }),
            calls: std::sync::atomic::AtomicUsize::new(0),
        };
        let pending = block_on(
            ResolveRuleSignalOutcomes::new(&three_pending(), &answered)
                .execute(KnownMarket::Kr, at(30)),
        )
        .expect("실행");
        assert_eq!(answered.calls.load(std::sync::atomic::Ordering::SeqCst), 3);
        assert_eq!(pending.len(), 6);
    }
}
