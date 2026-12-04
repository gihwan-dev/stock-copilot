use crate::performance_arithmetic::{Number, PerformanceValue};
use crate::{
    BuyingPower, CalendarDate, Candle, CandlePeriod, CandleStatus, CashLedger, CashLedgerInput,
    CashUnavailable, ConfirmedFlowPeriod, Currency, DatedSnapshotLedgers, ExternalFlows,
    FlowPeriod, FxRate, InstrumentId, LedgerEvidence, Money, Performance, PerformanceError,
    PriceAdjustment, RiskMetric, SettledRowSet, SettlementWindow, SnapshotCalendar, SnapshotError,
    SnapshotInstrumentHistory, SnapshotLedgers, SnapshotObservation, SnapshotPriceBasis, Timestamp,
    ValuationHistoryEvidence, ValuationPriceEvidence, ValuationRecomputeInput, ValuationSnapshot,
    valuation_time,
};
use rust_decimal::Decimal;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PerformanceSpan {
    OneMonth,
    ThreeMonths,
    SixMonths,
    OneYear,
}
impl PerformanceSpan {
    const fn days(self) -> crate::CalendarDays {
        crate::CalendarDays::new(match self {
            Self::OneMonth => 30,
            Self::ThreeMonths => 91,
            Self::SixMonths => 182,
            Self::OneYear => 365,
        })
    }
}

pub fn last_valuation_date(now: Timestamp) -> Result<CalendarDate, SnapshotError> {
    let today = crate::valuation_snapshot_calendar::kst_date(now)?;
    if valuation_time(today) <= now {
        Ok(today)
    } else {
        Ok(today.inspection_predecessor())
    }
}

pub fn performance_window(
    now: Timestamp,
    span: PerformanceSpan,
) -> Result<SettlementWindow, SnapshotError> {
    let end = last_valuation_date(now)?;
    SettlementWindow::try_new(end.days_before(span.days()), end)
        .map_err(|_error| SnapshotError::WrongPeriod)
}

#[must_use]
pub fn window_dates(window: SettlementWindow) -> Vec<CalendarDate> {
    let mut dates = Vec::new();
    let mut day = window.from();
    while day <= window.to() && dates.len() < 4096 {
        dates.push(day);
        day = day.inspection_successor();
    }
    dates
}

