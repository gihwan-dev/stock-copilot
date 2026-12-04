use crate::ai_runtime::{AttachableAi, McpRunLink};
use application::{
    AiEvent, AiEventStream, AiProvider, AiRunId, AiUsage, ChatHistory, CollectionQuery,
    InformationError, IsolationCheck, IsolationFailure, ModelName, ModelSelection, ResetTime,
    ResponseMismatch, RunInput, RunKind, RunSpec, SecretValue,
};
use domain::UntrustedText;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, DirBuilder};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock, mpsc};

#[cfg(test)]
mod contract_tests;

const GEMINI_API_KEY_ENV: &str = "GEMINI_API_KEY";
const REQUIRED_PERMISSION_MODE: &str = "request-review";
const VERSION_OUTPUT_LIMIT: u64 = 256;
const COLLECTION_SETTINGS: &str = r#"{"toolPermission":"request-review","agentMode":"","permissions":{"deny":["command(*)","write_file(*)","read_file(*)","mcp(*)","execute_url(*)","download_url(*)"]}}"#;
const COLLECTION_TOOLS: [&str; 2] = ["search_web", "read_url_content"];
const MAX_OUTPUT_BYTES: u64 = 1_048_576_u64;
const STOP_GRACE_STEPS: u32 = 200_u32;
const STREAM_IDLE_LIMIT: std::time::Duration = std::time::Duration::from_secs(300);
const PROBE_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);
const VERSION_LIMIT: std::time::Duration = std::time::Duration::from_secs(5);
const STOP_GRACE: std::time::Duration = std::time::Duration::from_secs(2);
const VERSION_STEP: std::time::Duration = VERSION_LIMIT.saturating_add(STOP_GRACE);
pub const CHECK_LIMIT: std::time::Duration = VERSION_STEP
    .saturating_add(VERSION_STEP)
    .saturating_add(PROBE_LIMIT)
    .saturating_add(STOP_GRACE);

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
}

impl fmt::Debug for AntigravityConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AntigravityConfig")
            .field("executable", &self.executable)
            .field("default_model", &self.default_model)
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
    alive: std::collections::BTreeSet<u32>,
}

#[derive(Clone)]
struct LiveGroups(Arc<RwLock<Groups>>);

impl Default for LiveGroups {
    fn default() -> Self {
        Self(Arc::new(RwLock::new(Groups {
            spawning: Spawning::Open,
            alive: std::collections::BTreeSet::new(),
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

    fn spawn(&self, model: &ModelName) -> Result<SpawnedCli, InformationError> {
        let api_key = self.api_key().ok_or_else(unavailable)?;
        if !self.live.open() {
            return Err(unavailable());
        }
        let work_dir = create_work_dir(&self.config.work_root).map_err(|_error| unavailable())?;
        let mut command = Command::new(&self.config.executable);
        command
            .args([
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--disable-slash-commands",
                "--model",
                model.as_str(),
                "--settings",
                COLLECTION_SETTINGS,
            ])
            .current_dir(&work_dir)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0_i32);
        for (key, value) in self.config.host_env.child_env() {
            command.env(key, value);
        }
        command.env(GEMINI_API_KEY_ENV, api_key);
        let Ok(mut child) = command.spawn() else {
            remove_dir(&work_dir);
            return Err(unavailable());
        };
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

    fn start(
        &self,
        run: &AiRunId,
        model: &ModelName,
        prompt: String,
    ) -> Result<AntigravityEventStream, InformationError> {
        let mut spawned = self.spawn(model)?;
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

    fn probe(&self) -> Result<IsolationCheck, InformationError> {
        if self.api_key().is_none() {
            return Ok(IsolationCheck::Rejected(IsolationFailure::ApiKeySource));
        }
        let SpawnedCli {
            live: _live,
            mut child,
            stdin,
            stdout,
            work_dir,
        } = self.spawn(&self.config.default_model)?;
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
            RunInput::Collection(query) => self.start(
                spec.id(),
                &self.config.resolve_model(spec.model()),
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
        let checked = match kind {
            RunKind::Analysis => Ok(ANALYSIS_REFUSED),
            RunKind::Collection => self.probe(),
        };
        std::future::ready(checked)
    }
}

impl AttachableAi for AntigravityProvider {
    fn run_with_mcp(
        &self,
        _spec: RunSpec,
        _link: McpRunLink,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        std::future::ready(Err(unavailable()))
    }

    fn resume_with_mcp(
        &self,
        _spec: RunSpec,
        _history: ChatHistory,
        _message: UntrustedText,
        _link: McpRunLink,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        std::future::ready(Err(unavailable()))
    }

    fn verify_with_mcp(
        &self,
        _link: McpRunLink,
    ) -> impl Future<Output = Result<IsolationCheck, InformationError>> + Send {
        std::future::ready(Ok(ANALYSIS_REFUSED))
    }
}

const ANALYSIS_REFUSED: IsolationCheck = IsolationCheck::Rejected(IsolationFailure::Tools);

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
                Err(unavailable())
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                self.closed = StreamClosed::Yes;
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
