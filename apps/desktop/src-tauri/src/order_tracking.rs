use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use application::{
    BrokerRead, ClassifiedError, Clock, EventBus, EventSubscriber, OrderHistoryRow, PortError,
    ReconcileOrdersError, ReconcileSubmittedOrders, SubmissionLedger, SubscriberFailure,
    SystemPortError, TrackSubmittedOrders, TrackedOrder, TrackedOrderUpdate,
};
use approval_command::ports::{
    PreparedSubmissionRecord, SubmissionResponseRecord, SubmissionResponseStatus,
};
use domain::{
    AccountId, BrokerOrder, BrokerOrderId, ClientOrderId, DomainEvent, DomainEventKind,
    LocalSubmission, LocalSubmissionResult, Nanosecond, OrderProgress, OrderProgressChange,
    OrderTerms, ReconciliationReport, ResolvedOrderInstrument, SpanSeconds, TimeInterval, TimeSpan,
    Timestamp,
};
use tokio::sync::Mutex;

use crate::broker_link::AccountSlot;
use crate::holdings_link::{HoldingsSync, InstrumentDirectory};
use crate::ipc::error::{IpcError, IpcErrorKind};
use crate::ipc::self_check::SelfCheckBoard;
use crate::ipc::state::BoxFuture;

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) mod unknown_tests;

const LOOKBACK_DAYS: u64 = 30;
const SECONDS_PER_DAY: u64 = 86_400;

#[derive(Debug, Clone, PartialEq, Eq)]
struct JournalEntry {
    account_id: AccountId,
    submission: LocalSubmission,
}

#[derive(Debug, Default)]
pub struct OrderSubmissionJournal {
    freeze: Arc<approval_command::unknown::UnconfirmedOrderFreeze>,
    settlement: Mutex<()>,
    entries: RwLock<BTreeMap<ClientOrderId, JournalEntry>>,
}

fn apply_outcome_entry(
    map: &mut BTreeMap<ClientOrderId, JournalEntry>,
    client_order_id: &ClientOrderId,
    mapped: &LocalSubmissionResult,
) -> Option<(AccountId, BrokerOrderId)> {
    let entry = map.get_mut(client_order_id)?;
    entry.submission.result = mapped.clone();
    match mapped {
        LocalSubmissionResult::Accepted(order_id) => {
            Some((entry.account_id.clone(), order_id.clone()))
        }
        LocalSubmissionResult::Rejected | LocalSubmissionResult::Unknown => None,
    }
}

impl OrderSubmissionJournal {
    #[must_use]
    pub const fn freeze(&self) -> &Arc<approval_command::unknown::UnconfirmedOrderFreeze> {
        &self.freeze
    }
    pub async fn settlement(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.settlement.lock().await
    }

    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record_prepared(&self, record: &PreparedSubmissionRecord) {
        let entry = JournalEntry {
            account_id: record.account_id.clone(),
            submission: LocalSubmission {
                client_order_id: record.client_order_id.clone(),
                instrument: record.instrument.clone(),
                terms: record.terms,
                prepared_at: record.prepared_at,
                result: LocalSubmissionResult::Unknown,
            },
        };
        match self.entries.write() {
            Ok(mut guard) => {
                let _previous = guard.insert(record.client_order_id.clone(), entry);
            }
            Err(poisoned) => {
                let _previous = poisoned
                    .into_inner()
                    .insert(record.client_order_id.clone(), entry);
            }
        }
    }

