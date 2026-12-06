use rust_decimal::Decimal;

use crate::volatility_arithmetic::{
    quotient_or, saturating_difference, saturating_product, saturating_sum,
};
use crate::{
    Amount, CalendarDate, Candle, CandlePeriod, CandleStatus, Currency, DisclosureGrade,
    DisclosureRevision, Market, Money, Nanosecond, OffsetSeconds, Price, SpanSeconds, Symbol,
    TimeSpan, Timestamp, Transaction, TransactionKind, UntrustedText, grade_disclosure,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Window(usize);

const TREND: Window = Window(60);
const SHORT_TREND: Window = Window(20);
const YEAR: Window = Window(252);
const YEAR_MINIMUM: Window = Window(200);
const SQUEEZE_DAYS: Window = Window(5);
const BREAKOUT: Window = Window(20);
const VOLUME_SHORT: Window = Window(5);
const VOLUME_LONG: Window = Window(60);
const ATR: Window = Window(14);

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
    ImplausibleBars,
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
    pub const fn new(kind: BuyConditionKind, outcome: ConditionOutcome) -> Self {
        Self { kind, outcome }
    }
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

const BAR_SPAN: Window = Window(1);
const SQUEEZE_SPAN: Window = Window(65);
const SQUEEZE_LONG_SPAN: Window = Window(61);
const SQUEEZE_SHORT_SPAN: Window = Window(11);
const MOMENTUM_SPAN: Window = Window(21);
const ATR_SPAN: Window = Window(15);

#[derive(Debug, Clone, Copy)]
struct Seconds(u64);

const RISK_SECONDS: Seconds = Seconds(2_592_000);

#[derive(Debug, Clone, Copy)]
struct Whole(i64);

const PRICE_CEILING: Whole = Whole(1_000_000_000_000);
const VOLUME_CEILING: Whole = Whole(1_000_000_000_000_000);
const DAILY_JUMP: Whole = Whole(100);
const SQUEEZE_VARIANCE_PERCENT: Whole = Whole(64);

#[derive(Debug, Clone, Copy)]
struct Bar {
    date: CalendarDate,
    high: Amount,
    low: Amount,
    close: Amount,
    volume: Amount,
}

#[derive(Debug, Clone)]
struct Series {
    bars: Vec<Bar>,
    currency: Option<Currency>,
}

#[derive(Debug, Clone, Copy)]
struct Span<'bars> {
    all: &'bars [Bar],
    first: Bar,
    last: Bar,
}

fn zero() -> Amount {
    Amount::new(Decimal::ZERO)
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

fn whole(value: Whole) -> Amount {
    Amount::new(Decimal::new(value.0, 0))
}

fn count(window: Window) -> Amount {
    Amount::new(Decimal::from(window.0))
}

fn plus(left: Amount, right: Amount) -> Amount {
    saturating_sum(left, right)
}

fn minus(left: Amount, right: Amount) -> Amount {
    saturating_difference(left, right)
}

fn times(left: Amount, right: Amount) -> Amount {
    saturating_product(left, right)
}

fn scaled(value: Amount, window: Window) -> Amount {
    times(value, count(window))
}

fn larger(left: Amount, right: Amount) -> Amount {
    if left.as_decimal() >= right.as_decimal() {
        left
    } else {
        right
    }
}

fn above(left: Amount, right: Amount) -> Holds {
    if left.as_decimal() > right.as_decimal() {
        Holds::Yes
    } else {
        Holds::No
    }
}

fn sum(bars: &[Bar], pick: fn(&Bar) -> Amount) -> Amount {
    bars.iter().map(pick).fold(zero(), plus)
}

fn close_of(bar: &Bar) -> Amount {
    bar.close
}

fn volume_of(bar: &Bar) -> Amount {
    bar.volume
}

fn last_n(bars: &[Bar], window: Window) -> &[Bar] {
    bars.get(bars.len().saturating_sub(window.0)..)
        .unwrap_or(&[])
}

fn span(bars: &[Bar], window: Window) -> Result<Span<'_>, RuleShortfall> {
    bars.len()
        .checked_sub(window.0)
        .and_then(|start| bars.get(start..))
        .and_then(|all| {
            all.first().zip(all.last()).map(|(first, last)| Span {
                all,
                first: *first,
                last: *last,
            })
        })
        .ok_or(RuleShortfall::InsufficientBars)
}

