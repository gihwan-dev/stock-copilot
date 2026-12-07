use std::collections::BTreeMap;
use std::sync::Arc;

use domain::{
    Candle, Nanosecond, Price, QuoteInstrument, SpanSeconds, Symbol, TimeSpan, Timestamp,
    ValuedHolding,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, Runtime};

use super::{
    CachedBars, InstrumentsIpcState, STOP_LOOKBACK_DAYS, StopReading, UiStopPreview, error,
    lookback, quotes, read_stop, settled_rows,
};
use crate::holdings_link::InstrumentDirectory;
use crate::ipc::briefing::kst_iso;
use crate::ipc::error::{IpcError, IpcErrorKind};
use crate::ipc::portfolio::{stored, view_outcome};
use crate::ipc::state::ScreenState;

#[cfg(test)]
mod tests;

const STOP_BARS_REUSE_SECONDS: u64 = 1_800;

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
    pub stored_price_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiHoldingStops {
    pub rows: Vec<UiHoldingStopRow>,
}

enum Current {
    Quote(Price),
    Stored(Price),
    Missing,
}

impl Current {
    const fn price(&self) -> Option<Price> {
        match self {
            Self::Quote(price) | Self::Stored(price) => Some(*price),
            Self::Missing => None,
        }
    }
}

fn row(holding: &ValuedHolding, reading: StopReading, current: &Current) -> UiHoldingStopRow {
    let (status, stop) = match reading {
        StopReading::Ready(preview) => (UiHoldingStopStatus::Ready, Some(preview)),
        StopReading::NoEntry => (UiHoldingStopStatus::NoEntry, None),
        StopReading::Unavailable => (UiHoldingStopStatus::Unavailable, None),
    };
    let stored_price_at = match (&stop, current) {
        (Some(_), Current::Stored(_)) => kst_iso(holding.holding().observed_at()),
        (Some(_) | None, Current::Quote(_) | Current::Stored(_) | Current::Missing) => None,
    };
    UiHoldingStopRow {
        symbol: holding.instrument().symbol().as_str().to_owned(),
        status,
        stop,
        stored_price_at,
    }
}

fn reuse_cutoff(now: Timestamp) -> Option<Timestamp> {
    let span = TimeSpan::try_new(
        SpanSeconds::new(STOP_BARS_REUSE_SECONDS),
        Nanosecond::new(0),
    );
    now.checked_sub(span.ok()?).ok()
}

async fn reused_bars(
    state: &InstrumentsIpcState,
    symbol: &Symbol,
    now: Timestamp,
) -> Option<Arc<[Candle]>> {
    let cutoff = reuse_cutoff(now)?;
    let cache = state.stop_bars.lock().await;
    let found = cache.get(symbol)?;
    (found.fetched >= cutoff).then(|| Arc::clone(&found.bars))
}

async fn remember_bars(
    state: &InstrumentsIpcState,
    symbol: &Symbol,
    now: Timestamp,
    bars: Vec<Candle>,
) -> Arc<[Candle]> {
    let shared: Arc<[Candle]> = Arc::from(bars);
    let _previous = state.stop_bars.lock().await.insert(
        symbol.clone(),
        CachedBars {
            fetched: now,
            bars: Arc::clone(&shared),
        },
    );
    shared
}

async fn adjusted(
    state: &InstrumentsIpcState,
    instrument: Option<&QuoteInstrument>,
    window: domain::TimeInterval,
) -> Option<Arc<[Candle]>> {
    let target = instrument?;
    let now = window.end();
    if let Some(reused) = reused_bars(state, target.symbol(), now).await {
        return Some(reused);
    }
    let fetched = state
        .market
        .adjusted_daily(target.clone(), window)
        .await
        .ok()?;
    Some(remember_bars(state, target.symbol(), now, fetched).await)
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
    priced: Option<&BTreeMap<Symbol, super::Quoted>>,
    holding: &ValuedHolding,
) -> Current {
    match (
        priced.and_then(|found| found.get(holding.instrument().symbol())),
        holding.holding().current_price(),
    ) {
        (Some(found), _) => Current::Quote(found.price),
        (None, Some(stored)) => Current::Stored(stored),
        (None, None) => Current::Missing,
    }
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
        let reading = read_stop(bars.as_deref(), &rows, holding, current.price());
        readings.push(row(holding, reading, &current));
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
