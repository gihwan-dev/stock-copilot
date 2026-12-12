use application::{
    AiEvent, AiEventStream, AiPreferences, AiPreferencesRepository, AiProvider, AiProviderKind,
    AiRunId, AiTask, AiUsage, ChatHistory, CliVersion, CliVersionSource, Clock, EventBus,
    ExecutablePath, InformationError, IsolationCheck, ModelSelection, PeerProcessInspector,
    ProcessId, ResetTime, RunKind, RunPurpose, RunSpec, SecretValue, ThesisRunMetadata,
    ToolCallLedger,
};
use domain::UntrustedText;
use mcp_server::{
    McpServerConfig, McpServerHandle, PeerInspectorMode, PeerProcessTarget, RunIdentity,
    RunServerDeps, RunServerRequest, RunSocketSpec, ToolLedgerMode, ToolRegistry,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, OnceLock, RwLock, Weak};

pub mod cli_versions;
#[cfg(test)]
mod routing_tests;
#[cfg(test)]
mod runtime_wiring_tests;
pub mod warm_chat;
mod web_model;
pub use cli_versions::{
    CliVersionGate, CliVersionLedger, FileVerifiedCliVersions, ProviderGateStanding,
    VersionGuardedAi, VersionGuardedStream,
};
pub use warm_chat::{
    WarmBoxFuture, WarmChatLifecycle, WarmChatPool, WarmChatPoolBuilder,
    WarmChatSettingsSubscriber, WarmChatSlot, WarmHandle, WarmLiveness, WarmPrewarmCancel,
    WarmPrewarmProbe, WarmProviderBackend, WarmRefillMode, warm_chat_event_kinds,
};
use web_model::{GateAnswer, WebModelGate};
pub use web_model::{RetryWhen, WebModelBoard, WebModelCheck};
#[cfg(test)]
mod tests;
#[cfg(test)]
mod warm_chat_tests;
#[cfg(test)]
mod web_model_tests;

type BindParent = Box<dyn FnOnce(Option<ProcessId>) + Send>;

pub struct ParentPidBinder(BindParent);

impl fmt::Debug for ParentPidBinder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ParentPidBinder")
    }
}

impl ParentPidBinder {
    #[must_use]
    pub fn new<F>(bind: F) -> Self
    where
        F: FnOnce(Option<ProcessId>) + Send + 'static,
    {
        Self(Box::new(bind))
    }

    pub fn bind(self, pid: Option<ProcessId>) {
        (self.0)(pid);
    }
}

pub struct McpRunLink {
    pub socket_path: PathBuf,
    pub token: SecretValue,
    pub binder: ParentPidBinder,
}

impl fmt::Debug for McpRunLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("McpRunLink")
            .field("socket_path", &self.socket_path)
            .finish_non_exhaustive()
    }
}

pub trait AttachableAi: AiProvider {
    fn run_with_mcp(
        &self,
        spec: RunSpec,
        link: McpRunLink,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send;

    fn resume_with_mcp(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
        link: McpRunLink,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send;

    fn verify_with_mcp(
        &self,
        link: McpRunLink,
    ) -> impl Future<Output = Result<IsolationCheck, InformationError>> + Send;

    fn stream_provider(_stream: &Self::Stream) -> AiProviderKind {
        AiProviderKind::Claude
    }

    fn verify_isolation_by_provider(
        &self,
        kind: RunKind,
    ) -> impl Future<Output = Result<Vec<(AiProviderKind, IsolationCheck)>, InformationError>> + Send
    {
        async move {
            let check = self.verify_isolation(kind).await?;
            Ok(vec![(AiProviderKind::Claude, check)])
        }
    }

    fn verify_with_mcp_by_provider(
        &self,
        link: McpRunLink,
    ) -> impl Future<Output = Result<Vec<(AiProviderKind, IsolationCheck)>, InformationError>> + Send
    {
        async move {
            let check = self.verify_with_mcp(link).await?;
            Ok(vec![(AiProviderKind::Claude, check)])
        }
    }
}

pub trait McpRunSession: Send + Sync + 'static {
    fn link(&self) -> Result<McpRunLink, InformationError>;

    fn bind_active_run_id(&self, _run: &AiRunId) -> Result<(), InformationError> {
        Ok(())
    }

    fn revoke(&self) {}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpToolScope {
    AllTools,
    ReadOnly,
}

#[must_use]
pub const fn mcp_tool_scope(purpose: RunPurpose) -> McpToolScope {
    match purpose {
        RunPurpose::JournalReview => McpToolScope::ReadOnly,
        RunPurpose::Chat
        | RunPurpose::WebCollection
        | RunPurpose::MorningBriefing
        | RunPurpose::IntradayMonitoring
        | RunPurpose::ClosingReview
        | RunPurpose::UsMarketCheck
        | RunPurpose::Estimate
        | RunPurpose::DeepResearch
        | RunPurpose::CandidateDiscovery
        | RunPurpose::WeeklyReview
        | RunPurpose::NewsClassification
        | RunPurpose::NewsSummary
        | RunPurpose::ThesisReview
        | RunPurpose::ClaimVerification
        | RunPurpose::PairedComparison => McpToolScope::AllTools,
    }
}

pub trait RunMcpHost: Send + Sync {
    type Session: McpRunSession;

    fn open(&self, run: &AiRunId) -> Result<Self::Session, InformationError>;

    fn open_scoped(
        &self,
        run: &AiRunId,
        scope: McpToolScope,
    ) -> Result<Self::Session, InformationError> {
        match scope {
            McpToolScope::AllTools => self.open(run),
            McpToolScope::ReadOnly => Err(InformationError::Unavailable(ResetTime::NotProvided)),
        }
    }
}

pub type ObserverFuture<'a> = Pin<Box<dyn Future<Output = ()> + Send + 'a>>;

pub trait AiRunObserver: Send + Sync {
    fn on_isolation(&self, provider: AiProviderKind, check: IsolationCheck);
    fn on_finished(&self, record: application::AiJobFinishRecord);

    fn on_ai_event<'a>(&'a self, _event: &'a AiEvent) -> ObserverFuture<'a> {
        Box::pin(std::future::ready(()))
    }

    fn on_usage(&self, _usage: AiUsage) -> ObserverFuture<'_> {
        Box::pin(std::future::ready(()))
    }

    fn on_rate_limited(&self, _resets_at: ResetTime) -> ObserverFuture<'_> {
        Box::pin(std::future::ready(()))
    }
}

const MAX_PENDING_PREEMPTED: usize = 64_usize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScheduledSlotDisposition {
    Running,
    Preempted,
}

#[derive(Debug)]
struct ScheduledSlotState {
    slot_run: AiRunId,
    disposition: ScheduledSlotDisposition,
    active_runs: BTreeSet<String>,
}

#[derive(Debug, Default)]
struct ScheduledTrackerState {
    slot: Option<ScheduledSlotState>,
    pending_preempted: VecDeque<String>,
}

fn take_pending_disposition(
    pending: &mut VecDeque<String>,
    slot_run: &AiRunId,
) -> ScheduledSlotDisposition {
    if let Some(position) = pending.iter().position(|id| id == slot_run.as_str()) {
        let _removed = pending.remove(position);
        return ScheduledSlotDisposition::Preempted;
    }
    ScheduledSlotDisposition::Running
}