fn bar_of(candle: &Candle) -> Bar {
    let values = candle.values();
    Bar {
        date: candle.time().date(),
        high: level(values.high()),
        low: level(values.low()),
        close: level(values.close()),
        volume: Amount::new(values.volume().as_decimal()),
    }
}

fn bounded(bars: &[Bar]) -> Holds {
    let ceiling = whole(PRICE_CEILING);
    let volume_ceiling = whole(VOLUME_CEILING);
    if bars.iter().all(|bar| {
        above(bar.high, ceiling) == Holds::No && above(bar.volume, volume_ceiling) == Holds::No
    }) {
        Holds::Yes
    } else {
        Holds::No
    }
}

fn steady(bars: &[Bar]) -> Holds {
    let jump = whole(DAILY_JUMP);
    if bars.array_windows::<2>().all(|[earlier, later]| {
        above(later.close, times(earlier.close, jump)) == Holds::No
            && above(earlier.close, times(later.close, jump)) == Holds::No
    }) {
        Holds::Yes
    } else {
        Holds::No
    }
}

fn settled(candles: &[Candle]) -> Result<Series, RuleShortfall> {
    let picked: Vec<&Candle> = candles
        .iter()
        .filter(|candle| {
            candle.time().period() == CandlePeriod::Daily
                && candle.status() == CandleStatus::Finalized
        })
        .collect();
    if picked
        .array_windows::<2>()
        .any(|[earlier, later]| earlier.time().date() >= later.time().date())
    {
        return Err(RuleShortfall::UnorderedBars);
    }
    let currency = picked.first().map(|candle| candle.values().currency());
    if picked
        .iter()
        .any(|candle| Some(candle.values().currency()) != currency)
    {
        return Err(RuleShortfall::CurrencyMismatch);
    }
    let bars: Vec<Bar> = picked.iter().map(|candle| bar_of(candle)).collect();
    match bounded(&bars) {
        Holds::Yes => Ok(Series { bars, currency }),
        Holds::No => Err(RuleShortfall::ImplausibleBars),
    }
}

fn close_above_long_average(bars: &[Bar]) -> Result<Holds, RuleShortfall> {
    let window = span(bars, TREND)?;
    Ok(above(
        scaled(window.last.close, TREND),
        sum(window.all, close_of),
    ))
}

fn short_average_above_long(bars: &[Bar]) -> Result<Holds, RuleShortfall> {
    let window = span(bars, TREND)?;
    let short = sum(last_n(window.all, SHORT_TREND), close_of);
    Ok(above(
        scaled(short, TREND),
        scaled(sum(window.all, close_of), SHORT_TREND),
    ))
}

fn near_year_high(bars: &[Bar]) -> Result<Holds, RuleShortfall> {
    let latest = span(bars, YEAR_MINIMUM)?.last;
    let peak = last_n(bars, YEAR)
        .iter()
        .map(|bar| bar.high)
        .fold(latest.high, larger);
    let floor = times(peak, nine_tenths());
    if latest.close.as_decimal() >= floor.as_decimal() {
        Ok(Holds::Yes)
    } else {
        Ok(Holds::No)
    }
}

fn close_on_or_before(bars: &[Bar], date: CalendarDate) -> Option<Amount> {
    bars.iter()
        .take_while(|bar| bar.date <= date)
        .last()
        .map(|bar| bar.close)
}

fn index_outperformance(bars: &[Bar], benchmark: &[Bar]) -> Result<Holds, RuleShortfall> {
    let stock = span(bars, BAR_SPAN)?.last;
    let anchor = span(benchmark, BAR_SPAN)
        .map_err(|_shortfall| RuleShortfall::MissingBenchmark)?
        .last;
    if anchor.date < stock.date {
        return Err(RuleShortfall::StaleBenchmark);
    }
    let index =
        span(benchmark, MOMENTUM_SPAN).map_err(|_shortfall| RuleShortfall::MissingBenchmark)?;
    let stock_then =
        close_on_or_before(bars, index.first.date).ok_or(RuleShortfall::InsufficientBars)?;
    Ok(above(
        times(stock.close, index.first.close),
        times(index.last.close, stock_then),
    ))
}

