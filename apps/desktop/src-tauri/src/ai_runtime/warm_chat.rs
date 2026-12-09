use crate::ai_runtime::{
    AiAvailability, AiRunObserver, AttachedStream, McpRunLink, McpRunSession, ProviderGateStanding,
    RunEntry, RunMcpHost, RunMetadataBook, RunMeter,
};
use crate::task_models::{
    ResolvedChatSettings, apply_resolved_chat_settings, resolve_chat_settings,
};
use application::{
    AiEventStream, AiPreferences, AiPreferencesRepository, AiProviderKind, AiRunId, AnalysisPrompt,
    ChatHistory, ChatModelConfig, Clock, EventSubscriber, InformationError, IsolationCheck,
    IsolationFailure, McpConnectionState, ModelSelection, PrewarmChat, ReasoningEffort, ResetTime,
    RetryDelay, RunInput, RunKind, RunPurpose, RunSpec, SubscriberFailure, SystemFailure,
    SystemPort, SystemPortError, WarmChatId, WarmChatProbe, WarmChatRequest, WarmChatRuntime,
    WarmChatSession, WarmFreshness, WriteCompleted,
};
use domain::{DomainEvent, DomainEventKind, TimeSpan, UntrustedText};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, RwLock, RwLockWriteGuard};
use tokio::sync::Mutex;

pub type WarmBoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

const POOL_STATE_ACTIVE: u8 = 0_u8;
const POOL_STATE_SHUTTING_DOWN: u8 = 1_u8;
const RERUN_IDLE: u8 = 0_u8;
const RERUN_REQUESTED: u8 = 1_u8;
const PREWARM_PROMPT_SEED: &str = "prewarm";

static WARM_SESSION_SEQ: AtomicU64 = AtomicU64::new(1_u64);
static PREWARM_RUN_SEQ: AtomicU64 = AtomicU64::new(1_u64);
static INFLIGHT_PREWARM_SEQ: AtomicU64 = AtomicU64::new(1_u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CancelState {
    Active,
    Cancelled,
}

struct CancelSlot {
    state: CancelState,
    hook: Option<Box<dyn FnOnce() + Send + Sync>>,
}

#[derive(Clone)]
pub struct WarmPrewarmCancel {
    slot: Arc<RwLock<CancelSlot>>,
}

impl Default for WarmPrewarmCancel {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for WarmPrewarmCancel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WarmPrewarmCancel")
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

impl WarmPrewarmCancel {
    #[must_use]
    pub fn new() -> Self {
        Self {
            slot: Arc::new(RwLock::new(CancelSlot {
                state: CancelState::Active,
                hook: None,
            })),
        }
    }

    fn lock_slot(&self) -> RwLockWriteGuard<'_, CancelSlot> {
        match self.slot.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        let guard = match self.slot.read() {
            Ok(locked) => locked,
            Err(poisoned) => poisoned.into_inner(),
        };
        match guard.state {
            CancelState::Cancelled => true,
            CancelState::Active => false,
        }
    }

    pub fn on_cancel<F>(&self, hook: F)
    where
        F: FnOnce() + Send + Sync + 'static,
    {
        let immediate: Option<F> = {
            let mut guard = self.lock_slot();
            match guard.state {
                CancelState::Cancelled => Some(hook),
                CancelState::Active => {
                    guard.hook = Some(Box::new(hook));
                    None
                }
            }
        };
        if let Some(callback) = immediate {
            callback();
        }
    }

    pub fn cancel(&self) {
        let hook = {
            let mut guard = self.lock_slot();
            guard.state = CancelState::Cancelled;
            guard.hook.take()
        };
        if let Some(callback) = hook {
            callback();
        }
    }
}

pub struct WarmStreamGuard {
    on_close: Option<Box<dyn FnOnce() + Send>>,
}

impl fmt::Debug for WarmStreamGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WarmStreamGuard")
            .field("armed", &self.on_close.is_some())
            .finish()
    }
}

impl WarmStreamGuard {
    fn new<F>(on_close: F) -> Self
    where
        F: FnOnce() + Send + 'static,
    {
        Self {
            on_close: Some(Box::new(on_close)),
        }
    }
}

impl Drop for WarmStreamGuard {
    fn drop(&mut self) {
        if let Some(callback) = self.on_close.take() {
            callback();
        }
    }
}

pub struct WarmTurnGuard {
    on_finish: Option<Box<dyn FnOnce() + Send>>,
}

impl fmt::Debug for WarmTurnGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WarmTurnGuard")
            .field("armed", &self.on_finish.is_some())
            .finish()
    }
}

impl WarmTurnGuard {
    fn new<F>(on_finish: F) -> Self
    where
        F: FnOnce() + Send + 'static,
    {
        Self {
            on_finish: Some(Box::new(on_finish)),
        }
    }
}