#[derive(Debug, Clone, Default)]
pub struct ScheduledRunTracker(Arc<RwLock<ScheduledTrackerState>>);

#[derive(Debug)]
pub struct TrackedScheduledRun {
    tracker: ScheduledRunTracker,
    run: String,
}

impl TrackedScheduledRun {
    fn is_preempted(&self) -> bool {
        let guard = match self.tracker.0.read() {
            Ok(locked) => locked,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard
            .slot
            .as_ref()
            .is_some_and(|slot| slot.disposition == ScheduledSlotDisposition::Preempted)
    }
}

impl Drop for TrackedScheduledRun {
    fn drop(&mut self) {
        let mut guard = match self.tracker.0.write() {
            Ok(locked) => locked,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(slot) = guard.slot.as_mut() {
            let _removed = slot.active_runs.remove(&self.run);
        }
    }
}

impl ScheduledRunTracker {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn begin_slot(&self, slot_run: AiRunId) {
        let mut guard = match self.0.write() {
            Ok(locked) => locked,
            Err(poisoned) => poisoned.into_inner(),
        };
        let disposition = take_pending_disposition(&mut guard.pending_preempted, &slot_run);
        guard.slot = Some(ScheduledSlotState {
            slot_run,
            disposition,
            active_runs: BTreeSet::new(),
        });
    }

    #[must_use]
    pub fn end_slot(&self, slot_run: &AiRunId) -> ScheduledSlotDisposition {
        let mut guard = match self.0.write() {
            Ok(locked) => locked,
            Err(poisoned) => poisoned.into_inner(),
        };
        let _drained = take_pending_disposition(&mut guard.pending_preempted, slot_run);
        if guard
            .slot
            .as_ref()
            .is_some_and(|slot| &slot.slot_run == slot_run)
            && let Some(finished) = guard.slot.take()
        {
            return finished.disposition;
        }
        ScheduledSlotDisposition::Running
    }

    pub fn track_run(
        &self,
        spec: &RunSpec,
    ) -> Result<Option<TrackedScheduledRun>, InformationError> {
        match spec.purpose() {
            RunPurpose::Chat => return Ok(None),
            RunPurpose::WebCollection => {
                let mut guard = match self.0.write() {
                    Ok(locked) => locked,
                    Err(poisoned) => poisoned.into_inner(),
                };
                let Some(slot) = guard.slot.as_mut() else {
                    return Ok(None);
                };
                match slot.disposition {
                    ScheduledSlotDisposition::Running => {
                        let key = String::from(spec.id().as_str());
                        let _inserted = slot.active_runs.insert(key.clone());
                        return Ok(Some(TrackedScheduledRun {
                            tracker: self.clone(),
                            run: key,
                        }));
                    }
                    ScheduledSlotDisposition::Preempted => return Ok(None),
                }
            }
            RunPurpose::MorningBriefing
            | RunPurpose::IntradayMonitoring
            | RunPurpose::ClosingReview
            | RunPurpose::UsMarketCheck
            | RunPurpose::Estimate
            | RunPurpose::DeepResearch
            | RunPurpose::CandidateDiscovery
            | RunPurpose::WeeklyReview
            | RunPurpose::NewsClassification
            | RunPurpose::NewsSummary
            | RunPurpose::ThesisReview
            | RunPurpose::ClaimVerification
            | RunPurpose::PairedComparison
            | RunPurpose::JournalReview => {}
        }
        let mut guard = match self.0.write() {
            Ok(locked) => locked,
            Err(poisoned) => poisoned.into_inner(),
        };
        let Some(slot) = guard.slot.as_mut() else {
            return Ok(None);
        };
        match slot.disposition {
            ScheduledSlotDisposition::Preempted => Err(missing()),
            ScheduledSlotDisposition::Running => {
                let key = String::from(spec.id().as_str());
                let _inserted = slot.active_runs.insert(key.clone());
                Ok(Some(TrackedScheduledRun {
                    tracker: self.clone(),
                    run: key,
                }))
            }
        }
    }

    #[must_use]
    pub fn preempt(&self, target: &AiRunId) -> Vec<AiRunId> {
        let mut guard = match self.0.write() {
            Ok(locked) => locked,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(slot) = guard.slot.as_mut()
            && &slot.slot_run == target
        {
            slot.disposition = ScheduledSlotDisposition::Preempted;
            return slot
                .active_runs
                .iter()
                .filter_map(|run| AiRunId::try_new(run).ok())
                .collect();
        }
        if !guard
            .pending_preempted
            .iter()
            .any(|id| id == target.as_str())
        {
            if guard.pending_preempted.len() >= MAX_PENDING_PREEMPTED {
                let _oldest = guard.pending_preempted.pop_front();
            }
            guard
                .pending_preempted
                .push_back(String::from(target.as_str()));
        }
        Vec::new()
    }
}

pub(crate) struct RunMeter {
    provider: AiProviderKind,
    run: application::AiJobRun,
    started_at: domain::Timestamp,
    meter: application::AiJobUsageMeter,
    outcome: application::AiJobOutcome,
    clock: Arc<dyn Clock>,
    observer: Arc<dyn AiRunObserver>,
}

impl RunMeter {
    pub(crate) fn start(
        spec: &RunSpec,
        clock: &Arc<dyn Clock>,
        observer: &Arc<dyn AiRunObserver>,
    ) -> Option<Self> {
        let run = application::AiJobRun::of_spec(spec).ok()?;
        let started_at = clock.now();
        Some(Self {
            provider: AiProviderKind::Claude,
            run,
            started_at,
            meter: application::AiJobUsageMeter::start(started_at),
            outcome: application::AiJobOutcome::Completed,
            clock: Arc::clone(clock),
            observer: Arc::clone(observer),
        })
    }

    pub(crate) const fn with_provider(mut self, provider: AiProviderKind) -> Self {
        self.provider = provider;
        self
    }

    async fn observe(&mut self, event: &AiEvent) {
        self.meter.observe(event);
        match event {
            AiEvent::IsolationChecked(check) => {
                self.observer.on_isolation(self.provider, *check);
                match check {
                    IsolationCheck::Passed => {}
                    IsolationCheck::Rejected(_) => {
                        self.outcome = application::AiJobOutcome::IsolationRejected;
                    }
                }
            }
            AiEvent::RateLimited { .. } | AiEvent::Quota(AiUsage::Waiting(_)) => {
                if self.outcome == application::AiJobOutcome::Completed {
                    self.outcome = application::AiJobOutcome::Waiting;
                }
            }
            AiEvent::TextDelta(_)
            | AiEvent::ToolCall { .. }
            | AiEvent::WebSearch { .. }
            | AiEvent::TokenUsage(_)
            | AiEvent::Quota(AiUsage::Available(_) | AiUsage::Unknown)
            | AiEvent::ModelRerouted(_)
            | AiEvent::ActualModel(_)
            | AiEvent::McpUnavailable
            | AiEvent::Unknown(_) => {}
        }
        self.observer.on_ai_event(event).await;
    }

    async fn observe_rate_limited(&mut self, resets_at: ResetTime) {
        if self.outcome == application::AiJobOutcome::Completed {
            self.outcome = application::AiJobOutcome::Waiting;
        }
        self.observer.on_rate_limited(resets_at).await;
    }

