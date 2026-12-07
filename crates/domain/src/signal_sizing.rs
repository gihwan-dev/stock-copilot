use crate::order_size::{OrderSize, order_size};
use crate::{
    Allocation, AllocationDisplay, AllocationError, AllocationInstrument, AssetInstrument,
    CommissionRateFact, Draft, Market, Money, OrderAmountBasis, OrderSide, OrderTerms,
    PortfolioValuation, Price, Proposal, Quantity, ResolvedOrderInstrument, SectorAssignments,
    SimulatedTrade, Timestamp, TradeSide, TradeSimulationError, TradeTaxFact, WholeOrderQuantity,
};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalSizingGap {
    PriceUnknown,
    QuantityUnknown,
    Arithmetic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalWeightGap {
    InsufficientCash,
    SellExceedsHolding,
    AccountUnreadable,
    NotComputable,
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
    basis: OrderAmountBasis,
    weight_after: Result<AllocationDisplay, SignalWeightGap>,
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
    pub const fn basis(&self) -> OrderAmountBasis {
        self.basis
    }
    pub fn weight_after(&self) -> Result<&AllocationDisplay, SignalWeightGap> {
        self.weight_after.as_ref().map_err(|gap| *gap)
    }
}

struct SizedOrder {
    quantity: Quantity,
    whole: Option<WholeOrderQuantity>,
    price: Price,
    basis: OrderAmountBasis,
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
    let OrderSize::Shares { quantity, limit } = order_size(terms) else {
        return Err(SignalSizingGap::QuantityUnknown);
    };
    let (price, basis) = match limit {
        Some(fixed) => (fixed, OrderAmountBasis::Fixed),
        None => (
            priced(current, &terms.market())?,
            OrderAmountBasis::Estimated,
        ),
    };
    Ok(SizedOrder {
        quantity,
        whole: WholeOrderQuantity::try_new(quantity).ok(),
        price,
        basis,
    })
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

const fn simulation_gap(error: &TradeSimulationError) -> SignalWeightGap {
    match error {
        TradeSimulationError::InsufficientCash(_) => SignalWeightGap::InsufficientCash,
        TradeSimulationError::SellExceedsHolding(_) => SignalWeightGap::SellExceedsHolding,
        TradeSimulationError::CashUnavailable(_) => SignalWeightGap::AccountUnreadable,
        TradeSimulationError::MissingPrice(_)
        | TradeSimulationError::PriceCurrencyMismatch(_)
        | TradeSimulationError::Arithmetic
        | TradeSimulationError::InvalidPortfolio
        | TradeSimulationError::TooManyTrades => SignalWeightGap::NotComputable,
    }
}

const fn allocation_gap(error: &AllocationError) -> SignalWeightGap {
    match error {
        AllocationError::Incomplete
        | AllocationError::MissingFx
        | AllocationError::CashObservationFailed(_) => SignalWeightGap::AccountUnreadable,
        AllocationError::ZeroTotal
        | AllocationError::NegativeValue
        | AllocationError::NegativeCash(_)
        | AllocationError::TotalMismatch
        | AllocationError::Arithmetic(_)
        | AllocationError::Conversion(_) => SignalWeightGap::NotComputable,
    }
}

fn weight_after(
    valuation: Option<&PortfolioValuation>,
    instrument: &ResolvedOrderInstrument,
    side: OrderSide,
    order: &SizedOrder,
) -> Result<AllocationDisplay, SignalWeightGap> {
    let held = valuation.ok_or(SignalWeightGap::AccountUnreadable)?;
    let whole = order.whole.ok_or(SignalWeightGap::NotComputable)?;
    let trade = SimulatedTrade::new(
        instrument.clone(),
        match side {
            OrderSide::Buy => TradeSide::Buy,
            OrderSide::Sell => TradeSide::Sell,
        },
        whole,
        Some(order.price),
    );
    let simulated =
        crate::simulate_trades(held, &[trade]).map_err(|error| simulation_gap(&error))?;
    let allocation = Allocation::new(simulated.valuation(), &SectorAssignments::default());
    let weights = allocation
        .assets()
        .instruments()
        .as_ref()
        .map_err(allocation_gap)?;
    let key = AllocationInstrument::new(instrument);
    Ok(weights
        .entries()
        .iter()
        .find_map(|entry| match entry.key() {
            AssetInstrument::Holding(found) if *found == key => Some(entry.display().clone()),
            AssetInstrument::Holding(_) | AssetInstrument::Cash(_) => None,
        })
        .unwrap_or_else(AllocationDisplay::zero))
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
        basis: order.basis,
        weight_after: weight_after(facts.valuation, intent.instrument(), side, &order),
    })
}