impl Drop for WarmTurnGuard {
    fn drop(&mut self) {
        if let Some(callback) = self.on_finish.take() {
            callback();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WarmLiveness {
    Alive,
    Exited,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WarmRefillMode {
    Manual,
    Auto,
}

#[derive(Debug)]
pub enum WarmPrewarmProbe<H> {
    Ready(H),
    Rejected(IsolationCheck),
}

pub trait WarmHandle: Send + Sync + 'static {
    fn provider(&self) -> AiProviderKind;
    fn max_age(&self) -> TimeSpan;
    fn liveness(&self) -> WarmBoxFuture<'_, WarmLiveness>;
    fn shutdown(self) -> WarmBoxFuture<'static, ()>;
}

pub trait WarmProviderBackend: Send + Sync + 'static {
    type Handle: WarmHandle;
    type Stream: AiEventStream;

    fn prewarm_with_mcp(
        &self,
        spec: RunSpec,
        settings: ResolvedChatSettings,
        link: McpRunLink,
        cancel: WarmPrewarmCancel,
    ) -> WarmBoxFuture<'_, Result<WarmPrewarmProbe<Self::Handle>, InformationError>>;

    fn send_on_warm(
        &self,
        handle: Self::Handle,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
    ) -> WarmBoxFuture<'_, Result<Self::Stream, InformationError>>;

    fn gate_standing(&self, _provider: AiProviderKind) -> ProviderGateStanding {
        ProviderGateStanding::Allowed
    }
}

pub trait WarmChatLifecycle: Send + Sync + 'static {
    fn schedule_prewarm(&self);
    fn on_settings_changed(&self);
    fn shutdown(&self) -> WarmBoxFuture<'_, ()>;
}

#[derive(Clone, Default)]
pub struct WarmChatSlot(Arc<OnceLock<Arc<dyn WarmChatLifecycle>>>);

impl fmt::Debug for WarmChatSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WarmChatSlot")
            .field("bound", &self.0.get().is_some())
            .finish()
    }
}

impl WarmChatSlot {
    pub fn bind(&self, lifecycle: Arc<dyn WarmChatLifecycle>) {
        let _bound = self.0.set(lifecycle);
    }

    pub fn schedule_prewarm(&self) {
        if let Some(lifecycle) = self.0.get() {
            lifecycle.schedule_prewarm();
        }
    }

    pub fn on_settings_changed(&self) {
        if let Some(lifecycle) = self.0.get() {
            lifecycle.on_settings_changed();
        }
    }

    pub async fn shutdown(&self) {
        if let Some(lifecycle) = self.0.get() {
            lifecycle.shutdown().await;
        }
    }
}

#[must_use]
pub fn warm_chat_event_kinds() -> BTreeSet<DomainEventKind> {
    BTreeSet::from([DomainEventKind::SettingsChanged])
}

#[derive(Debug, Clone)]
pub struct WarmChatSettingsSubscriber(pub WarmChatSlot);

impl EventSubscriber for WarmChatSettingsSubscriber {
    fn on_event(&self, event: &DomainEvent) -> Result<(), SubscriberFailure> {
        match event {
            DomainEvent::SettingsChanged => {
                self.0.on_settings_changed();
                Ok(())
            }
            DomainEvent::PortfolioSyncRecorded(_)
            | DomainEvent::TransactionsSyncRecorded(_)
            | DomainEvent::PriceUpdated(_)
            | DomainEvent::PriceMoved(_)
            | DomainEvent::DisclosureArrived(_)
            | DomainEvent::NewsActivityIncreased(_)
            | DomainEvent::ProposalCreated(_)
            | DomainEvent::ProposalExpired(_)
            | DomainEvent::ProposalApproved(_)
            | DomainEvent::ProposalRejected(_)
            | DomainEvent::ProposalSkipped(_)
            | DomainEvent::OrderSubmitted(_)
            | DomainEvent::OrderOutcomeUnknown(_)
            | DomainEvent::BrokerConnectionChanged
            | DomainEvent::PolicyChanged
            | DomainEvent::OrderSwitchChanged
            | DomainEvent::WatchlistChanged
            | DomainEvent::ThesisUpdated(_)
            | DomainEvent::SelfCheckChanged
            | DomainEvent::MarketSessionChanged(_)
            | DomainEvent::SignalRaised(_)
            | DomainEvent::SignalCleared(_)
            | DomainEvent::EstimateSubmitted(_)
            | DomainEvent::EstimateResolved(_)
            | DomainEvent::ValuationSnapshotTaken(_)
            | DomainEvent::OrderRejected(_)
            | DomainEvent::OrderOutcomeResolved(_)
            | DomainEvent::OrderFilled(_)
            | DomainEvent::OrderCancelled(_)
            | DomainEvent::OrderModified(_)
            | DomainEvent::CollectionFinished(_)
            | DomainEvent::NewsClusterGrew(_)
            | DomainEvent::AiBudgetChanged
            | DomainEvent::AccountSelectionChanged
            | DomainEvent::StoredDataChanged
            | DomainEvent::FxRateUpdated(_)
            | DomainEvent::DisclosureTriggerRecorded(_)
            | DomainEvent::SourceStatusChanged(_)
            | DomainEvent::AiJobFinished(_)
            | DomainEvent::BriefingFinished(_) => Ok(()),
        }
    }
}

struct HeldWarm<Handle, Session> {
    handle: Handle,
    mcp_session: Arc<Session>,
    settings: ResolvedChatSettings,
    generation: u64,
}

