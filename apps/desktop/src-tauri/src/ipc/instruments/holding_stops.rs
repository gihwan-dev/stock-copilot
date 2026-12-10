use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use application::{PortError, PortErrorKind, RetryDelay, UnavailableCause};
use domain::{
    Candle, Nanosecond, Price, QuoteInstrument, SpanSeconds, Symbol, TimeInterval, TimeSpan,
    Timestamp, ValuedHolding,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, Runtime};
use tokio::sync::{Mutex, Semaphore};
use tokio::task::JoinSet;

use super::{
    BarFailure, CachedBars, InstrumentsIpcState, STOP_LOOKBACK_DAYS, StopBars, StopReading,
    UiStopPreview, error, lookback, quotes, read_stop, settled_rows,
};
use crate::holdings_link::InstrumentDirectory;
use crate::ipc::briefing::kst_iso;
use crate::ipc::error::{IpcError, IpcErrorKind};
use crate::ipc::live_telemetry::managed_now_kst;
use crate::ipc::portfolio::{stored, view_outcome};
use crate::ipc::state::ScreenState;

#[cfg(test)]
mod tests;

const STOP_BARS_REUSE_SECONDS: u64 = 1_800;
const STOP_BARS_FAILURE_COOLDOWN_SECONDS: u64 = 60;
const STOP_BARS_MAX_CONCURRENCY: usize = 4;
const STOP_QUOTES_BUDGET_SECONDS: u64 = 3;
const STOP_BARS_TOTAL_BUDGET_SECONDS: u64 = 6;
const STOP_BAR_ITEM_BUDGET_SECONDS: u64 = 4;

#[derive(Debug, Clone, Copy)]
struct StopBudgets {
    quotes: Duration,
    bars: Duration,
    per_symbol: Duration,
}