    async fn finish_on_error(mut self, error: &InformationError) {
        match error {
            InformationError::Unavailable(ResetTime::Known(at)) => {
                self.observe_rate_limited(ResetTime::Known(*at)).await;
                self.finish(Some(application::AiJobOutcome::Waiting));
            }
            InformationError::Unavailable(ResetTime::NotProvided)
            | InformationError::InvalidResponse(_)
            | InformationError::InvalidCredential(_) => {
                self.finish(Some(application::AiJobOutcome::Failed));
            }
        }
    }

    fn finish(self, fallback: Option<application::AiJobOutcome>) {
        let outcome = match self.outcome {
            application::AiJobOutcome::IsolationRejected | application::AiJobOutcome::Waiting => {
                self.outcome
            }
            application::AiJobOutcome::Completed
            | application::AiJobOutcome::Interrupted
            | application::AiJobOutcome::Failed => fallback.unwrap_or(self.outcome),
        };
        let finished_at = self.clock.now();
        let tokens = self.meter.tokens().clone();
        let resolved = self
            .meter
            .finish(finished_at)
            .map(|(span, _used)| span)
            .or_else(|_rollback| {
                application::AiJobTiming::try_new(self.started_at, self.started_at)
            });
        if let Ok(timing) = resolved {
            self.observer
                .on_finished(application::AiJobFinishRecord::new(
                    self.run, outcome, timing, tokens,
                ));
        }
    }
}

pub struct AttachedStream<S, M> {
    inner: S,
    session: Option<M>,
    meter: Option<RunMeter>,
}

impl<S, M> AttachedStream<S, M> {
    pub(crate) const fn new(inner: S, session: Option<M>, meter: Option<RunMeter>) -> Self {
        Self {
            inner,
            session,
            meter,
        }
    }
}

impl<S, M> fmt::Debug for AttachedStream<S, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AttachedStream")
            .field("mcp_open", &self.session.is_some())
            .finish_non_exhaustive()
    }
}

impl<S, M> Drop for AttachedStream<S, M> {
    fn drop(&mut self) {
        if let Some(track) = self.meter.take() {
            track.finish(Some(application::AiJobOutcome::Interrupted));
        }
    }
}

impl<S: AiEventStream, M: Send> AiEventStream for AttachedStream<S, M> {
    fn stream_failure(&self) -> Option<application::StreamFailure> {
        self.inner.stream_failure()
    }
    fn search_observations(&self) -> &[application::SearchObservation] {
        self.inner.search_observations()
    }
    async fn next(&mut self) -> Result<Option<AiEvent>, InformationError> {
        let next = self.inner.next().await;
        match &next {
            Ok(Some(event)) => {
                if let Some(track) = self.meter.as_mut() {
                    track.observe(event).await;
                }
            }
            Ok(None) => {
                self.session = None;
                if let Some(track) = self.meter.take() {
                    track.finish(None);
                }
            }
            Err(error) => {
                self.session = None;
                if let Some(track) = self.meter.take() {
                    track.finish_on_error(error).await;
                }
            }
        }
        next
    }
}

type MetadataMap = BTreeMap<String, ThesisRunMetadata>;

type SharedHasher = Arc<dyn application::PromptHasher + Send + Sync>;

#[derive(Clone, Default)]
pub struct RunMetadataBook {
    map: Arc<RwLock<MetadataMap>>,
    hasher: Option<SharedHasher>,
}

impl fmt::Debug for RunMetadataBook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RunMetadataBook")
            .field("hashing", &self.hasher.is_some())
            .finish_non_exhaustive()
    }
}

fn model_label(model: &ModelSelection) -> &str {
    match model {
        ModelSelection::Default => "default",
        ModelSelection::Highest => "highest",
        ModelSelection::Fast => "fast",
        ModelSelection::Named(name) => name.as_str(),
    }
}

impl RunMetadataBook {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_hasher(mut self, hasher: SharedHasher) -> Self {
        self.hasher = Some(hasher);
        self
    }

    fn prompt_version(&self, spec: &RunSpec) -> String {
        let purpose = format!("{:?}", spec.purpose());
        let digest = match (spec.input(), self.hasher.as_ref()) {
            (application::RunInput::Analysis(prompt), Some(hasher)) => hasher
                .digest(&application::PromptSource::new(prompt.as_str()))
                .ok(),
            (application::RunInput::Analysis(_) | application::RunInput::Collection(_), _) => None,
        };
        match digest.as_ref().and_then(|value| value.as_str().get(..16)) {
            Some(short) => format!("{purpose}@sha256:{short}"),
            None => purpose,
        }
    }

    pub(crate) fn record(&self, spec: &RunSpec) -> RunEntry {
        let metadata = UntrustedText::try_new(model_label(spec.model()))
            .ok()
            .zip(UntrustedText::try_new(&self.prompt_version(spec)).ok())
            .map(|(model, prompt_version)| ThesisRunMetadata {
                model,
                prompt_version,
            });
        if let (Some(entry), Ok(mut map)) = (metadata, self.map.write()) {
            let _previous = map.insert(spec.id().as_str().to_owned(), entry);
        }
        RunEntry {
            book: self.clone(),
            run: spec.id().as_str().to_owned(),
        }
    }

    #[must_use]
    pub fn thesis_metadata(&self, run: &AiRunId) -> Option<ThesisRunMetadata> {
        self.map.read().ok()?.get(run.as_str()).cloned()
    }
}

#[derive(Debug)]
pub struct RunEntry {
    book: RunMetadataBook,
    run: String,
}

impl Drop for RunEntry {
    fn drop(&mut self) {
        if let Ok(mut map) = self.book.map.write() {
            let _removed = map.remove(&self.run);
        }
    }
}

pub struct McpAttachedAi<A, H> {
    inner: Arc<A>,
    host: Arc<H>,
    runs: RunMetadataBook,
    observer: Option<(Arc<dyn Clock>, Arc<dyn AiRunObserver>)>,
}

impl<A, H> fmt::Debug for McpAttachedAi<A, H> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("McpAttachedAi")
    }
}

impl<A, H> McpAttachedAi<A, H> {
    #[must_use]
    pub fn new(inner: Arc<A>, host: Arc<H>) -> Self {
        Self {
            inner,
            host,
            runs: RunMetadataBook::new(),
            observer: None,
        }
    }

    #[must_use]
    pub fn with_runs(mut self, runs: RunMetadataBook) -> Self {
        self.runs = runs;
        self
    }

    #[must_use]
    pub fn with_observer(
        mut self,
        clock: Arc<dyn Clock>,
        observer: Arc<dyn AiRunObserver>,
    ) -> Self {
        self.observer = Some((clock, observer));
        self
    }

    fn start_meter(&self, spec: &RunSpec) -> Option<RunMeter> {
        let (clock, observer) = self.observer.as_ref()?;
        RunMeter::start(spec, clock, observer)
    }
}

async fn observe_rate_limit_error(
    observer: Option<&Arc<dyn AiRunObserver>>,
    error: &InformationError,
) {
    if let (InformationError::Unavailable(ResetTime::Known(at)), Some(sink)) = (error, observer) {
        sink.on_rate_limited(ResetTime::Known(*at)).await;
    }
}

impl<A: AttachableAi, H: RunMcpHost> McpAttachedAi<A, H> {
    fn observer_sink(&self) -> Option<&Arc<dyn AiRunObserver>> {
        self.observer.as_ref().map(|(_clock, sink)| sink)
    }
}

