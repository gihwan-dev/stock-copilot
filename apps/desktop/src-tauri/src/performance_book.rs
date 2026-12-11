use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, RwLock};

use application::{
    Clock, ComputePerformance, PerformanceHistorySource, PerformanceRunError, PerformanceSummary,
    PortError, SettledRowsSource, TransactionRead,
};
use domain::{
    AccountId, AssetClass, CalendarDate, Candle, CompleteTransactionResponse, Currency,
    FullInspectionPlan, FxRate, InspectionRangeDays, InstrumentId, KnownMarket, LotIdentity,
    MarketCalendar, PerformanceSpan, QuoteInstrument, SavedQuoteInstrument, SettledRowSet,
    SettlementWindow, SnapshotCalendar, SnapshotInstrumentHistory, Symbol, TimeInterval, Timestamp,
    WindowDay, valuation_time,
};
use tokio::sync::{Mutex, Semaphore};

use crate::ipc::state::BoxFuture;

pub const SPANS: [PerformanceSpan; 4] = [
    PerformanceSpan::OneMonth,
    PerformanceSpan::ThreeMonths,
    PerformanceSpan::SixMonths,
    PerformanceSpan::OneYear,
];

pub trait PerformanceFeed: Send + Sync {
    fn transactions<'a>(
        &'a self,
        account: &'a AccountId,
        window: SettlementWindow,
    ) -> BoxFuture<'a, Result<TransactionRead, PortError>>;
    fn calendar_on(
        &self,
        market: KnownMarket,
        date: CalendarDate,
    ) -> BoxFuture<'_, Result<MarketCalendar, PortError>>;
    fn fx_at(&self, at: Timestamp) -> BoxFuture<'_, Result<FxRate, PortError>>;
    fn buying_power<'a>(
        &'a self,
        account: &'a AccountId,
        currency: Currency,
    ) -> BoxFuture<'a, Result<domain::BuyingPower, PortError>>;
    fn daily_candles<'a>(
        &'a self,
        instrument: &'a QuoteInstrument,
        window: TimeInterval,
    ) -> BoxFuture<'a, Result<Vec<Candle>, PortError>>;
}

type Stock = (KnownMarket, Symbol);

struct CachedCandles {
    fetched_through: CalendarDate,
    candles: Vec<Candle>,
}

#[derive(Default)]
struct Caches {
    calendars: BTreeMap<(KnownMarket, CalendarDate), MarketCalendar>,
    rates: BTreeMap<CalendarDate, FxRate>,
    carried_rates: usize,
    missing_rates: usize,
    candles: BTreeMap<(Stock, CalendarDate), CachedCandles>,
}

#[derive(Default)]
struct BackfillRun {
    transactions: Vec<(AccountId, Result<CompleteTransactionResponse, PortError>)>,
    cash: Vec<((AccountId, Currency), Option<domain::BuyingPower>)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CandleCache {
    Drop,
    Keep,
}

const fn candle_cache_after(error: &PerformanceRunError) -> CandleCache {
    match error {
        PerformanceRunError::EdgeDay(
            _,
            domain::SnapshotError::MissingPrice | domain::SnapshotError::InvalidCandle,
        ) => CandleCache::Drop,
        PerformanceRunError::EdgeDay(..)
        | PerformanceRunError::Repository(_)
        | PerformanceRunError::Source(_)
        | PerformanceRunError::ValuationPeriod(_)
        | PerformanceRunError::NoValuedDays
        | PerformanceRunError::Cash(..)
        | PerformanceRunError::Performance(_) => CandleCache::Keep,
    }
}

pub struct FeedHistory {
    feed: Arc<dyn PerformanceFeed>,
    clock: Arc<dyn Clock>,
    caches: Mutex<Caches>,
    backfill_run: Mutex<Option<BackfillRun>>,
}

impl std::fmt::Debug for FeedHistory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FeedHistory")
    }
}

const fn currency_of(market: KnownMarket) -> Currency {
    match market {
        KnownMarket::Kr => Currency::Krw,
        KnownMarket::Us => Currency::Usd,
    }
}

