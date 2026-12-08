use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, RwLock};

use application::{
    BrokerRead, Clock, EventBus, ManageWatchlist, PortError, QuoteObservation, StoredView,
    Watchlist, WatchlistError, WatchlistOutcome, WatchlistRepository,
};
use domain::{
    AdjustmentBasis, CalendarDate, Candle, CandlePeriod, InstrumentId, MasterInstrument,
    Nanosecond, OffsetSeconds, PortfolioValuation, Price, PriceAdjustment, QuoteInstrument,
    SpanSeconds, StopStanding, Symbol, SyncOutcome, TimeInterval, TimeSpan, Timestamp,
    ValuedHolding, assess_trailing_stop, estimated_entry, holding_entry, stop_preview,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, Runtime};

use super::briefing::kst_iso;
use super::error::{IpcError, IpcErrorKind};
use super::portfolio::{
    UiDirection, UiMoney, percent, precision, return_rate, signed, ui_direction, ui_money,
};
use super::state::{BoxFuture, ScreenState};
use crate::holdings_link::{DirectoryEntry, InstrumentDirectory};

pub mod holding_stops;
#[cfg(test)]
mod overseas_tests;
#[cfg(test)]
mod stop_tests;
#[cfg(test)]
mod tests;

const DAY_SECONDS: u64 = 86_400;
const CLOSE_LOOKBACK_DAYS: u64 = 14;
const CHART_LOOKBACK_DAYS: u64 = 120;
const CHART_CANDLES: usize = 60;
const STOP_LOOKBACK_DAYS: u64 = 400;

pub use holding_stops::{
    GetHoldingStopsRequest, HoldingStopsScope, UiHoldingStopRow, UiHoldingStopStatus,
    UiHoldingStopUnavailableReason, UiHoldingStops, load_holding_stops,
};

fn candles_unavailable() -> PortError {
    PortError::new(
        application::ReadEndpoint::Candles,
        application::HttpStatus::NotReceived,
        application::PortErrorKind::Unavailable {
            cause: application::UnavailableCause::ServerError,
            retry: application::RetryDelay::Unknown,
        },
    )
}

pub trait InstrumentMarket: Send + Sync {
    fn quotes(
        &self,
        instruments: Vec<QuoteInstrument>,
    ) -> BoxFuture<'_, Result<Vec<QuoteObservation>, PortError>>;
    fn daily(
        &self,
        instrument: QuoteInstrument,
        window: TimeInterval,
    ) -> BoxFuture<'_, Result<Vec<Candle>, PortError>>;
    fn adjusted_daily(
        &self,
        _instrument: QuoteInstrument,
        _window: TimeInterval,
    ) -> BoxFuture<'_, Result<Vec<Candle>, PortError>> {
        Box::pin(std::future::ready(Err(candles_unavailable())))
    }
}

impl<B: BrokerRead + 'static> InstrumentMarket for B {
    fn quotes(
        &self,
        instruments: Vec<QuoteInstrument>,
    ) -> BoxFuture<'_, Result<Vec<QuoteObservation>, PortError>> {
        Box::pin(async move { BrokerRead::quotes(self, &instruments).await })
    }

    fn daily(
        &self,
        instrument: QuoteInstrument,
        window: TimeInterval,
    ) -> BoxFuture<'_, Result<Vec<Candle>, PortError>> {
        Box::pin(async move {
            BrokerRead::candles(
                self,
                &instrument,
                window,
                CandlePeriod::Daily,
                PriceAdjustment::Raw,
            )
            .await
        })
    }

    fn adjusted_daily(
        &self,
        instrument: QuoteInstrument,
        window: TimeInterval,
    ) -> BoxFuture<'_, Result<Vec<Candle>, PortError>> {
        Box::pin(async move {
            BrokerRead::candles(
                self,
                &instrument,
                window,
                CandlePeriod::Daily,
                PriceAdjustment::Adjusted(AdjustmentBasis::new(window.end())),
            )
            .await
        })
    }
}