    pub fn record_outcome(
        &self,
        record: &SubmissionResponseRecord,
    ) -> Option<(AccountId, BrokerOrderId)> {
        let mapped = match &record.status {
            SubmissionResponseStatus::Accepted { broker_order_id } => {
                LocalSubmissionResult::Accepted(broker_order_id.clone())
            }
            SubmissionResponseStatus::Rejected { .. } => LocalSubmissionResult::Rejected,
            SubmissionResponseStatus::Unknown { .. } => LocalSubmissionResult::Unknown,
        };
        let mut guard = match self.entries.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let entry = guard.get(&record.client_order_id)?;
        match &mapped {
            LocalSubmissionResult::Unknown => self.freeze.freeze(
                entry.account_id.clone(),
                entry.submission.instrument.clone(),
                record.client_order_id.clone(),
            ),
            LocalSubmissionResult::Accepted(_) | LocalSubmissionResult::Rejected => {
                self.freeze.release(&record.client_order_id);
            }
        }
        apply_outcome_entry(&mut guard, &record.client_order_id, &mapped)
    }

    #[must_use]
    pub fn pending(&self) -> Vec<(AccountId, ClientOrderId, domain::UnknownOrderFacts)> {
        let guard = match self.entries.read() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        self.freeze
            .pending()
            .into_iter()
            .filter_map(|id| {
                let entry = guard.get(&id)?;
                Some((
                    entry.account_id.clone(),
                    id,
                    domain::UnknownOrderFacts {
                        instrument: entry.submission.instrument.clone(),
                        terms: entry.submission.terms,
                        sent_at: entry.submission.prepared_at,
                    },
                ))
            })
            .collect()
    }

    #[must_use]
    pub fn outcome_of(&self, client_order_id: &ClientOrderId) -> Option<LocalSubmissionResult> {
        let read = |map: &BTreeMap<ClientOrderId, JournalEntry>| {
            map.get(client_order_id)
                .map(|entry| entry.submission.result.clone())
        };
        match self.entries.read() {
            Ok(guard) => read(&guard),
            Err(poisoned) => read(&poisoned.into_inner()),
        }
    }

    #[must_use]
    pub fn submissions_between(
        &self,
        account: &AccountId,
        window: TimeInterval,
    ) -> Vec<LocalSubmission> {
        let read = |map: &BTreeMap<ClientOrderId, JournalEntry>| {
            map.values()
                .filter(|entry| {
                    &entry.account_id == account
                        && entry.submission.prepared_at >= window.start()
                        && entry.submission.prepared_at <= window.end()
                })
                .map(|entry| entry.submission.clone())
                .collect()
        };
        match self.entries.read() {
            Ok(guard) => read(&guard),
            Err(poisoned) => read(&poisoned.into_inner()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedSubmission {
    pub client_order_id: ClientOrderId,
    pub account_id: AccountId,
    pub instrument: ResolvedOrderInstrument,
    pub terms: OrderTerms,
    pub prepared_at: Timestamp,
    pub result: LocalSubmissionResult,
}

pub trait PreparedSubmissionReader: Send + Sync {
    fn load_prepared<'a>(
        &'a self,
        account: &'a AccountId,
        window: TimeInterval,
    ) -> BoxFuture<'a, Result<Vec<PreparedSubmission>, SystemPortError>>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct EmptyPreparedReader;

impl PreparedSubmissionReader for EmptyPreparedReader {
    fn load_prepared<'a>(
        &'a self,
        _account: &'a AccountId,
        _window: TimeInterval,
    ) -> BoxFuture<'a, Result<Vec<PreparedSubmission>, SystemPortError>> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }
}

pub trait AccountSubmissionLedger: Send + Sync {
    fn submissions_for_account<'a>(
        &'a self,
        account: &'a AccountId,
        window: TimeInterval,
    ) -> BoxFuture<'a, Result<Vec<LocalSubmission>, SystemPortError>>;
}

pub struct HybridSubmissionLedger {
    stored: Arc<dyn PreparedSubmissionReader>,
    journal: Arc<OrderSubmissionJournal>,
}

impl fmt::Debug for HybridSubmissionLedger {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HybridSubmissionLedger")
    }
}

impl HybridSubmissionLedger {
    #[must_use]
    pub fn new(
        stored: Arc<dyn PreparedSubmissionReader>,
        journal: Arc<OrderSubmissionJournal>,
    ) -> Self {
        Self { stored, journal }
    }
}

fn merge_account_submissions(
    stored_rows: Vec<PreparedSubmission>,
    journal: &OrderSubmissionJournal,
    account: &AccountId,
    window: TimeInterval,
) -> Vec<LocalSubmission> {
    let mut by_id: BTreeMap<ClientOrderId, LocalSubmission> = BTreeMap::new();
    for row in stored_rows
        .into_iter()
        .filter(|item| &item.account_id == account)
    {
        let result = journal
            .outcome_of(&row.client_order_id)
            .unwrap_or(row.result);
        let _prev = by_id.insert(
            row.client_order_id.clone(),
            LocalSubmission {
                client_order_id: row.client_order_id,
                instrument: row.instrument,
                terms: row.terms,
                prepared_at: row.prepared_at,
                result,
            },
        );
    }
    for entry in journal.submissions_between(account, window) {
        let _prev = by_id.insert(entry.client_order_id.clone(), entry);
    }
    by_id.into_values().collect()
}

impl AccountSubmissionLedger for HybridSubmissionLedger {
    fn submissions_for_account<'a>(
        &'a self,
        account: &'a AccountId,
        window: TimeInterval,
    ) -> BoxFuture<'a, Result<Vec<LocalSubmission>, SystemPortError>> {
        Box::pin(async move {
            let stored_rows = self.stored.load_prepared(account, window).await?;
            Ok(merge_account_submissions(
                stored_rows,
                self.journal.as_ref(),
                account,
                window,
            ))
        })
    }
}