fn instrument_id(stock: &Stock) -> Option<InstrumentId> {
    let prefix = match stock.0 {
        KnownMarket::Kr => "kr",
        KnownMarket::Us => "us",
    };
    InstrumentId::try_new(&format!("history:{prefix}:{}", stock.1.as_str())).ok()
}

fn quote(stock: &Stock) -> Option<QuoteInstrument> {
    QuoteInstrument::restore_from_saved_state(SavedQuoteInstrument {
        market: stock.0,
        currency: currency_of(stock.0),
        symbol: stock.1.clone(),
        instrument_id: instrument_id(stock)?,
    })
    .ok()
}

#[must_use]
pub fn traded_stocks(rows: &SettledRowSet) -> Vec<Stock> {
    let mut found: Vec<Stock> = Vec::new();
    for row in rows.history_rows() {
        let data = row.transaction().data();
        let (Some(symbol), Some(&AssetClass::Stock)) =
            (data.symbol.as_ref(), data.asset_class.as_ref())
        else {
            continue;
        };
        let Ok(market) = KnownMarket::try_from_market(&data.market) else {
            continue;
        };
        if !found
            .iter()
            .any(|known| known.0 == market && &known.1 == symbol)
        {
            found.push((market, symbol.clone()));
        }
    }
    found
}

