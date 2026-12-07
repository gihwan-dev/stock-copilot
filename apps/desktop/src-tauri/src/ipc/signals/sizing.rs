use domain::{
    MasterInstrument, PortfolioValuation, Price, ProposalId, SignalSizing, SignalSizingFacts,
    SignalSizingGap, Timestamp,
};
use serde::Serialize;
use specta::Type;

use super::CurrentProposals;
use crate::estimate_flow::trade_tax;
use crate::ipc::portfolio::{UiMoney, stored, ui_money, view_outcome, weight_text};
use crate::ipc::state::ScreenState;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiSizingStatus {
    #[serde(rename = "sized")]
    Sized,
    #[serde(rename = "unavailable")]
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiSizingGap {
    #[serde(rename = "no-proposal")]
    NoProposal,
    #[serde(rename = "unreadable")]
    Unreadable,
    #[serde(rename = "price-unknown")]
    PriceUnknown,
    #[serde(rename = "not-computable")]
    NotComputable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiSignalSizing {
    pub status: UiSizingStatus,
    pub reason: Option<UiSizingGap>,
    pub quantity: Option<String>,
    pub amount: Option<UiMoney>,
    pub costs: Option<UiMoney>,
    pub weight_after: Option<String>,
}

const fn unavailable(reason: UiSizingGap) -> UiSignalSizing {
    UiSignalSizing {
        status: UiSizingStatus::Unavailable,
        reason: Some(reason),
        quantity: None,
        amount: None,
        costs: None,
        weight_after: None,
    }
}

fn sized_view(sized: &SignalSizing) -> Option<UiSignalSizing> {
    Some(UiSignalSizing {
        status: UiSizingStatus::Sized,
        reason: None,
        quantity: Some(sized.quantity().as_decimal().to_string()),
        amount: Some(ui_money(&sized.amount())?),
        costs: match sized.costs() {
            Some(value) => Some(ui_money(&value)?),
            None => None,
        },
        weight_after: sized.weight_after().map(weight_text),
    })
}

pub(super) async fn current_valuation(screen: Option<&ScreenState>) -> Option<PortfolioValuation> {
    let view = stored(screen?.backend().load_portfolio_view().await).ok()?;
    view_outcome(&view).ok().cloned()
}

pub(super) struct SizingInputs<'a> {
    pub(super) proposal: Option<&'a ProposalId>,
    pub(super) master: &'a MasterInstrument,
    pub(super) current: Option<Price>,
    pub(super) valuation: Option<&'a PortfolioValuation>,
    pub(super) at: Timestamp,
}

pub(super) async fn sizing_of(
    proposals: Option<&dyn CurrentProposals>,
    inputs: SizingInputs<'_>,
) -> UiSignalSizing {
    let (Some(id), Some(source)) = (inputs.proposal, proposals) else {
        return unavailable(UiSizingGap::NoProposal);
    };
    let draft = match source.draft(id.clone(), inputs.master.clone()).await {
        Ok(Some(found)) => found,
        Ok(None) => return unavailable(UiSizingGap::NoProposal),
        Err(_unreadable) => return unavailable(UiSizingGap::Unreadable),
    };
    let intent = draft.intent();
    let market = intent.known_market();
    let commission = source.commission(intent.account_id().clone(), market).await;
    let tax = trade_tax(market);
    let facts = SignalSizingFacts {
        current: inputs.current,
        commission: commission.as_ref(),
        tax: tax.as_ref(),
        valuation: inputs.valuation,
        at: inputs.at,
    };
    match domain::signal_sizing(&draft, &facts) {
        Ok(sized) => sized_view(&sized).unwrap_or(unavailable(UiSizingGap::NotComputable)),
        Err(SignalSizingGap::PriceUnknown) => unavailable(UiSizingGap::PriceUnknown),
        Err(SignalSizingGap::QuantityUnknown | SignalSizingGap::Arithmetic) => {
            unavailable(UiSizingGap::NotComputable)
        }
    }
}