struct ScopedLedger<'a, L> {
    ledger: &'a L,
    account: &'a AccountId,
}

impl<L: AccountSubmissionLedger> SubmissionLedger for ScopedLedger<'_, L> {
    async fn submissions_between(
        &self,
        window: TimeInterval,
    ) -> Result<Vec<LocalSubmission>, SystemPortError> {
        self.ledger
            .submissions_for_account(self.account, window)
            .await
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObservedReconciliation {
    Checked(ReconciliationReport),
    Failed { checked_at: Timestamp },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshHealth {
    Complete,
    PartialFailure,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedOrderHistory {
    pub recorded_at: Timestamp,
    pub rows: Vec<OrderHistoryRow>,
    pub refresh: RefreshHealth,
}

#[derive(Debug, Default)]
pub struct TrackingRefreshSummary {
    pub refreshed: usize,
    pub unavailable: Vec<(BrokerOrderId, PortError)>,
    pub terminal_transitions: usize,
}

pub trait OrderTrackingBackend: Send + Sync {
    fn track_order(&self, account: AccountId, order_id: BrokerOrderId) -> BoxFuture<'_, ()>;
    fn refresh_tracked(&self) -> BoxFuture<'_, TrackingRefreshSummary>;
    fn reconcile_now(&self) -> BoxFuture<'_, Option<ObservedReconciliation>>;
    fn latest_reconciliation(&self) -> BoxFuture<'_, Option<ObservedReconciliation>>;
    fn load_order_history(&self) -> BoxFuture<'_, Result<LoadedOrderHistory, IpcError>>;
    fn shutdown(&self);
}

#[derive(Clone)]
pub struct OrderTrackingState(Arc<dyn OrderTrackingBackend>);

impl fmt::Debug for OrderTrackingState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("OrderTrackingState")
    }
}

impl OrderTrackingState {
    #[must_use]
    pub fn new(backend: Arc<dyn OrderTrackingBackend>) -> Self {
        Self(backend)
    }

    #[must_use]
    pub fn backend(&self) -> &dyn OrderTrackingBackend {
        self.0.as_ref()
    }
}

#[derive(Clone, Default)]
pub struct OrderTrackingSlot(Arc<RwLock<Option<Arc<dyn OrderTrackingBackend>>>>);

impl fmt::Debug for OrderTrackingSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("OrderTrackingSlot")
    }
}

