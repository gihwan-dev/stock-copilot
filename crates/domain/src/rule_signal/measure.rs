use rust_decimal::Decimal;
use std::fmt::{Display, Formatter};

use super::{
    ATR, ATR_SPAN, BAR_SPAN, BREAKOUT, Bar, BuyConditionKind, BuyRuleInputs, BuyRuleReport,
    BuyRuleVerdict, ConditionCheck, DAILY_JUMP, HoldingEntry, MOMENTUM_SPAN, PRICE_CEILING,
    RISK_SECONDS, RuleJudgement, SHORT_TREND, SQUEEZE_DAYS, SQUEEZE_LONG_SPAN, SQUEEZE_SHORT_SPAN,
    SQUEEZE_SPAN, SQUEEZE_VARIANCE_PERCENT, Seconds, TREND, TrailingStopOutcome, VOLUME_CEILING,
    VOLUME_LONG, VOLUME_SHORT, VolumeOutcome, Whole, Window, YEAR, YEAR_MINIMUM, assess_buy_rule,
    assess_trailing_stop, close_of, close_on_or_before, larger, last_n, minus, nine_tenths, scaled,
    settled, span, sum, three, volume_of,
};
use crate::{
    Amount, BuySignalOccurrenceId, CalendarDate, InstrumentId, KnownMarket, Ratio, Symbol,
    Timestamp,
};

#[derive(Debug, Clone, Copy)]
struct FnvConstant(u64);

#[derive(Debug, Clone, Copy)]
struct TextLength(usize);