impl<A: AttachableAi, H: RunMcpHost> AiProvider for McpAttachedAi<A, H> {
    type Stream = AttachedStream<A::Stream, (H::Session, RunEntry)>;

    async fn run(&self, spec: RunSpec) -> Result<Self::Stream, InformationError> {
        let meter = self.start_meter(&spec);
        match spec.kind() {
            RunKind::Collection => {
                let inner = match self.inner.run(spec).await {
                    Ok(stream) => stream,
                    Err(error) => {
                        observe_rate_limit_error(self.observer_sink(), &error).await;
                        return Err(error);
                    }
                };
                let provider = A::stream_provider(&inner);
                Ok(AttachedStream {
                    inner,
                    session: None,
                    meter: meter.map(|track| track.with_provider(provider)),
                })
            }
            RunKind::Analysis => {
                let session = self
                    .host
                    .open_scoped(spec.id(), mcp_tool_scope(spec.purpose()))?;
                let entry = self.runs.record(&spec);
                let inner = match self.inner.run_with_mcp(spec, session.link()?).await {
                    Ok(stream) => stream,
                    Err(error) => {
                        observe_rate_limit_error(self.observer_sink(), &error).await;
                        return Err(error);
                    }
                };
                let provider = A::stream_provider(&inner);
                Ok(AttachedStream {
                    inner,
                    session: Some((session, entry)),
                    meter: meter.map(|track| track.with_provider(provider)),
                })
            }
        }
    }

    async fn resume(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
    ) -> Result<Self::Stream, InformationError> {
        let meter = self.start_meter(&spec);
        match spec.kind() {
            RunKind::Collection => {
                let inner = match self.inner.resume(spec, history, message).await {
                    Ok(stream) => stream,
                    Err(error) => {
                        observe_rate_limit_error(self.observer_sink(), &error).await;
                        return Err(error);
                    }
                };
                let provider = A::stream_provider(&inner);
                Ok(AttachedStream {
                    inner,
                    session: None,
                    meter: meter.map(|track| track.with_provider(provider)),
                })
            }
            RunKind::Analysis => {
                let session = self
                    .host
                    .open_scoped(spec.id(), mcp_tool_scope(spec.purpose()))?;
                let entry = self.runs.record(&spec);
                let inner = match self
                    .inner
                    .resume_with_mcp(spec, history, message, session.link()?)
                    .await
                {
                    Ok(stream) => stream,
                    Err(error) => {
                        observe_rate_limit_error(self.observer_sink(), &error).await;
                        return Err(error);
                    }
                };
                let provider = A::stream_provider(&inner);
                Ok(AttachedStream {
                    inner,
                    session: Some((session, entry)),
                    meter: meter.map(|track| track.with_provider(provider)),
                })
            }
        }
    }

    async fn usage(&self) -> Result<AiUsage, InformationError> {
        match self.inner.usage().await {
            Ok(usage) => {
                if let Some((_clock, observer)) = self.observer.as_ref() {
                    observer.on_usage(usage).await;
                }
                Ok(usage)
            }
            Err(error) => {
                observe_rate_limit_error(self.observer_sink(), &error).await;
                Err(error)
            }
        }
    }

    async fn interrupt(&self, run: &AiRunId) -> Result<(), InformationError> {
        self.inner.interrupt(run).await
    }

    async fn verify_isolation(&self, kind: RunKind) -> Result<IsolationCheck, InformationError> {
        let checks = match kind {
            RunKind::Collection => self.inner.verify_isolation_by_provider(kind).await?,
            RunKind::Analysis => {
                let probe = AiRunId::try_new("isolation-probe-analysis")
                    .map_err(|_error| InformationError::Unavailable(ResetTime::NotProvided))?;
                let session = self.host.open(&probe)?;
                self.inner
                    .verify_with_mcp_by_provider(session.link()?)
                    .await?
            }
        };
        if let Some((_clock, observer)) = self.observer.as_ref() {
            for (provider, check) in &checks {
                observer.on_isolation(*provider, *check);
            }
        }
        Ok(checks
            .into_iter()
            .find_map(|(_provider, check)| match check {
                IsolationCheck::Passed => None,
                IsolationCheck::Rejected(failure) => Some(IsolationCheck::Rejected(failure)),
            })
            .unwrap_or(IsolationCheck::Passed))
    }
}

#[derive(Debug, Clone, Default)]
pub struct BridgeLocation(Arc<OnceLock<PathBuf>>);

impl BridgeLocation {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&self, path: PathBuf) -> Result<(), PathBuf> {
        self.0.set(path)
    }

    #[must_use]
    pub fn get(&self) -> Option<&Path> {
        self.0.get().map(PathBuf::as_path)
    }

    fn executable(&self) -> Option<ExecutablePath> {
        ExecutablePath::try_new(self.get()?.to_str()?).ok()
    }
}

pub struct McpServerSession<C: Clock + 'static> {
    handle: Arc<McpServerHandle<C>>,
}

impl<C: Clock + 'static> fmt::Debug for McpServerSession<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("McpServerSession")
            .field("socket_path", &self.handle.socket_path())
            .finish_non_exhaustive()
    }
}

impl<C: Clock + 'static> McpServerSession<C> {
    #[must_use]
    pub fn socket_path(&self) -> &Path {
        self.handle.socket_path()
    }

    #[must_use]
    pub fn run_kind(&self) -> RunKind {
        self.handle.run_kind()
    }
}

impl<C: Clock + 'static> McpRunSession for McpServerSession<C> {
    fn link(&self) -> Result<McpRunLink, InformationError> {
        let weak: Weak<McpServerHandle<C>> = Arc::downgrade(&self.handle);
        Ok(McpRunLink {
            socket_path: self.handle.socket_path().to_path_buf(),
            token: SecretValue::new(self.handle.token().as_exposed_bytes().to_vec()),
            binder: ParentPidBinder::new(move |pid| bind_parent(&weak, pid)),
        })
    }

    fn bind_active_run_id(&self, run: &AiRunId) -> Result<(), InformationError> {
        self.handle
            .bind_active_run_id(run.clone())
            .map_err(|_error| missing())
    }

    fn revoke(&self) {
        self.handle.revoke_token();
    }
}

pub struct McpServerHost<C, P, L> {
    clock: Arc<C>,
    inspector: PeerInspectorMode<P>,
    config: McpServerConfig,
    registry: Arc<ToolRegistry>,
    read_only_registry: Arc<ToolRegistry>,
    ledger: ToolLedgerMode<L>,
    base_dir: PathBuf,
    bridge: BridgeLocation,
}

impl<C, P, L> fmt::Debug for McpServerHost<C, P, L> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("McpServerHost")
            .field("base_dir", &self.base_dir)
            .field("tool_count", &self.registry.tool_names().len())
            .finish_non_exhaustive()
    }
}

pub struct McpServerHostParts<C, P, L> {
    pub clock: Arc<C>,
    pub inspector: PeerInspectorMode<P>,
    pub config: McpServerConfig,
    pub registry: Arc<ToolRegistry>,
    pub ledger: ToolLedgerMode<L>,
    pub base_dir: PathBuf,
    pub bridge: BridgeLocation,
}

