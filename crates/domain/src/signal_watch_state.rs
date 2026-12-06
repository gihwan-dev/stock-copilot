use rust_decimal::Decimal;

use crate::macro_regime::{RoundPlaces, round_banker};
use crate::volatility_arithmetic::{
    quotient_or, saturating_difference, saturating_product, saturating_sum,
};
use crate::{
    Amount, BuyConditionKind, BuyRuleInputs, CalendarDate, Candle, CandlePeriod, CandleStatus,
    ConditionOutcome, MarketTradingStatus, Price, Probability, TrailingStopLine, VolumeOutcome,
    assess_buy_rule,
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
pub enum WatchMathError {
    NonPositiveClose,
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

    #[must_use]
    pub const fn as_usize(&self) -> &usize {
        &self.0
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeltaNotification {
    SignificantMove(Amount),
    Quiet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandidateDedupExemption {
    ExemptKeepVisible,
    StandardSevenDayFilter,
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

pub fn step_held_watch_state(
    prior_latch: HysteresisLatch,
    trading_status: MarketTradingStatus,
    inputs: &HeldWatchInputs,
) -> Result<(WatchTransition, Amount), WatchMathError> {
    let close_amt = inputs.current_close.as_money().amount();
    if close_amt.as_decimal() <= Decimal::ZERO {
        return Err(WatchMathError::NonPositiveClose);
    }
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
        return Ok((
            WatchTransition {
                state: WatchCardState::MarketClosedStandby,
                next_latch: prior_latch,
            },
            margin_pct,
        ));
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
    Ok((transition, margin_pct))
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

fn average_close(slice: &[DatedBar]) -> Option<Amount> {
    if slice.is_empty() {
        return None;
    }
    let total = slice
        .iter()
        .fold(ZERO_AMT, |acc, row| saturating_sum(acc, row.close));
    let denom = Amount::new(Decimal::from(slice.len()));
    let avg = quotient_or(total, denom, ZERO_AMT);
    (avg.as_decimal() > Decimal::ZERO).then_some(avg)
}

fn percentage_gap(target: Amount, actual: Amount, denom: Amount) -> ShortfallMeasurement {
    if denom.as_decimal() <= Decimal::ZERO {
        return ShortfallMeasurement::DiscreteUnmet;
    }
    let raw_diff = saturating_difference(target, actual)
        .as_decimal()
        .max(Decimal::ZERO);
    let ratio = quotient_or(Amount::new(raw_diff), denom, ZERO_AMT);
    let pct = round_banker(saturating_product(ratio, hundred()), RoundPlaces::new(2));
    ShortfallMeasurement::ContinuousPercentPoints(pct)
}

fn deficit_close_above_ma60(bars: &[DatedBar]) -> ShortfallMeasurement {
    let Some(window) = bars.get(bars.len().saturating_sub(60)..) else {
        return ShortfallMeasurement::DiscreteUnmet;
    };
    if window.len() < 60 {
        return ShortfallMeasurement::DiscreteUnmet;
    }
    let (Some(ma60), Some(latest)) = (average_close(window), window.last()) else {
        return ShortfallMeasurement::DiscreteUnmet;
    };
    percentage_gap(ma60, latest.close, ma60)
}

fn deficit_ma20_above_ma60(bars: &[DatedBar]) -> ShortfallMeasurement {
    let Some(window) = bars.get(bars.len().saturating_sub(60)..) else {
        return ShortfallMeasurement::DiscreteUnmet;
    };
    if window.len() < 60 {
        return ShortfallMeasurement::DiscreteUnmet;
    }
    let Some(short_win) = window.get(window.len().saturating_sub(20)..) else {
        return ShortfallMeasurement::DiscreteUnmet;
    };
    let (Some(ma60), Some(ma20)) = (average_close(window), average_close(short_win)) else {
        return ShortfallMeasurement::DiscreteUnmet;
    };
    percentage_gap(ma60, ma20, ma60)
}

fn deficit_near_year_high(bars: &[DatedBar]) -> ShortfallMeasurement {
    if bars.len() < 200 {
        return ShortfallMeasurement::DiscreteUnmet;
    }
    let lookback = bars.get(bars.len().saturating_sub(252)..).unwrap_or(bars);
    let peak = lookback
        .iter()
        .fold(Decimal::ZERO, |mx, row| mx.max(row.high.as_decimal()));
    let floor = saturating_product(Amount::new(peak), Amount::new(Decimal::new(90, 2)));
    let Some(latest) = bars.last() else {
        return ShortfallMeasurement::DiscreteUnmet;
    };
    percentage_gap(floor, latest.close, floor)
}

fn deficit_index_outperformance(bars: &[DatedBar], bench: &[DatedBar]) -> ShortfallMeasurement {
    let Some(bench_win) = bench.get(bench.len().saturating_sub(21)..) else {
        return ShortfallMeasurement::DiscreteUnmet;
    };
    if bench_win.len() < 21 {
        return ShortfallMeasurement::DiscreteUnmet;
    }
    let (Some(bench_first), Some(bench_last), Some(stock_last)) =
        (bench_win.first(), bench_win.last(), bars.last())
    else {
        return ShortfallMeasurement::DiscreteUnmet;
    };
    let Some(stock_first) = bars
        .iter()
        .take_while(|row| row.date <= bench_first.date)
        .last()
    else {
        return ShortfallMeasurement::DiscreteUnmet;
    };
    if bench_first.close.as_decimal() <= Decimal::ZERO
        || stock_first.close.as_decimal() <= Decimal::ZERO
    {
        return ShortfallMeasurement::DiscreteUnmet;
    }
    let ret_bench = saturating_difference(
        quotient_or(bench_last.close, bench_first.close, ONE_AMT),
        ONE_AMT,
    );
    let ret_stock = saturating_difference(
        quotient_or(stock_last.close, stock_first.close, ONE_AMT),
        ONE_AMT,
    );
    let diff = saturating_difference(ret_bench, ret_stock)
        .as_decimal()
        .max(Decimal::ZERO);
    let pct = round_banker(
        saturating_product(Amount::new(diff), hundred()),
        RoundPlaces::new(2),
    );
    ShortfallMeasurement::ContinuousPercentPoints(pct)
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

#[must_use]
pub fn evaluate_unheld_from_rule_inputs(inputs: &BuyRuleInputs<'_>) -> UnheldWatchInputs {
    let report = assess_buy_rule(inputs);
    let met_count = report.checks().iter().fold(0_u8, |acc, chk| {
        if chk.outcome() == ConditionOutcome::Met {
            acc.saturating_add(1)
        } else {
            acc
        }
    });
    let risk_ok = report.checks().iter().any(|check| {
        check.kind() == BuyConditionKind::NoRiskDisclosure
            && check.outcome() == ConditionOutcome::Met
    });
    let clearance = if risk_ok {
        RiskDisclosureClearance::Clear
    } else {
        RiskDisclosureClearance::FlaggedOrUnknown
    };
    let single_shortfall = if met_count == 5 {
        let unmet_kind = report
            .checks()
            .iter()
            .find(|chk| chk.outcome() != ConditionOutcome::Met)
            .map(|chk| chk.kind());
        let bars = finalized_bars(inputs.bars);
        let bench = finalized_bars(inputs.benchmark);
        unmet_kind.map(|kind| continuous_deficit_for(kind, &bars, &bench))
    } else {
        None
    };
    UnheldWatchInputs {
        met_strict_count: MetConditionCount::new(met_count),
        no_risk_disclosure: clearance,
        volume: report.volume(),
        single_unmet_shortfall: single_shortfall,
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
pub fn evaluate_probability_delta(
    previous: Option<Probability>,
    current: Probability,
) -> DeltaNotification {
    let Some(prev) = previous else {
        return DeltaNotification::Quiet;
    };
    let raw_diff = saturating_difference(
        Amount::new(current.as_decimal()),
        Amount::new(prev.as_decimal()),
    );
    let diff_pp = round_banker(saturating_product(raw_diff, hundred()), RoundPlaces::new(2));
    if diff_pp.as_decimal().abs() >= Decimal::from(5_u32) {
        DeltaNotification::SignificantMove(diff_pp)
    } else {
        DeltaNotification::Quiet
    }
}

#[must_use]
pub const fn exempt_from_candidate_dedup(latch: HysteresisLatch) -> CandidateDedupExemption {
    match latch {
        HysteresisLatch::Armed => CandidateDedupExemption::ExemptKeepVisible,
        HysteresisLatch::Calm => CandidateDedupExemption::StandardSevenDayFilter,
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;

    use super::{
        CandidateDedupExemption, GaugeCapFlag, HeldWatchInputs, HysteresisLatch, JudgedSampleCount,
        MetConditionCount, RiskDisclosureClearance, SampleReadinessStage, ShortfallMeasurement,
        UnheldWatchInputs, WatchCardState, build_probability_gauge_facts,
        classify_sample_readiness, exempt_from_candidate_dedup, step_held_watch_state,
        step_unheld_watch_state,
    };
    use crate::{
        Amount, Currency, MarketTradingStatus, Money, NumericInput, Price, Probability,
        TrailingStopLine, VolumeOutcome,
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
        )
        .expect("ok");
        assert_eq!(calm_four_pct.0.state(), WatchCardState::WatchNeutral);
        assert_eq!(calm_four_pct.0.next_latch(), HysteresisLatch::Calm);

        let breached = step_held_watch_state(
            HysteresisLatch::Calm,
            MarketTradingStatus::Open,
            &HeldWatchInputs {
                current_close: price_krw("9400"),
                stop_line: stop_krw("9600"),
            },
        )
        .expect("breach");
        assert_eq!(breached.0.state(), WatchCardState::SignalActive);
        assert_eq!(breached.0.next_latch(), HysteresisLatch::Armed);

        let closed = step_held_watch_state(
            breached.0.next_latch(),
            MarketTradingStatus::Closed,
            &HeldWatchInputs {
                current_close: price_krw("9400"),
                stop_line: stop_krw("9600"),
            },
        )
        .expect("closed");
        assert_eq!(closed.0.state(), WatchCardState::MarketClosedStandby);
        assert_eq!(closed.0.next_latch(), HysteresisLatch::Armed);

        let reopened_four_pct = step_held_watch_state(
            closed.0.next_latch(),
            MarketTradingStatus::Open,
            &HeldWatchInputs {
                current_close: price_krw("10000"),
                stop_line: stop_krw("9600"),
            },
        )
        .expect("reopen");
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
        assert_eq!(
            exempt_from_candidate_dedup(zero_deficit.next_latch()),
            CandidateDedupExemption::ExemptKeepVisible
        );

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
}
