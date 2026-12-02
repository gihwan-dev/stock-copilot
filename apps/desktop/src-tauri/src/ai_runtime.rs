use application::{
    AiEvent, AiEventStream, AiGate, AiPreferences, AiPreferencesRepository, AiProvider,
    AiProviderKind, AiRunId, AiTask, AiUsage, ChatHistory, CliVersion, CliVersionSource, Clock,
    EnsureVerifiedCliVersion, EventBus, ExecutablePath, InformationError, IsolationCheck,
    ModelSelection, PeerProcessInspector, ProcessId, ResetTime, RunKind, RunSpec, SecretValue,
    SystemFailure, SystemPort, SystemPortError, ThesisRunMetadata, ToolCallLedger,
    VerifiedCliVersions, WriteCompleted,
};
use domain::UntrustedText;
use mcp_server::{
    McpServerConfig, McpServerHandle, PeerInspectorMode, PeerProcessTarget, RunIdentity,
    RunServerDeps, RunServerRequest, RunSocketSpec, ToolLedgerMode, ToolRegistry,
};
use std::collections::BTreeMap;
use std::fmt;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock, Weak};

#[cfg(test)]
mod routing_tests;
#[cfg(test)]
mod tests;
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
}

pub trait McpRunSession: Send + Sync + 'static {
    fn link(&self) -> Result<McpRunLink, InformationError>;
}

pub trait RunMcpHost: Send + Sync {
    type Session: McpRunSession;

    fn open(&self, run: &AiRunId) -> Result<Self::Session, InformationError>;
}

pub struct AttachedStream<S, M> {
    inner: S,
    session: Option<M>,
}

impl<S, M> fmt::Debug for AttachedStream<S, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AttachedStream")
            .field("mcp_open", &self.session.is_some())
            .finish_non_exhaustive()
    }
}

