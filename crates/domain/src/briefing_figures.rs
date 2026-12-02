use std::collections::BTreeMap;

use rust_decimal::Decimal;

use crate::{Amount, BriefingRate, Currency, FxRate, Holding, Money, Symbol};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FigureGap {
    DailyChange,
    ExchangeRate,
    Valuation,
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

fn tally(holding: &Holding, rate: Option<FxRate>) -> Tally {
    let evaluated = holding.evaluate();
    let daily = evaluated.daily_profit_loss();
    Tally {
        valuation: evaluated
            .selected()
            .map_err(|_error| FigureGap::Valuation)
            .and_then(|money| to_krw(money, rate)),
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
pub fn briefing_figures(holdings: &[&Holding], rate: Option<FxRate>) -> BriefingFigures {
    let mut tallies: BTreeMap<Symbol, Tally> = BTreeMap::new();
    for holding in holdings {
        let next = tally(holding, rate);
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