impl<Handle: WarmHandle, Session: McpRunSession> HeldWarm<Handle, Session> {
    async fn shutdown(self) {
        self.mcp_session.revoke();
        self.handle.shutdown().await;
        let _closed_mcp = self.mcp_session;
    }
}

struct InflightPrewarm<Session> {
    cancel: WarmPrewarmCancel,
    mcp_session: Arc<Session>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InflightGuardMode {
    Armed,
    Disarmed,
}

struct InflightPrewarmGuard<B: WarmProviderBackend, H: RunMcpHost, R, C> {
    pool: WarmChatPool<B, H, R, C>,
    id: u64,
    mode: InflightGuardMode,
}

impl<B: WarmProviderBackend, H: RunMcpHost, R, C> InflightPrewarmGuard<B, H, R, C> {
    fn disarm(mut self) {
        self.mode = InflightGuardMode::Disarmed;
        let _removed = self.pool.remove_inflight(self.id);
    }
}

impl<B: WarmProviderBackend, H: RunMcpHost, R, C> Drop for InflightPrewarmGuard<B, H, R, C> {
    fn drop(&mut self) {
        match self.mode {
            InflightGuardMode::Armed => {
                if let Some(entry) = self.pool.remove_inflight(self.id) {
                    entry.mcp_session.revoke();
                    entry.cancel.cancel();
                }
            }
            InflightGuardMode::Disarmed => {}
        }
    }
}

struct ReadySlot<Handle, Session> {
    session: WarmChatSession,
    held: HeldWarm<Handle, Session>,
}

struct PoolSlots<Handle, Session> {
    ready: Option<ReadySlot<Handle, Session>>,
    staged: BTreeMap<WarmChatId, HeldWarm<Handle, Session>>,
    taken: BTreeMap<WarmChatId, HeldWarm<Handle, Session>>,
}

impl<Handle, Session> Default for PoolSlots<Handle, Session> {
    fn default() -> Self {
        Self {
            ready: None,
            staged: BTreeMap::new(),
            taken: BTreeMap::new(),
        }
    }
}

struct WarmChatPoolInner<B: WarmProviderBackend, H: RunMcpHost, R, C> {
    backend: Arc<B>,
    host: Arc<H>,
    preferences: Arc<R>,
    clock: Arc<C>,
    runs: RunMetadataBook,
    observer: Option<Arc<dyn AiRunObserver>>,
    refill_mode: WarmRefillMode,
    pool_state: AtomicU8,
    generation: AtomicU64,
    refill_rerun: AtomicU8,
    active_warm_streams: AtomicUsize,
    active_chat_turns: AtomicUsize,
    refill_lock: Mutex<()>,
    inflight: RwLock<BTreeMap<u64, InflightPrewarm<H::Session>>>,
    slots: Mutex<PoolSlots<B::Handle, H::Session>>,
}

pub struct WarmChatPoolBuilder<B: WarmProviderBackend, H: RunMcpHost, R, C> {
    backend: Arc<B>,
    host: Arc<H>,
    preferences: Arc<R>,
    clock: Arc<C>,
    runs: RunMetadataBook,
    observer: Option<Arc<dyn AiRunObserver>>,
    refill_mode: WarmRefillMode,
}

impl<B: WarmProviderBackend, H: RunMcpHost, R, C> fmt::Debug for WarmChatPoolBuilder<B, H, R, C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WarmChatPoolBuilder")
            .field("refill_mode", &self.refill_mode)
            .field("has_observer", &self.observer.is_some())
            .finish_non_exhaustive()
    }
}

impl<B, H, R, C> WarmChatPoolBuilder<B, H, R, C>
where
    B: WarmProviderBackend,
    H: RunMcpHost + 'static,
    R: AiPreferencesRepository + Send + Sync + 'static,
    C: Clock + 'static,
{
    #[must_use]
    pub fn with_runs(mut self, runs: RunMetadataBook) -> Self {
        self.runs = runs;
        self
    }

    #[must_use]
    pub fn with_observer(mut self, observer: Arc<dyn AiRunObserver>) -> Self {
        self.observer = Some(observer);
        self
    }

    #[must_use]
    pub const fn with_refill_mode(mut self, refill_mode: WarmRefillMode) -> Self {
        self.refill_mode = refill_mode;
        self
    }

    #[must_use]
    pub fn build(self) -> WarmChatPool<B, H, R, C> {
        WarmChatPool {
            inner: Arc::new(WarmChatPoolInner {
                backend: self.backend,
                host: self.host,
                preferences: self.preferences,
                clock: self.clock,
                runs: self.runs,
                observer: self.observer,
                refill_mode: self.refill_mode,
                pool_state: AtomicU8::new(POOL_STATE_ACTIVE),
                generation: AtomicU64::new(1_u64),
                refill_rerun: AtomicU8::new(RERUN_IDLE),
                active_warm_streams: AtomicUsize::new(0_usize),
                active_chat_turns: AtomicUsize::new(0_usize),
                refill_lock: Mutex::new(()),
                inflight: RwLock::new(BTreeMap::new()),
                slots: Mutex::new(PoolSlots::default()),
            }),
        }
    }
}

