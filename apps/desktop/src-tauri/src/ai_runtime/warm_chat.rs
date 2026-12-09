use crate::ai_runtime::{
    AiAvailability, AiRunObserver, AttachedStream, McpRunLink, McpRunSession, RunEntry, RunMcpHost,
    RunMetadataBook, RunMeter,
};
use crate::task_models::{ResolvedChatSettings, resolve_chat_settings};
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
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use tokio::sync::Mutex;

pub type WarmBoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

const POOL_STATE_ACTIVE: u8 = 0_u8;
const POOL_STATE_SHUTTING_DOWN: u8 = 1_u8;
const RERUN_IDLE: u8 = 0_u8;
const RERUN_REQUESTED: u8 = 1_u8;
const PREWARM_PROMPT_SEED: &str = "prewarm";

static WARM_SESSION_SEQ: AtomicU64 = AtomicU64::new(1_u64);
static PREWARM_RUN_SEQ: AtomicU64 = AtomicU64::new(1_u64);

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
    ) -> WarmBoxFuture<'_, Result<WarmPrewarmProbe<Self::Handle>, InformationError>>;

    fn send_on_warm(
        &self,
        handle: Self::Handle,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
    ) -> WarmBoxFuture<'_, Result<Self::Stream, InformationError>>;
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
    mcp_session: Session,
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
    refill_lock: Mutex<()>,
    slots: Mutex<PoolSlots<B::Handle, H::Session>>,
}