impl OrderTrackingSlot {
    pub fn bind(&self, backend: Arc<dyn OrderTrackingBackend>) {
        match self.0.write() {
            Ok(mut guard) => *guard = Some(backend),
            Err(poisoned) => *poisoned.into_inner() = Some(backend),
        }
    }

    #[must_use]
    pub fn get(&self) -> Option<Arc<dyn OrderTrackingBackend>> {
        match self.0.read() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }
}

#[derive(Clone, Default)]
pub struct HoldingsSyncSlot(Arc<RwLock<Option<Arc<dyn HoldingsSync>>>>);

impl fmt::Debug for HoldingsSyncSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HoldingsSyncSlot")
    }
}

impl HoldingsSyncSlot {
    pub fn bind(&self, sync: Arc<dyn HoldingsSync>) {
        match self.0.write() {
            Ok(mut guard) => *guard = Some(sync),
            Err(poisoned) => *poisoned.into_inner() = Some(sync),
        }
    }
}

impl HoldingsSync for HoldingsSyncSlot {
    fn sync(&self) -> BoxFuture<'_, ()> {
        let bound = match self.0.read() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        };
        Box::pin(async move {
            if let Some(target) = bound {
                target.sync().await;
            }
        })
    }
}

#[derive(Default)]
struct TrackingInner {
    tracked: BTreeMap<(AccountId, BrokerOrderId), Option<OrderProgress>>,
    last_reconciliation: Option<ObservedReconciliation>,
}

pub trait ReconcileUnknownOrders: Send + Sync {
    fn reconcile(&self, window: TimeInterval) -> BoxFuture<'_, ()>;
}

pub struct OrderTrackingService<B, L, C> {
    unknown: Option<Arc<dyn ReconcileUnknownOrders>>,
    broker: Arc<B>,
    ledger: Arc<L>,
    clock: Arc<C>,
    events: Arc<EventBus>,
    accounts: AccountSlot,
    board: Option<SelfCheckBoard>,
    holdings_sync: Option<Arc<dyn HoldingsSync>>,
    state: Mutex<TrackingInner>,
    stopped: AtomicBool,
}

impl<B, L, C> fmt::Debug for OrderTrackingService<B, L, C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("OrderTrackingService")
    }
}

fn lookback_window(now: Timestamp) -> Option<TimeInterval> {
    let span = TimeSpan::try_new(
        SpanSeconds::new(LOOKBACK_DAYS.saturating_mul(SECONDS_PER_DAY)),
        Nanosecond::new(0),
    )
    .ok()?;
    let start = now.checked_sub(span).ok()?;
    TimeInterval::try_new(start, now).ok()
}

const fn is_terminal(progress: Option<OrderProgress>) -> bool {
    match progress {
        Some(OrderProgress::Filled | OrderProgress::Ended) => true,
        Some(OrderProgress::Unfilled | OrderProgress::PartiallyFilled) | None => false,
    }
}

const fn is_terminal_change(change: OrderProgressChange) -> bool {
    match change {
        OrderProgressChange::BecameFilled | OrderProgressChange::BecameEnded => true,
        OrderProgressChange::Unchanged | OrderProgressChange::Advanced => false,
    }
}

fn record_refresh_update(
    guard: &mut TrackingInner,
    summary: &mut TrackingRefreshSummary,
    update: TrackedOrderUpdate,
) {
    match update {
        TrackedOrderUpdate::Refreshed { row, change, .. } => {
            let order = row.order();
            let _prev = guard.tracked.insert(
                (order.account_id().clone(), order.order_id().clone()),
                Some(row.progress()),
            );
            summary.refreshed = summary.refreshed.saturating_add(1);
            if is_terminal_change(change) {
                summary.terminal_transitions = summary.terminal_transitions.saturating_add(1);
            }
        }
        TrackedOrderUpdate::Unavailable {
            order_id, error, ..
        } => {
            summary.unavailable.push((order_id, error));
        }
    }
}