const CARRY_DAYS: i64 = 7;
const LOOKBACK_SECONDS: u64 = 14 * 86_400;
const KST_OFFSET_SECONDS: i32 = 32_400;
pub const MAX_BACKFILL_LOOKBACK_DAYS: u64 = 365;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FxFallback {
    CarryWithinWindow,
    ExactDayOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DayShift {
    Backward(u64),
    Forward(u64),
}

fn shift_calendar_date(date: CalendarDate, shift: DayShift) -> Option<CalendarDate> {
    let utc = date.start_at_offset(domain::OffsetSeconds::new(0)).ok()?;
    let days = match shift {
        DayShift::Backward(count) | DayShift::Forward(count) => count,
    };
    let span = domain::TimeSpan::try_new(
        domain::SpanSeconds::new(days.checked_mul(86_400)?),
        domain::Nanosecond::new(0),
    )
    .ok()?;
    let shifted = match shift {
        DayShift::Backward(_) => utc.checked_sub(span).ok()?,
        DayShift::Forward(_) => utc.checked_add(span).ok()?,
    };
    Some(shifted.offset_calendar_date())
}

async fn existing_snapshot_dates<Store: application::ValuationRepository>(
    store: &Store,
    account: &AccountId,
    from: CalendarDate,
    before_exclusive: CalendarDate,
) -> Result<BTreeSet<CalendarDate>, application::SystemPortError> {
    let kst = domain::OffsetSeconds::new(KST_OFFSET_SECONDS);
    let (Ok(start), Ok(end)) = (
        from.start_at_offset(kst),
        before_exclusive.start_at_offset(kst),
    ) else {
        return Ok(BTreeSet::new());
    };
    let Ok(window) = TimeInterval::try_new(start, end) else {
        return Ok(BTreeSet::new());
    };
    let snapshots = store.history(account, window).await?;
    Ok(snapshots
        .iter()
        .map(domain::ValuationSnapshot::settlement_date)
        .collect())
}

async fn account_activity_start<Store, Portfolios>(
    store: &Store,
    portfolios: &Portfolios,
    account: &AccountId,
    lookback_floor: CalendarDate,
    today: CalendarDate,
) -> Result<(Option<CalendarDate>, BTreeSet<CalendarDate>), application::SystemPortError>
where
    Store: SettledRowsSource + application::ValuationRepository,
    Portfolios: application::PortfolioRepository,
{
    let kst = domain::OffsetSeconds::new(KST_OFFSET_SECONDS);
    let existing = existing_snapshot_dates(store, account, lookback_floor, today).await?;
    let rows = store.settled_rows(account).await?;
    let earliest_tx = rows
        .active_settled_for_calculation()
        .map(|row| row.data().settlement_date)
        .min();
    let earliest_snapshot = existing.first().copied();
    let earliest_portfolio = portfolios
        .latest(account)
        .await?
        .filter(|record| match record.outcome() {
            domain::SyncOutcome::Complete(_) | domain::SyncOutcome::Partial(_) => true,
            domain::SyncOutcome::Failed | domain::SyncOutcome::AccessBlocked => false,
        })
        .and_then(|record| record.recorded_at().date_at_offset(kst).ok());
    let earliest = [earliest_tx, earliest_snapshot, earliest_portfolio]
        .into_iter()
        .flatten()
        .min();
    Ok((earliest, existing))
}

pub async fn missing_days_for_account<Store, Portfolios>(
    store: &Store,
    portfolios: &Portfolios,
    account: &AccountId,
    now: Timestamp,
) -> Result<Vec<CalendarDate>, application::SystemPortError>
where
    Store: SettledRowsSource + application::ValuationRepository,
    Portfolios: application::PortfolioRepository,
{
    let kst = domain::OffsetSeconds::new(KST_OFFSET_SECONDS);
    let Ok(today) = now.date_at_offset(kst) else {
        return Ok(Vec::new());
    };
    let Some(end_date) = shift_calendar_date(today, DayShift::Backward(1)) else {
        return Ok(Vec::new());
    };
    let lookback_floor =
        shift_calendar_date(end_date, DayShift::Backward(MAX_BACKFILL_LOOKBACK_DAYS))
            .unwrap_or(end_date);
    let (earliest_activity, existing) =
        account_activity_start(store, portfolios, account, lookback_floor, today).await?;
    let Some(earliest) = earliest_activity else {
        return Ok(Vec::new());
    };
    let start_date = earliest.max(lookback_floor);
    if start_date > end_date {
        return Ok(Vec::new());
    }
    let mut missing = Vec::new();
    let mut cursor = start_date;
    while cursor <= end_date {
        if !existing.contains(&cursor)
            && scheduler::valuation_day_status(cursor) == scheduler::MarketDayStatus::Open
        {
            missing.push(cursor);
        }
        let Some(next) = shift_calendar_date(cursor, DayShift::Forward(1)) else {
            break;
        };
        cursor = next;
    }
    Ok(missing)
}

fn candle_window(window: SettlementWindow, now: Timestamp) -> Result<TimeInterval, PortError> {
    let lookback = domain::TimeSpan::try_new(
        domain::SpanSeconds::new(LOOKBACK_SECONDS),
        domain::Nanosecond::new(0),
    )
    .map_err(|_error| unavailable())?;
    let start = valuation_time(window.from())
        .checked_sub(lookback)
        .map_err(|_error| unavailable())?;
    TimeInterval::try_new(start, now).map_err(|_error| unavailable())
}

const fn unavailable() -> PortError {
    PortError::new(
        application::ReadEndpoint::Candles,
        application::HttpStatus::NotReceived,
        application::PortErrorKind::Unavailable {
            cause: application::UnavailableCause::ServerError,
            retry: application::RetryDelay::Unknown,
        },
    )
}

impl FeedHistory {
    #[must_use]
    pub fn new(feed: Arc<dyn PerformanceFeed>, clock: Arc<dyn Clock>) -> Self {
        Self {
            feed,
            clock,
            caches: Mutex::new(Caches::default()),
            backfill_run: Mutex::new(None),
        }
    }

    async fn calendar(
        &self,
        market: KnownMarket,
        date: CalendarDate,
    ) -> Result<MarketCalendar, PortError> {
        if let Some(found) = self.caches.lock().await.calendars.get(&(market, date)) {
            return Ok(found.clone());
        }
        let fetched = self.feed.calendar_on(market, date).await?;
        let mut caches = self.caches.lock().await;
        for implied in fetched.implied_holidays() {
            let _kept = caches
                .calendars
                .entry((market, implied.today().date()))
                .or_insert(implied);
        }
        let _previous = caches.calendars.insert((market, date), fetched.clone());
        Ok(fetched)
    }

    async fn rate_with_policy(&self, date: CalendarDate, fallback: FxFallback) -> Option<FxRate> {
        if let Some(found) = self.caches.lock().await.rates.get(&date) {
            return Some(*found);
        }
        let at = valuation_time(date);
        if let Ok(fetched) = self.feed.fx_at(at).await {
            let _previous = self.caches.lock().await.rates.insert(date, fetched);
            return Some(fetched);
        }
        match fallback {
            FxFallback::ExactDayOnly => None,
            FxFallback::CarryWithinWindow => {
                let mut caches = self.caches.lock().await;
                let carried = caches
                    .rates
                    .range(..date)
                    .next_back()
                    .filter(|(earlier, _rate)| {
                        earlier
                            .days_until(date)
                            .is_ok_and(|gap| *gap.as_i64() <= CARRY_DAYS)
                    })
                    .and_then(|(_earlier, rate)| {
                        let until = at.checked_add(domain::TimeSpan::DAY).ok()?;
                        rate.carried_to(TimeInterval::try_new(at, until).ok()?)
                    });
                match carried {
                    Some(_) => caches.carried_rates = caches.carried_rates.saturating_add(1),
                    None => caches.missing_rates = caches.missing_rates.saturating_add(1),
                }
                carried
            }
        }
    }

    async fn window_day_with_policy(
        &self,
        date: CalendarDate,
        fallback: FxFallback,
    ) -> Result<Option<WindowDay>, PortError> {
        let kr = self.calendar(KnownMarket::Kr, date).await?;
        let us = self.calendar(KnownMarket::Us, date).await?;
        let Ok(calendar) = SnapshotCalendar::new(&kr, &us) else {
            return Ok(None);
        };
        Ok(Some(WindowDay {
            calendar,
            fx: self.rate_with_policy(date, fallback).await,
        }))
    }

    pub async fn take_rate_gaps(&self) -> (usize, usize) {
        let mut caches = self.caches.lock().await;
        let counts = (caches.carried_rates, caches.missing_rates);
        caches.carried_rates = 0;
        caches.missing_rates = 0;
        counts
    }

    pub async fn invalidate_day(&self, date: CalendarDate, error: &PerformanceRunError) {
        let mut caches = self.caches.lock().await;
        match candle_cache_after(error) {
            CandleCache::Drop => caches
                .candles
                .retain(|(_stock, from), _candles| *from > date),
            CandleCache::Keep => {}
        }
        let _removed = caches.rates.remove(&date);
    }

    pub async fn begin_backfill_run(&self) {
        *self.backfill_run.lock().await = Some(BackfillRun::default());
    }

    pub async fn end_backfill_run(&self) {
        *self.backfill_run.lock().await = None;
    }

    async fn run_transactions(
        &self,
        account: &AccountId,
    ) -> Result<CompleteTransactionResponse, PortError> {
        let remembered = self.backfill_run.lock().await.as_ref().and_then(|run| {
            run.transactions
                .iter()
                .find(|(known, _found)| known == account)
                .map(|(_known, found)| found.clone())
        });
        if let Some(found) = remembered {
            return found;
        }
        let fetched = self.complete_transactions(account).await;
        if let Some(run) = self.backfill_run.lock().await.as_mut() {
            run.transactions.push((account.clone(), fetched.clone()));
        }
        fetched
    }

    async fn run_cash(
        &self,
        account: &AccountId,
        currency: Currency,
    ) -> Option<domain::BuyingPower> {
        let remembered = self.backfill_run.lock().await.as_ref().and_then(|run| {
            run.cash
                .iter()
                .find(|((known, known_currency), _found)| {
                    known == account && *known_currency == currency
                })
                .map(|(_key, found)| *found)
        });
        if let Some(found) = remembered {
            return found;
        }
        let fetched = self.reported_cash(account, currency).await;
        if let Some(run) = self.backfill_run.lock().await.as_mut() {
            run.cash.push(((account.clone(), currency), fetched));
        }
        fetched
    }

    async fn candles_of(
        &self,
        stock: &Stock,
        window: SettlementWindow,
    ) -> Result<Vec<Candle>, PortError> {
        let key = (stock.clone(), window.from());
        if let Some((_cached_key, found)) =
            self.caches
                .lock()
                .await
                .candles
                .iter()
                .find(|((cached_stock, cached_from), entry)| {
                    cached_stock == stock
                        && *cached_from <= window.from()
                        && entry.fetched_through >= window.to()
                })
        {
            return Ok(found.candles.clone());
        }
        let now = self.clock.now();
        let instrument = quote(stock).ok_or_else(unavailable)?;
        let fetched = self
            .feed
            .daily_candles(&instrument, candle_window(window, now)?)
            .await?;
        let fetched_through = domain::last_valuation_date(now)
            .ok()
            .unwrap_or_else(|| window.to());
        let _previous = self.caches.lock().await.candles.insert(
            key,
            CachedCandles {
                fetched_through,
                candles: fetched.clone(),
            },
        );
        Ok(fetched)
    }
}

fn record_daily_note(summary: &str) {
    crate::diagnostics_log::record(&application::DiagnosticEvent::Job(
        application::JobDiagnosis {
            job: application::DiagnosticText::new("daily_valuation_snapshot"),
            note: application::JobRunNote::Executed {
                summary: application::DiagnosticText::new(summary),
                processed: application::JobItemCount::new(0),
            },
        },
    ));
}

fn record_missing_candles(error: &PortError) {
    crate::diagnostics_log::record(&application::DiagnosticEvent::Job(
        application::JobDiagnosis {
            job: application::DiagnosticText::new("performance_candles"),
            note: application::JobRunNote::Failed(application::DiagnosticText::new(&format!(
                "instrument-skipped kind={:?}",
                error.kind()
            ))),
        },
    ));
}

impl PerformanceHistorySource for FeedHistory {
    async fn reported_cash(
        &self,
        account: &AccountId,
        currency: Currency,
    ) -> Option<domain::BuyingPower> {
        self.feed.buying_power(account, currency).await.ok()
    }

    async fn complete_transactions(
        &self,
        account: &AccountId,
    ) -> Result<CompleteTransactionResponse, PortError> {
        let limit = InspectionRangeDays::try_new(u32::MAX).map_err(|_error| unavailable())?;
        let plan = FullInspectionPlan::new(None, self.clock.now(), limit)
            .map_err(|_error| unavailable())?;
        let window = *plan.ranges().first().ok_or_else(unavailable)?;
        match self.feed.transactions(account, window).await? {
            TransactionRead::Complete(observed) => Ok(observed.normalized().clone()),
            TransactionRead::Incomplete(_partial) => Err(unavailable()),
        }
    }

    async fn window_day(&self, date: CalendarDate) -> Result<Option<WindowDay>, PortError> {
        self.window_day_with_policy(date, FxFallback::CarryWithinWindow)
            .await
    }

    async fn histories(
        &self,
        rows: &SettledRowSet,
        window: SettlementWindow,
    ) -> Result<Vec<SnapshotInstrumentHistory>, PortError> {
        let mut histories = Vec::new();
        for stock in traded_stocks(rows) {
            let id = instrument_id(&stock).ok_or_else(unavailable)?;
            let identity = LotIdentity::new(
                id,
                stock.1.clone(),
                domain::Market::from(stock.0),
                currency_of(stock.0),
            );
            let candles = match self.candles_of(&stock, window).await {
                Ok(found) => found,
                Err(error) => {
                    record_missing_candles(&error);
                    Vec::new()
                }
            };
            histories.push(
                SnapshotInstrumentHistory::new(identity, Vec::new(), candles)
                    .map_err(|_error| unavailable())?,
            );
        }
        Ok(histories)
    }
}

struct StrictDayHistory<'history>(&'history FeedHistory);

