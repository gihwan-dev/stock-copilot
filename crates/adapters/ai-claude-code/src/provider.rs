use crate::attachment::RunMcpAttachment;
use crate::command::{
    CommandBuildError, CommandPlan, CommandPlanInput, HostEnvironment, McpBridgeConfig,
    McpConfigSource, RunWorkspace, TokenEnvInclusion, build_command_plan, prepare_run_workspace,
};
use crate::decoder::{ClaudeEventDecoder, DecodedLineKind, LastResult};
use crate::error::unreadable_stream_error;
use crate::isolation::IsolationExpectation;
use crate::process::{
    ActiveRunRegistry, ChildCancelGuard, ChildLiveness, GraceReap, SharedChild, SpawnSpec,
    map_line_read_failure, read_bounded_line, spawn_isolated_child, write_user_message_line,
};
use crate::quota::{QuotaPolicy, QuotaTracker};
use application::{
    AiEvent, AiEventStream, AiProvider, AiRunId, AiUsage, ChatHistory, ChatRole, Clock,
    CollectionQuery, CollectionTopic, InformationError, IsolationCheck, ModelName, ModelSelection,
    ProcessEnd, ProcessExitCode, ProcessSignalNumber, ReasoningEffort, ResetTime, ResponseMismatch,
    RunInput, RunKind, RunSpec, SecretValue, StreamFailure, StreamFailureKind,
};
use domain::UntrustedText;
use std::collections::BTreeSet;
use std::fmt;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::{Mutex, mpsc};

const EVENT_CHANNEL_CAPACITY: usize = 64_usize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelDefaults {
    highest: ModelName,
    fast: ModelName,
}

impl ModelDefaults {
    #[must_use]
    pub fn new(highest: ModelName, fast: ModelName) -> Self {
        Self { highest, fast }
    }

    #[must_use]
    pub fn resolve(&self, selection: &ModelSelection) -> ModelName {
        match selection {
            ModelSelection::Default | ModelSelection::Highest => self.highest.clone(),
            ModelSelection::Fast => self.fast.clone(),
            ModelSelection::Named(model) => model.clone(),
        }
    }
}

pub struct ClaudeCodeConfig {
    executable_path: PathBuf,
    work_dir: PathBuf,
    expected_mcp_server: String,
    analysis_tools: BTreeSet<String>,
    allowed_builtin_plugins: BTreeSet<String>,
    allowed_cli_versions: Option<BTreeSet<String>>,
    host_env: Option<HostEnvironment>,
    mcp_bridge: Option<McpBridgeConfig>,
    mcp_config_path: Option<PathBuf>,
    mcp_token: Option<SecretValue>,
    collection_json_schema: Option<String>,
    briefing_json_schema: Option<String>,
    model_defaults: ModelDefaults,
    cli_projects_dir: Option<PathBuf>,
    sandbox: Option<crate::sandbox::SandboxLayer>,
    preflight_reap_grace_ms: u64,
    preflight_timeout: std::time::Duration,
    config_dir: crate::config_dir::ConfigDirSlot,
}

impl fmt::Debug for ClaudeCodeConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClaudeCodeConfig")
            .field("executable_path", &self.executable_path)
            .field("work_dir", &self.work_dir)
            .field("expected_mcp_server", &self.expected_mcp_server)
            .field("analysis_tool_count", &self.analysis_tools.len())
            .field("plugin_count", &self.allowed_builtin_plugins.len())
            .field("has_host_env", &self.host_env.is_some())
            .field("has_mcp_bridge", &self.mcp_bridge.is_some())
            .field("has_mcp_config", &self.mcp_config_path.is_some())
            .field("has_mcp_token", &self.mcp_token.is_some())
            .field(
                "has_collection_schema",
                &self.collection_json_schema.is_some(),
            )
            .field("model_defaults", &self.model_defaults)
            .field("has_cli_projects_dir", &self.cli_projects_dir.is_some())
            .field("has_sandbox", &self.sandbox.is_some())
            .finish_non_exhaustive()
    }
}

impl ClaudeCodeConfig {
    #[must_use]
    pub fn new(
        executable_path: PathBuf,
        work_dir: PathBuf,
        expected_mcp_server: String,
        analysis_tools: BTreeSet<String>,
        allowed_builtin_plugins: BTreeSet<String>,
    ) -> Option<Self> {
        let highest = ModelName::try_new("claude-opus-5-5").ok()?;
        let fast = ModelName::try_new("claude-haiku-5-5").ok()?;
        Some(Self {
            executable_path,
            work_dir,
            expected_mcp_server,
            analysis_tools,
            allowed_builtin_plugins,
            allowed_cli_versions: None,
            host_env: None,
            mcp_bridge: None,
            mcp_config_path: None,
            mcp_token: None,
            collection_json_schema: None,
            briefing_json_schema: None,
            model_defaults: ModelDefaults::new(highest, fast),
            cli_projects_dir: None,
            sandbox: None,
            preflight_reap_grace_ms: PREFLIGHT_REAP_GRACE_MS,
            preflight_timeout: DEFAULT_PREFLIGHT_TIMEOUT,
            config_dir: crate::config_dir::ConfigDirSlot::default(),
        })
    }

    #[must_use]
    pub const fn with_preflight_reap_grace_ms(mut self, grace_ms: u64) -> Self {
        self.preflight_reap_grace_ms = grace_ms;
        self
    }

    #[must_use]
    pub const fn with_preflight_timeout(mut self, timeout: std::time::Duration) -> Self {
        self.preflight_timeout = timeout;
        self
    }

    #[must_use]
    pub fn with_sandbox(mut self, layer: crate::sandbox::SandboxLayer) -> Self {
        self.sandbox = Some(layer);
        self
    }

    #[must_use]
    pub fn without_sandbox(mut self) -> Self {
        self.sandbox = None;
        self
    }

    #[must_use]
    pub fn with_config_dir_slot(mut self, slot: crate::config_dir::ConfigDirSlot) -> Self {
        self.config_dir = slot;
        self
    }

    #[must_use]
    pub fn with_cli_projects_dir(mut self, dir: PathBuf) -> Self {
        self.cli_projects_dir = Some(dir);
        self
    }

    pub(crate) fn cli_projects_dir(&self) -> Option<PathBuf> {
        self.cli_projects_dir.clone().or_else(|| {
            self.host_env_home()
                .map(|home| PathBuf::from(home).join(".claude").join("projects"))
        })
    }

    #[must_use]
    pub fn with_allowed_cli_versions(mut self, versions: BTreeSet<String>) -> Self {
        self.allowed_cli_versions = Some(versions);
        self
    }

    #[must_use]
    pub fn with_host_environment(mut self, host_env: HostEnvironment) -> Self {
        self.host_env = Some(host_env);
        self
    }

    #[must_use]
    pub fn with_mcp_bridge(mut self, bridge: McpBridgeConfig, token: SecretValue) -> Self {
        self.mcp_bridge = Some(bridge);
        self.mcp_config_path = None;
        self.mcp_token = Some(token);
        self
    }

    #[must_use]
    pub fn with_mcp_config(mut self, config_path: PathBuf, token: SecretValue) -> Self {
        self.mcp_config_path = Some(config_path);
        self.mcp_bridge = None;
        self.mcp_token = Some(token);
        self
    }

    #[must_use]
    pub fn with_collection_json_schema(mut self, schema: String) -> Self {
        self.collection_json_schema = Some(schema);
        self
    }

    #[must_use]
    pub fn with_briefing_json_schema(mut self, schema: String) -> Self {
        self.briefing_json_schema = Some(schema);
        self
    }

    #[must_use]
    pub fn briefing_json_schema(&self) -> Option<&str> {
        self.briefing_json_schema.as_deref()
    }

    fn briefing_schema_for(&self, spec: &RunSpec) -> Option<&str> {
        match (spec.kind(), spec.reply_shape()) {
            (RunKind::Analysis, application::ReplyShape::BriefingDigest) => {
                self.briefing_json_schema.as_deref()
            }
            (RunKind::Analysis, application::ReplyShape::Free) | (RunKind::Collection, _) => None,
        }
    }

    #[must_use]
    pub fn with_model_defaults(mut self, defaults: ModelDefaults) -> Self {
        self.model_defaults = defaults;
        self
    }

    #[must_use]
    pub fn executable_path(&self) -> &Path {
        &self.executable_path
    }

    pub(crate) fn host_env_home(&self) -> Option<&str> {
        self.host_env.as_ref().and_then(HostEnvironment::home)
    }

    pub(crate) fn mcp_token(&self) -> Option<&SecretValue> {
        self.mcp_token.as_ref()
    }

    #[must_use]
    pub fn expectation_for(&self, kind: RunKind) -> IsolationExpectation {
        match kind {
            RunKind::Analysis => IsolationExpectation::new(
                RunKind::Analysis,
                self.analysis_tools.clone(),
                Some(self.expected_mcp_server.clone()),
                self.allowed_builtin_plugins.clone(),
                self.allowed_cli_versions.clone(),
            ),
            RunKind::Collection => IsolationExpectation::new(
                RunKind::Collection,
                BTreeSet::from([String::from("WebSearch")]),
                None,
                self.allowed_builtin_plugins.clone(),
                self.allowed_cli_versions.clone(),
            ),
        }
    }

