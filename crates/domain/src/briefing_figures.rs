use std::collections::BTreeMap;

use rust_decimal::Decimal;

use crate::{
    Amount, BriefingRate, CalendarDate, Currency, FxRate, Holding, MarketCalendar, MarketState,
    Money, Symbol, TimeSpan, Timestamp,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FigureGap {
    DailyChange,
    ExchangeRate,
    Valuation,
    StaleAccount,
    MarketClosed,
    SessionUnknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DailyBasis {
    Current,
    StaleAccount,
    MarketClosed,
    SessionUnknown,
}

impl DailyBasis {
    const fn gap(self) -> Option<FigureGap> {
        match self {
            Self::Current => None,
            Self::StaleAccount => Some(FigureGap::StaleAccount),
            Self::MarketClosed => Some(FigureGap::MarketClosed),
            Self::SessionUnknown => Some(FigureGap::SessionUnknown),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct BriefingPosition<'a> {
    pub holding: &'a Holding,
    pub basis: DailyBasis,
}

#[must_use]
pub fn daily_basis(
    received: CalendarDate,
    today: CalendarDate,
    calendar: Option<&MarketCalendar>,
    now: Timestamp,
) -> DailyBasis {
    if received != today {
        return DailyBasis::StaleAccount;
    }
    let Some(found) = calendar else {
        return DailyBasis::SessionUnknown;
    };
    let latest = found
        .sessions()
        .iter()
        .filter(|segment| segment.state() == MarketState::RegularMarket)
        .map(|segment| segment.session().interval())
        .filter(|interval| interval.start() <= now)
        .max_by_key(|interval| interval.start());
    let Some(interval) = latest else {
        return DailyBasis::MarketClosed;
    };
    if now < interval.end() {
        return DailyBasis::Current;
    }
    match interval.end().elapsed_until(now) {
        Ok(elapsed) if elapsed <= TimeSpan::DAY => DailyBasis::Current,
        Ok(_) => DailyBasis::MarketClosed,
        Err(_) => DailyBasis::SessionUnknown,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoldingFigures {
    symbol: Symbol,
    change: Result<BriefingRate, FigureGap>,
    contribution: Result<BriefingRate, FigureGap>,
    weight: Result<BriefingRate, FigureGap>,
}

impl HoldingFigures {
    #[must_use]
    pub const fn restore(
        symbol: Symbol,
        change: Result<BriefingRate, FigureGap>,
        contribution: Result<BriefingRate, FigureGap>,
        weight: Result<BriefingRate, FigureGap>,
    ) -> Self {
        Self {
            symbol,
            change,
            contribution,
            weight,
        }
    }

    #[must_use]
    pub const fn symbol(&self) -> &Symbol {
        &self.symbol
    }

    pub const fn change(&self) -> Result<BriefingRate, FigureGap> {
        self.change
    }

    pub const fn contribution(&self) -> Result<BriefingRate, FigureGap> {
        self.contribution
    }

    pub const fn weight(&self) -> Result<BriefingRate, FigureGap> {
        self.weight
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BriefingFigures {
    holdings: Vec<HoldingFigures>,
    total_daily: Result<Money, FigureGap>,
}

impl BriefingFigures {
    #[must_use]
    pub fn holdings(&self) -> &[HoldingFigures] {
        &self.holdings
    }

    #[must_use]
    pub fn of(&self, symbol: &Symbol) -> Option<&HoldingFigures> {
        self.holdings
            .iter()
            .find(|figures| figures.symbol() == symbol)
    }

    pub const fn total_daily(&self) -> Result<Money, FigureGap> {
        self.total_daily
    }
}

#[derive(Debug, Clone, Copy)]
struct Tally {
    valuation: Result<Money, FigureGap>,
    daily: Result<Money, FigureGap>,
    change: Result<BriefingRate, FigureGap>,
}

fn to_krw(money: Money, rate: Option<FxRate>) -> Result<Money, FigureGap> {
    match money.currency() {
        Currency::Krw => Ok(money),
        Currency::Usd => rate
            .ok_or(FigureGap::ExchangeRate)?
            .convert_for_aggregation(money)
            .map(|converted| converted.into_parts().0)
            .map_err(|_error| FigureGap::ExchangeRate),
    }
}

fn sum(
    left: Result<Money, FigureGap>,
    right: Result<Money, FigureGap>,
) -> Result<Money, FigureGap> {
    left?
        .checked_add(&right?)
        .map_err(|_error| FigureGap::Valuation)
}

fn share(
    part: Result<Money, FigureGap>,
    whole: Result<Money, FigureGap>,
) -> Result<BriefingRate, FigureGap> {
    part?
        .checked_ratio(&whole?)
        .map(BriefingRate::from_quotient)
        .map_err(|_error| FigureGap::Valuation)
}

fn tally(position: &BriefingPosition<'_>, rate: Option<FxRate>) -> Tally {
    let evaluated = position.holding.evaluate();
    let daily = evaluated.daily_profit_loss();
    let valuation = evaluated
        .selected()
        .map_err(|_error| FigureGap::Valuation)
        .and_then(|money| to_krw(money, rate));
    if let Some(gap) = position.basis.gap() {
        return Tally {
            valuation,
            daily: Err(gap),
            change: Err(gap),
        };
    }
    Tally {
        valuation,
        daily: daily
            .ok_or(FigureGap::DailyChange)
            .and_then(|value| to_krw(value.amount(), rate)),
        change: daily
            .map(|value| BriefingRate::from_ratio(value.rate()))
            .ok_or(FigureGap::DailyChange),
    }
}

fn zero() -> Money {
    Money::new(Amount::new(Decimal::ZERO), Currency::Krw)
}

#[must_use]
pub fn briefing_figures(
    positions: &[BriefingPosition<'_>],
    rate: Option<FxRate>,
) -> BriefingFigures {
    let mut tallies: BTreeMap<Symbol, Tally> = BTreeMap::new();
    for position in positions {
        let holding = position.holding;
        let next = tally(position, rate);
        let merged = tallies
            .get(holding.instrument().symbol())
            .map_or(next, |held| Tally {
                valuation: sum(held.valuation, next.valuation),
                daily: sum(held.daily, next.daily),
                change: held.change.or(next.change),
            });
        let _previous = tallies.insert(holding.instrument().symbol().clone(), merged);
    }
    let total = tallies
        .values()
        .try_fold(zero(), |acc, entry| sum(Ok(acc), entry.valuation));
    let total_daily = tallies
        .values()
        .try_fold(zero(), |acc, entry| sum(Ok(acc), entry.daily));
    let rows = tallies
        .into_iter()
        .map(|(symbol, entry)| HoldingFigures {
            symbol,
            change: entry.change,
            contribution: share(entry.daily, total),
            weight: share(entry.valuation, total),
        })
        .collect();
    BriefingFigures {
        holdings: rows,
        total_daily,
    }
}

#[cfg(test)]
mod tests;