pub fn settled_cash_through(
    rows: &SettledRowSet,
    currency: Currency,
    through: CalendarDate,
) -> Result<Money, CashUnavailable> {
    let mut selected = rows
        .active_settled_for_calculation()
        .filter(|row| row.data().currency == currency && row.data().settlement_date <= through)
        .collect::<Vec<_>>();
    selected.sort_unstable();
    selected.iter().try_fold(
        Money::new(crate::Amount::new(Decimal::ZERO), currency),
        |total, row| {
            total
                .checked_add(&crate::cash_ledger::cash_delta(row.data())?)
                .map_err(CashUnavailable::Arithmetic)
        },
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowLedger {
    ledger: CashLedger,
    period: ConfirmedFlowPeriod,
}
impl WindowLedger {
    #[must_use]
    pub const fn ledger(&self) -> &CashLedger {
        &self.ledger
    }
    #[must_use]
    pub const fn period(&self) -> &ConfirmedFlowPeriod {
        &self.period
    }
    #[must_use]
    pub fn flow_period(&self) -> FlowPeriod {
        FlowPeriod::Confirmed(self.period.clone())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CashAnchor {
    TransactionsOnly,
    ReportedMatches,
    ReportedWithOtherFlows,
}

fn settled_cash_total(rows: &SettledRowSet, currency: Currency) -> Result<Money, CashUnavailable> {
    rows.active_settled_for_calculation()
        .filter(|row| row.data().currency == currency)
        .try_fold(
            Money::new(crate::Amount::new(Decimal::ZERO), currency),
            |total, row| {
                total
                    .checked_add(&crate::cash_ledger::cash_delta(row.data())?)
                    .map_err(CashUnavailable::Arithmetic)
            },
        )
}

fn window_ledger(
    rows: &SettledRowSet,
    window: SettlementWindow,
    currency: Currency,
    evidence: LedgerEvidence,
    (opening, ending, observed_at): (Money, Money, Timestamp),
) -> Result<WindowLedger, CashUnavailable> {
    let ledger = CashLedger::reconstruct(
        rows,
        CashLedgerInput {
            window,
            currency,
            opening: Some(opening),
            evidence: Some(evidence),
            reported: Some(BuyingPower::new(ending, observed_at)),
        },
    );
    match ledger.external_flows(&[]) {
        ExternalFlows::Reconciled(flows) => match flows.period(window) {
            FlowPeriod::Confirmed(period) => Ok(WindowLedger { ledger, period }),
            FlowPeriod::Uncertain(_) => Err(CashUnavailable::IncompleteResponse),
        },
        ExternalFlows::Unavailable(reason) => Err(reason),
    }
}

fn anchored_balances(
    now: Money,
    total: Money,
    through_end: Money,
    before_start: Money,
) -> Result<(Money, Money), crate::MoneyError> {
    let ending = total
        .checked_sub(&through_end)
        .and_then(|later| now.checked_sub(&later));
    let inside = through_end.checked_sub(&before_start);
    ending
        .and_then(|value| inside.map(|flows| (value, flows)))
        .and_then(opening_balance)
}

fn opening_balance((ending, flows): (Money, Money)) -> Result<(Money, Money), crate::MoneyError> {
    ending.checked_sub(&flows).map(|opening| (opening, ending))
}

pub fn anchored_window_ledger(
    rows: &SettledRowSet,
    window: SettlementWindow,
    currency: Currency,
    evidence: LedgerEvidence,
    reported: BuyingPower,
) -> Result<(WindowLedger, CashAnchor), CashUnavailable> {
    let now = reported
        .money()
        .map_err(|_error| CashUnavailable::InvalidReportedCash)?;
    if now.currency() != currency {
        return Err(CashUnavailable::CurrencyMismatch);
    }
    let total = settled_cash_total(rows, currency)?;
    let before_start = settled_cash_through(rows, currency, window.from().inspection_predecessor());
    let (opening, ending) = settled_cash_through(rows, currency, window.to())
        .and_then(|through_end| before_start.map(|start| (through_end, start)))
        .and_then(|(through_end, start)| {
            anchored_balances(now, total, through_end, start).map_err(CashUnavailable::Arithmetic)
        })?;
    let anchor = if total == now {
        CashAnchor::ReportedMatches
    } else {
        CashAnchor::ReportedWithOtherFlows
    };
    window_ledger(
        rows,
        window,
        currency,
        evidence,
        (opening, ending, reported.observed_at()),
    )
    .map(|ledger| (ledger, anchor))
}

pub fn derived_window_ledger(
    rows: &SettledRowSet,
    window: SettlementWindow,
    currency: Currency,
    evidence: LedgerEvidence,
    observed_at: Timestamp,
) -> Result<WindowLedger, CashUnavailable> {
    let opening = settled_cash_through(rows, currency, window.from().inspection_predecessor())?;
    let ending = settled_cash_through(rows, currency, window.to())?;
    window_ledger(
        rows,
        window,
        currency,
        evidence,
        (opening, ending, observed_at),
    )
}

fn usable(
    candle: &Candle,
    instrument: &InstrumentId,
    currency: Currency,
) -> Result<(), SnapshotError> {
    if candle.instrument() == instrument
        && candle.values().close().as_money().currency() == currency
        && candle.time().period() == CandlePeriod::Daily
        && candle.status() == CandleStatus::Finalized
        && candle.adjustment() == PriceAdjustment::Raw
    {
        Ok(())
    } else {
        Err(SnapshotError::InvalidCandle)
    }
}

pub fn day_price_evidence(
    calendar: SnapshotCalendar,
    history: &SnapshotInstrumentHistory,
    at: Timestamp,
) -> Result<ValuationPriceEvidence, SnapshotError> {
    let identity = history.identity();
    let currency = identity.currency();
    let (date, basis) = calendar.price(currency, at)?;
    let candle = history
        .candles()
        .iter()
        .find(|candle| {
            candle.time().date() == date && usable(candle, identity.instrument(), currency).is_ok()
        })
        .ok_or(SnapshotError::MissingPrice)?;
    let price = candle.values().close();
    Ok(match basis {
        SnapshotPriceBasis::CurrentSession => ValuationPriceEvidence::SessionClose { price, date },
        SnapshotPriceBasis::HolidayCarry => ValuationPriceEvidence::HolidayCarry { price, date },
        SnapshotPriceBasis::AwaitingSession => {
            ValuationPriceEvidence::AwaitingSession { price, date }
        }
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowDay {
    pub calendar: SnapshotCalendar,
    pub fx: Option<FxRate>,
}

pub fn recompute_window_day(
    day: &WindowDay,
    rows: &SettledRowSet,
    histories: &[SnapshotInstrumentHistory],
    ledgers: (&WindowLedger, &WindowLedger),
    recorded_at: Timestamp,
) -> Result<ValuationSnapshot, SnapshotError> {
    let date = day.calendar.dates().date(Currency::Krw);
    let at = valuation_time(date);
    let observation = SnapshotObservation::new(at, recorded_at, day.fx);
    let pair = SnapshotLedgers::new(
        (&ledgers.0.ledger, &ledgers.0.period),
        (&ledgers.1.ledger, &ledgers.1.period),
    );
    let first =
        ValuationSnapshot::recalculate(&day.calendar, rows, histories, Some(pair), observation)?;
    let mut evidence = Vec::new();
    for position in first.positions() {
        let priced = position.value().and_then(|value| {
            if value.amount().as_decimal().is_zero() {
                return Ok(None);
            }
            histories
                .iter()
                .find(|history| history.identity().instrument() == position.instrument())
                .ok_or(SnapshotError::MissingHistory)
                .and_then(|history| day_price_evidence(day.calendar, history, at))
                .map(Some)
        })?;
        if let Some(found) = priced {
            evidence.push((position.instrument().clone(), found));
        }
    }
    let input = ValuationRecomputeInput::new(
        &day.calendar,
        rows,
        ValuationHistoryEvidence::new(histories, &evidence),
        DatedSnapshotLedgers::new(date, pair),
        observation,
    )?;
    ValuationSnapshot::recompute(input)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DayFx {
    OfTheDay,
    StaleWithSmallDollarShare,
}

fn dollar_share(
    snapshot: &ValuationSnapshot,
    rate: FxRate,
) -> Result<crate::performance_arithmetic::ShareSize, SnapshotError> {
    let total = snapshot
        .account_krw_value()
        .map(|value| value.clone().into_parts().0.amount().as_decimal());
    snapshot
        .account_value(Currency::Usd)
        .and_then(|dollars| total.map(|krw| (dollars.amount().as_decimal(), krw)))
        .map(|(dollars, krw)| {
            crate::performance_arithmetic::converted_share(
                Number::new(dollars),
                Number::new(rate.quote_per_base().as_money().amount().as_decimal()),
                Number::new(krw),
            )
        })
}

fn carry((rate, interval): (FxRate, crate::TimeInterval)) -> Option<FxRate> {
    rate.carried_to(interval)
}

pub fn recompute_window_day_with_fallback(
    day: &WindowDay,
    rows: &SettledRowSet,
    histories: &[SnapshotInstrumentHistory],
    ledgers: (&WindowLedger, &WindowLedger),
    (recorded_at, fallback): (Timestamp, Option<FxRate>),
) -> Result<(ValuationSnapshot, DayFx), SnapshotError> {
    let original = match recompute_window_day(day, rows, histories, ledgers, recorded_at) {
        Ok(snapshot) => return Ok((snapshot, DayFx::OfTheDay)),
        Err(reason @ (SnapshotError::MissingFx | SnapshotError::InvalidFx)) => reason,
        Err(other) => return Err(other),
    };
    let at = valuation_time(day.calendar.dates().date(Currency::Krw));
    let next_day = at
        .checked_add(crate::TimeSpan::DAY)
        .ok()
        .and_then(|until| crate::TimeInterval::try_new(at, until).ok());
    let Some(rate) = fallback.zip(next_day).and_then(carry) else {
        return Err(original);
    };
    let retried = WindowDay {
        calendar: day.calendar,
        fx: Some(rate),
    };
    let (snapshot, share) =
        recompute_window_day(&retried, rows, histories, ledgers, recorded_at)
            .and_then(|snapshot| dollar_share(&snapshot, rate).map(|share| (snapshot, share)))?;
    match share {
        crate::performance_arithmetic::ShareSize::Tiny => {
            Ok((snapshot, DayFx::StaleWithSmallDollarShare))
        }
        crate::performance_arithmetic::ShareSize::Material => Err(original),
    }
}

#[must_use]
pub fn performance_max_drawdown(performance: &Performance) -> RiskMetric {
    (!performance.returns.is_empty())
        .then(|| drawdown(&performance.returns))
        .map_or(RiskMetric::InsufficientSamples, |measured| {
            measured.map_or_else(RiskMetric::Unavailable, RiskMetric::Value)
        })
}

#[derive(Debug, Clone, Copy)]
struct Drawdown {
    wealth: Number,
    peak: Number,
    worst: Number,
}

fn deepen(state: Drawdown, value: &PerformanceValue) -> Result<Drawdown, PerformanceError> {
    let one = Number::new(Decimal::ONE);
    one.add(value.number())
        .and_then(|growth| state.wealth.mul(growth))
        .and_then(|wealth| {
            let peak = if wealth > state.peak {
                wealth
            } else {
                state.peak
            };
            wealth.div(peak).map(|ratio| (wealth, peak, ratio))
        })
        .and_then(|(wealth, peak, ratio)| ratio.sub(one).map(|current| (wealth, peak, current)))
        .map(|(wealth, peak, current)| Drawdown {
            wealth,
            peak,
            worst: if current < state.worst {
                current
            } else {
                state.worst
            },
        })
}

fn drawdown(returns: &[PerformanceValue]) -> Result<PerformanceValue, PerformanceError> {
    let one = Number::new(Decimal::ONE);
    let start = Drawdown {
        wealth: one,
        peak: one,
        worst: Number::new(Decimal::ZERO),
    };
    returns
        .iter()
        .try_fold(start, deepen)
        .map(|state| PerformanceValue::from_number(state.worst))
}

#[cfg(test)]
mod tests;