pub struct WarmChatPool<B: WarmProviderBackend, H: RunMcpHost, R, C> {
    inner: Arc<WarmChatPoolInner<B, H, R, C>>,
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

impl<B, H, R, C> WarmChatPool<B, H, R, C>
where
    B: WarmProviderBackend,
    H: RunMcpHost + 'static,
    R: AiPreferencesRepository + Send + Sync + 'static,
    C: Clock + 'static,
{
    #[must_use]
    pub fn new(backend: Arc<B>, host: Arc<H>, preferences: Arc<R>, clock: Arc<C>) -> Self {
        Self {
            inner: Arc::new(WarmChatPoolInner {
                backend,
                host,
                preferences,
                clock,
                runs: RunMetadataBook::new(),
                observer: None,
                refill_mode: WarmRefillMode::Manual,
                pool_state: AtomicU8::new(POOL_STATE_ACTIVE),
                generation: AtomicU64::new(1_u64),
                refill_rerun: AtomicU8::new(RERUN_IDLE),
                refill_lock: Mutex::new(()),
                slots: Mutex::new(PoolSlots::default()),
            }),
        }
    }

    #[must_use]
    pub fn with_runs(self, runs: RunMetadataBook) -> Self {
        match Arc::try_unwrap(self.inner) {
            Ok(mut inner) => {
                inner.runs = runs;
                Self {
                    inner: Arc::new(inner),
                }
            }
            Err(shared) => Self { inner: shared },
        }
    }

    #[must_use]
    pub fn with_observer(self, observer: Arc<dyn AiRunObserver>) -> Self {
        match Arc::try_unwrap(self.inner) {
            Ok(mut inner) => {
                inner.observer = Some(observer);
                Self {
                    inner: Arc::new(inner),
                }
            }
            Err(shared) => Self { inner: shared },
        }
    }

    #[must_use]
    pub fn with_refill_mode(self, refill_mode: WarmRefillMode) -> Self {
        match Arc::try_unwrap(self.inner) {
            Ok(mut inner) => {
                inner.refill_mode = refill_mode;
                Self {
                    inner: Arc::new(inner),
                }
            }
            Err(shared) => Self { inner: shared },
        }
    }

    fn is_shutting_down(&self) -> bool {
        self.inner.pool_state.load(Ordering::Acquire) == POOL_STATE_SHUTTING_DOWN
    }

    fn current_generation(&self) -> u64 {
        self.inner.generation.load(Ordering::Acquire)
    }

    async fn resolve_settings(
        &self,
        requested_model: &ModelSelection,
        requested_effort: ReasoningEffort,
    ) -> ResolvedChatSettings {
        let stored = match self.inner.preferences.load_ai_preferences().await {
            Ok(Some(preferences)) => preferences,
            Ok(None) | Err(_) => AiPreferences::initial(),
        };
        resolve_chat_settings(&stored, requested_model, requested_effort)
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
        match self.inner.refill_mode {
            WarmRefillMode::Auto => self.schedule_prewarm_now(),
            WarmRefillMode::Manual => {}
        }
    }

    fn schedule_prewarm_now(&self) {
        if self.is_shutting_down() {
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
        let current_settings = self
            .resolve_settings(&ModelSelection::Default, ReasoningEffort::Default)
            .await;
        let now = self.inner.clock.now();
        let current_gen = self.current_generation();
        let guard = self.inner.slots.lock().await;
        let Some(slot) = guard.ready.as_ref() else {
            return false;
        };
        slot.held.generation == current_gen
            && slot.held.settings == current_settings
            && slot.session.freshness(now, slot.held.handle.max_age()) == WarmFreshness::Fresh
    }

    async fn run_refill_loop(&self) {
        let Ok(_lock) = self.inner.refill_lock.try_lock() else {
            return;
        };
        loop {
            self.inner.refill_rerun.store(RERUN_IDLE, Ordering::SeqCst);
            if self.is_shutting_down() {
                break;
            }
            if self.has_matching_fresh_ready().await {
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
        let current_settings = self
            .resolve_settings(&ModelSelection::Default, ReasoningEffort::Default)
            .await;
        let to_shutdown = {
            let mut guard = self.inner.slots.lock().await;
            let ready_matches = guard
                .ready
                .as_ref()
                .is_some_and(|slot| slot.held.settings == current_settings);
            if ready_matches && guard.staged.is_empty() {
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
        for held in to_shutdown {
            held.shutdown().await;
        }
        self.maybe_schedule_refill();
    }

    pub async fn shutdown_pool(&self) {
        self.inner
            .pool_state
            .store(POOL_STATE_SHUTTING_DOWN, Ordering::SeqCst);
        self.inner.generation.fetch_add(1_u64, Ordering::SeqCst);
        self.drain_all_slots().await;
        let _settled = self.inner.refill_lock.lock().await;
        self.drain_all_slots().await;
    }

    async fn drain_all_slots(&self) {
        let to_shutdown = {
            let mut guard = self.inner.slots.lock().await;
            let mut drained = Vec::new();
            if let Some(slot) = guard.ready.take() {
                drained.push(slot.held);
            }
            drained.extend(pop_all_values(&mut guard.staged));
            drained.extend(pop_all_values(&mut guard.taken));
            drained
        };
        for held in to_shutdown {
            held.shutdown().await;
        }
    }

    pub async fn has_ready_session(&self) -> bool {
        self.inner.slots.lock().await.ready.is_some()
    }

    async fn stage_ready_handle(
        &self,
        id: WarmChatId,
        held: HeldWarm<B::Handle, H::Session>,
        requested_config: ChatModelConfig,
    ) -> Result<WarmChatProbe, InformationError> {
        self.notify_isolation(held.settings.provider, IsolationCheck::Passed);
        if self.is_shutting_down() || self.current_generation() != held.generation {
            held.shutdown().await;
            return Err(unavailable());
        }
        let stale_staged: Vec<_> = {
            let mut guard = self.inner.slots.lock().await;
            let old = pop_all_values(&mut guard.staged);
            let _prev = guard.staged.insert(id.clone(), held);
            old
        };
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
    type Stream = AttachedStream<B::Stream, (H::Session, RunEntry)>;

    async fn prewarm(&self, request: WarmChatRequest) -> Result<WarmChatProbe, InformationError> {
        if self.is_shutting_down() {
            return Err(unavailable());
        }
        let generation = self.current_generation();
        let settings = self
            .resolve_settings(request.model(), request.effort())
            .await;
        match settings.provider {
            AiProviderKind::Antigravity => return Err(unavailable()),
            AiProviderKind::Claude | AiProviderKind::Codex => {}
        }
        let mcp_session = self.inner.host.open(request.run_id())?;
        let link = mcp_session.link()?;
        let spec = build_prewarm_spec(request.run_id(), &settings)?;
        let probe = match self
            .inner
            .backend
            .prewarm_with_mcp(spec, settings.clone(), link)
            .await
        {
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
        let staged = {
            let mut guard = self.inner.slots.lock().await;
            guard.staged.remove(session.id())
        };
        let Some(held) = staged else {
            return Err(storage_unavailable());
        };
        if self.is_shutting_down() || held.generation != self.current_generation() {
            held.shutdown().await;
            return Err(storage_unavailable());
        }
        let replaced = {
            let mut guard = self.inner.slots.lock().await;
            guard.ready.replace(ReadySlot { session, held })
        };
        if let Some(old) = replaced {
            old.held.shutdown().await;
        }
        Ok(WriteCompleted)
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
        if slot.session.freshness(now, slot.held.handle.max_age()) != WarmFreshness::Fresh {
            slot.held.shutdown().await;
            return Ok(None);
        }
        let current_settings = self
            .resolve_settings(slot.session.model(), slot.session.effort())
            .await;
        if current_settings != slot.held.settings {
            slot.held.shutdown().await;
            return Ok(None);
        }
        if slot.held.handle.liveness().await != WarmLiveness::Alive {
            slot.held.shutdown().await;
            return Ok(None);
        }
        let session = slot.session;
        let _prev = self
            .inner
            .slots
            .lock()
            .await
            .taken
            .insert(session.id().clone(), slot.held);
        Ok(Some(session))
    }

    async fn send_on_warm(
        &self,
        session: WarmChatSession,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
    ) -> Result<Self::Stream, InformationError> {
        let taken_held = {
            let mut guard = self.inner.slots.lock().await;
            guard.taken.remove(session.id())
        };
        let Some(held) = taken_held else {
            return Err(unavailable());
        };
        let current_settings = self.resolve_settings(spec.model(), spec.effort()).await;
        let now = self.inner.clock.now();
        let valid = !self.is_shutting_down()
            && held.generation == self.current_generation()
            && current_settings == held.settings
            && session.freshness(now, held.handle.max_age()) == WarmFreshness::Fresh
            && held.handle.liveness().await == WarmLiveness::Alive;
        if !valid {
            held.shutdown().await;
            self.maybe_schedule_refill();
            return Err(unavailable());
        }
        if held.mcp_session.bind_active_run_id(spec.id()).is_err() {
            held.shutdown().await;
            self.maybe_schedule_refill();
            return Err(unavailable());
        }
        let provider = held.settings.provider;
        let entry = self.inner.runs.record(&spec);
        let meter = self.start_meter(&spec, provider);
        let HeldWarm {
            handle,
            mcp_session,
            ..
        } = held;
        match self
            .inner
            .backend
            .send_on_warm(handle, spec, history, message)
            .await
        {
            Ok(stream) => {
                self.maybe_schedule_refill();
                Ok(AttachedStream::new(
                    stream,
                    Some((mcp_session, entry)),
                    meter,
                ))
            }
            Err(error) => {
                mcp_session.revoke();
                {
                    let _closed_mcp = mcp_session;
                    let _closed_entry = entry;
                }
                self.maybe_schedule_refill();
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
}

impl<W: WarmChatRuntime> WarmChatRuntime for AiAvailability<W> {
    type Stream = W::Stream;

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
}
