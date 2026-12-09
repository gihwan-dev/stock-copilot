use rust_decimal::Decimal;

use crate::estimate_return::{MinuteBarMatch, minute_bar_match};
use crate::performance_arithmetic::Number;
use crate::{
    AiProbability, Amount, BootstrapInterval, BootstrapSeed, CalendarDate, Candle, CandlePeriod,
    CandleStatus, Currency, EdgeDirection, EstimateOutcome, EstimateTask, InstrumentId,
    KnownMarket, MarketCalendar, OutcomeAdjustment, OutcomeEvidence, OutcomeFailure, OutcomeState,
    PerformanceValue, Ratio, ScorecardError, ScorecardSignalDirection, Timestamp, VirtualExit,
    VirtualExitFill, VirtualExitSignal,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct ReturnSampleCount(usize);

const MIN_RETURN_SAMPLES: ReturnSampleCount = ReturnSampleCount(30);
pub(crate) const ESTIMATE_SCORECARD_SEED: BootstrapSeed = BootstrapSeed::new(0x5eed_0254);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutcomeReturnSummary {
    signal_return: Ratio,
    benchmark_return: Ratio,
    excess_return: Ratio,
    cluster_day: CalendarDate,
}

impl OutcomeReturnSummary {
    #[must_use]
    pub const fn new(
        signal_return: Ratio,
        benchmark_return: Ratio,
        excess_return: Ratio,
        cluster_day: CalendarDate,
    ) -> Self {
        Self {
            signal_return,
            benchmark_return,
            excess_return,
            cluster_day,
        }
    }

    #[must_use]
    pub const fn signal_return(self) -> Ratio {
        self.signal_return
    }

    #[must_use]
    pub const fn benchmark_return(self) -> Ratio {
        self.benchmark_return
    }

    #[must_use]
    pub const fn excess_return(self) -> Ratio {
        self.excess_return
    }

    #[must_use]
    pub const fn cluster_day(self) -> CalendarDate {
        self.cluster_day
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScorecardReturnSummary {
    signal_return: Ratio,
    benchmark_return: Ratio,
    interval_low: Option<Ratio>,
    interval_high: Option<Ratio>,
    edge_direction: Option<EdgeDirection>,
}

impl ScorecardReturnSummary {
    #[must_use]
    pub const fn signal_return(self) -> Ratio {
        self.signal_return
    }

    #[must_use]
    pub const fn benchmark_return(self) -> Ratio {
        self.benchmark_return
    }

    #[must_use]
    pub const fn interval_low(self) -> Option<Ratio> {
        self.interval_low
    }

    #[must_use]
    pub const fn interval_high(self) -> Option<Ratio> {
        self.interval_high
    }

    #[must_use]
    pub const fn edge_direction(self) -> Option<EdgeDirection> {
        self.edge_direction
    }
}

#[derive(Debug, Clone, Copy)]
pub struct EstimateOutcomeReturnInput<'a> {
    pub task: &'a EstimateTask,
    pub direction: ScorecardSignalDirection,
    pub outcome: &'a EstimateOutcome,
    pub calendars: &'a [MarketCalendar],
    pub adjustment: &'a OutcomeAdjustment,
    pub candles: &'a [Candle],
    pub benchmark_candles: &'a [Candle],
    pub now: Timestamp,
}

#[derive(Clone, Copy)]
struct CostFactors {
    paid: Number,
    retained: Number,
}

fn cost_factors(market: KnownMarket) -> CostFactors {
    match market {
        KnownMarket::Kr => CostFactors {
            paid: Number::new(Decimal::new(100_015, 5)),
            retained: Number::new(Decimal::new(99_785, 5)),
        },
        KnownMarket::Us => CostFactors {
            paid: Number::new(Decimal::new(1_001, 3)),
            retained: Number::new(Decimal::new(9_988, 4)),
        },
    }
}

fn gross_return(entry: Amount, exit: Amount) -> Option<Ratio> {
    Number::new(exit.as_decimal())
        .div(Number::new(entry.as_decimal()))
        .and_then(|value| value.sub(Number::new(Decimal::ONE)))
        .ok()
        .map(|value| Ratio::new(value.as_decimal()))
}

fn net_buy_return(entry: Amount, exit: Amount, factors: CostFactors) -> Option<Ratio> {
    Number::new(exit.as_decimal())
        .div(Number::new(entry.as_decimal()))
        .and_then(|growth| growth.mul(factors.retained))
        .and_then(|after_sell| after_sell.div(factors.paid))
        .and_then(|after_buy| after_buy.sub(Number::new(Decimal::ONE)))
        .ok()
        .map(|value| Ratio::new(value.as_decimal()))
}

fn negate_ratio(value: Ratio) -> Ratio {
    if value.as_decimal().is_zero() {
        Ratio::new(Decimal::ZERO)
    } else {
        Ratio::new(Number::new(value.as_decimal()).neg().as_decimal())
    }
}

fn benchmark_close(
    candles: &[Candle],
    day: CalendarDate,
    currency: Currency,
) -> Option<(&InstrumentId, Amount)> {
    let mut found: Option<(&InstrumentId, Amount)> = None;
    for candle in candles {
        if candle.time().period() != CandlePeriod::Daily
            || candle.status() != CandleStatus::Finalized
            || candle.values().currency() != currency
        {
            continue;
        }
        if candle.time().date() == day {
            if found.is_some() {
                return None;
            }
            found = Some((
                candle.instrument(),
                candle.values().close().as_money().amount(),
            ));
        }
    }
    found
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DirectionalOutcome {
    signal: Ratio,
    benchmark: Ratio,
    excess: Ratio,
}

fn directional_returns(
    direction: ScorecardSignalDirection,
    market: KnownMarket,
    entry: Amount,
    exit: Amount,
    raw_benchmark_return: Ratio,
) -> Option<DirectionalOutcome> {
    let (signal, benchmark) = match direction {
        ScorecardSignalDirection::Buy => (
            net_buy_return(entry, exit, cost_factors(market))?,
            raw_benchmark_return,
        ),
        ScorecardSignalDirection::SellAvoidance => (
            negate_ratio(gross_return(entry, exit)?),
            negate_ratio(raw_benchmark_return),
        ),
    };
    let excess = Number::new(signal.as_decimal())
        .sub(Number::new(benchmark.as_decimal()))
        .ok()?;
    Some(DirectionalOutcome {
        signal,
        benchmark,
        excess: Ratio::new(excess.as_decimal()),
    })
}

fn direction_from_probabilities(
    probability: Ratio,
    base_probability: Ratio,
) -> ScorecardSignalDirection {
    if probability.as_decimal() >= base_probability.as_decimal() {
        ScorecardSignalDirection::Buy
    } else {
        ScorecardSignalDirection::SellAvoidance
    }
}

#[must_use]
pub fn estimate_outcome_direction(
    task: &EstimateTask,
    probability: AiProbability,
) -> ScorecardSignalDirection {
    direction_from_probabilities(
        Ratio::new(probability.into_probability().as_decimal()),
        Ratio::new(task.base_probability().as_decimal()),
    )
}

fn resolve_exit_fill(
    direction: ScorecardSignalDirection,
    outcome: &EstimateOutcome,
    evidence: &OutcomeEvidence,
    exit: VirtualExit,
) -> Option<VirtualExitFill> {
    match direction {
        ScorecardSignalDirection::Buy => {
            let fill = match (outcome.state(), exit) {
                (OutcomeState::Success, VirtualExit::Target(value)) => value.into_fill(),
                (
                    OutcomeState::Failure(OutcomeFailure::Stop | OutcomeFailure::Ambiguous),
                    VirtualExit::Stop(value),
                ) => value.into_fill(),
                (OutcomeState::Failure(OutcomeFailure::Expired), VirtualExit::Maturity(value)) => {
                    value.into_fill()
                }
                (
                    OutcomeState::Success
                    | OutcomeState::Failure(_)
                    | OutcomeState::Ongoing
                    | OutcomeState::Unavailable(_),
                    VirtualExit::Ongoing
                    | VirtualExit::Unavailable(_)
                    | VirtualExit::Target(_)
                    | VirtualExit::Stop(_)
                    | VirtualExit::Maturity(_),
                ) => return None,
            };
            match evidence.period() {
                Some(CandlePeriod::Minute) => {
                    match minute_bar_match(fill.moment(), evidence.at()) {
                        MinuteBarMatch::Matched => Some(fill),
                        MinuteBarMatch::Mismatched => None,
                    }
                }
                Some(CandlePeriod::Daily) | None => Some(fill),
            }
        }
        ScorecardSignalDirection::SellAvoidance => match (outcome.state(), exit) {
            (OutcomeState::Success | OutcomeState::Failure(_), VirtualExit::Maturity(value)) => {
                Some(value.into_fill())
            }
            (
                OutcomeState::Success
                | OutcomeState::Failure(_)
                | OutcomeState::Ongoing
                | OutcomeState::Unavailable(_),
                VirtualExit::Ongoing
                | VirtualExit::Unavailable(_)
                | VirtualExit::Target(_)
                | VirtualExit::Stop(_)
                | VirtualExit::Maturity(_),
            ) => None,
        },
    }
}

#[must_use]
pub fn estimate_outcome_return_summary(
    input: &EstimateOutcomeReturnInput<'_>,
) -> Option<OutcomeReturnSummary> {
    let evidence = input.outcome.evidence()?;
    if evidence.instrument() != input.task.volatility().instrument() {
        return None;
    }
    let signal = VirtualExitSignal::for_estimate_with_direction(
        input.task,
        evidence.interval().end(),
        input.direction,
    )
    .ok()?;
    let exit = crate::virtual_exit(
        &signal,
        input.calendars,
        input.adjustment,
        input.candles,
        input.now,
    );
    let fill = resolve_exit_fill(input.direction, input.outcome, evidence, exit)?;
    let currency = fill.entry().as_money().currency();
    let market = match currency {
        Currency::Krw => KnownMarket::Kr,
        Currency::Usd => KnownMarket::Us,
    };
    let entry_day = fill.entry_day();
    let exit_day = fill.exit_day();
    let (entry_bench_id, bench_entry) =
        benchmark_close(input.benchmark_candles, entry_day, currency)?;
    let raw_benchmark_return = if entry_day == exit_day {
        Ratio::new(Decimal::ZERO)
    } else {
        let (exit_bench_id, bench_exit) =
            benchmark_close(input.benchmark_candles, exit_day, currency)?;
        if entry_bench_id != exit_bench_id {
            return None;
        }
        gross_return(bench_entry, bench_exit)?
    };
    directional_returns(
        input.direction,
        market,
        fill.entry().as_money().amount(),
        fill.price().as_money().amount(),
        raw_benchmark_return,
    )
    .map(|resolved| OutcomeReturnSummary {
        signal_return: resolved.signal,
        benchmark_return: resolved.benchmark,
        excess_return: resolved.excess,
        cluster_day: entry_day,
    })
}

fn mean(
    mut values: impl Iterator<Item = Ratio>,
    count: ReturnSampleCount,
) -> Result<Ratio, ScorecardError> {
    let total = values.try_fold(Number::new(Decimal::ZERO), |sum, value| {
        sum.add(Number::new(value.as_decimal()))
    });
    total
        .and_then(|sum| sum.div(Number::new(Decimal::from(count.0))))
        .map(|value| Ratio::new(value.as_decimal()))
        .map_err(|_error| ScorecardError::Calculation)
}

pub fn summarize_scorecard_returns(
    samples: &[OutcomeReturnSummary],
    seed: BootstrapSeed,
) -> Result<Option<ScorecardReturnSummary>, ScorecardError> {
    let count = ReturnSampleCount(samples.len());
    if count < MIN_RETURN_SAMPLES {
        return Ok(None);
    }
    let signal_return = mean(samples.iter().map(|sample| sample.signal_return()), count)?;
    let benchmark_return = mean(
        samples.iter().map(|sample| sample.benchmark_return()),
        count,
    )?;
    let points: Vec<(CalendarDate, PerformanceValue)> = samples
        .iter()
        .map(|sample| {
            (
                sample.cluster_day(),
                PerformanceValue::from_number(Number::new(sample.excess_return().as_decimal())),
            )
        })
        .collect();
    let (interval_low, interval_high, edge_direction) =
        match crate::bootstrap::interval(&points, seed)
            .map_err(|_error| ScorecardError::Calculation)?
        {
            BootstrapInterval::Ready(edge) => (
                Some(Ratio::new(edge.lower().number().as_decimal())),
                Some(Ratio::new(edge.upper().number().as_decimal())),
                Some(edge.direction()),
            ),
            BootstrapInterval::InsufficientSamples | BootstrapInterval::Withheld(_, _) => {
                (None, None, None)
            }
        };
    Ok(Some(ScorecardReturnSummary {
        signal_return,
        benchmark_return,
        interval_low,
        interval_high,
        edge_direction,
    }))
}

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;

    use super::{
        CostFactors, DirectionalOutcome, EstimateOutcomeReturnInput, OutcomeReturnSummary,
        ReturnSampleCount, benchmark_close, cost_factors, direction_from_probabilities,
        directional_returns, estimate_outcome_direction, estimate_outcome_return_summary,
        gross_return, mean, negate_ratio, net_buy_return, summarize_scorecard_returns,
    };
    use crate::candle::tests::price;
    use crate::performance_arithmetic::Number;
    use crate::scorecard::{ScorecardComparisons, scorecard_calculate_with_returns};
    use crate::signal_return_contract::tests::{instant, row};
    use crate::signal_return_scenarios::tests::{calendar, task};
    use crate::{
        AdjustmentBasis, AiProbability, AiProbabilityInput, Amount, BootstrapSeed, CalendarDate,
        CalendarYear, Calibration, CalibrationEstimateId, CalibrationKey, CalibrationModel, Candle,
        CandleObservation, CandlePeriod, CandleStatus, CandleTime, Currency, DayNumber,
        EdgeDirection, EstimateContext, EstimateOutcome, EstimateTask, Horizon, HorizonSelection,
        HoursPermission, InstrumentId, KnownMarket, Market, MarketCalendar, MarketSession,
        ModelIdentityPart, MonthNumber, Nanosecond, NumericInput, OffsetSeconds, Ohlcv,
        OutcomeAdjustment, OutcomeFailure, OutcomeState, OutcomeUnavailable, Price,
        PriceAdjustment, PriceObservation, Quantity, Ratio, ResolvedOrderInstrument, RiskAppetite,
        SavedEstimateOutcome, SavedOutcomeAdjustment, SavedOutcomeEvidence, Scorecard,
        ScorecardError, ScorecardObservation, ScorecardPromptId, ScorecardSignalDirection,
        Scorecards, SessionData, SessionInformation, Symbol, TimeInterval, Timestamp,
        VirtualExitSignal,
    };

    fn date(day: u8) -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(2026),
            MonthNumber::new(5),
            DayNumber::new(day),
        )
        .expect("날짜")
    }

    fn ratio(raw: &str) -> Ratio {
        Ratio::parse(&NumericInput::try_new(raw).expect("입력")).expect("비율")
    }

    fn prob(raw: &str) -> AiProbability {
        AiProbability::parse(&AiProbabilityInput::try_new(raw).expect("확률 입력")).expect("확률")
    }

    fn us_midnight(day: i64) -> Timestamp {
        row(day)
            .date()
            .start_at_offset(OffsetSeconds::new(-18_000))
            .expect("미국 자정")
    }

    fn us_at(day: i64, minute_from_open: i64) -> Timestamp {
        let base = us_midnight(day);
        let offset = 34_200_i64
            .checked_add(minute_from_open.checked_mul(60).expect("분"))
            .expect("초");
        Timestamp::from_parts(
            crate::UnixSeconds::new(
                base.utc_seconds()
                    .as_i64()
                    .checked_add(offset)
                    .expect("미국 시각"),
            ),
            Nanosecond::new(0),
            OffsetSeconds::new(-18_000),
        )
        .expect("미국 타임스탬프")
    }

    fn bench_bar_for(
        instrument: &str,
        day: i64,
        close: &str,
        currency: Currency,
        meta: (CandlePeriod, CandleStatus),
    ) -> Candle {
        let (period, status) = meta;
        let at = match (currency, period) {
            (Currency::Krw, CandlePeriod::Daily) => instant(day, -540),
            (Currency::Usd, CandlePeriod::Daily) => us_midnight(day),
            (Currency::Krw | Currency::Usd, CandlePeriod::Minute) => us_at(day, 1),
        };
        let px = price(close, currency);
        Candle::try_new(
            InstrumentId::try_new(instrument).expect("지수 ID"),
            CandleTime::try_new(at, period).expect("봉 시각"),
            PriceAdjustment::Adjusted(AdjustmentBasis::new(at)),
            Ohlcv::try_new(
                px,
                px,
                px,
                px,
                Quantity::parse(&NumericInput::try_new("100").expect("입력")).expect("수량"),
            )
            .expect("ohlcv"),
            CandleObservation::new(at, status),
        )
        .expect("벤치마크 봉")
    }

    fn bench_bar(
        day: i64,
        close: &str,
        currency: Currency,
        period: CandlePeriod,
        status: CandleStatus,
    ) -> Candle {
        bench_bar_for("bench", day, close, currency, (period, status))
    }

    fn us_calendar(day: i64) -> MarketCalendar {
        let session = |index: i64| {
            let start = us_at(index, 0);
            let end = us_at(index, 4);
            MarketSession::try_new(
                start.offset_calendar_date(),
                SessionInformation::Us {
                    day_market: None,
                    pre_market: None,
                    regular_market: Some(
                        SessionData::try_new(
                            TimeInterval::try_new(start, end).expect("미국 구간"),
                            None,
                        )
                        .expect("미국 세션"),
                    ),
                    after_market: None,
                },
            )
            .expect("미국 장")
        };
        MarketCalendar::try_new(
            session(day.checked_sub(1).expect("전일")),
            session(day),
            session(day.checked_add(1).expect("익일")),
        )
        .expect("미국 달력")
    }

    fn us_task() -> EstimateTask {
        let original = task(0);
        let at = us_at(61, 0);
        let reference = PriceObservation::from_identified_quote_parts(
            original.volatility().instrument().clone(),
            ResolvedOrderInstrument::from_master_lookup_result(
                Symbol::try_new("AAPL").expect("코드"),
                Market::Us,
            )
            .expect("미국 종목"),
            price("100", Currency::Usd),
            at,
        )
        .expect("관측");
        EstimateTask::create(
            EstimateContext::new(reference, at),
            original.volatility().clone(),
            Horizon::new(HorizonSelection::FewDays),
            HoursPermission::default(),
            RiskAppetite::Neutral,
        )
        .expect("미국 과제")
    }

    fn us_bar(
        instrument: &InstrumentId,
        basis: AdjustmentBasis,
        day: i64,
        minute: i64,
        ohlc: (&str, &str, &str, &str),
    ) -> Candle {
        let at = us_at(day, minute);
        Candle::try_new(
            instrument.clone(),
            CandleTime::try_new(at, CandlePeriod::Minute).expect("시각"),
            PriceAdjustment::Adjusted(basis),
            Ohlcv::try_new(
                price(ohlc.0, Currency::Usd),
                price(ohlc.1, Currency::Usd),
                price(ohlc.2, Currency::Usd),
                price(ohlc.3, Currency::Usd),
                Quantity::parse(&NumericInput::try_new("10").expect("입력")).expect("수량"),
            )
            .expect("ohlcv"),
            CandleObservation::new(*basis.as_timestamp(), CandleStatus::Finalized),
        )
        .expect("미국 봉")
    }

    fn kr_bar(
        instrument: &InstrumentId,
        basis: AdjustmentBasis,
        day: i64,
        minute: i64,
        ohlc: (&str, &str, &str, &str),
    ) -> Candle {
        let (period, at) = if minute == 0 {
            (CandlePeriod::Daily, instant(day, -540))
        } else {
            (CandlePeriod::Minute, instant(day, minute))
        };
        Candle::try_new(
            instrument.clone(),
            CandleTime::try_new(at, period).expect("시각"),
            PriceAdjustment::Adjusted(basis),
            Ohlcv::try_new(
                price(ohlc.0, Currency::Krw),
                price(ohlc.1, Currency::Krw),
                price(ohlc.2, Currency::Krw),
                price(ohlc.3, Currency::Krw),
                Quantity::parse(&NumericInput::try_new("10").expect("입력")).expect("수량"),
            )
            .expect("ohlcv"),
            CandleObservation::new(*basis.as_timestamp(), CandleStatus::Finalized),
        )
        .expect("국내 봉")
    }

    fn kr_scenario_candles(
        source: &EstimateTask,
        basis: AdjustmentBasis,
        day63_ohlc: (&str, &str, &str, &str),
        day67_ohlc: (&str, &str, &str, &str),
    ) -> Vec<Candle> {
        let id = source.volatility().instrument();
        let mut candles = (1_i64..=4)
            .map(|minute| kr_bar(id, basis, 62, minute, ("100", "100", "100", "100")))
            .collect::<Vec<_>>();
        candles.push(kr_bar(id, basis, 63, 0, day63_ohlc));
        for day in 64_i64..=66 {
            candles.push(kr_bar(id, basis, day, 0, ("100", "100", "100", "100")));
        }
        candles.push(kr_bar(id, basis, 67, 0, day67_ohlc));
        candles
    }

    fn make_summary(signal: &str, bench: &str, excess: &str, day: u8) -> OutcomeReturnSummary {
        OutcomeReturnSummary::new(ratio(signal), ratio(bench), ratio(excess), date(day))
    }

    fn kr_benchmarks() -> Vec<Candle> {
        vec![
            bench_bar(
                62,
                "100",
                Currency::Krw,
                CandlePeriod::Daily,
                CandleStatus::Finalized,
            ),
            bench_bar(
                63,
                "102",
                Currency::Krw,
                CandlePeriod::Daily,
                CandleStatus::Finalized,
            ),
            bench_bar(
                67,
                "110",
                Currency::Krw,
                CandlePeriod::Daily,
                CandleStatus::Finalized,
            ),
        ]
    }

    #[test]
    fn direction_uses_exact_base_probability_boundary() {
        let source = task(0);
        let base_percent = source.base_probability().as_decimal();
        assert!(base_percent > Decimal::ZERO && base_percent < Decimal::ONE);
        assert_eq!(
            estimate_outcome_direction(&source, prob("60")),
            ScorecardSignalDirection::Buy
        );
        assert_eq!(
            estimate_outcome_direction(&source, prob("10")),
            ScorecardSignalDirection::SellAvoidance
        );
        assert_eq!(
            direction_from_probabilities(ratio("0.35"), ratio("0.35")),
            ScorecardSignalDirection::Buy
        );
        assert_eq!(
            direction_from_probabilities(ratio("0.3499"), ratio("0.35")),
            ScorecardSignalDirection::SellAvoidance
        );
    }

    struct KrFixture {
        task: EstimateTask,
        calendars: Vec<MarketCalendar>,
        now: Timestamp,
        adjustment: OutcomeAdjustment,
    }

    impl KrFixture {
        fn new() -> Self {
            let source = task(0);
            let calendars = (61_i64..=67).map(calendar).collect::<Vec<_>>();
            let now = instant(67, 4);
            let adjustment =
                OutcomeAdjustment::from_actions(&source, AdjustmentBasis::new(now), &[])
                    .expect("조정");
            Self {
                task: source,
                calendars,
                now,
                adjustment,
            }
        }

        fn evaluate(&self, candles: &[Candle], now: Timestamp) -> EstimateOutcome {
            EstimateOutcome::evaluate_with_complete_data(
                &self.task,
                &self.calendars,
                &self.adjustment,
                candles,
                now,
            )
        }

        fn summary(
            &self,
            direction: ScorecardSignalDirection,
            outcome: &EstimateOutcome,
            candles: &[Candle],
            benchmark_candles: &[Candle],
        ) -> Option<OutcomeReturnSummary> {
            estimate_outcome_return_summary(&EstimateOutcomeReturnInput {
                task: &self.task,
                direction,
                outcome,
                calendars: &self.calendars,
                adjustment: &self.adjustment,
                candles,
                benchmark_candles,
                now: self.now,
            })
        }
    }

    #[test]
    fn target_and_maturity_returns_match_exact_kr_cost_and_benchmark_excess() {
        let fixture = KrFixture::new();
        let basis = fixture.adjustment.basis();
        let benchmarks = kr_benchmarks();
        let target_candles = kr_scenario_candles(
            &fixture.task,
            basis,
            ("120.018", "120.018", "120.018", "120.018"),
            ("100", "100", "100", "100"),
        );
        let success = fixture.evaluate(&target_candles, fixture.now);
        assert_eq!(success.state(), OutcomeState::Success);
        let buy_target = fixture
            .summary(
                ScorecardSignalDirection::Buy,
                &success,
                &target_candles,
                &benchmarks,
            )
            .expect("목표 수익 요약");
        assert_eq!(buy_target.signal_return(), ratio("0.19742"));
        assert_eq!(buy_target.benchmark_return(), ratio("0.02"));
        assert_eq!(buy_target.excess_return(), ratio("0.17742"));
        assert_eq!(buy_target.cluster_day(), row(62).date());

        let maturity_candles = kr_scenario_candles(
            &fixture.task,
            basis,
            ("100", "100", "100", "100"),
            ("100", "100.015", "100", "100.015"),
        );
        let expired = fixture.evaluate(&maturity_candles, fixture.now);
        assert_eq!(
            expired.state(),
            OutcomeState::Failure(OutcomeFailure::Expired)
        );
        let buy_maturity = fixture
            .summary(
                ScorecardSignalDirection::Buy,
                &expired,
                &maturity_candles,
                &benchmarks,
            )
            .expect("만기 수익 요약");
        assert_eq!(buy_maturity.signal_return(), ratio("-0.00215"));
        assert_eq!(buy_maturity.benchmark_return(), ratio("0.1"));
        assert_eq!(buy_maturity.excess_return(), ratio("-0.10215"));
    }

    #[test]
    fn buy_stop_and_sell_avoidance_maturity_preserve_exact_cost_and_identity() {
        let fixture = KrFixture::new();
        let benchmarks = kr_benchmarks();
        let stop_candles = kr_scenario_candles(
            &fixture.task,
            fixture.adjustment.basis(),
            ("80.012", "80.012", "80.012", "80.012"),
            ("100", "105", "100", "105"),
        );
        let stopped = fixture.evaluate(&stop_candles, fixture.now);
        assert_eq!(stopped.state(), OutcomeState::Failure(OutcomeFailure::Stop));
        let buy_stop = fixture
            .summary(
                ScorecardSignalDirection::Buy,
                &stopped,
                &stop_candles,
                &benchmarks,
            )
            .expect("손절 수익 요약");
        assert_eq!(buy_stop.signal_return(), ratio("-0.20172"));
        assert_eq!(buy_stop.benchmark_return(), ratio("0.02"));
        assert_eq!(buy_stop.excess_return(), ratio("-0.22172"));

        let sell_maturity = fixture
            .summary(
                ScorecardSignalDirection::SellAvoidance,
                &stopped,
                &stop_candles,
                &benchmarks,
            )
            .expect("매도 회피 만기 종가 수익 요약");
        assert_eq!(sell_maturity.signal_return(), ratio("-0.05"));
        assert_eq!(sell_maturity.benchmark_return(), ratio("-0.1"));
        assert_eq!(sell_maturity.excess_return(), ratio("0.05"));

        let early_before_maturity = estimate_outcome_return_summary(&EstimateOutcomeReturnInput {
            task: &fixture.task,
            direction: ScorecardSignalDirection::SellAvoidance,
            outcome: &stopped,
            calendars: &fixture.calendars,
            adjustment: &fixture.adjustment,
            candles: &stop_candles[..5],
            benchmark_candles: &benchmarks,
            now: instant(63, 4),
        });
        assert_eq!(early_before_maturity, None);
    }

    #[test]
    fn buy_ambiguous_uses_stop_fill_and_matches_kr_cost() {
        let fixture = KrFixture::new();
        let basis = fixture.adjustment.basis();
        let benchmarks = kr_benchmarks();
        let id = fixture.task.volatility().instrument();
        let mut ambiguous_candles = (1_i64..=4)
            .map(|minute| kr_bar(id, basis, 62, minute, ("100", "100", "100", "100")))
            .collect::<Vec<_>>();
        ambiguous_candles.push(kr_bar(id, basis, 63, 0, ("100", "130", "70", "100")));
        ambiguous_candles.push(kr_bar(id, basis, 63, 1, ("100", "130", "70", "100")));
        for minute in 2_i64..=4 {
            ambiguous_candles.push(kr_bar(id, basis, 63, minute, ("100", "100", "100", "100")));
        }
        for day in 64_i64..=67 {
            ambiguous_candles.push(kr_bar(id, basis, day, 0, ("100", "100", "100", "100")));
        }
        let ambiguous = fixture.evaluate(&ambiguous_candles, fixture.now);
        assert_eq!(
            ambiguous.state(),
            OutcomeState::Failure(OutcomeFailure::Ambiguous)
        );
        assert_eq!(
            ambiguous.evidence().expect("근거").period(),
            Some(CandlePeriod::Minute)
        );
        let buy_ambiguous = fixture
            .summary(
                ScorecardSignalDirection::Buy,
                &ambiguous,
                &ambiguous_candles,
                &benchmarks,
            )
            .expect("모호 실패 손절 수익 요약");
        let stop_price = VirtualExitSignal::for_estimate_with_direction(
            &fixture.task,
            fixture.now,
            ScorecardSignalDirection::Buy,
        )
        .expect("매수 신호")
        .stop()
        .expect("손절가");
        let expected_signal = net_buy_return(
            fixture.task.reference().price().as_money().amount(),
            stop_price.as_money().amount(),
            cost_factors(KnownMarket::Kr),
        )
        .expect("손절 순수익");
        let expected_excess = Ratio::new(
            Number::new(expected_signal.as_decimal())
                .sub(Number::new(ratio("0.02").as_decimal()))
                .expect("초과")
                .as_decimal(),
        );
        assert!(expected_signal.as_decimal() < Decimal::ZERO);
        assert_eq!(buy_ambiguous.signal_return(), expected_signal);
        assert_eq!(buy_ambiguous.benchmark_return(), ratio("0.02"));
        assert_eq!(buy_ambiguous.excess_return(), expected_excess);
        assert_eq!(buy_ambiguous.cluster_day(), row(62).date());
    }

    #[test]
    fn sell_avoidance_with_success_outcome_waits_for_maturity_close() {
        let fixture = KrFixture::new();
        let benchmarks = kr_benchmarks();
        let success_candles = kr_scenario_candles(
            &fixture.task,
            fixture.adjustment.basis(),
            ("120.018", "120.018", "120.018", "120.018"),
            ("100", "115", "100", "115"),
        );
        let success = fixture.evaluate(&success_candles, fixture.now);
        assert_eq!(success.state(), OutcomeState::Success);
        let sell_on_success = fixture
            .summary(
                ScorecardSignalDirection::SellAvoidance,
                &success,
                &success_candles,
                &benchmarks,
            )
            .expect("성공 판정 매도 회피 만기 수익 요약");
        assert_eq!(sell_on_success.signal_return(), ratio("-0.15"));
        assert_eq!(sell_on_success.benchmark_return(), ratio("-0.1"));
        assert_eq!(sell_on_success.excess_return(), ratio("-0.05"));
        assert_eq!(sell_on_success.cluster_day(), row(62).date());
    }

    fn final_daily_bench(day: i64, close: &str, currency: Currency) -> Candle {
        bench_bar(
            day,
            close,
            currency,
            CandlePeriod::Daily,
            CandleStatus::Finalized,
        )
    }

    fn us_bench_variants() -> Vec<Candle> {
        vec![
            final_daily_bench(61, "500", Currency::Usd),
            final_daily_bench(61, "500", Currency::Krw),
            bench_bar(
                61,
                "500",
                Currency::Usd,
                CandlePeriod::Minute,
                CandleStatus::Finalized,
            ),
            bench_bar(
                61,
                "500",
                Currency::Usd,
                CandlePeriod::Daily,
                CandleStatus::InProgress,
            ),
        ]
    }

    #[test]
    fn us_same_day_exit_and_missing_benchmarks_match_exact_us_cost() {
        let source = us_task();
        let calendars = (61_i64..=67).map(us_calendar).collect::<Vec<_>>();
        let now = us_at(67, 4);
        let basis = AdjustmentBasis::new(now);
        let adjustment = OutcomeAdjustment::from_actions(&source, basis, &[]).expect("조정");
        let id = source.volatility().instrument();
        let same_day_candles = vec![
            us_bar(id, basis, 61, 1, ("120.12", "120.12", "120.12", "120.12")),
            us_bar(id, basis, 61, 2, ("120.12", "120.12", "120.12", "120.12")),
        ];
        let same_day_outcome = EstimateOutcome::evaluate_with_complete_data(
            &source,
            &calendars,
            &adjustment,
            &same_day_candles,
            now,
        );
        assert_eq!(same_day_outcome.state(), OutcomeState::Success);
        let us_bench = us_bench_variants();
        let same_day = estimate_outcome_return_summary(&EstimateOutcomeReturnInput {
            task: &source,
            direction: ScorecardSignalDirection::Buy,
            outcome: &same_day_outcome,
            calendars: &calendars,
            adjustment: &adjustment,
            candles: &same_day_candles,
            benchmark_candles: &us_bench,
            now,
        })
        .expect("당일 미국 청산");
        assert_eq!(same_day.signal_return(), ratio("0.19856"));
        assert_eq!(same_day.benchmark_return(), ratio("0"));
        assert_eq!(same_day.excess_return(), ratio("0.19856"));
        assert_eq!(
            estimate_outcome_return_summary(&EstimateOutcomeReturnInput {
                task: &source,
                direction: ScorecardSignalDirection::Buy,
                outcome: &same_day_outcome,
                calendars: &calendars,
                adjustment: &adjustment,
                candles: &same_day_candles,
                benchmark_candles: &[],
                now,
            }),
            None
        );
    }

    #[test]
    fn minute_bar_mismatch_returns_none() {
        let fixture = KrFixture::new();
        let basis = fixture.adjustment.basis();
        let id = fixture.task.volatility().instrument();
        let mut contradictory = (1_i64..=4)
            .map(|minute| kr_bar(id, basis, 62, minute, ("100", "100", "100", "100")))
            .collect::<Vec<_>>();
        contradictory.push(kr_bar(id, basis, 63, 0, ("100", "120", "80", "100")));
        contradictory.extend(
            (1_i64..=4).map(|minute| kr_bar(id, basis, 63, minute, ("100", "100", "100", "100"))),
        );
        contradictory.push(kr_bar(id, basis, 64, 0, ("100", "100", "80", "90")));
        for day in 65_i64..=67 {
            contradictory.push(kr_bar(id, basis, day, 0, ("100", "100", "100", "100")));
        }
        let mismatched_outcome =
            EstimateOutcome::restore_from_saved_state(SavedEstimateOutcome::Failure {
                evidence: SavedOutcomeEvidence {
                    instrument: id.clone(),
                    interval: TimeInterval::try_new(instant(62, 0), instant(67, 4)).expect("구간"),
                    horizon: Horizon::new(HorizonSelection::FewDays),
                    at: instant(63, 4),
                    period: Some(CandlePeriod::Minute),
                    adjustment: SavedOutcomeAdjustment {
                        instrument: id.clone(),
                        reference_at: instant(62, 0),
                        basis,
                        ratios: Vec::new(),
                    },
                },
                reason: OutcomeFailure::Stop,
            })
            .expect("모순 판정");
        assert_eq!(
            fixture.summary(
                ScorecardSignalDirection::Buy,
                &mismatched_outcome,
                &contradictory,
                &kr_benchmarks(),
            ),
            None
        );
    }

    #[test]
    fn wrong_outcome_instrument_and_mismatched_benchmarks_return_none() {
        let fixture = KrFixture::new();
        let basis = fixture.adjustment.basis();
        let target_candles = kr_scenario_candles(
            &fixture.task,
            basis,
            ("120.018", "120.018", "120.018", "120.018"),
            ("100", "100", "100", "100"),
        );
        let wrong_id = InstrumentId::try_new("other-instrument").expect("다른 종목");
        let wrong_outcome = EstimateOutcome::restore_from_saved_state(
            SavedEstimateOutcome::Success(SavedOutcomeEvidence {
                instrument: wrong_id.clone(),
                interval: TimeInterval::try_new(instant(62, 0), instant(67, 4)).expect("구간"),
                horizon: Horizon::new(HorizonSelection::FewDays),
                at: instant(63, 4),
                period: Some(CandlePeriod::Daily),
                adjustment: SavedOutcomeAdjustment {
                    instrument: wrong_id,
                    reference_at: instant(62, 0),
                    basis,
                    ratios: Vec::new(),
                },
            }),
        )
        .expect("다른 종목 판정");
        assert_eq!(
            fixture.summary(
                ScorecardSignalDirection::Buy,
                &wrong_outcome,
                &target_candles,
                &kr_benchmarks(),
            ),
            None
        );

        let success = fixture.evaluate(&target_candles, fixture.now);
        let daily_final = (CandlePeriod::Daily, CandleStatus::Finalized);
        let mixed_benchmarks = vec![
            bench_bar_for("bench-a", 62, "100", Currency::Krw, daily_final),
            bench_bar_for("bench-b", 63, "102", Currency::Krw, daily_final),
        ];
        assert_eq!(
            fixture.summary(
                ScorecardSignalDirection::Buy,
                &success,
                &target_candles,
                &mixed_benchmarks,
            ),
            None
        );
    }

    #[test]
    fn duplicate_benchmark_close_returns_none() {
        let dup_bench = vec![
            final_daily_bench(61, "500", Currency::Usd),
            final_daily_bench(61, "505", Currency::Usd),
        ];
        assert_eq!(
            benchmark_close(&dup_bench, row(61).date(), Currency::Usd),
            None
        );
    }

    #[test]
    fn non_terminal_and_missing_exit_benchmark_return_none() {
        let fixture = KrFixture::new();
        let candles = kr_scenario_candles(
            &fixture.task,
            fixture.adjustment.basis(),
            ("100", "120", "100", "110"),
            ("100", "100", "100", "100"),
        );
        let success = fixture.evaluate(&candles, fixture.now);
        let only_entry_bench = vec![bench_bar(
            62,
            "100",
            Currency::Krw,
            CandlePeriod::Daily,
            CandleStatus::Finalized,
        )];
        assert_eq!(
            fixture.summary(
                ScorecardSignalDirection::Buy,
                &success,
                &candles,
                &only_entry_bench,
            ),
            None
        );
        let unavailable = EstimateOutcome::Unavailable(OutcomeUnavailable::MissingCandles);
        assert_eq!(
            fixture.summary(
                ScorecardSignalDirection::Buy,
                &unavailable,
                &candles,
                &only_entry_bench,
            ),
            None
        );
        let ongoing = fixture.evaluate(&candles[..4], instant(62, 4));
        assert_eq!(ongoing.state(), OutcomeState::Ongoing);
        assert_eq!(
            estimate_outcome_return_summary(&EstimateOutcomeReturnInput {
                task: &fixture.task,
                direction: ScorecardSignalDirection::Buy,
                outcome: &ongoing,
                calendars: &fixture.calendars,
                adjustment: &fixture.adjustment,
                candles: &candles[..4],
                benchmark_candles: &only_entry_bench,
                now: instant(62, 4),
            }),
            None
        );
    }

    #[test]
    fn invalid_signal_and_overflow_benchmark_yield_none() {
        let fixture = KrFixture::new();
        let candles = kr_scenario_candles(
            &fixture.task,
            fixture.adjustment.basis(),
            ("100", "120", "100", "110"),
            ("100", "100", "100", "100"),
        );
        let instrument = fixture.task.volatility().instrument().clone();
        let invalid_signal = EstimateOutcome::restore_from_saved_state(
            SavedEstimateOutcome::Success(SavedOutcomeEvidence {
                instrument: instrument.clone(),
                interval: TimeInterval::try_new(instant(59, 0), instant(60, 0)).expect("구간"),
                horizon: Horizon::new(HorizonSelection::FewDays),
                at: instant(60, 0),
                period: Some(CandlePeriod::Daily),
                adjustment: SavedOutcomeAdjustment {
                    instrument,
                    reference_at: instant(59, 0),
                    basis: AdjustmentBasis::new(instant(60, 0)),
                    ratios: Vec::new(),
                },
            }),
        )
        .expect("복원");
        for direction in [
            ScorecardSignalDirection::Buy,
            ScorecardSignalDirection::SellAvoidance,
        ] {
            assert_eq!(
                fixture.summary(direction, &invalid_signal, &candles, &kr_benchmarks()),
                None
            );
        }
        let success = fixture.evaluate(&candles, fixture.now);
        let extreme_bench = vec![
            final_daily_bench(62, "0.0000000000000000000000000001", Currency::Krw),
            final_daily_bench(63, "79228162514264337593543950335", Currency::Krw),
        ];
        assert_eq!(
            fixture.summary(
                ScorecardSignalDirection::Buy,
                &success,
                &candles,
                &extreme_bench,
            ),
            None
        );
    }

    #[test]
    fn extreme_gap_return_overflow_returns_none() {
        let fixture = KrFixture::new();
        let basis = fixture.adjustment.basis();
        let at = instant(61, 0);
        let reference = PriceObservation::from_identified_quote_parts(
            fixture.task.volatility().instrument().clone(),
            fixture.task.reference().instrument().clone(),
            Price::parse(
                &NumericInput::try_new("0.0001").expect("입력"),
                Currency::Krw,
            )
            .expect("가격"),
            at,
        )
        .expect("관측");
        let tiny_task = EstimateTask::create(
            EstimateContext::new(reference, at),
            fixture.task.volatility().clone(),
            Horizon::new(HorizonSelection::FewDays),
            HoursPermission::default(),
            RiskAppetite::Neutral,
        )
        .expect("극소 과제");
        let max_price = "79228162514264337593543950335";
        let max_ohlc = (max_price, max_price, max_price, max_price);
        let id = tiny_task.volatility().instrument();
        let huge_candles = vec![
            kr_bar(id, basis, 61, 1, max_ohlc),
            kr_bar(id, basis, 62, 0, max_ohlc),
        ];
        let tiny_adj = OutcomeAdjustment::from_actions(&tiny_task, basis, &[]).expect("조정");
        let huge_outcome = EstimateOutcome::evaluate_with_complete_data(
            &tiny_task,
            &fixture.calendars,
            &tiny_adj,
            &huge_candles,
            fixture.now,
        );
        assert_eq!(huge_outcome.state(), OutcomeState::Success);
        let huge_bench = vec![
            final_daily_bench(61, "100", Currency::Krw),
            final_daily_bench(62, "100", Currency::Krw),
        ];
        assert_eq!(
            estimate_outcome_return_summary(&EstimateOutcomeReturnInput {
                task: &tiny_task,
                direction: ScorecardSignalDirection::Buy,
                outcome: &huge_outcome,
                calendars: &fixture.calendars,
                adjustment: &tiny_adj,
                candles: &huge_candles,
                benchmark_candles: &huge_bench,
                now: fixture.now,
            }),
            None
        );
    }

    #[test]
    fn negate_and_exact_market_cost_helpers_match_expected_values() {
        let zero = negate_ratio(Ratio::new(Decimal::ZERO));
        assert_eq!(zero, Ratio::new(Decimal::ZERO));
        assert!(!zero.as_decimal().is_sign_negative());
        let mut negative_zero = Decimal::ZERO;
        negative_zero.set_sign_negative(true);
        let normalized_zero = negate_ratio(Ratio::new(negative_zero));
        assert_eq!(normalized_zero, Ratio::new(Decimal::ZERO));
        assert!(!normalized_zero.as_decimal().is_sign_negative());

        assert_eq!(negate_ratio(ratio("0.15")), ratio("-0.15"));
        assert_eq!(negate_ratio(ratio("-0.15")), ratio("0.15"));
        assert_eq!(
            negate_ratio(Ratio::new(Decimal::MIN)),
            Ratio::new(Decimal::MAX)
        );
        assert_eq!(
            net_buy_return(
                Amount::new(Decimal::from(100_000_u32)),
                Amount::new(Decimal::from(100_015_u32)),
                cost_factors(KnownMarket::Kr),
            ),
            Some(ratio("-0.00215"))
        );
        assert_eq!(
            net_buy_return(
                Amount::new(Decimal::from(1_000_u32)),
                Amount::new(Decimal::from(1_001_u32)),
                cost_factors(KnownMarket::Us),
            ),
            Some(ratio("-0.0012"))
        );
    }

    #[test]
    fn gross_net_and_mean_helpers_reject_zero_divisor_and_overflow() {
        assert_eq!(
            gross_return(Amount::new(Decimal::ZERO), Amount::new(Decimal::ONE)),
            None
        );
        let factors = cost_factors(KnownMarket::Kr);
        assert_eq!(
            net_buy_return(
                Amount::new(Decimal::ZERO),
                Amount::new(Decimal::ONE),
                factors
            ),
            None
        );
        let zero_factors = CostFactors {
            paid: Number::new(Decimal::ZERO),
            retained: Number::new(Decimal::ONE),
        };
        assert_eq!(
            net_buy_return(
                Amount::new(Decimal::ONE),
                Amount::new(Decimal::ONE),
                zero_factors
            ),
            None
        );
        assert_eq!(
            mean(
                [Ratio::new(Decimal::MAX), Ratio::new(Decimal::MAX)].into_iter(),
                ReturnSampleCount(2),
            ),
            Err(ScorecardError::Calculation)
        );
    }

    #[test]
    fn directional_returns_reject_zero_and_overflow_inputs() {
        assert_eq!(
            directional_returns(
                ScorecardSignalDirection::Buy,
                KnownMarket::Kr,
                Amount::new(Decimal::ZERO),
                Amount::new(Decimal::ONE),
                ratio("0"),
            ),
            None
        );
        assert_eq!(
            directional_returns(
                ScorecardSignalDirection::Buy,
                KnownMarket::Kr,
                Amount::new(Decimal::ONE),
                Amount::new(Decimal::from(2_u32)),
                Ratio::new(Decimal::MIN),
            ),
            None
        );
        assert_eq!(
            directional_returns(
                ScorecardSignalDirection::SellAvoidance,
                KnownMarket::Us,
                Amount::new(Decimal::ZERO),
                Amount::new(Decimal::ONE),
                ratio("0"),
            ),
            None
        );
        assert_eq!(
            directional_returns(
                ScorecardSignalDirection::SellAvoidance,
                KnownMarket::Us,
                Amount::new(Decimal::from(2_u32)),
                Amount::new(Decimal::ONE),
                Ratio::new(Decimal::MAX),
            ),
            None
        );
    }

    #[test]
    fn directional_returns_preserve_sell_avoidance_identity() {
        let sell_example = directional_returns(
            ScorecardSignalDirection::SellAvoidance,
            KnownMarket::Us,
            Amount::new(Decimal::from(100_u32)),
            Amount::new(Decimal::from(105_u32)),
            ratio("0.10"),
        )
        .expect("하락 회피 예시");
        assert_eq!(
            sell_example,
            DirectionalOutcome {
                signal: ratio("-0.05"),
                benchmark: ratio("-0.10"),
                excess: ratio("0.05"),
            }
        );
        let zero_sell = directional_returns(
            ScorecardSignalDirection::SellAvoidance,
            KnownMarket::Us,
            Amount::new(Decimal::from(100_u32)),
            Amount::new(Decimal::from(100_u32)),
            ratio("0.02"),
        )
        .expect("0 수익 매도");
        assert_eq!(
            zero_sell,
            DirectionalOutcome {
                signal: ratio("0"),
                benchmark: ratio("-0.02"),
                excess: ratio("0.02"),
            }
        );
    }

    #[test]
    fn summarize_scorecard_returns_enforces_sample_threshold_date_clusters_and_edge_directions() {
        assert_eq!(
            summarize_scorecard_returns(&[], BootstrapSeed::new(7)),
            Ok(None)
        );
        let twenty_nine: Vec<_> = (1_u8..=29)
            .map(|day| make_summary("0.04", "0.01", "0.03", day))
            .collect();
        assert_eq!(
            summarize_scorecard_returns(&twenty_nine, BootstrapSeed::new(7)),
            Ok(None)
        );

        let single_cluster: Vec<_> = (0_usize..30)
            .map(|_idx| make_summary("0.04", "0.01", "0.03", 1))
            .collect();
        let single_summary = summarize_scorecard_returns(&single_cluster, BootstrapSeed::new(7))
            .expect("단일 날짜 집계")
            .expect("요약 존재");
        assert_eq!(single_summary.signal_return(), ratio("0.04"));
        assert_eq!(single_summary.benchmark_return(), ratio("0.01"));
        assert_eq!(single_summary.interval_low(), None);
        assert_eq!(single_summary.interval_high(), None);
        assert_eq!(single_summary.edge_direction(), None);

        let unconfirmed_clusters: Vec<_> = (1_u8..=30)
            .map(|day| {
                let signal = if day % 2 == 0 { "0.06" } else { "-0.02" };
                let excess = if day % 2 == 0 { "0.05" } else { "-0.03" };
                make_summary(signal, "0.01", excess, day)
            })
            .collect();
        let first = summarize_scorecard_returns(&unconfirmed_clusters, BootstrapSeed::new(42))
            .expect("다중 날짜 집계")
            .expect("요약 존재");
        let second = summarize_scorecard_returns(&unconfirmed_clusters, BootstrapSeed::new(42))
            .expect("결정론 재계산")
            .expect("요약 존재");
        assert_eq!(first, second);
        assert_eq!(first.signal_return(), ratio("0.02"));
        assert_eq!(first.benchmark_return(), ratio("0.01"));
        assert_eq!(
            first.edge_direction(),
            Some(EdgeDirection::EdgeNotConfirmed)
        );
        let low = first.interval_low().expect("하한");
        let high = first.interval_high().expect("상한");
        assert!(low.as_decimal() <= Decimal::ZERO && high.as_decimal() >= Decimal::ZERO);

        let superior_clusters: Vec<_> = (1_u8..=30)
            .map(|day| make_summary("0.05", "0.01", "0.04", day))
            .collect();
        let superior = summarize_scorecard_returns(&superior_clusters, BootstrapSeed::new(42))
            .expect("우위 집계")
            .expect("요약 존재");
        assert_eq!(superior.edge_direction(), Some(EdgeDirection::Superior));

        let inferior_clusters: Vec<_> = (1_u8..=30)
            .map(|day| make_summary("-0.03", "0.01", "-0.04", day))
            .collect();
        let inferior = summarize_scorecard_returns(&inferior_clusters, BootstrapSeed::new(42))
            .expect("열위 집계")
            .expect("요약 존재");
        assert_eq!(inferior.edge_direction(), Some(EdgeDirection::Inferior));
    }

    #[test]
    fn summarize_scorecard_returns_reports_calculation_error_on_overflow() {
        let signal_overflow: Vec<_> = (1_u8..=30)
            .map(|day| {
                OutcomeReturnSummary::new(
                    Ratio::new(Decimal::MAX),
                    ratio("0.01"),
                    ratio("0.01"),
                    date(day),
                )
            })
            .collect();
        assert_eq!(
            summarize_scorecard_returns(&signal_overflow, BootstrapSeed::new(7)),
            Err(ScorecardError::Calculation)
        );
        let bench_overflow: Vec<_> = (1_u8..=30)
            .map(|day| {
                OutcomeReturnSummary::new(
                    ratio("0.01"),
                    Ratio::new(Decimal::MAX),
                    ratio("0.01"),
                    date(day),
                )
            })
            .collect();
        assert_eq!(
            summarize_scorecard_returns(&bench_overflow, BootstrapSeed::new(7)),
            Err(ScorecardError::Calculation)
        );
        let excess_overflow: Vec<_> = (1_u8..=30)
            .map(|day| {
                OutcomeReturnSummary::new(
                    ratio("0.01"),
                    ratio("0.01"),
                    Ratio::new(Decimal::MAX),
                    date(day),
                )
            })
            .collect();
        assert_eq!(
            summarize_scorecard_returns(&excess_overflow, BootstrapSeed::new(7)),
            Err(ScorecardError::Calculation)
        );
    }

    fn test_combination_key() -> CalibrationKey {
        CalibrationKey::new(
            CalibrationModel::new(
                ModelIdentityPart::try_new("anthropic").expect("제공자"),
                ModelIdentityPart::try_new("claude").expect("모델"),
                ModelIdentityPart::try_new("4").expect("버전"),
            ),
            Horizon::new(HorizonSelection::FewDays),
        )
    }

    fn observation_for(
        key: &CalibrationKey,
        id: &str,
        instrument: &str,
        span: (Timestamp, Timestamp),
        summary: Option<OutcomeReturnSummary>,
    ) -> ScorecardObservation {
        let (start, end) = span;
        let base_outcome = EstimateOutcome::restore_from_saved_state(
            SavedEstimateOutcome::Success(SavedOutcomeEvidence {
                instrument: InstrumentId::try_new(instrument).expect("종목"),
                interval: TimeInterval::try_new(start, end).expect("구간"),
                horizon: Horizon::new(HorizonSelection::FewDays),
                at: end,
                period: Some(CandlePeriod::Daily),
                adjustment: SavedOutcomeAdjustment {
                    instrument: InstrumentId::try_new(instrument).expect("종목"),
                    reference_at: start,
                    basis: AdjustmentBasis::new(end),
                    ratios: Vec::new(),
                },
            }),
        )
        .expect("복원");
        let attached = match summary {
            Some(value) => base_outcome.with_return_summary(value).expect("수익 첨부"),
            None => base_outcome,
        };
        ScorecardObservation::try_new(
            CalibrationEstimateId::try_new(id).expect("ID"),
            key.clone(),
            ScorecardPromptId::try_new("p1").expect("프롬프트"),
            prob("65"),
            attached,
        )
        .expect("관측")
    }

    fn observation_on(
        key: &CalibrationKey,
        day: i64,
        summary: Option<OutcomeReturnSummary>,
    ) -> ScorecardObservation {
        observation_for(
            key,
            &format!("est-{day}"),
            &format!("stock-{day}"),
            (instant(day, 0), instant(day.checked_add(1).expect("끝"), 0)),
            summary,
        )
    }

    fn ready_returns(card: Option<&Scorecard>) -> Option<super::ScorecardReturnSummary> {
        match card {
            Some(Scorecard::Ready(metrics)) => metrics.returns(),
            Some(Scorecard::Pending(_)) | None => None,
        }
    }

    #[test]
    fn scorecards_calculate_withholds_returns_for_pending_and_legacy_combinations() {
        let key = test_combination_key();
        let pending_obs: Vec<_> = (10_i64..39)
            .map(|day| {
                observation_on(
                    &key,
                    day,
                    Some(OutcomeReturnSummary::new(
                        ratio("0.05"),
                        ratio("0.01"),
                        ratio("0.04"),
                        instant(day, 0).offset_calendar_date(),
                    )),
                )
            })
            .collect();
        let pending_cards = Scorecards::calculate(&pending_obs, instant(200, 0)).expect("보류");
        assert_eq!(
            pending_cards
                .select(&key)
                .expect("보류")
                .counts()
                .judged()
                .as_usize(),
            29
        );
        assert_eq!(ready_returns(pending_cards.select(&key)), None);

        let legacy_obs: Vec<_> = (10_i64..40)
            .map(|day| observation_on(&key, day, None))
            .collect();
        let legacy_cards = Scorecards::calculate(&legacy_obs, instant(200, 0)).expect("레거시");
        assert_eq!(ready_returns(legacy_cards.select(&key)), None);
    }

    #[test]
    fn scorecards_calculate_excludes_overlapping_observation_from_returns() {
        let key = test_combination_key();
        let mut ready_with_overlap: Vec<_> = (10_i64..40)
            .map(|day| {
                observation_on(
                    &key,
                    day,
                    Some(OutcomeReturnSummary::new(
                        ratio("0.05"),
                        ratio("0.01"),
                        ratio("0.04"),
                        instant(day, 0).offset_calendar_date(),
                    )),
                )
            })
            .collect();
        ready_with_overlap.push(observation_for(
            &key,
            "est-overlap",
            "stock-10",
            (instant(10, 1), instant(12, 0)),
            Some(OutcomeReturnSummary::new(
                ratio("0.95"),
                ratio("0.01"),
                ratio("0.94"),
                instant(10, 1).offset_calendar_date(),
            )),
        ));
        let ready_cards =
            Scorecards::calculate(&ready_with_overlap, instant(200, 0)).expect("준비");
        let ready_card = ready_cards.select(&key).expect("조합");
        assert_eq!(ready_card.counts().judged().as_usize(), 30);
        assert_eq!(ready_card.counts().overlapping().as_usize(), 1);
        let ready_summary = ready_returns(Some(ready_card)).expect("수익 요약");
        assert_eq!(ready_summary.signal_return(), ratio("0.05"));
        assert_eq!(ready_summary.benchmark_return(), ratio("0.01"));
        assert_eq!(ready_summary.interval_low(), Some(ratio("0.04")));
        assert_eq!(ready_summary.interval_high(), Some(ratio("0.04")));
        assert_eq!(
            ready_summary.edge_direction(),
            Some(EdgeDirection::Superior)
        );
    }

    #[test]
    fn scorecards_calculate_propagates_return_overflow_and_rejects_unavailable_attachment() {
        let key = test_combination_key();
        let overflow_obs: Vec<_> = (10_i64..40)
            .map(|day| {
                observation_on(
                    &key,
                    day,
                    Some(OutcomeReturnSummary::new(
                        Ratio::new(Decimal::MAX),
                        ratio("0.01"),
                        ratio("0.01"),
                        instant(day, 0).offset_calendar_date(),
                    )),
                )
            })
            .collect();
        assert_eq!(
            Scorecards::calculate(&overflow_obs, instant(200, 0)),
            Err(ScorecardError::Calculation)
        );
        let calibration = Calibration::try_new(key, &[]).expect("보정");
        let comparisons = ScorecardComparisons::from_trials(&[]);
        assert_eq!(
            scorecard_calculate_with_returns(
                &calibration,
                &comparisons,
                Err(ScorecardError::Calculation),
                Ok(None),
            ),
            Err(ScorecardError::Calculation)
        );
    }

    #[test]
    fn outcome_return_summary_attachment_and_stripping_respect_all_outcome_states() {
        let sample = make_summary("0.01", "0.01", "0", 1);
        let saved_evidence = SavedOutcomeEvidence {
            instrument: InstrumentId::try_new("stock-fail").expect("종목"),
            interval: TimeInterval::try_new(instant(1, 0), instant(2, 0)).expect("구간"),
            horizon: Horizon::new(HorizonSelection::FewDays),
            at: instant(2, 0),
            period: Some(CandlePeriod::Daily),
            adjustment: SavedOutcomeAdjustment {
                instrument: InstrumentId::try_new("stock-fail").expect("종목"),
                reference_at: instant(1, 0),
                basis: AdjustmentBasis::new(instant(2, 0)),
                ratios: Vec::new(),
            },
        };
        let mut success = EstimateOutcome::restore_from_saved_state(SavedEstimateOutcome::Success(
            saved_evidence.clone(),
        ))
        .expect("성공 복원");
        success.attach_return_summary(sample);
        assert_eq!(success.return_summary(), Some(sample));
        assert_eq!(success.without_return_summary().return_summary(), None);

        let mut failed = EstimateOutcome::restore_from_saved_state(SavedEstimateOutcome::Failure {
            evidence: saved_evidence.clone(),
            reason: OutcomeFailure::Stop,
        })
        .expect("실패 복원");
        assert_eq!(failed.return_summary(), None);
        failed.attach_return_summary(sample);
        assert_eq!(failed.return_summary(), Some(sample));
        assert_eq!(failed.without_return_summary().return_summary(), None);
        let failed_with_summary = failed
            .without_return_summary()
            .with_return_summary(sample)
            .expect("실패 첨부");
        assert_eq!(failed_with_summary.return_summary(), Some(sample));

        let mut ongoing = EstimateOutcome::restore_from_saved_state(SavedEstimateOutcome::Ongoing(
            saved_evidence,
        ))
        .expect("진행 중 복원");
        assert_eq!(ongoing.return_summary(), None);
        ongoing.attach_return_summary(sample);
        assert_eq!(ongoing.return_summary(), None);
        assert_eq!(ongoing.without_return_summary(), ongoing);
        assert_eq!(
            ongoing.with_return_summary(sample),
            Err(OutcomeUnavailable::MissingCandles)
        );

        let mut unavailable = EstimateOutcome::Unavailable(OutcomeUnavailable::MissingCandles);
        unavailable.attach_return_summary(sample);
        assert_eq!(unavailable.return_summary(), None);
        assert_eq!(unavailable.without_return_summary(), unavailable);
        assert_eq!(
            unavailable.with_return_summary(sample),
            Err(OutcomeUnavailable::MissingCandles)
        );
    }
}