fn record_history_update(
    guard: &mut TrackingInner,
    merged: &mut BTreeMap<BrokerOrderId, BrokerOrder>,
    refresh: &mut RefreshHealth,
    update: TrackedOrderUpdate,
) -> usize {
    match update {
        TrackedOrderUpdate::Refreshed { row, change, .. } => {
            let order = row.order().clone();
            let _prev = guard.tracked.insert(
                (order.account_id().clone(), order.order_id().clone()),
                Some(row.progress()),
            );
            let _replaced = merged.insert(order.order_id().clone(), order);
            usize::from(is_terminal_change(change))
        }
        TrackedOrderUpdate::Unavailable { .. } => {
            *refresh = RefreshHealth::PartialFailure;
            0
        }
    }
}

const fn combine_refresh_health(
    open: domain::OpenOrderCoverage,
    closed: domain::ClosedOrderCompleteness,
    batch: RefreshHealth,
) -> RefreshHealth {
    match (open, closed, batch) {
        (
            domain::OpenOrderCoverage::Complete,
            domain::ClosedOrderCompleteness::Complete,
            RefreshHealth::Complete,
        ) => RefreshHealth::Complete,
        (domain::OpenOrderCoverage::Incomplete, _, _)
        | (_, domain::ClosedOrderCompleteness::Incomplete(_), _)
        | (_, _, RefreshHealth::PartialFailure) => RefreshHealth::PartialFailure,
    }
}