pub struct WarmChatPool<B: WarmProviderBackend, H: RunMcpHost, R, C> {
    inner: Arc<WarmChatPoolInner<B, H, R, C>>,
}

impl<B: WarmProviderBackend, H: RunMcpHost, R, C> WarmChatPool<B, H, R, C> {
    fn lock_inflight(&self) -> RwLockWriteGuard<'_, BTreeMap<u64, InflightPrewarm<H::Session>>> {
        match self.inner.inflight.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn remove_inflight(&self, id: u64) -> Option<InflightPrewarm<H::Session>> {
        self.lock_inflight().remove(&id)
    }

    fn cancel_all_inflight(&self) {
        let entries = {
            let mut guard = self.lock_inflight();
            pop_all_values(&mut guard)
        };
        for entry in entries {
            entry.mcp_session.revoke();
            entry.cancel.cancel();
        }
    }
}

impl<B: WarmProviderBackend, H: RunMcpHost, R, C> Clone for WarmChatPool<B, H, R, C> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<B: WarmProviderBackend, H: RunMcpHost, R, C> fmt::Debug for WarmChatPool<B, H, R, C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WarmChatPool")
            .field("refill_mode", &self.inner.refill_mode)
            .field("generation", &self.inner.generation.load(Ordering::Acquire))
            .finish_non_exhaustive()
    }
}

const fn unavailable() -> InformationError {
    InformationError::Unavailable(ResetTime::NotProvided)
}

const fn storage_unavailable() -> SystemPortError {
    SystemPortError::new(
        SystemPort::Repository,
        SystemFailure::Unavailable(RetryDelay::Unknown),
    )
}

const fn mcp_state_for(check: IsolationCheck) -> McpConnectionState {
    match check {
        IsolationCheck::Rejected(IsolationFailure::McpServers) => McpConnectionState::Disconnected,
        IsolationCheck::Passed
        | IsolationCheck::Rejected(
            IsolationFailure::Tools
            | IsolationFailure::Plugins
            | IsolationFailure::Skills
            | IsolationFailure::SlashCommands
            | IsolationFailure::PermissionMode
            | IsolationFailure::ApiKeySource
            | IsolationFailure::CliVersion
            | IsolationFailure::LoginRequired
            | IsolationFailure::NotInstalled,
        ) => McpConnectionState::Connected,
    }
}

fn build_prewarm_spec(
    run_id: &AiRunId,
    settings: &ResolvedChatSettings,
) -> Result<RunSpec, InformationError> {
    let prompt = AnalysisPrompt::try_new(PREWARM_PROMPT_SEED).map_err(|_err| unavailable())?;
    Ok(RunSpec::new(
        run_id.clone(),
        RunInput::Analysis(prompt),
        settings.model.clone(),
        settings.effort,
        RunPurpose::Chat,
    ))
}

fn pop_all_values<K: Ord, V>(map: &mut BTreeMap<K, V>) -> Vec<V> {
    let mut values = Vec::with_capacity(map.len());
    while let Some((_key, value)) = map.pop_first() {
        values.push(value);
    }
    values
}

fn next_warm_id() -> Result<WarmChatId, InformationError> {
    let seq = WARM_SESSION_SEQ.fetch_add(1_u64, Ordering::Relaxed);
    WarmChatId::try_new(&format!("warm-chat-{seq}")).map_err(|_error| unavailable())
}