impl PerformanceHistorySource for StrictDayHistory<'_> {
    async fn reported_cash(
        &self,
        account: &AccountId,
        currency: Currency,
    ) -> Option<domain::BuyingPower> {
        self.0.reported_cash(account, currency).await
    }

    async fn complete_transactions(
        &self,
        account: &AccountId,
    ) -> Result<CompleteTransactionResponse, PortError> {
        self.0.complete_transactions(account).await
    }

    async fn window_day(&self, date: CalendarDate) -> Result<Option<WindowDay>, PortError> {
        self.0
            .window_day_with_policy(date, FxFallback::ExactDayOnly)
            .await
    }

    async fn histories(
        &self,
        rows: &SettledRowSet,
        window: SettlementWindow,
    ) -> Result<Vec<SnapshotInstrumentHistory>, PortError> {
        self.0.histories(rows, window).await
    }
}

struct BackfillDayHistory<'history>(&'history FeedHistory);

impl PerformanceHistorySource for BackfillDayHistory<'_> {
    async fn reported_cash(
        &self,
        account: &AccountId,
        currency: Currency,
    ) -> Option<domain::BuyingPower> {
        self.0.run_cash(account, currency).await
    }

    async fn complete_transactions(
        &self,
        account: &AccountId,
    ) -> Result<CompleteTransactionResponse, PortError> {
        self.0.run_transactions(account).await
    }

    async fn window_day(&self, date: CalendarDate) -> Result<Option<WindowDay>, PortError> {
        self.0
            .window_day_with_policy(date, FxFallback::ExactDayOnly)
            .await
    }

    async fn histories(
        &self,
        rows: &SettledRowSet,
        window: SettlementWindow,
    ) -> Result<Vec<SnapshotInstrumentHistory>, PortError> {
        self.0.histories(rows, window).await
    }
}

