use std::sync::atomic::{AtomicUsize, Ordering};

use application::resolve_estimates::{ResolutionDataIssue, ResolutionInputs, ResolutionMarketData};
use application::{AiRunId, PortError, ReasoningEffort};
use domain::{
    AiProbability, AiProbabilityInput, CalibrationEstimateId, CalibrationKey, CalibrationModel,
    Candle, CandleObservation, CandlePeriod, CandleStatus, CandleTime, Currency,
    EstimateAssignments, EstimateConsumption, EstimateMetadata, EstimateNarrative, EstimatePrompt,
    EstimateSubmissionRecord, EvidenceBundleId, Horizon, HorizonSelection, ModelIdentityPart,
    Nanosecond, NumericInput, OffsetSeconds, Ohlcv, Price, PriceAdjustment, PromptHash, Quantity,
    QuoteInstrument, SavedIssuedEstimateTask, ScorecardPromptId, SignalSubmission, SignalTaskKey,
    TimeInterval, Timestamp, UnixSeconds, UntrustedText,
};

use super::{EstimateResolutionData, ResolutionReads};
use crate::holdings_link::InstrumentDirectory;
use crate::ipc::state::BoxFuture;

fn kst(day: i64, minute_from_open: i64) -> Timestamp {
    let seconds = day
        .checked_mul(86_400)
        .and_then(|total| total.checked_add(minute_from_open.checked_mul(60)?))
        .expect("시각");
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("타임스탬프")
}

fn sample_record() -> EstimateSubmissionRecord<AiRunId, ReasoningEffort> {
    let eligible = testkit_ports::estimate_fixtures::sample_cost_eligible_task().expect("표본");
    let start = eligible.task().reference().observed_at();
    let cal_key = CalibrationKey::new(
        CalibrationModel::new(
            ModelIdentityPart::try_new("anthropic").expect("제공자"),
            ModelIdentityPart::try_new("claude").expect("모델"),
            ModelIdentityPart::try_new("4").expect("버전"),
        ),
        Horizon::new(HorizonSelection::FewDays),
    );
    let task_id = CalibrationEstimateId::try_new("bench-est-1").expect("ID");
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
        AiProbability::parse(&AiProbabilityInput::try_new("70").expect("확률 입력")).expect("확률"),
        None,
        start,
    )
    .expect("제출");
    EstimateSubmissionRecord::create(
        issued,
        submission,
        EstimateNarrative {
            rationale: UntrustedText::try_new("근거").expect("근거"),
            counterargument: UntrustedText::try_new("반론").expect("반론"),
        },
        EstimateMetadata {
            effort: ReasoningEffort::High,
            cli_version: ModelIdentityPart::try_new("1.0").expect("버전"),
            prompt: EstimatePrompt {
                id: ScorecardPromptId::try_new("p1").expect("프롬프트"),
                version: ModelIdentityPart::try_new("v1").expect("버전"),
                hash: PromptHash::try_new(&"a".repeat(64)).expect("해시"),
            },
            evidence_bundle: EvidenceBundleId::try_new("eb1").expect("묶음"),
        },
    )
    .expect("기록")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DailyBehavior {
    Succeed,
    Fail,
}

struct FakeReads {
    behavior: DailyBehavior,
    daily_calls: AtomicUsize,
}

impl FakeReads {
    fn new(behavior: DailyBehavior) -> Self {
        Self {
            behavior,
            daily_calls: AtomicUsize::new(0),
        }
    }
}

impl ResolutionReads for FakeReads {
    fn inputs<'a>(
        &'a self,
        _record: &'a EstimateSubmissionRecord<AiRunId, ReasoningEffort>,
        _now: Timestamp,
    ) -> BoxFuture<'a, Result<ResolutionInputs, ResolutionDataIssue>> {
        Box::pin(async {
            Err(ResolutionDataIssue::Read(PortError::new(
                application::ReadEndpoint::Candles,
                application::HttpStatus::NotReceived,
                application::PortErrorKind::Unavailable {
                    cause: application::UnavailableCause::Network,
                    retry: application::RetryDelay::Unknown,
                },
            )))
        })
    }

    fn daily_candles<'a>(
        &'a self,
        instrument: &'a QuoteInstrument,
        window: TimeInterval,
        adjustment: PriceAdjustment,
    ) -> BoxFuture<'a, Result<Vec<Candle>, PortError>> {
        let _prev = self.daily_calls.fetch_add(1, Ordering::SeqCst);
        let behavior = self.behavior;
        let symbol = instrument.saved_state().symbol;
        let id = instrument.saved_state().instrument_id;
        let at = kst(61, -540);
        let observed = window.end();
        Box::pin(async move {
            if behavior == DailyBehavior::Fail {
                return Err(PortError::new(
                    application::ReadEndpoint::Candles,
                    application::HttpStatus::NotReceived,
                    application::PortErrorKind::Unavailable {
                        cause: application::UnavailableCause::Network,
                        retry: application::RetryDelay::Unknown,
                    },
                ));
            }
            assert_eq!(symbol.as_str(), "069500");
            let px = Price::parse(
                &NumericInput::try_new("30000").expect("입력"),
                Currency::Krw,
            )
            .expect("가격");
            let bar = Candle::try_new(
                id,
                CandleTime::try_new(at, CandlePeriod::Daily).expect("시각"),
                adjustment,
                Ohlcv::try_new(
                    px,
                    px,
                    px,
                    px,
                    Quantity::parse(&NumericInput::try_new("100").expect("입력")).expect("수량"),
                )
                .expect("ohlcv"),
                CandleObservation::new(observed, CandleStatus::Finalized),
            )
            .expect("봉");
            Ok(vec![bar])
        })
    }
}

#[test]
fn estimate_resolution_data_fetches_and_caches_benchmark_daily_candles() {
    let reads = FakeReads::new(DailyBehavior::Succeed);
    let data = EstimateResolutionData::new(&reads, InstrumentDirectory::default());
    let record = sample_record();
    let now = kst(75, 0);
    let first = tauri::async_runtime::block_on(data.benchmark_candles(&record, now))
        .expect("벤치마크 일봉");
    assert_eq!(first.len(), 1);
    let second = tauri::async_runtime::block_on(data.benchmark_candles(&record, now))
        .expect("캐시된 벤치마크 일봉");
    assert_eq!(second, first);
    assert_eq!(reads.daily_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn estimate_resolution_data_returns_none_when_benchmark_read_fails() {
    let reads = FakeReads::new(DailyBehavior::Fail);
    let data = EstimateResolutionData::new(&reads, InstrumentDirectory::default());
    let record = sample_record();
    let now = kst(75, 0);
    let result = tauri::async_runtime::block_on(data.benchmark_candles(&record, now));
    assert_eq!(result, None);
}