impl<S: AiEventStream, M: Send> AiEventStream for AttachedStream<S, M> {
    async fn next(&mut self) -> Result<Option<AiEvent>, InformationError> {
        let next = self.inner.next().await;
        match &next {
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => {
                self.session = None;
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

    fn record(&self, spec: &RunSpec) -> RunEntry {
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
        }
    }

    #[must_use]
    pub fn with_runs(mut self, runs: RunMetadataBook) -> Self {
        self.runs = runs;
        self
    }
}

impl<A: AttachableAi, H: RunMcpHost> AiProvider for McpAttachedAi<A, H> {
    type Stream = AttachedStream<A::Stream, (H::Session, RunEntry)>;

    async fn run(&self, spec: RunSpec) -> Result<Self::Stream, InformationError> {
        match spec.kind() {
            RunKind::Collection => Ok(AttachedStream {
                inner: self.inner.run(spec).await?,
                session: None,
            }),
            RunKind::Analysis => {
                let session = self.host.open(spec.id())?;
                let entry = self.runs.record(&spec);
                let inner = self.inner.run_with_mcp(spec, session.link()?).await?;
                Ok(AttachedStream {
                    inner,
                    session: Some((session, entry)),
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
        match spec.kind() {
            RunKind::Collection => Ok(AttachedStream {
                inner: self.inner.resume(spec, history, message).await?,
                session: None,
            }),
            RunKind::Analysis => {
                let session = self.host.open(spec.id())?;
                let entry = self.runs.record(&spec);
                let inner = self
                    .inner
                    .resume_with_mcp(spec, history, message, session.link()?)
                    .await?;
                Ok(AttachedStream {
                    inner,
                    session: Some((session, entry)),
                })
            }
        }
    }

    async fn usage(&self) -> Result<AiUsage, InformationError> {
        self.inner.usage().await
    }

    async fn interrupt(&self, run: &AiRunId) -> Result<(), InformationError> {
        self.inner.interrupt(run).await
    }

    async fn verify_isolation(&self, kind: RunKind) -> Result<IsolationCheck, InformationError> {
        match kind {
            RunKind::Collection => self.inner.verify_isolation(kind).await,
            RunKind::Analysis => {
                let probe = AiRunId::try_new("isolation-probe-analysis")
                    .map_err(|_error| InformationError::Unavailable(ResetTime::NotProvided))?;
                let session = self.host.open(&probe)?;
                self.inner.verify_with_mcp(session.link()?).await
            }
        }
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
}

pub struct McpServerHost<C, P, L> {
    clock: Arc<C>,
    inspector: PeerInspectorMode<P>,
    config: McpServerConfig,
    registry: Arc<ToolRegistry>,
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
        Self {
            clock: parts.clock,
            inspector: parts.inspector,
            config: parts.config,
            registry: parts.registry,
            ledger: parts.ledger,
            base_dir: parts.base_dir,
            bridge: parts.bridge,
        }
    }

    #[must_use]
    pub fn registry(&self) -> &ToolRegistry {
        &self.registry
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
        let unavailable = |_error| InformationError::Unavailable(ResetTime::NotProvided);
        let bridge = self.bridge.executable().ok_or_else(missing)?;
        ensure_private_dir(&self.base_dir).map_err(unavailable)?;
        let socket = RunSocketSpec::generate_under(&self.base_dir)
            .map_err(|_error| InformationError::Unavailable(ResetTime::NotProvided))?;
        let deps = RunServerDeps::new(Arc::clone(&self.clock), self.inspector.clone(), self.config)
            .with_tools(Arc::clone(&self.registry), self.ledger.clone());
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
}

#[derive(Debug)]
pub enum RoutedStream<C, G, A> {
    Claude(C),
    Codex(G),
    Antigravity(A),
}

impl<C: AiEventStream, G: AiEventStream, A: AiEventStream> AiEventStream for RoutedStream<C, G, A> {
    async fn next(&mut self) -> Result<Option<AiEvent>, InformationError> {
        match self {
            Self::Claude(stream) => stream.next().await,
            Self::Codex(stream) => stream.next().await,
            Self::Antigravity(stream) => stream.next().await,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebModelCheck {
    Unchecked,
    Verified,
    Blocked,
}

#[derive(Debug, Clone)]
pub struct WebModelBoard(Arc<RwLock<WebModelCheck>>);

impl Default for WebModelBoard {
    fn default() -> Self {
        Self(Arc::new(RwLock::new(WebModelCheck::Unchecked)))
    }
}

impl WebModelBoard {
    #[must_use]
    pub fn current(&self) -> WebModelCheck {
        match self.0.read() {
            Ok(check) => *check,
            Err(_poisoned) => WebModelCheck::Blocked,
        }
    }

    fn settle(&self, check: WebModelCheck) {
        if let Ok(mut current) = self.0.write() {
            *current = check;
        }
    }
}

#[derive(Debug, Default)]
struct VerifiedThisLaunch(RwLock<Vec<CliVersion>>);

fn ledger_broken() -> SystemPortError {
    SystemPortError::new(SystemPort::Repository, SystemFailure::InvalidData)
}

impl VerifiedCliVersions for VerifiedThisLaunch {
    fn verified(&self) -> impl Future<Output = Result<Vec<CliVersion>, SystemPortError>> + Send {
        std::future::ready(match self.0.read() {
            Ok(list) => Ok(list.clone()),
            Err(_poisoned) => Err(ledger_broken()),
        })
    }

    fn record_verified(
        &self,
        version: &CliVersion,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        std::future::ready(match self.0.write() {
            Ok(mut list) => {
                list.push(version.clone());
                Ok(WriteCompleted)
            }
            Err(_poisoned) => Err(ledger_broken()),
        })
    }
}

struct CollectionOnly<'a, A>(&'a A);

impl<A: AiProvider> AiProvider for CollectionOnly<'_, A> {
    type Stream = A::Stream;

    async fn run(&self, spec: RunSpec) -> Result<Self::Stream, InformationError> {
        self.0.run(spec).await
    }

    async fn resume(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
    ) -> Result<Self::Stream, InformationError> {
        self.0.resume(spec, history, message).await
    }

    async fn usage(&self) -> Result<AiUsage, InformationError> {
        self.0.usage().await
    }

    async fn interrupt(&self, run: &AiRunId) -> Result<(), InformationError> {
        self.0.interrupt(run).await
    }

    async fn verify_isolation(&self, kind: RunKind) -> Result<IsolationCheck, InformationError> {
        match kind {
            RunKind::Analysis => Ok(IsolationCheck::Passed),
            RunKind::Collection => self.0.verify_isolation(kind).await,
        }
    }
}

pub struct RoutedAi<C, G, A, R> {
    claude: Arc<C>,
    codex: Arc<G>,
    antigravity: Arc<A>,
    preferences: Arc<R>,
    web_model: WebModelBoard,
    checking: tokio::sync::Mutex<()>,
    verified: VerifiedThisLaunch,
    events: Arc<EventBus>,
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
            antigravity,
            preferences,
            web_model: WebModelBoard::default(),
            checking: tokio::sync::Mutex::new(()),
            verified: VerifiedThisLaunch::default(),
            events: Arc::new(EventBus::default()),
        }
    }

    #[must_use]
    pub fn with_events(mut self, events: Arc<EventBus>) -> Self {
        self.events = events;
        self
    }

    #[must_use]
    pub fn web_model_board(&self) -> WebModelBoard {
        self.web_model.clone()
    }
}

impl<
    C: Send + Sync,
    G: Send + Sync,
    A: AiProvider + CliVersionSource,
    R: AiPreferencesRepository + Send + Sync,
> RoutedAi<C, G, A, R>
{
    pub async fn check_web_model(&self) -> WebModelCheck {
        let _turn = self.checking.lock().await;
        match self.web_model.current() {
            WebModelCheck::Unchecked => {}
            settled @ (WebModelCheck::Verified | WebModelCheck::Blocked) => return settled,
        }
        let gate = EnsureVerifiedCliVersion {
            provider: &CollectionOnly(self.antigravity.as_ref()),
            source: self.antigravity.as_ref(),
            ledger: &self.verified,
            events: &self.events,
        };
        let report = gate
            .execute(&application::CliVersionGateOutcome::VersionUnknown)
            .await;
        let settled = match report.outcome.ai_enabled() {
            AiGate::Enabled => WebModelCheck::Verified,
            AiGate::Disabled => WebModelCheck::Blocked,
        };
        self.web_model.settle(settled);
        let _told = self.events.publish(domain::DomainEvent::SelfCheckChanged);
        settled
    }

    pub async fn check_web_model_at_start(&self) {
        match self.antigravity_use(RunKind::Collection).await {
            ProviderUse::Serving => {
                let _settled = self.check_web_model().await;
            }
            ProviderUse::Idle => {}
        }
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
    A: AiProvider + CliVersionSource,
    R: AiPreferencesRepository + Send + Sync,
> AiProvider for RoutedAi<C, G, A, R>
{
    type Stream = RoutedStream<C::Stream, G::Stream, A::Stream>;

    async fn run(&self, spec: RunSpec) -> Result<Self::Stream, InformationError> {
        match self.resolve(&spec).await {
            AiProviderKind::Claude => self.claude.run(spec).await.map(RoutedStream::Claude),
            AiProviderKind::Codex => self.codex.run(spec).await.map(RoutedStream::Codex),
            AiProviderKind::Antigravity => match self.check_web_model().await {
                WebModelCheck::Verified => self
                    .antigravity
                    .run(spec)
                    .await
                    .map(RoutedStream::Antigravity),
                WebModelCheck::Unchecked | WebModelCheck::Blocked => {
                    Err(InformationError::Unavailable(ResetTime::NotProvided))
                }
            },
        }
    }

    async fn resume(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
    ) -> Result<Self::Stream, InformationError> {
        match self.resolve(&spec).await {
            AiProviderKind::Claude => self
                .claude
                .resume(spec, history, message)
                .await
                .map(RoutedStream::Claude),
            AiProviderKind::Codex => self
                .codex
                .resume(spec, history, message)
                .await
                .map(RoutedStream::Codex),
            AiProviderKind::Antigravity => self
                .antigravity
                .resume(spec, history, message)
                .await
                .map(RoutedStream::Antigravity),
        }
    }

    async fn usage(&self) -> Result<AiUsage, InformationError> {
        self.claude.usage().await
    }

    async fn interrupt(&self, run: &AiRunId) -> Result<(), InformationError> {
        let _claude = self.claude.interrupt(run).await;
        let _codex = self.codex.interrupt(run).await;
        let _antigravity = self.antigravity.interrupt(run).await;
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
    A: AttachableAi + CliVersionSource,
    R: AiPreferencesRepository + Send + Sync,
> AttachableAi for RoutedAi<C, G, A, R>
{
    async fn run_with_mcp(
        &self,
        spec: RunSpec,
        link: McpRunLink,
    ) -> Result<Self::Stream, InformationError> {
        match self.resolve(&spec).await {
            AiProviderKind::Claude => self
                .claude
                .run_with_mcp(spec, link)
                .await
                .map(RoutedStream::Claude),
            AiProviderKind::Codex => self
                .codex
                .run_with_mcp(spec, link)
                .await
                .map(RoutedStream::Codex),
            AiProviderKind::Antigravity => self
                .antigravity
                .run_with_mcp(spec, link)
                .await
                .map(RoutedStream::Antigravity),
        }
    }

    async fn resume_with_mcp(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
        link: McpRunLink,
    ) -> Result<Self::Stream, InformationError> {
        match self.resolve(&spec).await {
            AiProviderKind::Claude => self
                .claude
                .resume_with_mcp(spec, history, message, link)
                .await
                .map(RoutedStream::Claude),
            AiProviderKind::Codex => self
                .codex
                .resume_with_mcp(spec, history, message, link)
                .await
                .map(RoutedStream::Codex),
            AiProviderKind::Antigravity => self
                .antigravity
                .resume_with_mcp(spec, history, message, link)
                .await
                .map(RoutedStream::Antigravity),
        }
    }

    async fn verify_with_mcp(&self, link: McpRunLink) -> Result<IsolationCheck, InformationError> {
        self.claude.verify_with_mcp(link).await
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
pub struct ChatTurnBook(Arc<RwLock<BTreeMap<String, ChatTurnRef>>>);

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