struct ValuationClock(Timestamp);

impl Clock for ValuationClock {
    fn now(&self) -> Timestamp {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DayRecord {
    Recorded,
    Deferred,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackfillOutcome {
    Recorded,
    AlreadyRecorded,
    ClosedDay,
    BeforeAccountActivity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackfillError {
    FutureOrToday(CalendarDate),
    Recompute(PerformanceRunError),
    Storage(application::SystemPortError),
    DateMismatch {
        expected: CalendarDate,
        actual: CalendarDate,
    },
}

pub const DEFERRED_RETRY_MINUTES: [u64; 2] = [60, 180];

#[derive(Debug, PartialEq, Eq)]
pub enum PeriodReading {
    Waiting,
    Calculating,
    Finished(Result<Arc<PerformanceSummary>, PerformanceRunError>),
}

type PeriodResults =
    BTreeMap<PerformanceSpan, Result<Arc<PerformanceSummary>, PerformanceRunError>>;

pub struct PerformanceBook {
    history: Arc<FeedHistory>,
    clock: Arc<dyn Clock>,
    results:
        RwLock<BTreeMap<PerformanceSpan, Result<Arc<PerformanceSummary>, PerformanceRunError>>>,
    running: Semaphore,
}

impl std::fmt::Debug for PerformanceBook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PerformanceBook")
    }
}

const fn span_code(span: PerformanceSpan) -> &'static str {
    match span {
        PerformanceSpan::OneMonth => "1m",
        PerformanceSpan::ThreeMonths => "3m",
        PerformanceSpan::SixMonths => "6m",
        PerformanceSpan::OneYear => "1y",
    }
}

fn record_outcome(
    span: PerformanceSpan,
    outcome: &Result<PerformanceSummary, PerformanceRunError>,
) {
    let detail = match outcome {
        Ok(summary) => {
            let cash = summary
                .cash
                .iter()
                .map(|(currency, anchor)| format!("{currency:?}:{anchor:?}"))
                .collect::<Vec<_>>()
                .join(",");
            match summary.skipped.first() {
                Some((_date, reason)) => format!(
                    "result=complete cash={cash} stale_fx_days={} skipped_days={} first_skip={reason:?}",
                    summary.stale_fx.len(),
                    summary.skipped.len()
                ),
                None => format!(
                    "result=complete cash={cash} stale_fx_days={} skipped_days=0",
                    summary.stale_fx.len()
                ),
            }
        }
        Err(error) => format!("result=failed reason={error:?}"),
    };
    crate::diagnostics_log::record(&application::DiagnosticEvent::Job(
        application::JobDiagnosis {
            job: application::DiagnosticText::new(&format!("performance_{}", span_code(span))),
            note: match outcome {
                Ok(_summary) => application::JobRunNote::Executed {
                    summary: application::DiagnosticText::new(&detail),
                    processed: application::JobItemCount::new(1),
                },
                Err(_error) => {
                    application::JobRunNote::Failed(application::DiagnosticText::new(&detail))
                }
            },
        },
    ));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BackfillPlan {
    Compute,
    Skip(BackfillOutcome),
}

async fn check_backfill_eligibility<Store, Portfolios>(
    store: &Store,
    portfolios: &Portfolios,
    account: &AccountId,
    date: CalendarDate,
    today: CalendarDate,
) -> Result<BackfillPlan, BackfillError>
where
    Store: SettledRowsSource + application::ValuationRepository,
    Portfolios: application::PortfolioRepository,
{
    if date >= today {
        return Err(BackfillError::FutureOrToday(date));
    }
    let Some(end_date) = shift_calendar_date(today, DayShift::Backward(1)) else {
        return Ok(BackfillPlan::Skip(BackfillOutcome::BeforeAccountActivity));
    };
    let lookback_floor =
        shift_calendar_date(end_date, DayShift::Backward(MAX_BACKFILL_LOOKBACK_DAYS))
            .unwrap_or(end_date);
    let (earliest_activity, existing) =
        account_activity_start(store, portfolios, account, lookback_floor, today)
            .await
            .map_err(BackfillError::Storage)?;
    if existing.contains(&date) {
        return Ok(BackfillPlan::Skip(BackfillOutcome::AlreadyRecorded));
    }
    let Some(earliest) = earliest_activity else {
        return Ok(BackfillPlan::Skip(BackfillOutcome::BeforeAccountActivity));
    };
    if date < earliest.max(lookback_floor) {
        return Ok(BackfillPlan::Skip(BackfillOutcome::BeforeAccountActivity));
    }
    if scheduler::valuation_day_status(date) == scheduler::MarketDayStatus::Closed {
        return Ok(BackfillPlan::Skip(BackfillOutcome::ClosedDay));
    }
    Ok(BackfillPlan::Compute)
}

impl PerformanceBook {
    #[must_use]
    pub fn new(history: Arc<FeedHistory>, clock: Arc<dyn Clock>) -> Self {
        Self {
            history,
            clock,
            results: RwLock::new(BTreeMap::new()),
            running: Semaphore::new(1),
        }
    }

    #[must_use]
    pub fn summary(&self, span: PerformanceSpan) -> Option<PerformanceSummary> {
        match self.reading(span) {
            PeriodReading::Finished(outcome) => {
                outcome.ok().map(|summary| summary.as_ref().clone())
            }
            PeriodReading::Calculating | PeriodReading::Waiting => None,
        }
    }

    #[must_use]
    pub fn reading(&self, span: PerformanceSpan) -> PeriodReading {
        let guard = match self.results.read() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        match guard.get(&span) {
            Some(outcome) => PeriodReading::Finished(outcome.clone()),
            None if self.running.available_permits() == 0 => PeriodReading::Calculating,
            None => PeriodReading::Waiting,
        }
    }

    fn store(
        &self,
        span: PerformanceSpan,
        outcome: Result<PerformanceSummary, PerformanceRunError>,
    ) {
        record_outcome(span, &outcome);
        let _previous = self.stored_results().insert(span, outcome.map(Arc::new));
    }

    fn stored_results(&self) -> std::sync::RwLockWriteGuard<'_, PeriodResults> {
        match self.results.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    pub async fn recompute_day<Rows: SettledRowsSource>(
        &self,
        rows: &Rows,
        account: &AccountId,
        date: CalendarDate,
    ) -> Result<domain::ValuationSnapshot, PerformanceRunError> {
        let strict = StrictDayHistory(self.history.as_ref());
        ComputePerformance {
            rows,
            source: &strict,
            clock: &ValuationClock(self.clock.now()),
        }
        .recompute_day(account, date)
        .await
    }

    pub async fn record_day_from_closes<Store>(
        &self,
        store: &Store,
        account: &AccountId,
        now: Timestamp,
    ) -> Result<DayRecord, String>
    where
        Store: SettledRowsSource + application::ValuationRepository,
    {
        let date = domain::last_valuation_date(now).map_err(|error| format!("{error:?}"))?;
        let snapshot = match self.recompute_day(store, account, date).await {
            Ok(found) => found,
            Err(error @ PerformanceRunError::EdgeDay(day, domain::SnapshotError::MissingPrice))
                if day == date =>
            {
                self.history.invalidate_day(date, &error).await;
                record_daily_note("deferred-until-session-close-candle");
                return Ok(DayRecord::Deferred);
            }
            Err(error) => return Err(format!("closes:{error:?}")),
        };
        let _recorded = store
            .append(account, &snapshot)
            .await
            .map_err(|error| format!("storage:{error:?}"))?;
        record_daily_note("recorded-from-session-closes");
        Ok(DayRecord::Recorded)
    }

    pub async fn backfill_day<Store, Portfolios>(
        &self,
        store: &Store,
        portfolios: &Portfolios,
        account: &AccountId,
        date: CalendarDate,
    ) -> Result<BackfillOutcome, BackfillError>
    where
        Store: SettledRowsSource + application::ValuationRepository,
        Portfolios: application::PortfolioRepository,
    {
        let today = self
            .clock
            .now()
            .date_at_offset(domain::OffsetSeconds::new(KST_OFFSET_SECONDS))
            .map_err(|error| {
                BackfillError::Recompute(PerformanceRunError::ValuationPeriod(
                    domain::SnapshotError::Time(error),
                ))
            })?;
        match check_backfill_eligibility(store, portfolios, account, date, today).await? {
            BackfillPlan::Skip(outcome) => return Ok(outcome),
            BackfillPlan::Compute => {}
        }
        let run_source = BackfillDayHistory(self.history.as_ref());
        let computed = ComputePerformance {
            rows: store,
            source: &run_source,
            clock: &ValuationClock(self.clock.now()),
        }
        .recompute_day(account, date)
        .await;
        let snapshot = match computed {
            Ok(found) => found,
            Err(PerformanceRunError::NoValuedDays) => {
                record_daily_note("backfill-closed-day");
                return Ok(BackfillOutcome::ClosedDay);
            }
            Err(error) => {
                self.history.invalidate_day(date, &error).await;
                record_daily_note(&format!("backfill-failed:{error:?}"));
                return Err(BackfillError::Recompute(error));
            }
        };
        if snapshot.settlement_date() != date {
            return Err(BackfillError::DateMismatch {
                expected: date,
                actual: snapshot.settlement_date(),
            });
        }
        let recorded = store
            .append(account, &snapshot)
            .await
            .map_err(BackfillError::Storage)?;
        match recorded {
            application::RecordOutcome::Recorded => {
                record_daily_note("backfill-recorded");
                Ok(BackfillOutcome::Recorded)
            }
            application::RecordOutcome::AlreadyRecorded => Ok(BackfillOutcome::AlreadyRecorded),
        }
    }

    pub async fn begin_backfill_run(&self) {
        self.history.begin_backfill_run().await;
    }

    pub async fn end_backfill_run(&self) {
        self.history.end_backfill_run().await;
    }

    pub async fn refresh<Rows: SettledRowsSource>(&self, rows: &Rows, account: &AccountId) {
        let Ok(_running) = self.running.try_acquire() else {
            return;
        };
        self.stored_results().clear();
        let compute = ComputePerformance {
            rows,
            source: self.history.as_ref(),
            clock: &ValuationClock(self.clock.now()),
        };
        let mut failed_spans = Vec::new();
        for span in SPANS {
            let outcome = compute
                .execute_with_recovery(account, span, &failed_spans)
                .await;
            let (summary, recovered) = match outcome {
                Ok(found) => found,
                Err(error) => {
                    self.store(span, Err(error));
                    failed_spans.push(span);
                    continue;
                }
            };
            for found in recovered {
                failed_spans.retain(|earlier| *earlier != found.span);
                self.store(found.span, Ok(found));
            }
            self.store(span, Ok(summary));
        }
        let (carried, missing) = self.history.take_rate_gaps().await;
        if carried > 0 || missing > 0 {
            crate::diagnostics_log::record(&application::DiagnosticEvent::Job(
                application::JobDiagnosis {
                    job: application::DiagnosticText::new("performance_fx"),
                    note: application::JobRunNote::Executed {
                        summary: application::DiagnosticText::new(&format!(
                            "carried-from-previous-day={carried} unavailable={missing}"
                        )),
                        processed: application::JobItemCount::new(0),
                    },
                },
            ));
        }
    }
}

#[cfg(test)]
mod tests;
