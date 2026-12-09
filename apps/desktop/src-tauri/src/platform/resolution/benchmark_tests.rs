use std::sync::atomic::{AtomicUsize, Ordering};

use application::resolve_estimates::{ResolutionDataIssue, ResolutionInputs, ResolutionMarketData};
use application::{AiRunId, PortError, ReasoningEffort};
use domain::{
    AdjustmentBasis, AiProbability, AiProbabilityInput, CalibrationEstimateId, CalibrationKey,
    CalibrationModel, Candle, CandleObservation, CandlePeriod, CandleStatus, CandleTime,
    CommonShare, CostEligibleTask, Currency, DailyVolatility, DisplayInstrumentName,
    EstimateAssignments, EstimateConsumption, EstimateContext, EstimateMetadata, EstimateNarrative,
    EstimatePrompt, EstimateSubmissionRecord, EstimateTask, EvidenceBundleId, Horizon,
    HorizonSelection, HoursPermission, InstrumentId, KnownMarket, ListingStatus, MasterCode,
    MasterInstrument, MasterInstrumentRow, MasterSecurityType, ModelIdentityPart, Nanosecond,
    NumericInput, OffsetSeconds, Ohlcv, Price, PriceAdjustment, PromptHash, Quantity,
    QuoteInstrument, Ratio, RiskAppetite, SavedCostEligibleTask, SavedIssuedEstimateTask,
    SavedVolatility, ScorecardPromptId, SignalSubmission, SignalTaskKey, Symbol, TimeInterval,
    Timestamp, UnixSeconds, UntrustedText, Volatility, VolatilitySamples,
};

use super::{EstimateResolutionData, ResolutionReads};
use crate::holdings_link::InstrumentDirectory;
use crate::ipc::state::BoxFuture;

fn ts_with_offset(day: i64, minute_from_open: i64, offset: i32) -> Timestamp {
    let seconds = 1_767_225_600_i64
        .checked_add(day.checked_mul(86_400).expect("일"))
        .and_then(|total| total.checked_add(minute_from_open.checked_mul(60)?))
        .expect("시각");
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(offset),
    )
    .expect("타임스탬프")
}

fn kst(day: i64, minute_from_open: i64) -> Timestamp {
    ts_with_offset(day, minute_from_open, 32_400)
}

fn est(day: i64, minute_from_open: i64) -> Timestamp {
    ts_with_offset(day, minute_from_open, -18_000)
}

fn wrap_record(
    eligible: &CostEligibleTask,
    id: &str,
) -> EstimateSubmissionRecord<AiRunId, ReasoningEffort> {
    let start = eligible.task().reference().observed_at();
    let cal_key = CalibrationKey::new(
        CalibrationModel::new(
            ModelIdentityPart::try_new("anthropic").expect("제공자"),
            ModelIdentityPart::try_new("claude").expect("모델"),
            ModelIdentityPart::try_new("4").expect("버전"),
        ),
        Horizon::new(HorizonSelection::FewDays),
    );
    let task_id = CalibrationEstimateId::try_new(id).expect("ID");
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
        SignalTaskKey::from_task(eligible),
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

fn sample_kr_record() -> EstimateSubmissionRecord<AiRunId, ReasoningEffort> {
    let eligible = testkit_ports::estimate_fixtures::sample_cost_eligible_task().expect("표본");
    wrap_record(&eligible, "bench-est-kr-1")
}

fn sample_us_record() -> EstimateSubmissionRecord<AiRunId, ReasoningEffort> {
    let start = est(60, 0);
    let instrument = InstrumentId::try_new("us-aapl").expect("종목");
    let master = MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new("NASDAQ").expect("시장"),
        instrument_id: instrument.clone(),
        symbol: Symbol::try_new("AAPL").expect("코드"),
        name: DisplayInstrumentName::try_new("Apple").expect("이름"),
        security_type: MasterSecurityType::from_code(MasterCode::try_new("STOCK").expect("유형")),
        currency: Currency::Usd,
        listing_status: ListingStatus::Active,
        common_share: CommonShare::Common,
        korean_detail: None,
        observed_at: start,
    })
    .expect("미국 마스터");
    let reference = master
        .price_observation(
            Price::parse(&NumericInput::try_new("200").expect("입력"), Currency::Usd)
                .expect("가격"),
            start,
        )
        .expect("관측");
    let volatility = Volatility::restore_from_saved_state(SavedVolatility {
        daily: DailyVolatility::try_new(
            Ratio::parse(&NumericInput::try_new("0.02").expect("입력")).expect("비율"),
        )
        .expect("변동성"),
        instrument,
        as_of: start.offset_calendar_date(),
        adjustment_basis: AdjustmentBasis::new(start),
        samples: VolatilitySamples::try_new(60).expect("표본"),
    })
    .expect("변동성 복원");
    let task = EstimateTask::create(
        EstimateContext::new(reference, start),
        volatility,
        Horizon::new(HorizonSelection::FewDays),
        HoursPermission::default(),
        RiskAppetite::Neutral,
    )
    .expect("미국 과제");
    let eligible = CostEligibleTask::restore_from_saved_state(SavedCostEligibleTask {
        task: task.saved_state(),
        cost_delta: Ratio::parse(&NumericInput::try_new("0.01").expect("입력")).expect("비용"),
    })
    .expect("비용 적합");
    wrap_record(&eligible, "bench-est-us-1")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DailyBehavior {
    Succeed,
    Fail,
}