fn daily_returns(bars: &[Bar]) -> Vec<Amount> {
    let one = Amount::new(Decimal::ONE);
    bars.array_windows::<2>()
        .map(|[previous, current]| minus(quotient_or(current.close, previous.close, one), one))
        .collect()
}

fn sample_variance(values: &[Amount]) -> Amount {
    let count = Amount::new(Decimal::from(values.len()));
    let mean = quotient_or(values.iter().copied().fold(zero(), plus), count, zero());
    let squares = values
        .iter()
        .map(|value| {
            let deviation = minus(*value, mean);
            times(deviation, deviation)
        })
        .fold(zero(), plus);
    quotient_or(squares, minus(count, Amount::new(Decimal::ONE)), zero())
}

fn squeezed_at(bars: &[Bar]) -> Holds {
    let long = sample_variance(&daily_returns(last_n(bars, SQUEEZE_LONG_SPAN)));
    let short = sample_variance(&daily_returns(last_n(bars, SQUEEZE_SHORT_SPAN)));
    let scaled_long = times(
        long,
        Amount::new(Decimal::new(SQUEEZE_VARIANCE_PERCENT.0, 2)),
    );
    if long.as_decimal() > Decimal::ZERO && above(scaled_long, short) == Holds::Yes {
        Holds::Yes
    } else {
        Holds::No
    }
}

fn squeeze_breakout(bars: &[Bar]) -> Result<Holds, RuleShortfall> {
    let window = span(bars, SQUEEZE_SPAN)?;
    if steady(window.all) == Holds::No {
        return Err(RuleShortfall::ImplausibleBars);
    }
    let squeezed = (0..SQUEEZE_DAYS.0).any(|offset| {
        let upto = window
            .all
            .get(..window.all.len().saturating_sub(offset))
            .unwrap_or(&[]);
        squeezed_at(upto) == Holds::Yes
    });
    let prior_high = window
        .all
        .iter()
        .rev()
        .skip(1)
        .take(BREAKOUT.0)
        .map(|bar| bar.high)
        .fold(zero(), larger);
    if squeezed && above(window.last.close, prior_high) == Holds::Yes {
        Ok(Holds::Yes)
    } else {
        Ok(Holds::No)
    }
}

fn no_risk_disclosure(disclosures: &[RiskDisclosureFact], judged_at: Timestamp) -> Holds {
    let start = TimeSpan::try_new(SpanSeconds::new(RISK_SECONDS.0), Nanosecond::new(0))
        .ok()
        .and_then(|span| judged_at.checked_sub(span).ok());
    let risky = disclosures.iter().any(|fact| {
        start.is_none_or(|from| from <= fact.filed_at)
            && fact.filed_at <= judged_at
            && grade_disclosure(&fact.title, DisclosureRevision::Original)
                == DisclosureGrade::Urgent
    });
    if risky { Holds::No } else { Holds::Yes }
}