    #[must_use]
    pub fn expectation_for_spec(&self, spec: &RunSpec) -> IsolationExpectation {
        let base = self.expectation_for(spec.kind());
        let schema_attached = match spec.kind() {
            RunKind::Collection => self.collection_json_schema.as_deref(),
            RunKind::Analysis => self.briefing_schema_for(spec),
        };
        match schema_attached {
            Some(_) => base.with_structured_output(),
            None => base,
        }
    }

    pub fn preview_command_plan(
        &self,
        spec: &RunSpec,
        work_dir: &Path,
        mcp_config_path: &Path,
    ) -> Result<CommandPlan, CommandBuildError> {
        self.plan_with_token(spec, work_dir, mcp_config_path, self.mcp_token.as_ref())
    }

    fn plan_with_token(
        &self,
        spec: &RunSpec,
        work_dir: &Path,
        mcp_config_path: &Path,
        mcp_token: Option<&SecretValue>,
    ) -> Result<CommandPlan, CommandBuildError> {
        let model = self.model_defaults.resolve(spec.model());
        let input = CommandPlanInput {
            executable: &self.executable_path,
            work_dir,
            mcp_config_path,
            kind: spec.kind(),
            purpose: spec.purpose(),
            model: &model,
            effort: spec.effort(),
            expected_mcp_server: &self.expected_mcp_server,
            analysis_tools: &self.analysis_tools,
            collection_json_schema: self.collection_json_schema.as_deref(),
            host_env: self.host_env.as_ref(),
            mcp_token,
        };
        let built = match self.briefing_schema_for(spec) {
            Some(schema) => build_command_plan(&input)?.with_json_schema(schema)?,
            None => build_command_plan(&input)?,
        };
        let plan = match self.config_dir.get() {
            Some(dir) => built.with_config_dir(&dir),
            None => built,
        };
        Ok(match &self.sandbox {
            Some(layer) => plan.wrapped_in_sandbox(layer),
            None => plan,
        })
    }

    fn mcp_source_for<'a>(
        &'a self,
        kind: RunKind,
        attachment: Option<&'a RunMcpAttachment>,
    ) -> Result<McpConfigSource<'a>, CommandBuildError> {
        match kind {
            RunKind::Collection => {
                return match attachment {
                    Some(_) => Err(CommandBuildError::McpAttachedToCollection),
                    None => Ok(McpConfigSource::Empty),
                };
            }
            RunKind::Analysis => {}
        }
        if let Some(attached) = attachment {
            if attached.bridge().server_name() != self.expected_mcp_server {
                return Err(CommandBuildError::InvalidMcpServerName);
            }
            return Ok(McpConfigSource::Bridge(attached.bridge()));
        }
        if let Some(bridge) = self.mcp_bridge.as_ref() {
            if bridge.server_name() != self.expected_mcp_server {
                return Err(CommandBuildError::InvalidMcpServerName);
            }
            return Ok(McpConfigSource::Bridge(bridge));
        }
        if let Some(path) = self.mcp_config_path.as_deref() {
            return Ok(McpConfigSource::ExistingFile(path));
        }
        Err(CommandBuildError::MissingMcpConfigForAnalysis)
    }
}

pub const PREFLIGHT_MESSAGE: &str = "/usage";
pub const CLAUDE_WARM_MAX_AGE_SECONDS: u64 = 600_u64;
const PREFLIGHT_REAP_GRACE_MS: u64 = 250_u64;
const DEFAULT_PREFLIGHT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);
const NATURAL_EOF_REAP_GRACE_MS: u64 = 500_u64;
const MAX_BUFFERED_ECHO_EVENTS: usize = 8_usize;
const MAX_PREFLIGHT_DRAIN_LINES: usize = 16_usize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PreflightCancelState {
    Active,
    Cancelled,
}

struct PreflightCancelSlot {
    state: PreflightCancelState,
    target: Option<Arc<SharedChild>>,
}

#[derive(Clone)]
pub struct ClaudePreflightCancel {
    slot: Arc<std::sync::RwLock<PreflightCancelSlot>>,
}

impl Default for ClaudePreflightCancel {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for ClaudePreflightCancel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClaudePreflightCancel")
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

impl ClaudePreflightCancel {
    #[must_use]
    pub fn new() -> Self {
        Self {
            slot: Arc::new(std::sync::RwLock::new(PreflightCancelSlot {
                state: PreflightCancelState::Active,
                target: None,
            })),
        }
    }

    fn lock_slot(&self) -> std::sync::RwLockWriteGuard<'_, PreflightCancelSlot> {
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
            PreflightCancelState::Cancelled => true,
            PreflightCancelState::Active => false,
        }
    }

    pub fn cancel(&self) {
        let target = {
            let mut guard = self.lock_slot();
            guard.state = PreflightCancelState::Cancelled;
            guard.target.take()
        };
        if let Some(child) = target {
            child.cancel_and_kill_nonblocking();
        }
    }

    fn attach(&self, child: &Arc<SharedChild>) -> PreflightCancelState {
        let state = {
            let mut guard = self.lock_slot();
            match guard.state {
                PreflightCancelState::Cancelled => PreflightCancelState::Cancelled,
                PreflightCancelState::Active => {
                    guard.target = Some(Arc::clone(child));
                    PreflightCancelState::Active
                }
            }
        };
        match state {
            PreflightCancelState::Cancelled => child.cancel_and_kill_nonblocking(),
            PreflightCancelState::Active => {}
        }
        state
    }

    fn finish_if_active(&self) -> PreflightCancelState {
        let mut guard = self.lock_slot();
        guard.target = None;
        guard.state
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DropGuardMode {
    Armed,
    Disarmed,
}

struct PreflightDropGuard {
    cancel: ClaudePreflightCancel,
    mode: DropGuardMode,
}

impl PreflightDropGuard {
    const fn armed(cancel: ClaudePreflightCancel) -> Self {
        Self {
            cancel,
            mode: DropGuardMode::Armed,
        }
    }

    const fn disarm(&mut self) {
        self.mode = DropGuardMode::Disarmed;
    }
}

impl Drop for PreflightDropGuard {
    fn drop(&mut self) {
        match self.mode {
            DropGuardMode::Armed => self.cancel.cancel(),
            DropGuardMode::Disarmed => {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaudeWarmLiveness {
    Alive,
    Exited,
}

struct ClaudeWarmResources {
    shared: Arc<SharedChild>,
    stdin: std::process::ChildStdin,
    reader: BufReader<std::process::ChildStdout>,
    decoder: ClaudeEventDecoder,
    workspace: Arc<RunWorkspace>,
    record_cleanup: RecordCleanup,
    preflight_reap_grace_ms: u64,
}

struct ClaudeWarmInner {
    resources: Option<ClaudeWarmResources>,
}

impl ClaudeWarmInner {
    const fn new(resources: ClaudeWarmResources) -> Self {
        Self {
            resources: Some(resources),
        }
    }

    fn resources(&self) -> Option<&ClaudeWarmResources> {
        self.resources.as_ref()
    }

    fn resources_mut(&mut self) -> Option<&mut ClaudeWarmResources> {
        self.resources.as_mut()
    }

    fn liveness(&self) -> ChildLiveness {
        match self.resources.as_ref() {
            Some(resources) => resources.shared.check_liveness(),
            None => ChildLiveness::Exited,
        }
    }

    fn work_dir(&self) -> Option<&Path> {
        self.resources
            .as_ref()
            .map(|resources| resources.workspace.work_dir())
    }

    fn disarm_into_resources(mut self) -> Option<ClaudeWarmResources> {
        self.resources.take()
    }

    fn shutdown_blocking(mut self) {
        let Some(ClaudeWarmResources {
            shared,
            stdin,
            reader,
            workspace,
            record_cleanup,
            preflight_reap_grace_ms,
            ..
        }) = self.resources.take()
        else {
            return;
        };
        {
            let _closed_stdin = stdin;
            let _closed_reader = reader;
        }
        shared.send_terminate_blocking();
        let _reaped = shared.reap_with_grace_blocking(preflight_reap_grace_ms);
        workspace.cleanup();
        record_cleanup.run();
    }

    fn shutdown_on_drop(&mut self) {
        let Some(ClaudeWarmResources {
            shared,
            stdin,
            reader,
            workspace,
            record_cleanup,
            ..
        }) = self.resources.take()
        else {
            return;
        };
        {
            let _closed_stdin = stdin;
            let _closed_reader = reader;
        }
        let _reaped = shared.kill_and_reap_blocking();
        workspace.cleanup();
        record_cleanup.run();
    }
}

impl Drop for ClaudeWarmInner {
    fn drop(&mut self) {
        self.shutdown_on_drop();
    }
}

pub struct ClaudeWarmSession {
    inner: Option<Box<ClaudeWarmInner>>,
}

impl fmt::Debug for ClaudeWarmSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClaudeWarmSession")
            .field("active", &self.inner.is_some())
            .finish_non_exhaustive()
    }
}

impl ClaudeWarmSession {
    #[must_use]
    pub fn work_dir(&self) -> Option<&Path> {
        let inner = self.inner.as_ref()?;
        inner.work_dir()
    }

    #[must_use]
    pub fn liveness(&self) -> ClaudeWarmLiveness {
        let Some(inner) = &self.inner else {
            return ClaudeWarmLiveness::Exited;
        };
        match inner.liveness() {
            ChildLiveness::Alive => ClaudeWarmLiveness::Alive,
            ChildLiveness::Exited => ClaudeWarmLiveness::Exited,
        }
    }

    pub async fn shutdown(mut self) {
        let Some(inner) = self.inner.take() else {
            return;
        };
        if tokio::task::spawn_blocking(move || inner.shutdown_blocking())
            .await
            .is_err()
        {}
    }
}

impl Drop for ClaudeWarmSession {
    fn drop(&mut self) {
        if let Some(mut inner) = self.inner.take() {
            inner.shutdown_on_drop();
        }
    }
}

#[derive(Debug)]
pub enum ClaudeWarmOutcome {
    Ready(ClaudeWarmSession),
    Rejected(IsolationCheck),
}

static PROBE_SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1_u64);

pub struct ClaudeCodeProvider {
    config: ClaudeCodeConfig,
    active_runs: Arc<ActiveRunRegistry>,
    last_usage: Arc<Mutex<AiUsage>>,
    quota_tracker: Option<Arc<Mutex<QuotaTracker>>>,
    clock: Option<Arc<dyn Clock>>,
    last_cli_version: Arc<Mutex<Option<String>>>,
}

impl fmt::Debug for ClaudeCodeProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClaudeCodeProvider")
            .field("config", &self.config)
            .field("has_clock", &self.clock.is_some())
            .finish_non_exhaustive()
    }
}

