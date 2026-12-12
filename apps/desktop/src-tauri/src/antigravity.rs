use crate::ai_runtime::{AttachableAi, BridgeLocation, McpRunLink};
use application::{
    AiEvent, AiEventStream, AiProvider, AiRunId, AiUsage, AnalysisToolAllowance, ChatHistory,
    ChatRole, CollectionQuery, InformationError, IsolationCheck, IsolationFailure, ModelName,
    ModelSelection, ProcessId, ReasoningEffort, ResetTime, ResponseMismatch, RunInput, RunKind,
    RunPurpose, RunSpec, SecretValue, StreamFailure, StreamFailureKind, ToolStatus,
    check_analysis_tool,
};
use domain::UntrustedText;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock, mpsc};

#[cfg(test)]
mod contract_tests;

const GEMINI_API_KEY_ENV: &str = "GEMINI_API_KEY";
const MCP_TOKEN_ENV: &str = "STOCK_MCP_TOKEN";
const ANALYSIS_MCP_SERVER: &str = "stock";
const ANALYSIS_PLUGIN_SERVER: &str = "stock_stock";
const GEMINI_CARBON_MODEL: &str = "gemini-4-carbon";
const REQUIRED_PERMISSION_MODE: &str = "request-review";
const VERSION_OUTPUT_LIMIT: u64 = 256;
const COLLECTION_SETTINGS: &str = r#"{"toolPermission":"request-review","agentMode":"","permissions":{"deny":["command(*)","write_file(*)","read_file(*)","mcp(*)","execute_url(*)","download_url(*)"]}}"#;
const ANALYSIS_SETTINGS: &str = r#"{"toolPermission":"request-review","agentMode":"","permissions":{"allow":["mcp(stock_stock/*)"],"deny":["command(*)","write_file(*)","read_file(*)","execute_url(*)","download_url(*)"]}}"#;
const COLLECTION_TOOLS: [&str; 2] = ["search_web", "read_url_content"];
const MAX_OUTPUT_BYTES: u64 = 1_048_576_u64;
const MAX_ANALYSIS_OUTPUT_BYTES: u64 = 16_777_216_u64;
const MAX_UNTRUSTED_BYTES: usize = 65_536_usize;
const STOP_GRACE_STEPS: u32 = 200_u32;
const STREAM_IDLE_LIMIT: std::time::Duration = std::time::Duration::from_secs(300);
const PROBE_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);
const VERSION_LIMIT: std::time::Duration = std::time::Duration::from_secs(5);
const STOP_GRACE: std::time::Duration = std::time::Duration::from_secs(2);
const VERSION_STEP: std::time::Duration = VERSION_LIMIT.saturating_add(STOP_GRACE);
const PROBE_STEP: std::time::Duration = PROBE_LIMIT.saturating_add(STOP_GRACE);
pub const CHECK_LIMIT: std::time::Duration = VERSION_STEP
    .saturating_add(VERSION_STEP)
    .saturating_add(PROBE_STEP)
    .saturating_add(PROBE_STEP);

static WORKSPACE_SEQUENCE: AtomicU64 = AtomicU64::new(1_u64);

#[derive(Clone, PartialEq, Eq)]
pub struct AntigravityHostEnvironment {
    home: String,
    path: String,
    user: String,
}

impl fmt::Debug for AntigravityHostEnvironment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AntigravityHostEnvironment")
    }
}

impl AntigravityHostEnvironment {
    #[must_use]
    pub const fn new(home: String, path: String, user: String) -> Self {
        Self { home, path, user }
    }

    fn child_env(&self) -> [(&'static str, String); 3] {
        [
            ("HOME", self.home.clone()),
            ("PATH", self.path.clone()),
            ("USER", self.user.clone()),
        ]
    }
}

pub struct AntigravityConfig {
    executable: PathBuf,
    work_root: PathBuf,
    host_env: AntigravityHostEnvironment,
    api_key: SecretValue,
    default_model: ModelName,
    probe_limit: std::time::Duration,
    version_limit: std::time::Duration,
    bridge: Option<BridgeLocation>,
    analysis_tools: BTreeSet<String>,
    chat_system_prompt: Option<String>,
}

impl fmt::Debug for AntigravityConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AntigravityConfig")
            .field("executable", &self.executable)
            .field("default_model", &self.default_model)
            .field("has_bridge", &self.bridge.is_some())
            .field("analysis_tool_count", &self.analysis_tools.len())
            .finish_non_exhaustive()
    }
}

impl AntigravityConfig {
    #[must_use]
    pub const fn new(
        executable: PathBuf,
        work_root: PathBuf,
        host_env: AntigravityHostEnvironment,
        api_key: SecretValue,
        default_model: ModelName,
    ) -> Self {
        Self {
            executable,
            work_root,
            host_env,
            api_key,
            default_model,
            probe_limit: PROBE_LIMIT,
            version_limit: VERSION_LIMIT,
            bridge: None,
            analysis_tools: BTreeSet::new(),
            chat_system_prompt: None,
        }
    }

    #[must_use]
    pub const fn with_version_limit(mut self, limit: std::time::Duration) -> Self {
        self.version_limit = limit;
        self
    }

    #[must_use]
    pub const fn with_probe_limit(mut self, limit: std::time::Duration) -> Self {
        self.probe_limit = limit;
        self
    }

    #[must_use]
    pub fn with_bridge(mut self, bridge: BridgeLocation) -> Self {
        self.bridge = Some(bridge);
        self
    }

    #[must_use]
    pub fn with_analysis_tools(mut self, analysis_tools: BTreeSet<String>) -> Self {
        self.analysis_tools = analysis_tools;
        self
    }

    #[must_use]
    pub fn with_chat_system_prompt(mut self, prompt: String) -> Self {
        self.chat_system_prompt = Some(prompt);
        self
    }

    fn resolve_model(&self, selection: &ModelSelection) -> ModelName {
        match selection {
            ModelSelection::Named(model) => model.clone(),
            ModelSelection::Default | ModelSelection::Highest | ModelSelection::Fast => {
                self.default_model.clone()
            }
        }
    }
}

#[derive(Clone, Default)]
struct ActiveRuns(Arc<RwLock<BTreeMap<String, u32>>>);

impl fmt::Debug for ActiveRuns {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ActiveRuns")
    }
}

impl ActiveRuns {
    fn track(&self, run: &str, pgid: u32) -> Result<(), InformationError> {
        self.0
            .write()
            .map(|mut runs| {
                let _previous = runs.insert(String::from(run), pgid);
            })
            .map_err(|_poisoned| unavailable())
    }