impl<C, P, L> fmt::Debug for McpServerHostParts<C, P, L> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("McpServerHostParts")
            .field("base_dir", &self.base_dir)
            .finish_non_exhaustive()
    }
}

impl<C, P, L> McpServerHost<C, P, L> {
    #[must_use]
    pub fn new(parts: McpServerHostParts<C, P, L>) -> Self {
        let read_only_registry = Arc::new(parts.registry.read_only());
        Self {
            clock: parts.clock,
            inspector: parts.inspector,
            config: parts.config,
            registry: parts.registry,
            read_only_registry,
            ledger: parts.ledger,
            base_dir: parts.base_dir,
            bridge: parts.bridge,
        }
    }

    #[must_use]
    pub fn registry(&self) -> &ToolRegistry {
        &self.registry
    }

    #[must_use]
    pub fn scoped_registry(&self, scope: McpToolScope) -> &Arc<ToolRegistry> {
        match scope {
            McpToolScope::AllTools => &self.registry,
            McpToolScope::ReadOnly => &self.read_only_registry,
        }
    }
}

impl<C, P, L> RunMcpHost for McpServerHost<C, P, L>
where
    C: Clock + 'static,
    P: PeerProcessInspector + 'static,
    L: ToolCallLedger + 'static,
{
    type Session = McpServerSession<C>;

    fn open(&self, run: &AiRunId) -> Result<Self::Session, InformationError> {
        self.open_scoped(run, McpToolScope::AllTools)
    }

    fn open_scoped(
        &self,
        run: &AiRunId,
        scope: McpToolScope,
    ) -> Result<Self::Session, InformationError> {
        let unavailable = |_error| InformationError::Unavailable(ResetTime::NotProvided);
        let bridge = self.bridge.executable().ok_or_else(missing)?;
        ensure_private_dir(&self.base_dir).map_err(unavailable)?;
        let socket = RunSocketSpec::generate_under(&self.base_dir)
            .map_err(|_error| InformationError::Unavailable(ResetTime::NotProvided))?;
        let deps = RunServerDeps::new(Arc::clone(&self.clock), self.inspector.clone(), self.config)
            .with_tools(Arc::clone(self.scoped_registry(scope)), self.ledger.clone());
        let request = RunServerRequest::new(
            RunIdentity::new(run.clone(), RunKind::Analysis),
            socket,
            PeerProcessTarget::pending_parent(bridge),
            deps,
        );
        let handle = McpServerHandle::start(request)
            .map_err(|_error| InformationError::Unavailable(ResetTime::NotProvided))?;
        Ok(McpServerSession {
            handle: Arc::new(handle),
        })
    }
}

fn bind_parent<C: Clock + 'static>(weak: &Weak<McpServerHandle<C>>, pid: Option<ProcessId>) {
    if let (Some(handle), Some(parent)) = (weak.upgrade(), pid) {
        match handle.bind_expected_parent_pid(parent) {
            Ok(()) | Err(_) => {}
        }
    }
}

fn ensure_private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

#[derive(Debug)]
pub enum AiAvailability<A> {
    Ready(A),
    Missing,
}

const fn missing() -> InformationError {
    InformationError::Unavailable(ResetTime::NotProvided)
}

impl<A: AiProvider> AiProvider for AiAvailability<A> {
    type Stream = A::Stream;

    async fn run(&self, spec: RunSpec) -> Result<Self::Stream, InformationError> {
        match self {
            Self::Ready(inner) => inner.run(spec).await,
            Self::Missing => Err(missing()),
        }
    }

    async fn resume(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
    ) -> Result<Self::Stream, InformationError> {
        match self {
            Self::Ready(inner) => inner.resume(spec, history, message).await,
            Self::Missing => Err(missing()),
        }
    }

    async fn usage(&self) -> Result<AiUsage, InformationError> {
        match self {
            Self::Ready(inner) => inner.usage().await,
            Self::Missing => Err(missing()),
        }
    }

    async fn interrupt(&self, run: &AiRunId) -> Result<(), InformationError> {
        match self {
            Self::Ready(inner) => inner.interrupt(run).await,
            Self::Missing => Err(missing()),
        }
    }

    async fn verify_isolation(&self, kind: RunKind) -> Result<IsolationCheck, InformationError> {
        match self {
            Self::Ready(inner) => inner.verify_isolation(kind).await,
            Self::Missing => Err(missing()),
        }
    }
}

impl<A: CliVersionSource> CliVersionSource for AiAvailability<A> {
    async fn observed_version(&self) -> Option<CliVersion> {
        match self {
            Self::Ready(inner) => inner.observed_version().await,
            Self::Missing => None,
        }
    }
}

impl<A: AttachableAi> AttachableAi for AiAvailability<A> {
    async fn run_with_mcp(
        &self,
        spec: RunSpec,
        link: McpRunLink,
    ) -> Result<Self::Stream, InformationError> {
        match self {
            Self::Ready(inner) => inner.run_with_mcp(spec, link).await,
            Self::Missing => Err(missing()),
        }
    }

    async fn resume_with_mcp(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
        link: McpRunLink,
    ) -> Result<Self::Stream, InformationError> {
        match self {
            Self::Ready(inner) => inner.resume_with_mcp(spec, history, message, link).await,
            Self::Missing => Err(missing()),
        }
    }

    async fn verify_with_mcp(&self, link: McpRunLink) -> Result<IsolationCheck, InformationError> {
        match self {
            Self::Ready(inner) => inner.verify_with_mcp(link).await,
            Self::Missing => Err(missing()),
        }
    }

    fn stream_provider(stream: &Self::Stream) -> AiProviderKind {
        A::stream_provider(stream)
    }

    async fn verify_isolation_by_provider(
        &self,
        kind: RunKind,
    ) -> Result<Vec<(AiProviderKind, IsolationCheck)>, InformationError> {
        match self {
            Self::Ready(inner) => inner.verify_isolation_by_provider(kind).await,
            Self::Missing => Err(missing()),
        }
    }

    async fn verify_with_mcp_by_provider(
        &self,
        link: McpRunLink,
    ) -> Result<Vec<(AiProviderKind, IsolationCheck)>, InformationError> {
        match self {
            Self::Ready(inner) => inner.verify_with_mcp_by_provider(link).await,
            Self::Missing => Err(missing()),
        }
    }
}

#[derive(Debug)]
pub enum RoutedStream<C, G, A> {
    Claude(C),
    Codex(G),
    Antigravity(A),
}

impl<C: AiEventStream, G: AiEventStream, A: AiEventStream> AiEventStream for RoutedStream<C, G, A> {
    fn stream_failure(&self) -> Option<application::StreamFailure> {
        match self {
            Self::Claude(stream) => stream.stream_failure(),
            Self::Codex(stream) => stream.stream_failure(),
            Self::Antigravity(stream) => stream.stream_failure(),
        }
    }
    fn search_observations(&self) -> &[application::SearchObservation] {
        match self {
            Self::Claude(stream) => stream.search_observations(),
            Self::Codex(stream) => stream.search_observations(),
            Self::Antigravity(stream) => stream.search_observations(),
        }
    }
    async fn next(&mut self) -> Result<Option<AiEvent>, InformationError> {
        match self {
            Self::Claude(stream) => stream.next().await,
            Self::Codex(stream) => stream.next().await,
            Self::Antigravity(stream) => stream.next().await,
        }
    }
}

