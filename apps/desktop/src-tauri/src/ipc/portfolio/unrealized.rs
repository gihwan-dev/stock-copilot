use domain::{
    Currency, HoldingReturn, UnrealizedGap, UnrealizedPnl, UnrealizedSummary, ValuationAccuracy,
};
use serde::Serialize;
use specta::Type;

use super::{UiMoney, UiSignedAmount, precision, signed, ui_money};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiUnrealizedState {
    #[serde(rename = "ready")]
    Ready,
    #[serde(rename = "missing-fx")]
    MissingFx,
    #[serde(rename = "missing-price")]
    MissingPrice,
    #[serde(rename = "not-computable")]
    NotComputable,
    #[serde(rename = "empty")]
    Empty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiUnrealizedBasis {
    #[serde(rename = "exact")]
    Exact,
    #[serde(rename = "approximate")]
    Approximate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiUnrealized {
    pub state: UiUnrealizedState,
    pub profit: Option<UiSignedAmount>,
    pub purchase: Option<UiMoney>,
    pub basis: Option<UiUnrealizedBasis>,
}

const fn state(gap: UnrealizedGap) -> UiUnrealizedState {
    match gap {
        UnrealizedGap::MissingFx => UiUnrealizedState::MissingFx,
        UnrealizedGap::MissingPrice => UiUnrealizedState::MissingPrice,
        UnrealizedGap::NotComputable => UiUnrealizedState::NotComputable,
    }
}

const fn basis(accuracy: ValuationAccuracy) -> UiUnrealizedBasis {
    match accuracy {
        ValuationAccuracy::Exact => UiUnrealizedBasis::Exact,
        ValuationAccuracy::Approximate => UiUnrealizedBasis::Approximate,
    }
}

fn rate_text(rate: HoldingReturn) -> Option<String> {
    match rate {
        HoldingReturn::Defined(quotient) => Some(
            domain::display_quotient_percent(&quotient, precision(2)?)
                .0
                .as_str()
                .to_owned(),
        ),
        HoldingReturn::ZeroCost => None,
    }
}

fn ready(pnl: &UnrealizedPnl) -> Option<UiUnrealized> {
    Some(UiUnrealized {
        state: UiUnrealizedState::Ready,
        profit: Some(signed(pnl.profit(), rate_text(pnl.rate()))?),
        purchase: Some(ui_money(&pnl.purchase())?),
        basis: Some(basis(pnl.accuracy())),
    })
}

const fn gap_view(gap: UnrealizedGap) -> UiUnrealized {
    empty_view(state(gap))
}

const fn empty_view(state: UiUnrealizedState) -> UiUnrealized {
    UiUnrealized {
        state,
        profit: None,
        purchase: None,
        basis: None,
    }
}

pub(super) fn ui_unrealized(found: Result<UnrealizedPnl, UnrealizedGap>) -> UiUnrealized {
    match found {
        Ok(pnl) => match pnl.rate() {
            HoldingReturn::ZeroCost => empty_view(UiUnrealizedState::Empty),
            HoldingReturn::Defined(_) => {
                ready(&pnl).unwrap_or_else(|| gap_view(UnrealizedGap::NotComputable))
            }
        },
        Err(gap) => gap_view(gap),
    }
}

pub(super) fn usd_profit_krw(summary: &UnrealizedSummary) -> Option<UiSignedAmount> {
    let pnl = summary.currency(Currency::Usd).ok()?;
    signed(summary.usd_profit_krw().ok()?, rate_text(pnl.rate()))
}

pub(super) fn without_cost(summary: &UnrealizedSummary) -> Option<String> {
    let count = summary.zero_cost().as_usize();
    (count > 0).then(|| count.to_string())
}