    fn forget(&self, run: &str, pgid: u32) {
        if let Ok(mut runs) = self.0.write()
            && runs.get(run) == Some(&pgid)
        {
            let _removed = runs.remove(run);
        }
    }

    fn stop(&self, run: &str) {
        let target = self.0.read().ok().and_then(|runs| runs.get(run).copied());
        if let Some(pgid) = target {
            send_signal(pgid, "KILL");
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spawning {
    Open,
    Closed,
}

#[derive(Debug)]
struct Groups {
    spawning: Spawning,
    alive: BTreeSet<u32>,
}

#[derive(Clone)]
struct LiveGroups(Arc<RwLock<Groups>>);

impl Default for LiveGroups {
    fn default() -> Self {
        Self(Arc::new(RwLock::new(Groups {
            spawning: Spawning::Open,
            alive: BTreeSet::new(),
        })))
    }
}

impl fmt::Debug for LiveGroups {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LiveGroups")
    }
}

impl LiveGroups {
    fn open(&self) -> bool {
        self.0
            .read()
            .is_ok_and(|groups| groups.spawning == Spawning::Open)
    }

    fn enter(&self, pgid: u32) -> Option<LiveGroup> {
        let mut groups = self.0.write().ok()?;
        match groups.spawning {
            Spawning::Open => {
                let _new = groups.alive.insert(pgid);
                Some(LiveGroup {
                    groups: self.clone(),
                    pgid,
                })
            }
            Spawning::Closed => None,
        }
    }

    fn close(&self) -> Vec<u32> {
        match self.0.write() {
            Ok(mut groups) => {
                groups.spawning = Spawning::Closed;
                groups.alive.iter().copied().collect()
            }
            Err(_poisoned) => Vec::new(),
        }
    }
}

struct LiveGroup {
    groups: LiveGroups,
    pgid: u32,
}

impl Drop for LiveGroup {
    fn drop(&mut self) {
        if let Ok(mut groups) = self.groups.0.write() {
            let _gone = groups.alive.remove(&self.pgid);
        }
    }
}

enum SpawnMode {
    Collection,
    Analysis {
        purpose: RunPurpose,
        link: Option<McpRunLink>,
    },
}

struct PreparedSpawn {
    work_dir: PathBuf,
    settings: &'static str,
    mcp_token: Option<String>,
    binder: Option<crate::ai_runtime::ParentPidBinder>,
}

struct SpawnedCli {
    live: LiveGroup,
    child: Child,
    stdin: ChildStdin,
    stdout: ChildStdout,
    work_dir: PathBuf,
}

struct RunningCli {
    spawned: SpawnedCli,
    prompt: String,
    run: String,
    active: ActiveRuns,
}

struct RunningAnalysis {
    running: RunningCli,
    allowed_tools: BTreeSet<String>,
}

struct AnalysisStart {
    run: AiRunId,
    model: ModelName,
    effort: ReasoningEffort,
    purpose: RunPurpose,
    prompt: String,
    link: McpRunLink,
}

#[derive(Debug)]
pub struct AntigravityProvider {
    config: AntigravityConfig,
    active: ActiveRuns,
    live: LiveGroups,
}

impl AntigravityProvider {
    #[must_use]
    pub fn new(config: AntigravityConfig) -> Self {
        Self {
            config,
            active: ActiveRuns::default(),
            live: LiveGroups::default(),
        }
    }

    pub fn shutdown(&self) {
        for pgid in self.live.close() {
            send_signal(pgid, "KILL");
        }
    }

    fn api_key(&self) -> Option<&str> {
        std::str::from_utf8(self.config.api_key.as_exposed_secret())
            .ok()
            .filter(|key| !key.trim().is_empty())
    }

    fn prepare_spawn(&self, mode: SpawnMode) -> Result<PreparedSpawn, InformationError> {
        let (settings, purpose, link) = match mode {
            SpawnMode::Collection => (COLLECTION_SETTINGS, None, None),
            SpawnMode::Analysis { purpose, link } => (ANALYSIS_SETTINGS, Some(purpose), link),
        };
        let (bridge_path, mcp_token) = match &link {
            Some(attached) => {
                if self.config.analysis_tools.is_empty() {
                    return Err(unavailable());
                }
                let bridge = self
                    .config
                    .bridge
                    .as_ref()
                    .and_then(BridgeLocation::get)
                    .ok_or_else(unavailable)?;
                let token = std::str::from_utf8(attached.token.as_exposed_secret())
                    .ok()
                    .filter(|value| !value.is_empty())
                    .ok_or_else(unavailable)?;
                (Some(bridge), Some(String::from(token)))
            }
            None => (None, None),
        };
        let work_dir = create_work_dir(&self.config.work_root).map_err(|_error| unavailable())?;
        if purpose == Some(RunPurpose::Chat)
            && let Some(chat_prompt) = self.config.chat_system_prompt.as_deref()
            && prepare_chat_rules(&work_dir, chat_prompt).is_err()
        {
            remove_dir(&work_dir);
            return Err(unavailable());
        }
        let binder = match (bridge_path, link) {
            (Some(bridge), Some(attached)) => {
                if prepare_plugin_files(&work_dir, bridge, &attached.socket_path).is_err() {
                    remove_dir(&work_dir);
                    return Err(unavailable());
                }
                Some(attached.binder)
            }
            (None, _) | (_, None) => None,
        };
        Ok(PreparedSpawn {
            work_dir,
            settings,
            mcp_token,
            binder,
        })
    }

    fn build_command(
        &self,
        model: &ModelName,
        effort: ReasoningEffort,
        prepared: &PreparedSpawn,
    ) -> Command {
        let mut command = Command::new(&self.config.executable);
        command.args([
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--disable-slash-commands",
            "--model",
            model.as_str(),
        ]);
        if let Some(level) = effort_arg(model, effort) {
            command.args(["--effort", level]);
        }
        command
            .args(["--settings", prepared.settings])
            .current_dir(&prepared.work_dir)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0_i32);
        for (key, value) in self.config.host_env.child_env() {
            command.env(key, value);
        }
        if let Some(api_key) = self.api_key() {
            command.env(GEMINI_API_KEY_ENV, api_key);
        }
        if let Some(token) = prepared.mcp_token.as_deref() {
            command.env(MCP_TOKEN_ENV, token);
        }
        command
    }

    fn spawn(
        &self,
        model: &ModelName,
        effort: ReasoningEffort,
        mode: SpawnMode,
    ) -> Result<SpawnedCli, InformationError> {
        if !self.live.open() {
            return Err(unavailable());
        }
        let prepared = self.prepare_spawn(mode)?;
        let mut command = self.build_command(model, effort, &prepared);
        let PreparedSpawn {
            work_dir, binder, ..
        } = prepared;
        let Ok(mut child) = command.spawn() else {
            remove_dir(&work_dir);
            return Err(unavailable());
        };
        if let Some(parent_binder) = binder {
            parent_binder.bind(ProcessId::try_new(child.id()).ok());
        }
        let Some(live) = self.live.enter(child.id()) else {
            kill_group(&mut child);
            remove_dir(&work_dir);
            return Err(unavailable());
        };
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            kill_group(&mut child);
            remove_dir(&work_dir);
            return Err(unavailable());
        };
        Ok(SpawnedCli {
            live,
            child,
            stdin,
            stdout,
            work_dir,
        })
    }