fn next_prewarm_run_id() -> Result<AiRunId, InformationError> {
    let seq = PREWARM_RUN_SEQ.fetch_add(1_u64, Ordering::Relaxed);
    AiRunId::try_new(&format!("warm-prewarm-{seq}")).map_err(|_error| unavailable())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RefillLockOutcome {
    Acquired,
    Busy,
}

enum StoreReadyOutcome<Handle, Session> {
    Stale(HeldWarm<Handle, Session>),
    Stored(Option<ReadySlot<Handle, Session>>),
}

impl<B, H, R, C> WarmChatPool<B, H, R, C>
where
    B: WarmProviderBackend,
    H: RunMcpHost + 'static,
    R: AiPreferencesRepository + Send + Sync + 'static,
    C: Clock + 'static,
{
    #[must_use]
    pub fn builder(
        backend: Arc<B>,
        host: Arc<H>,
        preferences: Arc<R>,
        clock: Arc<C>,
    ) -> WarmChatPoolBuilder<B, H, R, C> {
        WarmChatPoolBuilder {
            backend,
            host,
            preferences,
            clock,
            runs: RunMetadataBook::new(),
            observer: None,
            refill_mode: WarmRefillMode::Manual,
        }
    }

    #[must_use]
    pub fn new(backend: Arc<B>, host: Arc<H>, preferences: Arc<R>, clock: Arc<C>) -> Self {
        Self::builder(backend, host, preferences, clock).build()
    }

    fn is_shutting_down(&self) -> bool {
        self.inner.pool_state.load(Ordering::Acquire) == POOL_STATE_SHUTTING_DOWN
    }

    fn current_generation(&self) -> u64 {
        self.inner.generation.load(Ordering::Acquire)
    }

    fn has_active_chat(&self) -> bool {
        self.inner.active_warm_streams.load(Ordering::Acquire) > 0_usize
            || self.inner.active_chat_turns.load(Ordering::Acquire) > 0_usize
    }

    async fn resolve_settings(
        &self,
        requested_model: &ModelSelection,
        requested_effort: ReasoningEffort,
    ) -> Result<ResolvedChatSettings, InformationError> {
        let stored = match self.inner.preferences.load_ai_preferences().await {
            Ok(Some(preferences)) => preferences,
            Ok(None) => AiPreferences::initial(),
            Err(_error) => return Err(unavailable()),
        };
        Ok(resolve_chat_settings(
            &stored,
            requested_model,
            requested_effort,
        ))
    }

    fn start_meter(&self, spec: &RunSpec, provider: AiProviderKind) -> Option<RunMeter> {
        let observer = self.inner.observer.as_ref()?;
        let shared_clock: Arc<dyn Clock> = Arc::<C>::clone(&self.inner.clock);
        RunMeter::start(spec, &shared_clock, observer).map(|meter| meter.with_provider(provider))
    }

    fn notify_isolation(&self, provider: AiProviderKind, check: IsolationCheck) {
        if let Some(observer) = self.inner.observer.as_ref() {
            observer.on_isolation(provider, check);
        }
    }

    fn maybe_schedule_refill(&self) {
        if self.has_active_chat() {
            return;
        }
        match self.inner.refill_mode {
            WarmRefillMode::Auto => self.schedule_prewarm_now(),
            WarmRefillMode::Manual => {}
        }
    }

    fn schedule_prewarm_now(&self) {
        if self.is_shutting_down() || self.has_active_chat() {
            return;
        }
        self.inner
            .refill_rerun
            .store(RERUN_REQUESTED, Ordering::SeqCst);
        let pool = self.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let _task = handle.spawn(async move {
                pool.run_refill_loop().await;
            });
        }
    }

    async fn has_matching_fresh_ready(&self) -> bool {
        let Ok(current_settings) = self
            .resolve_settings(&ModelSelection::Default, ReasoningEffort::Default)
            .await
        else {
            return false;
        };
        let now = self.inner.clock.now();
        let current_gen = self.current_generation();
        let guard = self.inner.slots.lock().await;
        let Some(slot) = guard.ready.as_ref() else {
            return false;
        };
        let fresh = match slot.session.freshness(now, slot.held.handle.max_age()) {
            WarmFreshness::Fresh => true,
            WarmFreshness::Stale => false,
        };
        slot.held.generation == current_gen && slot.held.settings == current_settings && fresh
    }

    async fn run_refill_loop(&self) {
        loop {
            match self.try_drain_refill_once().await {
                RefillLockOutcome::Busy => return,
                RefillLockOutcome::Acquired => {}
            }
            if self.is_shutting_down()
                || self.has_active_chat()
                || self.inner.refill_rerun.load(Ordering::SeqCst) == RERUN_IDLE
            {
                return;
            }
        }
    }

    async fn try_drain_refill_once(&self) -> RefillLockOutcome {
        let Ok(_lock) = self.inner.refill_lock.try_lock() else {
            return RefillLockOutcome::Busy;
        };
        self.drain_refill_under_lock().await;
        RefillLockOutcome::Acquired
    }

    async fn drain_refill_under_lock(&self) {
        loop {
            self.inner.refill_rerun.store(RERUN_IDLE, Ordering::SeqCst);
            if self.is_shutting_down() || self.has_active_chat() {
                break;
            }
            if self.has_matching_fresh_ready().await {
                break;
            }
            if self.is_shutting_down() || self.has_active_chat() {
                break;
            }
            let Ok(run_id) = next_prewarm_run_id() else {
                break;
            };
            let request = WarmChatRequest::new(
                run_id,
                ChatModelConfig {
                    model: ModelSelection::Default,
                    effort: ReasoningEffort::Default,
                },
            );
            let _outcome = PrewarmChat::new(self, self.inner.clock.as_ref())
                .execute(request)
                .await;
            if self.inner.refill_rerun.load(Ordering::SeqCst) == RERUN_IDLE {
                break;
            }
        }
    }

    pub async fn invalidate_for_settings_change(&self) {
        if self.is_shutting_down() {
            return;
        }
        let resolved = self
            .resolve_settings(&ModelSelection::Default, ReasoningEffort::Default)
            .await;
        let to_shutdown = {
            let mut guard = self.inner.slots.lock().await;
            let ready_matches = match &resolved {
                Ok(current_settings) => guard
                    .ready
                    .as_ref()
                    .is_some_and(|slot| slot.held.settings == *current_settings),
                Err(_) => false,
            };
            let has_inflight = !self.lock_inflight().is_empty();
            if ready_matches && guard.staged.is_empty() && !has_inflight {
                return;
            }
            self.inner.generation.fetch_add(1_u64, Ordering::SeqCst);
            let mut discarded = Vec::new();
            if let Some(slot) = guard.ready.take() {
                discarded.push(slot.held);
            }
            discarded.extend(pop_all_values(&mut guard.staged));
            discarded
        };
        self.cancel_all_inflight();
        for held in to_shutdown {
            held.shutdown().await;
        }
        if resolved.is_ok() {
            self.maybe_schedule_refill();
        }
    }

    fn drain_locked(
        guard: &mut PoolSlots<B::Handle, H::Session>,
    ) -> Vec<HeldWarm<B::Handle, H::Session>> {
        let mut drained = Vec::new();
        if let Some(slot) = guard.ready.take() {
            drained.push(slot.held);
        }
        drained.extend(pop_all_values(&mut guard.staged));
        drained.extend(pop_all_values(&mut guard.taken));
        drained
    }

    pub async fn shutdown_pool(&self) {
        let to_shutdown = {
            let mut guard = self.inner.slots.lock().await;
            self.inner
                .pool_state
                .store(POOL_STATE_SHUTTING_DOWN, Ordering::SeqCst);
            self.inner.generation.fetch_add(1_u64, Ordering::SeqCst);
            Self::drain_locked(&mut guard)
        };
        self.cancel_all_inflight();
        for held in to_shutdown {
            held.shutdown().await;
        }
        let _settled = self.inner.refill_lock.lock().await;
        self.drain_all_slots().await;
    }

    async fn drain_all_slots(&self) {
        let to_shutdown = {
            let mut guard = self.inner.slots.lock().await;
            Self::drain_locked(&mut guard)
        };
        for held in to_shutdown {
            held.shutdown().await;
        }
    }

    pub async fn has_ready_session(&self) -> bool {
        self.inner.slots.lock().await.ready.is_some()
    }

    fn register_inflight(
        &self,
        generation: u64,
        cancel: &WarmPrewarmCancel,
        mcp_session: &Arc<H::Session>,
    ) -> Result<InflightPrewarmGuard<B, H, R, C>, InformationError> {
        let inflight_id = INFLIGHT_PREWARM_SEQ.fetch_add(1_u64, Ordering::Relaxed);
        let mut inflight = self.lock_inflight();
        if self.is_shutting_down()
            || self.has_active_chat()
            || self.current_generation() != generation
        {
            mcp_session.revoke();
            return Err(unavailable());
        }
        let _prev = inflight.insert(
            inflight_id,
            InflightPrewarm {
                cancel: cancel.clone(),
                mcp_session: Arc::clone(mcp_session),
            },
        );
        Ok(InflightPrewarmGuard {
            pool: self.clone(),
            id: inflight_id,
            mode: InflightGuardMode::Armed,
        })
    }

    async fn take_valid_held_for_send(
        &self,
        session: &WarmChatSession,
        spec: &RunSpec,
    ) -> Result<HeldWarm<B::Handle, H::Session>, InformationError> {
        let taken_held = {
            let mut guard = self.inner.slots.lock().await;
            guard.taken.remove(session.id())
        };
        let Some(held) = taken_held else {
            return Err(unavailable());
        };
        let Ok(current_settings) = self.resolve_settings(spec.model(), spec.effort()).await else {
            held.shutdown().await;
            return Err(unavailable());
        };
        let now = self.inner.clock.now();
        let fresh = match session.freshness(now, held.handle.max_age()) {
            WarmFreshness::Fresh => true,
            WarmFreshness::Stale => false,
        };
        let alive = match held.handle.liveness().await {
            WarmLiveness::Alive => true,
            WarmLiveness::Exited => false,
        };
        let valid = !self.is_shutting_down()
            && held.generation == self.current_generation()
            && current_settings == held.settings
            && fresh
            && alive;
        if !valid {
            held.shutdown().await;
            return Err(unavailable());
        }
        if held.mcp_session.bind_active_run_id(spec.id()).is_err() {
            held.shutdown().await;
            return Err(unavailable());
        }
        Ok(held)
    }

    async fn resolve_prewarm_settings(
        &self,
        request: &WarmChatRequest,
    ) -> Result<(u64, ResolvedChatSettings), InformationError> {
        if self.is_shutting_down() || self.has_active_chat() {
            return Err(unavailable());
        }
        let generation = self.current_generation();
        let settings = self
            .resolve_settings(request.model(), request.effort())
            .await?;
        if self.is_shutting_down()
            || self.has_active_chat()
            || self.current_generation() != generation
        {
            return Err(unavailable());
        }
        match settings.provider {
            AiProviderKind::Antigravity => Err(unavailable()),
            AiProviderKind::Claude | AiProviderKind::Codex => Ok((generation, settings)),
        }
    }

    async fn stage_ready_handle(
        &self,
        id: WarmChatId,
        held: HeldWarm<B::Handle, H::Session>,
        requested_config: ChatModelConfig,
    ) -> Result<WarmChatProbe, InformationError> {
        let provider = held.settings.provider;
        let staged_outcome = {
            let mut guard = self.inner.slots.lock().await;
            if self.is_shutting_down()
                || self.has_active_chat()
                || self.current_generation() != held.generation
                || self.inner.backend.gate_standing(provider) == ProviderGateStanding::Blocked
            {
                Err(held)
            } else {
                let old = pop_all_values(&mut guard.staged);
                let _prev = guard.staged.insert(id.clone(), held);
                Ok(old)
            }
        };
        match staged_outcome {
            Ok(stale_staged) => {
                if self.inner.backend.gate_standing(provider) != ProviderGateStanding::Blocked {
                    self.notify_isolation(provider, IsolationCheck::Passed);
                }
                for old in stale_staged {
                    old.shutdown().await;
                }
                Ok(WarmChatProbe::new(
                    id,
                    RunKind::Analysis,
                    IsolationCheck::Passed,
                    McpConnectionState::Connected,
                    requested_config,
                ))
            }
            Err(rejected) => {
                rejected.shutdown().await;
                Err(unavailable())
            }
        }
    }
}