impl ClaudeCodeProvider {
    #[must_use]
    pub fn new(config: ClaudeCodeConfig) -> Self {
        Self {
            config,
            active_runs: ActiveRunRegistry::new(),
            last_usage: Arc::new(Mutex::new(AiUsage::Unknown)),
            quota_tracker: None,
            clock: None,
            last_cli_version: Arc::new(Mutex::new(None)),
        }
    }

    #[must_use]
    pub fn with_clock_and_quota(mut self, clock: Arc<dyn Clock>, policy: QuotaPolicy) -> Self {
        self.clock = Some(clock);
        self.quota_tracker = Some(Arc::new(Mutex::new(QuotaTracker::new(policy))));
        self
    }

    pub async fn quota_tracker(&self) -> Option<QuotaTracker> {
        match &self.quota_tracker {
            Some(tracker) => Some(tracker.lock().await.clone()),
            None => None,
        }
    }

    #[must_use]
    pub const fn config(&self) -> &ClaudeCodeConfig {
        &self.config
    }

    pub async fn last_cli_version(&self) -> Option<String> {
        self.last_cli_version.lock().await.clone()
    }

    pub(crate) fn prepare_spawn(
        &self,
        spec: &RunSpec,
    ) -> Result<(RunWorkspace, SpawnSpec, TokenEnvInclusion), CommandBuildError> {
        self.prepare_spawn_with(spec, None)
    }

    fn prepare_spawn_with(
        &self,
        spec: &RunSpec,
        attachment: Option<&RunMcpAttachment>,
    ) -> Result<(RunWorkspace, SpawnSpec, TokenEnvInclusion), CommandBuildError> {
        let mcp_source = self.config.mcp_source_for(spec.kind(), attachment)?;
        let token_for_workspace = match (spec.kind(), attachment) {
            (RunKind::Analysis, Some(attached)) => Some(attached.token()),
            (RunKind::Analysis, None) => self.config.mcp_token.as_ref(),
            (RunKind::Collection, _) => None,
        };
        let workspace = prepare_run_workspace(
            &self.config.work_dir,
            spec.id(),
            mcp_source,
            token_for_workspace,
        )?;
        let plan = self.config.plan_with_token(
            spec,
            workspace.work_dir(),
            workspace.mcp_config_path(),
            token_for_workspace,
        )?;
        let (executable, args, work_dir, env, token_inclusion) = plan.into_parts();
        let spawn_spec = SpawnSpec {
            executable,
            args,
            work_dir,
            env,
        };
        Ok((workspace, spawn_spec, token_inclusion))
    }

    async fn spawn_stream(
        &self,
        spec: &RunSpec,
        prompt_text: Option<String>,
    ) -> Result<ClaudeEventStream, InformationError> {
        self.spawn_stream_with(spec, prompt_text, None).await
    }

    fn open_stream(
        &self,
        spec: &RunSpec,
        rx: mpsc::Receiver<ChannelMessage>,
        cancel_guard: ChildCancelGuard,
    ) -> ClaudeEventStream {
        ClaudeEventStream {
            rx,
            finished: StreamState::Open,
            reply: match self.config.briefing_schema_for(spec) {
                Some(_) => ReplyShape::Schema(String::new()),
                None => ReplyShape::Streamed,
            },
            structured_output: None,
            observations: Vec::new(),
            failure: None,
            _cancel_guard: cancel_guard,
        }
    }

    async fn spawn_stream_with(
        &self,
        spec: &RunSpec,
        prompt_text: Option<String>,
        mut attachment: Option<RunMcpAttachment>,
    ) -> Result<ClaudeEventStream, InformationError> {
        let (raw_workspace, spawn_spec, token_inclusion) = self
            .prepare_spawn_with(spec, attachment.as_ref())
            .map_err(CommandBuildError::to_information_error)?;
        let token_for_child = match (token_inclusion, attachment.as_ref()) {
            (TokenEnvInclusion::Included, Some(attached)) => Some(attached.token()),
            (TokenEnvInclusion::Included, None) => self.config.mcp_token.as_ref(),
            (TokenEnvInclusion::Omitted, _) => None,
        };
        let spawned = spawn_isolated_child(&spawn_spec, token_for_child)
            .map_err(|_error| InformationError::Unavailable(ResetTime::NotProvided))?;
        if let Some(notice) = attachment.as_mut().and_then(RunMcpAttachment::take_notice) {
            notice.notify(spawned.pid);
        }
        let run_id_key = String::from(spec.id().as_str());
        self.active_runs
            .register(run_id_key.clone(), Arc::clone(&spawned.shared))
            .await;
        let (tx, rx) = mpsc::channel(EVENT_CHANNEL_CAPACITY);
        let cancel_guard = ChildCancelGuard::new(Arc::clone(&spawned.shared));
        let shared_for_fallback = Arc::clone(&spawned.shared);
        let workspace = Arc::new(raw_workspace);
        let record_cleanup = RecordCleanup::new(self.config.cli_projects_dir(), &workspace);
        let workspace_for_fallback = Arc::clone(&workspace);
        let cleanup_for_fallback = record_cleanup.clone();
        let reader_ctx = ReaderContext {
            run_id: run_id_key,
            shared: spawned.shared,
            stdin: spawned.stdin,
            stdout: spawned.stdout,
            prompt_text,
            expectation: self.config.expectation_for_spec(spec),
            active_runs: Arc::clone(&self.active_runs),
            last_usage: Arc::clone(&self.last_usage),
            quota_tracker: self.quota_tracker.as_ref().map(Arc::clone),
            clock: self.clock.as_ref().map(Arc::clone),
            last_cli_version: Arc::clone(&self.last_cli_version),
            tx,
            record_cleanup,
            workspace,
            preflight_reap_grace_ms: self.config.preflight_reap_grace_ms,
        };
        let spawned_thread = std::thread::Builder::new()
            .name(String::from("claude-stream-reader"))
            .spawn(move || run_reader_loop(reader_ctx));
        if spawned_thread.is_err() {
            cleanup_failed_reader_spawn(
                &shared_for_fallback,
                &self.active_runs,
                spec.id().as_str(),
                workspace_for_fallback,
                cleanup_for_fallback,
            )
            .await;
            return Err(InformationError::Unavailable(ResetTime::NotProvided));
        }
        Ok(self.open_stream(spec, rx, cancel_guard))
    }

    pub async fn run_attached(
        &self,
        spec: RunSpec,
        attachment: RunMcpAttachment,
    ) -> Result<ClaudeEventStream, InformationError> {
        let prompt_text = format_run_input(spec.input());
        self.spawn_stream_with(&spec, Some(prompt_text), Some(attachment))
            .await
    }

    pub async fn resume_attached(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
        attachment: RunMcpAttachment,
    ) -> Result<ClaudeEventStream, InformationError> {
        let prompt_text = format_resumed_prompt(&history, &message);
        self.spawn_stream_with(&spec, Some(prompt_text), Some(attachment))
            .await
    }

    pub async fn verify_isolation_attached(
        &self,
        attachment: RunMcpAttachment,
    ) -> Result<IsolationCheck, InformationError> {
        self.probe_isolation(RunKind::Analysis, Some(attachment))
            .await
    }

