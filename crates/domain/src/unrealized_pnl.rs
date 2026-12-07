use crate::{
    Currency, EvaluationError, FxRate, HoldingCount, HoldingReturn, Money, PortfolioValuation,
    SelectedValue, Total, ValuationAccuracy, ValuedHolding, valuation_fx_rate,
};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnrealizedGap {
    MissingPrice,
    MissingFx,
    NotComputable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnrealizedPnl {
    profit: Money,
    purchase: Money,
    rate: HoldingReturn,
    accuracy: ValuationAccuracy,
}

impl UnrealizedPnl {
    fn new(
        profit: Money,
        purchase: Money,
        accuracy: ValuationAccuracy,
    ) -> Result<Self, UnrealizedGap> {
        let rate = if purchase.amount().as_decimal().is_zero() {
            HoldingReturn::ZeroCost
        } else {
            HoldingReturn::Defined(
                profit
                    .checked_ratio(&purchase)
                    .map_err(EvaluationError::Arithmetic)
                    .map_err(evaluation_gap)?,
            )
        };
        Ok(Self {
            profit,
            purchase,
            rate,
            accuracy,
        })
    }
    #[must_use]
    pub const fn profit(&self) -> Money {
        self.profit
    }
    #[must_use]
    pub const fn purchase(&self) -> Money {
        self.purchase
    }
    #[must_use]
    pub const fn rate(&self) -> HoldingReturn {
        self.rate
    }
    #[must_use]
    pub const fn accuracy(&self) -> ValuationAccuracy {
        self.accuracy
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnrealizedSummary {
    krw: Result<UnrealizedPnl, UnrealizedGap>,
    usd: Result<UnrealizedPnl, UnrealizedGap>,
    usd_profit_krw: Result<Money, UnrealizedGap>,
    total: Result<UnrealizedPnl, UnrealizedGap>,
    zero_cost: HoldingCount,
}

impl UnrealizedSummary {
    pub const fn currency(&self, currency: Currency) -> Result<UnrealizedPnl, UnrealizedGap> {
        match currency {
            Currency::Krw => self.krw,
            Currency::Usd => self.usd,
        }
    }
    pub const fn usd_profit_krw(&self) -> Result<Money, UnrealizedGap> {
        self.usd_profit_krw
    }
    pub const fn total(&self) -> Result<UnrealizedPnl, UnrealizedGap> {
        self.total
    }
    #[must_use]
    pub const fn zero_cost(&self) -> &HoldingCount {
        &self.zero_cost
    }
}

fn of_currency(holding: &ValuedHolding, currency: Currency) -> Option<&ValuedHolding> {
    (holding.holding().currency() == currency).then_some(holding)
}

fn without_cost(holding: &ValuedHolding) -> Option<&ValuedHolding> {
    holding
        .holding()
        .acquisition_price()
        .money()
        .amount()
        .as_decimal()
        .is_zero()
        .then_some(holding)
}

const fn evaluation_gap(error: EvaluationError) -> UnrealizedGap {
    match error {
        EvaluationError::MissingPrice => UnrealizedGap::MissingPrice,
        EvaluationError::MissingFx => UnrealizedGap::MissingFx,
        EvaluationError::Arithmetic(_)
        | EvaluationError::Conversion(_)
        | EvaluationError::BuyingPower(_) => UnrealizedGap::NotComputable,
    }
}

fn incomplete_gap(valuation: &PortfolioValuation, currency: Currency) -> UnrealizedGap {
    valuation
        .holdings()
        .iter()
        .filter_map(|holding| of_currency(holding, currency))
        .find_map(|holding| {
            holding
                .currency_sum()
                .err()
                .or_else(|| holding.valuation().computed().err())
        })
        .map_or(UnrealizedGap::NotComputable, evaluation_gap)
}

fn zero_cost_profit(
    valuation: &PortfolioValuation,
    currency: Currency,
) -> Result<Money, UnrealizedGap> {
    valuation
        .holdings()
        .iter()
        .filter_map(|holding| of_currency(holding, currency))
        .filter_map(without_cost)
        .try_fold(crate::holding::zero(currency), |sum, holding| {
            let profit = holding
                .valuation()
                .selected_profit()
                .map(SelectedValue::value)
                .map_err(evaluation_gap)?;
            sum.checked_add(&profit)
                .map_err(EvaluationError::Arithmetic)
                .map_err(evaluation_gap)
        })
}

fn currency_pnl(
    valuation: &PortfolioValuation,
    currency: Currency,
) -> Result<UnrealizedPnl, UnrealizedGap> {
    let summary = valuation.currency_summary(currency);
    let (Total::Complete(profit), Total::Complete(purchase)) =
        (summary.profit().selected(), summary.purchase().selected())
    else {
        return Err(incomplete_gap(valuation, currency));
    };
    let excluded = zero_cost_profit(valuation, currency)?;
    let counted = profit
        .value()
        .checked_sub(&excluded)
        .map_err(EvaluationError::Arithmetic)
        .map_err(evaluation_gap)?;
    UnrealizedPnl::new(counted, *purchase.value(), ValuationAccuracy::Exact)
}

fn in_krw(money: Money, rate: Option<FxRate>) -> Result<Money, UnrealizedGap> {
    if money.currency() == Currency::Krw {
        return Ok(money);
    }
    if money.amount().as_decimal().is_zero() {
        return Ok(crate::holding::zero(Currency::Krw));
    }
    rate.ok_or(UnrealizedGap::MissingFx)?
        .convert_for_aggregation(money)
        .map(|converted| converted.into_parts().0)
        .map_err(EvaluationError::Conversion)
        .map_err(evaluation_gap)
}

fn combined(
    krw: Result<UnrealizedPnl, UnrealizedGap>,
    usd: Result<UnrealizedPnl, UnrealizedGap>,
    rate: Option<FxRate>,
) -> Result<UnrealizedPnl, UnrealizedGap> {
    let (domestic, foreign) = (krw?, usd?);
    let accuracy = if foreign.purchase.amount().as_decimal().is_zero()
        && foreign.profit.amount().as_decimal().is_zero()
    {
        ValuationAccuracy::Exact
    } else {
        ValuationAccuracy::Approximate
    };
    let profit = sum(domestic.profit, in_krw(foreign.profit, rate)?)?;
    let purchase = sum(domestic.purchase, in_krw(foreign.purchase, rate)?)?;
    UnrealizedPnl::new(profit, purchase, accuracy)
}

fn sum(left: Money, right: Money) -> Result<Money, UnrealizedGap> {
    left.checked_add(&right)
        .map_err(EvaluationError::Arithmetic)
        .map_err(evaluation_gap)
}

#[must_use]
pub fn unrealized_summary(valuation: &PortfolioValuation) -> UnrealizedSummary {
    let rate = valuation_fx_rate(valuation);
    let krw = currency_pnl(valuation, Currency::Krw);
    let usd = currency_pnl(valuation, Currency::Usd);
    UnrealizedSummary {
        krw,
        usd,
        usd_profit_krw: usd.and_then(|found| in_krw(found.profit, rate)),
        total: combined(krw, usd, rate),
        zero_cost: HoldingCount::new(valuation.holdings().iter().filter_map(without_cost).count()),
    }
}