    fn start_collection(
        &self,
        run: &AiRunId,
        model: &ModelName,
        effort: ReasoningEffort,
        prompt: String,
    ) -> Result<AntigravityEventStream, InformationError> {
        let mut spawned = self.spawn(model, effort, SpawnMode::Collection)?;
        let pgid = spawned.child.id();
        if let Err(error) = self.active.track(run.as_str(), pgid) {
            kill_group(&mut spawned.child);
            remove_dir(&spawned.work_dir);
            return Err(error);
        }
        let running = RunningCli {
            spawned,
            prompt,
            run: String::from(run.as_str()),
            active: self.active.clone(),
        };
        let (tx, rx) = mpsc::sync_channel(8_usize);
        let thread = std::thread::Builder::new()
            .name(String::from("antigravity-cli-reader"))
            .spawn(move || finish_process(running, &tx));
        if thread.is_err() {
            send_signal(pgid, "KILL");
            self.active.forget(run.as_str(), pgid);
            return Err(unavailable());
        }
        Ok(AntigravityEventStream {
            rx,
            pgid,
            closed: StreamClosed::No,
            failure: None,
        })
    }

    fn start_analysis(
        &self,
        request: AnalysisStart,
    ) -> Result<AntigravityEventStream, InformationError> {
        let mut spawned = self.spawn(
            &request.model,
            request.effort,
            SpawnMode::Analysis {
                purpose: request.purpose,
                link: Some(request.link),
            },
        )?;
        let pgid = spawned.child.id();
        if let Err(error) = self.active.track(request.run.as_str(), pgid) {
            kill_group(&mut spawned.child);
            remove_dir(&spawned.work_dir);
            return Err(error);
        }
        let running = RunningAnalysis {
            running: RunningCli {
                spawned,
                prompt: request.prompt,
                run: String::from(request.run.as_str()),
                active: self.active.clone(),
            },
            allowed_tools: self.config.analysis_tools.clone(),
        };
        let (tx, rx) = mpsc::sync_channel(64_usize);
        let thread = std::thread::Builder::new()
            .name(String::from("antigravity-analysis-reader"))
            .spawn(move || finish_analysis_process(running, &tx));
        if thread.is_err() {
            send_signal(pgid, "KILL");
            self.active.forget(request.run.as_str(), pgid);
            return Err(unavailable());
        }
        Ok(AntigravityEventStream {
            rx,
            pgid,
            closed: StreamClosed::No,
            failure: None,
        })
    }

    fn version(&self) -> Option<application::CliVersion> {
        let mut command = Command::new(&self.config.executable);
        command
            .arg("--version")
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0_i32);
        for (key, value) in self.config.host_env.child_env() {
            command.env(key, value);
        }
        if !self.live.open() {
            return None;
        }
        let mut child = command.spawn().ok()?;
        let Some(_live) = self.live.enter(child.id()) else {
            kill_group(&mut child);
            return None;
        };
        let Some(stdout) = child.stdout.take() else {
            kill_group(&mut child);
            return None;
        };
        let (tx, rx) = mpsc::sync_channel(1_usize);
        let reader = std::thread::Builder::new()
            .name(String::from("antigravity-cli-version"))
            .spawn(move || {
                let mut printed = String::new();
                let _read = stdout
                    .take(VERSION_OUTPUT_LIMIT)
                    .read_to_string(&mut printed);
                let _sent = tx.send(printed);
            });
        let printed = match reader {
            Ok(_handle) => rx.recv_timeout(self.config.version_limit).ok(),
            Err(_error) => None,
        };
        kill_group(&mut child);
        let text = printed?;
        let word = text.lines().next()?.split_whitespace().next_back()?;
        application::CliVersion::try_new(word).ok()
    }

    fn probe(&self, mode: SpawnMode) -> Result<IsolationCheck, InformationError> {
        let SpawnedCli {
            live: _live,
            mut child,
            stdin,
            stdout,
            work_dir,
        } = self.spawn(&self.config.default_model, ReasoningEffort::Default, mode)?;
        {
            let _closed = stdin;
        }
        let (tx, rx) = mpsc::sync_channel(1_usize);
        let reader = std::thread::Builder::new()
            .name(String::from("antigravity-cli-probe"))
            .spawn(move || {
                let _sent = tx.send(read_stream(stdout));
            });
        let verdict = match reader {
            Ok(_handle) => match rx.recv_timeout(self.config.probe_limit) {
                Ok(read) => read,
                Err(_late) => StreamVerdict::Broken,
            },
            Err(_error) => StreamVerdict::Broken,
        };
        let checked = match verdict {
            StreamVerdict::Clean(_) => {
                if wait_and_stop(&mut child) {
                    Ok(IsolationCheck::Passed)
                } else {
                    Err(unavailable())
                }
            }
            StreamVerdict::Rejected(failure) => {
                kill_group(&mut child);
                Ok(IsolationCheck::Rejected(failure))
            }
            StreamVerdict::Broken => {
                kill_group(&mut child);
                Err(unavailable())
            }
        };
        remove_dir(&work_dir);
        checked
    }
}

impl application::CliVersionSource for AntigravityProvider {
    fn observed_version(&self) -> impl Future<Output = Option<application::CliVersion>> + Send {
        std::future::ready(self.version())
    }
}

impl AiProvider for AntigravityProvider {
    type Stream = AntigravityEventStream;

    fn run(
        &self,
        spec: RunSpec,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        let started = match spec.input() {
            RunInput::Analysis(_prompt) => Err(unavailable()),
            RunInput::Collection(query) => self.start_collection(
                spec.id(),
                &self.config.resolve_model(spec.model()),
                spec.effort(),
                format_collection_query(query),
            ),
        };
        std::future::ready(started)
    }