fn volume_outcome(bars: &[Bar]) -> VolumeOutcome {
    match span(bars, VOLUME_LONG) {
        Ok(window) => {
            let short = scaled(
                sum(last_n(window.all, VOLUME_SHORT), volume_of),
                VOLUME_LONG,
            );
            let long = times(scaled(sum(window.all, volume_of), VOLUME_SHORT), three());
            match above(short, long) {
                Holds::Yes => VolumeOutcome::Spike,
                Holds::No => VolumeOutcome::Normal,
            }
        }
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
    let series = match settled(inputs.bars) {
        Ok(found) => found,
        Err(shortfall) => return undetermined_report(shortfall),
    };
    let bars = &series.bars;
    let benchmark = settled(inputs.benchmark);
    let checks = BuyConditionKind::ALL
        .iter()
        .map(|kind| {
            let result = match kind {
                BuyConditionKind::CloseAboveLongAverage => close_above_long_average(bars),
                BuyConditionKind::ShortAverageAboveLong => short_average_above_long(bars),
                BuyConditionKind::NearYearHigh => near_year_high(bars),
                BuyConditionKind::IndexOutperformance => match &benchmark {
                    Ok(index) => index_outperformance(bars, &index.bars),
                    Err(_shortfall) => Err(RuleShortfall::MissingBenchmark),
                },
                BuyConditionKind::SqueezeBreakout => squeeze_breakout(bars),
                BuyConditionKind::NoRiskDisclosure => {
                    Ok(no_risk_disclosure(inputs.disclosures, inputs.judged_at))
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
        volume: volume_outcome(bars),
    }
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

fn distance(left: Amount, right: Amount) -> Amount {
    Amount::new(minus(left, right).as_decimal().abs())
}

fn true_range(previous: &Bar, current: &Bar) -> Amount {
    larger(
        minus(current.high, current.low),
        larger(
            distance(current.high, previous.close),
            distance(current.low, previous.close),
        ),
    )
}

fn trailing(series: &Series, entry: &HoldingEntry) -> Result<TrailingStopOutcome, RuleShortfall> {
    let currency = entry.price.as_money().currency();
    if series.currency.is_some_and(|found| found != currency) {
        return Err(RuleShortfall::CurrencyMismatch);
    }
    let window = span(&series.bars, ATR_SPAN)?;
    let ranges = window
        .all
        .array_windows::<2>()
        .map(|[previous, current]| true_range(previous, current))
        .fold(zero(), plus);
    let peak = series
        .bars
        .iter()
        .filter(|bar| bar.date >= entry.date)
        .map(|bar| bar.close)
        .fold(level(entry.price), larger);
    let scaled_line = minus(scaled(peak, ATR), times(ranges, three()));
    let line = TrailingStopLine(Money::new(
        quotient_or(scaled_line, count(ATR), zero()),
        currency,
    ));
    match above(scaled_line, scaled(window.last.close, ATR)) {
        Holds::Yes => Ok(TrailingStopOutcome::Breached(line)),
        Holds::No => Ok(TrailingStopOutcome::Holding(line)),
    }
}

#[must_use]
pub fn assess_trailing_stop(candles: &[Candle], entry: &HoldingEntry) -> TrailingStopOutcome {
    match settled(candles).and_then(|series| trailing(&series, entry)) {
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

fn step(position: Position, row: &Transaction) -> Position {
    let data = row.data();
    let quantity = Amount::new(
        data.quantity
            .map_or(Decimal::ZERO, |value| value.as_decimal()),
    );
    match (&data.kind, position) {
        (TransactionKind::Buy | TransactionKind::SecuritiesTransferIn, Position::Flat) => {
            Position::Open(trade_date(row), quantity)
        }
        (
            TransactionKind::Buy | TransactionKind::SecuritiesTransferIn,
            Position::Open(opened, held),
        ) => Position::Open(opened, plus(held, quantity)),
        (
            TransactionKind::Sell | TransactionKind::SecuritiesTransferOut,
            Position::Open(opened, held),
        ) => {
            let left = minus(held, quantity);
            if left.as_decimal() <= Decimal::ZERO {
                Position::Flat
            } else {
                Position::Open(opened, left)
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
        ) => position,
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
    match rows.into_iter().fold(Position::Flat, step) {
        Position::Open(date, _held) => Some(HoldingEntry { date, price }),
        Position::Flat => None,
    }
}

#[must_use]
pub fn estimated_entry(candles: &[Candle], price: Price) -> Option<HoldingEntry> {
    let paid = level(price).as_decimal();
    let series = settled(candles).ok()?;
    series
        .bars
        .iter()
        .rev()
        .find(|bar| bar.low.as_decimal() <= paid && paid <= bar.high.as_decimal())
        .or_else(|| series.bars.first())
        .map(|bar| HoldingEntry {
            date: bar.date,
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

mod measure;
pub use measure::{
    RuleMeasurements, RuleSignalAssessment, RuleSignalDirection, RuleSignalSnapshot,
    RuleSignalSnapshotId, RuleSignalSnapshotIdError, RuleSignalSnapshotIdentity,
    RuleSignalSnapshotParts, RuleStopState, RuleVersion, RuleVersionError, measure_rule_signal,
};

#[cfg(test)]
mod parity_tests;
#[cfg(test)]
mod tests;
