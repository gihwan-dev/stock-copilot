use rust_decimal::Decimal;

use crate::exact_arithmetic::{RatioQuotient, add, divide, multiply, subtract};
use crate::volatility_arithmetic::{VarianceOrder, compare_return_variances};
use crate::{
    Amount, CalendarDate, Candle, CandlePeriod, CandleStatus, DisclosureGrade, DisclosureRevision,
    Market, Money, OffsetSeconds, Price, Ratio, Symbol, TimeSpan, Timestamp, Transaction,
    TransactionKind, UntrustedText, grade_disclosure,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Window(usize);

const TREND: Window = Window(60);
const SHORT_TREND: Window = Window(20);
const YEAR: Window = Window(252);
const YEAR_MINIMUM: Window = Window(200);
const MOMENTUM_LAG: Window = Window(20);
const SQUEEZE_SHORT: Window = Window(10);
const SQUEEZE_LONG: Window = Window(60);
const SQUEEZE_DAYS: Window = Window(5);
const BREAKOUT: Window = Window(20);
const VOLUME_SHORT: Window = Window(5);
const VOLUME_LONG: Window = Window(60);
const ATR: Window = Window(14);
const RISK_DAYS: Window = Window(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Offset(i32);

const KR_OFFSET: Offset = Offset(32_400);
const US_OFFSET: Offset = Offset(-18_000);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BuyConditionKind {
    CloseAboveLongAverage,
    ShortAverageAboveLong,
    NearYearHigh,
    IndexOutperformance,
    SqueezeBreakout,
    NoRiskDisclosure,
}

impl BuyConditionKind {
    pub const ALL: [Self; 6] = [
        Self::CloseAboveLongAverage,
        Self::ShortAverageAboveLong,
        Self::NearYearHigh,
        Self::IndexOutperformance,
        Self::SqueezeBreakout,
        Self::NoRiskDisclosure,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleShortfall {
    InsufficientBars,
    MissingBenchmark,
    StaleBenchmark,
    UnorderedBars,
    CurrencyMismatch,
    Arithmetic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConditionOutcome {
    Met,
    Unmet,
    Undetermined(RuleShortfall),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConditionCheck {
    kind: BuyConditionKind,
    outcome: ConditionOutcome,
}

impl ConditionCheck {
    #[must_use]
    pub const fn kind(self) -> BuyConditionKind {
        self.kind
    }
    #[must_use]
    pub const fn outcome(self) -> ConditionOutcome {
        self.outcome
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeOutcome {
    Normal,
    Spike,
    Undetermined(RuleShortfall),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuyRuleVerdict {
    Met,
    Unmet,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuyRuleReport {
    checks: Vec<ConditionCheck>,
    volume: VolumeOutcome,
}

impl BuyRuleReport {
    #[must_use]
    pub fn checks(&self) -> &[ConditionCheck] {
        &self.checks
    }
    #[must_use]
    pub const fn volume(&self) -> VolumeOutcome {
        self.volume
    }
    #[must_use]
    pub fn met_conditions(&self) -> Vec<BuyConditionKind> {
        self.checks
            .iter()
            .filter(|check| check.outcome == ConditionOutcome::Met)
            .map(|check| check.kind)
            .collect()
    }
    #[must_use]
    pub fn verdict(&self) -> BuyRuleVerdict {
        let every = BuyConditionKind::ALL.iter().all(|kind| {
            self.checks
                .iter()
                .any(|check| check.kind == *kind && check.outcome == ConditionOutcome::Met)
        });
        match (every, self.volume) {
            (true, VolumeOutcome::Normal) => BuyRuleVerdict::Met,
            (
                true | false,
                VolumeOutcome::Normal | VolumeOutcome::Spike | VolumeOutcome::Undetermined(_),
            ) => BuyRuleVerdict::Unmet,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RiskDisclosureFact {
    pub title: UntrustedText,
    pub filed_at: Timestamp,
}

#[derive(Debug, Clone, Copy)]
pub struct BuyRuleInputs<'facts> {
    pub bars: &'facts [Candle],
    pub benchmark: &'facts [Candle],
    pub disclosures: &'facts [RiskDisclosureFact],
    pub judged_at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Holds {
    Yes,
    No,
}

fn count(window: Window) -> Result<Amount, RuleShortfall> {
    u64::try_from(window.0)
        .map(|value| Amount::new(Decimal::from(value)))
        .map_err(|_overflow| RuleShortfall::Arithmetic)
}

fn nine_tenths() -> Amount {
    Amount::new(Decimal::new(9, 1))
}

fn three() -> Amount {
    Amount::new(Decimal::new(3, 0))
}

fn level(price: Price) -> Amount {
    price.as_money().amount()
}

fn close(candle: &Candle) -> Amount {
    level(candle.values().close())
}

fn high(candle: &Candle) -> Amount {
    level(candle.values().high())
}

fn low(candle: &Candle) -> Amount {
    level(candle.values().low())
}

fn plus(left: Amount, right: Amount) -> Result<Amount, RuleShortfall> {
    add(left, right).map_err(|_error| RuleShortfall::Arithmetic)
}

fn minus(left: Amount, right: Amount) -> Result<Amount, RuleShortfall> {
    subtract(left, right).map_err(|_error| RuleShortfall::Arithmetic)
}

fn times(left: Amount, right: Amount) -> Result<Amount, RuleShortfall> {
    multiply(left, right).map_err(|_error| RuleShortfall::Arithmetic)
}

fn total(mut values: impl Iterator<Item = Amount>) -> Result<Amount, RuleShortfall> {
    values.try_fold(Amount::new(Decimal::ZERO), plus)
}

fn maximum(values: impl Iterator<Item = Amount>) -> Result<Amount, RuleShortfall> {
    values
        .max_by(|left, right| left.as_decimal().cmp(&right.as_decimal()))
        .ok_or(RuleShortfall::InsufficientBars)
}

fn above(left: Amount, right: Amount) -> Holds {
    if left.as_decimal() > right.as_decimal() {
        Holds::Yes
    } else {
        Holds::No
    }
}

fn settled(candles: &[Candle]) -> Result<Vec<&Candle>, RuleShortfall> {
    let bars: Vec<&Candle> = candles
        .iter()
        .filter(|candle| {
            candle.time().period() == CandlePeriod::Daily
                && candle.status() == CandleStatus::Finalized
        })
        .collect();
    if bars
        .array_windows::<2>()
        .any(|[earlier, later]| earlier.time().date() >= later.time().date())
    {
        return Err(RuleShortfall::UnorderedBars);
    }
    if bars.first().is_some_and(|first| {
        bars.iter()
            .any(|bar| bar.values().currency() != first.values().currency())
    }) {
        return Err(RuleShortfall::CurrencyMismatch);
    }
    Ok(bars)
}

fn tail<'bars>(
    bars: &'bars [&'bars Candle],
    window: Window,
) -> Result<&'bars [&'bars Candle], RuleShortfall> {
    bars.len()
        .checked_sub(window.0)
        .and_then(|start| bars.get(start..))
        .ok_or(RuleShortfall::InsufficientBars)
}

fn last<'bars>(bars: &[&'bars Candle]) -> Result<&'bars Candle, RuleShortfall> {
    bars.last().copied().ok_or(RuleShortfall::InsufficientBars)
}

fn closes(bars: &[&Candle], window: Window) -> Result<Amount, RuleShortfall> {
    total(tail(bars, window)?.iter().map(|bar| close(bar)))
}

fn close_above_long_average(bars: &[&Candle]) -> Result<Holds, RuleShortfall> {
    let long = closes(bars, TREND)?;
    let scaled = times(close(last(bars)?), count(TREND)?)?;
    Ok(above(scaled, long))
}

fn short_average_above_long(bars: &[&Candle]) -> Result<Holds, RuleShortfall> {
    let long = closes(bars, TREND)?;
    let short = closes(bars, SHORT_TREND)?;
    Ok(above(
        times(short, count(TREND)?)?,
        times(long, count(SHORT_TREND)?)?,
    ))
}

fn near_year_high(bars: &[&Candle]) -> Result<Holds, RuleShortfall> {
    if bars.len() < YEAR_MINIMUM.0 {
        return Err(RuleShortfall::InsufficientBars);
    }
    let window = tail(bars, Window(YEAR.0.min(bars.len())))?;
    let peak = maximum(window.iter().map(|bar| high(bar)))?;
    let floor = times(peak, nine_tenths())?;
    if close(last(bars)?).as_decimal() >= floor.as_decimal() {
        Ok(Holds::Yes)
    } else {
        Ok(Holds::No)
    }
}

fn close_on_or_before(bars: &[&Candle], date: CalendarDate) -> Option<Amount> {
    bars.iter()
        .take_while(|bar| bar.time().date() <= date)
        .last()
        .map(|bar| close(bar))
}

fn index_outperformance(bars: &[&Candle], benchmark: &[&Candle]) -> Result<Holds, RuleShortfall> {
    let stock_last = last(bars)?.time().date();
    let anchor = last(benchmark).map_err(|_shortfall| RuleShortfall::MissingBenchmark)?;
    if anchor.time().date() < stock_last {
        return Err(RuleShortfall::StaleBenchmark);
    }
    let lagged = tail(benchmark, Window(MOMENTUM_LAG.0.saturating_add(1)))
        .map_err(|_shortfall| RuleShortfall::MissingBenchmark)?;
    let then = lagged
        .first()
        .copied()
        .ok_or(RuleShortfall::MissingBenchmark)?;
    let stock_now =
        close_on_or_before(bars, anchor.time().date()).ok_or(RuleShortfall::InsufficientBars)?;
    let stock_then =
        close_on_or_before(bars, then.time().date()).ok_or(RuleShortfall::InsufficientBars)?;
    let stock = times(stock_now, close(then))?;
    let index = times(close(anchor), stock_then)?;
    Ok(above(stock, index))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BenchmarkFreshness {
    Current,
    Outdated,
}

#[must_use]
pub fn latest_settled_date(candles: &[Candle]) -> Option<CalendarDate> {
    candles
        .iter()
        .filter(|candle| {
            candle.time().period() == CandlePeriod::Daily
                && candle.status() == CandleStatus::Finalized
        })
        .map(|candle| candle.time().date())
        .max()
}

#[must_use]
pub fn benchmark_freshness(fetched_for: CalendarDate, bars: &[Candle]) -> BenchmarkFreshness {
    match latest_settled_date(bars) {
        Some(latest) if latest > fetched_for => BenchmarkFreshness::Outdated,
        Some(_) | None => BenchmarkFreshness::Current,
    }
}

fn owned(bars: &[&Candle]) -> Vec<Candle> {
    bars.iter().map(|bar| (*bar).clone()).collect()
}

fn squeezed_before(bars: &[&Candle], offset: Window) -> Result<Holds, RuleShortfall> {
    let end = bars
        .len()
        .checked_sub(offset.0)
        .ok_or(RuleShortfall::InsufficientBars)?;
    let upto = bars.get(..end).ok_or(RuleShortfall::InsufficientBars)?;
    let long = tail(upto, Window(SQUEEZE_LONG.0.saturating_add(1)))?;
    let short = tail(upto, Window(SQUEEZE_SHORT.0.saturating_add(1)))?;
    match compare_return_variances(&owned(short), &owned(long), Ratio::new(Decimal::new(64, 2))) {
        Ok(VarianceOrder::ShortBelowScaledLong) => Ok(Holds::Yes),
        Ok(VarianceOrder::NotBelow) => Ok(Holds::No),
        Err(_error) => Err(RuleShortfall::Arithmetic),
    }
}

fn squeeze_breakout(bars: &[&Candle]) -> Result<Holds, RuleShortfall> {
    let needed = SQUEEZE_LONG.0.saturating_add(SQUEEZE_DAYS.0);
    tail(bars, Window(needed))?;
    let mut squeezed = Holds::No;
    for offset in 0..SQUEEZE_DAYS.0 {
        if squeezed_before(bars, Window(offset))? == Holds::Yes {
            squeezed = Holds::Yes;
        }
    }
    let recent = tail(bars, Window(BREAKOUT.0.saturating_add(1)))?;
    let prior = recent
        .get(..BREAKOUT.0)
        .ok_or(RuleShortfall::InsufficientBars)?;
    let prior_high = maximum(prior.iter().map(|bar| high(bar)))?;
    let broke = above(close(last(bars)?), prior_high);
    Ok(match (squeezed, broke) {
        (Holds::Yes, Holds::Yes) => Holds::Yes,
        (Holds::Yes | Holds::No, Holds::No) | (Holds::No, Holds::Yes) => Holds::No,
    })
}

fn risk_window_start(judged_at: Timestamp) -> Result<Timestamp, RuleShortfall> {
    let mut start = judged_at;
    for _ in 0..RISK_DAYS.0 {
        start = start
            .checked_sub(TimeSpan::DAY)
            .map_err(|_error| RuleShortfall::Arithmetic)?;
    }
    Ok(start)
}

fn no_risk_disclosure(
    disclosures: &[RiskDisclosureFact],
    judged_at: Timestamp,
) -> Result<Holds, RuleShortfall> {
    let start = risk_window_start(judged_at)?;
    let risky = disclosures.iter().any(|fact| {
        start <= fact.filed_at
            && fact.filed_at <= judged_at
            && grade_disclosure(&fact.title, DisclosureRevision::Original)
                == DisclosureGrade::Urgent
    });
    if risky { Ok(Holds::No) } else { Ok(Holds::Yes) }
}

fn volume_outcome(bars: &[&Candle]) -> VolumeOutcome {
    let volumes = |window| -> Result<Amount, RuleShortfall> {
        let recent = tail(bars, window)?;
        total(
            recent
                .iter()
                .map(|bar| Amount::new(bar.values().volume().as_decimal())),
        )
    };
    let compared = (|| -> Result<Holds, RuleShortfall> {
        let short = times(volumes(VOLUME_SHORT)?, count(VOLUME_LONG)?)?;
        let long = times(times(volumes(VOLUME_LONG)?, count(VOLUME_SHORT)?)?, three())?;
        Ok(above(short, long))
    })();
    match compared {
        Ok(Holds::Yes) => VolumeOutcome::Spike,
        Ok(Holds::No) => VolumeOutcome::Normal,
        Err(shortfall) => VolumeOutcome::Undetermined(shortfall),
    }
}

fn outcome_of(result: Result<Holds, RuleShortfall>) -> ConditionOutcome {
    match result {
        Ok(Holds::Yes) => ConditionOutcome::Met,
        Ok(Holds::No) => ConditionOutcome::Unmet,
        Err(shortfall) => ConditionOutcome::Undetermined(shortfall),
    }
}

fn undetermined_report(shortfall: RuleShortfall) -> BuyRuleReport {
    BuyRuleReport {
        checks: BuyConditionKind::ALL
            .iter()
            .map(|kind| ConditionCheck {
                kind: *kind,
                outcome: ConditionOutcome::Undetermined(shortfall),
            })
            .collect(),
        volume: VolumeOutcome::Undetermined(shortfall),
    }
}

#[must_use]
pub fn assess_buy_rule(inputs: &BuyRuleInputs<'_>) -> BuyRuleReport {
    let bars = match settled(inputs.bars) {
        Ok(found) => found,
        Err(shortfall) => return undetermined_report(shortfall),
    };
    let benchmark = settled(inputs.benchmark);
    let checks = BuyConditionKind::ALL
        .iter()
        .map(|kind| {
            let result = match kind {
                BuyConditionKind::CloseAboveLongAverage => close_above_long_average(&bars),
                BuyConditionKind::ShortAverageAboveLong => short_average_above_long(&bars),
                BuyConditionKind::NearYearHigh => near_year_high(&bars),
                BuyConditionKind::IndexOutperformance => match &benchmark {
                    Ok(index) => index_outperformance(&bars, index),
                    Err(_shortfall) => Err(RuleShortfall::MissingBenchmark),
                },
                BuyConditionKind::SqueezeBreakout => squeeze_breakout(&bars),
                BuyConditionKind::NoRiskDisclosure => {
                    no_risk_disclosure(inputs.disclosures, inputs.judged_at)
                }
            };
            ConditionCheck {
                kind: *kind,
                outcome: outcome_of(result),
            }
        })
        .collect();
    BuyRuleReport {
        checks,
        volume: volume_outcome(&bars),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrailingStopLine(Money);

impl TrailingStopLine {
    #[must_use]
    pub const fn new(value: Money) -> Self {
        Self(value)
    }
    #[must_use]
    pub const fn as_money(&self) -> Money {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrailingStopOutcome {
    Breached(TrailingStopLine),
    Holding(TrailingStopLine),
    Undetermined(RuleShortfall),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HoldingEntry {
    pub date: CalendarDate,
    pub price: Price,
}

fn distance(left: Amount, right: Amount) -> Result<Amount, RuleShortfall> {
    minus(left, right).map(|value| Amount::new(value.as_decimal().abs()))
}

fn true_range(previous: &Candle, current: &Candle) -> Result<Amount, RuleShortfall> {
    let span = minus(high(current), low(current))?;
    let up = distance(high(current), close(previous))?;
    let down = distance(low(current), close(previous))?;
    maximum([span, up, down].into_iter())
}

fn range_total(bars: &[&Candle]) -> Result<Amount, RuleShortfall> {
    let window = tail(bars, Window(ATR.0.saturating_add(1)))?;
    let ranges = window
        .array_windows::<2>()
        .map(|[previous, current]| true_range(previous, current))
        .collect::<Result<Vec<Amount>, RuleShortfall>>()?;
    total(ranges.into_iter())
}

fn stop_line(peak: Amount, ranges: Amount) -> Result<Amount, RuleShortfall> {
    let width = times(ranges, three())?;
    let scaled = minus(times(peak, count(ATR)?)?, width)?;
    match divide(scaled, count(ATR)?) {
        Ok(RatioQuotient::Exact(value)) => Ok(Amount::new(value.as_decimal())),
        Ok(RatioQuotient::Approximate(value)) => Ok(Amount::new(value.as_decimal())),
        Err(_error) => Err(RuleShortfall::Arithmetic),
    }
}

fn trailing(bars: &[&Candle], entry: &HoldingEntry) -> Result<TrailingStopOutcome, RuleShortfall> {
    let currency = entry.price.as_money().currency();
    if bars.iter().any(|bar| bar.values().currency() != currency) {
        return Err(RuleShortfall::CurrencyMismatch);
    }
    let latest = last(bars)?;
    let ranges = range_total(bars)?;
    let peak = maximum(
        bars.iter()
            .filter(|bar| bar.time().date() >= entry.date)
            .map(|bar| close(bar))
            .chain(std::iter::once(level(entry.price))),
    )?;
    let scaled_close = times(close(latest), count(ATR)?)?;
    let scaled_line = minus(times(peak, count(ATR)?)?, times(ranges, three())?)?;
    let line = TrailingStopLine(Money::new(stop_line(peak, ranges)?, currency));
    match above(scaled_line, scaled_close) {
        Holds::Yes => Ok(TrailingStopOutcome::Breached(line)),
        Holds::No => Ok(TrailingStopOutcome::Holding(line)),
    }
}

#[must_use]
pub fn assess_trailing_stop(candles: &[Candle], entry: &HoldingEntry) -> TrailingStopOutcome {
    match settled(candles).and_then(|bars| trailing(&bars, entry)) {
        Ok(outcome) => outcome,
        Err(shortfall) => TrailingStopOutcome::Undetermined(shortfall),
    }
}

fn trade_date(transaction: &Transaction) -> CalendarDate {
    let data = transaction.data();
    let offset = match data.market {
        Market::Us => OffsetSeconds::new(US_OFFSET.0),
        Market::Kr | Market::Unknown(_) => OffsetSeconds::new(KR_OFFSET.0),
    };
    data.transaction_time
        .and_then(|time| time.date_at_offset(offset).ok())
        .unwrap_or(data.settlement_date)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Position {
    Flat,
    Open(CalendarDate, Amount),
}

fn step(position: Position, row: &Transaction) -> Option<Position> {
    let data = row.data();
    let quantity = Amount::new(
        data.quantity
            .map_or(Decimal::ZERO, |value| value.as_decimal()),
    );
    let zero = Amount::new(Decimal::ZERO);
    match (&data.kind, position) {
        (TransactionKind::Buy | TransactionKind::SecuritiesTransferIn, Position::Flat) => {
            Some(Position::Open(trade_date(row), quantity))
        }
        (
            TransactionKind::Buy | TransactionKind::SecuritiesTransferIn,
            Position::Open(opened, held),
        ) => add(held, quantity)
            .ok()
            .map(|sum| Position::Open(opened, sum)),
        (
            TransactionKind::Sell | TransactionKind::SecuritiesTransferOut,
            Position::Open(opened, held),
        ) => {
            let left = subtract(held, quantity).ok()?;
            if left.as_decimal() <= zero.as_decimal() {
                Some(Position::Flat)
            } else {
                Some(Position::Open(opened, left))
            }
        }
        (TransactionKind::Sell | TransactionKind::SecuritiesTransferOut, Position::Flat)
        | (
            TransactionKind::Deposit
            | TransactionKind::Withdrawal
            | TransactionKind::ExchangeIn
            | TransactionKind::ExchangeOut
            | TransactionKind::Dividend
            | TransactionKind::Interest
            | TransactionKind::Fee
            | TransactionKind::Unknown(_),
            Position::Flat | Position::Open(..),
        ) => Some(position),
    }
}

#[must_use]
pub fn holding_entry<'rows, Rows: Iterator<Item = &'rows Transaction>>(
    transactions: Rows,
    instrument: (&Market, &Symbol),
    price: Price,
) -> Option<HoldingEntry> {
    let (market, symbol) = instrument;
    let mut rows: Vec<&Transaction> = transactions
        .filter(|row| {
            let data = row.data();
            &data.market == market && data.symbol.as_ref() == Some(symbol)
        })
        .collect();
    rows.sort_by_key(|row| trade_date(row));
    let position = rows.into_iter().try_fold(Position::Flat, step)?;
    match position {
        Position::Open(date, _held) => Some(HoldingEntry { date, price }),
        Position::Flat => None,
    }
}

#[must_use]
pub fn estimated_entry(candles: &[Candle], price: Price) -> Option<HoldingEntry> {
    let bars = settled(candles).ok()?;
    let paid = level(price).as_decimal();
    let crossed = bars
        .iter()
        .rev()
        .find(|bar| low(bar).as_decimal() <= paid && paid <= high(bar).as_decimal());
    crossed.or_else(|| bars.first()).map(|bar| HoldingEntry {
        date: bar.time().date(),
        price,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopJudgement {
    Breached(TrailingStopLine),
    Holding(TrailingStopLine),
    Unavailable,
}

impl StopJudgement {
    #[must_use]
    pub const fn from_outcome(outcome: TrailingStopOutcome) -> Self {
        match outcome {
            TrailingStopOutcome::Breached(line) => Self::Breached(line),
            TrailingStopOutcome::Holding(line) => Self::Holding(line),
            TrailingStopOutcome::Undetermined(_) => Self::Unavailable,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleJudgement {
    buy: BuyRuleVerdict,
    met: Vec<BuyConditionKind>,
    stop: StopJudgement,
}

impl RuleJudgement {
    #[must_use]
    pub fn from_reports(buy: &BuyRuleReport, stop: Option<TrailingStopOutcome>) -> Self {
        Self {
            buy: buy.verdict(),
            met: buy.met_conditions(),
            stop: stop.map_or(StopJudgement::Unavailable, StopJudgement::from_outcome),
        }
    }
    #[must_use]
    pub const fn from_parts(
        buy: BuyRuleVerdict,
        met: Vec<BuyConditionKind>,
        stop: StopJudgement,
    ) -> Self {
        Self { buy, met, stop }
    }
    #[must_use]
    pub const fn buy(&self) -> BuyRuleVerdict {
        self.buy
    }
    #[must_use]
    pub fn met(&self) -> &[BuyConditionKind] {
        &self.met
    }
    #[must_use]
    pub const fn stop(&self) -> &StopJudgement {
        &self.stop
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignalRule {
    Probability,
    Conditions(RuleJudgement),
}

#[cfg(test)]
mod tests;
