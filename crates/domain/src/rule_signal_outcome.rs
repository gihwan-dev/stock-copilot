use rust_decimal::Decimal;

use crate::{
    Amount, CalendarDate, Candle, CandlePeriod, CandleStatus, Currency, KnownMarket, Ratio,
    RuleSignalDirection, RuleSignalSnapshotId, Timestamp,
};

#[derive(Debug, Clone, Copy)]
struct BarCount(usize);

const LIQUIDATION_DAYS: BarCount = BarCount(10);
const CONFIRMATION_DAYS: BarCount = BarCount(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutcomeHorizonError {
    UnsupportedDays,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TradingDayCount(u16);

impl TradingDayCount {
    pub fn try_new(days: u16) -> Result<Self, OutcomeHorizonError> {
        match days {
            5 | 20 | 60 => Ok(Self(days)),
            _ => Err(OutcomeHorizonError::UnsupportedDays),
        }
    }

    #[must_use]
    pub const fn as_u16(&self) -> &u16 {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OutcomeHorizon {
    Five,
    Twenty,
    Sixty,
}

impl OutcomeHorizon {
    pub const ALL: [Self; 3] = [Self::Five, Self::Twenty, Self::Sixty];

    #[must_use]
    pub const fn days(self) -> TradingDayCount {
        match self {
            Self::Five => TradingDayCount(5),
            Self::Twenty => TradingDayCount(20),
            Self::Sixty => TradingDayCount(60),
        }
    }

    #[must_use]
    pub const fn from_days(days: TradingDayCount) -> Option<Self> {
        match days.0 {
            5 => Some(Self::Five),
            20 => Some(Self::Twenty),
            60 => Some(Self::Sixty),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RuleOutcomeEntryBasis {
    NextTradingDayOpen,
    OpenAfterRaisedDay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RuleOutcomeExitKind {
    Matured,
    Delisted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RuleOutcomeUnavailable {
    MissingBars,
    TradingHalt,
    MissingBenchmark,
    PriceDiscontinuity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedRuleOutcomeParts {
    pub entry_date: CalendarDate,
    pub exit_date: CalendarDate,
    pub entry_basis: RuleOutcomeEntryBasis,
    pub exit_kind: RuleOutcomeExitKind,
    pub net_return: Ratio,
    pub benchmark_return: Ratio,
    pub excess_return: Ratio,
    pub mae: Ratio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedRuleOutcome {
    entry_date: CalendarDate,
    exit_date: CalendarDate,
    entry_basis: RuleOutcomeEntryBasis,
    exit_kind: RuleOutcomeExitKind,
    net_return: Ratio,
    benchmark_return: Ratio,
    excess_return: Ratio,
    mae: Ratio,
}

impl ResolvedRuleOutcome {
    #[must_use]
    pub const fn from_parts(parts: ResolvedRuleOutcomeParts) -> Self {
        Self {
            entry_date: parts.entry_date,
            exit_date: parts.exit_date,
            entry_basis: parts.entry_basis,
            exit_kind: parts.exit_kind,
            net_return: parts.net_return,
            benchmark_return: parts.benchmark_return,
            excess_return: parts.excess_return,
            mae: parts.mae,
        }
    }

    #[must_use]
    pub const fn entry_date(self) -> CalendarDate {
        self.entry_date
    }

    #[must_use]
    pub const fn exit_date(self) -> CalendarDate {
        self.exit_date
    }

    #[must_use]
    pub const fn entry_basis(self) -> RuleOutcomeEntryBasis {
        self.entry_basis
    }

    #[must_use]
    pub const fn exit_kind(self) -> RuleOutcomeExitKind {
        self.exit_kind
    }

    #[must_use]
    pub const fn net_return(self) -> Ratio {
        self.net_return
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
    pub const fn mae(self) -> Ratio {
        self.mae
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleSignalOutcome {
    Pending,
    Resolved(ResolvedRuleOutcome),
    Unavailable(RuleOutcomeUnavailable),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoredRuleOutcomeState {
    Resolved(ResolvedRuleOutcome),
    Unavailable(RuleOutcomeUnavailable),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSignalOutcomeRecord {
    snapshot_id: RuleSignalSnapshotId,
    horizon: OutcomeHorizon,
    judged_at: Timestamp,
    state: StoredRuleOutcomeState,
}

impl RuleSignalOutcomeRecord {
    #[must_use]
    pub const fn new(
        snapshot_id: RuleSignalSnapshotId,
        horizon: OutcomeHorizon,
        judged_at: Timestamp,
        state: StoredRuleOutcomeState,
    ) -> Self {
        Self {
            snapshot_id,
            horizon,
            judged_at,
            state,
        }
    }

    #[must_use]
    pub const fn snapshot_id(&self) -> &RuleSignalSnapshotId {
        &self.snapshot_id
    }

    #[must_use]
    pub const fn horizon(&self) -> OutcomeHorizon {
        self.horizon
    }

    #[must_use]
    pub const fn judged_at(&self) -> Timestamp {
        self.judged_at
    }

    #[must_use]
    pub const fn state(&self) -> StoredRuleOutcomeState {
        self.state
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RuleSignalOutcomeInput<'facts> {
    pub market: KnownMarket,
    pub direction: RuleSignalDirection,
    pub signal_date: CalendarDate,
    pub raised_at: Timestamp,
    pub horizon: OutcomeHorizon,
    pub bars: &'facts [Candle],
    pub benchmark: &'facts [Candle],
}

#[derive(Debug, Clone, Copy)]
struct OutcomeBar {
    date: CalendarDate,
    open: Amount,
    high: Amount,
    low: Amount,
    close: Amount,
    volume: Amount,
}

#[derive(Debug, Clone, Copy)]
struct CostRates {
    buy: Ratio,
    sell: Ratio,
}

#[derive(Debug, Clone, Copy)]
struct EntryPoint {
    stock_bar: OutcomeBar,
    date: CalendarDate,
    price: Amount,
    basis: RuleOutcomeEntryBasis,
    benchmark_bar: OutcomeBar,
    benchmark_price: Amount,
}

const fn market_currency(market: KnownMarket) -> Currency {
    match market {
        KnownMarket::Kr => Currency::Krw,
        KnownMarket::Us => Currency::Usd,
    }
}

fn break_limit(market: KnownMarket) -> Ratio {
    match market {
        KnownMarket::Kr => Ratio::new(Decimal::new(31, 2)),
        KnownMarket::Us => Ratio::new(Decimal::new(60, 2)),
    }
}

fn cost_rates(market: KnownMarket) -> CostRates {
    match market {
        KnownMarket::Kr => CostRates {
            buy: Ratio::new(Decimal::new(15, 5)),
            sell: Ratio::new(Decimal::new(215, 5)),
        },
        KnownMarket::Us => CostRates {
            buy: Ratio::new(Decimal::new(1, 3)),
            sell: Ratio::new(Decimal::new(12, 4)),
        },
    }
}

fn extract_bars(
    candles: &[Candle],
    expected: Currency,
    failure: RuleOutcomeUnavailable,
) -> Result<Vec<OutcomeBar>, RuleOutcomeUnavailable> {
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
        || picked
            .iter()
            .any(|candle| candle.values().currency() != expected)
    {
        return Err(failure);
    }
    Ok(picked
        .into_iter()
        .map(|candle| {
            let values = candle.values();
            OutcomeBar {
                date: candle.time().date(),
                open: values.open().as_money().amount(),
                high: values.high().as_money().amount(),
                low: values.low().as_money().amount(),
                close: values.close().as_money().amount(),
                volume: Amount::new(values.volume().as_decimal()),
            }
        })
        .collect())
}

fn bars_after(bars: &[OutcomeBar], date: CalendarDate) -> &[OutcomeBar] {
    let start = bars.partition_point(|bar| bar.date <= date);
    bars.get(start..).unwrap_or(&[])
}

fn find_on(bars: &[OutcomeBar], date: CalendarDate) -> Option<OutcomeBar> {
    bars.iter().find(|bar| bar.date == date).copied()
}

fn gross_return(entry: Amount, exit: Amount) -> Option<Ratio> {
    use crate::performance_arithmetic::Number;
    Number::new(exit.as_decimal())
        .div(Number::new(entry.as_decimal()))
        .and_then(|value| value.sub(Number::new(Decimal::ONE)))
        .ok()
        .map(|value| Ratio::new(value.as_decimal()))
}

fn net_buy_return(entry: Amount, exit: Amount, costs: CostRates) -> Option<Ratio> {
    use crate::performance_arithmetic::Number;
    let unit = Number::new(Decimal::ONE);
    let paid = unit.add(Number::new(costs.buy.as_decimal())).ok();
    let retained = unit.sub(Number::new(costs.sell.as_decimal())).ok();
    Number::new(exit.as_decimal())
        .div(Number::new(entry.as_decimal()))
        .ok()
        .zip(retained)
        .and_then(|(growth, factor)| growth.mul(factor).ok())
        .zip(paid)
        .and_then(|(after_sell, factor)| after_sell.div(factor).ok())
        .and_then(|after_buy| after_buy.sub(unit).ok())
        .map(|value| Ratio::new(value.as_decimal()))
}

fn negate_ratio(value: Ratio) -> Ratio {
    let mut decimal = value.as_decimal();
    decimal.set_sign_negative(!decimal.is_sign_negative());
    Ratio::new(decimal)
}

fn check_discontinuity(
    signal_bar: Option<OutcomeBar>,
    window_stock: &[OutcomeBar],
    exit_kind: RuleOutcomeExitKind,
    market: KnownMarket,
) -> Result<(), RuleOutcomeUnavailable> {
    let limit = break_limit(market).as_decimal();
    let mut closes = Vec::new();
    closes.extend(signal_bar.map(|bar| bar.close));
    let checked_count = match exit_kind {
        RuleOutcomeExitKind::Matured => window_stock.len(),
        RuleOutcomeExitKind::Delisted => window_stock.len().saturating_sub(LIQUIDATION_DAYS.0),
    };
    closes.extend(window_stock.iter().take(checked_count).map(|bar| bar.close));
    for [previous, current] in closes.array_windows::<2>() {
        let Some(change) = gross_return(*previous, *current) else {
            return Err(RuleOutcomeUnavailable::PriceDiscontinuity);
        };
        if change.as_decimal().abs() > limit {
            return Err(RuleOutcomeUnavailable::PriceDiscontinuity);
        }
    }
    Ok(())
}

fn entry_floor(input: &RuleSignalOutcomeInput<'_>) -> CalendarDate {
    let local = match input.raised_at.in_exchange_zone(input.market) {
        Ok(found) => found,
        Err(_) => input.raised_at,
    };
    local.offset_calendar_date().max(input.signal_date)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Disappearance {
    Confirmed,
    Unconfirmed,
}

fn disappearance(benchmark: &[OutcomeBar], last_seen: CalendarDate) -> Disappearance {
    if bars_after(benchmark, last_seen).len() >= CONFIRMATION_DAYS.0 {
        Disappearance::Confirmed
    } else {
        Disappearance::Unconfirmed
    }
}

fn resolve_entry(
    stock: &[OutcomeBar],
    benchmark: &[OutcomeBar],
    first_bench: OutcomeBar,
    basis: RuleOutcomeEntryBasis,
) -> Result<EntryPoint, RuleSignalOutcome> {
    if let Some(entry_bar) = find_on(stock, first_bench.date) {
        if entry_bar.volume.as_decimal().is_zero() {
            return Err(RuleSignalOutcome::Unavailable(
                RuleOutcomeUnavailable::TradingHalt,
            ));
        }
        return Ok(EntryPoint {
            stock_bar: entry_bar,
            date: entry_bar.date,
            price: entry_bar.open,
            basis,
            benchmark_bar: first_bench,
            benchmark_price: first_bench.open,
        });
    }
    if stock.iter().any(|bar| bar.date > first_bench.date) {
        return Err(RuleSignalOutcome::Unavailable(
            RuleOutcomeUnavailable::TradingHalt,
        ));
    }
    match stock.last().map(|last| disappearance(benchmark, last.date)) {
        Some(Disappearance::Confirmed) => Err(RuleSignalOutcome::Unavailable(
            RuleOutcomeUnavailable::MissingBars,
        )),
        Some(Disappearance::Unconfirmed) | None => Err(RuleSignalOutcome::Pending),
    }
}

fn compute_mae(
    window_stock: &[OutcomeBar],
    entry_price: Amount,
    direction: RuleSignalDirection,
) -> Option<Ratio> {
    use crate::performance_arithmetic::Number;
    let unit = Number::new(Decimal::ONE);
    let entry = Number::new(entry_price.as_decimal());
    window_stock
        .first()
        .and_then(|first| match direction {
            RuleSignalDirection::Buy => {
                let lowest = window_stock
                    .iter()
                    .map(|bar| bar.low.as_decimal())
                    .fold(first.low.as_decimal(), Decimal::min);
                Number::new(lowest)
                    .div(entry)
                    .and_then(|ratio| unit.sub(ratio))
                    .ok()
            }
            RuleSignalDirection::Sell => {
                let highest = window_stock
                    .iter()
                    .map(|bar| bar.high.as_decimal())
                    .fold(first.high.as_decimal(), Decimal::max);
                Number::new(highest)
                    .div(entry)
                    .and_then(|ratio| ratio.sub(unit))
                    .ok()
            }
        })
        .map(|raw| Ratio::new(raw.as_decimal().max(Decimal::ZERO)))
}

#[derive(Debug, Clone, Copy)]
struct OutcomeMetricsContext {
    entry: EntryPoint,
    exit_bar: OutcomeBar,
    bench_exit: OutcomeBar,
    market: KnownMarket,
    direction: RuleSignalDirection,
}

fn compute_metrics(
    context: &OutcomeMetricsContext,
    window_stock: &[OutcomeBar],
) -> Option<(Ratio, Ratio, Ratio, Ratio)> {
    use crate::performance_arithmetic::Number;
    let bench_return = gross_return(context.entry.benchmark_price, context.bench_exit.close)?;
    let bench_num = Number::new(bench_return.as_decimal());
    let returns = match context.direction {
        RuleSignalDirection::Buy => net_buy_return(
            context.entry.price,
            context.exit_bar.close,
            cost_rates(context.market),
        )
        .and_then(|net| {
            Number::new(net.as_decimal())
                .sub(bench_num)
                .ok()
                .map(|excess| (net, Ratio::new(excess.as_decimal())))
        }),
        RuleSignalDirection::Sell => gross_return(context.entry.price, context.exit_bar.close)
            .and_then(|asset| {
                let net = negate_ratio(asset);
                bench_num
                    .sub(Number::new(asset.as_decimal()))
                    .ok()
                    .map(|excess| (net, Ratio::new(excess.as_decimal())))
            }),
    };
    returns
        .zip(compute_mae(
            window_stock,
            context.entry.price,
            context.direction,
        ))
        .map(|((net_return, excess_return), mae)| (net_return, bench_return, excess_return, mae))
}

fn select_exit(
    stock_after: &[OutcomeBar],
    benchmark: &[OutcomeBar],
    target_date: CalendarDate,
    entry_bar: OutcomeBar,
) -> Result<(Vec<OutcomeBar>, OutcomeBar, RuleOutcomeExitKind), RuleSignalOutcome> {
    let window_stock: Vec<OutcomeBar> = stock_after
        .iter()
        .take_while(|bar| bar.date <= target_date)
        .copied()
        .collect();
    let has_later = stock_after.iter().any(|bar| bar.date > target_date);
    let last_bar = window_stock.iter().copied().fold(entry_bar, |_, bar| bar);
    let exit_kind = if last_bar.date == target_date {
        if last_bar.volume.as_decimal().is_zero() {
            return Err(RuleSignalOutcome::Unavailable(
                RuleOutcomeUnavailable::TradingHalt,
            ));
        }
        RuleOutcomeExitKind::Matured
    } else if has_later {
        return Err(RuleSignalOutcome::Unavailable(
            RuleOutcomeUnavailable::TradingHalt,
        ));
    } else {
        match disappearance(benchmark, last_bar.date) {
            Disappearance::Confirmed => RuleOutcomeExitKind::Delisted,
            Disappearance::Unconfirmed => return Err(RuleSignalOutcome::Pending),
        }
    };
    Ok((window_stock, last_bar, exit_kind))
}

fn resolve_window(
    input: &RuleSignalOutcomeInput<'_>,
    floor: CalendarDate,
    stock: &[OutcomeBar],
    benchmark: &[OutcomeBar],
    bounds: (OutcomeBar, OutcomeBar),
) -> RuleSignalOutcome {
    let (first_bench, target_bench) = bounds;
    let basis = if floor > input.signal_date {
        RuleOutcomeEntryBasis::OpenAfterRaisedDay
    } else {
        RuleOutcomeEntryBasis::NextTradingDayOpen
    };
    let entry = match resolve_entry(stock, benchmark, first_bench, basis) {
        Ok(found) => found,
        Err(outcome) => return outcome,
    };
    let (window_stock, last_bar, exit_kind) = match select_exit(
        bars_after(stock, floor),
        benchmark,
        target_bench.date,
        entry.stock_bar,
    ) {
        Ok(found) => found,
        Err(outcome) => return outcome,
    };
    let chain: Vec<OutcomeBar> = bars_after(stock, input.signal_date)
        .iter()
        .take_while(|bar| bar.date <= last_bar.date)
        .copied()
        .collect();
    let signal_bar = find_on(stock, input.signal_date);
    if let Err(reason) = check_discontinuity(signal_bar, &chain, exit_kind, input.market) {
        return RuleSignalOutcome::Unavailable(reason);
    }
    let bench_exit = benchmark
        .iter()
        .take_while(|bar| bar.date <= last_bar.date)
        .fold(entry.benchmark_bar, |_, bar| *bar);
    let context = OutcomeMetricsContext {
        entry,
        exit_bar: last_bar,
        bench_exit,
        market: input.market,
        direction: input.direction,
    };
    let Some((net_return, benchmark_return, excess_return, mae)) =
        compute_metrics(&context, &window_stock)
    else {
        return RuleSignalOutcome::Unavailable(RuleOutcomeUnavailable::PriceDiscontinuity);
    };
    RuleSignalOutcome::Resolved(ResolvedRuleOutcome::from_parts(ResolvedRuleOutcomeParts {
        entry_date: entry.date,
        exit_date: last_bar.date,
        entry_basis: entry.basis,
        exit_kind,
        net_return,
        benchmark_return,
        excess_return,
        mae,
    }))
}

#[must_use]
pub fn evaluate_rule_signal_outcome(input: &RuleSignalOutcomeInput<'_>) -> RuleSignalOutcome {
    let currency = market_currency(input.market);
    let benchmark = match extract_bars(
        input.benchmark,
        currency,
        RuleOutcomeUnavailable::MissingBenchmark,
    ) {
        Ok(bars) => bars,
        Err(reason) => return RuleSignalOutcome::Unavailable(reason),
    };
    let stock = match extract_bars(input.bars, currency, RuleOutcomeUnavailable::MissingBars) {
        Ok(bars) => bars,
        Err(reason) => return RuleSignalOutcome::Unavailable(reason),
    };
    let floor = entry_floor(input);
    let bench_after = bars_after(&benchmark, floor);
    let stock_after = bars_after(&stock, floor);
    let horizon_len = usize::from(*input.horizon.days().as_u16());
    let confirmed_len = horizon_len.saturating_add(CONFIRMATION_DAYS.0);
    let Some([first_bench, .., target_bench]) = bench_after.get(..horizon_len) else {
        return if stock_after.len() >= confirmed_len {
            RuleSignalOutcome::Unavailable(RuleOutcomeUnavailable::MissingBenchmark)
        } else {
            RuleSignalOutcome::Pending
        };
    };
    if stock.is_empty() {
        return if bench_after.len() >= confirmed_len {
            RuleSignalOutcome::Unavailable(RuleOutcomeUnavailable::MissingBars)
        } else {
            RuleSignalOutcome::Pending
        };
    }
    resolve_window(
        input,
        floor,
        &stock,
        &benchmark,
        (*first_bench, *target_bench),
    )
}

#[cfg(test)]
mod tests;