    fn resume(
        &self,
        _spec: RunSpec,
        _history: ChatHistory,
        _message: UntrustedText,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        std::future::ready(Err(unavailable()))
    }

    fn usage(&self) -> impl Future<Output = Result<AiUsage, InformationError>> + Send {
        std::future::ready(Ok(AiUsage::Unknown))
    }

    fn interrupt(
        &self,
        run: &AiRunId,
    ) -> impl Future<Output = Result<(), InformationError>> + Send {
        self.active.stop(run.as_str());
        std::future::ready(Ok(()))
    }

    fn verify_isolation(
        &self,
        kind: RunKind,
    ) -> impl Future<Output = Result<IsolationCheck, InformationError>> + Send {
        let mode = match kind {
            RunKind::Collection => SpawnMode::Collection,
            RunKind::Analysis => SpawnMode::Analysis {
                purpose: RunPurpose::Estimate,
                link: None,
            },
        };
        std::future::ready(self.probe(mode))
    }
}

impl AttachableAi for AntigravityProvider {
    fn run_with_mcp(
        &self,
        spec: RunSpec,
        link: McpRunLink,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        let started = match spec.input() {
            RunInput::Collection(_query) => Err(unavailable()),
            RunInput::Analysis(prompt) => self.start_analysis(AnalysisStart {
                run: spec.id().clone(),
                model: self.config.resolve_model(spec.model()),
                effort: spec.effort(),
                purpose: spec.purpose(),
                prompt: String::from(prompt.as_str()),
                link,
            }),
        };
        std::future::ready(started)
    }

    fn resume_with_mcp(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
        link: McpRunLink,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        let started = match spec.input() {
            RunInput::Collection(_query) => Err(unavailable()),
            RunInput::Analysis(_prompt) => self.start_analysis(AnalysisStart {
                run: spec.id().clone(),
                model: self.config.resolve_model(spec.model()),
                effort: spec.effort(),
                purpose: spec.purpose(),
                prompt: format_resumed_prompt(&history, &message),
                link,
            }),
        };
        std::future::ready(started)
    }

    fn verify_with_mcp(
        &self,
        link: McpRunLink,
    ) -> impl Future<Output = Result<IsolationCheck, InformationError>> + Send {
        std::future::ready(self.probe(SpawnMode::Analysis {
            purpose: RunPurpose::Estimate,
            link: Some(link),
        }))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StreamClosed {
    No,
    Yes,
}

#[derive(Debug)]
enum ReaderMessage {
    Event(AiEvent),
    End,
    Failed(InformationError),
}

pub struct AntigravityEventStream {
    rx: mpsc::Receiver<ReaderMessage>,
    pgid: u32,
    closed: StreamClosed,
    failure: Option<StreamFailure>,
}

impl fmt::Debug for AntigravityEventStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AntigravityEventStream")
            .field("closed", &self.closed)
            .finish_non_exhaustive()
    }
}

impl Drop for AntigravityEventStream {
    fn drop(&mut self) {
        if self.closed == StreamClosed::No {
            send_signal(self.pgid, "KILL");
        }
    }
}

impl AiEventStream for AntigravityEventStream {
    fn stream_failure(&self) -> Option<StreamFailure> {
        self.failure
    }
    fn next(&mut self) -> impl Future<Output = Result<Option<AiEvent>, InformationError>> + Send {
        std::future::ready(self.next_now())
    }
}

impl AntigravityEventStream {
    fn next_now(&mut self) -> Result<Option<AiEvent>, InformationError> {
        if self.closed == StreamClosed::Yes {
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
                self.closed = StreamClosed::Yes;
                send_signal(self.pgid, "KILL");
                self.failure = Some(StreamFailure::new(StreamFailureKind::IdleTimeout));
                Err(unavailable())
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                self.closed = StreamClosed::Yes;
                self.failure = Some(StreamFailure::new(StreamFailureKind::Disconnected));
                Err(unavailable())
            }
        }
    }
}

const fn unavailable() -> InformationError {
    InformationError::Unavailable(ResetTime::NotProvided)
}

const fn invalid() -> InformationError {
    InformationError::InvalidResponse(ResponseMismatch::Validation)
}

