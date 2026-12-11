use crate::{
    AiRunId, BatchFlow, DeliveryReport, EventBus, OutageStreak, PortError, ReasoningEffort,
    SystemFailure, SystemPort, SystemPortError,
};
use domain::{
    BrierComparison, Calibration, CalibrationError, CalibrationEstimateId, CalibrationKey,
    CalibrationLedgerHead, CalibrationSnapshot, Candle, DomainEvent, EstimateOutcome,
    EstimateOutcomeReturnInput, EstimateSubmissionRecord, MarketCalendar, OutcomeAdjustment,
    OutcomeState, OutcomeUnavailable, Timestamp, brier_comparison, estimate_outcome_direction,
    estimate_outcome_return_summary,
};
use std::future::Future;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolutionInputs {
    pub calendars: Vec<MarketCalendar>,
    pub adjustment: OutcomeAdjustment,
    pub candles: Vec<Candle>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolutionDataIssue {
    Incomplete(OutcomeUnavailable),
    Read(PortError),
    Storage(SystemPortError),
    Calibration(CalibrationError),
}

pub trait ResolutionMarketData: Send + Sync {
    fn inputs(
        &self,
        record: &EstimateSubmissionRecord<AiRunId, ReasoningEffort>,
        now: Timestamp,
    ) -> impl Future<Output = Result<ResolutionInputs, ResolutionDataIssue>> + Send;

    fn benchmark_candles(
        &self,
        _record: &EstimateSubmissionRecord<AiRunId, ReasoningEffort>,
        _now: Timestamp,
    ) -> impl Future<Output = Option<Vec<Candle>>> + Send {
        async { None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolutionCommitOutcome {
    Committed,
    AlreadyResolved,
    Conflict,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolutionCalibration {
    pub snapshot: CalibrationSnapshot,
    pub head: CalibrationLedgerHead,
}

pub trait EstimateResolutionRepository: Send + Sync {
    fn pending_submissions(
        &self,
    ) -> impl Future<
        Output = Result<Vec<EstimateSubmissionRecord<AiRunId, ReasoningEffort>>, SystemPortError>,
    > + Send;
    fn calibration(
        &self,
        key: &CalibrationKey,
    ) -> impl Future<Output = Result<Option<ResolutionCalibration>, SystemPortError>> + Send;
    fn resolution(
        &self,
        id: &CalibrationEstimateId,
    ) -> impl Future<Output = Result<Option<EstimateOutcome>, SystemPortError>> + Send;
    fn record_unavailable(
        &self,
        record: &EstimateSubmissionRecord<AiRunId, ReasoningEffort>,
        reason: ResolutionDataIssue,
    ) -> impl Future<Output = Result<ResolutionCommitOutcome, SystemPortError>> + Send;
    fn commit_resolution(
        &self,
        record: &EstimateSubmissionRecord<AiRunId, ReasoningEffort>,
        outcome: &EstimateOutcome,
        previous: &ResolutionCalibration,
        next: &Calibration,
    ) -> impl Future<Output = Result<ResolutionCommitOutcome, SystemPortError>> + Send;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolutionStatus {
    Resolved {
        outcome: EstimateOutcome,
        delivery: DeliveryReport,
        brier: Option<BrierComparison>,
    },
    Ongoing,
    Unavailable(ResolutionDataIssue),
    Storage(SystemPortError),
    Calibration(CalibrationError),
    MissingFact,
    AlreadyResolved,
    Conflict,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolutionReport {
    pub id: CalibrationEstimateId,
    pub status: ResolutionStatus,
}

fn prequential_brier(
    snapshot: &CalibrationSnapshot,
    record: &EstimateSubmissionRecord<AiRunId, ReasoningEffort>,
    outcome: domain::CalibrationOutcome,
) -> Option<BrierComparison> {
    let submission = record.submission();
    let calibrated = snapshot
        .calibration()
        .calibrate(
            submission.calibration_key(),
            submission.probability(),
            submission.task_key().task().base_probability(),
        )
        .ok()?;
    brier_comparison(&calibrated, outcome)
}

#[derive(Debug)]
pub struct ResolveEstimates<'a, Repository, Data> {
    repository: &'a Repository,
    data: &'a Data,
    events: &'a EventBus,
}

impl<'a, Repository: EstimateResolutionRepository, Data: ResolutionMarketData>
    ResolveEstimates<'a, Repository, Data>
{
    #[must_use]
    pub const fn new(repository: &'a Repository, data: &'a Data, events: &'a EventBus) -> Self {
        Self {
            repository,
            data,
            events,
        }
    }

    pub async fn execute(&self, now: Timestamp) -> Result<Vec<ResolutionReport>, SystemPortError> {
        let records = self.repository.pending_submissions().await?;
        let mut reports = Vec::with_capacity(records.len());
        let mut streak = OutageStreak::new();
        for record in records {
            let id = record.task_id().as_estimate_id().clone();
            let (status, flow) = self.resolve(&record, now, &mut streak).await;
            reports.push(ResolutionReport { id, status });
            if flow == BatchFlow::Halt {
                break;
            }
        }
        Ok(reports)
    }

    async fn resolve(
        &self,
        record: &EstimateSubmissionRecord<AiRunId, ReasoningEffort>,
        now: Timestamp,
        streak: &mut OutageStreak,
    ) -> (ResolutionStatus, BatchFlow) {
        match self.data.inputs(record, now).await {
            Ok(input) => {
                streak.after_success();
                (self.settle(record, &input, now).await, BatchFlow::Continue)
            }
            Err(reason) => {
                let flow = match reason {
                    ResolutionDataIssue::Read(error) => streak.after_read(&error),
                    ResolutionDataIssue::Incomplete(_)
                    | ResolutionDataIssue::Storage(_)
                    | ResolutionDataIssue::Calibration(_) => {
                        streak.after_success();
                        BatchFlow::Continue
                    }
                };
                (self.unavailable(record, reason).await, flow)
            }
        }
    }

    async fn settle(
        &self,
        record: &EstimateSubmissionRecord<AiRunId, ReasoningEffort>,
        input: &ResolutionInputs,
        now: Timestamp,
    ) -> ResolutionStatus {
        let submission = record.submission();
        let base_outcome = EstimateOutcome::evaluate_with_complete_data(
            submission.task_key().task(),
            &input.calendars,
            &input.adjustment,
            &input.candles,
            now,
        );
        match base_outcome.state() {
            OutcomeState::Ongoing => return ResolutionStatus::Ongoing,
            OutcomeState::Unavailable(reason) => {
                return self
                    .unavailable(record, ResolutionDataIssue::Incomplete(reason))
                    .await;
            }
            OutcomeState::Success | OutcomeState::Failure(_) => {}
        }
        let outcome = self
            .attach_return_summary(record, input, base_outcome, now)
            .await;
        let Some(fact) = outcome.calibration_fact(
            record.task_id().as_estimate_id().clone(),
            submission.calibration_key().model().clone(),
            submission.probability(),
        ) else {
            return ResolutionStatus::MissingFact;
        };
        let outcome_kind = fact.outcome();
        let previous = match self.current_calibration(submission.calibration_key()).await {
            Ok(value) => value,
            Err(status) => return *status,
        };
        let brier = prequential_brier(&previous.snapshot, record, outcome_kind);
        let next = match previous.snapshot.calibration().with_fact(fact) {
            Ok(value) => value,
            Err(error) => {
                return self
                    .calibration_error(record, previous.snapshot.calibration(), error)
                    .await;
            }
        };
        match self
            .repository
            .commit_resolution(record, &outcome, &previous, &next)
            .await
        {
            Ok(ResolutionCommitOutcome::Committed) => self.resolved(record, outcome, brier),
            Ok(ResolutionCommitOutcome::AlreadyResolved) => ResolutionStatus::AlreadyResolved,
            Ok(ResolutionCommitOutcome::Conflict) => ResolutionStatus::Conflict,
            Err(error) => ResolutionStatus::Storage(error),
        }
    }

    async fn attach_return_summary(
        &self,
        record: &EstimateSubmissionRecord<AiRunId, ReasoningEffort>,
        input: &ResolutionInputs,
        mut outcome: EstimateOutcome,
        now: Timestamp,
    ) -> EstimateOutcome {
        let Some(benchmark_candles) = self.data.benchmark_candles(record, now).await else {
            return outcome;
        };
        let submission = record.submission();
        let direction =
            estimate_outcome_direction(submission.task_key().task(), submission.probability());
        let Some(summary) = estimate_outcome_return_summary(&EstimateOutcomeReturnInput {
            task: submission.task_key().task(),
            direction,
            outcome: &outcome,
            calendars: &input.calendars,
            adjustment: &input.adjustment,
            candles: &input.candles,
            benchmark_candles: &benchmark_candles,
            now,
        }) else {
            return outcome;
        };
        outcome.attach_return_summary(summary);
        outcome
    }

    async fn current_calibration(
        &self,
        key: &CalibrationKey,
    ) -> Result<ResolutionCalibration, Box<ResolutionStatus>> {
        let previous = match self.repository.calibration(key).await {
            Ok(Some(value)) => value,
            Ok(None) => {
                return Err(Box::new(ResolutionStatus::Calibration(
                    CalibrationError::MissingCalibration,
                )));
            }
            Err(error) => return Err(Box::new(ResolutionStatus::Storage(error))),
        };
        if previous.head.key() != key {
            return Err(Box::new(ResolutionStatus::Calibration(
                CalibrationError::MismatchedCombination,
            )));
        }
        if previous.snapshot.through() != &previous.head {
            return Err(Box::new(ResolutionStatus::Calibration(
                CalibrationError::StaleCalibration,
            )));
        }
        Ok(previous)
    }

    async fn calibration_error(
        &self,
        record: &EstimateSubmissionRecord<AiRunId, ReasoningEffort>,
        previous: &Calibration,
        error: CalibrationError,
    ) -> ResolutionStatus {
        match error {
            CalibrationError::TooManyFacts => {
                self.unavailable(record, ResolutionDataIssue::Calibration(error))
                    .await
            }
            CalibrationError::ConflictingEstimate => {
                match self
                    .repository
                    .resolution(record.task_id().as_estimate_id())
                    .await
                {
                    Ok(Some(outcome)) => Self::existing_resolution(record, previous, &outcome),
                    Ok(None) => ResolutionStatus::Calibration(error),
                    Err(failure) => ResolutionStatus::Storage(failure),
                }
            }
            CalibrationError::InvalidModelIdentity
            | CalibrationError::InvalidEstimateId
            | CalibrationError::MismatchedCombination
            | CalibrationError::MissingCalibration
            | CalibrationError::StaleCalibration => ResolutionStatus::Calibration(error),
        }
    }

    fn existing_resolution(
        record: &EstimateSubmissionRecord<AiRunId, ReasoningEffort>,
        previous: &Calibration,
        outcome: &EstimateOutcome,
    ) -> ResolutionStatus {
        let id = record.task_id().as_estimate_id();
        let expected = outcome.calibration_fact(
            id.clone(),
            record.submission().calibration_key().model().clone(),
            record.submission().probability(),
        );
        let stored = previous
            .facts()
            .iter()
            .find(|fact| fact.estimate().id() == id);
        match (expected.as_ref(), stored) {
            (Some(fact), Some(prior)) if fact == prior => ResolutionStatus::AlreadyResolved,
            _ => ResolutionStatus::Storage(SystemPortError::new(
                SystemPort::Repository,
                SystemFailure::RepositoryIntegrity,
            )),
        }
    }

    fn resolved(
        &self,
        record: &EstimateSubmissionRecord<AiRunId, ReasoningEffort>,
        outcome: EstimateOutcome,
        brier: Option<BrierComparison>,
    ) -> ResolutionStatus {
        let delivery = self.events.publish(DomainEvent::EstimateResolved(
            record
                .submission()
                .task_key()
                .task()
                .volatility()
                .instrument()
                .clone(),
        ));
        ResolutionStatus::Resolved {
            outcome,
            delivery,
            brier,
        }
    }

    async fn unavailable(
        &self,
        record: &EstimateSubmissionRecord<AiRunId, ReasoningEffort>,
        reason: ResolutionDataIssue,
    ) -> ResolutionStatus {
        match self.repository.record_unavailable(record, reason).await {
            Ok(ResolutionCommitOutcome::Committed) => ResolutionStatus::Unavailable(reason),
            Ok(ResolutionCommitOutcome::AlreadyResolved) => ResolutionStatus::AlreadyResolved,
            Ok(ResolutionCommitOutcome::Conflict) => ResolutionStatus::Conflict,
            Err(error) => ResolutionStatus::Storage(error),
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
        EstimateResolutionRepository, ResolutionCalibration, ResolutionCommitOutcome,
        ResolutionDataIssue, ResolutionInputs, ResolutionMarketData, ResolutionStatus,
        ResolveEstimates,
    };
    use crate::{AiRunId, EventBusBuilder, ReasoningEffort, SystemPortError};
    use domain::{
        AdjustmentBasis, AiProbability, AiProbabilityInput, Calibration, CalibrationEstimateId,
        CalibrationKey, CalibrationLedgerHead, CalibrationModel, CalibrationPosition,
        CalibrationSnapshot, Candle, CandleObservation, CandlePeriod, CandleStatus, CandleTime,
        CommonShare, CostEligibleTask, Currency, DailyVolatility, DisplayInstrumentName,
        EstimateAssignments, EstimateConsumption, EstimateContext, EstimateMetadata,
        EstimateNarrative, EstimateOutcome, EstimatePrompt, EstimateSubmissionRecord, EstimateTask,
        EvidenceBundleId, Horizon, HorizonSelection, HoursPermission, InstrumentId,
        KoreanMasterDetail, LiquidationTrading, ListingStatus, MarketCalendar, MarketSession,
        MasterCode, MasterInstrument, MasterInstrumentRow, MasterSecurityType, ModelIdentityPart,
        Nanosecond, NumericInput, NxtTrading, OffsetSeconds, Ohlcv, OutcomeAdjustment, Price,
        PriceAdjustment, PromptHash, Quantity, Ratio, RiskAppetite, SavedCostEligibleTask,
        SavedIssuedEstimateTask, SavedVolatility, ScorecardPromptId, SessionData,
        SessionInformation, SignalSubmission, SignalTaskKey, Symbol, TimeInterval, Timestamp,
        TradingSuspension, UnixSeconds, UntrustedText, Volatility, VolatilitySamples,
    };

    const DAY_SECONDS: i64 = 86_400;
    const KST: i32 = 32_400;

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

    fn kst(day: i64, minute_from_open: i64) -> Timestamp {
        let base = 1_767_225_600_i64
            .checked_add(day.checked_mul(DAY_SECONDS).expect("일"))
            .and_then(|seconds| seconds.checked_add(minute_from_open.checked_mul(60)?))
            .expect("시각");
        Timestamp::from_parts(
            UnixSeconds::new(base),
            Nanosecond::new(0),
            OffsetSeconds::new(KST),
        )
        .expect("타임스탬프")
    }

    fn price(raw: &str) -> Price {
        Price::parse(&NumericInput::try_new(raw).expect("입력"), Currency::Krw).expect("가격")
    }

    fn ratio(raw: &str) -> Ratio {
        Ratio::parse(&NumericInput::try_new(raw).expect("입력")).expect("비율")
    }

    fn session(day: i64) -> MarketSession {
        let start = kst(day, 0);
        let end = kst(day, 4);
        MarketSession::try_new(
            start.offset_calendar_date(),
            SessionInformation::Kr {
                pre_market: None,
                regular_market: Some(
                    SessionData::try_new(TimeInterval::try_new(start, end).expect("구간"), None)
                        .expect("장"),
                ),
                after_market: None,
            },
        )
        .expect("세션")
    }

    fn calendars() -> Vec<MarketCalendar> {
        (60_i64..=68)
            .map(|day| {
                MarketCalendar::try_new(
                    session(day.checked_sub(1).expect("전일")),
                    session(day),
                    session(day.checked_add(1).expect("익일")),
                )
                .expect("달력")
            })
            .collect()
    }

    fn bar(
        instrument: &InstrumentId,
        basis: AdjustmentBasis,
        day: i64,
        minute: i64,
        ohlc: (&str, &str, &str, &str),
    ) -> Candle {
        let (period, at) = if minute == 0 {
            (CandlePeriod::Daily, kst(day, -540))
        } else {
            (CandlePeriod::Minute, kst(day, minute))
        };
        Candle::try_new(
            instrument.clone(),
            CandleTime::try_new(at, period).expect("시각"),
            PriceAdjustment::Adjusted(basis),
            Ohlcv::try_new(
                price(ohlc.0),
                price(ohlc.1),
                price(ohlc.2),
                price(ohlc.3),
                Quantity::parse(&NumericInput::try_new("10").expect("입력")).expect("수량"),
            )
            .expect("ohlcv"),
            CandleObservation::new(*basis.as_timestamp(), CandleStatus::Finalized),
        )
        .expect("봉")
    }

    fn sample_eligible(start: Timestamp) -> CostEligibleTask {
        let instrument = InstrumentId::try_new("kr-005930").expect("종목");
        let master = MasterInstrument::try_new(MasterInstrumentRow {
            listing_market: MasterCode::try_new("KOSPI").expect("시장"),
            instrument_id: instrument.clone(),
            symbol: Symbol::try_new("005930").expect("코드"),
            name: DisplayInstrumentName::try_new("샘플 종목").expect("이름"),
            security_type: MasterSecurityType::from_code(
                MasterCode::try_new("STOCK").expect("유형"),
            ),
            currency: Currency::Krw,
            listing_status: ListingStatus::Active,
            common_share: CommonShare::Common,
            korean_detail: Some(KoreanMasterDetail {
                liquidation: LiquidationTrading::Regular,
                krx: TradingSuspension::Clear,
                nxt: NxtTrading::Unsupported,
            }),
            observed_at: start,
        })
        .expect("마스터");
        let volatility = Volatility::restore_from_saved_state(SavedVolatility {
            daily: DailyVolatility::try_new(ratio("0.02")).expect("변동성"),
            instrument,
            as_of: start.offset_calendar_date(),
            adjustment_basis: AdjustmentBasis::new(start),
            samples: VolatilitySamples::try_new(60).expect("표본"),
        })
        .expect("변동성 복원");
        let reference = master.price_observation(price("100"), start).expect("관측");
        let seed_task = EstimateTask::create(
            EstimateContext::new(reference, start),
            volatility,
            Horizon::new(HorizonSelection::FewDays),
            HoursPermission::default(),
            RiskAppetite::Neutral,
        )
        .expect("과제 생성");
        CostEligibleTask::restore_from_saved_state(SavedCostEligibleTask {
            task: seed_task.saved_state(),
            cost_delta: ratio("0.01"),
        })
        .expect("비용 적합")
    }

    fn sample_record(probability: &str) -> EstimateSubmissionRecord<AiRunId, ReasoningEffort> {
        let start = kst(60, 0);
        let eligible = sample_eligible(start);
        let cal_key = CalibrationKey::new(
            CalibrationModel::new(
                ModelIdentityPart::try_new("anthropic").expect("제공자"),
                ModelIdentityPart::try_new("claude").expect("모델"),
                ModelIdentityPart::try_new("4").expect("버전"),
            ),
            Horizon::new(HorizonSelection::FewDays),
        );
        let task_id = CalibrationEstimateId::try_new("est-1").expect("ID");
        let assignments =
            EstimateAssignments::restore_from_saved_state(vec![SavedIssuedEstimateTask {
                id: task_id.clone(),
                run: AiRunId::try_new("run-1").expect("실행"),
                task: eligible.clone(),
                consumption: EstimateConsumption::Consumed,
            }])
            .expect("배정");
        let issued = assignments.lookup(&task_id).expect("발급");
        let submission = SignalSubmission::create(
            SignalTaskKey::from_task(&eligible),
            cal_key,
            AiProbability::parse(&AiProbabilityInput::try_new(probability).expect("확률 입력"))
                .expect("확률"),
            None,
            start,
        )
        .expect("제출");
        let narrative = EstimateNarrative {
            rationale: UntrustedText::try_new("rationale").expect("근거"),
            counterargument: UntrustedText::try_new("counter").expect("반론"),
        };
        let metadata = EstimateMetadata {
            effort: ReasoningEffort::High,
            cli_version: ModelIdentityPart::try_new("1.0").expect("버전"),
            prompt: EstimatePrompt {
                id: ScorecardPromptId::try_new("p1").expect("프롬프트"),
                version: ModelIdentityPart::try_new("v1").expect("버전"),
                hash: PromptHash::try_new(&"a".repeat(64)).expect("해시"),
            },
            evidence_bundle: EvidenceBundleId::try_new("eb1").expect("묶음"),
        };
        EstimateSubmissionRecord::create(issued, submission, narrative, metadata).expect("기록")
    }

    struct MemoryRepo {
        record: EstimateSubmissionRecord<AiRunId, ReasoningEffort>,
        committed: RwLock<Vec<EstimateOutcome>>,
    }

    impl MemoryRepo {
        fn new(record: EstimateSubmissionRecord<AiRunId, ReasoningEffort>) -> Self {
            Self {
                record,
                committed: RwLock::new(Vec::new()),
            }
        }

        fn first_committed(&self) -> EstimateOutcome {
            self.committed
                .read()
                .expect("읽기")
                .first()
                .cloned()
                .expect("커밋 결과")
        }
    }

    impl EstimateResolutionRepository for MemoryRepo {
        fn pending_submissions(
            &self,
        ) -> impl Future<
            Output = Result<
                Vec<EstimateSubmissionRecord<AiRunId, ReasoningEffort>>,
                SystemPortError,
            >,
        > + Send {
            std::future::ready(Ok(vec![self.record.clone()]))
        }
        fn calibration(
            &self,
            key: &CalibrationKey,
        ) -> impl Future<Output = Result<Option<ResolutionCalibration>, SystemPortError>> + Send
        {
            let calibration = Calibration::try_new(key.clone(), &[]).expect("초기 보정");
            let head = CalibrationLedgerHead::new(key.clone(), CalibrationPosition::new(0));
            let snapshot = CalibrationSnapshot::try_new(calibration, head.clone()).expect("스냅숏");
            std::future::ready(Ok(Some(ResolutionCalibration { snapshot, head })))
        }
        fn resolution(
            &self,
            _id: &CalibrationEstimateId,
        ) -> impl Future<Output = Result<Option<EstimateOutcome>, SystemPortError>> + Send {
            std::future::ready(Ok(None))
        }
        fn record_unavailable(
            &self,
            _record: &EstimateSubmissionRecord<AiRunId, ReasoningEffort>,
            _reason: ResolutionDataIssue,
        ) -> impl Future<Output = Result<ResolutionCommitOutcome, SystemPortError>> + Send {
            std::future::ready(Ok(ResolutionCommitOutcome::Committed))
        }
        fn commit_resolution(
            &self,
            _record: &EstimateSubmissionRecord<AiRunId, ReasoningEffort>,
            outcome: &EstimateOutcome,
            _previous: &ResolutionCalibration,
            _next: &Calibration,
        ) -> impl Future<Output = Result<ResolutionCommitOutcome, SystemPortError>> + Send {
            self.committed.write().expect("쓰기").push(outcome.clone());
            std::future::ready(Ok(ResolutionCommitOutcome::Committed))
        }
    }

    struct FakeMarket {
        inputs: ResolutionInputs,
        benchmark: Option<Vec<Candle>>,
    }

    impl ResolutionMarketData for FakeMarket {
        fn inputs(
            &self,
            _record: &EstimateSubmissionRecord<AiRunId, ReasoningEffort>,
            _now: Timestamp,
        ) -> impl Future<Output = Result<ResolutionInputs, ResolutionDataIssue>> + Send {
            std::future::ready(Ok(self.inputs.clone()))
        }
        fn benchmark_candles(
            &self,
            _record: &EstimateSubmissionRecord<AiRunId, ReasoningEffort>,
            _now: Timestamp,
        ) -> impl Future<Output = Option<Vec<Candle>>> + Send {
            std::future::ready(self.benchmark.clone())
        }
    }

    struct DefaultMarket(ResolutionInputs);

    impl ResolutionMarketData for DefaultMarket {
        fn inputs(
            &self,
            _record: &EstimateSubmissionRecord<AiRunId, ReasoningEffort>,
            _now: Timestamp,
        ) -> impl Future<Output = Result<ResolutionInputs, ResolutionDataIssue>> + Send {
            std::future::ready(Ok(self.0.clone()))
        }
    }

    fn is_resolved(status: &ResolutionStatus) -> bool {
        match status {
            ResolutionStatus::Resolved { .. } => true,
            ResolutionStatus::Ongoing
            | ResolutionStatus::Unavailable(_)
            | ResolutionStatus::Storage(_)
            | ResolutionStatus::Calibration(_)
            | ResolutionStatus::MissingFact
            | ResolutionStatus::AlreadyResolved
            | ResolutionStatus::Conflict => false,
        }
    }

    fn resolved_inputs(
        record: &EstimateSubmissionRecord<AiRunId, ReasoningEffort>,
        now: Timestamp,
        day61_ohlc: (&str, &str, &str, &str),
        day65_ohlc: (&str, &str, &str, &str),
    ) -> ResolutionInputs {
        let task = record.submission().task_key().task();
        let basis = AdjustmentBasis::new(now);
        let adjustment = OutcomeAdjustment::from_actions(task, basis, &[]).expect("조정");
        let id = task.volatility().instrument();
        let mut candles: Vec<_> = (1_i64..=4)
            .map(|minute| bar(id, basis, 60, minute, ("100", "100", "100", "100")))
            .collect();
        candles.push(bar(id, basis, 61, 0, day61_ohlc));
        for day in 62_i64..=64 {
            candles.push(bar(id, basis, day, 0, ("100", "100", "100", "100")));
        }
        candles.push(bar(id, basis, 65, 0, day65_ohlc));
        candles.push(bar(id, basis, 66, 0, ("100", "100", "100", "100")));
        ResolutionInputs {
            calendars: calendars(),
            adjustment,
            candles,
        }
    }

    #[test]
    fn resolve_estimates_attaches_return_summary_when_benchmark_is_available() {
        let now = kst(68, 4);
        let basis = AdjustmentBasis::new(now);
        let bench_id = InstrumentId::try_new("kr-benchmark-069500").expect("지수");
        let bench = vec![
            bar(&bench_id, basis, 60, 0, ("100", "100", "100", "100")),
            bar(&bench_id, basis, 61, 0, ("100", "102", "100", "102")),
            bar(&bench_id, basis, 65, 0, ("100", "105", "100", "105")),
        ];

        let buy_record = sample_record("70");
        let buy_repo = MemoryRepo::new(buy_record.clone());
        let buy_market = FakeMarket {
            inputs: resolved_inputs(
                &buy_record,
                now,
                ("120.018", "120.018", "120.018", "120.018"),
                ("100", "100", "100", "100"),
            ),
            benchmark: Some(bench.clone()),
        };
        let bus = EventBusBuilder::default().build();
        let buy_reports =
            block_on(ResolveEstimates::new(&buy_repo, &buy_market, &bus).execute(now))
                .expect("실행");
        assert!(is_resolved(&buy_reports[0].status));
        let summary = buy_repo
            .first_committed()
            .return_summary()
            .expect("매수 수익 요약");
        assert_eq!(summary.signal_return(), ratio("0.19742"));
        assert_eq!(summary.benchmark_return(), ratio("0.02"));
        assert_eq!(summary.excess_return(), ratio("0.17742"));

        let sell_record = sample_record("15");
        let sell_repo = MemoryRepo::new(sell_record.clone());
        let sell_market = FakeMarket {
            inputs: resolved_inputs(
                &sell_record,
                now,
                ("100", "100", "70", "80"),
                ("100", "100", "90", "90"),
            ),
            benchmark: Some(bench),
        };
        let sell_reports =
            block_on(ResolveEstimates::new(&sell_repo, &sell_market, &bus).execute(now))
                .expect("매도 실행");
        assert!(is_resolved(&sell_reports[0].status));
        let sell_summary = sell_repo
            .first_committed()
            .return_summary()
            .expect("매도 수익 요약");
        assert_eq!(sell_summary.signal_return(), ratio("0.1"));
        assert_eq!(sell_summary.benchmark_return(), ratio("-0.05"));
        assert_eq!(sell_summary.excess_return(), ratio("0.15"));
    }

    #[test]
    fn resolve_estimates_keeps_outcome_when_benchmark_is_absent_or_incomplete() {
        let now = kst(68, 4);
        let record = sample_record("70");
        let bus = EventBusBuilder::default().build();

        let default_repo = MemoryRepo::new(record.clone());
        let default_market = DefaultMarket(resolved_inputs(
            &record,
            now,
            ("100", "130", "100", "120"),
            ("100", "100", "100", "100"),
        ));
        assert_eq!(
            block_on(default_market.benchmark_candles(&record, now)),
            None
        );
        let default_reports =
            block_on(ResolveEstimates::new(&default_repo, &default_market, &bus).execute(now))
                .expect("기본 실행");
        assert!(is_resolved(&default_reports[0].status));
        assert_eq!(default_repo.first_committed().return_summary(), None);

        let empty_repo = MemoryRepo::new(record.clone());
        let empty_market = FakeMarket {
            inputs: resolved_inputs(
                &record,
                now,
                ("100", "130", "100", "120"),
                ("100", "100", "100", "100"),
            ),
            benchmark: Some(Vec::new()),
        };
        let empty_reports =
            block_on(ResolveEstimates::new(&empty_repo, &empty_market, &bus).execute(now))
                .expect("빈 벤치마크 실행");
        assert!(is_resolved(&empty_reports[0].status));
        assert_eq!(empty_repo.first_committed().return_summary(), None);
    }
}
