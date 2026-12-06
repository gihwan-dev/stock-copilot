use std::collections::BTreeMap;

use domain::{Candle, QuoteInstrument, ValuedHolding};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, Runtime};

use super::{
    InstrumentsIpcState, STOP_LOOKBACK_DAYS, StopReading, UiStopPreview, error, lookback, quotes,
    read_stop, settled_rows,
};
use crate::holdings_link::InstrumentDirectory;
use crate::ipc::error::{IpcError, IpcErrorKind};
use crate::ipc::portfolio::{stored, view_outcome};
use crate::ipc::state::ScreenState;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
pub enum HoldingStopsScope {
    #[serde(rename = "current")]
    Current,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct GetHoldingStopsRequest {
    pub scope: HoldingStopsScope,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiHoldingStopStatus {
    #[serde(rename = "ready")]
    Ready,
    #[serde(rename = "no-entry")]
    NoEntry,
    #[serde(rename = "unavailable")]
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiHoldingStopRow {
    pub symbol: String,
    pub status: UiHoldingStopStatus,
    pub stop: Option<UiStopPreview>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiHoldingStops {
    pub rows: Vec<UiHoldingStopRow>,
}

fn row(holding: &ValuedHolding, reading: StopReading) -> UiHoldingStopRow {
    let (status, stop) = match reading {
        StopReading::Ready(preview) => (UiHoldingStopStatus::Ready, Some(preview)),
        StopReading::NoEntry => (UiHoldingStopStatus::NoEntry, None),
        StopReading::Unavailable => (UiHoldingStopStatus::Unavailable, None),
    };
    UiHoldingStopRow {
        symbol: holding.instrument().symbol().as_str().to_owned(),
        status,
        stop,
    }
}

async fn adjusted(
    state: &InstrumentsIpcState,
    instrument: Option<&QuoteInstrument>,
    window: domain::TimeInterval,
) -> Option<Vec<Candle>> {
    state
        .market
        .adjusted_daily(instrument?.clone(), window)
        .await
        .ok()
}

fn targets<'a>(
    held: &'a [ValuedHolding],
    directory: &InstrumentDirectory,
) -> Vec<(&'a ValuedHolding, Option<QuoteInstrument>)> {
    held.iter()
        .map(|holding| {
            let quote = directory
                .entry(holding.instrument().symbol())
                .and_then(|entry| entry.master.quote_instrument().ok());
            (holding, quote)
        })
        .collect()
}

fn current_price(
    priced: Option<&BTreeMap<domain::Symbol, super::Quoted>>,
    holding: &ValuedHolding,
) -> Option<domain::Price> {
    priced
        .and_then(|found| found.get(holding.instrument().symbol()))
        .map(|found| found.price)
        .or_else(|| holding.holding().current_price())
}

pub async fn load_holding_stops(
    state: &InstrumentsIpcState,
    screen: Option<&ScreenState>,
    directory: &InstrumentDirectory,
) -> Result<UiHoldingStops, IpcError> {
    let backend = screen
        .map(ScreenState::backend)
        .ok_or(error(IpcErrorKind::NoData))?;
    let view = stored(backend.load_portfolio_view().await)?;
    let held = view_outcome(&view)?.holdings().to_vec();
    let window = lookback(state.clock.now(), STOP_LOOKBACK_DAYS).ok_or(error(IpcErrorKind::Bug))?;
    let targets = targets(&held, directory);
    let instruments = targets
        .iter()
        .filter_map(|(_, quote)| quote.clone())
        .collect();
    let (quoted, rows) = tokio::join!(quotes(state, instruments), settled_rows(screen));
    let priced = quoted.ok();
    let mut readings = Vec::with_capacity(targets.len());
    for (holding, quote) in &targets {
        let bars = adjusted(state, quote.as_ref(), window).await;
        let current = current_price(priced.as_ref(), holding);
        readings.push(row(
            holding,
            read_stop(bars.as_deref(), &rows, holding, current),
        ));
    }
    Ok(UiHoldingStops { rows: readings })
}

#[tauri::command]
#[specta::specta]
pub async fn get_holding_stops<R: Runtime>(
    app: AppHandle<R>,
    request: GetHoldingStopsRequest,
) -> Result<UiHoldingStops, IpcError> {
    let GetHoldingStopsRequest {
        scope: HoldingStopsScope::Current,
    } = request;
    let state = app
        .try_state::<InstrumentsIpcState>()
        .map(|managed| managed.inner().clone())
        .ok_or(error(IpcErrorKind::NoData))?;
    let directory = app
        .try_state::<InstrumentDirectory>()
        .map_or_else(InstrumentDirectory::default, |names| names.inner().clone());
    let screen = app.try_state::<ScreenState>();
    load_holding_stops(&state, screen.as_ref().map(tauri::State::inner), &directory).await
}
