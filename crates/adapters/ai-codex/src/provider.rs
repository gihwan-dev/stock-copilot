use crate::app_server::CodexAppServerDecoder;
use crate::group_sweep::{
    DeadlineState, GroupProbe, GroupSignals, GroupTarget, LeaderStatus, OwnedLeaderSignals,
    ProcessSignal, SWEEP_ATTEMPTS, SweepOutcome, WallDeadline, leader_status, learn_own_group,
    sweep_group,
};
use crate::isolation::CodexIsolationExpectation;
use application::{
    AiEvent, AiEventStream, AiProvider, AiRunId, AiUsage, ChatHistory, ChatRole, CliVersion,
    CliVersionSource, CollectionQuery, InformationError, IsolationCheck, ModelName, ModelSelection,
    ProcessId, ReasoningEffort, ResetTime, ResponseMismatch, RunInput, RunKind, RunSpec,
    SecretValue, StreamFailure, StreamFailureKind,
};
use domain::UntrustedText;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, DirBuilder};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock, RwLockWriteGuard, mpsc};

pub const CODEX_ALLOWED_ENV_KEYS: [&str; 3] = ["HOME", "PATH", "USER"];
pub const CODEX_FORBIDDEN_ENV_KEYS: [&str; 2] = ["OPENAI_API_KEY", "CODEX_API_KEY"];
const MCP_TOKEN_ENV_KEY: &str = "STOCK_MCP_TOKEN";
const CODEX_HOME_ENV_KEY: &str = "CODEX_HOME";
const MAX_LINE_BYTES: usize = 1_048_576_usize;
const STOP_GRACE: std::time::Duration = std::time::Duration::from_secs(2);
const WARM_SHUTDOWN_GRACE_MS: u64 = 150_u64;
const LEADER_POLL_STEP_MS: u64 = 50_u64;
const LEADER_WATCH_FIRST_MS: u64 = 1_000_u64;
const LEADER_WATCH_MAX_MS: u64 = 30_000_u64;
const DEFAULT_PREFLIGHT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);
const STREAM_IDLE_LIMIT: std::time::Duration = std::time::Duration::from_secs(300);
pub const CODEX_WARM_MAX_AGE_SECONDS: u64 = 240_u64;
const MAX_WARM_HANDSHAKE_LINES: usize = 64_usize;

#[cfg(test)]
mod group_sweep_tests;
#[cfg(test)]
mod lifecycle_tests;
#[cfg(test)]
mod stream_end_tests;
#[cfg(test)]
mod warm_chat_unit_tests;

static WORKSPACE_SEQUENCE: AtomicU64 = AtomicU64::new(1_u64);

type PidCallback = Box<dyn FnOnce(Option<ProcessId>) + Send>;

pub struct CodexSpawnedPidNotice(PidCallback);

impl fmt::Debug for CodexSpawnedPidNotice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CodexSpawnedPidNotice")
    }
}

impl CodexSpawnedPidNotice {
    #[must_use]
    pub fn new<F>(callback: F) -> Self
    where
        F: FnOnce(Option<ProcessId>) + Send + 'static,
    {
        Self(Box::new(callback))
    }

    fn notify(self, pid: Option<ProcessId>) {
        (self.0)(pid);
    }
}

pub struct CodexMcpAttachment {
    mcp_server_config: Value,
    token: SecretValue,
    notice: Option<CodexSpawnedPidNotice>,
}

impl fmt::Debug for CodexMcpAttachment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CodexMcpAttachment")
            .field("has_notice", &self.notice.is_some())
            .finish_non_exhaustive()
    }
}

impl CodexMcpAttachment {
    #[must_use]
    pub const fn new(mcp_server_config: Value, token: SecretValue) -> Self {
        Self {
            mcp_server_config,
            token,
            notice: None,
        }
    }

    #[must_use]
    pub fn with_spawned_notice(mut self, notice: CodexSpawnedPidNotice) -> Self {
        self.notice = Some(notice);
        self
    }

    fn take_notice(&mut self) -> Option<CodexSpawnedPidNotice> {
        self.notice.take()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodexActivation {
    LockedUntilS09,
    S09Passed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodexApiKeyEnv {
    Absent,
    Present,
}

#[derive(Clone, PartialEq, Eq)]
pub struct CodexHostEnvironment {
    home: String,
    path: String,
    user: String,
    api_key: CodexApiKeyEnv,
}

impl fmt::Debug for CodexHostEnvironment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CodexHostEnvironment")
            .field("api_key", &self.api_key)
            .finish_non_exhaustive()
    }
}

impl CodexHostEnvironment {
    #[must_use]
    pub const fn new(home: String, path: String, user: String, api_key: CodexApiKeyEnv) -> Self {
        Self {
            home,
            path,
            user,
            api_key,
        }
    }

    #[must_use]
    pub fn from_pairs(pairs: &[(String, String)]) -> Option<Self> {
        let lookup = |key: &str| {
            pairs
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.clone())
        };
        let api_key = if CODEX_FORBIDDEN_ENV_KEYS
            .iter()
            .any(|key| lookup(key).is_some())
        {
            CodexApiKeyEnv::Present
        } else {
            CodexApiKeyEnv::Absent
        };
        Some(Self::new(
            lookup("HOME")?,
            lookup("PATH")?,
            lookup("USER")?,
            api_key,
        ))
    }

    fn child_env(&self) -> [(&'static str, String); 3] {
        [
            ("HOME", self.home.clone()),
            ("PATH", self.path.clone()),
            ("USER", self.user.clone()),
        ]
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct CodexAnalysisProfile {
    pub expected_mcp_server: String,
    pub analysis_tools: BTreeSet<String>,
    pub mcp_server_config: Value,
}

impl fmt::Debug for CodexAnalysisProfile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CodexAnalysisProfile")
            .field("expected_mcp_server", &self.expected_mcp_server)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct CodexProviderConfig {
    executable: PathBuf,
    work_root: PathBuf,
    host_env: CodexHostEnvironment,
    activation: CodexActivation,
    expected_mcp_server: String,
    analysis_tools: BTreeSet<String>,
    mcp_server_config: Value,
    model: ModelName,
    allowed_cli_versions: Option<BTreeSet<String>>,
    codex_home: Option<PathBuf>,
    initialize_handshake: InitializeHandshake,
    preflight_timeout: std::time::Duration,
}

impl fmt::Debug for CodexProviderConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CodexProviderConfig")
            .field("executable", &self.executable)
            .field("activation", &self.activation)
            .field("analysis_tool_count", &self.analysis_tools.len())
            .field("model", &self.model)
            .field("has_codex_home", &self.codex_home.is_some())
            .finish_non_exhaustive()
    }
}

impl CodexProviderConfig {
    #[must_use]
    pub fn new(
        executable: PathBuf,
        work_root: PathBuf,
        host_env: CodexHostEnvironment,
        analysis: CodexAnalysisProfile,
        model: ModelName,
    ) -> Self {
        Self {
            executable,
            work_root,
            host_env,
            activation: CodexActivation::LockedUntilS09,
            expected_mcp_server: analysis.expected_mcp_server,
            analysis_tools: analysis.analysis_tools,
            mcp_server_config: analysis.mcp_server_config,
            model,
            allowed_cli_versions: None,
            codex_home: None,
            initialize_handshake: InitializeHandshake::Skip,
            preflight_timeout: DEFAULT_PREFLIGHT_TIMEOUT,
        }
    }

    #[must_use]
    pub const fn with_activation(mut self, activation: CodexActivation) -> Self {
        self.activation = activation;
        self
    }

    #[must_use]
    pub fn with_allowed_cli_versions(mut self, versions: BTreeSet<String>) -> Self {
        self.allowed_cli_versions = Some(versions);
        self
    }