#[derive(Debug)]
pub struct TrackedStream<S> {
    inner: S,
    tracked: Option<TrackedScheduledRun>,
}

impl<S> TrackedStream<S> {
    const fn new(inner: S, tracked: Option<TrackedScheduledRun>) -> Self {
        Self { inner, tracked }
    }
}

impl<S: AiEventStream> AiEventStream for TrackedStream<S> {
    fn stream_failure(&self) -> Option<application::StreamFailure> {
        self.inner.stream_failure()
    }
    fn search_observations(&self) -> &[application::SearchObservation] {
        self.inner.search_observations()
    }
    async fn next(&mut self) -> Result<Option<AiEvent>, InformationError> {
        let next = self.inner.next().await;
        match &next {
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => self.tracked = None,
        }
        next
    }
}

pub struct RoutedAi<C, G, A, R> {
    claude: Arc<C>,
    codex: Arc<G>,
    antigravity: Arc<A>,
    preferences: Arc<R>,
    gate: WebModelGate<A>,
    scheduled: Option<ScheduledRunTracker>,
}

impl<C, G, A, R> fmt::Debug for RoutedAi<C, G, A, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RoutedAi")
    }
}

impl<C, G, A, R> RoutedAi<C, G, A, R> {
    #[must_use]
    pub fn new(claude: Arc<C>, codex: Arc<G>, antigravity: Arc<A>, preferences: Arc<R>) -> Self {
        Self {
            claude,
            codex,
            gate: WebModelGate::new(Arc::clone(&antigravity)),
            antigravity,
            preferences,
            scheduled: None,
        }
    }

    #[must_use]
    pub fn with_events(mut self, events: Arc<EventBus>) -> Self {
        self.gate = self.gate.with_events(events);
        self
    }

    #[must_use]
    pub fn with_verified_versions(mut self, ledger: CliVersionLedger) -> Self {
        self.gate = self.gate.with_verified_versions(ledger);
        self
    }

    #[must_use]
    pub fn with_scheduled_tracker(mut self, tracker: ScheduledRunTracker) -> Self {
        self.scheduled = Some(tracker);
        self
    }

    #[must_use]
    pub fn with_web_model_retry_delay(mut self, delay: std::time::Duration) -> Self {
        self.gate = self.gate.with_retry_delay(delay);
        self
    }

    fn track_scheduled(
        &self,
        spec: &RunSpec,
    ) -> Result<Option<TrackedScheduledRun>, InformationError> {
        match self.scheduled.as_ref() {
            Some(tracker) => tracker.track_run(spec),
            None => Ok(None),
        }
    }

    pub fn stop_web_model_checks<Stop: FnOnce()>(&self, stop_cli: Stop) {
        self.gate.close();
        stop_cli();
        self.gate.join();
    }

    #[must_use]
    pub fn web_model_board(&self) -> WebModelBoard {
        self.gate.board()
    }
}

impl<
    C: Send + Sync,
    G: Send + Sync,
    A: AiProvider + CliVersionSource + 'static,
    R: AiPreferencesRepository + Send + Sync,
> RoutedAi<C, G, A, R>
{
    pub async fn check_web_model(&self) -> WebModelCheck {
        match self.gate.checked(None, self.gate.turn()).await {
            GateAnswer::Known(check) => check,
            GateAnswer::Superseded => self.gate.board().current(),
        }
    }

    pub async fn check_web_model_at_start(&self) {
        let round = self.gate.turn();
        match self.antigravity_any_use().await {
            ProviderUse::Serving => {
                let _settled = self.gate.checked(None, round).await;
            }
            ProviderUse::Idle => {}
        }
    }

    async fn resolve_attached(&self, spec: &RunSpec) -> Result<AiProviderKind, InformationError> {
        for _route in 0..ROUTE_ATTEMPTS {
            let round = self.gate.turn();
            let answer = match (self.resolve(spec).await, spec.kind()) {
                (AiProviderKind::Claude, RunKind::Analysis | RunKind::Collection) => {
                    return Ok(AiProviderKind::Claude);
                }
                (AiProviderKind::Codex, RunKind::Analysis | RunKind::Collection) => {
                    return Ok(AiProviderKind::Codex);
                }
                (AiProviderKind::Antigravity, RunKind::Analysis) => {
                    return Ok(AiProviderKind::Antigravity);
                }
                (AiProviderKind::Antigravity, RunKind::Collection) => {
                    self.gate.checked(Some(spec.id()), round).await
                }
            };
            match answer {
                GateAnswer::Known(WebModelCheck::Verified) => {
                    return Ok(AiProviderKind::Antigravity);
                }
                GateAnswer::Known(
                    WebModelCheck::Unchecked
                    | WebModelCheck::Checking
                    | WebModelCheck::Blocked
                    | WebModelCheck::Retrying(_),
                ) => return Err(missing()),
                GateAnswer::Superseded => {}
            }
        }
        Err(missing())
    }
}

impl<C: Send + Sync, G: Send + Sync, A: Send + Sync, R: AiPreferencesRepository + Send + Sync>
    RoutedAi<C, G, A, R>
{
    async fn resolve(&self, spec: &RunSpec) -> AiProviderKind {
        match self.preferences.load_ai_preferences().await {
            Ok(Some(stored)) => crate::task_models::provider_for(&stored, spec),
            Ok(None) => crate::task_models::provider_for(&AiPreferences::initial(), spec),
            Err(_unreadable) => AiProviderKind::Claude,
        }
    }

    async fn antigravity_any_use(&self) -> ProviderUse {
        let Ok(Some(stored)) = self.preferences.load_ai_preferences().await else {
            return ProviderUse::Idle;
        };
        let serves = stored
            .chosen_tasks()
            .into_iter()
            .any(|chosen| chosen.model.provider() == AiProviderKind::Antigravity);
        if serves {
            ProviderUse::Serving
        } else {
            ProviderUse::Idle
        }
    }

    async fn antigravity_use(&self, kind: RunKind) -> ProviderUse {
        let Ok(Some(stored)) = self.preferences.load_ai_preferences().await else {
            return ProviderUse::Idle;
        };
        let serves = stored.chosen_tasks().into_iter().any(|chosen| {
            chosen.model.provider() == AiProviderKind::Antigravity
                && kind_of_task(chosen.task) == kind
        });
        if serves {
            ProviderUse::Serving
        } else {
            ProviderUse::Idle
        }
    }
}

const ROUTE_ATTEMPTS: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProviderUse {
    Serving,
    Idle,
}

const fn kind_of_task(task: AiTask) -> RunKind {
    match task {
        AiTask::Collection => RunKind::Collection,
        AiTask::Chat
        | AiTask::Estimate
        | AiTask::DeepResearch
        | AiTask::Briefing
        | AiTask::NewsSummary => RunKind::Analysis,
    }
}

impl<
    C: AiProvider,
    G: AiProvider,
    A: AiProvider + CliVersionSource + 'static,
    R: AiPreferencesRepository + Send + Sync,