struct FakeReads {
    behavior: DailyBehavior,
    expected_market: KnownMarket,
    daily_calls: AtomicUsize,
}

impl FakeReads {
    fn new(behavior: DailyBehavior, expected_market: KnownMarket) -> Self {
        Self {
            behavior,
            expected_market,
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
        let expected_market = self.expected_market;
        let saved = instrument.saved_state();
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
            let (expected_symbol, expected_currency, raw_price, at) = match expected_market {
                KnownMarket::Kr => ("069500", Currency::Krw, "30000", kst(61, -540)),
                KnownMarket::Us => ("SPY", Currency::Usd, "500", est(61, 300)),
            };
            assert_eq!(saved.market, expected_market);
            assert_eq!(saved.symbol.as_str(), expected_symbol);
            assert_eq!(saved.currency, expected_currency);
            let px = Price::parse(
                &NumericInput::try_new(raw_price).expect("입력"),
                expected_currency,
            )
            .expect("가격");
            let bar = Candle::try_new(
                saved.instrument_id,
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
fn estimate_resolution_data_caches_kr_benchmark_per_as_of_day() {
    let reads = FakeReads::new(DailyBehavior::Succeed, KnownMarket::Kr);
    let data = EstimateResolutionData::new(&reads, InstrumentDirectory::default());
    let record = sample_kr_record();
    let day_one = kst(75, 0);
    let first = tauri::async_runtime::block_on(data.benchmark_candles(&record, day_one))
        .expect("벤치마크 일봉");
    assert_eq!(first.len(), 1);
    let second = tauri::async_runtime::block_on(data.benchmark_candles(&record, day_one))
        .expect("캐시된 벤치마크 일봉");
    assert_eq!(second, first);
    assert_eq!(reads.daily_calls.load(Ordering::SeqCst), 1);

    let day_two = kst(76, 0);
    let refreshed = tauri::async_runtime::block_on(data.benchmark_candles(&record, day_two))
        .expect("다음 날 벤치마크 일봉");
    assert_eq!(refreshed.len(), 1);
    assert_eq!(reads.daily_calls.load(Ordering::SeqCst), 2);
}

#[test]
fn estimate_resolution_data_caches_benchmark_failure_within_same_day() {
    let reads = FakeReads::new(DailyBehavior::Fail, KnownMarket::Kr);
    let data = EstimateResolutionData::new(&reads, InstrumentDirectory::default());
    let record = sample_kr_record();
    let now = kst(75, 0);
    assert_eq!(
        tauri::async_runtime::block_on(data.benchmark_candles(&record, now)),
        None
    );
    assert_eq!(
        tauri::async_runtime::block_on(data.benchmark_candles(&record, now)),
        None
    );
    assert_eq!(reads.daily_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn estimate_resolution_data_fetches_and_caches_us_spy_benchmark() {
    let reads = FakeReads::new(DailyBehavior::Succeed, KnownMarket::Us);
    let data = EstimateResolutionData::new(&reads, InstrumentDirectory::default());
    let record = sample_us_record();
    let now = est(75, 0);
    let first = tauri::async_runtime::block_on(data.benchmark_candles(&record, now))
        .expect("미국 SPY 벤치마크 일봉");
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].values().currency(), Currency::Usd);
    let second = tauri::async_runtime::block_on(data.benchmark_candles(&record, now))
        .expect("캐시된 미국 SPY 벤치마크 일봉");
    assert_eq!(second, first);
    assert_eq!(reads.daily_calls.load(Ordering::SeqCst), 1);
}
