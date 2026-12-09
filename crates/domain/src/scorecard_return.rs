use rust_decimal::Decimal;

use crate::performance_arithmetic::Number;
use crate::{
    AiProbability, Amount, BootstrapInterval, BootstrapSeed, CalendarDate, Candle, CandlePeriod,
    CandleStatus, Currency, EstimateOutcome, EstimateTask, KnownMarket, MarketCalendar,
    OutcomeAdjustment, OutcomeFailure, OutcomeState, PerformanceValue, Ratio, ScorecardError,
    ScorecardSignalDirection, Timestamp, VirtualExit, VirtualExitSignal,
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

fn benchmark_close(candles: &[Candle], day: CalendarDate, currency: Currency) -> Option<Amount> {
    let mut found: Option<Amount> = None;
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
            found = Some(candle.values().close().as_money().amount());
        }
    }
    found
}

fn directional_returns(
    direction: ScorecardSignalDirection,
    market: KnownMarket,
    entry: Amount,
    exit: Amount,
    benchmark_return: Ratio,
) -> Option<(Ratio, Ratio)> {
    let bench_num = Number::new(benchmark_return.as_decimal());
    match direction {
        ScorecardSignalDirection::Buy => {
            let net = net_buy_return(entry, exit, cost_factors(market))?;
            let excess = Number::new(net.as_decimal()).sub(bench_num).ok()?;
            Some((net, Ratio::new(excess.as_decimal())))
        }
        ScorecardSignalDirection::SellAvoidance => {
            let asset = gross_return(entry, exit)?;
            let avoided = negate_ratio(asset);
            let excess = bench_num.sub(Number::new(asset.as_decimal())).ok()?;
            Some((avoided, Ratio::new(excess.as_decimal())))
        }
    }
}

#[must_use]
pub fn estimate_outcome_direction(
    task: &EstimateTask,
    probability: AiProbability,
) -> ScorecardSignalDirection {
    if probability.into_probability().as_decimal() >= task.base_probability().as_decimal() {
        ScorecardSignalDirection::Buy
    } else {
        ScorecardSignalDirection::SellAvoidance
    }
}