fn effort_arg(model: &ModelName, effort: ReasoningEffort) -> Option<&'static str> {
    match effort {
        ReasoningEffort::Default => None,
        ReasoningEffort::Low => Some("low"),
        ReasoningEffort::Medium => Some("medium"),
        ReasoningEffort::High => Some("high"),
        ReasoningEffort::XHigh | ReasoningEffort::Max => {
            if model.as_str() == GEMINI_CARBON_MODEL {
                Some("high")
            } else {
                Some("xhigh")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum StreamVerdict {
    Clean(Option<String>),
    Rejected(IsolationFailure),
    Broken,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InitSeen {
    No,
    Yes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextStreamed {
    No,
    Yes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResultSeen {
    No,
    Yes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToolSucceeded {
    No,
    Yes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum OpenToolKey {
    Indexed(i64),
    Unindexed(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SendStatus {
    Sent,
    Closed,
}

#[derive(Debug, Clone)]
struct OpenTool {
    server: UntrustedText,
    tool: UntrustedText,
    args: UntrustedText,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnalysisLoopExit {
    Eof,
    Rejected(IsolationFailure),
    Broken,
    ChannelClosed,
}

struct AnalysisStreamState {
    init: InitSeen,
    text: TextStreamed,
    result: ResultSeen,
    tool_succeeded: ToolSucceeded,
    open_tools: BTreeMap<OpenToolKey, OpenTool>,
    unindexed_sequence: u64,
}

impl AnalysisStreamState {
    const fn new() -> Self {
        Self {
            init: InitSeen::No,
            text: TextStreamed::No,
            result: ResultSeen::No,
            tool_succeeded: ToolSucceeded::No,
            open_tools: BTreeMap::new(),
            unindexed_sequence: 1_u64,
        }
    }

    fn next_unindexed_key(&mut self) -> OpenToolKey {
        let current = self.unindexed_sequence;
        self.unindexed_sequence = self.unindexed_sequence.saturating_add(1_u64);
        OpenToolKey::Unindexed(current)
    }

    fn take_open_tool(&mut self, step_index: Option<i64>, name: Option<&str>) -> Option<OpenTool> {
        if let Some(index) = step_index {
            return self.open_tools.remove(&OpenToolKey::Indexed(index));
        }
        let matched = self
            .open_tools
            .iter()
            .rev()
            .find(|(key, open)| match key {
                OpenToolKey::Indexed(_) => false,
                OpenToolKey::Unindexed(_) => {
                    name.is_none_or(|expected| open.tool.as_untrusted_str() == expected)
                }
            })
            .map(|(key, _open)| *key)?;
        self.open_tools.remove(&matched)
    }
}

fn finish_process(running: RunningCli, tx: &mpsc::SyncSender<ReaderMessage>) {
    let RunningCli {
        spawned:
            SpawnedCli {
                live: _live,
                mut child,
                stdin,
                stdout,
                work_dir,
            },
        prompt,
        run,
        active,
    } = running;
    let verdict = match send_prompt(stdin, &prompt) {
        Ok(()) => read_stream(stdout),
        Err(_error) => StreamVerdict::Broken,
    };
    active.forget(&run, child.id());
    let settled = match verdict {
        StreamVerdict::Clean(body) => {
            if wait_and_stop(&mut child) {
                StreamVerdict::Clean(body)
            } else {
                StreamVerdict::Broken
            }
        }
        StreamVerdict::Rejected(failure) => {
            kill_group(&mut child);
            StreamVerdict::Rejected(failure)
        }
        StreamVerdict::Broken => {
            kill_group(&mut child);
            StreamVerdict::Broken
        }
    };
    remove_dir(&work_dir);
    report(settled, tx);
}

fn finish_analysis_process(running: RunningAnalysis, tx: &mpsc::SyncSender<ReaderMessage>) {
    let RunningAnalysis {
        running:
            RunningCli {
                spawned:
                    SpawnedCli {
                        live: _live,
                        mut child,
                        stdin,
                        stdout,
                        work_dir,
                    },
                prompt,
                run,
                active,
            },
        allowed_tools,
    } = running;
    let mut state = AnalysisStreamState::new();
    let exit = match send_prompt(stdin, &prompt) {
        Ok(()) => stream_analysis(stdout, &allowed_tools, &mut state, tx),
        Err(_error) => AnalysisLoopExit::Broken,
    };
    active.forget(&run, child.id());
    match exit {
        AnalysisLoopExit::ChannelClosed => {
            kill_group(&mut child);
            remove_dir(&work_dir);
        }
        AnalysisLoopExit::Rejected(failure) => {
            kill_group(&mut child);
            remove_dir(&work_dir);
            close_open_tools(&mut state.open_tools, tx);
            let _checked = tx.send(ReaderMessage::Event(AiEvent::IsolationChecked(
                IsolationCheck::Rejected(failure),
            )));
            let _failed = tx.send(ReaderMessage::Failed(unavailable()));
        }
        AnalysisLoopExit::Broken => {
            kill_group(&mut child);
            remove_dir(&work_dir);
            close_open_tools(&mut state.open_tools, tx);
            let _failed = tx.send(ReaderMessage::Failed(unavailable()));
        }
        AnalysisLoopExit::Eof => finish_analysis_eof(&mut child, &work_dir, &mut state, tx),
    }
}

fn finish_analysis_eof(
    child: &mut Child,
    work_dir: &Path,
    state: &mut AnalysisStreamState,
    tx: &mpsc::SyncSender<ReaderMessage>,
) {
    if state.init == InitSeen::No {
        kill_group(child);
        remove_dir(work_dir);
        let _failed = tx.send(ReaderMessage::Failed(unavailable()));
        return;
    }
    let exited_ok = wait_and_stop(child);
    remove_dir(work_dir);
    close_open_tools(&mut state.open_tools, tx);
    if !exited_ok {
        let _failed = tx.send(ReaderMessage::Failed(unavailable()));
        return;
    }
    if state.result == ResultSeen::No {
        let _failed = tx.send(ReaderMessage::Failed(invalid()));
        return;
    }
    let _ended = tx.send(ReaderMessage::End);
}

fn close_open_tools(
    open_tools: &mut BTreeMap<OpenToolKey, OpenTool>,
    tx: &mpsc::SyncSender<ReaderMessage>,
) {
    while let Some((_index, open)) = open_tools.pop_first() {
        let _sent = tx.send(ReaderMessage::Event(AiEvent::ToolCall {
            server: open.server,
            tool: open.tool,
            args: open.args,
            result: bounded_untrusted("stream_closed"),
            status: ToolStatus::Failed,
        }));
    }
}

fn stream_analysis(
    stdout: ChildStdout,
    allowed_tools: &BTreeSet<String>,
    state: &mut AnalysisStreamState,
    tx: &mpsc::SyncSender<ReaderMessage>,
) -> AnalysisLoopExit {
    for line in BufReader::new(stdout.take(MAX_ANALYSIS_OUTPUT_BYTES)).lines() {
        let Ok(text) = line else {
            return AnalysisLoopExit::Broken;
        };
        if text.trim().is_empty() {
            continue;
        }
        let Ok(event) = serde_json::from_str::<Value>(&text) else {
            return AnalysisLoopExit::Broken;
        };
        if let Some(exit) = handle_analysis_event(&event, allowed_tools, state, tx) {
            return exit;
        }
    }
    AnalysisLoopExit::Eof
}

fn handle_analysis_event(
    event: &Value,
    allowed_tools: &BTreeSet<String>,
    state: &mut AnalysisStreamState,
    tx: &mpsc::SyncSender<ReaderMessage>,
) -> Option<AnalysisLoopExit> {
    match event.get("event").and_then(Value::as_str) {
        Some("init") => match check_init(event) {
            IsolationCheck::Passed => {
                if state.init == InitSeen::No {
                    state.init = InitSeen::Yes;
                    if send_event(AiEvent::IsolationChecked(IsolationCheck::Passed), tx)
                        == SendStatus::Closed
                    {
                        return Some(AnalysisLoopExit::ChannelClosed);
                    }
                }
                None
            }
            IsolationCheck::Rejected(failure) => Some(AnalysisLoopExit::Rejected(failure)),
        },
        Some("step_update") => handle_analysis_step(event, allowed_tools, state, tx),
        Some("result") => handle_analysis_result(event, state, tx),
        Some(_) | None => None,
    }
}

fn handle_analysis_step(
    event: &Value,
    allowed_tools: &BTreeSet<String>,
    state: &mut AnalysisStreamState,
    tx: &mpsc::SyncSender<ReaderMessage>,
) -> Option<AnalysisLoopExit> {
    if state.init == InitSeen::No {
        return Some(AnalysisLoopExit::Rejected(IsolationFailure::PermissionMode));
    }
    let Some(step) = event.get("step_update") else {
        return Some(AnalysisLoopExit::Rejected(IsolationFailure::Tools));
    };
    if step.get("subagent_info").is_some() {
        return Some(AnalysisLoopExit::Rejected(IsolationFailure::Tools));
    }
    match step.get("step_type").and_then(Value::as_str) {
        Some("agent_response") => handle_agent_response(step, state, tx),
        Some("tool") => handle_analysis_tool_step(step, allowed_tools, state, tx),
        Some(_) | None => None,
    }
}

fn handle_agent_response(
    step: &Value,
    state: &mut AnalysisStreamState,
    tx: &mpsc::SyncSender<ReaderMessage>,
) -> Option<AnalysisLoopExit> {
    if step.get("state").and_then(Value::as_str) != Some("ACTIVE") {
        return None;
    }
    let delta = step.get("text_delta").and_then(Value::as_str)?;
    if delta.is_empty() {
        return None;
    }
    state.text = TextStreamed::Yes;
    match emit_text_chunks(delta, tx) {
        SendStatus::Sent => None,
        SendStatus::Closed => Some(AnalysisLoopExit::ChannelClosed),
    }
}

fn handle_analysis_tool_step(
    step: &Value,
    allowed_tools: &BTreeSet<String>,
    state: &mut AnalysisStreamState,
    tx: &mpsc::SyncSender<ReaderMessage>,
) -> Option<AnalysisLoopExit> {
    let tool_state = step.get("state").and_then(Value::as_str);
    let tool_name = step.get("tool_name").and_then(Value::as_str);
    let step_index = step.get("step_index").and_then(Value::as_i64);
    match (tool_name, tool_state) {
        (Some("call_mcp_tool"), Some("ACTIVE")) => {
            handle_mcp_active(step, step_index, allowed_tools, state, tx)
        }
        (Some("call_mcp_tool"), Some("DONE")) => {
            handle_mcp_done(step, step_index, allowed_tools, state, tx)
        }
        (Some("call_mcp_tool"), Some("ERROR")) => handle_mcp_error(step, step_index, state, tx),
        (Some(name), Some("DONE")) if COLLECTION_TOOLS.contains(&name) => None,
        (_, Some("DONE")) => Some(AnalysisLoopExit::Rejected(IsolationFailure::Tools)),
        (_, Some(_) | None) => None,
    }
}

fn handle_mcp_active(
    step: &Value,
    step_index: Option<i64>,
    allowed_tools: &BTreeSet<String>,
    state: &mut AnalysisStreamState,
    tx: &mpsc::SyncSender<ReaderMessage>,
) -> Option<AnalysisLoopExit> {
    let (server, mcp_tool, args) = extract_mcp_call(step);
    let name = mcp_tool?;
    if server != Some(ANALYSIS_PLUGIN_SERVER) || !is_allowed_analysis_tool(name, allowed_tools) {
        return None;
    }
    let key = match step_index {
        Some(index) => {
            let indexed = OpenToolKey::Indexed(index);
            if state.open_tools.contains_key(&indexed) {
                return None;
            }
            indexed
        }
        None => state.next_unindexed_key(),
    };
    let open = OpenTool {
        server: bounded_untrusted(ANALYSIS_MCP_SERVER),
        tool: bounded_untrusted(name),
        args: bounded_untrusted(&args),
    };
    if send_event(
        AiEvent::ToolCall {
            server: open.server.clone(),
            tool: open.tool.clone(),
            args: open.args.clone(),
            result: UntrustedText::empty(),
            status: ToolStatus::Running,
        },
        tx,
    ) == SendStatus::Closed
    {
        return Some(AnalysisLoopExit::ChannelClosed);
    }
    let _inserted = state.open_tools.insert(key, open);
    None
}

fn handle_mcp_done(
    step: &Value,
    step_index: Option<i64>,
    allowed_tools: &BTreeSet<String>,
    state: &mut AnalysisStreamState,
    tx: &mpsc::SyncSender<ReaderMessage>,
) -> Option<AnalysisLoopExit> {
    let (server, mcp_tool, args) = extract_mcp_call(step);
    let Some(name) = mcp_tool else {
        return Some(AnalysisLoopExit::Rejected(IsolationFailure::Tools));
    };
    if server != Some(ANALYSIS_PLUGIN_SERVER) || !is_allowed_analysis_tool(name, allowed_tools) {
        return Some(AnalysisLoopExit::Rejected(IsolationFailure::Tools));
    }
    let open = state
        .take_open_tool(step_index, Some(name))
        .unwrap_or_else(|| OpenTool {
            server: bounded_untrusted(ANALYSIS_MCP_SERVER),
            tool: bounded_untrusted(name),
            args: bounded_untrusted(&args),
        });
    state.tool_succeeded = ToolSucceeded::Yes;
    let output = extract_tool_output(step);
    if send_event(
        AiEvent::ToolCall {
            server: open.server,
            tool: open.tool,
            args: open.args,
            result: bounded_untrusted(&output),
            status: ToolStatus::Succeeded,
        },
        tx,
    ) == SendStatus::Closed
    {
        return Some(AnalysisLoopExit::ChannelClosed);
    }
    None
}

fn handle_mcp_error(
    step: &Value,
    step_index: Option<i64>,
    state: &mut AnalysisStreamState,
    tx: &mpsc::SyncSender<ReaderMessage>,
) -> Option<AnalysisLoopExit> {
    let (_server, mcp_tool, _args) = extract_mcp_call(step);
    let open = state.take_open_tool(step_index, mcp_tool)?;
    let error_text = extract_tool_error(step);
    match send_event(
        AiEvent::ToolCall {
            server: open.server,
            tool: open.tool,
            args: open.args,
            result: bounded_untrusted(&error_text),
            status: ToolStatus::Failed,
        },
        tx,
    ) {
        SendStatus::Sent => None,
        SendStatus::Closed => Some(AnalysisLoopExit::ChannelClosed),
    }
}

fn handle_analysis_result(
    event: &Value,
    state: &mut AnalysisStreamState,
    tx: &mpsc::SyncSender<ReaderMessage>,
) -> Option<AnalysisLoopExit> {
    if state.init == InitSeen::No {
        return Some(AnalysisLoopExit::Rejected(IsolationFailure::PermissionMode));
    }
    let Some(result) = event.get("result") else {
        return Some(AnalysisLoopExit::Broken);
    };
    if result.get("status").and_then(Value::as_str) != Some("SUCCESS") {
        return Some(AnalysisLoopExit::Broken);
    }
    state.result = ResultSeen::Yes;
    if state.text == TextStreamed::Yes {
        return None;
    }
    let Some(answer) = result_text(event) else {
        return match state.tool_succeeded {
            ToolSucceeded::Yes => None,
            ToolSucceeded::No => Some(AnalysisLoopExit::Broken),
        };
    };
    state.text = TextStreamed::Yes;
    match emit_text_chunks(&answer, tx) {
        SendStatus::Sent => None,
        SendStatus::Closed => Some(AnalysisLoopExit::ChannelClosed),
    }
}

fn is_allowed_analysis_tool(name: &str, allowed: &BTreeSet<String>) -> bool {
    allowed.contains(name)
        && UntrustedText::try_new(name)
            .is_ok_and(|text| check_analysis_tool(&text) == AnalysisToolAllowance::Allowed)
}

fn extract_mcp_call(step: &Value) -> (Option<&str>, Option<&str>, String) {
    let params = step
        .get("tool_info")
        .and_then(|info| info.get("parameters"));
    let server = params
        .and_then(|map| map.get("ServerName"))
        .and_then(Value::as_str);
    let tool = params
        .and_then(|map| map.get("ToolName"))
        .and_then(Value::as_str);
    let args = params
        .and_then(|map| map.get("Arguments"))
        .map_or_else(|| String::from("{}"), Value::to_string);
    (server, tool, args)
}

fn extract_tool_output(step: &Value) -> String {
    match step.get("tool_info").and_then(|info| info.get("output")) {
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
        None => String::new(),
    }
}

fn extract_tool_error(step: &Value) -> String {
    match step.get("tool_info").and_then(|info| info.get("error")) {
        Some(Value::Object(map)) => map
            .get("message")
            .and_then(Value::as_str)
            .map_or_else(|| Value::Object(map.clone()).to_string(), String::from),
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
        None => String::from("tool_error"),
    }
}

fn send_event(event: AiEvent, tx: &mpsc::SyncSender<ReaderMessage>) -> SendStatus {
    match tx.send(ReaderMessage::Event(event)) {
        Ok(()) => SendStatus::Sent,
        Err(_closed) => SendStatus::Closed,
    }
}

fn emit_text_chunks(raw: &str, tx: &mpsc::SyncSender<ReaderMessage>) -> SendStatus {
    if let Ok(whole) = UntrustedText::try_new(raw) {
        return send_event(AiEvent::TextDelta(whole), tx);
    }
    let mut chunk = String::new();
    for ch in raw.chars() {
        if chunk.len().saturating_add(ch.len_utf8()) > MAX_UNTRUSTED_BYTES {
            if send_event(AiEvent::TextDelta(bounded_untrusted(&chunk)), tx) == SendStatus::Closed {
                return SendStatus::Closed;
            }
            chunk.clear();
        }
        chunk.push(ch);
    }
    if chunk.is_empty() {
        SendStatus::Sent
    } else {
        send_event(AiEvent::TextDelta(bounded_untrusted(&chunk)), tx)
    }
}

fn bounded_untrusted(raw: &str) -> UntrustedText {
    if let Ok(text) = UntrustedText::try_new(raw) {
        return text;
    }
    let mut clipped = String::new();
    for ch in raw.chars() {
        if clipped.len().saturating_add(ch.len_utf8()) > MAX_UNTRUSTED_BYTES {
            break;
        }
        clipped.push(ch);
    }
    match UntrustedText::try_new(&clipped) {
        Ok(text) => text,
        Err(_too_long) => UntrustedText::empty(),
    }
}

fn report(settled: StreamVerdict, tx: &mpsc::SyncSender<ReaderMessage>) {
    let body = match settled {
        StreamVerdict::Rejected(failure) => {
            let _checked = tx.send(ReaderMessage::Event(AiEvent::IsolationChecked(
                IsolationCheck::Rejected(failure),
            )));
            let _sent = tx.send(ReaderMessage::Failed(unavailable()));
            return;
        }
        StreamVerdict::Broken => {
            let _sent = tx.send(ReaderMessage::Failed(unavailable()));
            return;
        }
        StreamVerdict::Clean(None) => {
            let _sent = tx.send(ReaderMessage::Failed(invalid()));
            return;
        }
        StreamVerdict::Clean(Some(body)) => body,
    };
    let Ok(delta) = UntrustedText::try_new(&body) else {
        let _sent = tx.send(ReaderMessage::Failed(invalid()));
        return;
    };
    if tx
        .send(ReaderMessage::Event(AiEvent::IsolationChecked(
            IsolationCheck::Passed,
        )))
        .is_err()
    {
        return;
    }
    if tx
        .send(ReaderMessage::Event(AiEvent::TextDelta(delta)))
        .is_err()
    {
        return;
    }
    let _sent = tx.send(ReaderMessage::End);
}

fn send_prompt(mut stdin: ChildStdin, prompt: &str) -> std::io::Result<()> {
    let message = json!({"event": "user", "message": {"content": prompt}});
    writeln!(stdin, "{message}")?;
    stdin.flush()
}

fn read_stream(stdout: ChildStdout) -> StreamVerdict {
    let mut init = InitSeen::No;
    let mut body = None;
    for line in BufReader::new(stdout.take(MAX_OUTPUT_BYTES)).lines() {
        let Ok(text) = line else {
            return StreamVerdict::Broken;
        };
        if text.trim().is_empty() {
            continue;
        }
        let Ok(event) = serde_json::from_str::<Value>(&text) else {
            return StreamVerdict::Broken;
        };
        match event.get("event").and_then(Value::as_str) {
            Some("init") => match check_init(&event) {
                IsolationCheck::Passed => init = InitSeen::Yes,
                IsolationCheck::Rejected(failure) => return StreamVerdict::Rejected(failure),
            },
            Some("step_update") => {
                if init == InitSeen::No {
                    return StreamVerdict::Rejected(IsolationFailure::PermissionMode);
                }
                if step_breaks_isolation(&event) {
                    return StreamVerdict::Rejected(IsolationFailure::Tools);
                }
            }
            Some("result") => {
                if init == InitSeen::No {
                    return StreamVerdict::Rejected(IsolationFailure::PermissionMode);
                }
                let Some(answer) = result_text(&event) else {
                    return StreamVerdict::Broken;
                };
                body = Some(answer);
            }
            Some(_) | None => {}
        }
    }
    match init {
        InitSeen::Yes => StreamVerdict::Clean(body),
        InitSeen::No => StreamVerdict::Broken,
    }
}

fn check_init(event: &Value) -> IsolationCheck {
    let Some(init) = event.get("init") else {
        return IsolationCheck::Rejected(IsolationFailure::PermissionMode);
    };
    if init.get("permission_mode").and_then(Value::as_str) != Some(REQUIRED_PERMISSION_MODE) {
        return IsolationCheck::Rejected(IsolationFailure::PermissionMode);
    }
    if init.get("tools").and_then(Value::as_array).is_none() {
        return IsolationCheck::Rejected(IsolationFailure::Tools);
    }
    IsolationCheck::Passed
}

fn step_breaks_isolation(event: &Value) -> bool {
    let Some(step) = event.get("step_update") else {
        return true;
    };
    if step.get("subagent_info").is_some() {
        return true;
    }
    if step.get("step_type").and_then(Value::as_str) != Some("tool") {
        return false;
    }
    if step.get("state").and_then(Value::as_str) != Some("DONE") {
        return false;
    }
    step.get("tool_name")
        .and_then(Value::as_str)
        .is_none_or(|tool| !COLLECTION_TOOLS.contains(&tool))
}

fn result_text(event: &Value) -> Option<String> {
    let result = event.get("result")?;
    if result.get("status").and_then(Value::as_str) != Some("SUCCESS") {
        return None;
    }
    let answered = result
        .get("response")
        .and_then(Value::as_str)
        .is_some_and(|text| !text.trim().is_empty());
    if !answered {
        return None;
    }
    extract_response_text(&result.to_string())
}

fn extract_response_text(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(parsed) = serde_json::from_str::<Value>(trimmed)
        && let Some(direct) = extract_from_json(&parsed)
    {
        return Some(direct);
    }
    Some(String::from(trimmed))
}

fn extract_from_json(value: &Value) -> Option<String> {
    for key in ["response", "text", "output", "result", "content"] {
        if let Some(text) = value.get(key).and_then(Value::as_str)
            && !text.trim().is_empty()
        {
            return Some(String::from(text));
        }
    }
    let parts = value
        .get("candidates")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(|first| first.get("content"))
        .and_then(|content| content.get("parts"))
        .and_then(Value::as_array)?;
    let joined: String = parts
        .iter()
        .filter_map(|part| part.get("text").and_then(Value::as_str))
        .collect();
    if joined.trim().is_empty() {
        None
    } else {
        Some(joined)
    }
}

fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700_u32)
        .create(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700_u32))
}

fn write_private_file(path: &Path, content: &[u8]) -> std::io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600_u32)
        .open(path)?;
    file.write_all(content)?;
    file.flush()
}

fn prepare_plugin_files(work_dir: &Path, bridge: &Path, socket: &Path) -> std::io::Result<()> {
    let bridge_str = bridge
        .to_str()
        .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    let socket_str = socket
        .to_str()
        .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    let agents_dir = work_dir.join(".agents");
    let plugins_dir = agents_dir.join("plugins");
    let stock_dir = plugins_dir.join(ANALYSIS_MCP_SERVER);
    create_private_dir(&agents_dir)?;
    create_private_dir(&plugins_dir)?;
    create_private_dir(&stock_dir)?;
    let plugin_json = json!({"name": ANALYSIS_MCP_SERVER}).to_string();
    let mcp_config = json!({
        "mcpServers": {
            "stock": {
                "command": bridge_str,
                "args": ["--socket", socket_str],
            }
        }
    })
    .to_string();
    write_private_file(&stock_dir.join("plugin.json"), plugin_json.as_bytes())?;
    write_private_file(&stock_dir.join("mcp_config.json"), mcp_config.as_bytes())
}

fn prepare_chat_rules(work_dir: &Path, chat_prompt: &str) -> std::io::Result<()> {
    let agents_dir = work_dir.join(".agents");
    let rules_dir = agents_dir.join("rules");
    create_private_dir(&agents_dir)?;
    create_private_dir(&rules_dir)?;
    write_private_file(&rules_dir.join("AGENTS.md"), chat_prompt.as_bytes())
}

fn create_work_dir(root: &Path) -> std::io::Result<PathBuf> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700_u32)
        .create(root)?;
    let seq = WORKSPACE_SEQUENCE.fetch_add(1_u64, Ordering::Relaxed);
    let dir = root.join(format!("antigravity-work-{}-{seq}", std::process::id()));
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

fn wait_and_stop(child: &mut Child) -> bool {
    let (_keep, pause) = mpsc::channel::<()>();
    for _attempt in 0_u32..STOP_GRACE_STEPS {
        match child.try_wait() {
            Ok(Some(status)) => {
                send_signal(child.id(), "KILL");
                return status.success();
            }
            Ok(None) => match pause.recv_timeout(std::time::Duration::from_millis(10)) {
                Ok(()) | Err(_) => {}
            },
            Err(_error) => break,
        }
    }
    kill_group(child);
    false
}

fn kill_group(child: &mut Child) {
    send_signal(child.id(), "KILL");
    match child.kill() {
        Ok(()) | Err(_) => {}
    }
    match child.wait() {
        Ok(_) | Err(_) => {}
    }
}

fn send_signal(pgid: u32, signal: &str) {
    if pgid == 0_u32 {
        return;
    }
    let target = format!("-{pgid}");
    let outcome = Command::new("/bin/kill")
        .env_clear()
        .args(["-s", signal, "--", &target])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    match outcome {
        Ok(_) | Err(_) => {}
    }
}

fn format_collection_query(query: &CollectionQuery) -> String {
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
            "Search public web sources using this exact query and include publication dates. Query: {}",
            approved.text().as_str()
        ),
        CollectionQuery::UserMessage(stored) => String::from(stored.text().as_untrusted_str()),
    }
}

fn format_resumed_prompt(history: &ChatHistory, message: &UntrustedText) -> String {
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

#[cfg(test)]
mod tests {
    use super::extract_response_text;

    #[test]
    fn extracts_response_field_from_headless_json() {
        let payload = r#"{"response":"삼성전자 요약","stats":{"tokens":42}}"#;
        assert_eq!(
            extract_response_text(payload),
            Some(String::from("삼성전자 요약")),
            "JSON response 필드를 추출한다"
        );
    }

    #[test]
    fn extracts_candidates_parts_from_gemini_json() {
        let payload =
            r#"{"candidates":[{"content":{"parts":[{"text":"부분1"},{"text":"부분2"}]}}]}"#;
        assert_eq!(
            extract_response_text(payload),
            Some(String::from("부분1부분2")),
            "Gemini candidates parts를 합쳐 추출한다"
        );
    }

    #[test]
    fn rejects_empty_output() {
        assert_eq!(extract_response_text("   \n  "), None, "빈 출력은 거부한다");
    }
}
