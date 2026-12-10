use crate::command::{ApiKeyEnvState, HostEnvironment, McpConfigSource, prepare_run_workspace};
use crate::group_sweep::{
    GroupSignals, GroupTarget, LeaderStatus, OwnedLeaderSignals, SWEEP_ATTEMPTS, SweepOutcome,
    leader_status, sweep_group,
};
use crate::process::ProcessSignal;
use application::{
    AiCheckObservation, AiEnvironmentProblem, AiRunId, BugDiagnostic, CheckState,
    ClaudeInstallProblem, ClaudeLoginProblem, IsolationFailure, ResponseMismatch, RetryDelay,
    RunKind, SelfCheckInput, isolation_check_observation,
};
use serde_json::Value;
use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;

const MAX_PROBE_STDOUT_BYTES: usize = 16_384_usize;
pub const DEFAULT_PROBE_TIMEOUT_MS: u64 = 10_000_u64;
const POST_EXIT_STDOUT_GRACE_MS: u64 = 150_u64;
const POST_KILL_STDOUT_GRACE_MS: u64 = 500_u64;
const PROBE_POLL_STEP_MS: u64 = 50_u64;
const PATH_MARKER_BEGIN: &str = "__SC_LOGIN_PATH_BEGIN__";
const PATH_MARKER_END: &str = "__SC_LOGIN_PATH_END__";