impl<B, L, C> OrderTrackingService<B, L, C>
where
    B: BrokerRead + 'static,
    L: AccountSubmissionLedger + 'static,
    C: Clock + 'static,
{
    #[must_use]
    pub fn new(
        broker: Arc<B>,
        ledger: Arc<L>,
        clock: Arc<C>,
        events: Arc<EventBus>,
        accounts: AccountSlot,
    ) -> Self {
        Self {
            broker,
            ledger,
            unknown: None,
            clock,
            events,
            accounts,
            board: None,
            holdings_sync: None,
            state: Mutex::new(TrackingInner::default()),
            stopped: AtomicBool::new(false),
        }
    }

    #[must_use]
    pub fn with_unknown_orders(mut self, unknown: Arc<dyn ReconcileUnknownOrders>) -> Self {
        self.unknown = Some(unknown);
        self
    }

    #[must_use]
    pub fn with_board(mut self, board: SelfCheckBoard) -> Self {
        self.board = Some(board);
        self
    }

    #[must_use]
    pub fn with_holdings_sync(mut self, sync: Arc<dyn HoldingsSync>) -> Self {
        self.holdings_sync = Some(sync);
        self
    }

    async fn run_refresh(&self) -> TrackingRefreshSummary {
        let items: Vec<TrackedOrder> = {
            let guard = self.state.lock().await;
            guard
                .tracked
                .iter()
                .filter(|(_, last_seen)| !is_terminal(**last_seen))
                .map(|((account, order_id), last_seen)| TrackedOrder {
                    account: account.clone(),
                    order_id: order_id.clone(),
                    last_seen: *last_seen,
                })
                .collect()
        };
        if items.is_empty() {
            return TrackingRefreshSummary::default();
        }
        let updates = TrackSubmittedOrders::new(self.broker.as_ref(), self.events.as_ref())
            .refresh(&items)
            .await;
        let mut summary = TrackingRefreshSummary::default();
        {
            let mut guard = self.state.lock().await;
            for update in updates {
                record_refresh_update(&mut guard, &mut summary, update);
            }
        }
        if summary.terminal_transitions > 0
            && let Some(sync) = self.holdings_sync.as_ref()
        {
            sync.sync().await;
        }
        summary
    }

    async fn run_reconcile(&self) -> Option<ObservedReconciliation> {
        let now = self.clock.now();
        let window = lookback_window(now)?;
        if let Some(unknown) = &self.unknown {
            unknown.reconcile(window).await;
        }
        let account = self.accounts.current().into_iter().next()?;
        let scoped = ScopedLedger {
            ledger: self.ledger.as_ref(),
            account: &account,
        };
        let outcome =
            ReconcileSubmittedOrders::new(&scoped, self.broker.as_ref(), self.clock.as_ref())
                .execute(&account, window)
                .await;
        let observed = match outcome {
            Ok(report) => ObservedReconciliation::Checked(report),
            Err(ReconcileOrdersError::Ledger(_) | ReconcileOrdersError::Broker(_)) => {
                ObservedReconciliation::Failed { checked_at: now }
            }
        };
        if let Some(board) = self.board.as_ref() {
            board.record_order_reconciliation(&observed);
        }
        self.state.lock().await.last_reconciliation = Some(observed.clone());
        Some(observed)
    }

    async fn collect_tracked_for_account(
        &self,
        account: &AccountId,
        open_ids: &[BrokerOrderId],
    ) -> Vec<TrackedOrder> {
        let mut guard = self.state.lock().await;
        for id in open_ids {
            let _entry = guard
                .tracked
                .entry((account.clone(), id.clone()))
                .or_insert(None);
        }
        guard
            .tracked
            .iter()
            .filter(|((acc, _), last_seen)| acc == account && !is_terminal(**last_seen))
            .map(|((acc, order_id), last_seen)| TrackedOrder {
                account: acc.clone(),
                order_id: order_id.clone(),
                last_seen: *last_seen,
            })
            .collect()
    }

    async fn refresh_history_batch(
        &self,
        tracked_batch: &[TrackedOrder],
        merged: &mut BTreeMap<BrokerOrderId, BrokerOrder>,
    ) -> RefreshHealth {
        if tracked_batch.is_empty() {
            return RefreshHealth::Complete;
        }
        let updates = TrackSubmittedOrders::new(self.broker.as_ref(), self.events.as_ref())
            .refresh(tracked_batch)
            .await;
        let mut refresh = RefreshHealth::Complete;
        let mut terminal_count = 0_usize;
        {
            let mut guard = self.state.lock().await;
            for update in updates {
                let delta = record_history_update(&mut guard, merged, &mut refresh, update);
                terminal_count = terminal_count.saturating_add(delta);
            }
        }
        if terminal_count > 0
            && let Some(sync) = self.holdings_sync.as_ref()
        {
            sync.sync().await;
        }
        refresh
    }

    async fn load_history(&self) -> Result<LoadedOrderHistory, IpcError> {
        let account = self.accounts.current().into_iter().next().ok_or(IpcError {
            kind: IpcErrorKind::NoData,
        })?;
        let now = self.clock.now();
        let window = lookback_window(now).ok_or(IpcError {
            kind: IpcErrorKind::Bug,
        })?;
        let open = self
            .broker
            .open_orders(&account)
            .await
            .map_err(|error| IpcError::from(error.class()))?;
        let closed = self
            .broker
            .closed_orders(&account, window)
            .await
            .map_err(|error| IpcError::from(error.class()))?;
        let mut merged: BTreeMap<BrokerOrderId, BrokerOrder> = BTreeMap::new();
        for order in closed
            .orders()
            .orders()
            .values()
            .chain(open.orders().values())
        {
            let _prev = merged.insert(order.order_id().clone(), order.clone());
        }
        let open_ids: Vec<BrokerOrderId> = open.orders().keys().cloned().collect();
        let tracked_batch = self.collect_tracked_for_account(&account, &open_ids).await;
        let batch_refresh = self
            .refresh_history_batch(&tracked_batch, &mut merged)
            .await;
        let refresh = combine_refresh_health(
            open.coverage(),
            closed.orders().completeness(),
            batch_refresh,
        );
        let mut rows: Vec<OrderHistoryRow> = merged
            .into_values()
            .map(OrderHistoryRow::from_order)
            .collect();
        rows.sort_by(|left, right| {
            right
                .order()
                .ordered_at()
                .cmp(&left.order().ordered_at())
                .then_with(|| left.order().order_id().cmp(right.order().order_id()))
        });
        Ok(LoadedOrderHistory {
            recorded_at: now,
            rows,
            refresh,
        })
    }
}