#[must_use]
pub fn estimate_outcome_return_summary(
    input: &EstimateOutcomeReturnInput<'_>,
) -> Option<OutcomeReturnSummary> {
    let evidence = input.outcome.evidence()?;
    let signal = VirtualExitSignal::for_estimate(input.task, evidence.interval().end()).ok()?;
    let exit = crate::virtual_exit(
        &signal,
        input.calendars,
        input.adjustment,
        input.candles,
        input.now,
    );
    let fill = match (input.outcome.state(), exit) {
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
    let currency = fill.entry().as_money().currency();
    let market = match currency {
        Currency::Krw => KnownMarket::Kr,
        Currency::Usd => KnownMarket::Us,
    };
    let entry_day = fill.entry_day();
    let exit_day = fill.exit_day();
    let bench_entry = benchmark_close(input.benchmark_candles, entry_day, currency)?;
    let benchmark_return = if entry_day == exit_day {
        Ratio::new(Decimal::ZERO)
    } else {
        let bench_exit = benchmark_close(input.benchmark_candles, exit_day, currency)?;
        gross_return(bench_entry, bench_exit)?
    };
    directional_returns(
        input.direction,
        market,
        fill.entry().as_money().amount(),
        fill.price().as_money().amount(),
        benchmark_return,
    )
    .map(|(signal_return, excess_return)| OutcomeReturnSummary {
        signal_return,
        benchmark_return,
        excess_return,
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
    let (interval_low, interval_high) = match crate::bootstrap::interval(&points, seed)
        .map_err(|_error| ScorecardError::Calculation)?
    {
        BootstrapInterval::Ready(edge) => (
            Some(Ratio::new(edge.lower().number().as_decimal())),
            Some(Ratio::new(edge.upper().number().as_decimal())),
        ),
        BootstrapInterval::InsufficientSamples | BootstrapInterval::Withheld(_, _) => (None, None),
    };
    Ok(Some(ScorecardReturnSummary {
        signal_return,
        benchmark_return,
        interval_low,
        interval_high,
    }))
}

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;

    use super::{
        CostFactors, EstimateOutcomeReturnInput, OutcomeReturnSummary, ReturnSampleCount,
        benchmark_close, cost_factors, directional_returns, estimate_outcome_direction,
        estimate_outcome_return_summary, gross_return, mean, negate_ratio, net_buy_return,
        summarize_scorecard_returns,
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
        EstimateContext, EstimateOutcome, EstimateTask, Horizon, HorizonSelection, HoursPermission,
        InstrumentId, KnownMarket, Market, MarketCalendar, MarketSession, ModelIdentityPart,
        MonthNumber, Nanosecond, NumericInput, OffsetSeconds, Ohlcv, OutcomeAdjustment,
        OutcomeFailure, OutcomeState, OutcomeUnavailable, Price, PriceAdjustment, PriceObservation,
        Quantity, Ratio, ResolvedOrderInstrument, RiskAppetite, SavedEstimateOutcome,
        SavedOutcomeAdjustment, SavedOutcomeEvidence, Scorecard, ScorecardError,
        ScorecardObservation, ScorecardPromptId, ScorecardSignalDirection, Scorecards, SessionData,
        SessionInformation, Symbol, TimeInterval, Timestamp,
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

    fn bench_bar(
        day: i64,
        close: &str,
        currency: Currency,
        period: CandlePeriod,
        status: CandleStatus,
    ) -> Candle {
        let at = match (currency, period) {
            (Currency::Krw, CandlePeriod::Daily) => instant(day, -540),
            (Currency::Usd, CandlePeriod::Daily) => us_midnight(day),
            (Currency::Krw | Currency::Usd, CandlePeriod::Minute) => us_at(day, 1),
        };
        let px = price(close, currency);
        Candle::try_new(
            InstrumentId::try_new("bench").expect("지수 ID"),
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
        day67_close: &str,
    ) -> Vec<Candle> {
        let id = source.volatility().instrument();
        let mut candles = (1_i64..=4)
            .map(|minute| kr_bar(id, basis, 62, minute, ("100", "100", "100", "100")))
            .collect::<Vec<_>>();
        candles.push(kr_bar(id, basis, 63, 0, day63_ohlc));
        for day in 64_i64..=66 {
            candles.push(kr_bar(id, basis, day, 0, ("100", "100", "100", "100")));
        }
        candles.push(kr_bar(
            id,
            basis,
            67,
            0,
            ("100", day67_close, "100", day67_close),
        ));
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
                "105",
                Currency::Krw,
                CandlePeriod::Daily,
                CandleStatus::Finalized,
            ),
        ]
    }

    #[test]
    fn direction_uses_base_probability_boundary() {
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
    fn target_and_maturity_returns_match_buy_cost_and_benchmark_excess() {
        let fixture = KrFixture::new();
        let basis = fixture.adjustment.basis();
        let benchmarks = kr_benchmarks();
        let target_candles =
            kr_scenario_candles(&fixture.task, basis, ("100", "120", "100", "110"), "100");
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
        assert!(buy_target.signal_return().as_decimal() > Decimal::ZERO);
        assert_eq!(buy_target.benchmark_return(), ratio("0.02"));
        assert_eq!(
            buy_target.excess_return().as_decimal(),
            Number::new(buy_target.signal_return().as_decimal())
                .sub(Number::new(buy_target.benchmark_return().as_decimal()))
                .expect("초과")
                .as_decimal()
        );
        assert_eq!(buy_target.cluster_day(), row(62).date());

        let maturity_candles =
            kr_scenario_candles(&fixture.task, basis, ("100", "100", "100", "100"), "100.1");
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
        assert_eq!(buy_maturity.benchmark_return(), ratio("0.05"));
        assert!(buy_maturity.excess_return().as_decimal() < Decimal::ZERO);
    }

    #[test]
    fn stop_returns_preserve_sign_for_buy_and_sell_avoidance() {
        let fixture = KrFixture::new();
        let benchmarks = kr_benchmarks();
        let stop_candles = kr_scenario_candles(
            &fixture.task,
            fixture.adjustment.basis(),
            ("100", "100", "80", "90"),
            "100",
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
        assert!(buy_stop.signal_return().as_decimal() < Decimal::ZERO);
        assert!(buy_stop.excess_return().as_decimal() < buy_stop.signal_return().as_decimal());

        let sell_stop = fixture
            .summary(
                ScorecardSignalDirection::SellAvoidance,
                &stopped,
                &stop_candles,
                &benchmarks,
            )
            .expect("매도 하락 수익 요약");
        assert!(sell_stop.signal_return().as_decimal() > Decimal::ZERO);
        assert_eq!(sell_stop.benchmark_return(), ratio("0.02"));
        assert!(sell_stop.excess_return().as_decimal() > sell_stop.signal_return().as_decimal());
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
    fn us_same_day_exit_and_missing_benchmarks_behave_safely() {
        let source = us_task();
        let calendars = (61_i64..=67).map(us_calendar).collect::<Vec<_>>();
        let now = us_at(67, 4);
        let basis = AdjustmentBasis::new(now);
        let adjustment = OutcomeAdjustment::from_actions(&source, basis, &[]).expect("조정");
        let id = source.volatility().instrument();
        let same_day_candles = vec![
            us_bar(id, basis, 61, 1, ("100", "125", "100", "120")),
            us_bar(id, basis, 61, 2, ("120", "120", "120", "120")),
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
        assert_eq!(same_day.benchmark_return(), ratio("0"));
        assert!(same_day.signal_return().as_decimal() > Decimal::ZERO);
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
            "100",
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
    fn invalid_signal_and_overflow_benchmark_or_return_yield_none() {
        let fixture = KrFixture::new();
        let candles = kr_scenario_candles(
            &fixture.task,
            fixture.adjustment.basis(),
            ("100", "120", "100", "110"),
            "100",
        );
        let success = fixture.evaluate(&candles, fixture.now);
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
        assert_eq!(
            fixture.summary(
                ScorecardSignalDirection::Buy,
                &invalid_signal,
                &candles,
                &kr_benchmarks(),
            ),
            None
        );
        let extreme_bench = vec![
            bench_bar(
                62,
                "0.0000000000000000000000000001",
                Currency::Krw,
                CandlePeriod::Daily,
                CandleStatus::Finalized,
            ),
            bench_bar(
                63,
                "79228162514264337593543950335",
                Currency::Krw,
                CandlePeriod::Daily,
                CandleStatus::Finalized,
            ),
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
    fn negate_gross_and_net_helpers_cover_zero_and_overflow_edges() {
        assert_eq!(
            negate_ratio(Ratio::new(Decimal::ZERO)),
            Ratio::new(Decimal::ZERO)
        );
        assert_eq!(negate_ratio(ratio("0.15")), ratio("-0.15"));
        assert_eq!(negate_ratio(ratio("-0.15")), ratio("0.15"));
        assert_eq!(
            negate_ratio(Ratio::new(Decimal::MIN)),
            Ratio::new(Decimal::MAX)
        );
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
    fn directional_returns_cover_overflow_and_zero_sell_edges() {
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
                Amount::new(Decimal::ONE),
                Amount::new(Decimal::from(2_u32)),
                Ratio::new(Decimal::MIN),
            ),
            None
        );
        let zero_sell = directional_returns(
            ScorecardSignalDirection::SellAvoidance,
            KnownMarket::Us,
            Amount::new(Decimal::from(100_u32)),
            Amount::new(Decimal::from(100_u32)),
            ratio("0.02"),
        )
        .expect("0 수익 매도");
        assert_eq!(zero_sell, (ratio("0"), ratio("0.02")));
    }

    #[test]
    fn summarize_scorecard_returns_enforces_sample_threshold_and_date_clusters() {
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

        let thirty_clusters: Vec<_> = (1_u8..=30)
            .map(|day| {
                let signal = if day % 2 == 0 { "0.06" } else { "-0.02" };
                let excess = if day % 2 == 0 { "0.05" } else { "-0.03" };
                make_summary(signal, "0.01", excess, day)
            })
            .collect();
        let first = summarize_scorecard_returns(&thirty_clusters, BootstrapSeed::new(42))
            .expect("다중 날짜 집계")
            .expect("요약 존재");
        let second = summarize_scorecard_returns(&thirty_clusters, BootstrapSeed::new(42))
            .expect("결정론 재계산")
            .expect("요약 존재");
        assert_eq!(first, second);
        assert_eq!(first.signal_return(), ratio("0.02"));
        assert_eq!(first.benchmark_return(), ratio("0.01"));
        let low = first.interval_low().expect("하한");
        let high = first.interval_high().expect("상한");
        assert!(low.as_decimal() <= high.as_decimal());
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

    fn observation_on(
        key: &CalibrationKey,
        day: i64,
        summary: Option<OutcomeReturnSummary>,
    ) -> ScorecardObservation {
        let start = instant(day, 0);
        let end = instant(day.checked_add(1).expect("끝"), 0);
        let base_outcome = EstimateOutcome::restore_from_saved_state(
            SavedEstimateOutcome::Success(SavedOutcomeEvidence {
                instrument: InstrumentId::try_new(&format!("stock-{day}")).expect("종목"),
                interval: TimeInterval::try_new(start, end).expect("구간"),
                horizon: Horizon::new(HorizonSelection::FewDays),
                at: end,
                period: Some(CandlePeriod::Daily),
                adjustment: SavedOutcomeAdjustment {
                    instrument: InstrumentId::try_new(&format!("stock-{day}")).expect("종목"),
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
            CalibrationEstimateId::try_new(&format!("est-{day}")).expect("ID"),
            key.clone(),
            ScorecardPromptId::try_new("p1").expect("프롬프트"),
            prob("65"),
            attached,
        )
        .expect("관측")
    }

    #[test]
    fn scorecards_calculate_populates_returns_for_ready_combination_and_withholds_for_pending() {
        let key = test_combination_key();
        let ready_returns = |card: Option<&Scorecard>| match card {
            Some(Scorecard::Ready(metrics)) => metrics.returns(),
            Some(Scorecard::Pending(_)) | None => None,
        };
        let summary_for = |day: i64| {
            Some(OutcomeReturnSummary::new(
                ratio("0.05"),
                ratio("0.01"),
                ratio("0.04"),
                instant(day, 0).offset_calendar_date(),
            ))
        };

        let pending_obs: Vec<_> = (10_i64..39)
            .map(|day| observation_on(&key, day, summary_for(day)))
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

        let ready_obs: Vec<_> = (10_i64..40)
            .map(|day| observation_on(&key, day, summary_for(day)))
            .collect();
        let ready_cards = Scorecards::calculate(&ready_obs, instant(200, 0)).expect("준비");
        let ready_summary = ready_returns(ready_cards.select(&key)).expect("수익 요약");
        assert_eq!(ready_summary.signal_return(), ratio("0.05"));
        assert_eq!(ready_summary.benchmark_return(), ratio("0.01"));
        assert_eq!(ready_summary.interval_low(), Some(ratio("0.04")));
        assert_eq!(ready_summary.interval_high(), Some(ratio("0.04")));

        let legacy_obs: Vec<_> = (10_i64..40)
            .map(|day| observation_on(&key, day, None))
            .collect();
        let legacy_cards = Scorecards::calculate(&legacy_obs, instant(200, 0)).expect("레거시");
        assert_eq!(ready_returns(legacy_cards.select(&key)), None);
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
    fn outcome_return_summary_attachment_respects_outcome_state() {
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
        let failed = EstimateOutcome::restore_from_saved_state(SavedEstimateOutcome::Failure {
            evidence: saved_evidence.clone(),
            reason: OutcomeFailure::Stop,
        })
        .expect("실패 복원");
        assert_eq!(failed.return_summary(), None);
        let failed_with_summary = failed.with_return_summary(sample).expect("실패 첨부");
        assert_eq!(failed_with_summary.return_summary(), Some(sample));

        let ongoing = EstimateOutcome::restore_from_saved_state(SavedEstimateOutcome::Ongoing(
            saved_evidence,
        ))
        .expect("진행 중 복원");
        assert_eq!(ongoing.return_summary(), None);
        assert_eq!(
            ongoing.with_return_summary(sample),
            Err(OutcomeUnavailable::MissingCandles)
        );
        assert_eq!(
            EstimateOutcome::Unavailable(OutcomeUnavailable::MissingCandles)
                .with_return_summary(sample),
            Err(OutcomeUnavailable::MissingCandles)
        );
        assert_eq!(
            EstimateOutcome::Unavailable(OutcomeUnavailable::MissingCandles).return_summary(),
            None
        );
    }
}