static DISCOVERY_PROBE_SEQ: AtomicU64 = AtomicU64::new(1_u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscoverySource {
    ExplicitOverride,
    KnownLocation,
    ProcessPath,
    LoginShellPath,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoveryOutcome {
    Found {
        path: PathBuf,
        source: DiscoverySource,
    },
    NotInstalled,
}

pub trait LoginShellPathResolver: Send + Sync {
    fn resolve_login_shell_path(&self, host_env: &HostEnvironment) -> Option<String>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaticPathResolver {
    path_value: Option<String>,
}

impl StaticPathResolver {
    #[must_use]
    pub const fn new(path_value: Option<String>) -> Self {
        Self { path_value }
    }
}

impl LoginShellPathResolver for StaticPathResolver {
    fn resolve_login_shell_path(&self, _host_env: &HostEnvironment) -> Option<String> {
        self.path_value.clone()
    }
}

#[must_use]
pub fn extract_marked_shell_path(raw_stdout: &str) -> Option<&str> {
    let (_, after_begin) = raw_stdout.rsplit_once(PATH_MARKER_BEGIN)?;
    let (between, _) = after_begin.split_once(PATH_MARKER_END)?;
    let trimmed = between.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemLoginShellPathResolver;

impl LoginShellPathResolver for SystemLoginShellPathResolver {
    fn resolve_login_shell_path(&self, host_env: &HostEnvironment) -> Option<String> {
        let env = host_env.build_child_env(RunKind::Collection, None).ok()?;
        let script = format!("printf '{PATH_MARKER_BEGIN}%s{PATH_MARKER_END}' \"$PATH\"");
        let mut command = Command::new("/bin/zsh");
        command
            .args(["-l", "-c", &script])
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0_i32);
        for (key, value) in env {
            command.env(key, value);
        }
        let ProbeRunResult::Completed(outcome) =
            run_short_probe_command(&mut command, DEFAULT_PROBE_TIMEOUT_MS)
        else {
            return None;
        };
        if outcome.exit != ProbeExit::Succeeded {
            return None;
        }
        extract_marked_shell_path(&outcome.stdout).map(String::from)
    }
}

#[must_use]
pub fn default_known_locations(home: Option<&str>) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(raw_home) = home
        && !raw_home.trim().is_empty()
    {
        let home_dir = PathBuf::from(raw_home);
        candidates.push(home_dir.join(".local").join("bin").join("claude"));
        candidates.push(home_dir.join(".claude").join("local").join("claude"));
    }
    candidates.push(PathBuf::from("/opt/homebrew/bin/claude"));
    candidates.push(PathBuf::from("/usr/local/bin/claude"));
    candidates
}

#[derive(Debug, Clone)]
pub struct DiscoveryConfig {
    explicit_override: Option<PathBuf>,
    known_locations: Vec<PathBuf>,
    host_env: HostEnvironment,
}

impl DiscoveryConfig {
    #[must_use]
    pub fn new(host_env: HostEnvironment) -> Self {
        let known_locations = default_known_locations(host_env.home());
        Self {
            explicit_override: None,
            known_locations,
            host_env,
        }
    }

    #[must_use]
    pub fn with_explicit_override(mut self, path: PathBuf) -> Self {
        self.explicit_override = Some(path);
        self
    }

    #[must_use]
    pub fn with_known_locations(mut self, locations: Vec<PathBuf>) -> Self {
        self.known_locations = locations;
        self
    }

    #[must_use]
    pub const fn host_env(&self) -> &HostEnvironment {
        &self.host_env
    }
}

#[must_use]
pub fn find_claude_executable<R: LoginShellPathResolver>(
    config: &DiscoveryConfig,
    login_shell: &R,
) -> DiscoveryOutcome {
    if let Some(explicit) = &config.explicit_override {
        return if is_executable_file(explicit) {
            DiscoveryOutcome::Found {
                path: explicit.clone(),
                source: DiscoverySource::ExplicitOverride,
            }
        } else {
            DiscoveryOutcome::NotInstalled
        };
    }
    for candidate in &config.known_locations {
        if is_executable_file(candidate) {
            return DiscoveryOutcome::Found {
                path: candidate.clone(),
                source: DiscoverySource::KnownLocation,
            };
        }
    }
    if let Some(raw_path) = config.host_env.path()
        && let Some(found) = find_in_path_list(raw_path)
    {
        return DiscoveryOutcome::Found {
            path: found,
            source: DiscoverySource::ProcessPath,
        };
    }
    if let Some(shell_path) = login_shell.resolve_login_shell_path(&config.host_env)
        && let Some(found) = find_in_path_list(&shell_path)
    {
        return DiscoveryOutcome::Found {
            path: found,
            source: DiscoverySource::LoginShellPath,
        };
    }
    DiscoveryOutcome::NotInstalled
}

fn find_in_path_list(path_list: &str) -> Option<PathBuf> {
    for raw_dir in path_list.split(':') {
        if raw_dir.is_empty() {
            continue;
        }
        let dir = Path::new(raw_dir);
        if !dir.is_absolute() {
            continue;
        }
        let candidate = dir.join("claude");
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    meta.is_file() && (meta.permissions().mode() & 0o111_u32) != 0_u32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginCheckOutcome {
    LoggedIn,
    LoginRequired,
    EnvironmentRejected(IsolationFailure),
    TimedOut,
    CheckUnavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeStartupReport {
    pub executable: Option<PathBuf>,
    pub discovery_source: Option<DiscoverySource>,
    pub claude_install: CheckState<ClaudeInstallProblem>,
    pub claude_login: CheckState<ClaudeLoginProblem>,
    pub ai_environment: CheckState<AiEnvironmentProblem>,
}

impl ClaudeStartupReport {
    pub fn apply_to_self_check(&self, input: &mut SelfCheckInput) {
        input.claude_install = self.claude_install;
        input.claude_login = self.claude_login;
        input.ai_environment = self.ai_environment;
    }
}

#[must_use]
pub fn check_login_status(
    executable: &Path,
    work_root: &Path,
    host_env: &HostEnvironment,
) -> LoginCheckOutcome {
    check_login_status_with_timeout(executable, work_root, host_env, DEFAULT_PROBE_TIMEOUT_MS)
}

#[must_use]
pub fn check_login_status_with_timeout(
    executable: &Path,
    work_root: &Path,
    host_env: &HostEnvironment,
    timeout_ms: u64,
) -> LoginCheckOutcome {
    if host_env.api_key_state() != ApiKeyEnvState::Absent {
        return LoginCheckOutcome::EnvironmentRejected(IsolationFailure::ApiKeySource);
    }
    let Ok(env_entries) = host_env.build_child_env(RunKind::Collection, None) else {
        return LoginCheckOutcome::CheckUnavailable;
    };
    let seq = DISCOVERY_PROBE_SEQ.fetch_add(1_u64, Ordering::Relaxed);
    let Ok(probe_id) = AiRunId::try_new(&format!("auth-status-{seq}")) else {
        return LoginCheckOutcome::CheckUnavailable;
    };
    let Ok(workspace) = prepare_run_workspace(work_root, &probe_id, McpConfigSource::Empty, None)
    else {
        return LoginCheckOutcome::CheckUnavailable;
    };
    let mut command = Command::new(executable);
    command
        .args(["auth", "status"])
        .current_dir(workspace.work_dir())
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0_i32);
    for (key, value) in env_entries {
        command.env(key, value);
    }
    let probe_result = run_short_probe_command(&mut command, timeout_ms);
    workspace.cleanup();
    match probe_result {
        ProbeRunResult::Completed(output) => parse_auth_status_output(&output.stdout, output.exit),
        ProbeRunResult::TimedOut => LoginCheckOutcome::TimedOut,
        ProbeRunResult::Failed => LoginCheckOutcome::CheckUnavailable,
    }
}

#[must_use]
pub fn run_claude_startup_check<R: LoginShellPathResolver>(
    config: &DiscoveryConfig,
    login_shell: &R,
    work_root: &Path,
) -> ClaudeStartupReport {
    run_claude_startup_check_with_timeout(config, login_shell, work_root, DEFAULT_PROBE_TIMEOUT_MS)
}

#[must_use]
pub fn run_claude_startup_check_with_timeout<R: LoginShellPathResolver>(
    config: &DiscoveryConfig,
    login_shell: &R,
    work_root: &Path,
    timeout_ms: u64,
) -> ClaudeStartupReport {
    match find_claude_executable(config, login_shell) {
        DiscoveryOutcome::NotInstalled => ClaudeStartupReport {
            executable: None,
            discovery_source: None,
            claude_install: CheckState::Problem(ClaudeInstallProblem::NotInstalled),
            claude_login: CheckState::Healthy,
            ai_environment: CheckState::Healthy,
        },
        DiscoveryOutcome::Found { path, source } => {
            let login_outcome =
                check_login_status_with_timeout(&path, work_root, config.host_env(), timeout_ms);
            report_from_login_outcome(path, source, login_outcome)
        }
    }
}

fn report_from_login_outcome(
    path: PathBuf,
    source: DiscoverySource,
    login_outcome: LoginCheckOutcome,
) -> ClaudeStartupReport {
    let (claude_install, claude_login, ai_environment) = match login_outcome {
        LoginCheckOutcome::LoggedIn => (
            CheckState::Healthy,
            CheckState::Healthy,
            CheckState::Healthy,
        ),
        LoginCheckOutcome::LoginRequired => (
            CheckState::Healthy,
            CheckState::Problem(ClaudeLoginProblem::LoginRequired),
            CheckState::Healthy,
        ),
        LoginCheckOutcome::EnvironmentRejected(failure) => {
            match isolation_check_observation(failure) {
                AiCheckObservation::Install(problem) => (
                    CheckState::Problem(problem),
                    CheckState::Healthy,
                    CheckState::Healthy,
                ),
                AiCheckObservation::Login(problem) => (
                    CheckState::Healthy,
                    CheckState::Problem(problem),
                    CheckState::Healthy,
                ),
                AiCheckObservation::Environment(problem) => (
                    CheckState::Healthy,
                    CheckState::Healthy,
                    CheckState::Problem(problem),
                ),
            }
        }
        LoginCheckOutcome::TimedOut => (
            CheckState::Healthy,
            CheckState::Waiting(RetryDelay::Unknown),
            CheckState::Healthy,
        ),
        LoginCheckOutcome::CheckUnavailable => (
            CheckState::Healthy,
            CheckState::Bug(BugDiagnostic::Response(ResponseMismatch::Validation)),
            CheckState::Healthy,
        ),
    };
    ClaudeStartupReport {
        executable: Some(path),
        discovery_source: Some(source),
        claude_install,
        claude_login,
        ai_environment,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProbeExit {
    Succeeded,
    NonZero,
}

fn parse_auth_status_output(raw: &str, exit: ProbeExit) -> LoginCheckOutcome {
    let Ok(parsed) = serde_json::from_str::<Value>(raw.trim()) else {
        return LoginCheckOutcome::CheckUnavailable;
    };
    let Some(object) = parsed.as_object() else {
        return LoginCheckOutcome::CheckUnavailable;
    };
    if let Some(api_source) = object.get("apiKeySource")
        && !api_source.is_null()
        && api_source.as_str() != Some("none")
    {
        return LoginCheckOutcome::EnvironmentRejected(IsolationFailure::ApiKeySource);
    }
    let Some(logged_in) = object.get("loggedIn").and_then(Value::as_bool) else {
        return LoginCheckOutcome::CheckUnavailable;
    };
    if !logged_in {
        return LoginCheckOutcome::LoginRequired;
    }
    match exit {
        ProbeExit::Succeeded => LoginCheckOutcome::LoggedIn,
        ProbeExit::NonZero => LoginCheckOutcome::CheckUnavailable,
    }
}

struct ProbeCommandOutput {
    stdout: String,
    exit: ProbeExit,
}

enum ProbeRunResult {
    Completed(ProbeCommandOutput),
    TimedOut,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChildWaitOutcome {
    Exited,
    TimedOut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DeadlineState {
    Pending,
    Reached,
}

enum ProbeDeadline {
    Timer {
        reached: mpsc::Receiver<()>,
        _release: mpsc::Sender<()>,
    },
    Steps {
        waited_ms: u64,
        limit_ms: u64,
        _keep: mpsc::Sender<()>,
        pause: mpsc::Receiver<()>,
    },
}

impl ProbeDeadline {
    fn start(timeout_ms: u64) -> Self {
        let (reached_tx, reached) = mpsc::channel::<()>();
        let (release, release_rx) = mpsc::channel::<()>();
        let spawned = std::thread::Builder::new()
            .name(String::from("claude-probe-deadline"))
            .spawn(move || run_probe_timer(&release_rx, &reached_tx, timeout_ms));
        if spawned.is_ok() {
            return Self::Timer {
                reached,
                _release: release,
            };
        }
        let (keep, pause) = mpsc::channel::<()>();
        Self::Steps {
            waited_ms: 0_u64,
            limit_ms: timeout_ms,
            _keep: keep,
            pause,
        }
    }

    fn wait_step(&mut self) -> DeadlineState {
        let step = Duration::from_millis(PROBE_POLL_STEP_MS);
        match self {
            Self::Timer { reached, .. } => match reached.recv_timeout(step) {
                Err(mpsc::RecvTimeoutError::Timeout) => DeadlineState::Pending,
                Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => DeadlineState::Reached,
            },
            Self::Steps {
                waited_ms,
                limit_ms,
                pause,
                ..
            } => {
                if *waited_ms >= *limit_ms {
                    return DeadlineState::Reached;
                }
                match pause.recv_timeout(step) {
                    Ok(()) | Err(_) => {}
                }
                *waited_ms = waited_ms.saturating_add(PROBE_POLL_STEP_MS);
                DeadlineState::Pending
            }
        }
    }
}

fn run_probe_timer(release: &mpsc::Receiver<()>, reached: &mpsc::Sender<()>, timeout_ms: u64) {
    if release.recv_timeout(Duration::from_millis(timeout_ms))
        == Err(mpsc::RecvTimeoutError::Timeout)
    {
        match reached.send(()) {
            Ok(()) | Err(_) => {}
        }
    }
}

fn wait_child_bounded(
    child: &mut Child,
    group: Option<GroupTarget>,
    timeout_ms: u64,
) -> ChildWaitOutcome {
    let mut deadline = ProbeDeadline::start(timeout_ms);
    loop {
        match leader_status(child.id()) {
            LeaderStatus::Exited => return ChildWaitOutcome::Exited,
            LeaderStatus::Live | LeaderStatus::Unknown => {}
        }
        match deadline.wait_step() {
            DeadlineState::Pending => {}
            DeadlineState::Reached => {
                force_kill_probe_group(child, group);
                return ChildWaitOutcome::TimedOut;
            }
        }
    }
}

fn force_kill_probe_group(child: &mut Child, group: Option<GroupTarget>) {
    force_kill_probe_group_with(&mut OwnedLeaderSignals::new(), child, group);
}

pub(crate) fn force_kill_probe_group_with<S: GroupSignals>(
    signals: &mut S,
    child: &mut Child,
    group: Option<GroupTarget>,
) {
    if let Some(target) = group {
        signals.signal(target, ProcessSignal::Terminate);
        signals.signal(target, ProcessSignal::Kill);
    }
    match child.kill() {
        Ok(()) | Err(_) => {}
    }
    sweep_probe_group_with(signals, group);
    match child.wait() {
        Ok(_) | Err(_) => {}
    }
}

fn sweep_probe_group(group: Option<GroupTarget>) {
    sweep_probe_group_with(&mut OwnedLeaderSignals::new(), group);
}

fn sweep_probe_group_with<S: GroupSignals>(signals: &mut S, group: Option<GroupTarget>) {
    if let Some(target) = group {
        match sweep_group(signals, target, SWEEP_ATTEMPTS) {
            SweepOutcome::Vacant | SweepOutcome::BudgetSpent => {}
        }
    }
}

fn run_short_probe_command(command: &mut Command, timeout_ms: u64) -> ProbeRunResult {
    let Ok(mut child) = command.spawn() else {
        return ProbeRunResult::Failed;
    };
    let group = GroupTarget::for_spawned_child(child.id()).ok();
    let Some(stdout) = child.stdout.take() else {
        force_kill_probe_group(&mut child, group);
        return ProbeRunResult::Failed;
    };
    let (read_tx, read_rx) = mpsc::sync_channel::<Option<Vec<u8>>>(1_usize);
    let spawned_reader = std::thread::Builder::new()
        .name(String::from("claude-probe-reader"))
        .spawn(move || {
            let bytes = read_bounded_stdout(stdout);
            match read_tx.send(bytes) {
                Ok(()) | Err(_) => {}
            }
        });
    if spawned_reader.is_err() {
        force_kill_probe_group(&mut child, group);
        return ProbeRunResult::Failed;
    }
    match wait_child_bounded(&mut child, group, timeout_ms) {
        ChildWaitOutcome::Exited => {}
        ChildWaitOutcome::TimedOut => return ProbeRunResult::TimedOut,
    }
    let maybe_bytes = collect_probe_stdout(group, &read_rx);
    let Ok(exit_status) = child.wait() else {
        return ProbeRunResult::Failed;
    };
    let Some(raw_bytes) = maybe_bytes else {
        return ProbeRunResult::Failed;
    };
    let Ok(text) = String::from_utf8(raw_bytes) else {
        return ProbeRunResult::Failed;
    };
    let exit = if exit_status.success() {
        ProbeExit::Succeeded
    } else {
        ProbeExit::NonZero
    };
    ProbeRunResult::Completed(ProbeCommandOutput { stdout: text, exit })
}

fn collect_probe_stdout(
    group: Option<GroupTarget>,
    read_rx: &mpsc::Receiver<Option<Vec<u8>>>,
) -> Option<Vec<u8>> {
    let first = read_rx.recv_timeout(Duration::from_millis(POST_EXIT_STDOUT_GRACE_MS));
    sweep_probe_group(group);
    if let Ok(bytes) = first {
        bytes
    } else {
        read_rx
            .recv_timeout(Duration::from_millis(POST_KILL_STDOUT_GRACE_MS))
            .ok()
            .flatten()
    }
}

fn read_bounded_stdout(stdout: std::process::ChildStdout) -> Option<Vec<u8>> {
    let limit = u64::try_from(MAX_PROBE_STDOUT_BYTES.saturating_add(1_usize)).ok()?;
    let mut buffer = Vec::new();
    stdout.take(limit).read_to_end(&mut buffer).ok()?;
    if buffer.len() > MAX_PROBE_STDOUT_BYTES {
        return None;
    }
    Some(buffer)
}

#[cfg(test)]
mod tests;
