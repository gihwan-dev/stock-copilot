use application::OrderHistoryRow;
use domain::{BrokerOrderMoney, BrokerOrderPrice, BrokerOrderStatus, OrderProgress, OrderSide};
use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Manager, Runtime};

use super::briefing::kst_iso;
use super::error::{IpcError, IpcErrorKind};
use super::portfolio::{UiMoney, ui_money};
use crate::holdings_link::InstrumentDirectory;
use crate::order_tracking::{
    LoadedOrderHistory, OrderTrackingState, RefreshHealth, display_order_name,
};

#[cfg(test)]
mod tests;

const ROW_LIMIT: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiOrderSide {
    #[serde(rename = "buy")]
    Buy,
    #[serde(rename = "sell")]
    Sell,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiOrderStatus {
    #[serde(rename = "pending")]
    Pending,
    #[serde(rename = "partial-filled")]
    PartialFilled,
    #[serde(rename = "filled")]
    Filled,
    #[serde(rename = "canceled")]
    Canceled,
    #[serde(rename = "rejected")]
    Rejected,
    #[serde(rename = "replaced")]
    Replaced,
    #[serde(rename = "unknown")]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiOrderProgress {
    #[serde(rename = "unfilled")]
    Unfilled,
    #[serde(rename = "partially-filled")]
    PartiallyFilled,
    #[serde(rename = "filled")]
    Filled,
    #[serde(rename = "ended")]
    Ended,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiOrderRefreshState {
    #[serde(rename = "complete")]
    Complete,
    #[serde(rename = "partial-failure")]
    PartialFailure,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiOrderHistoryRow {
    pub id: String,
    pub ordered_at: String,
    pub symbol: String,
    pub name: String,
    pub side: UiOrderSide,
    pub quantity: String,
    pub filled_quantity: String,
    pub price: Option<UiMoney>,
    pub filled_amount: Option<UiMoney>,
    pub status: UiOrderStatus,
    pub progress: UiOrderProgress,
    pub filled_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiOrderHistoryView {
    pub recorded_at: String,
    pub rows: Vec<UiOrderHistoryRow>,
    pub refresh: UiOrderRefreshState,
}

const fn map_side(side: OrderSide) -> UiOrderSide {
    match side {
        OrderSide::Buy => UiOrderSide::Buy,
        OrderSide::Sell => UiOrderSide::Sell,
    }
}

const fn map_status(status: &BrokerOrderStatus) -> UiOrderStatus {
    match status {
        BrokerOrderStatus::Pending
        | BrokerOrderStatus::PendingCancel
        | BrokerOrderStatus::PendingReplace => UiOrderStatus::Pending,
        BrokerOrderStatus::PartialFilled => UiOrderStatus::PartialFilled,
        BrokerOrderStatus::Filled => UiOrderStatus::Filled,
        BrokerOrderStatus::Canceled => UiOrderStatus::Canceled,
        BrokerOrderStatus::Rejected
        | BrokerOrderStatus::CancelRejected
        | BrokerOrderStatus::ReplaceRejected => UiOrderStatus::Rejected,
        BrokerOrderStatus::Replaced => UiOrderStatus::Replaced,
        BrokerOrderStatus::Unknown(_) => UiOrderStatus::Unknown,
    }
}

const fn map_progress(progress: OrderProgress) -> UiOrderProgress {
    match progress {
        OrderProgress::Unfilled => UiOrderProgress::Unfilled,
        OrderProgress::PartiallyFilled => UiOrderProgress::PartiallyFilled,
        OrderProgress::Filled => UiOrderProgress::Filled,
        OrderProgress::Ended => UiOrderProgress::Ended,
    }
}

const fn map_refresh(refresh: RefreshHealth) -> UiOrderRefreshState {
    match refresh {
        RefreshHealth::Complete => UiOrderRefreshState::Complete,
        RefreshHealth::PartialFailure => UiOrderRefreshState::PartialFailure,
    }
}

fn price_money(price: domain::Price) -> Option<UiMoney> {
    ui_money(&price.as_money())
}

fn to_row(entry: &OrderHistoryRow, directory: &InstrumentDirectory) -> Option<UiOrderHistoryRow> {
    let order = entry.order();
    let price = match (order.average_filled_price(), order.price()) {
        (Some(avg), _) => price_money(avg),
        (None, BrokerOrderPrice::Known(specified)) => price_money(specified),
        (None, BrokerOrderPrice::Absent) => None,
    };
    let filled_amount = match order.filled_amount() {
        BrokerOrderMoney::Known(amount) => ui_money(&amount),
        BrokerOrderMoney::Absent => None,
    };
    let symbol = order.instrument().symbol();
    Some(UiOrderHistoryRow {
        id: order.order_id().as_str().to_owned(),
        ordered_at: kst_iso(order.ordered_at())?,
        symbol: symbol.as_str().to_owned(),
        name: display_order_name(symbol, directory),
        side: map_side(order.side()),
        quantity: order.quantity().as_decimal().normalize().to_string(),
        filled_quantity: order.filled_quantity().as_decimal().normalize().to_string(),
        price,
        filled_amount,
        status: map_status(order.status()),
        progress: map_progress(entry.progress()),
        filled_at: order.filled_at().and_then(kst_iso),
    })
}

#[must_use]
pub fn to_order_history_view(
    loaded: &LoadedOrderHistory,
    directory: &InstrumentDirectory,
) -> Option<UiOrderHistoryView> {
    let mut rows = Vec::new();
    for entry in loaded.rows.iter().take(ROW_LIMIT) {
        rows.push(to_row(entry, directory)?);
    }
    Some(UiOrderHistoryView {
        recorded_at: kst_iso(loaded.recorded_at)?,
        rows,
        refresh: map_refresh(loaded.refresh),
    })
}

pub async fn load_order_history<R: Runtime>(
    app: &AppHandle<R>,
) -> Result<UiOrderHistoryView, IpcError> {
    let state = app
        .try_state::<OrderTrackingState>()
        .map(|managed| managed.inner().clone())
        .ok_or(IpcError {
            kind: IpcErrorKind::NoData,
        })?;
    let directory = app
        .try_state::<InstrumentDirectory>()
        .map_or_else(InstrumentDirectory::default, |managed| {
            managed.inner().clone()
        });
    let loaded = state.backend().load_order_history().await?;
    to_order_history_view(&loaded, &directory).ok_or(IpcError {
        kind: IpcErrorKind::Bug,
    })
}