impl<B, L, C> OrderTrackingBackend for OrderTrackingService<B, L, C>
where
    B: BrokerRead + 'static,
    L: AccountSubmissionLedger + 'static,
    C: Clock + 'static,
{
    fn track_order(&self, account: AccountId, order_id: BrokerOrderId) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            if self.stopped.load(Ordering::SeqCst) {
                return;
            }
            {
                let mut guard = self.state.lock().await;
                let _entry = guard.tracked.entry((account, order_id)).or_insert(None);
            }
            let _summary = self.run_refresh().await;
            let _reconciled = self.run_reconcile().await;
            if let Some(sync) = self.holdings_sync.as_ref() {
                sync.sync().await;
            }
        })
    }

    fn refresh_tracked(&self) -> BoxFuture<'_, TrackingRefreshSummary> {
        Box::pin(async move {
            if self.stopped.load(Ordering::SeqCst) {
                return TrackingRefreshSummary::default();
            }
            self.run_refresh().await
        })
    }

    fn reconcile_now(&self) -> BoxFuture<'_, Option<ObservedReconciliation>> {
        Box::pin(async move {
            if self.stopped.load(Ordering::SeqCst) {
                return None;
            }
            self.run_reconcile().await
        })
    }

    fn latest_reconciliation(&self) -> BoxFuture<'_, Option<ObservedReconciliation>> {
        Box::pin(async move {
            let cached = self.state.lock().await.last_reconciliation.clone();
            if let Some(ObservedReconciliation::Checked(report)) = cached {
                return Some(ObservedReconciliation::Checked(report));
            }
            if self.stopped.load(Ordering::SeqCst) {
                return cached;
            }
            self.run_reconcile().await
        })
    }

    fn load_order_history(&self) -> BoxFuture<'_, Result<LoadedOrderHistory, IpcError>> {
        Box::pin(self.load_history())
    }

    fn shutdown(&self) {
        self.stopped.store(true, Ordering::SeqCst);
    }
}

#[derive(Clone)]
pub struct OrderTrackingSubscriber {
    slot: OrderTrackingSlot,
    holdings_sync: Option<Arc<dyn HoldingsSync>>,
}

impl fmt::Debug for OrderTrackingSubscriber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OrderTrackingSubscriber")
            .field("has_holdings_sync", &self.holdings_sync.is_some())
            .finish_non_exhaustive()
    }
}

impl OrderTrackingSubscriber {
    #[must_use]
    pub fn new(slot: OrderTrackingSlot) -> Self {
        Self {
            slot,
            holdings_sync: None,
        }
    }

    #[must_use]
    pub fn with_holdings_sync(mut self, sync: Arc<dyn HoldingsSync>) -> Self {
        self.holdings_sync = Some(sync);
        self
    }
}

#[must_use]
pub fn order_tracking_event_kinds() -> BTreeSet<DomainEventKind> {
    BTreeSet::from([
        DomainEventKind::OrderSubmitted,
        DomainEventKind::OrderRejected,
        DomainEventKind::OrderOutcomeUnknown,
        DomainEventKind::OrderOutcomeResolved,
        DomainEventKind::OrderFilled,
        DomainEventKind::OrderCancelled,
        DomainEventKind::OrderModified,
        DomainEventKind::PortfolioSyncRecorded,
        DomainEventKind::AccountSelectionChanged,
    ])
}

enum TrackingReaction {
    RefreshAndSyncHoldings,
    ReconcileOnly,
    RefreshAndReconcile,
    Ignore,
}

