use rust_decimal::Decimal;

use crate::macro_regime::{RoundPlaces, round_banker};
use crate::volatility_arithmetic::{
    quotient_or, saturating_difference, saturating_product, saturating_sum,
};
use crate::{
    Amount, BaseProbability, BuyConditionKind, BuyRuleInputs, CalendarDate, Candle, CandlePeriod,
    CandleStatus, MarketTradingStatus, Price, Probability, RiskDisclosureFact, Timestamp,
    TrailingStopLine, VolumeOutcome, assess_buy_rule,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HysteresisLatch {
    #[default]
    Calm,
    Armed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchCardState {
    SignalActive,
    NearThreshold,
    WatchNeutral,
    MarketClosedStandby,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortfallMeasurement {
    ContinuousPercentPoints(Amount),
    DiscreteUnmet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WatchTransition {
    state: WatchCardState,
    next_latch: HysteresisLatch,
}

impl WatchTransition {
    #[must_use]
    pub const fn state(self) -> WatchCardState {
        self.state
    }

    #[must_use]
    pub const fn next_latch(self) -> HysteresisLatch {
        self.next_latch
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MetConditionCount(u8);

impl MetConditionCount {
    #[must_use]
    pub const fn new(value: u8) -> Self {
        if value > 6 { Self(6) } else { Self(value) }
    }

    #[must_use]
    pub const fn as_u8(&self) -> &u8 {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RiskDisclosureClearance {
    Clear,
    FlaggedOrUnknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnheldWatchInputs {
    pub met_strict_count: MetConditionCount,
    pub no_risk_disclosure: RiskDisclosureClearance,
    pub volume: VolumeOutcome,
    pub single_unmet_shortfall: Option<ShortfallMeasurement>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeldWatchInputs {
    pub current_close: Price,
    pub stop_line: TrailingStopLine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleReadinessStage {
    Cold,
    Warming,
    Mature,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JudgedSampleCount(usize);

impl JudgedSampleCount {
    #[must_use]
    pub const fn new(value: usize) -> Self {
        Self(value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GaugeCapFlag {
    WithinScale,
    CappedAtSeventyPercent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NaturalFrequencyHits(u8);

impl NaturalFrequencyHits {
    #[must_use]
    pub const fn new(value: u8) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn as_u8(&self) -> &u8 {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProbabilityGaugeFacts {
    capped_percent: Amount,
    cap_flag: GaugeCapFlag,
    delta_vs_base_pp: Amount,
    hits_out_of_hundred: NaturalFrequencyHits,
}

impl ProbabilityGaugeFacts {
    #[must_use]
    pub const fn capped_percent(self) -> Amount {
        self.capped_percent
    }

    #[must_use]
    pub const fn cap_flag(self) -> GaugeCapFlag {
        self.cap_flag
    }

    #[must_use]
    pub const fn delta_vs_base_pp(self) -> Amount {
        self.delta_vs_base_pp
    }

    #[must_use]
    pub const fn hits_out_of_hundred(self) -> NaturalFrequencyHits {
        self.hits_out_of_hundred
    }
}

#[derive(Debug, Clone, Copy)]
struct DatedBar {
    date: CalendarDate,
    close: Amount,
    high: Amount,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThetaCheck {
    Within,
    Outside,
}

const ZERO_AMT: Amount = Amount::new(Decimal::ZERO);
const ONE_AMT: Amount = Amount::new(Decimal::ONE);

fn hundred() -> Amount {
    Amount::new(Decimal::from(100_u32))
}

fn latch_theta(latch: HysteresisLatch) -> Amount {
    match latch {
        HysteresisLatch::Calm => Amount::new(Decimal::new(300, 2)),
        HysteresisLatch::Armed => Amount::new(Decimal::new(500, 2)),
    }
}

fn shortfall_within_theta(shortfall: Option<ShortfallMeasurement>, theta: Amount) -> ThetaCheck {
    match shortfall {
        Some(ShortfallMeasurement::ContinuousPercentPoints(deficit))
            if Decimal::ZERO <= deficit.as_decimal()
                && deficit.as_decimal() <= theta.as_decimal() =>
        {
            ThetaCheck::Within
        }
        Some(
            ShortfallMeasurement::ContinuousPercentPoints(_) | ShortfallMeasurement::DiscreteUnmet,
        )
        | None => ThetaCheck::Outside,
    }
}

#[must_use]
pub fn step_unheld_watch_state(
    prior_latch: HysteresisLatch,
    trading_status: MarketTradingStatus,
    inputs: &UnheldWatchInputs,
) -> WatchTransition {
    if trading_status != MarketTradingStatus::Open {
        return WatchTransition {
            state: WatchCardState::MarketClosedStandby,
            next_latch: prior_latch,
        };
    }
    let theta = latch_theta(prior_latch);
    let strict_count = inputs.met_strict_count.0;
    let overheated_six = strict_count == 6 && inputs.volume == VolumeOutcome::Spike;
    let close_five = strict_count == 5
        && shortfall_within_theta(inputs.single_unmet_shortfall, theta) == ThetaCheck::Within;
    if strict_count == 6 && inputs.volume == VolumeOutcome::Normal {
        WatchTransition {
            state: WatchCardState::SignalActive,
            next_latch: HysteresisLatch::Armed,
        }
    } else if inputs.no_risk_disclosure == RiskDisclosureClearance::Clear
        && (overheated_six || close_five)
    {
        WatchTransition {
            state: WatchCardState::NearThreshold,
            next_latch: HysteresisLatch::Armed,
        }
    } else {
        WatchTransition {
            state: WatchCardState::WatchNeutral,
            next_latch: HysteresisLatch::Calm,
        }
    }
}

#[must_use]
pub fn step_held_watch_state(
    prior_latch: HysteresisLatch,
    trading_status: MarketTradingStatus,
    inputs: &HeldWatchInputs,
) -> (WatchTransition, Amount) {
    let close_amt = inputs.current_close.as_money().amount();
    let stop_amt = inputs.stop_line.as_money().amount();
    let raw_margin = quotient_or(
        saturating_difference(close_amt, stop_amt),
        close_amt,
        ZERO_AMT,
    );
    let margin_pct = round_banker(
        saturating_product(raw_margin, hundred()),
        RoundPlaces::new(2),
    );
    if trading_status != MarketTradingStatus::Open {
        return (
            WatchTransition {
                state: WatchCardState::MarketClosedStandby,
                next_latch: prior_latch,
            },
            margin_pct,
        );
    }
    let theta = latch_theta(prior_latch).as_decimal();
    let margin_dec = margin_pct.as_decimal();
    let transition = if close_amt.as_decimal() < stop_amt.as_decimal() {
        WatchTransition {
            state: WatchCardState::SignalActive,
            next_latch: HysteresisLatch::Armed,
        }
    } else if Decimal::ZERO <= margin_dec && margin_dec <= theta {
        WatchTransition {
            state: WatchCardState::NearThreshold,
            next_latch: HysteresisLatch::Armed,
        }
    } else {
        WatchTransition {
            state: WatchCardState::WatchNeutral,
            next_latch: HysteresisLatch::Calm,
        }
    };
    (transition, margin_pct)
}

fn finalized_bars(candles: &[Candle]) -> Vec<DatedBar> {
    candles
        .iter()
        .filter(|candle| {
            candle.time().period() == CandlePeriod::Daily
                && candle.status() == CandleStatus::Finalized
        })
        .map(|candle| DatedBar {
            date: candle.time().date(),
            close: candle.values().close().as_money().amount(),
            high: candle.values().high().as_money().amount(),
        })
        .collect()
}

fn average_close(slice: &[DatedBar]) -> Amount {
    let total = slice
        .iter()
        .fold(ZERO_AMT, |acc, row| saturating_sum(acc, row.close));
    quotient_or(total, Amount::new(Decimal::from(slice.len())), ZERO_AMT)
}

fn percent_points(ratio: Amount) -> ShortfallMeasurement {
    let positive = Amount::new(ratio.as_decimal().max(Decimal::ZERO));
    ShortfallMeasurement::ContinuousPercentPoints(round_banker(
        saturating_product(positive, hundred()),
        RoundPlaces::new(2),
    ))
}

fn percentage_gap(target: Amount, actual: Amount) -> ShortfallMeasurement {
    percent_points(quotient_or(
        saturating_difference(target, actual),
        target,
        ZERO_AMT,
    ))
}

fn latest_close(bars: &[DatedBar]) -> Amount {
    bars.last().map_or(ZERO_AMT, |row| row.close)
}

#[derive(Debug, Clone, Copy)]
struct BarSpan(usize);

fn trailing(bars: &[DatedBar], span: BarSpan) -> &[DatedBar] {
    bars.get(bars.len().saturating_sub(span.0)..)
        .unwrap_or(bars)
}

fn deficit_close_above_ma60(bars: &[DatedBar]) -> ShortfallMeasurement {
    if bars.len() < 60 {
        return ShortfallMeasurement::DiscreteUnmet;
    }
    percentage_gap(
        average_close(trailing(bars, BarSpan(60))),
        latest_close(bars),
    )
}

fn deficit_ma20_above_ma60(bars: &[DatedBar]) -> ShortfallMeasurement {
    if bars.len() < 60 {
        return ShortfallMeasurement::DiscreteUnmet;
    }
    percentage_gap(
        average_close(trailing(bars, BarSpan(60))),
        average_close(trailing(bars, BarSpan(20))),
    )
}

fn deficit_near_year_high(bars: &[DatedBar]) -> ShortfallMeasurement {
    if bars.len() < 200 {
        return ShortfallMeasurement::DiscreteUnmet;
    }
    let peak = trailing(bars, BarSpan(252))
        .iter()
        .fold(Decimal::ZERO, |mx, row| mx.max(row.high.as_decimal()));
    let floor = saturating_product(Amount::new(peak), Amount::new(Decimal::new(90, 2)));
    percentage_gap(floor, latest_close(bars))
}

fn period_return(first: Amount, last: Amount) -> Amount {
    saturating_difference(quotient_or(last, first, ONE_AMT), ONE_AMT)
}

fn deficit_index_outperformance(bars: &[DatedBar], bench: &[DatedBar]) -> ShortfallMeasurement {
    let Some((bench_first, bench_last)) = bench.iter().rev().nth(20).zip(bench.last()) else {
        return ShortfallMeasurement::DiscreteUnmet;
    };
    let Some((stock_first, stock_last)) = bars
        .iter()
        .take_while(|row| row.date <= bench_first.date)
        .last()
        .zip(bars.last())
    else {
        return ShortfallMeasurement::DiscreteUnmet;
    };
    percent_points(saturating_difference(
        period_return(bench_first.close, bench_last.close),
        period_return(stock_first.close, stock_last.close),
    ))
}

fn continuous_deficit_for(
    kind: BuyConditionKind,
    bars: &[DatedBar],
    bench: &[DatedBar],
) -> ShortfallMeasurement {
    match kind {
        BuyConditionKind::CloseAboveLongAverage => deficit_close_above_ma60(bars),
        BuyConditionKind::ShortAverageAboveLong => deficit_ma20_above_ma60(bars),
        BuyConditionKind::NearYearHigh => deficit_near_year_high(bars),
        BuyConditionKind::IndexOutperformance => deficit_index_outperformance(bars, bench),
        BuyConditionKind::SqueezeBreakout | BuyConditionKind::NoRiskDisclosure => {
            ShortfallMeasurement::DiscreteUnmet
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum DisclosureReading<'facts> {
    Read(&'facts [RiskDisclosureFact]),
    Unreadable,
}

#[derive(Debug, Clone, Copy)]
pub struct WatchBuyInputs<'facts> {
    pub bars: &'facts [Candle],
    pub benchmark: &'facts [Candle],
    pub disclosures: DisclosureReading<'facts>,
    pub judged_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnheldWatchAssessment {
    met_conditions: Vec<BuyConditionKind>,
    inputs: UnheldWatchInputs,
}

impl UnheldWatchAssessment {
    #[must_use]
    pub fn met_conditions(&self) -> &[BuyConditionKind] {
        &self.met_conditions
    }

    #[must_use]
    pub const fn inputs(&self) -> &UnheldWatchInputs {
        &self.inputs
    }
}

fn unheld_inputs(
    met: &[BuyConditionKind],
    volume: VolumeOutcome,
    inputs: &BuyRuleInputs<'_>,
) -> UnheldWatchInputs {
    let met_count = met.iter().fold(0_u8, |acc, _kind| acc.saturating_add(1));
    let clearance = if met.contains(&BuyConditionKind::NoRiskDisclosure) {
        RiskDisclosureClearance::Clear
    } else {
        RiskDisclosureClearance::FlaggedOrUnknown
    };
    let single_shortfall = if met_count == 5 {
        let unmet_kind = BuyConditionKind::ALL
            .iter()
            .find(|kind| !met.contains(kind))
            .copied();
        let bars = finalized_bars(inputs.bars);
        let bench = finalized_bars(inputs.benchmark);
        unmet_kind.map(|kind| continuous_deficit_for(kind, &bars, &bench))
    } else {
        None
    };
    UnheldWatchInputs {
        met_strict_count: MetConditionCount::new(met_count),
        no_risk_disclosure: clearance,
        volume,
        single_unmet_shortfall: single_shortfall,
    }
}

#[must_use]
pub fn evaluate_unheld_from_rule_inputs(inputs: &BuyRuleInputs<'_>) -> UnheldWatchInputs {
    let report = assess_buy_rule(inputs);
    unheld_inputs(&report.met_conditions(), report.volume(), inputs)
}

#[must_use]
pub fn assess_unheld_watch(inputs: &WatchBuyInputs<'_>) -> UnheldWatchAssessment {
    let facts = match inputs.disclosures {
        DisclosureReading::Read(found) => found,
        DisclosureReading::Unreadable => &[],
    };
    let rule_inputs = BuyRuleInputs {
        bars: inputs.bars,
        benchmark: inputs.benchmark,
        disclosures: facts,
        judged_at: inputs.judged_at,
    };
    let report = assess_buy_rule(&rule_inputs);
    let met: Vec<BuyConditionKind> = match inputs.disclosures {
        DisclosureReading::Read(_) => report.met_conditions(),
        DisclosureReading::Unreadable => report
            .met_conditions()
            .into_iter()
            .filter(|kind| *kind != BuyConditionKind::NoRiskDisclosure)
            .collect(),
    };
    UnheldWatchAssessment {
        inputs: unheld_inputs(&met, report.volume(), &rule_inputs),
        met_conditions: met,
    }
}

#[must_use]
pub const fn classify_sample_readiness(judged: JudgedSampleCount) -> SampleReadinessStage {
    if judged.0 < 30 {
        SampleReadinessStage::Cold
    } else if judged.0 < 200 {
        SampleReadinessStage::Warming
    } else {
        SampleReadinessStage::Mature
    }
}

#[must_use]
pub fn build_probability_gauge_facts(
    tracked: Probability,
    base_probability_pct: Amount,
) -> ProbabilityGaugeFacts {
    let pct = round_banker(
        saturating_product(Amount::new(tracked.as_decimal()), hundred()),
        RoundPlaces::new(2),
    );
    let cap = Decimal::from(70_u32);
    let (capped, flag) = if pct.as_decimal() > cap {
        (Amount::new(cap), GaugeCapFlag::CappedAtSeventyPercent)
    } else {
        (
            Amount::new(pct.as_decimal().max(Decimal::ZERO)),
            GaugeCapFlag::WithinScale,
        )
    };
    let delta = round_banker(
        saturating_difference(pct, base_probability_pct),
        RoundPlaces::new(2),
    );
    let whole_hits = round_banker(pct, RoundPlaces::new(0))
        .as_decimal()
        .clamp(Decimal::ZERO, Decimal::from(100_u32));
    let hits_u8 = (0_u8..=100_u8)
        .find(|cand| Decimal::from(*cand) >= whole_hits)
        .unwrap_or(100);
    ProbabilityGaugeFacts {
        capped_percent: capped,
        cap_flag: flag,
        delta_vs_base_pp: delta,
        hits_out_of_hundred: NaturalFrequencyHits::new(hits_u8),
    }
}

#[must_use]
pub fn build_task_gauge_facts(
    tracked: Probability,
    base: BaseProbability,
) -> ProbabilityGaugeFacts {
    build_probability_gauge_facts(
        tracked,
        saturating_product(Amount::new(base.as_decimal()), hundred()),
    )
}

#[cfg(test)]
mod watch_reading_tests;

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;

    use super::{
        DatedBar, GaugeCapFlag, HeldWatchInputs, HysteresisLatch, JudgedSampleCount,
        MetConditionCount, RiskDisclosureClearance, SampleReadinessStage, ShortfallMeasurement,
        UnheldWatchInputs, WatchCardState, build_probability_gauge_facts,
        classify_sample_readiness, continuous_deficit_for, evaluate_unheld_from_rule_inputs,
        finalized_bars, step_held_watch_state, step_unheld_watch_state,
    };
    use crate::candle::tests::{at, price};
    use crate::{
        AdjustmentBasis, Amount, BuyConditionKind, BuyRuleInputs, Candle, CandleObservation,
        CandlePeriod, CandleStatus, CandleTime, Currency, InstrumentId, MarketTradingStatus, Money,
        NumericInput, Ohlcv, Price, PriceAdjustment, Probability, Quantity, RiskDisclosureFact,
        TrailingStopLine, UntrustedText, VolumeOutcome,
    };

    fn price_krw(won: &str) -> Price {
        Price::try_new(
            Money::parse(&NumericInput::try_new(won).expect("num"), Currency::Krw).expect("money"),
        )
        .expect("price")
    }

    fn stop_krw(won: &str) -> TrailingStopLine {
        TrailingStopLine::new(
            Money::parse(&NumericInput::try_new(won).expect("num"), Currency::Krw).expect("money"),
        )
    }

    #[test]
    fn held_state_machine_eliminates_deadzone_and_preserves_latch_across_market_close() {
        let calm_four_pct = step_held_watch_state(
            HysteresisLatch::Calm,
            MarketTradingStatus::Open,
            &HeldWatchInputs {
                current_close: price_krw("10000"),
                stop_line: stop_krw("9600"),
            },
        );
        assert_eq!(calm_four_pct.0.state(), WatchCardState::WatchNeutral);
        assert_eq!(calm_four_pct.0.next_latch(), HysteresisLatch::Calm);

        let breached = step_held_watch_state(
            HysteresisLatch::Calm,
            MarketTradingStatus::Open,
            &HeldWatchInputs {
                current_close: price_krw("9400"),
                stop_line: stop_krw("9600"),
            },
        );
        assert_eq!(breached.0.state(), WatchCardState::SignalActive);
        assert_eq!(breached.0.next_latch(), HysteresisLatch::Armed);

        let closed = step_held_watch_state(
            breached.0.next_latch(),
            MarketTradingStatus::Closed,
            &HeldWatchInputs {
                current_close: price_krw("9400"),
                stop_line: stop_krw("9600"),
            },
        );
        assert_eq!(closed.0.state(), WatchCardState::MarketClosedStandby);
        assert_eq!(closed.0.next_latch(), HysteresisLatch::Armed);

        let reopened_four_pct = step_held_watch_state(
            closed.0.next_latch(),
            MarketTradingStatus::Open,
            &HeldWatchInputs {
                current_close: price_krw("10000"),
                stop_line: stop_krw("9600"),
            },
        );
        assert_eq!(reopened_four_pct.0.state(), WatchCardState::NearThreshold);
        assert_eq!(reopened_four_pct.0.next_latch(), HysteresisLatch::Armed);
    }

    #[test]
    fn unheld_b1_state_machine_handles_zero_equality_deficit_and_risk_veto() {
        let zero_deficit = step_unheld_watch_state(
            HysteresisLatch::Calm,
            MarketTradingStatus::Open,
            &UnheldWatchInputs {
                met_strict_count: MetConditionCount::new(5),
                no_risk_disclosure: RiskDisclosureClearance::Clear,
                volume: VolumeOutcome::Normal,
                single_unmet_shortfall: Some(ShortfallMeasurement::ContinuousPercentPoints(
                    Amount::new(Decimal::ZERO),
                )),
            },
        );
        assert_eq!(zero_deficit.state(), WatchCardState::NearThreshold);
        assert_eq!(zero_deficit.next_latch(), HysteresisLatch::Armed);

        let risk_vetoed = step_unheld_watch_state(
            HysteresisLatch::Armed,
            MarketTradingStatus::Open,
            &UnheldWatchInputs {
                met_strict_count: MetConditionCount::new(5),
                no_risk_disclosure: RiskDisclosureClearance::FlaggedOrUnknown,
                volume: VolumeOutcome::Normal,
                single_unmet_shortfall: Some(ShortfallMeasurement::ContinuousPercentPoints(
                    Amount::new(Decimal::ONE),
                )),
            },
        );
        assert_eq!(risk_vetoed.state(), WatchCardState::WatchNeutral);
        assert_eq!(risk_vetoed.next_latch(), HysteresisLatch::Calm);
    }

    #[test]
    fn gauge_caps_above_seventy_percent_and_computes_natural_frequency() {
        let prob = Probability::try_new(Decimal::new(74, 2)).expect("prob");
        let facts = build_probability_gauge_facts(prob, Amount::new(Decimal::from(28_u32)));
        assert_eq!(facts.capped_percent().as_decimal(), Decimal::from(70_u32));
        assert_eq!(facts.cap_flag(), GaugeCapFlag::CappedAtSeventyPercent);
        assert_eq!(facts.delta_vs_base_pp().as_decimal(), Decimal::from(46_u32));
        assert_eq!(*facts.hits_out_of_hundred().as_u8(), 74);
        assert_eq!(
            classify_sample_readiness(JudgedSampleCount::new(12)),
            SampleReadinessStage::Cold
        );
    }

    fn daily(day: i64, close: i64) -> Candle {
        let px = price(&close.to_string(), Currency::Krw);
        Candle::try_new(
            InstrumentId::try_new("sample").expect("종목"),
            CandleTime::try_new(at(day), CandlePeriod::Daily).expect("시각"),
            PriceAdjustment::Adjusted(AdjustmentBasis::new(at(900))),
            Ohlcv::try_new(
                px,
                px,
                px,
                px,
                Quantity::parse(&NumericInput::try_new("1").expect("입력")).expect("수량"),
            )
            .expect("OHLC"),
            CandleObservation::new(at(900), CandleStatus::Finalized),
        )
        .expect("봉")
    }

    fn closes(values: &[i64]) -> Vec<Candle> {
        values
            .iter()
            .zip(0_i64..)
            .map(|(close, day)| daily(day, *close))
            .collect()
    }

    fn bars(values: &[i64]) -> Vec<DatedBar> {
        finalized_bars(&closes(values))
    }

    fn points(value: i64, scale: u32) -> ShortfallMeasurement {
        ShortfallMeasurement::ContinuousPercentPoints(Amount::new(Decimal::new(value, scale)))
    }

    fn unheld(count: u8, volume: VolumeOutcome) -> UnheldWatchInputs {
        UnheldWatchInputs {
            met_strict_count: MetConditionCount::new(count),
            no_risk_disclosure: RiskDisclosureClearance::Clear,
            volume,
            single_unmet_shortfall: Some(points(400, 2)),
        }
    }

    #[test]
    fn unheld_transitions_cover_closed_active_overheated_and_far_states() {
        assert_eq!(*MetConditionCount::new(9).as_u8(), 6);
        let closed = step_unheld_watch_state(
            HysteresisLatch::Armed,
            MarketTradingStatus::Closed,
            &unheld(6, VolumeOutcome::Normal),
        );
        assert_eq!(closed.state(), WatchCardState::MarketClosedStandby);
        assert_eq!(closed.next_latch(), HysteresisLatch::Armed);
        let open = MarketTradingStatus::Open;
        let calm = HysteresisLatch::Calm;
        assert_eq!(
            step_unheld_watch_state(calm, open, &unheld(6, VolumeOutcome::Normal)).state(),
            WatchCardState::SignalActive
        );
        assert_eq!(
            step_unheld_watch_state(calm, open, &unheld(6, VolumeOutcome::Spike)).state(),
            WatchCardState::NearThreshold
        );
        assert_eq!(
            step_unheld_watch_state(calm, open, &unheld(5, VolumeOutcome::Normal)).state(),
            WatchCardState::WatchNeutral
        );
        assert_eq!(
            step_unheld_watch_state(
                HysteresisLatch::Armed,
                open,
                &unheld(5, VolumeOutcome::Normal)
            )
            .state(),
            WatchCardState::NearThreshold
        );
        assert_eq!(
            step_unheld_watch_state(calm, open, &unheld(4, VolumeOutcome::Normal)).state(),
            WatchCardState::WatchNeutral
        );
    }

    #[test]
    fn gauge_below_the_cap_stays_within_scale_and_readiness_matures() {
        let prob = Probability::try_new(Decimal::new(42, 2)).expect("확률");
        let facts = build_probability_gauge_facts(prob, Amount::new(Decimal::from(40_u32)));
        assert_eq!(facts.cap_flag(), GaugeCapFlag::WithinScale);
        assert_eq!(facts.capped_percent().as_decimal(), Decimal::from(42_u32));
        assert_eq!(
            classify_sample_readiness(JudgedSampleCount::new(120)),
            SampleReadinessStage::Warming
        );
        assert_eq!(
            classify_sample_readiness(JudgedSampleCount::new(200)),
            SampleReadinessStage::Mature
        );
    }

    #[test]
    fn rule_inputs_with_one_unmet_condition_measure_its_shortfall() {
        let rising: Vec<i64> = (100_i64..360).collect();
        let stock = closes(&rising);
        let faster: Vec<i64> = (0_i64..260).map(|step| 100 + 2 * step).collect();
        let index = closes(&faster);
        let near = evaluate_unheld_from_rule_inputs(&BuyRuleInputs {
            bars: &stock,
            benchmark: &index,
            disclosures: &[],
            judged_at: at(900),
        });
        assert_eq!(near.no_risk_disclosure, RiskDisclosureClearance::Clear);
        assert_eq!(*near.met_strict_count.as_u8(), 5);
        assert_eq!(near.single_unmet_shortfall, Some(points(102, 2)));
        let short = closes(&[100; 10]);
        let warned = [RiskDisclosureFact {
            title: UntrustedText::try_new("투자경고 지정").expect("제목"),
            filed_at: at(899),
        }];
        let far = evaluate_unheld_from_rule_inputs(&BuyRuleInputs {
            bars: &short,
            benchmark: &short,
            disclosures: &warned,
            judged_at: at(900),
        });
        assert_eq!(far.single_unmet_shortfall, None);
        assert_eq!(
            far.no_risk_disclosure,
            RiskDisclosureClearance::FlaggedOrUnknown
        );
    }

    #[test]
    fn continuous_deficits_measure_the_gap_to_each_condition() {
        let short = bars(&[100; 10]);
        for kind in [
            BuyConditionKind::CloseAboveLongAverage,
            BuyConditionKind::ShortAverageAboveLong,
            BuyConditionKind::NearYearHigh,
            BuyConditionKind::IndexOutperformance,
            BuyConditionKind::NoRiskDisclosure,
        ] {
            assert_eq!(
                continuous_deficit_for(kind, &short, &short),
                ShortfallMeasurement::DiscreteUnmet
            );
        }
        let mut dipped = vec![100; 59];
        dipped.push(40);
        let dip = bars(&dipped);
        assert_eq!(
            continuous_deficit_for(BuyConditionKind::CloseAboveLongAverage, &dip, &dip),
            points(5_960, 2)
        );
        let mut sagging = vec![100; 40];
        sagging.extend([70; 20]);
        let sag = bars(&sagging);
        assert_eq!(
            continuous_deficit_for(BuyConditionKind::ShortAverageAboveLong, &sag, &sag),
            points(2_222, 2)
        );
        let mut fallen = vec![100; 199];
        fallen.push(81);
        let fall = bars(&fallen);
        assert_eq!(
            continuous_deficit_for(BuyConditionKind::NearYearHigh, &fall, &fall),
            points(1_000, 2)
        );
        let index = bars(&[100; 30]);
        let lagging = bars(&[100; 30]);
        assert_eq!(
            continuous_deficit_for(BuyConditionKind::IndexOutperformance, &lagging, &index),
            points(0, 2)
        );
        let mut late = vec![100; 25];
        late.push(80);
        let late_index: Vec<DatedBar> = bars(&late);
        let gapped: Vec<DatedBar> = late_index.iter().skip(10).copied().collect();
        assert_eq!(
            continuous_deficit_for(BuyConditionKind::IndexOutperformance, &gapped, &late_index),
            ShortfallMeasurement::DiscreteUnmet
        );
    }
}
