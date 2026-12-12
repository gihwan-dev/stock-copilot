use crate::error::StreamDecodeError;
use crate::group_sweep::{
    GroupSignals, GroupTarget, OwnedLeaderSignals, SWEEP_ATTEMPTS, SweepOutcome, SweepPause,
    learn_own_group, signal_group, sweep_group,
};
use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock, RwLockWriteGuard, mpsc};

pub const MAX_STREAM_LINE_BYTES: usize = *application::StreamLineBytes::AI_CLI_LIMIT.as_usize();

pub const MAX_TOOL_RESULT_LINE_BYTES: usize = 1_048_576;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessSignal {
    Interrupt,
    Terminate,
    Kill,
}

impl ProcessSignal {
    pub(crate) const fn kill_arg(self) -> &'static str {
        match self {
            Self::Interrupt => "INT",
            Self::Terminate => "TERM",
            Self::Kill => "KILL",
        }
    }
}

pub fn send_signal_to_process_group(pgid: u32, signal: ProcessSignal) {
    if let Ok(group) = GroupTarget::try_new(pgid) {
        signal_group(group, signal);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChildLiveness {
    Alive,
    Exited,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Termination {
    NotStarted,
    InProgress,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TerminationStart {
    Started(Option<GroupTarget>),
    AlreadyInProgress,
    AlreadyReaped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReapState {
    Reaped(ExitStatus),
    Failed,
    Pending,
}

#[derive(Debug)]
enum ChildState {
    Running {
        child: Child,
        group: Option<GroupTarget>,
        termination: Termination,
    },
    Reaped(ExitStatus),
    ReapFailed,
}

pub(crate) struct SharedChild {
    cancel_requested: AtomicBool,
    interrupted: AtomicBool,
    state: RwLock<ChildState>,
}

impl fmt::Debug for SharedChild {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SharedChild")
            .field(
                "cancel_requested",
                &self.cancel_requested.load(Ordering::Acquire),
            )
            .field("interrupted", &self.interrupted.load(Ordering::Acquire))
            .finish_non_exhaustive()
    }
}

impl SharedChild {
    pub(crate) fn new(child: Child) -> Arc<Self> {
        let group = GroupTarget::for_spawned_child(child.id()).ok();
        Arc::new(Self {
            cancel_requested: AtomicBool::new(false),
            interrupted: AtomicBool::new(false),
            state: RwLock::new(ChildState::Running {
                child,
                group,
                termination: Termination::NotStarted,
            }),
        })
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancel_requested.load(Ordering::Acquire)
    }

    pub(crate) fn was_interrupted(&self) -> bool {
        self.interrupted.load(Ordering::Acquire)
    }

    fn lock_state(&self) -> RwLockWriteGuard<'_, ChildState> {
        match self.state.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    pub(crate) fn send_interrupt(&self) -> bool {
        let guard = self.lock_state();
        match &*guard {
            ChildState::Running {
                group,
                termination: Termination::NotStarted,
                ..
            } => {
                self.interrupted.store(true, Ordering::Release);
                if let Some(target) = group {
                    signal_group(*target, ProcessSignal::Interrupt);
                }
                true
            }
            ChildState::Running {
                termination: Termination::InProgress,
                ..
            }
            | ChildState::Reaped(_)
            | ChildState::ReapFailed => false,
        }
    }

    pub(crate) fn cancel_and_kill_nonblocking(self: &Arc<Self>) {
        self.cancel_and_kill_with(OwnedLeaderSignals::new());
    }

    pub(crate) fn cancel_and_kill_with<S>(self: &Arc<Self>, mut signals: S)
    where
        S: GroupSignals + Send + 'static,
    {
        self.cancel_requested.store(true, Ordering::Release);
        let TerminationStart::Started(group) = self.begin_termination() else {
            return;
        };
        let owner = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name(String::from("claude-cli-group-sweep"))
            .spawn(move || owner.kill_group_then_finish(&mut signals, group));
        if spawned.is_err() {
            let mut fallback = OwnedLeaderSignals::new();
            self.kill_group_then_finish(&mut fallback, group);
        }
    }

    pub(crate) fn kill_reap_then<F>(self: &Arc<Self>, after: F)
    where
        F: FnOnce() + Send + 'static,
    {
        self.cancel_requested.store(true, Ordering::Release);
        let (job_tx, job_rx) = mpsc::channel::<Box<dyn FnOnce() + Send>>();
        let owner = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name(String::from("claude-cli-cleanup"))
            .spawn(move || {
                let _reaped = owner.kill_and_reap_blocking();
                if let Ok(job) = job_rx.recv() {
                    job();
                }
            });
        let job: Box<dyn FnOnce() + Send> = Box::new(after);
        let unsent = match spawned {
            Ok(_) => job_tx.send(job).err().map(|returned| returned.0),
            Err(_) => Some(job),
        };
        if let Some(inline) = unsent {
            let _reaped = self.kill_and_reap_blocking();
            inline();
        }
    }

    pub(crate) fn kill_and_reap_blocking(&self) -> Option<ExitStatus> {
        self.cancel_requested.store(true, Ordering::Release);
        self.terminate_blocking(&mut OwnedLeaderSignals::new())
    }

    pub(crate) fn force_kill_and_reap_blocking(&self) -> Option<ExitStatus> {
        self.terminate_blocking(&mut OwnedLeaderSignals::new())
    }

    pub(crate) fn terminate_blocking<S: GroupSignals>(
        &self,
        signals: &mut S,
    ) -> Option<ExitStatus> {
        match self.begin_termination() {
            TerminationStart::Started(group) => self.kill_group_then_finish(signals, group),
            TerminationStart::AlreadyInProgress | TerminationStart::AlreadyReaped => {}
        }
        self.await_reaped()
    }

    fn begin_termination(&self) -> TerminationStart {
        let mut guard = self.lock_state();
        match &mut *guard {
            ChildState::Running {
                child,
                group,
                termination,
            } => match termination {
                Termination::NotStarted => {
                    match child.kill() {
                        Ok(()) | Err(_) => {}
                    }
                    *termination = Termination::InProgress;
                    TerminationStart::Started(*group)
                }
                Termination::InProgress => TerminationStart::AlreadyInProgress,
            },
            ChildState::Reaped(_) | ChildState::ReapFailed => TerminationStart::AlreadyReaped,
        }
    }

    fn kill_group_then_finish<S: GroupSignals>(&self, signals: &mut S, group: Option<GroupTarget>) {
        if let Some(target) = group {
            signals.signal(target, ProcessSignal::Kill);
        }
        self.finish_termination(signals, group);
    }

    fn finish_termination<S: GroupSignals>(&self, signals: &mut S, group: Option<GroupTarget>) {
        if let Some(target) = group {
            match sweep_group(signals, target, SWEEP_ATTEMPTS) {
                SweepOutcome::Vacant | SweepOutcome::BudgetSpent => {}
            }
        }
        let mut guard = self.lock_state();
        if let ChildState::Running { child, .. } = &mut *guard {
            *guard = match child.wait() {
                Ok(status) => ChildState::Reaped(status),
                Err(_) => ChildState::ReapFailed,
            };
        }
    }

    fn await_reaped(&self) -> Option<ExitStatus> {
        let pause = SweepPause::new();
        loop {
            match self.reap_state() {
                ReapState::Reaped(status) => return Some(status),
                ReapState::Failed => return None,
                ReapState::Pending => pause.step(),
            }
        }
    }

    fn reap_state(&self) -> ReapState {
        let guard = self.lock_state();
        match &*guard {
            ChildState::Reaped(status) => ReapState::Reaped(*status),
            ChildState::ReapFailed => ReapState::Failed,
            ChildState::Running { .. } => ReapState::Pending,
        }
    }

    pub(crate) fn check_liveness(&self) -> ChildLiveness {
        match self.try_reap_if_exited() {
            TryReapOutcome::StillRunning => ChildLiveness::Alive,
            TryReapOutcome::Exited(_) | TryReapOutcome::Failed => ChildLiveness::Exited,
        }
    }

    pub(crate) fn send_terminate_blocking(&self) {
        let guard = self.lock_state();
        if let ChildState::Running {
            group: Some(target),
            termination: Termination::NotStarted,
            ..
        } = &*guard
        {
            signal_group(*target, ProcessSignal::Terminate);
        }
    }

    pub(crate) fn reap_with_grace_blocking(&self, grace_ms: u64) -> Option<ExitStatus> {
        match self.reap_with_grace_reported_blocking(grace_ms) {
            GraceReap::Exited(status) | GraceReap::Killed(Some(status)) => Some(status),
            GraceReap::Killed(None) | GraceReap::Failed => None,
        }
    }

    pub(crate) fn reap_with_grace_reported_blocking(&self, grace_ms: u64) -> GraceReap {
        let mut waited_ms = 0_u64;
        let step_ms = 10_u64;
        let (_wait_tx, wait_rx) = mpsc::channel::<()>();
        loop {
            match self.try_reap_if_exited() {
                TryReapOutcome::StillRunning => {}
                TryReapOutcome::Exited(status) => return GraceReap::Exited(status),
                TryReapOutcome::Failed => return GraceReap::Failed,
            }
            if waited_ms >= grace_ms || self.is_cancelled() {
                return GraceReap::Killed(self.force_kill_and_reap_blocking());
            }
            match wait_rx.recv_timeout(std::time::Duration::from_millis(step_ms)) {
                Ok(()) | Err(_) => {}
            }
            waited_ms = waited_ms.saturating_add(step_ms);
        }
    }

    fn try_reap_if_exited(&self) -> TryReapOutcome {
        let mut guard = self.lock_state();
        match &mut *guard {
            ChildState::Running {
                child,
                termination: Termination::NotStarted,
                ..
            } => match child.try_wait() {
                Ok(Some(status)) => {
                    *guard = ChildState::Reaped(status);
                    TryReapOutcome::Exited(status)
                }
                Ok(None) => TryReapOutcome::StillRunning,
                Err(_) => {
                    *guard = ChildState::ReapFailed;
                    TryReapOutcome::Failed
                }
            },
            ChildState::Running {
                termination: Termination::InProgress,
                ..
            } => TryReapOutcome::StillRunning,
            ChildState::Reaped(status) => TryReapOutcome::Exited(*status),
            ChildState::ReapFailed => TryReapOutcome::Failed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GraceReap {
    Exited(ExitStatus),
    Killed(Option<ExitStatus>),
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TryReapOutcome {
    StillRunning,
    Exited(ExitStatus),
    Failed,
}

pub(crate) struct ChildCancelGuard {
    child: Arc<SharedChild>,
}

impl fmt::Debug for ChildCancelGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChildCancelGuard").finish_non_exhaustive()
    }
}

impl ChildCancelGuard {
    pub(crate) fn new(child: Arc<SharedChild>) -> Self {
        Self { child }
    }
}

impl Drop for ChildCancelGuard {
    fn drop(&mut self) {
        self.child.cancel_and_kill_nonblocking();
    }
}

pub(crate) struct SpawnSpec {
    pub(crate) executable: std::path::PathBuf,
    pub(crate) args: Vec<String>,
    pub(crate) work_dir: std::path::PathBuf,
    pub(crate) env: Vec<(String, String)>,
}

impl fmt::Debug for SpawnSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SpawnSpec")
            .field("executable", &self.executable)
            .field("work_dir", &self.work_dir)
            .field("arg_count", &self.args.len())
            .field("env_count", &self.env.len())
            .finish()
    }
}

pub(crate) struct SpawnedChild {
    pub(crate) pid: Option<application::ProcessId>,
    pub(crate) shared: Arc<SharedChild>,
    pub(crate) stdin: ChildStdin,
    pub(crate) stdout: ChildStdout,
}

pub(crate) fn spawn_isolated_child(
    spec: &SpawnSpec,
    mcp_token: Option<&application::SecretValue>,
) -> io::Result<SpawnedChild> {
    let mut command = Command::new(&spec.executable);
    command
        .args(&spec.args)
        .current_dir(&spec.work_dir)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0_i32);
    for (key, value) in &spec.env {
        command.env(key, value);
    }
    if let Some(secret) = mcp_token {
        let token_str = std::str::from_utf8(secret.as_exposed_secret())
            .map_err(|_error| io::Error::new(io::ErrorKind::InvalidInput, "non-utf8 mcp token"))?;
        command.env(crate::command::MCP_TOKEN_ENV_KEY, token_str);
    }
    learn_own_group();
    let mut child = command.spawn()?;
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "missing child stdin"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "missing child stdout"))?;
    let pid = application::ProcessId::try_new(child.id()).ok();
    Ok(SpawnedChild {
        pid,
        shared: SharedChild::new(child),
        stdin,
        stdout,
    })
}

pub(crate) fn write_user_message_line(stdin: &mut ChildStdin, content: &str) -> io::Result<()> {
    let payload = serde_json::json!({
        "type": "user",
        "message": {
            "role": "user",
            "content": content,
        },
        "parent_tool_use_id": serde_json::Value::Null,
    });
    let encoded = serde_json::to_string(&payload)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    writeln!(stdin, "{encoded}")?;
    stdin.flush()
}

pub(crate) enum LineReadOutcome {
    Line(String),
    Eof,
    TooLong { byte_len: usize },
    InvalidUtf8,
    IoError,
}

const OVERSIZED_LINE_MEASURE_CAP: usize = 16_777_216;

fn measure_rest_of_line(reader: &mut BufReader<ChildStdout>, seen: usize) -> usize {
    let mut total = seen;
    while total < OVERSIZED_LINE_MEASURE_CAP {
        let Ok(available) = reader.fill_buf() else {
            break;
        };
        if available.is_empty() {
            break;
        }
        let newline_pos = available.iter().position(|byte| *byte == b'\n');
        let take_len = match newline_pos {
            Some(pos) => pos.saturating_add(1_usize),
            None => available.len(),
        };
        reader.consume(take_len);
        total = total.saturating_add(take_len);
        if newline_pos.is_some() {
            break;
        }
    }
    total
}

pub(crate) fn read_bounded_line(reader: &mut BufReader<ChildStdout>) -> LineReadOutcome {
    let limit = MAX_TOOL_RESULT_LINE_BYTES.saturating_add(2_usize);
    let mut buffer = Vec::new();
    let mut saw_newline = false;
    loop {
        let Ok(available) = reader.fill_buf() else {
            return LineReadOutcome::IoError;
        };
        if available.is_empty() {
            break;
        }
        let newline_pos = available.iter().position(|byte| *byte == b'\n');
        let take_len = match newline_pos {
            Some(pos) => pos.saturating_add(1_usize),
            None => available.len(),
        };
        let remaining = limit.saturating_sub(buffer.len());
        if take_len > remaining {
            let seen = buffer.len().saturating_add(take_len);
            reader.consume(take_len);
            let byte_len = match newline_pos {
                Some(_) => seen,
                None => measure_rest_of_line(reader, seen),
            };
            return LineReadOutcome::TooLong { byte_len };
        }
        if let Some(chunk) = available.get(..take_len) {
            buffer.extend_from_slice(chunk);
        }
        reader.consume(take_len);
        if newline_pos.is_some() {
            saw_newline = true;
            break;
        }
    }
    if buffer.is_empty() && !saw_newline {
        return LineReadOutcome::Eof;
    }
    let Ok(text) = String::from_utf8(buffer) else {
        return LineReadOutcome::InvalidUtf8;
    };
    let trimmed_len = text.trim_end_matches(['\r', '\n']).len();
    if trimmed_len > MAX_TOOL_RESULT_LINE_BYTES {
        return LineReadOutcome::TooLong {
            byte_len: text.len(),
        };
    }
    LineReadOutcome::Line(text)
}

pub(crate) fn map_line_read_failure(
    outcome: LineReadOutcome,
) -> Result<Option<String>, StreamDecodeError> {
    match outcome {
        LineReadOutcome::Line(line) => Ok(Some(line)),
        LineReadOutcome::Eof => Ok(None),
        LineReadOutcome::TooLong { byte_len } => Err(StreamDecodeError::LineTooLong { byte_len }),
        LineReadOutcome::InvalidUtf8 | LineReadOutcome::IoError => Err(StreamDecodeError::Schema(
            crate::error::SchemaFailure::ExpectedObject,
        )),
    }
}

pub(crate) struct ActiveRunRegistry {
    runs: tokio::sync::Mutex<BTreeMap<String, Arc<SharedChild>>>,
}

impl fmt::Debug for ActiveRunRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ActiveRunRegistry").finish_non_exhaustive()
    }
}

impl ActiveRunRegistry {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            runs: tokio::sync::Mutex::new(BTreeMap::new()),
        })
    }

    pub(crate) async fn register(&self, run_id: String, child: Arc<SharedChild>) {
        let mut guard = self.runs.lock().await;
        guard.insert(run_id, child);
    }

    pub(crate) fn unregister_blocking(&self, run_id: &str) {
        let mut guard = self.runs.blocking_lock();
        guard.remove(run_id);
    }

    pub(crate) async fn unregister(&self, run_id: &str) {
        let mut guard = self.runs.lock().await;
        guard.remove(run_id);
    }

    pub(crate) async fn interrupt(&self, run_id: &str) -> bool {
        let target = {
            let guard = self.runs.lock().await;
            guard.get(run_id).cloned()
        };
        match target {
            Some(child) => child.send_interrupt(),
            None => false,
        }
    }
}