impl StopBudgets {
    const DEFAULT: Self = Self {
        quotes: Duration::from_secs(STOP_QUOTES_BUDGET_SECONDS),
        bars: Duration::from_secs(STOP_BARS_TOTAL_BUDGET_SECONDS),
        per_symbol: Duration::from_secs(STOP_BAR_ITEM_BUDGET_SECONDS),
    };
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiHoldingStopUnavailableReason {
    #[serde(rename = "delayed")]
    Delayed,
    #[serde(rename = "uncomputable")]
    Uncomputable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiHoldingStopRow {
    pub symbol: String,
    pub status: UiHoldingStopStatus,
    pub stop: Option<UiStopPreview>,
    pub stored_price_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub unavailable_reason: Option<UiHoldingStopUnavailableReason>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiHoldingStops {
    pub rows: Vec<UiHoldingStopRow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub checked_at: Option<String>,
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
    let (status, stop, unavailable_reason) = match reading {
        StopReading::Ready(preview) => (UiHoldingStopStatus::Ready, Some(preview), None),
        StopReading::NoEntry => (UiHoldingStopStatus::NoEntry, None, None),
        StopReading::Delayed => (
            UiHoldingStopStatus::Unavailable,
            None,
            Some(UiHoldingStopUnavailableReason::Delayed),
        ),
        StopReading::Uncomputable => (
            UiHoldingStopStatus::Unavailable,
            None,
            Some(UiHoldingStopUnavailableReason::Uncomputable),
        ),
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
        unavailable_reason,
    }
}

enum CachedBarLookup {
    Ready(Arc<[Candle]>),
    CoolingDown(BarFailure),
    Miss,
}

enum CooldownPolicy {
    CacheFailure(BarFailure),
    RetryImmediately,
}

#[derive(Clone)]
enum BarOutcome {
    Ready(Arc<[Candle]>),
    Delayed,
    Uncomputable,
}

impl BarOutcome {
    fn from_failure(failure: BarFailure) -> Self {
        match failure {
            BarFailure::Delayed => Self::Delayed,
            BarFailure::Uncomputable => Self::Uncomputable,
        }
    }

    fn as_stop_bars(&self) -> StopBars<'_> {
        match self {
            Self::Ready(bars) => StopBars::Ready(bars.as_ref()),
            Self::Delayed => StopBars::Delayed,
            Self::Uncomputable => StopBars::Uncomputable,
        }
    }
}

fn cutoff(now: Timestamp, seconds: u64) -> Option<Timestamp> {
    let span = TimeSpan::try_new(SpanSeconds::new(seconds), Nanosecond::new(0));
    now.checked_sub(span.ok()?).ok()
}

fn fresh_ready(entry: &CachedBars, now: Timestamp) -> Option<Arc<[Candle]>> {
    let limit = cutoff(now, STOP_BARS_REUSE_SECONDS)?;
    match entry {
        CachedBars::Ready { fetched, bars } if *fetched >= limit => Some(Arc::clone(bars)),
        CachedBars::Ready { .. } | CachedBars::Cooldown { .. } => None,
    }
}

fn lookup_cached(entry: Option<&CachedBars>, now: Timestamp) -> CachedBarLookup {
    let Some(cached) = entry else {
        return CachedBarLookup::Miss;
    };
    if let Some(bars) = fresh_ready(cached, now) {
        return CachedBarLookup::Ready(bars);
    }
    match cached {
        CachedBars::Cooldown { failed_at, failure }
            if cutoff(now, STOP_BARS_FAILURE_COOLDOWN_SECONDS)
                .is_some_and(|limit| *failed_at >= limit) =>
        {
            CachedBarLookup::CoolingDown(*failure)
        }
        CachedBars::Ready { .. } | CachedBars::Cooldown { .. } => CachedBarLookup::Miss,
    }
}

async fn lookup_bars(
    state: &InstrumentsIpcState,
    symbol: &Symbol,
    now: Timestamp,
) -> CachedBarLookup {
    let cache = state.stop_bars.lock().await;
    lookup_cached(cache.get(symbol), now)
}

async fn reused_bars(
    state: &InstrumentsIpcState,
    symbol: &Symbol,
    now: Timestamp,
) -> Option<Arc<[Candle]>> {
    match lookup_bars(state, symbol, now).await {
        CachedBarLookup::Ready(bars) => Some(bars),
        CachedBarLookup::CoolingDown(_) | CachedBarLookup::Miss => None,
    }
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
        CachedBars::Ready {
            fetched: now,
            bars: Arc::clone(&shared),
        },
    );
    shared
}

async fn remember_cooldown(
    state: &InstrumentsIpcState,
    symbol: &Symbol,
    now: Timestamp,
    failure: BarFailure,
) {
    let mut cache = state.stop_bars.lock().await;
    if cache
        .get(symbol)
        .and_then(|entry| fresh_ready(entry, now))
        .is_some()
    {
        return;
    }
    let _previous = cache.insert(
        symbol.clone(),
        CachedBars::Cooldown {
            failed_at: now,
            failure,
        },
    );
}

const fn cooldown_policy(failure: PortError) -> CooldownPolicy {
    match failure.kind() {
        PortErrorKind::NotFound(_) | PortErrorKind::Unsupported(_) => {
            CooldownPolicy::CacheFailure(BarFailure::Uncomputable)
        }
        PortErrorKind::Unavailable {
            cause: UnavailableCause::RateLimited,
            retry: RetryDelay::Unknown | RetryDelay::Known(_),
        }
        | PortErrorKind::Unavailable {
            cause:
                UnavailableCause::Maintenance
                | UnavailableCause::ServerError
                | UnavailableCause::Network
                | UnavailableCause::ExpiredToken,
            retry: RetryDelay::Known(_),
        }
        | PortErrorKind::InvalidRequest(_)
        | PortErrorKind::AccessDenied(_)
        | PortErrorKind::InvalidResponse(_)
        | PortErrorKind::MasterNotReady(_) => CooldownPolicy::CacheFailure(BarFailure::Delayed),
        PortErrorKind::Unavailable {
            cause:
                UnavailableCause::Maintenance
                | UnavailableCause::ServerError
                | UnavailableCause::Network
                | UnavailableCause::ExpiredToken,
            retry: RetryDelay::Unknown,
        } => CooldownPolicy::RetryImmediately,
    }
}

struct BarPlan {
    resolved: BTreeMap<Symbol, BarOutcome>,
    pending: Vec<QuoteInstrument>,
}

async fn plan_bars(
    state: &InstrumentsIpcState,
    targets: &[(&ValuedHolding, Option<QuoteInstrument>)],
    now: Timestamp,
) -> BarPlan {
    let mut resolved = BTreeMap::new();
    let mut pending = Vec::new();
    let mut seen = BTreeSet::new();
    for (holding, quote) in targets {
        if Price::try_new(holding.holding().acquisition_price().money()).is_err() {
            continue;
        }
        let Some(instrument) = quote else {
            continue;
        };
        if !seen.insert(instrument.symbol().clone()) {
            continue;
        }
        match lookup_bars(state, instrument.symbol(), now).await {
            CachedBarLookup::Ready(bars) => {
                let _previous =
                    resolved.insert(instrument.symbol().clone(), BarOutcome::Ready(bars));
            }
            CachedBarLookup::CoolingDown(failure) => {
                let _previous = resolved.insert(
                    instrument.symbol().clone(),
                    BarOutcome::from_failure(failure),
                );
            }
            CachedBarLookup::Miss => pending.push(instrument.clone()),
        }
    }
    BarPlan { resolved, pending }
}

struct BarFetchContext {
    state: InstrumentsIpcState,
    window: TimeInterval,
    per_symbol: Duration,
    semaphore: Arc<Semaphore>,
    fetched: Arc<Mutex<BTreeMap<Symbol, BarOutcome>>>,
}

async fn fetch_single_bars(context: Arc<BarFetchContext>, instrument: QuoteInstrument) {
    let Ok(_permit) = Arc::clone(&context.semaphore).acquire_owned().await else {
        return;
    };
    if let Some(bars) = reused_bars(
        &context.state,
        instrument.symbol(),
        context.state.clock.now(),
    )
    .await
    {
        let _previous = context
            .fetched
            .lock()
            .await
            .insert(instrument.symbol().clone(), BarOutcome::Ready(bars));
        return;
    }
    let reply = tokio::time::timeout(
        context.per_symbol,
        context
            .state
            .market
            .adjusted_daily(instrument.clone(), context.window),
    )
    .await;
    let completed_at = context.state.clock.now();
    let outcome = match reply {
        Ok(Ok(bars)) => {
            let shared =
                remember_bars(&context.state, instrument.symbol(), completed_at, bars).await;
            BarOutcome::Ready(shared)
        }
        Ok(Err(failure)) => match cooldown_policy(failure) {
            CooldownPolicy::CacheFailure(kind) => {
                remember_cooldown(&context.state, instrument.symbol(), completed_at, kind).await;
                BarOutcome::from_failure(kind)
            }
            CooldownPolicy::RetryImmediately => BarOutcome::Delayed,
        },
        Err(_elapsed) => {
            remember_cooldown(
                &context.state,
                instrument.symbol(),
                completed_at,
                BarFailure::Delayed,
            )
            .await;
            BarOutcome::Delayed
        }
    };
    let _previous = context
        .fetched
        .lock()
        .await
        .insert(instrument.symbol().clone(), outcome);
}

async fn bars_within_budget(
    state: &InstrumentsIpcState,
    targets: &[(&ValuedHolding, Option<QuoteInstrument>)],
    window: TimeInterval,
    budgets: StopBudgets,
) -> BTreeMap<Symbol, BarOutcome> {
    let mut plan = plan_bars(state, targets, window.end()).await;
    if plan.pending.is_empty() {
        return plan.resolved;
    }
    let requested: Vec<Symbol> = plan
        .pending
        .iter()
        .map(|instrument| instrument.symbol().clone())
        .collect();
    let fetched = Arc::new(Mutex::new(BTreeMap::new()));
    let context = Arc::new(BarFetchContext {
        state: state.clone(),
        window,
        per_symbol: budgets.per_symbol,
        semaphore: Arc::new(Semaphore::new(STOP_BARS_MAX_CONCURRENCY)),
        fetched: Arc::clone(&fetched),
    });
    let run = async {
        let mut tasks = JoinSet::new();
        for instrument in plan.pending {
            let _handle = tasks.spawn(fetch_single_bars(Arc::clone(&context), instrument));
        }
        while let Some(joined) = tasks.join_next().await {
            match joined {
                Ok(()) => {}
                Err(_error) => {}
            }
        }
    };
    match tokio::time::timeout(budgets.bars, run).await {
        Ok(()) => {}
        Err(_elapsed) => {
            let abandoned_at = state.clock.now();
            let finished = fetched.lock().await.keys().cloned().collect::<Vec<_>>();
            for symbol in requested.iter().filter(|symbol| !finished.contains(symbol)) {
                remember_cooldown(state, symbol, abandoned_at, BarFailure::Delayed).await;
            }
        }
    }
    let completed = fetched.lock().await;
    for (symbol, outcome) in completed.iter() {
        let _previous = plan.resolved.insert(symbol.clone(), outcome.clone());
    }
    plan.resolved
}

async fn quotes_within_budget(
    state: &InstrumentsIpcState,
    instruments: Vec<QuoteInstrument>,
    budget: Duration,
) -> Option<BTreeMap<Symbol, super::Quoted>> {
    match tokio::time::timeout(budget, quotes(state, instruments)).await {
        Ok(Ok(found)) => Some(found),
        Ok(Err(_)) | Err(_) => None,
    }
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

async fn load_holding_stops_with_budgets(
    state: &InstrumentsIpcState,
    screen: Option<&ScreenState>,
    directory: &InstrumentDirectory,
    budgets: StopBudgets,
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
    let (priced, rows, bars_map) = tokio::join!(
        quotes_within_budget(state, instruments, budgets.quotes),
        settled_rows(screen),
        bars_within_budget(state, &targets, window, budgets),
    );
    let mut readings = Vec::with_capacity(targets.len());
    for (holding, quote) in &targets {
        let bars = match quote {
            None => StopBars::Uncomputable,
            Some(_) => bars_map
                .get(holding.instrument().symbol())
                .map_or(StopBars::Delayed, BarOutcome::as_stop_bars),
        };
        let current = current_price(priced.as_ref(), holding);
        let reading = read_stop(bars, &rows, holding, current.price());
        readings.push(row(holding, reading, &current));
    }
    Ok(UiHoldingStops {
        rows: readings,
        checked_at: None,
    })
}

pub async fn load_holding_stops(
    state: &InstrumentsIpcState,
    screen: Option<&ScreenState>,
    directory: &InstrumentDirectory,
) -> Result<UiHoldingStops, IpcError> {
    load_holding_stops_with_budgets(state, screen, directory, StopBudgets::DEFAULT).await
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
    let mut view =
        load_holding_stops(&state, screen.as_ref().map(tauri::State::inner), &directory).await?;
    view.checked_at = managed_now_kst(&app);
    Ok(view)
}
