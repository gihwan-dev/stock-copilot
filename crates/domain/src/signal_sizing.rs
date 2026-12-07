use crate::{
    Allocation, AllocationDisplay, AllocationInstrument, AssetInstrument, CommissionRateFact,
    Draft, Market, Money, OrderSide, OrderTerms, PortfolioValuation, Price, Proposal, Quantity,
    ResolvedOrderInstrument, SectorAssignments, SimulatedTrade, Timestamp, TradeSide, TradeTaxFact,
    WholeOrderQuantity,
};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalSizingGap {
    PriceUnknown,
    QuantityUnknown,
    Arithmetic,
}

#[derive(Debug, Clone, Copy)]
pub struct SignalSizingFacts<'a> {
    pub current: Option<Price>,
    pub commission: Option<&'a CommissionRateFact>,
    pub tax: Option<&'a TradeTaxFact>,
    pub valuation: Option<&'a PortfolioValuation>,
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignalSizing {
    quantity: Quantity,
    amount: Money,
    costs: Option<Money>,
    weight_after: Option<AllocationDisplay>,
}

impl SignalSizing {
    #[must_use]
    pub const fn quantity(&self) -> Quantity {
        self.quantity
    }
    #[must_use]
    pub const fn amount(&self) -> Money {
        self.amount
    }
    #[must_use]
    pub const fn costs(&self) -> Option<Money> {
        self.costs
    }
    #[must_use]
    pub const fn weight_after(&self) -> Option<&AllocationDisplay> {
        self.weight_after.as_ref()
    }
}

struct SizedOrder {
    quantity: Quantity,
    whole: Option<WholeOrderQuantity>,
    price: Price,
}

fn priced(current: Option<Price>, market: &Market) -> Result<Price, SignalSizingGap> {
    let found = current.ok_or(SignalSizingGap::PriceUnknown)?;
    let expected = match market {
        Market::Kr => crate::Currency::Krw,
        Market::Us | Market::Unknown(_) => crate::Currency::Usd,
    };
    if found.as_money().currency() == expected {
        Ok(found)
    } else {
        Err(SignalSizingGap::PriceUnknown)
    }
}

fn sized_order(terms: &OrderTerms, current: Option<Price>) -> Result<SizedOrder, SignalSizingGap> {
    let market = terms.market();
    match *terms {
        OrderTerms::KrLimit {
            quantity, price, ..
        } => Ok(SizedOrder {
            quantity: quantity.quantity(),
            whole: Some(quantity),
            price: price.price(),
        }),
        OrderTerms::UsLimit {
            quantity, price, ..
        } => Ok(SizedOrder {
            quantity: quantity.quantity(),
            whole: Some(quantity),
            price: price.price(),
        }),
        OrderTerms::KrMarket { quantity, .. } | OrderTerms::UsMarketBuy { quantity } => {
            Ok(SizedOrder {
                quantity: quantity.quantity(),
                whole: Some(quantity),
                price: priced(current, &market)?,
            })
        }
        OrderTerms::UsMarketSell { quantity } => Ok(SizedOrder {
            quantity: quantity.quantity(),
            whole: WholeOrderQuantity::try_new(quantity.quantity()).ok(),
            price: priced(current, &market)?,
        }),
        OrderTerms::UsMarketAmountBuy { .. } => Err(SignalSizingGap::QuantityUnknown),
    }
}

fn costs(
    side: OrderSide,
    market: &Market,
    amount: Money,
    facts: &SignalSizingFacts<'_>,
) -> Option<Money> {
    let commission =
        crate::trade_cost::buy_quantity_fee(facts.commission?, market, amount, facts.at).ok()?;
    let tax = facts.tax?;
    if tax.market() != market {
        return None;
    }
    let rate = match side {
        OrderSide::Buy => tax.buy_rate(),
        OrderSide::Sell => tax.sell_rate(),
    };
    amount
        .checked_mul(&rate.ratio())
        .and_then(|exact| commission.checked_add(&crate::trade_cost_arithmetic::ceil_fee(exact)))
        .ok()
}

fn weight_after(
    valuation: &PortfolioValuation,
    instrument: &ResolvedOrderInstrument,
    side: OrderSide,
    order: &SizedOrder,
) -> Option<AllocationDisplay> {
    let trade = SimulatedTrade::new(
        instrument.clone(),
        match side {
            OrderSide::Buy => TradeSide::Buy,
            OrderSide::Sell => TradeSide::Sell,
        },
        order.whole?,
        Some(order.price),
    );
    let simulated = crate::simulate_trades(valuation, &[trade]).ok()?;
    let allocation = Allocation::new(simulated.valuation(), &SectorAssignments::default());
    let weights = allocation.assets().instruments().as_ref().ok()?;
    let key = AllocationInstrument::new(instrument);
    Some(
        weights
            .entries()
            .iter()
            .find_map(|entry| match entry.key() {
                AssetInstrument::Holding(held) if *held == key => Some(entry.display().clone()),
                AssetInstrument::Holding(_) | AssetInstrument::Cash(_) => None,
            })
            .unwrap_or_else(AllocationDisplay::zero),
    )
}

pub fn signal_sizing(
    proposal: &Proposal<Draft>,
    facts: &SignalSizingFacts<'_>,
) -> Result<SignalSizing, SignalSizingGap> {
    let intent = proposal.raw_intent();
    let order = sized_order(intent.terms(), facts.current)?;
    let amount = order
        .price
        .checked_mul(&order.quantity)
        .map_err(|_overflow| SignalSizingGap::Arithmetic)?;
    let side = intent.side();
    Ok(SignalSizing {
        quantity: order.quantity,
        amount,
        costs: costs(side, &intent.market(), amount, facts),
        weight_after: facts
            .valuation
            .and_then(|valuation| weight_after(valuation, intent.instrument(), side, &order)),
    })
}