    pub async fn prewarm_chat_attached(
        &self,
        spec: &RunSpec,
        attachment: RunMcpAttachment,
    ) -> Result<ClaudeWarmOutcome, InformationError> {
        self.prewarm_chat_attached_with_cancel(spec, attachment, ClaudePreflightCancel::new())
            .await
    }

    fn spawn_warm_preflight_child(
        &self,
        spec: &RunSpec,
        attachment: &mut RunMcpAttachment,
        cancel: &ClaudePreflightCancel,
    ) -> Result<WarmPreflightInput, InformationError> {
        let (raw_workspace, spawn_spec, token_inclusion) = self
            .prepare_spawn_with(spec, Some(attachment))
            .map_err(CommandBuildError::to_information_error)?;
        let workspace = Arc::new(raw_workspace);
        let record_cleanup = RecordCleanup::new(self.config.cli_projects_dir(), &workspace);
        if cancel.is_cancelled() {
            workspace.cleanup();
            record_cleanup.run();
            return Err(InformationError::Unavailable(ResetTime::NotProvided));
        }
        let token_for_child = match token_inclusion {
            TokenEnvInclusion::Included => Some(attachment.token()),
            TokenEnvInclusion::Omitted => None,
        };
        let spawned = spawn_isolated_child(&spawn_spec, token_for_child)
            .map_err(|_error| InformationError::Unavailable(ResetTime::NotProvided))?;
        if let Some(notice) = attachment.take_notice() {
            notice.notify(spawned.pid);
        }
        match cancel.attach(&spawned.shared) {
            PreflightCancelState::Active => Ok(WarmPreflightInput {
                shared: spawned.shared,
                stdin: spawned.stdin,
                stdout: spawned.stdout,
                expectation: self.config.expectation_for(RunKind::Analysis),
                workspace,
                record_cleanup,
                last_cli_version: Arc::clone(&self.last_cli_version),
                preflight_reap_grace_ms: self.config.preflight_reap_grace_ms,
            }),
            PreflightCancelState::Cancelled => {
                reap_then_clean_up(&spawned.shared, workspace, record_cleanup);
                Err(InformationError::Unavailable(ResetTime::NotProvided))
            }
        }
    }

    pub async fn prewarm_chat_attached_with_cancel(
        &self,
        spec: &RunSpec,
        mut attachment: RunMcpAttachment,
        cancel: ClaudePreflightCancel,
    ) -> Result<ClaudeWarmOutcome, InformationError> {
        match spec.kind() {
            RunKind::Analysis => {}
            RunKind::Collection => {
                return Err(InformationError::InvalidResponse(
                    ResponseMismatch::Validation,
                ));
            }
        }
        if cancel.is_cancelled() {
            return Err(InformationError::Unavailable(ResetTime::NotProvided));
        }
        let input = self.spawn_warm_preflight_child(spec, &mut attachment, &cancel)?;
        let cancel_for_blocking = cancel.clone();
        let mut drop_guard = PreflightDropGuard::armed(cancel.clone());
        let mut join_handle = tokio::task::spawn_blocking(move || {
            complete_warm_preflight(input, &cancel_for_blocking)
        });
        let outcome =
            match tokio::time::timeout(self.config.preflight_timeout, &mut join_handle).await {
                Ok(joined) => {
                    joined.map_err(|_join| InformationError::Unavailable(ResetTime::NotProvided))?
                }
                Err(_elapsed) => {
                    cancel.cancel();
                    let _finished = join_handle.await;
                    Err(InformationError::Unavailable(ResetTime::NotProvided))
                }
            };
        drop_guard.disarm();
        outcome
    }

    pub async fn send_on_warm(
        &self,
        mut warm: ClaudeWarmSession,
        spec: &RunSpec,
        history: &ChatHistory,
        message: &UntrustedText,
    ) -> Result<ClaudeEventStream, InformationError> {
        let Some(inner) = warm.inner.take().map(|boxed| *boxed) else {
            return Err(InformationError::Unavailable(ResetTime::NotProvided));
        };
        match inner.liveness() {
            ChildLiveness::Alive => {}
            ChildLiveness::Exited => {
                let _done = tokio::task::spawn_blocking(move || inner.shutdown_blocking()).await;
                return Err(InformationError::Unavailable(ResetTime::NotProvided));
            }
        }
        let prompt_text = if history.messages().is_empty() {
            format_run_input(spec.input())
        } else {
            format_resumed_prompt(history, message)
        };
        let written = tokio::task::spawn_blocking(move || {
            let mut held = inner;
            let Some(resources) = held.resources_mut() else {
                return Err(InformationError::Unavailable(ResetTime::NotProvided));
            };
            if write_user_message_line(&mut resources.stdin, &prompt_text).is_err() {
                held.shutdown_blocking();
                return Err(InformationError::Unavailable(ResetTime::NotProvided));
            }
            Ok(held)
        })
        .await
        .map_err(|_join| InformationError::Unavailable(ResetTime::NotProvided))??;
        self.start_warm_reader_stream(spec, written).await
    }

    async fn start_warm_reader_stream(
        &self,
        spec: &RunSpec,
        written: ClaudeWarmInner,
    ) -> Result<ClaudeEventStream, InformationError> {
        let Some(resources) = written.resources() else {
            return Err(InformationError::Unavailable(ResetTime::NotProvided));
        };
        let run_id_key = String::from(spec.id().as_str());
        let shared = Arc::clone(&resources.shared);
        let workspace_for_fallback = Arc::clone(&resources.workspace);
        let cleanup_for_fallback = resources.record_cleanup.clone();
        self.active_runs
            .register(run_id_key.clone(), Arc::clone(&shared))
            .await;
        let (tx, rx) = mpsc::channel(EVENT_CHANNEL_CAPACITY);
        let cancel_guard = ChildCancelGuard::new(Arc::clone(&shared));
        let warm_ctx = WarmReaderContext {
            run_id: run_id_key,
            inner: written,
            active_runs: Arc::clone(&self.active_runs),
            last_usage: Arc::clone(&self.last_usage),
            quota_tracker: self.quota_tracker.as_ref().map(Arc::clone),
            clock: self.clock.as_ref().map(Arc::clone),
            tx,
        };
        let spawned_thread = std::thread::Builder::new()
            .name(String::from("claude-warm-stream-reader"))
            .spawn(move || run_warm_reader_loop(warm_ctx));
        if spawned_thread.is_err() {
            cleanup_failed_reader_spawn(
                &shared,
                &self.active_runs,
                spec.id().as_str(),
                workspace_for_fallback,
                cleanup_for_fallback,
            )
            .await;
            return Err(InformationError::Unavailable(ResetTime::NotProvided));
        }
        Ok(self.open_stream(spec, rx, cancel_guard))
    }

    async fn probe_isolation(
        &self,
        kind: RunKind,
        attachment: Option<RunMcpAttachment>,
    ) -> Result<IsolationCheck, InformationError> {
        let seq = PROBE_SEQUENCE.fetch_add(1_u64, std::sync::atomic::Ordering::Relaxed);
        let probe_id = AiRunId::try_new(&format!("isolation-probe-{seq}"))
            .map_err(|_error| InformationError::InvalidResponse(ResponseMismatch::Validation))?;
        let prompt = application::AnalysisPrompt::try_new(PREFLIGHT_MESSAGE)
            .map_err(|_error| InformationError::InvalidResponse(ResponseMismatch::Validation))?;
        let (input, purpose) = match kind {
            RunKind::Analysis => (RunInput::Analysis(prompt), application::RunPurpose::Chat),
            RunKind::Collection => (
                RunInput::Collection(CollectionQuery::CodeTopics {
                    instruments: Vec::new(),
                    topics: Vec::new(),
                }),
                application::RunPurpose::WebCollection,
            ),
        };
        let probe_spec = RunSpec::new(
            probe_id,
            input,
            ModelSelection::Default,
            ReasoningEffort::Default,
            purpose,
        );
        let mut stream = self
            .spawn_stream_with(&probe_spec, None, attachment)
            .await?;
        let Some(AiEvent::IsolationChecked(check)) = stream.next().await? else {
            return Err(InformationError::InvalidResponse(
                ResponseMismatch::Validation,
            ));
        };
        while stream.next().await?.is_some() {}
        Ok(check)
    }
}

impl AiProvider for ClaudeCodeProvider {
    type Stream = ClaudeEventStream;

    async fn run(&self, spec: RunSpec) -> Result<Self::Stream, InformationError> {
        let prompt_text = format_run_input(spec.input());
        self.spawn_stream(&spec, Some(prompt_text)).await
    }

    async fn resume(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
    ) -> Result<Self::Stream, InformationError> {
        let prompt_text = format_resumed_prompt(&history, &message);
        self.spawn_stream(&spec, Some(prompt_text)).await
    }

    async fn usage(&self) -> Result<AiUsage, InformationError> {
        if let (Some(tracker), Some(clock)) = (&self.quota_tracker, &self.clock) {
            let mut guard = tracker.lock().await;
            return Ok(guard.current_usage(clock.now()));
        }
        let guard = self.last_usage.lock().await;
        Ok(*guard)
    }