impl<B, H, R, C> WarmChatLifecycle for WarmChatPool<B, H, R, C>
where
    B: WarmProviderBackend,
    H: RunMcpHost + 'static,
    R: AiPreferencesRepository + Send + Sync + 'static,
    C: Clock + 'static,
{
    fn schedule_prewarm(&self) {
        self.schedule_prewarm_now();
    }

    fn on_settings_changed(&self) {
        if self.is_shutting_down() {
            return;
        }
        let pool = self.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let _task = handle.spawn(async move {
                pool.invalidate_for_settings_change().await;
            });
        }
    }

    fn shutdown(&self) -> WarmBoxFuture<'_, ()> {
        Box::pin(async move {
            self.shutdown_pool().await;
        })
    }
}

impl<B, H, R, C> WarmChatRuntime for WarmChatPool<B, H, R, C>
where
    B: WarmProviderBackend,
    H: RunMcpHost + 'static,
    R: AiPreferencesRepository + Send + Sync + 'static,
    C: Clock + 'static,
{
    type Stream = AttachedStream<B::Stream, (Arc<H::Session>, RunEntry, WarmStreamGuard)>;
    type TurnGuard = WarmTurnGuard;

    async fn prewarm(&self, request: WarmChatRequest) -> Result<WarmChatProbe, InformationError> {
        let (generation, settings) = self.resolve_prewarm_settings(&request).await?;
        let mcp_session = Arc::new(self.inner.host.open(request.run_id())?);
        let link = mcp_session.link()?;
        let spec = build_prewarm_spec(request.run_id(), &settings)?;
        let cancel = WarmPrewarmCancel::new();
        let inflight_guard = self.register_inflight(generation, &cancel, &mcp_session)?;
        let probe_result = self
            .inner
            .backend
            .prewarm_with_mcp(spec, settings.clone(), link, cancel)
            .await;
        inflight_guard.disarm();
        let probe = match probe_result {
            Ok(outcome) => outcome,
            Err(error) => {
                mcp_session.revoke();
                let _closed_mcp = mcp_session;
                return Err(error);
            }
        };
        let requested_config = ChatModelConfig {
            model: request.model().clone(),
            effort: request.effort(),
        };
        let id = next_warm_id()?;
        match probe {
            WarmPrewarmProbe::Rejected(check) => {
                mcp_session.revoke();
                let _closed_mcp = mcp_session;
                self.notify_isolation(settings.provider, check);
                Ok(WarmChatProbe::new(
                    id,
                    RunKind::Analysis,
                    check,
                    mcp_state_for(check),
                    requested_config,
                ))
            }
            WarmPrewarmProbe::Ready(handle) => {
                let held = HeldWarm {
                    handle,
                    mcp_session,
                    settings,
                    generation,
                };
                self.stage_ready_handle(id, held, requested_config).await
            }
        }
    }

    async fn store_ready(
        &self,
        session: WarmChatSession,
    ) -> Result<WriteCompleted, SystemPortError> {
        let outcome = {
            let mut guard = self.inner.slots.lock().await;
            let Some(held) = guard.staged.remove(session.id()) else {
                return Err(storage_unavailable());
            };
            if self.is_shutting_down()
                || self.has_active_chat()
                || held.generation != self.current_generation()
            {
                StoreReadyOutcome::Stale(held)
            } else {
                let replaced = guard.ready.replace(ReadySlot { session, held });
                StoreReadyOutcome::Stored(replaced)
            }
        };
        match outcome {
            StoreReadyOutcome::Stale(held) => {
                held.shutdown().await;
                Err(storage_unavailable())
            }
            StoreReadyOutcome::Stored(replaced) => {
                if let Some(old) = replaced {
                    old.held.shutdown().await;
                }
                Ok(WriteCompleted)
            }
        }
    }

    async fn take_ready(&self) -> Result<Option<WarmChatSession>, SystemPortError> {
        let taken_ready = {
            let mut guard = self.inner.slots.lock().await;
            guard.ready.take()
        };
        let Some(slot) = taken_ready else {
            return Ok(None);
        };
        if self.is_shutting_down() || slot.held.generation != self.current_generation() {
            slot.held.shutdown().await;
            return Ok(None);
        }
        let now = self.inner.clock.now();
        match slot.session.freshness(now, slot.held.handle.max_age()) {
            WarmFreshness::Fresh => {}
            WarmFreshness::Stale => {
                slot.held.shutdown().await;
                return Ok(None);
            }
        }
        let Ok(current_settings) = self
            .resolve_settings(slot.session.model(), slot.session.effort())
            .await
        else {
            slot.held.shutdown().await;
            return Ok(None);
        };
        if current_settings != slot.held.settings {
            slot.held.shutdown().await;
            return Ok(None);
        }
        match slot.held.handle.liveness().await {
            WarmLiveness::Alive => {}
            WarmLiveness::Exited => {
                slot.held.shutdown().await;
                return Ok(None);
            }
        }
        let inserted = {
            let mut guard = self.inner.slots.lock().await;
            if self.is_shutting_down() || slot.held.generation != self.current_generation() {
                Err(slot.held)
            } else {
                let _prev = guard.taken.insert(slot.session.id().clone(), slot.held);
                Ok(slot.session)
            }
        };
        match inserted {
            Ok(session) => Ok(Some(session)),
            Err(stale) => {
                stale.shutdown().await;
                Ok(None)
            }
        }
    }

    async fn send_on_warm(
        &self,
        session: WarmChatSession,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
    ) -> Result<Self::Stream, InformationError> {
        let held = self.take_valid_held_for_send(&session, &spec).await?;
        let provider = held.settings.provider;
        let resolved_spec = apply_resolved_chat_settings(&held.settings, &spec);
        let entry = self.inner.runs.record(&resolved_spec);
        let meter = self.start_meter(&resolved_spec, provider);
        let HeldWarm {
            handle,
            mcp_session,
            ..
        } = held;
        match self
            .inner
            .backend
            .send_on_warm(handle, resolved_spec, history, message)
            .await
        {
            Ok(stream) => {
                self.inner
                    .active_warm_streams
                    .fetch_add(1_usize, Ordering::SeqCst);
                let pool_for_refill = self.clone();
                let stream_guard = WarmStreamGuard::new(move || {
                    let _prev = pool_for_refill
                        .inner
                        .active_warm_streams
                        .fetch_sub(1_usize, Ordering::SeqCst);
                    pool_for_refill.maybe_schedule_refill();
                });
                Ok(AttachedStream::new(
                    stream,
                    Some((mcp_session, entry, stream_guard)),
                    meter,
                ))
            }
            Err(error) => {
                if let (InformationError::Unavailable(ResetTime::Known(at)), Some(observer)) =
                    (&error, self.inner.observer.as_ref())
                {
                    observer.on_rate_limited(ResetTime::Known(*at)).await;
                }
                mcp_session.revoke();
                {
                    let _closed_mcp = mcp_session;
                    let _closed_entry = entry;
                }
                Err(error)
            }
        }
    }

    async fn discard(&self, id: &WarmChatId) -> Result<(), InformationError> {
        let found = {
            let mut guard = self.inner.slots.lock().await;
            if let Some(held) = guard.staged.remove(id) {
                Some(held)
            } else if let Some(held) = guard.taken.remove(id) {
                Some(held)
            } else if guard
                .ready
                .as_ref()
                .is_some_and(|slot| slot.session.id() == id)
            {
                guard.ready.take().map(|slot| slot.held)
            } else {
                None
            }
        };
        if let Some(held) = found {
            held.shutdown().await;
        }
        Ok(())
    }

    fn begin_turn(&self) -> Self::TurnGuard {
        self.inner
            .active_chat_turns
            .fetch_add(1_usize, Ordering::SeqCst);
        self.cancel_all_inflight();
        let pool = self.clone();
        WarmTurnGuard::new(move || {
            let _prev = pool
                .inner
                .active_chat_turns
                .fetch_sub(1_usize, Ordering::SeqCst);
            pool.maybe_schedule_refill();
        })
    }
}