pub trait WatchlistBook: Send + Sync {
    fn list(&self) -> BoxFuture<'_, Result<Watchlist, WatchlistError>>;
    fn add(
        &self,
        master: MasterInstrument,
    ) -> BoxFuture<'_, Result<WatchlistOutcome, WatchlistError>>;
    fn remove(
        &self,
        instrument: InstrumentId,
    ) -> BoxFuture<'_, Result<WatchlistOutcome, WatchlistError>>;
}

struct ManagedWatchlist<W, C> {
    repository: Arc<W>,
    clock: Arc<C>,
    events: Arc<EventBus>,
}

impl<W: WatchlistRepository + 'static, C: Clock + 'static> WatchlistBook
    for ManagedWatchlist<W, C>
{
    fn list(&self) -> BoxFuture<'_, Result<Watchlist, WatchlistError>> {
        Box::pin(async move {
            ManageWatchlist::new(self.repository.as_ref(), self.clock.as_ref(), &self.events)
                .list()
                .await
        })
    }

    fn add(
        &self,
        master: MasterInstrument,
    ) -> BoxFuture<'_, Result<WatchlistOutcome, WatchlistError>> {
        Box::pin(async move {
            ManageWatchlist::new(self.repository.as_ref(), self.clock.as_ref(), &self.events)
                .add(&master)
                .await
        })
    }

    fn remove(
        &self,
        instrument: InstrumentId,
    ) -> BoxFuture<'_, Result<WatchlistOutcome, WatchlistError>> {
        Box::pin(async move {
            ManageWatchlist::new(self.repository.as_ref(), self.clock.as_ref(), &self.events)
                .remove(&instrument)
                .await
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CachedClose {
    offset: OffsetSeconds,
    date: CalendarDate,
    close: Price,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BarFailure {
    Delayed,
    Uncomputable,
}

#[derive(Debug, Clone)]
enum CachedBars {
    Ready {
        fetched: Timestamp,
        bars: Arc<[Candle]>,
    },
    Cooldown {
        failed_at: Timestamp,
        failure: BarFailure,
    },
}

#[derive(Clone)]
pub struct InstrumentsIpcState {
    market: Arc<dyn InstrumentMarket>,
    watchlist: Arc<dyn WatchlistBook>,
    clock: Arc<dyn Clock>,
    closes: Arc<RwLock<BTreeMap<Symbol, CachedClose>>>,
    stop_bars: Arc<tokio::sync::Mutex<BTreeMap<Symbol, CachedBars>>>,
}

impl fmt::Debug for InstrumentsIpcState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("InstrumentsIpcState")
    }
}

impl InstrumentsIpcState {
    #[must_use]
    pub fn new<W: WatchlistRepository + 'static, C: Clock + 'static>(
        market: Arc<dyn InstrumentMarket>,
        repository: Arc<W>,
        clock: Arc<C>,
        events: Arc<EventBus>,
    ) -> Self {
        Self {
            market,
            watchlist: Arc::new(ManagedWatchlist {
                repository,
                clock: Arc::clone(&clock),
                events,
            }),
            clock,
            closes: Arc::default(),
            stop_bars: Arc::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct GetInstrumentsRequest {
    pub scope: InstrumentsScope,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
pub enum InstrumentsScope {
    #[serde(rename = "tracked")]
    Tracked,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct InstrumentRequest {
    pub symbol: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiInstrumentOrigin {
    #[serde(rename = "holding")]
    Holding,
    #[serde(rename = "watchlist")]
    Watchlist,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiDailyChange {
    pub rate: String,
    pub direction: UiDirection,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiInstrumentRow {
    pub symbol: String,
    pub name: String,
    pub origin: UiInstrumentOrigin,
    pub today: Option<UiDailyChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub quoted_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiInstrumentsView {
    pub rows: Vec<UiInstrumentRow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub as_of: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiInstrumentCandle {
    pub date: String,
    pub open: String,
    pub high: String,
    pub low: String,
    pub close: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiStopStanding {
    #[serde(rename = "holding")]
    Holding,
    #[serde(rename = "price-below")]
    PriceBelow,
    #[serde(rename = "breached")]
    Breached,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiStopPreview {
    pub line: UiMoney,
    pub gap_rate: String,
    pub standing: UiStopStanding,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiInstrumentHolding {
    pub quantity: String,
    pub value: UiMoney,
    pub profit: UiMoney,
    pub profit_rate: String,
    pub stop: Option<UiStopPreview>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiInstrumentDetail {
    pub symbol: String,
    pub name: String,
    pub price: UiMoney,
    pub today: Option<UiDailyChange>,
    pub quoted_at: String,
    pub candles: Vec<UiInstrumentCandle>,
    pub holding: Option<UiInstrumentHolding>,
    pub news: Vec<crate::ipc::instrument_news::UiInstrumentNews>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiWatchlistOutcome {
    #[serde(rename = "applied")]
    Applied,
    #[serde(rename = "rejected")]
    Rejected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiWatchlistRejection {
    #[serde(rename = "unknown-instrument")]
    UnknownInstrument,
    #[serde(rename = "inactive-instrument")]
    InactiveInstrument,
    #[serde(rename = "capacity-exceeded")]
    CapacityExceeded,
    #[serde(rename = "not-in-watchlist")]
    NotInWatchlist,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub struct UiWatchlistChange {
    pub outcome: UiWatchlistOutcome,
    pub reason: Option<UiWatchlistRejection>,
}

const APPLIED: UiWatchlistChange = UiWatchlistChange {
    outcome: UiWatchlistOutcome::Applied,
    reason: None,
};

const fn rejected(reason: UiWatchlistRejection) -> UiWatchlistChange {
    UiWatchlistChange {
        outcome: UiWatchlistOutcome::Rejected,
        reason: Some(reason),
    }
}

const fn error(kind: IpcErrorKind) -> IpcError {
    IpcError { kind }
}

fn days(count: u64) -> Option<TimeSpan> {
    TimeSpan::try_new(
        SpanSeconds::new(count.checked_mul(DAY_SECONDS)?),
        Nanosecond::new(0),
    )
    .ok()
}

fn lookback(now: Timestamp, count: u64) -> Option<TimeInterval> {
    let start = now.checked_sub(days(count)?).ok()?;
    TimeInterval::try_new(start, now).ok()
}

fn decimal(price: Price) -> String {
    price
        .as_money()
        .amount()
        .as_decimal()
        .normalize()
        .to_string()
}

fn date_text(date: CalendarDate) -> String {
    format!(
        "{:04}-{:02}-{:02}",
        date.year().as_i32(),
        date.month().as_u8(),
        date.day().as_u8()
    )
}

fn change(previous: Option<Price>, current: Price) -> Option<UiDailyChange> {
    let moved = domain::daily_change(&previous?, &current).ok()?;
    let (rate, _direction) = domain::display_quotient_percent(&moved.rate(), precision(2)?);
    Some(UiDailyChange {
        rate: rate.as_str().to_owned(),
        direction: ui_direction(moved.direction()),
    })
}

struct Quoted {
    price: Price,
    at: Timestamp,
}

fn quoted(observation: QuoteObservation) -> Option<(Symbol, Quoted)> {
    let quote = observation.result.ok()?;
    let price = quote.last_price()?;
    Some((
        observation.instrument.symbol().clone(),
        Quoted {
            price,
            at: quote.timestamp().unwrap_or_else(|| quote.collected_at()),
        },
    ))
}

fn cached_close(state: &InstrumentsIpcState, symbol: &Symbol, at: Timestamp) -> Option<Price> {
    let closes = match state.closes.read() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    let cached = closes.get(symbol)?;
    let today = at.date_at_offset(cached.offset).ok()?;
    (today == cached.date).then_some(cached.close)
}

fn remember_close(
    state: &InstrumentsIpcState,
    symbol: &Symbol,
    at: Timestamp,
    candles: &[Candle],
) -> Option<Price> {
    let close = domain::previous_session_close(candles, at)?;
    let offset = candles.first()?.time().timestamp().offset_seconds();
    let date = at.date_at_offset(offset).ok()?;
    let mut closes = match state.closes.write() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    let _previous = closes.insert(
        symbol.clone(),
        CachedClose {
            offset,
            date,
            close,
        },
    );
    Some(close)
}

async fn previous_close(
    state: &InstrumentsIpcState,
    quote: &QuoteInstrument,
    at: Timestamp,
) -> Option<Price> {
    if let Some(close) = cached_close(state, quote.symbol(), at) {
        return Some(close);
    }
    let window = lookback(state.clock.now(), CLOSE_LOOKBACK_DAYS)?;
    let candles = state.market.daily(quote.clone(), window).await.ok()?;
    remember_close(state, quote.symbol(), at, &candles)
}

async fn quotes(
    state: &InstrumentsIpcState,
    instruments: Vec<QuoteInstrument>,
) -> Result<BTreeMap<Symbol, Quoted>, PortError> {
    if instruments.is_empty() {
        return Ok(BTreeMap::new());
    }
    let observations = state.market.quotes(instruments).await?;
    Ok(observations.into_iter().filter_map(quoted).collect())
}

pub(crate) struct Tracked {
    pub(crate) symbol: Symbol,
    pub(crate) entry: DirectoryEntry,
    pub(crate) origin: UiInstrumentOrigin,
}

pub(crate) async fn tracked_instruments(
    state: &InstrumentsIpcState,
    screen: Option<&ScreenState>,
    directory: &InstrumentDirectory,
) -> Result<Vec<Tracked>, IpcError> {
    let watchlist = state.watchlist.list().await.map_err(list_error)?;
    let held = holdings(screen).await;
    Ok(tracked(&held, &watchlist, directory))
}

pub(crate) async fn last_prices(
    state: &InstrumentsIpcState,
    instruments: Vec<QuoteInstrument>,
) -> Option<BTreeMap<Symbol, Price>> {
    let found = quotes(state, instruments).await.ok()?;
    Some(
        found
            .into_iter()
            .map(|(symbol, quote)| (symbol, quote.price))
            .collect(),
    )
}

fn holdings_of(view: &StoredView<PortfolioValuation>) -> Vec<ValuedHolding> {
    match view {
        StoredView::Missing => Vec::new(),
        StoredView::Recorded(recorded) => match recorded.outcome() {
            SyncOutcome::Complete(valuation) | SyncOutcome::Partial(valuation) => {
                valuation.holdings().to_vec()
            }
            SyncOutcome::Failed | SyncOutcome::AccessBlocked => Vec::new(),
        },
    }
}

pub(crate) async fn recent_adjusted_candles(
    state: &InstrumentsIpcState,
    instrument: QuoteInstrument,
    count: u64,
) -> Vec<Candle> {
    let Some(window) = lookback(state.clock.now(), count) else {
        return Vec::new();
    };
    match state.market.adjusted_daily(instrument, window).await {
        Ok(mut bars) => {
            bars.sort_by_key(|bar| bar.time().timestamp());
            bars
        }
        Err(_) => Vec::new(),
    }
}

pub(crate) struct HeldQuote {
    pub(crate) instrument: InstrumentId,
    pub(crate) previous_close: Price,
    pub(crate) current: Price,
}

pub(crate) struct HeldName {
    pub(crate) instrument: InstrumentId,
    pub(crate) symbol: Symbol,
    pub(crate) name: String,
}

pub(crate) async fn held_names(
    screen: Option<&ScreenState>,
    directory: &InstrumentDirectory,
) -> Vec<HeldName> {
    holdings(screen)
        .await
        .iter()
        .filter_map(|holding| {
            let symbol = holding.instrument().symbol();
            directory.entry(symbol).map(|entry| HeldName {
                instrument: entry.master.row().instrument_id.clone(),
                symbol: symbol.clone(),
                name: entry.name.as_str().to_owned(),
            })
        })
        .collect()
}

pub(crate) async fn held_instrument_ids(
    screen: Option<&ScreenState>,
    directory: &InstrumentDirectory,
) -> std::collections::BTreeSet<InstrumentId> {
    holdings(screen)
        .await
        .iter()
        .filter_map(|holding| directory.entry(holding.instrument().symbol()))
        .map(|entry| entry.master.row().instrument_id.clone())
        .collect()
}

pub(crate) async fn held_quotes(
    state: &InstrumentsIpcState,
    screen: Option<&ScreenState>,
    directory: &InstrumentDirectory,
) -> Vec<HeldQuote> {
    let mut found = Vec::new();
    for holding in holdings(screen).await {
        let Some(current) = holding.holding().current_price() else {
            continue;
        };
        let Some(entry) = directory.entry(holding.instrument().symbol()) else {
            continue;
        };
        let Ok(quote) = entry.master.quote_instrument() else {
            continue;
        };
        let Some(close) = previous_close(state, &quote, holding.holding().observed_at()).await
        else {
            continue;
        };
        found.push(HeldQuote {
            instrument: entry.master.row().instrument_id.clone(),
            previous_close: close,
            current,
        });
    }
    found
}

pub(crate) async fn current_holdings(screen: Option<&ScreenState>) -> Vec<ValuedHolding> {
    holdings(screen).await
}

async fn holdings(screen: Option<&ScreenState>) -> Vec<ValuedHolding> {
    let Some(backend) = screen.map(ScreenState::backend) else {
        return Vec::new();
    };
    match backend.load_portfolio_view().await {
        Ok(view) => holdings_of(&view),
        Err(_unreadable) => Vec::new(),
    }
}

fn tracked(
    held: &[ValuedHolding],
    watchlist: &Watchlist,
    directory: &InstrumentDirectory,
) -> Vec<Tracked> {
    let mut seen = Vec::<Symbol>::new();
    let mut rows = Vec::new();
    for holding in held {
        let symbol = holding.instrument().symbol().clone();
        if let Some(entry) = directory.entry(&symbol)
            && !seen.contains(&symbol)
        {
            seen.push(symbol.clone());
            rows.push(Tracked {
                symbol,
                entry,
                origin: UiInstrumentOrigin::Holding,
            });
        }
    }
    for item in watchlist.entries() {
        if let Some(entry) = directory.by_instrument(item.instrument()) {
            let symbol = entry.master.row().symbol.clone();
            if !seen.contains(&symbol) {
                seen.push(symbol.clone());
                rows.push(Tracked {
                    symbol,
                    entry,
                    origin: UiInstrumentOrigin::Watchlist,
                });
            }
        }
    }
    rows
}

fn watchlist_error(error: WatchlistError) -> Result<UiWatchlistChange, IpcError> {
    match error {
        WatchlistError::CapacityExceeded => Ok(rejected(UiWatchlistRejection::CapacityExceeded)),
        WatchlistError::DuplicateInstrument => Ok(APPLIED),
        WatchlistError::InactiveInstrument => {
            Ok(rejected(UiWatchlistRejection::InactiveInstrument))
        }
        WatchlistError::ConcurrentUpdate => Err(error_kind_retryable()),
        WatchlistError::Storage(failure) => Err(IpcError::from(
            application::ClassifiedError::class(&failure),
        )),
    }
}

const fn error_kind_retryable() -> IpcError {
    error(IpcErrorKind::Retryable)
}

fn list_error(failure: WatchlistError) -> IpcError {
    match failure {
        WatchlistError::Storage(storage) => {
            IpcError::from(application::ClassifiedError::class(&storage))
        }
        WatchlistError::CapacityExceeded
        | WatchlistError::DuplicateInstrument
        | WatchlistError::InactiveInstrument
        | WatchlistError::ConcurrentUpdate => error_kind_retryable(),
    }
}

pub async fn load_instruments(
    state: &InstrumentsIpcState,
    screen: Option<&ScreenState>,
    directory: &InstrumentDirectory,
) -> Result<UiInstrumentsView, IpcError> {
    let watchlist = state.watchlist.list().await.map_err(list_error)?;
    let held = holdings(screen).await;
    let rows = tracked(&held, &watchlist, directory);
    let instruments = rows
        .iter()
        .filter_map(|row| row.entry.master.quote_instrument().ok())
        .collect::<Vec<_>>();
    let priced = quotes(state, instruments.clone()).await.ok();
    let mut converted = Vec::new();
    let mut latest_quote_at: Option<Timestamp> = None;
    for row in rows {
        let quote = priced.as_ref().and_then(|found| found.get(&row.symbol));
        let quoted_at = quote.and_then(|found| {
            latest_quote_at = Some(latest_quote_at.map_or(found.at, |prev| prev.max(found.at)));
            kst_iso(found.at)
        });
        let today = match (
            quote,
            instruments
                .iter()
                .find(|instrument| *instrument.symbol() == row.symbol),
        ) {
            (Some(found_quote), Some(instrument)) => change(
                previous_close(state, instrument, found_quote.at).await,
                found_quote.price,
            ),
            (None, _) | (Some(_), None) => None,
        };
        converted.push(UiInstrumentRow {
            symbol: row.symbol.as_str().to_owned(),
            name: row.entry.name.as_str().to_owned(),
            origin: row.origin,
            today,
            quoted_at,
        });
    }
    Ok(UiInstrumentsView {
        rows: converted,
        as_of: latest_quote_at.and_then(kst_iso),
    })
}

fn holding_view(holding: &ValuedHolding) -> Option<UiInstrumentHolding> {
    let value = holding.valuation().selected().ok()?;
    let profit = holding.valuation().selected_profit().ok()?.value();
    let shown = signed(profit, Some(String::from("0")))?;
    Some(UiInstrumentHolding {
        quantity: holding
            .holding()
            .quantity()
            .as_decimal()
            .normalize()
            .to_string(),
        value: ui_money(&value)?,
        profit: shown.amount,
        profit_rate: return_rate(holding).unwrap_or_else(|| String::from("0")),
        stop: None,
    })
}

pub(crate) async fn settled_rows(screen: Option<&ScreenState>) -> Vec<domain::Transaction> {
    let Some(backend) = screen.map(ScreenState::backend) else {
        return Vec::new();
    };
    match backend.load_transactions().await {
        Ok(Some(record)) => match record.outcome() {
            SyncOutcome::Complete(found) | SyncOutcome::Partial(found) => {
                found.active_settled_for_calculation().cloned().collect()
            }
            SyncOutcome::Failed | SyncOutcome::AccessBlocked => Vec::new(),
        },
        Ok(None) | Err(_) => Vec::new(),
    }
}

#[derive(Clone, Copy)]
pub(super) enum StopBars<'a> {
    Ready(&'a [Candle]),
    Delayed,
    Uncomputable,
}

pub(super) enum StopReading {
    Ready(UiStopPreview),
    NoEntry,
    Delayed,
    Uncomputable,
}

pub(super) fn read_stop(
    bars: StopBars<'_>,
    rows: &[domain::Transaction],
    holding: &ValuedHolding,
    current: Option<Price>,
) -> StopReading {
    let Ok(paid) = Price::try_new(holding.holding().acquisition_price().money()) else {
        return StopReading::NoEntry;
    };
    let candles = match bars {
        StopBars::Ready(candles) => candles,
        StopBars::Delayed => return StopReading::Delayed,
        StopBars::Uncomputable => return StopReading::Uncomputable,
    };
    let Some(price) = current else {
        return StopReading::Delayed;
    };
    let market = holding.instrument().market();
    let Some(entry) = holding_entry(rows.iter(), (&market, holding.instrument().symbol()), paid)
        .or_else(|| estimated_entry(candles, paid))
    else {
        return StopReading::Uncomputable;
    };
    stop_preview(assess_trailing_stop(candles, &entry), price)
        .and_then(|preview| {
            Some(UiStopPreview {
                line: ui_money(&preview.line().as_money())?,
                gap_rate: percent(&preview.gap())?,
                standing: match preview.standing() {
                    StopStanding::Holding => UiStopStanding::Holding,
                    StopStanding::PriceBelow => UiStopStanding::PriceBelow,
                    StopStanding::Breached => UiStopStanding::Breached,
                },
            })
        })
        .map_or(StopReading::Uncomputable, StopReading::Ready)
}

async fn stop_view(
    state: &InstrumentsIpcState,
    screen: Option<&ScreenState>,
    instrument: QuoteInstrument,
    holding: &ValuedHolding,
    current: Price,
) -> Option<UiStopPreview> {
    let window = lookback(state.clock.now(), STOP_LOOKBACK_DAYS)?;
    let (fetched, rows) = tokio::join!(
        state.market.adjusted_daily(instrument, window),
        settled_rows(screen)
    );
    let bars = match fetched.as_deref() {
        Ok(candles) => StopBars::Ready(candles),
        Err(_) => StopBars::Delayed,
    };
    match read_stop(bars, &rows, holding, Some(current)) {
        StopReading::Ready(preview) => Some(preview),
        StopReading::NoEntry | StopReading::Delayed | StopReading::Uncomputable => None,
    }
}

fn parse_symbol(raw: &str) -> Result<Symbol, IpcError> {
    Symbol::try_new(raw).map_err(|_invalid| error(IpcErrorKind::UserFixable))
}

pub async fn load_instrument_detail(
    state: &InstrumentsIpcState,
    screen: Option<&ScreenState>,
    directory: &InstrumentDirectory,
    symbol: &Symbol,
) -> Result<UiInstrumentDetail, IpcError> {
    let entry = directory.entry(symbol).ok_or(error(IpcErrorKind::NoData))?;
    let instrument = entry
        .master
        .quote_instrument()
        .map_err(|_unquotable| error(IpcErrorKind::NoData))?;
    let quote = quotes(state, vec![instrument.clone()])
        .await
        .map_err(|_unpriced| error_kind_retryable())?
        .remove(symbol)
        .ok_or(error_kind_retryable())?;
    let window =
        lookback(state.clock.now(), CHART_LOOKBACK_DAYS).ok_or(error(IpcErrorKind::Bug))?;
    let fetched = state.market.daily(instrument.clone(), window).await.ok();
    let mut candles = fetched.as_deref().unwrap_or(&[]).to_vec();
    candles.sort_by_key(|candle| candle.time().timestamp());
    let previous = remember_close(state, symbol, quote.at, &candles)
        .or_else(|| cached_close(state, symbol, quote.at));
    let chart = candles
        .iter()
        .rev()
        .take(CHART_CANDLES)
        .rev()
        .map(|candle| {
            let values = candle.values();
            UiInstrumentCandle {
                date: date_text(candle.time().date()),
                open: decimal(values.open()),
                high: decimal(values.high()),
                low: decimal(values.low()),
                close: decimal(values.close()),
            }
        })
        .collect();
    let held = holdings(screen).await;
    let owned = held
        .iter()
        .find(|holding| holding.instrument().symbol() == symbol);
    let mut holding = owned.and_then(holding_view);
    if let (Some(view), Some(found)) = (holding.as_mut(), owned) {
        view.stop = stop_view(state, screen, instrument, found, quote.price).await;
    }
    Ok(UiInstrumentDetail {
        symbol: symbol.as_str().to_owned(),
        name: entry.name.as_str().to_owned(),
        price: ui_money(&quote.price.as_money()).ok_or(error(IpcErrorKind::Bug))?,
        today: change(previous, quote.price),
        quoted_at: kst_iso(quote.at).ok_or(error(IpcErrorKind::Bug))?,
        candles: chart,
        holding,
        news: Vec::new(),
    })
}

pub async fn add_to_watchlist(
    state: &InstrumentsIpcState,
    directory: &InstrumentDirectory,
    symbol: &Symbol,
) -> Result<UiWatchlistChange, IpcError> {
    let Some(entry) = directory.entry(symbol) else {
        return Ok(rejected(UiWatchlistRejection::UnknownInstrument));
    };
    match state.watchlist.add(entry.master).await {
        Ok(WatchlistOutcome::Added { .. } | WatchlistOutcome::AlreadyPresent(_)) => Ok(APPLIED),
        Ok(WatchlistOutcome::Removed { .. } | WatchlistOutcome::NotFound(_)) => {
            Err(error(IpcErrorKind::Bug))
        }
        Err(failure) => watchlist_error(failure),
    }
}

pub async fn remove_from_watchlist(
    state: &InstrumentsIpcState,
    directory: &InstrumentDirectory,
    symbol: &Symbol,
) -> Result<UiWatchlistChange, IpcError> {
    let Some(entry) = directory.entry(symbol) else {
        return Ok(rejected(UiWatchlistRejection::NotInWatchlist));
    };
    match state
        .watchlist
        .remove(entry.master.row().instrument_id.clone())
        .await
    {
        Ok(WatchlistOutcome::Removed { .. }) => Ok(APPLIED),
        Ok(WatchlistOutcome::NotFound(_)) => Ok(rejected(UiWatchlistRejection::NotInWatchlist)),
        Ok(WatchlistOutcome::Added { .. } | WatchlistOutcome::AlreadyPresent(_)) => {
            Err(error(IpcErrorKind::Bug))
        }
        Err(failure) => watchlist_error(failure),
    }
}

fn managed<R: Runtime>(
    app: &AppHandle<R>,
) -> Result<(InstrumentsIpcState, InstrumentDirectory), IpcError> {
    let state = app
        .try_state::<InstrumentsIpcState>()
        .map(|managed_state| managed_state.inner().clone())
        .ok_or(error(IpcErrorKind::NoData))?;
    let directory = app
        .try_state::<InstrumentDirectory>()
        .map_or_else(InstrumentDirectory::default, |names| names.inner().clone());
    Ok((state, directory))
}

#[tauri::command]
#[specta::specta]
pub async fn get_instruments<R: Runtime>(
    app: AppHandle<R>,
    request: GetInstrumentsRequest,
) -> Result<UiInstrumentsView, IpcError> {
    let GetInstrumentsRequest {
        scope: InstrumentsScope::Tracked,
    } = request;
    let (state, directory) = managed(&app)?;
    let screen = app.try_state::<ScreenState>();
    load_instruments(&state, screen.as_ref().map(tauri::State::inner), &directory).await
}

#[tauri::command]
#[specta::specta]
pub async fn get_instrument_detail<R: Runtime>(
    app: AppHandle<R>,
    request: InstrumentRequest,
) -> Result<UiInstrumentDetail, IpcError> {
    let symbol = parse_symbol(&request.symbol)?;
    let (state, directory) = managed(&app)?;
    let screen = app.try_state::<ScreenState>();
    let mut detail = load_instrument_detail(
        &state,
        screen.as_ref().map(tauri::State::inner),
        &directory,
        &symbol,
    )
    .await?;
    if let Some(store) = app.try_state::<Arc<store_sqlite::SqliteRepositories>>() {
        let parent = directory.parent_common_symbol(&symbol);
        detail.news = crate::ipc::instrument_news::recent_news_with_parent(
            store.inner().as_ref(),
            &symbol,
            parent.as_ref(),
            state.clock.now(),
        )
        .await;
    }
    Ok(detail)
}

#[tauri::command]
#[specta::specta]
pub async fn add_watchlist<R: Runtime>(
    app: AppHandle<R>,
    request: InstrumentRequest,
) -> Result<UiWatchlistChange, IpcError> {
    let symbol = parse_symbol(&request.symbol)?;
    let (state, directory) = managed(&app)?;
    add_to_watchlist(&state, &directory, &symbol).await
}

#[tauri::command]
#[specta::specta]
pub async fn remove_watchlist<R: Runtime>(
    app: AppHandle<R>,
    request: InstrumentRequest,
) -> Result<UiWatchlistChange, IpcError> {
    let symbol = parse_symbol(&request.symbol)?;
    let (state, directory) = managed(&app)?;
    remove_from_watchlist(&state, &directory, &symbol).await
}
