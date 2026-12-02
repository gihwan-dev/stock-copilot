use crate::{
    CalendarDate, Currency, DailyProfitLoss, Holding, HoldingCount, MarketCalendar, MarketSession,
    MarketState, Money, MoneyError, Symbol, TimeInterval, Timestamp,
};
use std::cmp::Reverse;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClosingChangeDay {
    Settled(CalendarDate),
    InSession(CalendarDate),
    BeforeOpen(Option<CalendarDate>),
    NoSession(Option<CalendarDate>),
}

pub(crate) fn regular(session: &MarketSession) -> Option<TimeInterval> {
    session
        .sessions()
        .iter()
        .find(|segment| segment.state() == MarketState::RegularMarket)
        .map(|segment| segment.session().interval())
}

#[must_use]
pub fn closing_change_day(calendar: &MarketCalendar, at: Timestamp) -> ClosingChangeDay {
    let before = calendar.previous_business_day();
    let previous = regular(before)
        .filter(|interval| at >= interval.end())
        .map(|_interval| before.date());
    let today = calendar.today();
    match regular(today) {
        None => ClosingChangeDay::NoSession(previous),
        Some(interval) if at >= interval.end() => ClosingChangeDay::Settled(today.date()),
        Some(interval) if at >= interval.start() => ClosingChangeDay::InSession(today.date()),
        Some(_) => ClosingChangeDay::BeforeOpen(previous),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClosingChangeHours {
    RegularOnly,
    ExtendedPossible,
}

#[must_use]
pub fn closing_change_hours(calendar: &MarketCalendar, at: Timestamp) -> ClosingChangeHours {
    if calendar.state_at(at) == MarketState::RegularMarket {
        return ClosingChangeHours::RegularOnly;
    }
    let close = calendar
        .sessions()
        .iter()
        .filter(|segment| segment.state() == MarketState::RegularMarket)
        .map(|segment| segment.session().interval().end())
        .filter(|end| *end <= at)
        .max();
    let extended = calendar.sessions().iter().any(|segment| {
        let start = segment.session().interval().start();
        segment.state() != MarketState::RegularMarket
            && start <= at
            && close.is_none_or(|end| start >= end)
    });
    if extended {
        ClosingChangeHours::ExtendedPossible
    } else {
        ClosingChangeHours::RegularOnly
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosingChangeLine {
    symbol: Symbol,
    daily: DailyProfitLoss,
}
impl ClosingChangeLine {
    #[must_use]
    pub const fn symbol(&self) -> &Symbol {
        &self.symbol
    }
    #[must_use]
    pub const fn daily(&self) -> DailyProfitLoss {
        self.daily
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosingChangeBreakdown {
    total: Money,
    listed: Vec<ClosingChangeLine>,
    omitted: HoldingCount,
    omitted_total: Money,
    reported: HoldingCount,
    unreported: HoldingCount,
}
impl ClosingChangeBreakdown {
    #[must_use]
    pub const fn total(&self) -> Money {
        self.total
    }
    #[must_use]
    pub fn listed(&self) -> &[ClosingChangeLine] {
        &self.listed
    }
    #[must_use]
    pub fn omitted(&self) -> HoldingCount {
        self.omitted.clone()
    }
    #[must_use]
    pub const fn omitted_total(&self) -> Money {
        self.omitted_total
    }
    #[must_use]
    pub fn reported(&self) -> HoldingCount {
        self.reported.clone()
    }
    #[must_use]
    pub fn unreported(&self) -> HoldingCount {
        self.unreported.clone()
    }
}

fn sum(lines: &[ClosingChangeLine], currency: Currency) -> Result<Money, MoneyError> {
    lines
        .iter()
        .try_fold(crate::holding::zero(currency), |total, line| {
            total.checked_add(&line.daily.amount())
        })
}

pub fn closing_change_breakdown(
    holdings: &[Holding],
    currency: Currency,
) -> Result<Option<ClosingChangeBreakdown>, MoneyError> {
    let held = holdings
        .iter()
        .filter(|holding| holding.currency() == currency)
        .collect::<Vec<_>>();
    if held.is_empty() {
        return Ok(None);
    }
    let mut listed = held
        .iter()
        .filter_map(|holding| {
            Some(ClosingChangeLine {
                symbol: holding.instrument().symbol().clone(),
                daily: holding.reported()?.daily_profit_loss()?,
            })
        })
        .collect::<Vec<_>>();
    listed.sort_by(|left, right| {
        let size =
            |line: &ClosingChangeLine| Reverse(line.daily.amount().amount().as_decimal().abs());
        size(left)
            .cmp(&size(right))
            .then_with(|| left.symbol.cmp(&right.symbol))
    });
    let reported = listed.len();
    let rest = listed.iter().skip(20).cloned().collect::<Vec<_>>();
    listed.truncate(20);
    let omitted_total = sum(&rest, currency)?;
    let total = sum(&listed, currency)?.checked_add(&omitted_total)?;
    Ok(Some(ClosingChangeBreakdown {
        total,
        listed,
        omitted: HoldingCount::new(rest.len()),
        omitted_total,
        reported: HoldingCount::new(reported),
        unreported: HoldingCount::new(held.len().saturating_sub(reported)),
    }))
}

#[cfg(test)]
mod tests;