const FNV_OFFSET_BASIS: FnvConstant = FnvConstant(0xcbf2_9ce4_8422_2325);
const FNV_PRIME: FnvConstant = FnvConstant(0x0000_0100_0000_01b3);
const VERSION_HEX_LEN: TextLength = TextLength(16);
const MAX_SNAPSHOT_ID_LEN: TextLength = TextLength(128);
const PRIOR_HIGH_SPAN: Window = Window(21);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleVersionError {
    InvalidFormat,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RuleVersion(String);

impl RuleVersion {
    pub fn try_new(value: &str) -> Result<Self, RuleVersionError> {
        let valid = value.len() == VERSION_HEX_LEN.0
            && value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        if valid {
            Ok(Self(String::from(value)))
        } else {
            Err(RuleVersionError::InvalidFormat)
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub fn current() -> Self {
        compute_version(&RuleParameters::current())
    }
}

impl Display for RuleVersion {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleSignalSnapshotIdError {
    Invalid,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RuleSignalSnapshotId(String);

impl RuleSignalSnapshotId {
    pub fn try_new(value: &str) -> Result<Self, RuleSignalSnapshotIdError> {
        let valid = !value.is_empty()
            && value.len() <= MAX_SNAPSHOT_ID_LEN.0
            && value.bytes().all(|byte| byte.is_ascii_graphic());
        if valid {
            Ok(Self(String::from(value)))
        } else {
            Err(RuleSignalSnapshotIdError::Invalid)
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Display for RuleSignalSnapshotId {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RuleSignalDirection {
    Buy,
    Sell,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RuleStopState {
    Breached,
    Holding,
    Unavailable,
}

impl RuleStopState {
    #[must_use]
    pub const fn from_outcome(outcome: TrailingStopOutcome) -> Self {
        match outcome {
            TrailingStopOutcome::Breached(_) => Self::Breached,
            TrailingStopOutcome::Holding(_) => Self::Holding,
            TrailingStopOutcome::Undetermined(_) => Self::Unavailable,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RuleMeasurements {
    pub close_to_ma60: Option<Ratio>,
    pub ma20_to_ma60: Option<Ratio>,
    pub close_to_year_high: Option<Ratio>,
    pub relative_strength_20d: Option<Ratio>,
    pub close_to_prior_20d_high: Option<Ratio>,
    pub volume_ratio_5_to_60: Option<Ratio>,
    pub stop_to_close: Option<Ratio>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSignalAssessment {
    buy_report: BuyRuleReport,
    stop_outcome: Option<TrailingStopOutcome>,
    judgement: RuleJudgement,
    stop_state: RuleStopState,
    measurements: RuleMeasurements,
    signal_date: Option<CalendarDate>,
    rule_version: RuleVersion,
}

impl RuleSignalAssessment {
    #[must_use]
    pub const fn buy_report(&self) -> &BuyRuleReport {
        &self.buy_report
    }

    #[must_use]
    pub const fn stop_outcome(&self) -> Option<TrailingStopOutcome> {
        self.stop_outcome
    }

    #[must_use]
    pub const fn judgement(&self) -> &RuleJudgement {
        &self.judgement
    }

    #[must_use]
    pub const fn stop_state(&self) -> RuleStopState {
        self.stop_state
    }

    #[must_use]
    pub const fn measurements(&self) -> RuleMeasurements {
        self.measurements
    }

    #[must_use]
    pub const fn signal_date(&self) -> Option<CalendarDate> {
        self.signal_date
    }

    #[must_use]
    pub const fn rule_version(&self) -> &RuleVersion {
        &self.rule_version
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSignalSnapshotParts {
    pub snapshot_id: RuleSignalSnapshotId,
    pub occurrence_id: Option<BuySignalOccurrenceId>,
    pub instrument: InstrumentId,
    pub market: KnownMarket,
    pub symbol: Symbol,
    pub direction: RuleSignalDirection,
    pub signal_date: CalendarDate,
    pub raised_at: Timestamp,
    pub rule_version: RuleVersion,
    pub buy_verdict: BuyRuleVerdict,
    pub checks: Vec<ConditionCheck>,
    pub volume: VolumeOutcome,
    pub stop_state: RuleStopState,
    pub measurements: RuleMeasurements,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSignalSnapshot {
    snapshot_id: RuleSignalSnapshotId,
    occurrence_id: Option<BuySignalOccurrenceId>,
    instrument: InstrumentId,
    market: KnownMarket,
    symbol: Symbol,
    direction: RuleSignalDirection,
    signal_date: CalendarDate,
    raised_at: Timestamp,
    rule_version: RuleVersion,
    buy_verdict: BuyRuleVerdict,
    checks: Vec<ConditionCheck>,
    volume: VolumeOutcome,
    stop_state: RuleStopState,
    measurements: RuleMeasurements,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSignalSnapshotIdentity {
    pub snapshot_id: RuleSignalSnapshotId,
    pub occurrence_id: Option<BuySignalOccurrenceId>,
    pub instrument: InstrumentId,
    pub market: KnownMarket,
    pub symbol: Symbol,
    pub direction: RuleSignalDirection,
    pub raised_at: Timestamp,
}

impl RuleSignalSnapshot {
    #[must_use]
    pub fn from_parts(parts: RuleSignalSnapshotParts) -> Self {
        Self {
            snapshot_id: parts.snapshot_id,
            occurrence_id: parts.occurrence_id,
            instrument: parts.instrument,
            market: parts.market,
            symbol: parts.symbol,
            direction: parts.direction,
            signal_date: parts.signal_date,
            raised_at: parts.raised_at,
            rule_version: parts.rule_version,
            buy_verdict: parts.buy_verdict,
            checks: parts.checks,
            volume: parts.volume,
            stop_state: parts.stop_state,
            measurements: parts.measurements,
        }
    }

    #[must_use]
    pub fn from_assessment(
        identity: RuleSignalSnapshotIdentity,
        assessment: &RuleSignalAssessment,
    ) -> Self {
        let signal_date = assessment
            .signal_date
            .unwrap_or_else(|| identity.raised_at.offset_calendar_date());
        Self {
            snapshot_id: identity.snapshot_id,
            occurrence_id: identity.occurrence_id,
            instrument: identity.instrument,
            market: identity.market,
            symbol: identity.symbol,
            direction: identity.direction,
            signal_date,
            raised_at: identity.raised_at,
            rule_version: assessment.rule_version.clone(),
            buy_verdict: assessment.buy_report.verdict(),
            checks: assessment.buy_report.checks().to_vec(),
            volume: assessment.buy_report.volume(),
            stop_state: assessment.stop_state,
            measurements: assessment.measurements,
        }
    }

    #[must_use]
    pub const fn snapshot_id(&self) -> &RuleSignalSnapshotId {
        &self.snapshot_id
    }

    #[must_use]
    pub const fn occurrence_id(&self) -> Option<&BuySignalOccurrenceId> {
        self.occurrence_id.as_ref()
    }

    #[must_use]
    pub const fn instrument(&self) -> &InstrumentId {
        &self.instrument
    }

    #[must_use]
    pub const fn market(&self) -> KnownMarket {
        self.market
    }

    #[must_use]
    pub const fn symbol(&self) -> &Symbol {
        &self.symbol
    }

    #[must_use]
    pub const fn direction(&self) -> RuleSignalDirection {
        self.direction
    }

    #[must_use]
    pub const fn signal_date(&self) -> CalendarDate {
        self.signal_date
    }

    #[must_use]
    pub const fn raised_at(&self) -> Timestamp {
        self.raised_at
    }

    #[must_use]
    pub const fn rule_version(&self) -> &RuleVersion {
        &self.rule_version
    }

    #[must_use]
    pub const fn buy_verdict(&self) -> BuyRuleVerdict {
        self.buy_verdict
    }

    #[must_use]
    pub fn checks(&self) -> &[ConditionCheck] {
        &self.checks
    }

    #[must_use]
    pub const fn volume(&self) -> VolumeOutcome {
        self.volume
    }

    #[must_use]
    pub const fn stop_state(&self) -> RuleStopState {
        self.stop_state
    }

    #[must_use]
    pub const fn measurements(&self) -> RuleMeasurements {
        self.measurements
    }

    #[must_use]
    pub fn met_conditions(&self) -> Vec<BuyConditionKind> {
        self.checks
            .iter()
            .filter(|check| check.outcome() == super::ConditionOutcome::Met)
            .map(|check| check.kind())
            .collect()
    }
}

#[derive(Debug, Clone, Copy)]
struct RuleParameters {
    trend: Window,
    short_trend: Window,
    year: Window,
    year_minimum: Window,
    squeeze_days: Window,
    breakout: Window,
    volume_short: Window,
    volume_long: Window,
    atr: Window,
    bar_span: Window,
    squeeze_span: Window,
    squeeze_long_span: Window,
    squeeze_short_span: Window,
    momentum_span: Window,
    atr_span: Window,
    risk_seconds: Seconds,
    price_ceiling: Whole,
    volume_ceiling: Whole,
    daily_jump: Whole,
    squeeze_variance_percent: Whole,
    near_high_floor: Amount,
    volume_spike_multiple: Amount,
}

impl RuleParameters {
    fn current() -> Self {
        Self {
            trend: TREND,
            short_trend: SHORT_TREND,
            year: YEAR,
            year_minimum: YEAR_MINIMUM,
            squeeze_days: SQUEEZE_DAYS,
            breakout: BREAKOUT,
            volume_short: VOLUME_SHORT,
            volume_long: VOLUME_LONG,
            atr: ATR,
            bar_span: BAR_SPAN,
            squeeze_span: SQUEEZE_SPAN,
            squeeze_long_span: SQUEEZE_LONG_SPAN,
            squeeze_short_span: SQUEEZE_SHORT_SPAN,
            momentum_span: MOMENTUM_SPAN,
            atr_span: ATR_SPAN,
            risk_seconds: RISK_SECONDS,
            price_ceiling: PRICE_CEILING,
            volume_ceiling: VOLUME_CEILING,
            daily_jump: DAILY_JUMP,
            squeeze_variance_percent: SQUEEZE_VARIANCE_PERCENT,
            near_high_floor: nine_tenths(),
            volume_spike_multiple: three(),
        }
    }
}

struct Fnv64(u64);

impl Fnv64 {
    const fn new() -> Self {
        Self(FNV_OFFSET_BASIS.0)
    }

    fn absorb_window(&mut self, value: Window) {
        for byte in value.0.to_le_bytes() {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(FNV_PRIME.0);
        }
    }

    fn absorb_seconds(&mut self, value: Seconds) {
        for byte in value.0.to_le_bytes() {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(FNV_PRIME.0);
        }
    }

    fn absorb_whole(&mut self, value: Whole) {
        for byte in value.0.to_le_bytes() {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(FNV_PRIME.0);
        }
    }

    fn absorb_amount(&mut self, value: Amount) {
        for byte in value.as_decimal().serialize() {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(FNV_PRIME.0);
        }
    }

    fn finish(self) -> RuleVersion {
        RuleVersion(format!("{:016x}", self.0))
    }
}

fn compute_version(params: &RuleParameters) -> RuleVersion {
    let mut hasher = Fnv64::new();
    for window in [
        params.trend,
        params.short_trend,
        params.year,
        params.year_minimum,
        params.squeeze_days,
        params.breakout,
        params.volume_short,
        params.volume_long,
        params.atr,
        params.bar_span,
        params.squeeze_span,
        params.squeeze_long_span,
        params.squeeze_short_span,
        params.momentum_span,
        params.atr_span,
    ] {
        hasher.absorb_window(window);
    }
    hasher.absorb_seconds(params.risk_seconds);
    for whole in [
        params.price_ceiling,
        params.volume_ceiling,
        params.daily_jump,
        params.squeeze_variance_percent,
    ] {
        hasher.absorb_whole(whole);
    }
    hasher.absorb_amount(params.near_high_floor);
    hasher.absorb_amount(params.volume_spike_multiple);
    hasher.finish()
}

fn ratio_of(numerator: Amount, denominator: Amount) -> Option<Ratio> {
    if denominator.as_decimal().is_zero() {
        return None;
    }
    crate::performance_arithmetic::Number::new(numerator.as_decimal())
        .div(crate::performance_arithmetic::Number::new(
            denominator.as_decimal(),
        ))
        .ok()
        .map(|value| Ratio::new(value.as_decimal()))
}

fn close_to_ma60(bars: &[Bar]) -> Option<Ratio> {
    let window = span(bars, TREND).ok()?;
    ratio_of(scaled(window.last.close, TREND), sum(window.all, close_of))
}

fn ma20_to_ma60(bars: &[Bar]) -> Option<Ratio> {
    let window = span(bars, TREND).ok()?;
    let short_sum = sum(last_n(window.all, SHORT_TREND), close_of);
    let long_sum = sum(window.all, close_of);
    ratio_of(scaled(short_sum, TREND), scaled(long_sum, SHORT_TREND))
}

fn close_to_year_high(bars: &[Bar]) -> Option<Ratio> {
    let latest = span(bars, YEAR_MINIMUM).ok()?.last;
    let peak = last_n(bars, YEAR)
        .iter()
        .map(|bar| bar.high)
        .fold(latest.high, larger);
    ratio_of(latest.close, peak)
}

fn relative_strength_20d(stock: Bar, bars: &[Bar], benchmark: &[Bar]) -> Option<Ratio> {
    let anchor = span(benchmark, BAR_SPAN).ok()?.last;
    if anchor.date < stock.date {
        return None;
    }
    let index = span(benchmark, MOMENTUM_SPAN).ok()?;
    let stock_then = close_on_or_before(bars, index.first.date)?;
    ratio_of(stock.close, stock_then)
        .zip(ratio_of(index.last.close, index.first.close))
        .map(|(stock_growth, index_growth)| {
            Ratio::new(
                minus(
                    Amount::new(stock_growth.as_decimal()),
                    Amount::new(index_growth.as_decimal()),
                )
                .as_decimal(),
            )
        })
}

fn close_to_prior_20d_high(bars: &[Bar]) -> Option<Ratio> {
    let window = span(bars, PRIOR_HIGH_SPAN).ok()?;
    let prior_high = window
        .all
        .iter()
        .rev()
        .skip(1)
        .take(BREAKOUT.0)
        .map(|bar| bar.high)
        .fold(Amount::new(Decimal::ZERO), larger);
    ratio_of(window.last.close, prior_high)
}

fn volume_ratio_5_to_60(bars: &[Bar]) -> Option<Ratio> {
    let window = span(bars, VOLUME_LONG).ok()?;
    let short = scaled(
        sum(last_n(window.all, VOLUME_SHORT), volume_of),
        VOLUME_LONG,
    );
    let long = scaled(sum(window.all, volume_of), VOLUME_SHORT);
    ratio_of(short, long)
}

fn stop_to_close(latest: Bar, stop: Option<TrailingStopOutcome>) -> Option<Ratio> {
    let line = match stop {
        Some(TrailingStopOutcome::Breached(line) | TrailingStopOutcome::Holding(line)) => line,
        Some(TrailingStopOutcome::Undetermined(_)) | None => return None,
    };
    ratio_of(line.as_money().amount(), latest.close)
}

#[must_use]
pub fn measure_rule_signal(
    inputs: &BuyRuleInputs<'_>,
    entry: Option<&HoldingEntry>,
) -> RuleSignalAssessment {
    let buy_report = assess_buy_rule(inputs);
    let stop_outcome = entry.map(|holding| assess_trailing_stop(inputs.bars, holding));
    let judgement = RuleJudgement::from_reports(&buy_report, stop_outcome);
    let stop_state = stop_outcome.map_or(RuleStopState::Unavailable, RuleStopState::from_outcome);
    let (measurements, signal_date) = match settled(inputs.bars) {
        Ok(series) => {
            if let Some(latest) = series.bars.last().copied() {
                let benchmark_bars = match settled(inputs.benchmark) {
                    Ok(found) => found.bars,
                    Err(_) => Vec::new(),
                };
                let values = RuleMeasurements {
                    close_to_ma60: close_to_ma60(&series.bars),
                    ma20_to_ma60: ma20_to_ma60(&series.bars),
                    close_to_year_high: close_to_year_high(&series.bars),
                    relative_strength_20d: relative_strength_20d(
                        latest,
                        &series.bars,
                        &benchmark_bars,
                    ),
                    close_to_prior_20d_high: close_to_prior_20d_high(&series.bars),
                    volume_ratio_5_to_60: volume_ratio_5_to_60(&series.bars),
                    stop_to_close: stop_to_close(latest, stop_outcome),
                };
                (values, Some(latest.date))
            } else {
                (RuleMeasurements::default(), None)
            }
        }
        Err(_) => (RuleMeasurements::default(), None),
    };
    RuleSignalAssessment {
        buy_report,
        stop_outcome,
        judgement,
        stop_state,
        measurements,
        signal_date,
        rule_version: RuleVersion::current(),
    }
}

#[cfg(test)]
mod tests;