> RoutedAi<C, G, A, R>
{
    async fn interrupt_single(&self, run: &AiRunId) {
        self.gate.stop(run);
        let _claude = self.claude.interrupt(run).await;
        let _codex = self.codex.interrupt(run).await;
        let _antigravity = self.antigravity.interrupt(run).await;
    }

    async fn finish_tracked(
        &self,
        run_id: &AiRunId,
        stream: RoutedStream<C::Stream, G::Stream, A::Stream>,
        tracked: Option<TrackedScheduledRun>,
    ) -> Result<TrackedStream<RoutedStream<C::Stream, G::Stream, A::Stream>>, InformationError>
    {
        if tracked
            .as_ref()
            .is_some_and(TrackedScheduledRun::is_preempted)
        {
            self.interrupt_single(run_id).await;
            let _closed = stream;
            return Err(missing());
        }
        Ok(TrackedStream::new(stream, tracked))
    }
}

impl<
    C: AiProvider,
    G: AiProvider,
    A: AiProvider + CliVersionSource + 'static,
    R: AiPreferencesRepository + Send + Sync,
> AiProvider for RoutedAi<C, G, A, R>
{
    type Stream = TrackedStream<RoutedStream<C::Stream, G::Stream, A::Stream>>;

    async fn run(&self, spec: RunSpec) -> Result<Self::Stream, InformationError> {
        let tracked = self.track_scheduled(&spec)?;
        let run_id = spec.id().clone();
        for _route in 0..ROUTE_ATTEMPTS {
            let round = self.gate.turn();
            let answer = match (self.resolve(&spec).await, spec.kind()) {
                (AiProviderKind::Claude, _) => {
                    let stream = self.claude.run(spec).await.map(RoutedStream::Claude)?;
                    return self.finish_tracked(&run_id, stream, tracked).await;
                }
                (AiProviderKind::Codex, _) => {
                    let stream = self.codex.run(spec).await.map(RoutedStream::Codex)?;
                    return self.finish_tracked(&run_id, stream, tracked).await;
                }
                (AiProviderKind::Antigravity, RunKind::Analysis) => {
                    GateAnswer::Known(WebModelCheck::Verified)
                }
                (AiProviderKind::Antigravity, RunKind::Collection) => {
                    self.gate.checked(Some(spec.id()), round).await
                }
            };
            match answer {
                GateAnswer::Known(WebModelCheck::Verified) => {
                    let stream = self
                        .antigravity
                        .run(spec)
                        .await
                        .map(RoutedStream::Antigravity)?;
                    return self.finish_tracked(&run_id, stream, tracked).await;
                }
                GateAnswer::Known(
                    WebModelCheck::Unchecked
                    | WebModelCheck::Checking
                    | WebModelCheck::Blocked
                    | WebModelCheck::Retrying(_),
                ) => return Err(missing()),
                GateAnswer::Superseded => {}
            }
        }
        Err(missing())
    }

    async fn resume(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
    ) -> Result<Self::Stream, InformationError> {
        let tracked = self.track_scheduled(&spec)?;
        let run_id = spec.id().clone();
        let stream = match self.resolve(&spec).await {
            AiProviderKind::Claude => self
                .claude
                .resume(spec, history, message)
                .await
                .map(RoutedStream::Claude)?,
            AiProviderKind::Codex => self
                .codex
                .resume(spec, history, message)
                .await
                .map(RoutedStream::Codex)?,
            AiProviderKind::Antigravity => self
                .antigravity
                .resume(spec, history, message)
                .await
                .map(RoutedStream::Antigravity)?,
        };
        self.finish_tracked(&run_id, stream, tracked).await
    }

    async fn usage(&self) -> Result<AiUsage, InformationError> {
        self.claude.usage().await
    }

    async fn interrupt(&self, run: &AiRunId) -> Result<(), InformationError> {
        let targets = self
            .scheduled
            .as_ref()
            .map_or_else(Vec::new, |tracker| tracker.preempt(run));
        self.interrupt_single(run).await;
        for active in targets {
            if &active != run {
                self.interrupt_single(&active).await;
            }
        }
        Ok(())
    }

    async fn verify_isolation(&self, kind: RunKind) -> Result<IsolationCheck, InformationError> {
        match self.claude.verify_isolation(kind).await? {
            IsolationCheck::Passed => match self.antigravity_use(kind).await {
                ProviderUse::Serving => self.antigravity.verify_isolation(kind).await,
                ProviderUse::Idle => Ok(IsolationCheck::Passed),
            },
            IsolationCheck::Rejected(failure) => Ok(IsolationCheck::Rejected(failure)),
        }
    }
}

impl<
    C: AttachableAi,
    G: AttachableAi,
    A: AttachableAi + CliVersionSource + 'static,
    R: AiPreferencesRepository + Send + Sync,
> AttachableAi for RoutedAi<C, G, A, R>
{
    async fn run_with_mcp(
        &self,
        spec: RunSpec,
        link: McpRunLink,
    ) -> Result<Self::Stream, InformationError> {
        let tracked = self.track_scheduled(&spec)?;
        let run_id = spec.id().clone();
        let stream = match self.resolve_attached(&spec).await? {
            AiProviderKind::Claude => self
                .claude
                .run_with_mcp(spec, link)
                .await
                .map(RoutedStream::Claude)?,
            AiProviderKind::Codex => self
                .codex
                .run_with_mcp(spec, link)
                .await
                .map(RoutedStream::Codex)?,
            AiProviderKind::Antigravity => self
                .antigravity
                .run_with_mcp(spec, link)
                .await
                .map(RoutedStream::Antigravity)?,
        };
        self.finish_tracked(&run_id, stream, tracked).await
    }

    async fn resume_with_mcp(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
        link: McpRunLink,
    ) -> Result<Self::Stream, InformationError> {
        let tracked = self.track_scheduled(&spec)?;
        let run_id = spec.id().clone();
        let stream = match self.resolve_attached(&spec).await? {
            AiProviderKind::Claude => self
                .claude
                .resume_with_mcp(spec, history, message, link)
                .await
                .map(RoutedStream::Claude)?,
            AiProviderKind::Codex => self
                .codex
                .resume_with_mcp(spec, history, message, link)
                .await
                .map(RoutedStream::Codex)?,
            AiProviderKind::Antigravity => self
                .antigravity
                .resume_with_mcp(spec, history, message, link)
                .await
                .map(RoutedStream::Antigravity)?,
        };
        self.finish_tracked(&run_id, stream, tracked).await
    }

    async fn verify_with_mcp(&self, link: McpRunLink) -> Result<IsolationCheck, InformationError> {
        match self.claude.verify_with_mcp(link).await? {
            IsolationCheck::Passed => match self.antigravity_use(RunKind::Analysis).await {
                ProviderUse::Serving => self.antigravity.verify_isolation(RunKind::Analysis).await,
                ProviderUse::Idle => Ok(IsolationCheck::Passed),
            },
            IsolationCheck::Rejected(failure) => Ok(IsolationCheck::Rejected(failure)),
        }
    }

    fn stream_provider(stream: &Self::Stream) -> AiProviderKind {
        match &stream.inner {
            RoutedStream::Claude(_) => AiProviderKind::Claude,
            RoutedStream::Codex(_) => AiProviderKind::Codex,
            RoutedStream::Antigravity(_) => AiProviderKind::Antigravity,
        }
    }

    async fn verify_isolation_by_provider(
        &self,
        kind: RunKind,
    ) -> Result<Vec<(AiProviderKind, IsolationCheck)>, InformationError> {
        let claude = self.claude.verify_isolation(kind).await?;
        let mut checks = vec![(AiProviderKind::Claude, claude)];
        if claude == IsolationCheck::Passed
            && self.antigravity_use(kind).await == ProviderUse::Serving
        {
            checks.push((
                AiProviderKind::Antigravity,
                self.antigravity.verify_isolation(kind).await?,
            ));
        }
        Ok(checks)
    }

    async fn verify_with_mcp_by_provider(
        &self,
        link: McpRunLink,
    ) -> Result<Vec<(AiProviderKind, IsolationCheck)>, InformationError> {
        let claude = self.claude.verify_with_mcp(link).await?;
        let mut checks = vec![(AiProviderKind::Claude, claude)];
        if claude == IsolationCheck::Passed
            && self.antigravity_use(RunKind::Analysis).await == ProviderUse::Serving
        {
            checks.push((
                AiProviderKind::Antigravity,
                self.antigravity.verify_isolation(RunKind::Analysis).await?,
            ));
        }
        Ok(checks)
    }
}