const fn tracking_reaction(kind: DomainEventKind) -> TrackingReaction {
    match kind {
        DomainEventKind::OrderSubmitted
        | DomainEventKind::OrderFilled
        | DomainEventKind::OrderCancelled
        | DomainEventKind::OrderModified => TrackingReaction::RefreshAndSyncHoldings,
        DomainEventKind::OrderRejected
        | DomainEventKind::OrderOutcomeUnknown
        | DomainEventKind::OrderOutcomeResolved => TrackingReaction::ReconcileOnly,
        DomainEventKind::PortfolioSyncRecorded | DomainEventKind::AccountSelectionChanged => {
            TrackingReaction::RefreshAndReconcile
        }
        DomainEventKind::TransactionsSyncRecorded
        | DomainEventKind::PriceUpdated
        | DomainEventKind::PriceMoved
        | DomainEventKind::DisclosureArrived
        | DomainEventKind::NewsActivityIncreased
        | DomainEventKind::ProposalCreated
        | DomainEventKind::ProposalExpired
        | DomainEventKind::ProposalApproved
        | DomainEventKind::ProposalRejected
        | DomainEventKind::ProposalSkipped
        | DomainEventKind::BrokerConnectionChanged
        | DomainEventKind::SettingsChanged
        | DomainEventKind::PolicyChanged
        | DomainEventKind::OrderSwitchChanged
        | DomainEventKind::WatchlistChanged
        | DomainEventKind::ThesisUpdated
        | DomainEventKind::SelfCheckChanged
        | DomainEventKind::MarketSessionChanged
        | DomainEventKind::SignalRaised
        | DomainEventKind::SignalCleared
        | DomainEventKind::EstimateSubmitted
        | DomainEventKind::EstimateResolved
        | DomainEventKind::ValuationSnapshotTaken
        | DomainEventKind::CollectionFinished
        | DomainEventKind::NewsClusterGrew
        | DomainEventKind::AiBudgetChanged
        | DomainEventKind::StoredDataChanged
        | DomainEventKind::FxRateUpdated
        | DomainEventKind::DisclosureTriggerRecorded
        | DomainEventKind::SourceStatusChanged
        | DomainEventKind::AiJobFinished
        | DomainEventKind::BriefingFinished => TrackingReaction::Ignore,
    }
}

async fn run_refresh_and_sync(
    backend: Arc<dyn OrderTrackingBackend>,
    sync: Option<Arc<dyn HoldingsSync>>,
) {
    let _summary = backend.refresh_tracked().await;
    let _reconciled = backend.reconcile_now().await;
    if let Some(holdings) = sync {
        holdings.sync().await;
    }
}

impl EventSubscriber for OrderTrackingSubscriber {
    fn on_event(&self, event: &DomainEvent) -> Result<(), SubscriberFailure> {
        let Some(backend) = self.slot.get() else {
            return Ok(());
        };
        match tracking_reaction(event.kind()) {
            TrackingReaction::RefreshAndSyncHoldings => {
                let sync = self.holdings_sync.clone();
                let _task = tauri::async_runtime::spawn(run_refresh_and_sync(backend, sync));
            }
            TrackingReaction::ReconcileOnly => {
                let _task = tauri::async_runtime::spawn(async move {
                    let _reconciled = backend.reconcile_now().await;
                });
            }
            TrackingReaction::RefreshAndReconcile => {
                let _task = tauri::async_runtime::spawn(async move {
                    let _summary = backend.refresh_tracked().await;
                    let _reconciled = backend.reconcile_now().await;
                });
            }
            TrackingReaction::Ignore => {}
        }
        Ok(())
    }
}

#[must_use]
pub fn display_order_name(symbol: &domain::Symbol, directory: &InstrumentDirectory) -> String {
    directory.name(symbol).map_or_else(
        || symbol.as_str().to_owned(),
        |name| name.as_str().to_owned(),
    )
}
