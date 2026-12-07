use crate::{Money, OrderTerms, Price, Quantity};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OrderSize {
    Shares {
        quantity: Quantity,
        limit: Option<Price>,
    },
    Amount(Money),
}

pub(crate) fn order_size(terms: &OrderTerms) -> OrderSize {
    match *terms {
        OrderTerms::KrLimit {
            quantity, price, ..
        } => OrderSize::Shares {
            quantity: quantity.quantity(),
            limit: Some(price.price()),
        },
        OrderTerms::UsLimit {
            quantity, price, ..
        } => OrderSize::Shares {
            quantity: quantity.quantity(),
            limit: Some(price.price()),
        },
        OrderTerms::KrMarket { quantity, .. } | OrderTerms::UsMarketBuy { quantity } => {
            OrderSize::Shares {
                quantity: quantity.quantity(),
                limit: None,
            }
        }
        OrderTerms::UsMarketSell { quantity } => OrderSize::Shares {
            quantity: quantity.quantity(),
            limit: None,
        },
        OrderTerms::UsMarketAmountBuy { amount } => OrderSize::Amount(amount.money()),
    }
}