pub struct ObservedAi<A> {
    inner: Arc<A>,
    clock: Arc<dyn Clock>,
    observer: Arc<dyn AiRunObserver>,
}

impl<A> fmt::Debug for ObservedAi<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ObservedAi")
    }
}

impl<A> ObservedAi<A> {
    #[must_use]
    pub fn new(inner: Arc<A>, clock: Arc<dyn Clock>, observer: Arc<dyn AiRunObserver>) -> Self {
        Self {
            inner,
            clock,
            observer,
        }
    }
}

impl<A: AttachableAi> AiProvider for ObservedAi<A> {
    type Stream = AttachedStream<A::Stream, ()>;

    async fn run(&self, spec: RunSpec) -> Result<Self::Stream, InformationError> {
        let meter = RunMeter::start(&spec, &self.clock, &self.observer);
        let inner = match self.inner.run(spec).await {
            Ok(stream) => stream,
            Err(error) => {
                observe_rate_limit_error(Some(&self.observer), &error).await;
                return Err(error);
            }
        };
        let provider = A::stream_provider(&inner);
        Ok(AttachedStream::new(
            inner,
            None,
            meter.map(|track| track.with_provider(provider)),
        ))
    }

    async fn resume(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
    ) -> Result<Self::Stream, InformationError> {
        let meter = RunMeter::start(&spec, &self.clock, &self.observer);
        let inner = match self.inner.resume(spec, history, message).await {
            Ok(stream) => stream,
            Err(error) => {
                observe_rate_limit_error(Some(&self.observer), &error).await;
                return Err(error);
            }
        };
        let provider = A::stream_provider(&inner);
        Ok(AttachedStream::new(
            inner,
            None,
            meter.map(|track| track.with_provider(provider)),
        ))
    }

    async fn usage(&self) -> Result<AiUsage, InformationError> {
        match self.inner.usage().await {
            Ok(usage) => {
                self.observer.on_usage(usage).await;
                Ok(usage)
            }
            Err(error) => {
                observe_rate_limit_error(Some(&self.observer), &error).await;
                Err(error)
            }
        }
    }

    async fn interrupt(&self, run: &AiRunId) -> Result<(), InformationError> {
        self.inner.interrupt(run).await
    }

    async fn verify_isolation(&self, kind: RunKind) -> Result<IsolationCheck, InformationError> {
        let checks = self.inner.verify_isolation_by_provider(kind).await?;
        for (provider, check) in &checks {
            self.observer.on_isolation(*provider, *check);
        }
        Ok(checks
            .into_iter()
            .find_map(|(_provider, check)| match check {
                IsolationCheck::Passed => None,
                IsolationCheck::Rejected(failure) => Some(IsolationCheck::Rejected(failure)),
            })
            .unwrap_or(IsolationCheck::Passed))
    }
}

#[derive(Debug)]
pub struct LateAi<A>(Arc<OnceLock<Arc<A>>>);

impl<A> Clone for LateAi<A> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<A> Default for LateAi<A> {
    fn default() -> Self {
        Self(Arc::new(OnceLock::new()))
    }
}

impl<A> LateAi<A> {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn bind(&self, ai: Arc<A>) -> Result<(), Arc<A>> {
        self.0.set(ai)
    }

    fn bound(&self) -> Result<&A, InformationError> {
        self.0.get().map(AsRef::as_ref).ok_or_else(missing)
    }
}

impl<A: AiProvider> AiProvider for LateAi<A> {
    type Stream = A::Stream;

    async fn run(&self, spec: RunSpec) -> Result<Self::Stream, InformationError> {
        self.bound()?.run(spec).await
    }

    async fn resume(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
    ) -> Result<Self::Stream, InformationError> {
        self.bound()?.resume(spec, history, message).await
    }

    async fn usage(&self) -> Result<AiUsage, InformationError> {
        self.bound()?.usage().await
    }

    async fn interrupt(&self, run: &AiRunId) -> Result<(), InformationError> {
        self.bound()?.interrupt(run).await
    }

    async fn verify_isolation(&self, kind: RunKind) -> Result<IsolationCheck, InformationError> {
        self.bound()?.verify_isolation(kind).await
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatTurnRef {
    pub session: application::ChatSessionId,
    pub turn: application::ChatTurnId,
}

#[derive(Debug, Clone, Default)]
pub struct ChatTurnBook(
    Arc<RwLock<BTreeMap<String, ChatTurnRef>>>,
    Arc<RwLock<BTreeSet<String>>>,
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JournalReviewRun;

impl ChatTurnBook {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn open(&self, run: &AiRunId, turn: ChatTurnRef) -> ChatTurnEntry {
        if let Ok(mut map) = self.0.write() {
            let _previous = map.insert(run.as_str().to_owned(), turn);
        }
        ChatTurnEntry {
            book: self.clone(),
            run: run.as_str().to_owned(),
        }
    }

    #[must_use]
    pub fn turn_of(&self, run: &AiRunId) -> Option<ChatTurnRef> {
        self.0.read().ok()?.get(run.as_str()).cloned()
    }

    #[must_use]
    pub fn open_journal_review(&self, run: &AiRunId) -> JournalReviewEntry {
        let key = run.as_str().to_owned();
        match self.1.write() {
            Ok(mut map) => {
                let _fresh = map.insert(key.clone());
            }
            Err(poisoned) => {
                let _fresh = poisoned.into_inner().insert(key.clone());
            }
        }
        JournalReviewEntry {
            book: self.clone(),
            run: key,
        }
    }

    #[must_use]
    pub fn journal_review_of(&self, run: &AiRunId) -> Option<JournalReviewRun> {
        self.1
            .read()
            .ok()?
            .contains(run.as_str())
            .then_some(JournalReviewRun)
    }
}

#[derive(Debug)]
pub struct JournalReviewEntry {
    book: ChatTurnBook,
    run: String,
}

impl Drop for JournalReviewEntry {
    fn drop(&mut self) {
        match self.book.1.write() {
            Ok(mut map) => {
                let _removed = map.remove(&self.run);
            }
            Err(poisoned) => {
                let _removed = poisoned.into_inner().remove(&self.run);
            }
        }
    }
}

#[derive(Debug)]
pub struct ChatTurnEntry {
    book: ChatTurnBook,
    run: String,
}

impl Drop for ChatTurnEntry {
    fn drop(&mut self) {
        if let Ok(mut map) = self.book.0.write() {
            let _removed = map.remove(&self.run);
        }
    }
}