    async fn interrupt(&self, run: &AiRunId) -> Result<(), InformationError> {
        let _signaled = self.active_runs.interrupt(run.as_str()).await;
        Ok(())
    }

    async fn verify_isolation(&self, kind: RunKind) -> Result<IsolationCheck, InformationError> {
        self.probe_isolation(kind, None).await
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StreamItem {
    End,
    Error(InformationError),
    Failed(InformationError, StreamFailure),
    Unreadable(StreamFailure),
}

#[derive(Debug)]
enum ChannelMessage {
    Event(AiEvent),
    Structured(serde_json::Value),
    Observations(Vec<application::SearchObservation>),
    Control(StreamItem),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StreamState {
    Open,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ReplyShape {
    Streamed,
    Schema(String),
    Delivered,
}

pub struct ClaudeEventStream {
    rx: mpsc::Receiver<ChannelMessage>,
    finished: StreamState,
    reply: ReplyShape,
    structured_output: Option<serde_json::Value>,
    observations: Vec<application::SearchObservation>,
    failure: Option<StreamFailure>,
    _cancel_guard: ChildCancelGuard,
}

impl fmt::Debug for ClaudeEventStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClaudeEventStream")
            .field("finished", &self.finished)
            .field("has_structured_output", &self.structured_output.is_some())
            .finish_non_exhaustive()
    }
}

impl ClaudeEventStream {
    #[must_use]
    pub const fn structured_output(&self) -> Option<&serde_json::Value> {
        self.structured_output.as_ref()
    }

    fn schema_reply(&mut self) -> Result<Option<AiEvent>, InformationError> {
        let written = match &self.reply {
            ReplyShape::Schema(written) => written.clone(),
            ReplyShape::Streamed | ReplyShape::Delivered => return Ok(None),
        };
        self.reply = ReplyShape::Delivered;
        let reply = match self.structured_output.as_ref() {
            Some(value) => serde_json::to_string(value).map_err(|_error| {
                InformationError::InvalidResponse(ResponseMismatch::Validation)
            })?,
            None => written,
        };
        if reply.is_empty() {
            return Ok(None);
        }
        UntrustedText::try_new(&reply)
            .map(|text| Some(AiEvent::TextDelta(text)))
            .map_err(|_error| InformationError::InvalidResponse(ResponseMismatch::Validation))
    }
}

impl AiEventStream for ClaudeEventStream {
    fn search_observations(&self) -> &[application::SearchObservation] {
        &self.observations
    }
    fn stream_failure(&self) -> Option<StreamFailure> {
        self.failure
    }
    async fn next(&mut self) -> Result<Option<AiEvent>, InformationError> {
        loop {
            if self.finished == StreamState::Closed {
                return Ok(None);
            }
            match self.rx.recv().await {
                Some(ChannelMessage::Event(AiEvent::TextDelta(text))) => match &mut self.reply {
                    ReplyShape::Schema(written) => written.push_str(text.as_untrusted_str()),
                    ReplyShape::Streamed | ReplyShape::Delivered => {
                        return Ok(Some(AiEvent::TextDelta(text)));
                    }
                },
                Some(ChannelMessage::Event(event)) => return Ok(Some(event)),
                Some(ChannelMessage::Observations(items)) => {
                    self.observations.extend(
                        items
                            .into_iter()
                            .take(20_usize.saturating_sub(self.observations.len())),
                    );
                }
                Some(ChannelMessage::Structured(value)) => {
                    self.structured_output = Some(value);
                }
                Some(ChannelMessage::Control(StreamItem::End)) | None => {
                    self.finished = StreamState::Closed;
                    return self.schema_reply();
                }
                Some(ChannelMessage::Control(StreamItem::Error(error))) => {
                    self.finished = StreamState::Closed;
                    return Err(error);
                }
                Some(ChannelMessage::Control(StreamItem::Failed(error, failure))) => {
                    self.finished = StreamState::Closed;
                    self.failure = Some(failure);
                    return Err(error);
                }
                Some(ChannelMessage::Control(StreamItem::Unreadable(failure))) => {
                    self.finished = StreamState::Closed;
                    self.failure = Some(failure);
                    return Err(unreadable_stream_error(failure));
                }
            }
        }
    }
}

const fn matches_rejected(event: &AiEvent) -> bool {
    match event {
        AiEvent::IsolationChecked(IsolationCheck::Rejected(_)) => true,
        AiEvent::IsolationChecked(IsolationCheck::Passed)
        | AiEvent::TextDelta(_)
        | AiEvent::ToolCall { .. }
        | AiEvent::WebSearch { .. }
        | AiEvent::TokenUsage(_)
        | AiEvent::Quota(_)
        | AiEvent::RateLimited { .. }
        | AiEvent::ModelRerouted(_)
        | AiEvent::ActualModel(_)
        | AiEvent::McpUnavailable
        | AiEvent::Unknown(_) => false,
    }
}

struct ReaderContext {
    run_id: String,
    shared: Arc<SharedChild>,
    stdin: std::process::ChildStdin,
    stdout: std::process::ChildStdout,
    prompt_text: Option<String>,
    expectation: IsolationExpectation,
    active_runs: Arc<ActiveRunRegistry>,
    last_usage: Arc<Mutex<AiUsage>>,
    quota_tracker: Option<Arc<Mutex<QuotaTracker>>>,
    clock: Option<Arc<dyn Clock>>,
    last_cli_version: Arc<Mutex<Option<String>>>,
    tx: mpsc::Sender<ChannelMessage>,
    record_cleanup: RecordCleanup,
    workspace: Arc<RunWorkspace>,
    preflight_reap_grace_ms: u64,
}

#[derive(Clone)]
struct RecordCleanup {
    projects_dir: Option<PathBuf>,
    work_dirs: Vec<PathBuf>,
}

impl RecordCleanup {
    fn new(projects_dir: Option<PathBuf>, workspace: &RunWorkspace) -> Self {
        let declared = workspace.work_dir().to_path_buf();
        let mut work_dirs = vec![declared.clone()];
        if let Ok(resolved) = std::fs::canonicalize(&declared)
            && resolved != declared
        {
            work_dirs.push(resolved);
        }
        Self {
            projects_dir,
            work_dirs,
        }
    }

    fn run(&self) {
        if let Some(dir) = &self.projects_dir {
            let _outcome = crate::chat_session::cleanup_cli_project_records(dir, &self.work_dirs);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StdinRelease {
    Keep,
    Close,
}

pub(crate) const fn stdin_release_after_line(
    line_kind: DecodedLineKind,
    preflight_result: PreflightZeroSeen,
) -> StdinRelease {
    match (line_kind, preflight_result) {
        (DecodedLineKind::Result, PreflightZeroSeen::No) => StdinRelease::Close,
        (DecodedLineKind::Result, PreflightZeroSeen::Yes) | (DecodedLineKind::Other, _) => {
            StdinRelease::Keep
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RateLimitSeen {
    No,
    Yes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StopReason {
    NaturalEof,
    PreflightCompleted,
    Rejected,
    DecodeError(InformationError),
    Unreadable(StreamFailure),
    ReceiverClosed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RealTurnSeen {
    No,
    Yes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PreflightZeroSeen {
    No,
    Yes,
}

enum EchoFilterState {
    Watching {
        buffered: Vec<AiEvent>,
    },
    PassedThrough {
        saw_preflight_zero: PreflightZeroSeen,
        real_turn: RealTurnSeen,
    },
}

struct StreamSinks<'a> {
    shared: &'a SharedChild,
    last_usage: &'a Mutex<AiUsage>,
    quota_tracker: Option<&'a Mutex<QuotaTracker>>,
    clock: Option<&'a dyn Clock>,
    tx: &'a mpsc::Sender<ChannelMessage>,
    rate_limit_seen: &'a mut RateLimitSeen,
}

fn run_reader_loop(mut ctx: ReaderContext) {
    let mut decoder = ClaudeEventDecoder::new(ctx.expectation);
    let mut reader = BufReader::new(ctx.stdout);
    let mut rate_limit_seen = RateLimitSeen::No;
    let preflight_stop = run_preflight_turn(
        &mut ctx.stdin,
        &mut reader,
        &mut decoder,
        &ctx.last_cli_version,
        &ctx.tx,
    );
    let stop = match preflight_stop {
        PreflightOutcome::Passed => {
            let mut sinks = StreamSinks {
                shared: &ctx.shared,
                last_usage: &ctx.last_usage,
                quota_tracker: ctx.quota_tracker.as_deref(),
                clock: ctx.clock.as_deref(),
                tx: &ctx.tx,
                rate_limit_seen: &mut rate_limit_seen,
            };
            continue_after_preflight(
                ctx.stdin,
                ctx.prompt_text,
                &mut reader,
                &mut decoder,
                &mut sinks,
            )
        }
        PreflightOutcome::Stop(reason) => {
            let _closed_stdin = ctx.stdin;
            reason
        }
    };
    {
        let _closed_reader = reader;
    }
    let reap = reap_for_stop(&ctx.shared, stop, ctx.preflight_reap_grace_ms);
    let interrupted = if ctx.shared.was_interrupted() {
        InterruptState::Interrupted
    } else {
        InterruptState::NotInterrupted
    };
    ctx.active_runs.unregister_blocking(&ctx.run_id);
    ctx.workspace.cleanup();
    ctx.record_cleanup.run();
    finalize_stream(
        stop,
        decoder,
        FinalizeStatus {
            reap,
            rate_limit_seen,
            interrupted,
        },
        &ctx.tx,
    );
}

fn reap_for_stop(shared: &SharedChild, stop: StopReason, preflight_grace_ms: u64) -> GraceReap {
    match stop {
        StopReason::NaturalEof => {
            shared.reap_with_grace_reported_blocking(NATURAL_EOF_REAP_GRACE_MS)
        }
        StopReason::PreflightCompleted | StopReason::Rejected => {
            shared.reap_with_grace_reported_blocking(preflight_grace_ms)
        }
        StopReason::DecodeError(_) | StopReason::Unreadable(_) | StopReason::ReceiverClosed => {
            GraceReap::Killed(shared.force_kill_and_reap_blocking())
        }
    }
}

enum PreflightOutcome {
    Passed,
    Stop(StopReason),
}

fn run_preflight_turn(
    stdin: &mut std::process::ChildStdin,
    reader: &mut BufReader<std::process::ChildStdout>,
    decoder: &mut ClaudeEventDecoder,
    last_cli_version: &Mutex<Option<String>>,
    tx: &mpsc::Sender<ChannelMessage>,
) -> PreflightOutcome {
    if let Err(error) = write_user_message_line(stdin, PREFLIGHT_MESSAGE)
        && error.kind() != std::io::ErrorKind::BrokenPipe
    {
        return PreflightOutcome::Stop(StopReason::DecodeError(InformationError::Unavailable(
            ResetTime::NotProvided,
        )));
    }
    let maybe_line = match map_line_read_failure(read_bounded_line(reader)) {
        Ok(line) => line,
        Err(error) => {
            return PreflightOutcome::Stop(StopReason::Unreadable(error.failure()));
        }
    };
    let Some(line) = maybe_line else {
        return PreflightOutcome::Stop(StopReason::Unreadable(StreamFailure::new(
            StreamFailureKind::MissingReply,
        )));
    };
    let events = match decoder.decode_line(&line) {
        Ok(items) => items,
        Err(error) => {
            return PreflightOutcome::Stop(StopReason::Unreadable(error.failure()));
        }
    };
    if let Some(version) = decoder.last_cli_version() {
        *last_cli_version.blocking_lock() = Some(String::from(version));
    }
    let Some(first) = events.into_iter().next() else {
        return PreflightOutcome::Stop(StopReason::Unreadable(StreamFailure::new(
            StreamFailureKind::PreflightMismatch,
        )));
    };
    let AiEvent::IsolationChecked(check) = &first else {
        return PreflightOutcome::Stop(StopReason::Unreadable(StreamFailure::new(
            StreamFailureKind::PreflightMismatch,
        )));
    };
    let outcome_check = *check;
    if tx.blocking_send(ChannelMessage::Event(first)).is_err() {
        return PreflightOutcome::Stop(StopReason::ReceiverClosed);
    }
    match outcome_check {
        IsolationCheck::Passed => PreflightOutcome::Passed,
        IsolationCheck::Rejected(_) => PreflightOutcome::Stop(StopReason::Rejected),
    }
}

fn continue_after_preflight(
    mut stdin: std::process::ChildStdin,
    prompt_text: Option<String>,
    reader: &mut BufReader<std::process::ChildStdout>,
    decoder: &mut ClaudeEventDecoder,
    sinks: &mut StreamSinks<'_>,
) -> StopReason {
    let Some(real_prompt) = prompt_text else {
        let _closed_stdin = stdin;
        return StopReason::PreflightCompleted;
    };
    if let Err(error) = write_user_message_line(&mut stdin, &real_prompt)
        && error.kind() != std::io::ErrorKind::BrokenPipe
    {
        let _closed_stdin = stdin;
        return StopReason::DecodeError(InformationError::Unavailable(ResetTime::NotProvided));
    }
    decode_stdout_loop(Some(stdin), reader, decoder, sinks)
}

struct WarmPreflightInput {
    shared: Arc<SharedChild>,
    stdin: std::process::ChildStdin,
    stdout: std::process::ChildStdout,
    expectation: IsolationExpectation,
    workspace: Arc<RunWorkspace>,
    record_cleanup: RecordCleanup,
    last_cli_version: Arc<Mutex<Option<String>>>,
    preflight_reap_grace_ms: u64,
}

async fn cleanup_failed_reader_spawn(
    shared: &Arc<SharedChild>,
    active_runs: &ActiveRunRegistry,
    run_id: &str,
    workspace: Arc<RunWorkspace>,
    record_cleanup: RecordCleanup,
) {
    active_runs.unregister(run_id).await;
    reap_then_clean_up(shared, workspace, record_cleanup);
}

fn reap_then_clean_up(
    shared: &Arc<SharedChild>,
    workspace: Arc<RunWorkspace>,
    record_cleanup: RecordCleanup,
) {
    shared.kill_reap_then(move || {
        workspace.cleanup();
        record_cleanup.run();
    });
}

fn shutdown_preflight_inner(mut inner: ClaudeWarmInner, cancel: &ClaudePreflightCancel) {
    match cancel.finish_if_active() {
        PreflightCancelState::Cancelled => inner.shutdown_on_drop(),
        PreflightCancelState::Active => inner.shutdown_blocking(),
    }
}

fn read_warm_init_check(
    resources: &mut ClaudeWarmResources,
    last_cli_version: &Mutex<Option<String>>,
    cancel: &ClaudePreflightCancel,
) -> Result<IsolationCheck, InformationError> {
    if write_user_message_line(&mut resources.stdin, PREFLIGHT_MESSAGE).is_err() {
        return Err(InformationError::Unavailable(ResetTime::NotProvided));
    }
    let Ok(Some(init_line)) = map_line_read_failure(read_bounded_line(&mut resources.reader))
    else {
        return Err(if cancel.is_cancelled() {
            InformationError::Unavailable(ResetTime::NotProvided)
        } else {
            InformationError::InvalidResponse(ResponseMismatch::Validation)
        });
    };
    let init_events = resources
        .decoder
        .decode_line(&init_line)
        .map_err(|error| error.to_information_error())?;
    if let Some(version) = resources.decoder.last_cli_version() {
        *last_cli_version.blocking_lock() = Some(String::from(version));
    }
    let Some(AiEvent::IsolationChecked(check)) = init_events.into_iter().next() else {
        return Err(InformationError::InvalidResponse(
            ResponseMismatch::Validation,
        ));
    };
    Ok(check)
}

fn complete_warm_preflight(
    input: WarmPreflightInput,
    cancel: &ClaudePreflightCancel,
) -> Result<ClaudeWarmOutcome, InformationError> {
    let last_cli_version = input.last_cli_version;
    let mut inner = ClaudeWarmInner::new(ClaudeWarmResources {
        shared: input.shared,
        stdin: input.stdin,
        reader: BufReader::new(input.stdout),
        decoder: ClaudeEventDecoder::new(input.expectation),
        workspace: input.workspace,
        record_cleanup: input.record_cleanup,
        preflight_reap_grace_ms: input.preflight_reap_grace_ms,
    });
    let check = match inner
        .resources_mut()
        .ok_or(InformationError::Unavailable(ResetTime::NotProvided))
        .and_then(|res| read_warm_init_check(res, &last_cli_version, cancel))
    {
        Ok(check) => check,
        Err(error) => {
            shutdown_preflight_inner(inner, cancel);
            return Err(error);
        }
    };
    match check {
        IsolationCheck::Passed => {}
        IsolationCheck::Rejected(failure) => {
            shutdown_preflight_inner(inner, cancel);
            return Ok(ClaudeWarmOutcome::Rejected(IsolationCheck::Rejected(
                failure,
            )));
        }
    }
    let drain_result = inner
        .resources_mut()
        .ok_or(InformationError::Unavailable(ResetTime::NotProvided))
        .and_then(|res| drain_warm_preflight_zero_result(&mut res.reader, &mut res.decoder));
    if drain_result.is_err() {
        let error = if cancel.is_cancelled() {
            InformationError::Unavailable(ResetTime::NotProvided)
        } else {
            InformationError::InvalidResponse(ResponseMismatch::Validation)
        };
        shutdown_preflight_inner(inner, cancel);
        return Err(error);
    }
    finalize_warm_preflight(inner, cancel)
}

fn finalize_warm_preflight(
    mut inner: ClaudeWarmInner,
    cancel: &ClaudePreflightCancel,
) -> Result<ClaudeWarmOutcome, InformationError> {
    match inner.liveness() {
        ChildLiveness::Alive => {}
        ChildLiveness::Exited => {
            shutdown_preflight_inner(inner, cancel);
            return Err(InformationError::Unavailable(ResetTime::NotProvided));
        }
    }
    match cancel.finish_if_active() {
        PreflightCancelState::Cancelled => {
            inner.shutdown_on_drop();
            Err(InformationError::Unavailable(ResetTime::NotProvided))
        }
        PreflightCancelState::Active => Ok(ClaudeWarmOutcome::Ready(ClaudeWarmSession {
            inner: Some(Box::new(inner)),
        })),
    }
}

fn drain_warm_preflight_zero_result(
    reader: &mut BufReader<std::process::ChildStdout>,
    decoder: &mut ClaudeEventDecoder,
) -> Result<(), InformationError> {
    for _step in 0_usize..MAX_PREFLIGHT_DRAIN_LINES {
        let line = map_line_read_failure(read_bounded_line(reader))
            .map_err(|error| error.to_information_error())?
            .ok_or(InformationError::InvalidResponse(
                ResponseMismatch::Validation,
            ))?;
        let events = decoder
            .decode_line(&line)
            .map_err(|error| error.to_information_error())?;
        match decoder.last_line_kind() {
            DecodedLineKind::Result => {
                return if is_zero_preflight_result(
                    decoder.last_line_kind(),
                    decoder.last_result_num_turns(),
                    &events,
                ) {
                    Ok(())
                } else {
                    Err(InformationError::InvalidResponse(
                        ResponseMismatch::Validation,
                    ))
                };
            }
            DecodedLineKind::Other => {}
        }
    }
    Err(InformationError::InvalidResponse(
        ResponseMismatch::Validation,
    ))
}

struct WarmReaderContext {
    run_id: String,
    inner: ClaudeWarmInner,
    active_runs: Arc<ActiveRunRegistry>,
    last_usage: Arc<Mutex<AiUsage>>,
    quota_tracker: Option<Arc<Mutex<QuotaTracker>>>,
    clock: Option<Arc<dyn Clock>>,
    tx: mpsc::Sender<ChannelMessage>,
}

fn run_warm_reader_loop(ctx: WarmReaderContext) {
    let Some(resources) = ctx.inner.disarm_into_resources() else {
        ctx.active_runs.unregister_blocking(&ctx.run_id);
        return;
    };
    let ClaudeWarmResources {
        shared,
        stdin,
        mut reader,
        mut decoder,
        workspace,
        record_cleanup,
        preflight_reap_grace_ms,
    } = resources;
    let mut rate_limit_seen = RateLimitSeen::No;
    let mut sinks = StreamSinks {
        shared: &shared,
        last_usage: &ctx.last_usage,
        quota_tracker: ctx.quota_tracker.as_deref(),
        clock: ctx.clock.as_deref(),
        tx: &ctx.tx,
        rate_limit_seen: &mut rate_limit_seen,
    };
    let stop = decode_stdout_loop_with_filter(
        Some(stdin),
        &mut reader,
        &mut decoder,
        &mut sinks,
        EchoFilterState::PassedThrough {
            saw_preflight_zero: PreflightZeroSeen::Yes,
            real_turn: RealTurnSeen::No,
        },
    );
    {
        let _closed_reader = reader;
    }
    let reap = reap_for_stop(&shared, stop, preflight_reap_grace_ms);
    let interrupted = if shared.was_interrupted() {
        InterruptState::Interrupted
    } else {
        InterruptState::NotInterrupted
    };
    ctx.active_runs.unregister_blocking(&ctx.run_id);
    workspace.cleanup();
    record_cleanup.run();
    finalize_stream(
        stop,
        decoder,
        FinalizeStatus {
            reap,
            rate_limit_seen,
            interrupted,
        },
        &ctx.tx,
    );
}

fn decode_stdout_loop(
    held_stdin: Option<std::process::ChildStdin>,
    reader: &mut BufReader<std::process::ChildStdout>,
    decoder: &mut ClaudeEventDecoder,
    sinks: &mut StreamSinks<'_>,
) -> StopReason {
    decode_stdout_loop_with_filter(
        held_stdin,
        reader,
        decoder,
        sinks,
        EchoFilterState::Watching {
            buffered: Vec::new(),
        },
    )
}

fn decode_stdout_loop_with_filter(
    mut held_stdin: Option<std::process::ChildStdin>,
    reader: &mut BufReader<std::process::ChildStdout>,
    decoder: &mut ClaudeEventDecoder,
    sinks: &mut StreamSinks<'_>,
    mut filter: EchoFilterState,
) -> StopReason {
    loop {
        let maybe_line = match map_line_read_failure(read_bounded_line(reader)) {
            Ok(line) => line,
            Err(error) => return StopReason::Unreadable(error.failure()),
        };
        let Some(line) = maybe_line else {
            return finish_echo_filter_on_eof(filter, sinks);
        };
        let events = match decoder.decode_line(&line) {
            Ok(items) => items,
            Err(error) => return StopReason::Unreadable(error.failure()),
        };
        let preflight_result = match &filter {
            EchoFilterState::Watching { .. }
                if is_zero_preflight_result(
                    decoder.last_line_kind(),
                    decoder.last_result_num_turns(),
                    &events,
                ) =>
            {
                PreflightZeroSeen::Yes
            }
            EchoFilterState::Watching { .. } | EchoFilterState::PassedThrough { .. } => {
                PreflightZeroSeen::No
            }
        };
        if stdin_release_after_line(decoder.last_line_kind(), preflight_result)
            == StdinRelease::Close
        {
            let _closed_stdin = held_stdin.take();
        }
        if let Some(stop) = process_decoded_line(
            &mut filter,
            events,
            decoder.last_line_kind(),
            decoder.last_result_num_turns(),
            sinks,
        ) {
            return stop;
        }
        if let Some(stop) = send_collection_outputs(decoder, preflight_result, sinks) {
            return stop;
        }
    }
}

fn send_collection_outputs(
    decoder: &ClaudeEventDecoder,
    preflight_result: PreflightZeroSeen,
    sinks: &StreamSinks<'_>,
) -> Option<StopReason> {
    let observations = decoder.line_observations();
    if !observations.is_empty()
        && sinks
            .tx
            .blocking_send(ChannelMessage::Observations(observations.to_vec()))
            .is_err()
    {
        return Some(StopReason::ReceiverClosed);
    }
    if let (DecodedLineKind::Result, PreflightZeroSeen::No, Some(value)) = (
        decoder.last_line_kind(),
        preflight_result,
        decoder.last_structured_output(),
    ) && sinks
        .tx
        .blocking_send(ChannelMessage::Structured(value.clone()))
        .is_err()
    {
        return Some(StopReason::ReceiverClosed);
    }
    None
}

fn is_echo_bufferable(event: &AiEvent) -> bool {
    match event {
        AiEvent::TextDelta(_) | AiEvent::ActualModel(_) => true,
        AiEvent::IsolationChecked(_)
        | AiEvent::ToolCall { .. }
        | AiEvent::WebSearch { .. }
        | AiEvent::TokenUsage(_)
        | AiEvent::Quota(_)
        | AiEvent::RateLimited { .. }
        | AiEvent::ModelRerouted(_)
        | AiEvent::McpUnavailable
        | AiEvent::Unknown(_) => false,
    }
}

fn process_decoded_line(
    filter: &mut EchoFilterState,
    events: Vec<AiEvent>,
    line_kind: DecodedLineKind,
    last_num_turns: Option<u64>,
    sinks: &mut StreamSinks<'_>,
) -> Option<StopReason> {
    match filter {
        EchoFilterState::Watching { buffered } => {
            if is_zero_preflight_result(line_kind, last_num_turns, &events) {
                *filter = EchoFilterState::PassedThrough {
                    saw_preflight_zero: PreflightZeroSeen::Yes,
                    real_turn: RealTurnSeen::No,
                };
                return None;
            }
            if can_buffer_preflight_echo(line_kind, &events, buffered.len()) {
                buffered.extend(events);
                return None;
            }
            let flushed = buffered.clone();
            *filter = EchoFilterState::PassedThrough {
                saw_preflight_zero: PreflightZeroSeen::No,
                real_turn: RealTurnSeen::Yes,
            };
            if let Some(stop) = emit_event_batch(flushed, sinks) {
                return Some(stop);
            }
        }
        EchoFilterState::PassedThrough { real_turn, .. } => {
            if !events.is_empty() || line_kind == DecodedLineKind::Result {
                *real_turn = RealTurnSeen::Yes;
            }
        }
    }
    emit_event_batch(events, sinks)
}

fn is_zero_preflight_result(
    line_kind: DecodedLineKind,
    last_num_turns: Option<u64>,
    events: &[AiEvent],
) -> bool {
    line_kind == DecodedLineKind::Result
        && last_num_turns == Some(0_u64)
        && !events.iter().any(is_rate_limit_or_unknown)
}

fn can_buffer_preflight_echo(
    line_kind: DecodedLineKind,
    events: &[AiEvent],
    current_buffered: usize,
) -> bool {
    line_kind == DecodedLineKind::Other
        && !events.is_empty()
        && events.iter().all(is_echo_bufferable)
        && current_buffered.saturating_add(events.len()) <= MAX_BUFFERED_ECHO_EVENTS
}

fn is_rate_limit_or_unknown(event: &AiEvent) -> bool {
    match event {
        AiEvent::RateLimited { .. } | AiEvent::Unknown(_) => true,
        AiEvent::IsolationChecked(_)
        | AiEvent::TextDelta(_)
        | AiEvent::ToolCall { .. }
        | AiEvent::WebSearch { .. }
        | AiEvent::TokenUsage(_)
        | AiEvent::Quota(_)
        | AiEvent::ModelRerouted(_)
        | AiEvent::ActualModel(_)
        | AiEvent::McpUnavailable => false,
    }
}

fn finish_echo_filter_on_eof(filter: EchoFilterState, sinks: &mut StreamSinks<'_>) -> StopReason {
    match filter {
        EchoFilterState::Watching { buffered } => {
            if let Some(stop) = emit_event_batch(buffered, sinks) {
                return stop;
            }
            StopReason::NaturalEof
        }
        EchoFilterState::PassedThrough {
            saw_preflight_zero: PreflightZeroSeen::Yes,
            real_turn: RealTurnSeen::No,
        } => {
            if sinks.shared.was_interrupted() {
                StopReason::NaturalEof
            } else {
                StopReason::Unreadable(StreamFailure::new(StreamFailureKind::MissingReply))
            }
        }
        EchoFilterState::PassedThrough { .. } => StopReason::NaturalEof,
    }
}

fn emit_event_batch(events: Vec<AiEvent>, sinks: &mut StreamSinks<'_>) -> Option<StopReason> {
    for event in events {
        if let Some(stop) = emit_event(event, sinks) {
            return Some(stop);
        }
    }
    None
}

fn emit_event(event: AiEvent, sinks: &mut StreamSinks<'_>) -> Option<StopReason> {
    record_usage_observation(&event, sinks);
    let is_rejected = matches_rejected(&event);
    if sinks
        .tx
        .blocking_send(ChannelMessage::Event(event))
        .is_err()
    {
        return Some(StopReason::ReceiverClosed);
    }
    if is_rejected {
        return Some(StopReason::Rejected);
    }
    None
}

fn record_usage_observation(event: &AiEvent, sinks: &mut StreamSinks<'_>) {
    if let (Some(tracker), Some(clock)) = (sinks.quota_tracker, sinks.clock) {
        let mut guard = tracker.blocking_lock();
        let _transition = guard.observe_event(event, clock.now());
    }
    match event {
        AiEvent::Quota(usage) => {
            let mut guard = sinks.last_usage.blocking_lock();
            if let (
                AiUsage::Waiting(ResetTime::Known(existing)),
                AiUsage::Waiting(ResetTime::NotProvided),
            ) = (*guard, *usage)
            {
                *guard = AiUsage::Waiting(ResetTime::Known(existing));
            } else {
                *guard = *usage;
            }
            if let AiUsage::Waiting(_) = usage {
                *sinks.rate_limit_seen = RateLimitSeen::Yes;
            }
        }
        AiEvent::RateLimited { resets_at } => {
            *sinks.rate_limit_seen = RateLimitSeen::Yes;
            let mut guard = sinks.last_usage.blocking_lock();
            match (*guard, *resets_at) {
                (AiUsage::Waiting(ResetTime::Known(_)), ResetTime::NotProvided) => {}
                (_, next_reset) => {
                    *guard = AiUsage::Waiting(next_reset);
                }
            }
        }
        AiEvent::IsolationChecked(_)
        | AiEvent::TextDelta(_)
        | AiEvent::ToolCall { .. }
        | AiEvent::WebSearch { .. }
        | AiEvent::TokenUsage(_)
        | AiEvent::ModelRerouted(_)
        | AiEvent::ActualModel(_)
        | AiEvent::McpUnavailable
        | AiEvent::Unknown(_) => {}
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InterruptState {
    NotInterrupted,
    Interrupted,
}

#[derive(Clone, Copy)]
struct FinalizeStatus {
    reap: GraceReap,
    rate_limit_seen: RateLimitSeen,
    interrupted: InterruptState,
}

fn finalize_stream(
    stop: StopReason,
    decoder: ClaudeEventDecoder,
    status: FinalizeStatus,
    tx: &mpsc::Sender<ChannelMessage>,
) {
    let final_message = match stop {
        StopReason::ReceiverClosed => return,
        StopReason::Rejected | StopReason::PreflightCompleted => {
            ChannelMessage::Control(StreamItem::End)
        }
        StopReason::DecodeError(error) => ChannelMessage::Control(StreamItem::Error(error)),
        StopReason::Unreadable(failure) => ChannelMessage::Control(StreamItem::Unreadable(failure)),
        StopReason::NaturalEof => finalize_natural_eof(decoder, status),
    };
    match tx.blocking_send(final_message) {
        Ok(()) | Err(_) => {}
    }
}

fn finalize_natural_eof(decoder: ClaudeEventDecoder, status: FinalizeStatus) -> ChannelMessage {
    let completed_turn = decoder.last_result() == LastResult::Succeeded
        && decoder.last_result_num_turns() != Some(0_u64);
    let turn_failure = decoder.turn_failure();
    if let Err(error) = decoder.finish() {
        return ChannelMessage::Control(StreamItem::Unreadable(error.failure()));
    }
    let exit_ok = match status.reap {
        GraceReap::Exited(code) => code.success(),
        GraceReap::Killed(_) | GraceReap::Failed => false,
    };
    let lingered_after_answer = match status.reap {
        GraceReap::Killed(_) => completed_turn,
        GraceReap::Exited(_) | GraceReap::Failed => false,
    };
    if exit_ok
        || lingered_after_answer
        || status.rate_limit_seen == RateLimitSeen::Yes
        || status.interrupted == InterruptState::Interrupted
    {
        return ChannelMessage::Control(StreamItem::End);
    }
    let kind = turn_failure.map_or_else(
        || StreamFailureKind::ProcessEnded(process_end(status.reap)),
        StreamFailureKind::TurnFailed,
    );
    ChannelMessage::Control(StreamItem::Failed(
        InformationError::Unavailable(ResetTime::NotProvided),
        StreamFailure::new(kind),
    ))
}

fn process_end(reap: GraceReap) -> ProcessEnd {
    match reap {
        GraceReap::Exited(status) => exit_status_end(status),
        GraceReap::Killed(_) => ProcessEnd::KilledAfterGrace,
        GraceReap::Failed => ProcessEnd::StatusUnknown,
    }
}

fn exit_status_end(status: std::process::ExitStatus) -> ProcessEnd {
    use std::os::unix::process::ExitStatusExt;
    if let Some(code) = status.code() {
        return ProcessEnd::Code(ProcessExitCode::new(code));
    }
    status.signal().map_or(ProcessEnd::StatusUnknown, |signal| {
        ProcessEnd::Signal(ProcessSignalNumber::new(signal))
    })
}

fn format_run_input(input: &RunInput) -> String {
    match input {
        RunInput::Analysis(prompt) => String::from(prompt.as_str()),
        RunInput::Collection(query) => format_collection_query(query),
    }
}

fn format_collection_query(query: &CollectionQuery) -> String {
    match query {
        CollectionQuery::CodeTopics {
            instruments,
            topics,
        } => {
            let symbols: Vec<&str> = instruments.iter().map(domain::Symbol::as_str).collect();
            let labels: Vec<&str> = topics.iter().map(|topic| topic_label(*topic)).collect();
            format!(
                "Search public web sources for symbols [{}] covering topics [{}]. Return structured JSON.",
                symbols.join(", "),
                labels.join(", ")
            )
        }
        CollectionQuery::MarketOutlook(approved) => format!(
            "Run WebSearch using this exact public query. Find dated sources, with the publication date in the search result title or metadata. Query: {}",
            approved.text().as_str()
        ),
        CollectionQuery::UserMessage(stored) => String::from(stored.text().as_untrusted_str()),
    }
}

const fn topic_label(topic: CollectionTopic) -> &'static str {
    match topic {
        CollectionTopic::CompanyNews => "company_news",
        CollectionTopic::Earnings => "earnings",
        CollectionTopic::Disclosures => "disclosures",
    }
}

pub(crate) fn format_resumed_prompt(history: &ChatHistory, message: &UntrustedText) -> String {
    let tagged = format!(
        "{}\n{}",
        application::chat_answer_mode(message).tag().as_str(),
        message.as_untrusted_str()
    );
    if history.messages().is_empty() {
        return tagged;
    }
    let mut combined = String::from("<conversation_history>\n");
    for entry in history.messages() {
        let role_label = match entry.role() {
            ChatRole::User => "user",
            ChatRole::Assistant => "assistant",
        };
        combined.push_str(role_label);
        combined.push_str(": ");
        combined.push_str(entry.text().as_untrusted_str());
        combined.push('\n');
    }
    combined.push_str("</conversation_history>\n");
    combined.push_str(&tagged);
    combined
}

impl application::CliVersionSource for ClaudeCodeProvider {
    async fn observed_version(&self) -> Option<application::CliVersion> {
        let observed = self.last_cli_version.lock().await.clone()?;
        application::CliVersion::try_new(&observed).ok()
    }
}

#[cfg(test)]
mod warm_chat_unit_tests;