    #[must_use]
    pub fn with_codex_home(mut self, codex_home: PathBuf) -> Self {
        self.codex_home = Some(codex_home);
        self
    }

    #[must_use]
    pub const fn with_initialize_handshake(mut self) -> Self {
        self.initialize_handshake = InitializeHandshake::Send;
        self
    }

    #[must_use]
    pub const fn with_preflight_timeout(mut self, timeout: std::time::Duration) -> Self {
        self.preflight_timeout = timeout;
        self
    }

    #[must_use]
    pub fn expectation_for(&self, kind: RunKind) -> CodexIsolationExpectation {
        match kind {
            RunKind::Analysis => CodexIsolationExpectation::new(
                RunKind::Analysis,
                self.analysis_tools.clone(),
                Some(self.expected_mcp_server.clone()),
                self.allowed_cli_versions.clone(),
            ),
            RunKind::Collection => CodexIsolationExpectation::new(
                RunKind::Collection,
                BTreeSet::new(),
                None,
                self.allowed_cli_versions.clone(),
            ),
        }
    }

    #[must_use]
    pub fn app_server_args(kind: RunKind) -> Vec<String> {
        let web_search = match kind {
            RunKind::Analysis => "web_search=\"disabled\"",
            RunKind::Collection => "web_search=\"cached\"",
        };
        [
            "app-server",
            "--disable",
            "shell_snapshot",
            "--disable",
            "hooks",
            "--disable",
            "multi_agent",
            "--disable",
            "shell_tool",
            "--disable",
            "unified_exec",
            "-c",
            "history.persistence=\"none\"",
            "-c",
            "agents.enabled=false",
            "-c",
            "skills.include_instructions=false",
            "-c",
            "project_doc_max_bytes=0",
            "-c",
            "sandbox_mode=\"read-only\"",
            "-c",
            "approval_policy=\"never\"",
            "-c",
            web_search,
        ]
        .iter()
        .map(|arg| String::from(*arg))
        .collect()
    }

    fn resolve_model(&self, selection: &ModelSelection) -> ModelName {
        match selection {
            ModelSelection::Named(model) => model.clone(),
            ModelSelection::Default | ModelSelection::Highest | ModelSelection::Fast => {
                self.model.clone()
            }
        }
    }