impl<W: WarmChatRuntime> WarmChatRuntime for AiAvailability<W> {
    type Stream = W::Stream;
    type TurnGuard = Option<W::TurnGuard>;

    async fn prewarm(&self, request: WarmChatRequest) -> Result<WarmChatProbe, InformationError> {
        match self {
            Self::Ready(inner) => inner.prewarm(request).await,
            Self::Missing => Err(unavailable()),
        }
    }

    async fn store_ready(
        &self,
        session: WarmChatSession,
    ) -> Result<WriteCompleted, SystemPortError> {
        match self {
            Self::Ready(inner) => inner.store_ready(session).await,
            Self::Missing => Err(storage_unavailable()),
        }
    }

    async fn take_ready(&self) -> Result<Option<WarmChatSession>, SystemPortError> {
        match self {
            Self::Ready(inner) => inner.take_ready().await,
            Self::Missing => Ok(None),
        }
    }

    async fn send_on_warm(
        &self,
        session: WarmChatSession,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
    ) -> Result<Self::Stream, InformationError> {
        match self {
            Self::Ready(inner) => inner.send_on_warm(session, spec, history, message).await,
            Self::Missing => Err(unavailable()),
        }
    }

    async fn discard(&self, id: &WarmChatId) -> Result<(), InformationError> {
        match self {
            Self::Ready(inner) => inner.discard(id).await,
            Self::Missing => Ok(()),
        }
    }

    fn begin_turn(&self) -> Self::TurnGuard {
        match self {
            Self::Ready(inner) => Some(inner.begin_turn()),
            Self::Missing => None,
        }
    }
}