    fn thread_start_request(
        &self,
        kind: RunKind,
        work_dir: &Path,
        model: &ModelName,
        mcp_override: Option<&Value>,
    ) -> Value {
        let mcp_servers = match kind {
            RunKind::Analysis => {
                let mut servers = serde_json::Map::new();
                let server_config = mcp_override.unwrap_or(&self.mcp_server_config).clone();
                servers.insert(self.expected_mcp_server.clone(), server_config);
                Value::Object(servers)
            }
            RunKind::Collection => json!({}),
        };
        json!({
            "jsonrpc": "2.0",
            "id": 1_i32,
            "method": "thread/start",
            "params": {
                "cwd": work_dir.to_string_lossy(),
                "model": model.as_str(),
                "ephemeral": true,
                "config": {"mcp_servers": mcp_servers}
            }
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StopRequest {
    NotRequested,
    Interrupted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sweeper {
    Idle,
    Active,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lifecycle {
    Running { stop: StopRequest, sweeper: Sweeper },
    Reaped(StopRequest),
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SignalOutcome {
    Sent,
    NotSent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StopMark {
    Keep,
    Interrupt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SweeperLaunch {
    Start(GroupTarget),
    Skip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReapPlan {
    Sweep(StopRequest),
    Skip(StopRequest),
}

struct RunProcess {
    group: Option<GroupTarget>,
    lifecycle: RwLock<Lifecycle>,
}

impl RunProcess {
    fn new(pgid: u32) -> Arc<Self> {
        Arc::new(Self {
            group: GroupTarget::for_spawned_child(pgid).ok(),
            lifecycle: RwLock::new(Lifecycle::Running {
                stop: StopRequest::NotRequested,
                sweeper: Sweeper::Idle,
            }),
        })
    }

    fn lifecycle(&self) -> RwLockWriteGuard<'_, Lifecycle> {
        match self.lifecycle.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn kill(self: &Arc<Self>) -> SignalOutcome {
        self.kill_with(OwnedLeaderSignals::new())
    }

    fn kill_with<S>(self: &Arc<Self>, signals: S) -> SignalOutcome
    where
        S: GroupSignals + Send + 'static,
    {
        self.stop_with(signals, StopMark::Keep)
    }

    fn interrupt(self: &Arc<Self>) -> SignalOutcome {
        self.stop_with(OwnedLeaderSignals::new(), StopMark::Interrupt)
    }

    fn stop_with<S>(self: &Arc<Self>, mut signals: S, mark: StopMark) -> SignalOutcome
    where
        S: GroupSignals + Send + 'static,
    {
        let launch = {
            let mut lifecycle = self.lifecycle();
            let Lifecycle::Running { stop, sweeper } = *lifecycle else {
                return SignalOutcome::NotSent;
            };
            if let Some(group) = self.group {
                signals.signal(group, ProcessSignal::Kill);
            }
            let marked = match mark {
                StopMark::Keep => stop,
                StopMark::Interrupt => StopRequest::Interrupted,
            };
            *lifecycle = Lifecycle::Running {
                stop: marked,
                sweeper: Sweeper::Active,
            };
            match (sweeper, self.group) {
                (Sweeper::Idle, Some(group)) => SweeperLaunch::Start(group),
                (Sweeper::Idle | Sweeper::Active, None) | (Sweeper::Active, Some(_)) => {
                    SweeperLaunch::Skip
                }
            }
        };
        if let SweeperLaunch::Start(group) = launch {
            let owner = Arc::clone(self);
            let spawned = std::thread::Builder::new()
                .name(String::from("codex-group-sweep"))
                .spawn(move || owner.sweep_while_running(signals, group));
            if spawned.is_err() {
                self.mark_sweeper_idle();
            }
        }
        SignalOutcome::Sent
    }

    fn sweep_while_running<S: GroupSignals>(&self, signals: S, group: GroupTarget) {
        let mut gated = RunningSignals {
            process: self,
            inner: signals,
        };
        match sweep_group(&mut gated, group, SWEEP_ATTEMPTS) {
            SweepOutcome::Vacant | SweepOutcome::BudgetSpent => {}
        }
        self.mark_sweeper_idle();
    }

    fn mark_sweeper_idle(&self) {
        let mut lifecycle = self.lifecycle();
        if let Lifecycle::Running { stop, .. } = *lifecycle {
            *lifecycle = Lifecycle::Running {
                stop,
                sweeper: Sweeper::Idle,
            };
        }
    }

    fn signal_while_running(&self, signal: ProcessSignal) -> SignalOutcome {
        self.signal_while_running_with(&mut OwnedLeaderSignals::new(), signal)
    }

    fn signal_while_running_with<S: GroupSignals>(
        &self,
        signals: &mut S,
        signal: ProcessSignal,
    ) -> SignalOutcome {
        let lifecycle = self.lifecycle();
        match (*lifecycle, self.group) {
            (Lifecycle::Running { .. }, Some(group)) => {
                signals.signal(group, signal);
                SignalOutcome::Sent
            }
            (Lifecycle::Running { .. }, None) | (Lifecycle::Reaped(_) | Lifecycle::Closed, _) => {
                SignalOutcome::NotSent
            }
        }
    }

    fn is_running(&self) -> RunState {
        let state = *self.lifecycle();
        match state {
            Lifecycle::Running { .. } => RunState::Running,
            Lifecycle::Reaped(_) | Lifecycle::Closed => RunState::Released,
        }
    }

    fn check_alive(&self, child: &mut Child) -> CodexWarmLiveness {
        self.try_reap(child)
    }

    fn observe_leader(&self, child: &Child) -> CodexWarmLiveness {
        match self.leader_status_with(child.id(), &mut leader_status) {
            LeaderStatus::Exited => CodexWarmLiveness::Exited,
            LeaderStatus::Live | LeaderStatus::Unknown => CodexWarmLiveness::Alive,
        }
    }

    fn leader_status_with<F>(&self, pid: u32, status_of: &mut F) -> LeaderStatus
    where
        F: FnMut(u32) -> LeaderStatus,
    {
        match self.is_running() {
            RunState::Running => status_of(pid),
            RunState::Released => LeaderStatus::Exited,
        }
    }

    fn await_leader_exit(&self, child: &Child, grace_ms: u64) -> LeaderStatus {
        self.await_leader_exit_with(child, grace_ms, leader_status)
    }

    fn await_leader_exit_with<F>(
        &self,
        child: &Child,
        grace_ms: u64,
        mut status_of: F,
    ) -> LeaderStatus
    where
        F: FnMut(u32) -> LeaderStatus,
    {
        let mut deadline = WallDeadline::start(grace_ms);
        loop {
            let status = self.leader_status_with(child.id(), &mut status_of);
            if status == LeaderStatus::Exited {
                return status;
            }
            match deadline.wait_step(LEADER_POLL_STEP_MS) {
                DeadlineState::Pending => {}
                DeadlineState::Reached => return status,
            }
        }
    }

    fn sweep_owned_group<S: GroupSignals>(&self, signals: &mut S) {
        if let Some(group) = self.group {
            match sweep_group(signals, group, SWEEP_ATTEMPTS) {
                SweepOutcome::Vacant | SweepOutcome::BudgetSpent => {}
            }
        }
    }

    fn try_reap(&self, child: &mut Child) -> CodexWarmLiveness {
        let mut lifecycle = self.lifecycle();
        let Lifecycle::Running { stop, .. } = *lifecycle else {
            return CodexWarmLiveness::Exited;
        };
        let liveness = child
            .try_wait()
            .map_or(CodexWarmLiveness::Exited, |status| {
                status.map_or(CodexWarmLiveness::Alive, |_exited| {
                    CodexWarmLiveness::Exited
                })
            });
        if liveness == CodexWarmLiveness::Exited {
            *lifecycle = Lifecycle::Reaped(stop);
        }
        liveness
    }

    fn close_with<S: GroupSignals>(&self, signals: &mut S) -> ReapPlan {
        let mut lifecycle = self.lifecycle();
        let plan = match *lifecycle {
            Lifecycle::Running { stop, .. } => {
                if let Some(group) = self.group {
                    signals.signal(group, ProcessSignal::Kill);
                }
                ReapPlan::Sweep(stop)
            }
            Lifecycle::Reaped(stop) => ReapPlan::Skip(stop),
            Lifecycle::Closed => ReapPlan::Skip(StopRequest::NotRequested),
        };
        *lifecycle = Lifecycle::Closed;
        plan
    }

    fn reap(&self, child: &mut Child) -> StopRequest {
        self.reap_with(&mut OwnedLeaderSignals::new(), child)
    }

    fn reap_with<S: GroupSignals>(&self, signals: &mut S, child: &mut Child) -> StopRequest {
        let plan = self.close_with(signals);
        match child.kill() {
            Ok(()) | Err(_) => {}
        }
        let stop = match plan {
            ReapPlan::Sweep(stop) => {
                self.sweep_owned_group(signals);
                stop
            }
            ReapPlan::Skip(stop) => stop,
        };
        match child.wait() {
            Ok(_) | Err(_) => {}
        }
        stop
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunState {
    Running,
    Released,
}

struct RunningSignals<'process, S> {
    process: &'process RunProcess,
    inner: S,
}

impl<S: GroupSignals> GroupSignals for RunningSignals<'_, S> {
    fn signal(&mut self, _group: GroupTarget, signal: ProcessSignal) {
        let _outcome = self
            .process
            .signal_while_running_with(&mut self.inner, signal);
    }

    fn probe(&mut self, group: GroupTarget) -> GroupProbe {
        match self.process.is_running() {
            RunState::Running => self.inner.probe(group),
            RunState::Released => GroupProbe::Vacant,
        }
    }

    fn pause(&mut self) {
        self.inner.pause();
    }
}

#[derive(Clone, Default)]
struct ActiveRuns(Arc<RwLock<BTreeMap<String, Arc<RunProcess>>>>);

impl fmt::Debug for ActiveRuns {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ActiveRuns")
    }
}

impl ActiveRuns {
    fn runs(&self) -> RwLockWriteGuard<'_, BTreeMap<String, Arc<RunProcess>>> {
        match self.0.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn register(&self, run: &AiRunId, process: &Arc<RunProcess>) -> Registration {
        let _previous = self
            .runs()
            .insert(String::from(run.as_str()), Arc::clone(process));
        Registration {
            runs: self.clone(),
            run: String::from(run.as_str()),
        }
    }

    fn find(&self, run: &AiRunId) -> Option<Arc<RunProcess>> {
        self.runs().get(run.as_str()).cloned()
    }

    fn interrupt(&self, run: &AiRunId) -> SignalOutcome {
        match self.find(run) {
            Some(process) => process.interrupt(),
            None => SignalOutcome::NotSent,
        }
    }
}

struct Registration {
    runs: ActiveRuns,
    run: String,
}

impl Registration {
    fn release(&self, process: &Arc<RunProcess>) {
        let mut runs = self.runs.runs();
        if runs
            .get(&self.run)
            .is_some_and(|current| Arc::ptr_eq(current, process))
        {
            let _released = runs.remove(&self.run);
        }
    }
}

struct RunGuard {
    child: Child,
    process: Arc<RunProcess>,
    registration: Option<Registration>,
    work_dir: PathBuf,
}

impl RunGuard {
    fn finish(&mut self) -> StopRequest {
        if let Some(registration) = &self.registration {
            registration.release(&self.process);
        }
        let stop = self.process.reap(&mut self.child);
        remove_dir(&self.work_dir);
        stop
    }
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        let _stop = self.finish();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CodexCancelState {
    Active,
    Cancelled,
}

struct CodexCancelSlot {
    state: CodexCancelState,
    target: Option<Arc<RunProcess>>,
}

#[derive(Clone)]
pub struct CodexPreflightCancel {
    slot: Arc<RwLock<CodexCancelSlot>>,
}

impl Default for CodexPreflightCancel {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for CodexPreflightCancel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CodexPreflightCancel")
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

impl CodexPreflightCancel {
    #[must_use]
    pub fn new() -> Self {
        Self {
            slot: Arc::new(RwLock::new(CodexCancelSlot {
                state: CodexCancelState::Active,
                target: None,
            })),
        }
    }

    fn lock_slot(&self) -> RwLockWriteGuard<'_, CodexCancelSlot> {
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
            CodexCancelState::Cancelled => true,
            CodexCancelState::Active => false,
        }
    }

    pub fn cancel(&self) {
        let target = {
            let mut guard = self.lock_slot();
            guard.state = CodexCancelState::Cancelled;
            guard.target.take()
        };
        if let Some(process) = target {
            let _outcome = process.kill();
        }
    }

    fn attach(&self, process: &Arc<RunProcess>) -> CodexCancelState {
        let state = {
            let mut guard = self.lock_slot();
            match guard.state {
                CodexCancelState::Cancelled => CodexCancelState::Cancelled,
                CodexCancelState::Active => {
                    guard.target = Some(Arc::clone(process));
                    CodexCancelState::Active
                }
            }
        };
        match state {
            CodexCancelState::Cancelled => {
                let _outcome = process.kill();
            }
            CodexCancelState::Active => {}
        }
        state
    }

    fn finish_if_active(&self) -> CodexCancelState {
        let mut guard = self.lock_slot();
        guard.target = None;
        guard.state
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodexWarmLiveness {
    Alive,
    Exited,
}

struct CodexWarmInner {
    guard: RunGuard,
    stdin: ChildStdin,
    reader: BufReader<ChildStdout>,
    decoder: CodexAppServerDecoder,
    watch: Option<LeaderWatch>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WatchState {
    Watching,
    Exited,
}

struct LeaderWatch {
    state: Arc<RwLock<WatchState>>,
    _stop: mpsc::Sender<()>,
}

impl LeaderWatch {
    fn start(process: &Arc<RunProcess>, pid: u32) -> Option<Self> {
        Self::start_with(process, pid, leader_status)
    }

    fn start_with<F>(process: &Arc<RunProcess>, pid: u32, status_of: F) -> Option<Self>
    where
        F: FnMut(u32) -> LeaderStatus + Send + 'static,
    {
        let state = Arc::new(RwLock::new(WatchState::Watching));
        let (stop, stop_rx) = mpsc::channel::<()>();
        let owner = Arc::clone(process);
        let shared = Arc::clone(&state);
        std::thread::Builder::new()
            .name(String::from("codex-leader-watch"))
            .spawn(move || watch_leader(&owner, pid, &stop_rx, &shared, status_of))
            .ok()
            .map(|_handle| Self { state, _stop: stop })
    }

    fn liveness(&self) -> CodexWarmLiveness {
        let state = match self.state.read() {
            Ok(guard) => *guard,
            Err(poisoned) => *poisoned.into_inner(),
        };
        match state {
            WatchState::Watching => CodexWarmLiveness::Alive,
            WatchState::Exited => CodexWarmLiveness::Exited,
        }
    }
}

fn watch_leader<F>(
    process: &RunProcess,
    pid: u32,
    stop: &mpsc::Receiver<()>,
    state: &RwLock<WatchState>,
    mut status_of: F,
) where
    F: FnMut(u32) -> LeaderStatus,
{
    let mut interval_ms = LEADER_WATCH_FIRST_MS;
    while stop.recv_timeout(std::time::Duration::from_millis(interval_ms))
        == Err(mpsc::RecvTimeoutError::Timeout)
    {
        interval_ms = next_watch_interval(interval_ms);
        if process.leader_status_with(pid, &mut status_of) == LeaderStatus::Exited {
            let mut guard = match state.write() {
                Ok(locked) => locked,
                Err(poisoned) => poisoned.into_inner(),
            };
            *guard = WatchState::Exited;
            return;
        }
    }
}

fn next_watch_interval(current_ms: u64) -> u64 {
    current_ms.saturating_mul(2_u64).min(LEADER_WATCH_MAX_MS)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InitializeHandshake {
    Skip,
    Send,
}

impl CodexWarmInner {
    fn watched(
        guard: RunGuard,
        stdin: ChildStdin,
        reader: BufReader<ChildStdout>,
        decoder: CodexAppServerDecoder,
    ) -> Self {
        let watch = LeaderWatch::start(&guard.process, guard.child.id());
        Self {
            guard,
            stdin,
            reader,
            decoder,
            watch,
        }
    }

    fn liveness(&mut self) -> CodexWarmLiveness {
        match &self.watch {
            Some(watch) => watch.liveness(),
            None => self.guard.process.check_alive(&mut self.guard.child),
        }
    }

    fn shutdown_gracefully(mut self) {
        {
            let _stopped_watch = self.watch;
            let _closed_stdin = self.stdin;
            let _closed_reader = self.reader;
        }
        let _sent = self
            .guard
            .process
            .signal_while_running(ProcessSignal::Terminate);
        let _status = self
            .guard
            .process
            .await_leader_exit(&self.guard.child, WARM_SHUTDOWN_GRACE_MS);
        let _stop = self.guard.finish();
    }
}

pub struct CodexWarmSession {
    inner: RwLock<Option<Box<CodexWarmInner>>>,
}

impl fmt::Debug for CodexWarmSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let active = match self.inner.read() {
            Ok(guard) => guard.is_some(),
            Err(poisoned) => poisoned.into_inner().is_some(),
        };
        f.debug_struct("CodexWarmSession")
            .field("active", &active)
            .finish_non_exhaustive()
    }
}

impl CodexWarmSession {
    fn new(inner: CodexWarmInner) -> Self {
        Self {
            inner: RwLock::new(Some(Box::new(inner))),
        }
    }

    fn take_inner(&self) -> Option<CodexWarmInner> {
        let boxed = match self.inner.write() {
            Ok(mut guard) => guard.take(),
            Err(poisoned) => poisoned.into_inner().take(),
        };
        boxed.map(|inner| *inner)
    }

    fn into_inner(self) -> Option<CodexWarmInner> {
        self.take_inner()
    }

    #[must_use]
    pub fn work_dir(&self) -> Option<PathBuf> {
        let guard = match self.inner.read() {
            Ok(locked) => locked,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.as_ref().map(|inner| inner.guard.work_dir.clone())
    }

    #[must_use]
    pub fn liveness(&self) -> CodexWarmLiveness {
        let mut guard = match self.inner.write() {
            Ok(locked) => locked,
            Err(poisoned) => poisoned.into_inner(),
        };
        let Some(inner) = guard.as_mut() else {
            return CodexWarmLiveness::Exited;
        };
        inner.liveness()
    }

    pub fn shutdown(self) {
        if let Some(inner) = self.into_inner() {
            inner.shutdown_gracefully();
        }
    }
}

impl Drop for CodexWarmSession {
    fn drop(&mut self) {
        if let Some(mut inner) = self.take_inner() {
            {
                let _stopped_watch = inner.watch;
                let _closed_stdin = inner.stdin;
                let _closed_reader = inner.reader;
            }
            let _stop = inner.guard.finish();
        }
    }
}

#[derive(Debug)]
pub enum CodexWarmOutcome {
    Ready(CodexWarmSession),
    Rejected(IsolationCheck),
}

#[derive(Debug)]
pub struct CodexProvider {
    config: CodexProviderConfig,
    active: ActiveRuns,
    last_cli_version: Arc<RwLock<Option<String>>>,
}

struct StartRequest {
    run: Option<AiRunId>,
    kind: RunKind,
    model: ModelName,
    effort: ReasoningEffort,
    prompt: Option<String>,
    attachment: Option<CodexMcpAttachment>,
}

impl CodexProvider {
    #[must_use]
    pub fn new(config: CodexProviderConfig) -> Self {
        Self {
            config,
            active: ActiveRuns::default(),
            last_cli_version: Arc::new(RwLock::new(None)),
        }
    }

    #[must_use]
    pub fn last_cli_version(&self) -> Option<String> {
        let guard = match self.last_cli_version.read() {
            Ok(locked) => locked,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.clone()
    }

    #[must_use]
    pub const fn config(&self) -> &CodexProviderConfig {
        &self.config
    }

    pub fn run_attached(
        &self,
        spec: &RunSpec,
        attachment: CodexMcpAttachment,
    ) -> impl Future<Output = Result<CodexEventStream, InformationError>> + Send {
        let prompt = match spec.input() {
            RunInput::Analysis(prompt) => String::from(prompt.as_str()),
            RunInput::Collection(query) => collection_prompt(query),
        };
        let model = self.config.resolve_model(spec.model());
        std::future::ready(self.start(StartRequest {
            run: Some(spec.id().clone()),
            kind: spec.kind(),
            model,
            effort: spec.effort(),
            prompt: Some(prompt),
            attachment: Some(attachment),
        }))
    }

    pub fn resume_attached(
        &self,
        spec: &RunSpec,
        history: &ChatHistory,
        message: &UntrustedText,
        attachment: CodexMcpAttachment,
    ) -> impl Future<Output = Result<CodexEventStream, InformationError>> + Send {
        let model = self.config.resolve_model(spec.model());
        std::future::ready(self.start(StartRequest {
            run: Some(spec.id().clone()),
            kind: spec.kind(),
            model,
            effort: spec.effort(),
            prompt: Some(resumed_prompt(history, message)),
            attachment: Some(attachment),
        }))
    }

    pub fn verify_isolation_attached(
        &self,
        attachment: CodexMcpAttachment,
    ) -> impl Future<Output = Result<IsolationCheck, InformationError>> + Send {
        std::future::ready(self.verify_now(RunKind::Analysis, Some(attachment)))
    }

    pub fn prewarm_chat_attached(
        &self,
        spec: &RunSpec,
        attachment: CodexMcpAttachment,
    ) -> Result<CodexWarmOutcome, InformationError> {
        self.prewarm_chat_attached_with_cancel(spec, attachment, &CodexPreflightCancel::new())
    }

    fn spawn_warm_codex_child(
        &self,
        spec: &RunSpec,
        attachment: &mut CodexMcpAttachment,
        cancel: &CodexPreflightCancel,
    ) -> Result<CodexHandshakeInput, InformationError> {
        let work_dir = create_work_dir(&self.config.work_root).map_err(|_error| unavailable())?;
        let Ok(mut command) = self.build_command(RunKind::Analysis, &work_dir, Some(attachment))
        else {
            remove_dir(&work_dir);
            return Err(unavailable());
        };
        learn_own_group();
        let Ok(child) = command.spawn() else {
            remove_dir(&work_dir);
            return Err(unavailable());
        };
        let pid = child.id();
        let mut guard = RunGuard {
            child,
            process: RunProcess::new(pid),
            registration: None,
            work_dir,
        };
        if let Some(notice) = attachment.take_notice() {
            notice.notify(ProcessId::try_new(pid).ok());
        }
        match cancel.attach(&guard.process) {
            CodexCancelState::Active => {}
            CodexCancelState::Cancelled => {
                let _stop = guard.finish();
                return Err(unavailable());
            }
        }
        let (Some(stdin), Some(stdout)) = (guard.child.stdin.take(), guard.child.stdout.take())
        else {
            let _state = cancel.finish_if_active();
            let _stop = guard.finish();
            return Err(unavailable());
        };
        let model = self.config.resolve_model(spec.model());
        let thread_start = self.config.thread_start_request(
            RunKind::Analysis,
            &guard.work_dir,
            &model,
            Some(&attachment.mcp_server_config),
        );
        Ok(CodexHandshakeInput {
            guard,
            stdin,
            stdout,
            thread_start,
        })
    }

    pub fn prewarm_chat_attached_with_cancel(
        &self,
        spec: &RunSpec,
        mut attachment: CodexMcpAttachment,
        cancel: &CodexPreflightCancel,
    ) -> Result<CodexWarmOutcome, InformationError> {
        match spec.kind() {
            RunKind::Analysis => {}
            RunKind::Collection => return Err(invalid()),
        }
        match self.config.activation {
            CodexActivation::S09Passed => {}
            CodexActivation::LockedUntilS09 => return Err(unavailable()),
        }
        match self.config.host_env.api_key {
            CodexApiKeyEnv::Absent => {}
            CodexApiKeyEnv::Present => return Err(unavailable()),
        }
        if cancel.is_cancelled() {
            return Err(unavailable());
        }
        let input = self.spawn_warm_codex_child(spec, &mut attachment, cancel)?;
        self.complete_codex_warm_handshake(input, cancel)
    }

    fn complete_codex_warm_handshake(
        &self,
        mut input: CodexHandshakeInput,
        cancel: &CodexPreflightCancel,
    ) -> Result<CodexWarmOutcome, InformationError> {
        let handshake = self.config.initialize_handshake;
        let opening = opening_requests(handshake, &input.thread_start);
        if opening
            .iter()
            .any(|request| write_request(Some(&mut input.stdin), request).is_err())
        {
            let _state = cancel.finish_if_active();
            return Err(unavailable());
        }
        let mut reader = BufReader::new(input.stdout);
        let mut decoder =
            CodexAppServerDecoder::new(self.config.expectation_for(RunKind::Analysis));
        let check_result = read_warm_isolation_with_timeout(
            &mut reader,
            &mut decoder,
            handshake,
            self.config.preflight_timeout,
            cancel,
        );
        if let Some(version) = decoder.last_cli_version() {
            record_cli_version(&self.last_cli_version, version);
        }
        match cancel.finish_if_active() {
            CodexCancelState::Active => {}
            CodexCancelState::Cancelled => {
                {
                    let _closed_stdin = input.stdin;
                    let _closed_reader = reader;
                }
                let _stop = input.guard.finish();
                return Err(unavailable());
            }
        }
        match check_result? {
            IsolationCheck::Passed => {
                if input.guard.process.observe_leader(&input.guard.child)
                    == CodexWarmLiveness::Exited
                {
                    return Err(unavailable());
                }
                Ok(CodexWarmOutcome::Ready(CodexWarmSession::new(
                    CodexWarmInner::watched(input.guard, input.stdin, reader, decoder),
                )))
            }
            IsolationCheck::Rejected(failure) => {
                {
                    let _closed_stdin = input.stdin;
                    let _closed_reader = reader;
                }
                let _stop = input.guard.finish();
                Ok(CodexWarmOutcome::Rejected(IsolationCheck::Rejected(
                    failure,
                )))
            }
        }
    }

    pub fn send_on_warm(
        &self,
        warm: CodexWarmSession,
        spec: &RunSpec,
        history: &ChatHistory,
        message: &UntrustedText,
    ) -> Result<CodexEventStream, InformationError> {
        let Some(mut inner) = warm.into_inner() else {
            return Err(unavailable());
        };
        {
            let _stopped_watch = inner.watch.take();
        }
        if inner.guard.process.observe_leader(&inner.guard.child) == CodexWarmLiveness::Exited {
            {
                let _closed_stdin = inner.stdin;
                let _closed_reader = inner.reader;
            }
            let _stop = inner.guard.finish();
            return Err(unavailable());
        }
        let prompt = if history.messages().is_empty() {
            match spec.input() {
                RunInput::Analysis(text) => String::from(text.as_str()),
                RunInput::Collection(query) => collection_prompt(query),
            }
        } else {
            resumed_prompt(history, message)
        };
        let model = self.config.resolve_model(spec.model());
        let effort = spec.effort();
        let request = turn_start_request(&prompt, &model, effort);
        if write_request(Some(&mut inner.stdin), &request).is_err() {
            {
                let _closed_stdin = inner.stdin;
                let _closed_reader = inner.reader;
            }
            let _stop = inner.guard.finish();
            return Err(unavailable());
        }
        let process = Arc::clone(&inner.guard.process);
        inner.guard.registration = Some(self.active.register(spec.id(), &process));
        let (tx, rx) = mpsc::sync_channel(64_usize);
        let session = ReaderSession {
            decoder: inner.decoder,
            initialize_handshake: self.config.initialize_handshake,
            thread_start: Value::Null,
            pending_turn: None,
            turn: TurnProgress::Asked,
            tx,
            last_cli_version: Arc::clone(&self.last_cli_version),
        };
        let stdin = inner.stdin;
        let reader = inner.reader;
        let guard = inner.guard;
        let thread = std::thread::Builder::new()
            .name(String::from("codex-warm-app-server-reader"))
            .spawn(move || finish_warm_session(session, stdin, reader, guard));
        if thread.is_err() {
            return Err(unavailable());
        }
        Ok(CodexEventStream {
            rx,
            process,
            closed: StreamClosed::No,
        })
    }

    fn verify_now(
        &self,
        kind: RunKind,
        attachment: Option<CodexMcpAttachment>,
    ) -> Result<IsolationCheck, InformationError> {
        let mut stream = self.start(StartRequest {
            run: None,
            kind,
            model: self.config.model.clone(),
            effort: ReasoningEffort::Default,
            prompt: None,
            attachment,
        })?;
        let first = stream.next_now()?;
        while stream.next_now()?.is_some() {}
        match first {
            Some(AiEvent::IsolationChecked(check)) => Ok(check),
            Some(_) | None => Err(invalid()),
        }
    }

    fn build_command(
        &self,
        kind: RunKind,
        work_dir: &Path,
        attachment: Option<&CodexMcpAttachment>,
    ) -> Result<Command, InformationError> {
        let mut command = Command::new(&self.config.executable);
        command
            .args(CodexProviderConfig::app_server_args(kind))
            .current_dir(work_dir)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0_i32);
        for (key, value) in self.config.host_env.child_env() {
            command.env(key, value);
        }
        if let Some(codex_home) = &self.config.codex_home {
            command.env(CODEX_HOME_ENV_KEY, codex_home);
        }
        if let Some(attached) = attachment {
            let Ok(token_text) = std::str::from_utf8(attached.token.as_exposed_secret()) else {
                return Err(unavailable());
            };
            command.env(MCP_TOKEN_ENV_KEY, token_text);
        }
        Ok(command)
    }

    fn reader_session(
        &self,
        request: StartRequest,
        work_dir: &Path,
        tx: mpsc::SyncSender<ReaderMessage>,
    ) -> ReaderSession {
        let mcp_override = request
            .attachment
            .as_ref()
            .map(|item| &item.mcp_server_config);
        let thread_start =
            self.config
                .thread_start_request(request.kind, work_dir, &request.model, mcp_override);
        ReaderSession {
            decoder: CodexAppServerDecoder::new(self.config.expectation_for(request.kind)),
            initialize_handshake: self.config.initialize_handshake,
            thread_start,
            pending_turn: request.prompt.map(|prompt| PendingTurn {
                prompt,
                model: request.model,
                effort: request.effort,
            }),
            turn: TurnProgress::NotAsked,
            tx,
            last_cli_version: Arc::clone(&self.last_cli_version),
        }
    }

    fn start(&self, mut request: StartRequest) -> Result<CodexEventStream, InformationError> {
        if self.config.activation == CodexActivation::LockedUntilS09
            || self.config.host_env.api_key == CodexApiKeyEnv::Present
        {
            return Err(unavailable());
        }
        let work_dir = create_work_dir(&self.config.work_root).map_err(|_error| unavailable())?;
        let Ok(mut command) =
            self.build_command(request.kind, &work_dir, request.attachment.as_ref())
        else {
            remove_dir(&work_dir);
            return Err(unavailable());
        };
        learn_own_group();
        let Ok(child) = command.spawn() else {
            remove_dir(&work_dir);
            return Err(unavailable());
        };
        let pid = child.id();
        let process = RunProcess::new(pid);
        let mut guard = RunGuard {
            child,
            process: Arc::clone(&process),
            registration: None,
            work_dir,
        };
        if let Some(notice) = request
            .attachment
            .as_mut()
            .and_then(CodexMcpAttachment::take_notice)
        {
            notice.notify(ProcessId::try_new(pid).ok());
        }
        let (Some(stdin), Some(stdout)) = (guard.child.stdin.take(), guard.child.stdout.take())
        else {
            return Err(unavailable());
        };
        guard.registration = request
            .run
            .as_ref()
            .map(|run| self.active.register(run, &process));
        let (tx, rx) = mpsc::sync_channel(64_usize);
        let session = self.reader_session(request, &guard.work_dir, tx);
        let thread = std::thread::Builder::new()
            .name(String::from("codex-app-server-reader"))
            .spawn(move || finish_session(session, stdin, stdout, guard));
        if thread.is_err() {
            return Err(unavailable());
        }
        Ok(CodexEventStream {
            rx,
            process,
            closed: StreamClosed::No,
        })
    }
}

impl AiProvider for CodexProvider {
    type Stream = CodexEventStream;

    fn run(
        &self,
        spec: RunSpec,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        let prompt = match spec.input() {
            RunInput::Analysis(prompt) => String::from(prompt.as_str()),
            RunInput::Collection(query) => collection_prompt(query),
        };
        let model = self.config.resolve_model(spec.model());
        std::future::ready(self.start(StartRequest {
            run: Some(spec.id().clone()),
            kind: spec.kind(),
            model,
            effort: spec.effort(),
            prompt: Some(prompt),
            attachment: None,
        }))
    }

    fn resume(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        let model = self.config.resolve_model(spec.model());
        std::future::ready(self.start(StartRequest {
            run: Some(spec.id().clone()),
            kind: spec.kind(),
            model,
            effort: spec.effort(),
            prompt: Some(resumed_prompt(&history, &message)),
            attachment: None,
        }))
    }

    fn usage(&self) -> impl Future<Output = Result<AiUsage, InformationError>> + Send {
        std::future::ready(Ok(AiUsage::Unknown))
    }

    fn interrupt(
        &self,
        run: &AiRunId,
    ) -> impl Future<Output = Result<(), InformationError>> + Send {
        let _outcome = self.active.interrupt(run);
        std::future::ready(Ok(()))
    }

    fn verify_isolation(
        &self,
        kind: RunKind,
    ) -> impl Future<Output = Result<IsolationCheck, InformationError>> + Send {
        std::future::ready(self.verify_now(kind, None))
    }
}

impl CliVersionSource for CodexProvider {
    fn observed_version(&self) -> impl Future<Output = Option<CliVersion>> + Send {
        let observed = self
            .last_cli_version()
            .and_then(|version| CliVersion::try_new(&version).ok());
        std::future::ready(observed)
    }
}

fn record_cli_version(slot: &RwLock<Option<String>>, version: &str) {
    let mut guard = match slot.write() {
        Ok(locked) => locked,
        Err(poisoned) => poisoned.into_inner(),
    };
    *guard = Some(String::from(version));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StreamClosed {
    No,
    Yes,
    Failed(StreamFailure),
}

#[derive(Debug)]
enum ReaderMessage {
    Event(AiEvent),
    End,
    Failed(InformationError),
}

pub struct CodexEventStream {
    rx: mpsc::Receiver<ReaderMessage>,
    process: Arc<RunProcess>,
    closed: StreamClosed,
}

impl fmt::Debug for CodexEventStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CodexEventStream")
            .field("closed", &self.closed)
            .finish_non_exhaustive()
    }
}

impl Drop for CodexEventStream {
    fn drop(&mut self) {
        let _outcome = self.stop_if_open();
    }
}

impl AiEventStream for CodexEventStream {
    fn stream_failure(&self) -> Option<StreamFailure> {
        match self.closed {
            StreamClosed::Failed(failure) => Some(failure),
            StreamClosed::No | StreamClosed::Yes => None,
        }
    }
    fn next(&mut self) -> impl Future<Output = Result<Option<AiEvent>, InformationError>> + Send {
        std::future::ready(self.next_now())
    }
}

impl CodexEventStream {
    fn stop_if_open(&mut self) -> SignalOutcome {
        match self.closed {
            StreamClosed::No => {
                self.closed = StreamClosed::Yes;
                self.process.kill()
            }
            StreamClosed::Yes | StreamClosed::Failed(_) => SignalOutcome::NotSent,
        }
    }

    fn next_now(&mut self) -> Result<Option<AiEvent>, InformationError> {
        if self.closed != StreamClosed::No {
            return Ok(None);
        }
        match self.rx.recv_timeout(STREAM_IDLE_LIMIT) {
            Ok(ReaderMessage::Event(event)) => Ok(Some(event)),
            Ok(ReaderMessage::End) => {
                self.closed = StreamClosed::Yes;
                Ok(None)
            }
            Ok(ReaderMessage::Failed(error)) => {
                self.closed = StreamClosed::Yes;
                Err(error)
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let _outcome = self.stop_if_open();
                self.closed =
                    StreamClosed::Failed(StreamFailure::new(StreamFailureKind::IdleTimeout));
                Err(InformationError::Unavailable(ResetTime::NotProvided))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                self.closed =
                    StreamClosed::Failed(StreamFailure::new(StreamFailureKind::Disconnected));
                Err(InformationError::Unavailable(ResetTime::NotProvided))
            }
        }
    }
}

struct PendingTurn {
    prompt: String,
    model: ModelName,
    effort: ReasoningEffort,
}

struct ReaderSession {
    decoder: CodexAppServerDecoder,
    initialize_handshake: InitializeHandshake,
    thread_start: Value,
    pending_turn: Option<PendingTurn>,
    turn: TurnProgress,
    tx: mpsc::SyncSender<ReaderMessage>,
    last_cli_version: Arc<RwLock<Option<String>>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TurnProgress {
    NotAsked,
    Asked,
    Completed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    AwaitingIsolation,
    Streaming,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineStep {
    Continue,
    Stop(Option<InformationError>),
    OutputEnded(Option<InformationError>),
    ReceiverGone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CliOutput {
    Open,
    Ended,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TurnRequest {
    Written,
    NothingToAsk,
    WriteFailed,
}

struct SessionEnd {
    sender: mpsc::SyncSender<ReaderMessage>,
    last: Option<ReaderMessage>,
    output: CliOutput,
}

const fn last_message(failure: Option<InformationError>) -> ReaderMessage {
    match failure {
        Some(error) => ReaderMessage::Failed(error),
        None => ReaderMessage::End,
    }
}

const fn isolation_of(event: &AiEvent) -> Option<IsolationCheck> {
    match event {
        AiEvent::IsolationChecked(check) => Some(*check),
        AiEvent::TextDelta(_)
        | AiEvent::ToolCall { .. }
        | AiEvent::WebSearch { .. }
        | AiEvent::TokenUsage(_)
        | AiEvent::Quota(_)
        | AiEvent::RateLimited { .. }
        | AiEvent::ModelRerouted(_)
        | AiEvent::ActualModel(_)
        | AiEvent::McpUnavailable
        | AiEvent::Unknown(_) => None,
    }
}

const fn invalid() -> InformationError {
    InformationError::InvalidResponse(ResponseMismatch::Validation)
}

const fn unavailable() -> InformationError {
    InformationError::Unavailable(ResetTime::NotProvided)
}

impl ReaderSession {
    fn run(mut self, stdin: ChildStdin, reader: &mut BufReader<ChildStdout>) -> SessionEnd {
        let mut held = Some(stdin);
        let opening = opening_requests(self.initialize_handshake, &self.thread_start);
        if opening
            .iter()
            .any(|request| write_request(held.as_mut(), request).is_err())
        {
            return SessionEnd {
                sender: self.tx,
                last: Some(ReaderMessage::Failed(unavailable())),
                output: CliOutput::Open,
            };
        }
        self.drive_loop(held, reader, Phase::AwaitingIsolation)
    }

    fn run_warm(mut self, stdin: ChildStdin, reader: &mut BufReader<ChildStdout>) -> SessionEnd {
        self.drive_loop(Some(stdin), reader, Phase::Streaming)
    }

    fn drive_loop(
        &mut self,
        mut held: Option<ChildStdin>,
        reader: &mut BufReader<ChildStdout>,
        mut phase: Phase,
    ) -> SessionEnd {
        loop {
            let step = self.read_one(reader, &mut phase, &mut held);
            match step {
                LineStep::Continue => {}
                LineStep::Stop(failure) => {
                    return SessionEnd {
                        sender: self.tx.clone(),
                        last: Some(last_message(failure)),
                        output: CliOutput::Open,
                    };
                }
                LineStep::OutputEnded(failure) => {
                    return SessionEnd {
                        sender: self.tx.clone(),
                        last: Some(last_message(failure)),
                        output: CliOutput::Ended,
                    };
                }
                LineStep::ReceiverGone => {
                    return SessionEnd {
                        sender: self.tx.clone(),
                        last: None,
                        output: CliOutput::Open,
                    };
                }
            }
        }
    }

    fn read_one(
        &mut self,
        reader: &mut BufReader<ChildStdout>,
        phase: &mut Phase,
        held: &mut Option<ChildStdin>,
    ) -> LineStep {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0_usize) => {
                return LineStep::OutputEnded(self.failure_at_end_of_output());
            }
            Ok(_) if line.len() > MAX_LINE_BYTES => return LineStep::Stop(Some(invalid())),
            Ok(_) => {}
            Err(_error) => return LineStep::OutputEnded(Some(unavailable())),
        }
        match (self.initialize_handshake, *phase) {
            (InitializeHandshake::Send, Phase::AwaitingIsolation)
                if is_initialize_result(&line) =>
            {
                return LineStep::Continue;
            }
            (
                InitializeHandshake::Send | InitializeHandshake::Skip,
                Phase::AwaitingIsolation | Phase::Streaming,
            ) => {}
        }
        let Ok(events) = self.decoder.decode_line(&line) else {
            return LineStep::Stop(Some(invalid()));
        };
        if let Some(version) = self.decoder.last_cli_version() {
            record_cli_version(&self.last_cli_version, version);
        }
        for event in events {
            let step = self.forward(event, phase, held);
            if step != LineStep::Continue {
                return step;
            }
        }
        if is_turn_completed(&line) {
            self.turn = TurnProgress::Completed;
            *held = None;
        }
        LineStep::Continue
    }

    fn failure_at_end_of_output(&self) -> Option<InformationError> {
        match (self.decoder.clone().finish(), self.turn) {
            (Err(_), _) | (Ok(()), TurnProgress::Asked) => Some(invalid()),
            (Ok(()), TurnProgress::NotAsked | TurnProgress::Completed) => None,
        }
    }

    fn forward(
        &mut self,
        event: AiEvent,
        phase: &mut Phase,
        held: &mut Option<ChildStdin>,
    ) -> LineStep {
        let isolation = isolation_of(&event);
        if self.tx.send(ReaderMessage::Event(event)).is_err() {
            return LineStep::ReceiverGone;
        }
        match (*phase, isolation) {
            (Phase::AwaitingIsolation, Some(IsolationCheck::Passed)) => {
                *phase = Phase::Streaming;
                match self.send_turn(held) {
                    TurnRequest::Written => {
                        self.turn = TurnProgress::Asked;
                        LineStep::Continue
                    }
                    TurnRequest::NothingToAsk => LineStep::Stop(None),
                    TurnRequest::WriteFailed => LineStep::Stop(Some(invalid())),
                }
            }
            (_, Some(IsolationCheck::Rejected(_))) => LineStep::Stop(None),
            (Phase::AwaitingIsolation | Phase::Streaming, _) => LineStep::Continue,
        }
    }

    fn send_turn(&mut self, held: &mut Option<ChildStdin>) -> TurnRequest {
        let Some(turn) = self.pending_turn.take() else {
            return TurnRequest::NothingToAsk;
        };
        let request = turn_start_request(&turn.prompt, &turn.model, turn.effort);
        match write_request(held.as_mut(), &request) {
            Ok(()) => TurnRequest::Written,
            Err(_error) => TurnRequest::WriteFailed,
        }
    }
}

struct CodexHandshakeInput {
    guard: RunGuard,
    stdin: ChildStdin,
    stdout: ChildStdout,
    thread_start: Value,
}

fn read_warm_isolation_with_timeout(
    reader: &mut BufReader<ChildStdout>,
    decoder: &mut CodexAppServerDecoder,
    handshake: InitializeHandshake,
    timeout: std::time::Duration,
    cancel: &CodexPreflightCancel,
) -> Result<IsolationCheck, InformationError> {
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let cancel_for_timer = cancel.clone();
    let Ok(timer_thread) = std::thread::Builder::new()
        .name(String::from("codex-preflight-timeout"))
        .spawn(move || match done_rx.recv_timeout(timeout) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => cancel_for_timer.cancel(),
        })
    else {
        return Err(unavailable());
    };
    let result = read_warm_isolation_check(reader, decoder, handshake);
    let _signaled = done_tx.send(());
    let _joined = timer_thread.join();
    result
}

fn read_warm_isolation_check(
    reader: &mut BufReader<ChildStdout>,
    decoder: &mut CodexAppServerDecoder,
    handshake: InitializeHandshake,
) -> Result<IsolationCheck, InformationError> {
    for _step in 0_usize..MAX_WARM_HANDSHAKE_LINES {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0_usize) => return Err(invalid()),
            Ok(_) if line.len() > MAX_LINE_BYTES => return Err(invalid()),
            Ok(_) => {}
            Err(_error) => return Err(unavailable()),
        }
        match handshake {
            InitializeHandshake::Send if is_initialize_result(&line) => continue,
            InitializeHandshake::Send | InitializeHandshake::Skip => {}
        }
        let Ok(events) = decoder.decode_line(&line) else {
            return Err(invalid());
        };
        if let Some(check) = events.iter().find_map(isolation_of) {
            return Ok(check);
        }
    }
    Err(invalid())
}

fn opening_requests(handshake: InitializeHandshake, thread_start: &Value) -> Vec<Value> {
    let mut opening = Vec::new();
    match handshake {
        InitializeHandshake::Send => {
            opening.push(json!({
                "jsonrpc": "2.0",
                "id": 0_i32,
                "method": "initialize",
                "params": {"clientInfo": {"name": "stock-copilot", "version": "0.5.22"}}
            }));
            opening.push(json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}));
        }
        InitializeHandshake::Skip => {}
    }
    opening.push(thread_start.clone());
    opening.push(
        json!({"jsonrpc": "2.0", "id": 2_i32, "method": "mcpServerStatus/list", "params": {}}),
    );
    opening
}

fn turn_start_request(prompt: &str, model: &ModelName, effort: ReasoningEffort) -> Value {
    let mut params = serde_json::Map::new();
    params.insert(
        String::from("input"),
        json!([{"type": "text", "text": prompt}]),
    );
    params.insert(
        String::from("model"),
        Value::String(String::from(model.as_str())),
    );
    if let Some(effort_value) = effort_label(effort) {
        params.insert(
            String::from("effort"),
            Value::String(String::from(effort_value)),
        );
    }
    json!({
        "jsonrpc": "2.0",
        "id": 3_i32,
        "method": "turn/start",
        "params": Value::Object(params)
    })
}

fn is_initialize_result(line: &str) -> bool {
    serde_json::from_str::<Value>(line)
        .ok()
        .and_then(|value| value.as_object().cloned())
        .is_some_and(|object| {
            object.get("id").and_then(Value::as_i64) == Some(0_i64)
                && object
                    .get("result")
                    .and_then(Value::as_object)
                    .is_some_and(|result| {
                        !result.contains_key("sandbox") && !result.contains_key("data")
                    })
        })
}

const fn effort_label(effort: ReasoningEffort) -> Option<&'static str> {
    match effort {
        ReasoningEffort::Default => None,
        ReasoningEffort::Low => Some("low"),
        ReasoningEffort::Medium => Some("medium"),
        ReasoningEffort::High => Some("high"),
        ReasoningEffort::XHigh | ReasoningEffort::Max => Some("xhigh"),
    }
}

fn is_turn_completed(line: &str) -> bool {
    serde_json::from_str::<Value>(line)
        .ok()
        .and_then(|value| {
            value
                .get("method")
                .and_then(Value::as_str)
                .map(|method| method == "turn/completed")
        })
        .is_some_and(|completed| completed)
}

fn write_request(stdin: Option<&mut ChildStdin>, request: &Value) -> std::io::Result<()> {
    let Some(pipe) = stdin else {
        return Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe));
    };
    let encoded = serde_json::to_string(request)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
    writeln!(pipe, "{encoded}")?;
    pipe.flush()
}

fn create_work_dir(root: &Path) -> std::io::Result<PathBuf> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700_u32)
        .create(root)?;
    let seq = WORKSPACE_SEQUENCE.fetch_add(1_u64, Ordering::Relaxed);
    let dir = root.join(format!("codex-work-{}-{seq}", std::process::id()));
    DirBuilder::new().mode(0o700_u32).create(&dir)?;
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700_u32))?;
    Ok(dir)
}

fn remove_dir(dir: &Path) {
    let is_real_dir =
        fs::symlink_metadata(dir).is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink());
    if is_real_dir {
        match fs::remove_dir_all(dir) {
            Ok(()) | Err(_) => {}
        }
    }
}

fn closing_message(stop: StopRequest, last: Option<ReaderMessage>) -> Option<ReaderMessage> {
    match stop {
        StopRequest::NotRequested => last,
        StopRequest::Interrupted => last.map(|_ended| ReaderMessage::End),
    }
}

fn finish_session(
    session: ReaderSession,
    stdin: ChildStdin,
    stdout: ChildStdout,
    mut guard: RunGuard,
) {
    let mut reader = BufReader::new(stdout);
    let ended = session.run(stdin, &mut reader);
    complete_finished_session(ended, reader, &mut guard);
}

fn finish_warm_session(
    session: ReaderSession,
    stdin: ChildStdin,
    mut reader: BufReader<ChildStdout>,
    mut guard: RunGuard,
) {
    let ended = session.run_warm(stdin, &mut reader);
    complete_finished_session(ended, reader, &mut guard);
}

fn complete_finished_session(
    ended: SessionEnd,
    reader: BufReader<ChildStdout>,
    guard: &mut RunGuard,
) {
    match ended.output {
        CliOutput::Open => await_exit(reader),
        CliOutput::Ended => {}
    }
    let stop = guard.finish();
    if let Some(message) = closing_message(stop, ended.last) {
        match ended.sender.send(message) {
            Ok(()) | Err(_) => {}
        }
    }
}

fn await_exit(mut reader: BufReader<ChildStdout>) {
    let (done, finished) = mpsc::channel::<()>();
    let drain = std::thread::Builder::new()
        .name(String::from("codex-app-server-drain"))
        .spawn(move || {
            let mut sink = [0_u8; 4096];
            loop {
                match reader.read(&mut sink) {
                    Ok(0_usize) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            match done.send(()) {
                Ok(()) | Err(_) => {}
            }
        });
    if drain.is_ok() {
        match finished.recv_timeout(STOP_GRACE) {
            Ok(()) | Err(_) => {}
        }
    }
}

fn collection_prompt(query: &CollectionQuery) -> String {
    match query {
        CollectionQuery::CodeTopics {
            instruments,
            topics,
        } => {
            let symbols: Vec<&str> = instruments.iter().map(domain::Symbol::as_str).collect();
            let labels: Vec<String> = topics.iter().map(|topic| format!("{topic:?}")).collect();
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

fn resumed_prompt(history: &ChatHistory, message: &UntrustedText) -> String {
    if history.messages().is_empty() {
        return String::from(message.as_untrusted_str());
    }
    let mut combined = String::from("<conversation_history>\n");
    for entry in history.messages() {
        combined.push_str(match entry.role() {
            ChatRole::User => "user: ",
            ChatRole::Assistant => "assistant: ",
        });
        combined.push_str(entry.text().as_untrusted_str());
        combined.push('\n');
    }
    combined.push_str("</conversation_history>\n");
    combined.push_str(message.as_untrusted_str());
    combined
}
