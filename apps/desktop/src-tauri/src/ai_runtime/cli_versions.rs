use crate::ai_runtime::{AttachableAi, McpRunLink, McpRunSession, RunMcpHost};
use crate::ipc::self_check::SelfCheckBoard;
use application::{
    AiCheckObservation, AiEnvironmentProblem, AiEvent, AiEventStream, AiGate, AiProvider,
    AiProviderKind, AiRunId, AiUsage, ChatHistory, ClaudeInstallProblem, ClaudeLoginProblem,
    CliVersion, CliVersionGateOutcome, CliVersionSource, DiagnosticEvent, DiagnosticText,
    EnsureVerifiedCliVersion, EventBus, InformationError, IsolationCheck, IsolationFailure,
    JobDiagnosis, JobItemCount, JobRunNote, ResetTime, RunKind, RunSpec, SystemFailure, SystemPort,
    SystemPortError, VerifiedCliVersions, WriteCompleted,
};
use domain::UntrustedText;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs::{self, DirBuilder, OpenOptions};
use std::future::Future;
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

#[cfg(test)]
mod tests;

const CLI_VERSION_GATE_JOB: &str = "cli-version-gate";
static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(1_u64);

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredCliVersions {
    #[serde(default)]
    claude: BTreeSet<String>,
    #[serde(default)]
    codex: BTreeSet<String>,
    #[serde(default)]
    antigravity: BTreeSet<String>,
}

impl StoredCliVersions {
    fn bucket(&self, provider: AiProviderKind) -> &BTreeSet<String> {
        match provider {
            AiProviderKind::Claude => &self.claude,
            AiProviderKind::Codex => &self.codex,
            AiProviderKind::Antigravity => &self.antigravity,
        }
    }

    fn bucket_mut(&mut self, provider: AiProviderKind) -> &mut BTreeSet<String> {
        match provider {
            AiProviderKind::Claude => &mut self.claude,
            AiProviderKind::Codex => &mut self.codex,
            AiProviderKind::Antigravity => &mut self.antigravity,
        }
    }
}

fn storage_invalid() -> SystemPortError {
    SystemPortError::new(SystemPort::Repository, SystemFailure::InvalidData)
}

fn storage_unavailable() -> SystemPortError {
    SystemPortError::new(
        SystemPort::Repository,
        SystemFailure::Unavailable(application::RetryDelay::Unknown),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TargetFilePresence {
    Present,
    Missing,
}

fn reject_symlink_parent(path: &Path) -> Result<(), SystemPortError> {
    let parent = path.parent().ok_or_else(storage_unavailable)?;
    match fs::symlink_metadata(parent) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                return Err(storage_unavailable());
            }
            Ok(())
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(_error) => Err(storage_unavailable()),
    }
}

fn check_target_file(path: &Path) -> Result<TargetFilePresence, SystemPortError> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_file() {
                return Err(storage_unavailable());
            }
            Ok(TargetFilePresence::Present)
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(TargetFilePresence::Missing),
        Err(_error) => Err(storage_unavailable()),
    }
}

fn ensure_private_parent(path: &Path) -> Result<(), SystemPortError> {
    let parent = path.parent().ok_or_else(storage_unavailable)?;
    match fs::symlink_metadata(parent) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                return Err(storage_unavailable());
            }
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {
            let mut builder = DirBuilder::new();
            builder.recursive(true);
            builder.mode(0o700_u32);
            builder
                .create(parent)
                .map_err(|_error| storage_unavailable())?;
            let created = fs::symlink_metadata(parent).map_err(|_error| storage_unavailable())?;
            if created.file_type().is_symlink() || !created.file_type().is_dir() {
                return Err(storage_unavailable());
            }
        }
        Err(_error) => return Err(storage_unavailable()),
    }
    fs::set_permissions(parent, fs::Permissions::from_mode(0o700_u32))
        .map_err(|_error| storage_unavailable())?;
    Ok(())
}

fn read_stored(path: &Path) -> Result<StoredCliVersions, SystemPortError> {
    reject_symlink_parent(path)?;
    match check_target_file(path)? {
        TargetFilePresence::Missing => return Ok(StoredCliVersions::default()),
        TargetFilePresence::Present => {}
    }
    match fs::read_to_string(path) {
        Ok(raw) => serde_json::from_str(&raw).map_err(|_error| storage_invalid()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(StoredCliVersions::default()),
        Err(_error) => Err(storage_unavailable()),
    }
}

fn write_private_temp_file(temp: &Path, payload: &[u8]) -> std::io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    options.mode(0o600_u32);
    let mut file = options.open(temp)?;
    file.set_permissions(fs::Permissions::from_mode(0o600_u32))?;
    file.write_all(payload)?;
    file.sync_all()
}

fn write_atomic_private(path: &Path, payload: &[u8]) -> Result<(), SystemPortError> {
    ensure_private_parent(path)?;
    let _presence = check_target_file(path)?;
    let parent = path.parent().ok_or_else(storage_unavailable)?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(storage_unavailable)?;
    let seq = TEMP_FILE_SEQ.fetch_add(1_u64, Ordering::Relaxed);
    let temp = parent.join(format!("{file_name}.tmp-{}-{seq}", std::process::id()));
    let write_result = (|| -> std::io::Result<()> {
        write_private_temp_file(&temp, payload)?;
        match fs::symlink_metadata(path) {
            Ok(meta) if meta.file_type().is_symlink() || !meta.is_file() => {
                return Err(std::io::Error::new(
                    ErrorKind::PermissionDenied,
                    "refusing symlink target",
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        fs::rename(&temp, path)?;
        Ok(())
    })();
    if write_result.is_err() {
        let _cleaned = fs::remove_file(&temp);
        return Err(storage_unavailable());
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct FileVerifiedCliVersions {
    path: PathBuf,
    io_lock: Arc<RwLock<()>>,
}

impl FileVerifiedCliVersions {
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            io_lock: Arc::new(RwLock::new(())),
        }
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    #[must_use]
    pub fn for_provider(&self, provider: AiProviderKind) -> CliVersionLedger {
        CliVersionLedger::File(ScopedFileVerifiedCliVersions {
            store: self.clone(),
            provider,
        })
    }

    fn load_for(&self, provider: AiProviderKind) -> Result<Vec<CliVersion>, SystemPortError> {
        let _guard = match self.io_lock.read() {
            Ok(locked) => locked,
            Err(poisoned) => poisoned.into_inner(),
        };
        let stored = read_stored(&self.path)?;
        let mut versions = Vec::with_capacity(stored.bucket(provider).len());
        for raw in stored.bucket(provider) {
            let parsed = CliVersion::try_new(raw).map_err(|_error| storage_invalid())?;
            versions.push(parsed);
        }
        Ok(versions)
    }

    fn record_for(
        &self,
        provider: AiProviderKind,
        version: &CliVersion,
    ) -> Result<WriteCompleted, SystemPortError> {
        let _guard = match self.io_lock.write() {
            Ok(locked) => locked,
            Err(poisoned) => poisoned.into_inner(),
        };
        let mut stored = read_stored(&self.path)?;
        let inserted = stored
            .bucket_mut(provider)
            .insert(String::from(version.as_str()));
        if !inserted && check_target_file(&self.path)? == TargetFilePresence::Present {
            return Ok(WriteCompleted);
        }
        let encoded = serde_json::to_vec_pretty(&stored).map_err(|_error| storage_invalid())?;
        write_atomic_private(&self.path, &encoded)?;
        Ok(WriteCompleted)
    }
}

#[derive(Debug, Default)]
pub struct MemoryVerifiedCliVersions(RwLock<Vec<CliVersion>>);

impl MemoryVerifiedCliVersions {
    fn load(&self) -> Result<Vec<CliVersion>, SystemPortError> {
        match self.0.read() {
            Ok(list) => Ok(list.clone()),
            Err(_poisoned) => Err(storage_invalid()),
        }
    }

    fn record(&self, version: &CliVersion) -> Result<WriteCompleted, SystemPortError> {
        match self.0.write() {
            Ok(mut list) => {
                if !list.contains(version) {
                    list.push(version.clone());
                }
                Ok(WriteCompleted)
            }
            Err(_poisoned) => Err(storage_invalid()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScopedFileVerifiedCliVersions {
    store: FileVerifiedCliVersions,
    provider: AiProviderKind,
}

#[derive(Debug, Clone)]
pub enum CliVersionLedger {
    Memory(Arc<MemoryVerifiedCliVersions>),
    File(ScopedFileVerifiedCliVersions),
}

impl CliVersionLedger {
    #[must_use]
    pub fn in_memory() -> Self {
        Self::Memory(Arc::new(MemoryVerifiedCliVersions::default()))
    }
}

impl VerifiedCliVersions for CliVersionLedger {
    fn verified(&self) -> impl Future<Output = Result<Vec<CliVersion>, SystemPortError>> + Send {
        let result = match self {
            Self::Memory(memory) => memory.load(),
            Self::File(scoped) => scoped.store.load_for(scoped.provider),
        };
        std::future::ready(result)
    }

    fn record_verified(
        &self,
        version: &CliVersion,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        let result = match self {
            Self::Memory(memory) => memory.record(version),
            Self::File(scoped) => scoped.store.record_for(scoped.provider, version),
        };
        std::future::ready(result)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderGateStanding {
    Unchecked,
    Allowed,
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct GateRecord {
    previous: CliVersionGateOutcome,
    standing: ProviderGateStanding,
}

impl Default for GateRecord {
    fn default() -> Self {
        Self {
            previous: CliVersionGateOutcome::VersionUnknown,
            standing: ProviderGateStanding::Unchecked,
        }
    }
}

#[derive(Clone)]
pub struct CliVersionGate {
    provider: AiProviderKind,
    ledger: CliVersionLedger,
    events: Arc<EventBus>,
    board: SelfCheckBoard,
    record: Arc<RwLock<GateRecord>>,
}

impl std::fmt::Debug for CliVersionGate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CliVersionGate")
            .field("provider", &self.provider)
            .finish_non_exhaustive()
    }
}

const fn provider_label(provider: AiProviderKind) -> &'static str {
    match provider {
        AiProviderKind::Claude => "claude",
        AiProviderKind::Codex => "codex",
        AiProviderKind::Antigravity => "antigravity",
    }
}

pub(crate) const fn failure_from_observation(observation: AiCheckObservation) -> IsolationFailure {
    match observation {
        AiCheckObservation::Install(ClaudeInstallProblem::NotInstalled) => {
            IsolationFailure::NotInstalled
        }
        AiCheckObservation::Login(ClaudeLoginProblem::LoginRequired) => {
            IsolationFailure::LoginRequired
        }
        AiCheckObservation::Environment(problem) => match problem {
            AiEnvironmentProblem::Tools => IsolationFailure::Tools,
            AiEnvironmentProblem::McpServers => IsolationFailure::McpServers,
            AiEnvironmentProblem::Plugins => IsolationFailure::Plugins,
            AiEnvironmentProblem::Skills => IsolationFailure::Skills,
            AiEnvironmentProblem::SlashCommands => IsolationFailure::SlashCommands,
            AiEnvironmentProblem::PermissionMode => IsolationFailure::PermissionMode,
            AiEnvironmentProblem::ApiKeySource => IsolationFailure::ApiKeySource,
            AiEnvironmentProblem::CliVersion => IsolationFailure::CliVersion,
        },
    }
}

const fn rejected_from_outcome(outcome: &CliVersionGateOutcome) -> Option<IsolationCheck> {
    match outcome {
        CliVersionGateOutcome::AlreadyVerified(_) | CliVersionGateOutcome::NewlyVerified(_) => None,
        CliVersionGateOutcome::Disabled(observation) => Some(IsolationCheck::Rejected(
            failure_from_observation(*observation),
        )),
        CliVersionGateOutcome::ProbeFailed
        | CliVersionGateOutcome::VersionUnknown
        | CliVersionGateOutcome::Storage(_) => {
            Some(IsolationCheck::Rejected(IsolationFailure::CliVersion))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateBlock {
    Rejected(IsolationFailure),
    ProbeFailed,
    VersionUnknown,
    Storage,
}

const fn gate_block_from_outcome(outcome: &CliVersionGateOutcome) -> Option<GateBlock> {
    match outcome {
        CliVersionGateOutcome::AlreadyVerified(_) | CliVersionGateOutcome::NewlyVerified(_) => None,
        CliVersionGateOutcome::Disabled(observation) => {
            Some(GateBlock::Rejected(failure_from_observation(*observation)))
        }
        CliVersionGateOutcome::ProbeFailed => Some(GateBlock::ProbeFailed),
        CliVersionGateOutcome::VersionUnknown => Some(GateBlock::VersionUnknown),
        CliVersionGateOutcome::Storage(_) => Some(GateBlock::Storage),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartBlockMark {
    sequence: u64,
    cause: Option<GateBlock>,
}

impl StartBlockMark {
    #[must_use]
    pub const fn cause_since(self, earlier: Self) -> Option<GateBlock> {
        if self.sequence == earlier.sequence {
            None
        } else {
            self.cause
        }
    }
}

static START_BLOCKS: RwLock<StartBlockMark> = RwLock::new(StartBlockMark {
    sequence: 0_u64,
    cause: None,
});

#[must_use]
pub fn start_block_mark() -> StartBlockMark {
    match START_BLOCKS.read() {
        Ok(locked) => *locked,
        Err(poisoned) => *poisoned.into_inner(),
    }
}

fn note_start_block(cause: GateBlock) {
    let mut guard = match START_BLOCKS.write() {
        Ok(locked) => locked,
        Err(poisoned) => poisoned.into_inner(),
    };
    *guard = StartBlockMark {
        sequence: guard.sequence.wrapping_add(1_u64),
        cause: Some(cause),
    };
}

fn record_gate_diagnostic(provider: AiProviderKind, note: JobRunNote) {
    crate::diagnostics_log::record(&DiagnosticEvent::Job(JobDiagnosis {
        job: DiagnosticText::new(&format!(
            "{CLI_VERSION_GATE_JOB}-{}",
            provider_label(provider)
        )),
        note,
    }));
}

impl CliVersionGate {
    #[must_use]
    pub fn new(
        provider: AiProviderKind,
        ledger: CliVersionLedger,
        events: Arc<EventBus>,
        board: SelfCheckBoard,
    ) -> Self {
        Self {
            provider,
            ledger,
            events,
            board,
            record: Arc::new(RwLock::new(GateRecord::default())),
        }
    }

    #[must_use]
    pub fn standing(&self) -> ProviderGateStanding {
        let guard = match self.record.read() {
            Ok(locked) => locked,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.standing
    }

    #[must_use]
    pub fn blocked_cause(&self) -> Option<GateBlock> {
        let guard = match self.record.read() {
            Ok(locked) => locked,
            Err(poisoned) => poisoned.into_inner(),
        };
        match guard.standing {
            ProviderGateStanding::Blocked => gate_block_from_outcome(&guard.previous),
            ProviderGateStanding::Allowed | ProviderGateStanding::Unchecked => None,
        }
    }

    #[must_use]
    pub fn ledger(&self) -> &CliVersionLedger {
        &self.ledger
    }

    pub async fn ensure_verified<P: AiProvider + CliVersionSource>(
        &self,
        target: &P,
    ) -> CliVersionGateOutcome {
        let previous = {
            let guard = match self.record.read() {
                Ok(locked) => locked,
                Err(poisoned) => poisoned.into_inner(),
            };
            guard.previous.clone()
        };
        let report = EnsureVerifiedCliVersion {
            provider: target,
            source: target,
            ledger: &self.ledger,
            events: self.events.as_ref(),
        }
        .execute(&previous)
        .await;
        self.apply_outcome(&report.outcome);
        report.outcome
    }

    async fn is_known_verified(&self, version: &CliVersion) -> bool {
        self.ledger
            .verified()
            .await
            .is_ok_and(|list| list.contains(version))
    }

    pub async fn ensure_allowed_for_run<P: AiProvider + CliVersionSource>(
        &self,
        target: &P,
    ) -> Result<(), InformationError> {
        if self.standing() == ProviderGateStanding::Allowed {
            let Some(observed) = target.observed_version().await else {
                return Ok(());
            };
            if self.is_known_verified(&observed).await {
                return Ok(());
            }
            record_gate_diagnostic(
                self.provider,
                JobRunNote::Executed {
                    summary: DiagnosticText::new(&format!(
                        "version-changed={} reverify",
                        observed.as_str()
                    )),
                    processed: JobItemCount::new(1_u32),
                },
            );
        }
        let outcome = self.ensure_verified(target).await;
        match outcome.ai_enabled() {
            AiGate::Enabled => Ok(()),
            AiGate::Disabled => Err(InformationError::Unavailable(ResetTime::NotProvided)),
        }
    }

    pub async fn observe_after_run<P: AiProvider + CliVersionSource>(
        &self,
        target: &P,
    ) -> Option<CliVersionGateOutcome> {
        let observed = target.observed_version().await?;
        if self.standing() == ProviderGateStanding::Allowed
            && self.is_known_verified(&observed).await
        {
            return None;
        }
        record_gate_diagnostic(
            self.provider,
            JobRunNote::Executed {
                summary: DiagnosticText::new(&format!(
                    "version-observed={} reverify",
                    observed.as_str()
                )),
                processed: JobItemCount::new(1_u32),
            },
        );
        Some(self.ensure_verified(target).await)
    }

    fn store_outcome(&self, outcome: &CliVersionGateOutcome) {
        let next_standing = match outcome.ai_enabled() {
            AiGate::Enabled => ProviderGateStanding::Allowed,
            AiGate::Disabled => ProviderGateStanding::Blocked,
        };
        let mut guard = match self.record.write() {
            Ok(locked) => locked,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.previous = outcome.clone();
        guard.standing = next_standing;
    }

    fn apply_outcome(&self, outcome: &CliVersionGateOutcome) {
        self.store_outcome(outcome);
        match outcome {
            CliVersionGateOutcome::AlreadyVerified(_) => {
                self.board
                    .observe_isolation(self.provider, IsolationCheck::Passed);
            }
            CliVersionGateOutcome::NewlyVerified(version) => {
                self.board
                    .observe_isolation(self.provider, IsolationCheck::Passed);
                record_gate_diagnostic(
                    self.provider,
                    JobRunNote::Executed {
                        summary: DiagnosticText::new(&format!("verified={}", version.as_str())),
                        processed: JobItemCount::new(1_u32),
                    },
                );
            }
            CliVersionGateOutcome::Disabled(observation) => {
                let failure = failure_from_observation(*observation);
                self.record_blocked(failure, &format!("rejected={failure:?}"));
            }
            CliVersionGateOutcome::ProbeFailed => {
                self.record_blocked(IsolationFailure::CliVersion, "probe-failed");
            }
            CliVersionGateOutcome::VersionUnknown => {
                self.record_blocked(IsolationFailure::CliVersion, "version-unknown");
            }
            CliVersionGateOutcome::Storage(error) => {
                self.record_blocked(IsolationFailure::CliVersion, &format!("storage={error:?}"));
            }
        }
    }

    fn record_blocked(&self, failure: IsolationFailure, detail: &str) {
        self.board
            .observe_isolation(self.provider, IsolationCheck::Rejected(failure));
        record_gate_diagnostic(
            self.provider,
            JobRunNote::Failed(DiagnosticText::new(detail)),
        );
    }
}

struct VersionProbeAdapter<P, H> {
    inner: Arc<P>,
    host: Option<Arc<H>>,
}

impl<P, H> Clone for VersionProbeAdapter<P, H> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
            host: self.host.as_ref().map(Arc::clone),
        }
    }
}

impl<P: AttachableAi + CliVersionSource, H: RunMcpHost> CliVersionSource
    for VersionProbeAdapter<P, H>
{
    fn observed_version(&self) -> impl Future<Output = Option<CliVersion>> + Send {
        self.inner.observed_version()
    }
}

impl<P: AttachableAi + CliVersionSource, H: RunMcpHost> AiProvider for VersionProbeAdapter<P, H> {
    type Stream = P::Stream;

    async fn run(&self, spec: RunSpec) -> Result<Self::Stream, InformationError> {
        self.inner.run(spec).await
    }

    async fn resume(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
    ) -> Result<Self::Stream, InformationError> {
        self.inner.resume(spec, history, message).await
    }

    async fn usage(&self) -> Result<AiUsage, InformationError> {
        self.inner.usage().await
    }

    async fn interrupt(&self, run: &AiRunId) -> Result<(), InformationError> {
        self.inner.interrupt(run).await
    }

    async fn verify_isolation(&self, kind: RunKind) -> Result<IsolationCheck, InformationError> {
        match (kind, self.host.as_ref()) {
            (RunKind::Analysis, Some(host)) => {
                let probe_id = AiRunId::try_new("cli-version-probe-analysis")
                    .map_err(|_error| InformationError::Unavailable(ResetTime::NotProvided))?;
                let session = host.open(&probe_id)?;
                self.inner.verify_with_mcp(session.link()?).await
            }
            (RunKind::Analysis, None) | (RunKind::Collection, _) => {
                self.inner.verify_isolation(kind).await
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StreamRunState {
    PendingVersionCheck,
    VersionChecked,
    Drained,
    Blocked,
}

pub struct VersionGuardedStream<S, P, H> {
    inner: Option<S>,
    provider: AiProviderKind,
    gate: Option<CliVersionGate>,
    probe: VersionProbeAdapter<P, H>,
    run_state: StreamRunState,
    retained_observations: Vec<application::SearchObservation>,
    blocked_failure: Option<application::StreamFailure>,
}

impl<S, P, H> std::fmt::Debug for VersionGuardedStream<S, P, H> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VersionGuardedStream")
            .field("guarded", &self.gate.is_some())
            .finish_non_exhaustive()
    }
}

impl<S, P, H> VersionGuardedStream<S, P, H>
where
    S: AiEventStream,
    P: AttachableAi + CliVersionSource + 'static,
    H: RunMcpHost + 'static,
{
    async fn check_version_after_event(
        &mut self,
        next: &Result<Option<AiEvent>, InformationError>,
    ) -> Result<(), InformationError> {
        if self.run_state != StreamRunState::PendingVersionCheck {
            return Ok(());
        }
        let Some(gate) = self.gate.as_ref() else {
            return Ok(());
        };
        match next {
            Ok(Some(AiEvent::IsolationChecked(IsolationCheck::Passed)) | None) => {
                self.run_state = StreamRunState::VersionChecked;
                if let Some(outcome) = gate.observe_after_run(&self.probe).await
                    && outcome.ai_enabled() == AiGate::Disabled
                {
                    self.retained_observations = self.search_observations().to_vec();
                    self.inner = None;
                    self.blocked_failure = Some(application::StreamFailure::new(
                        application::StreamFailureKind::IsolationRegressed,
                    ));
                    self.run_state = StreamRunState::Blocked;
                    return Err(InformationError::Unavailable(ResetTime::NotProvided));
                }
            }
            Ok(Some(
                AiEvent::IsolationChecked(IsolationCheck::Rejected(_))
                | AiEvent::TextDelta(_)
                | AiEvent::ToolCall { .. }
                | AiEvent::WebSearch { .. }
                | AiEvent::TokenUsage(_)
                | AiEvent::Quota(_)
                | AiEvent::RateLimited { .. }
                | AiEvent::ModelRerouted(_)
                | AiEvent::ActualModel(_)
                | AiEvent::McpUnavailable
                | AiEvent::Unknown(_),
            ))
            | Err(_) => {}
        }
        Ok(())
    }
}

impl<S, P, H> AiEventStream for VersionGuardedStream<S, P, H>
where
    S: AiEventStream,
    P: AttachableAi + CliVersionSource + 'static,
    H: RunMcpHost + 'static,
{
    fn stream_failure(&self) -> Option<application::StreamFailure> {
        self.blocked_failure
            .or_else(|| self.inner.as_ref().and_then(AiEventStream::stream_failure))
    }

    fn search_observations(&self) -> &[application::SearchObservation] {
        self.inner.as_ref().map_or(
            self.retained_observations.as_slice(),
            AiEventStream::search_observations,
        )
    }

    async fn next(&mut self) -> Result<Option<AiEvent>, InformationError> {
        match self.run_state {
            StreamRunState::Drained | StreamRunState::Blocked => return Ok(None),
            StreamRunState::PendingVersionCheck | StreamRunState::VersionChecked => {}
        }
        let Some(inner) = self.inner.as_mut() else {
            return Ok(None);
        };
        let next = inner.next().await;
        self.check_version_after_event(&next).await?;
        match &next {
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => {
                self.run_state = StreamRunState::Drained;
            }
        }
        next
    }
}

pub struct VersionGuardedAi<P, H> {
    inner: Arc<P>,
    gate: Option<CliVersionGate>,
    host: Option<Arc<H>>,
}

impl<P, H> Clone for VersionGuardedAi<P, H> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
            gate: self.gate.clone(),
            host: self.host.as_ref().map(Arc::clone),
        }
    }
}

impl<P, H> std::fmt::Debug for VersionGuardedAi<P, H> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VersionGuardedAi")
            .field("guarded", &self.gate.is_some())
            .finish_non_exhaustive()
    }
}

impl<P, H> VersionGuardedAi<P, H> {
    #[must_use]
    pub fn unguarded(inner: Arc<P>) -> Self {
        Self {
            inner,
            gate: None,
            host: None,
        }
    }

    #[must_use]
    pub fn guarded(inner: Arc<P>, gate: CliVersionGate, host: Option<Arc<H>>) -> Self {
        Self {
            inner,
            gate: Some(gate),
            host,
        }
    }

    #[must_use]
    pub fn inner(&self) -> &Arc<P> {
        &self.inner
    }

    #[must_use]
    pub fn gate_standing(&self) -> ProviderGateStanding {
        self.gate
            .as_ref()
            .map_or(ProviderGateStanding::Allowed, CliVersionGate::standing)
    }

    fn probe(&self) -> VersionProbeAdapter<P, H> {
        VersionProbeAdapter {
            inner: Arc::clone(&self.inner),
            host: self.host.as_ref().map(Arc::clone),
        }
    }
}

impl<P: AttachableAi + CliVersionSource + 'static, H: RunMcpHost + 'static> VersionGuardedAi<P, H> {
    pub async fn ensure_verified(&self) -> Option<CliVersionGateOutcome> {
        let gate = self.gate.as_ref()?;
        Some(gate.ensure_verified(&self.probe()).await)
    }

    pub async fn ensure_allowed_for_run(&self) -> Result<(), InformationError> {
        self.check_before_run().await
    }

    pub async fn observe_after_run(&self) -> Option<CliVersionGateOutcome> {
        let gate = self.gate.as_ref()?;
        gate.observe_after_run(&self.probe()).await
    }

    pub fn wrap_stream(&self, stream: P::Stream) -> VersionGuardedStream<P::Stream, P, H> {
        self.wrap(stream)
    }

    async fn check_before_run(&self) -> Result<(), InformationError> {
        if let Some(gate) = self.gate.as_ref()
            && let Err(error) = gate.ensure_allowed_for_run(&self.probe()).await
        {
            if let Some(cause) = gate.blocked_cause() {
                note_start_block(cause);
            }
            return Err(error);
        }
        Ok(())
    }

    fn wrap(&self, stream: P::Stream) -> VersionGuardedStream<P::Stream, P, H> {
        let provider = P::stream_provider(&stream);
        VersionGuardedStream {
            inner: Some(stream),
            provider,
            gate: self.gate.clone(),
            probe: self.probe(),
            run_state: StreamRunState::PendingVersionCheck,
            retained_observations: Vec::new(),
            blocked_failure: None,
        }
    }
}

impl<P: AttachableAi + CliVersionSource + 'static, H: RunMcpHost + 'static> CliVersionSource
    for VersionGuardedAi<P, H>
{
    fn observed_version(&self) -> impl Future<Output = Option<CliVersion>> + Send {
        self.inner.observed_version()
    }
}

impl<P: AttachableAi + CliVersionSource + 'static, H: RunMcpHost + 'static> AiProvider
    for VersionGuardedAi<P, H>
{
    type Stream = VersionGuardedStream<P::Stream, P, H>;

    async fn run(&self, spec: RunSpec) -> Result<Self::Stream, InformationError> {
        self.check_before_run().await?;
        self.inner.run(spec).await.map(|stream| self.wrap(stream))
    }

    async fn resume(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
    ) -> Result<Self::Stream, InformationError> {
        self.check_before_run().await?;
        self.inner
            .resume(spec, history, message)
            .await
            .map(|stream| self.wrap(stream))
    }

    async fn usage(&self) -> Result<AiUsage, InformationError> {
        self.inner.usage().await
    }

    async fn interrupt(&self, run: &AiRunId) -> Result<(), InformationError> {
        self.inner.interrupt(run).await
    }

    async fn verify_isolation(&self, kind: RunKind) -> Result<IsolationCheck, InformationError> {
        let check = self.inner.verify_isolation(kind).await?;
        if check == IsolationCheck::Passed
            && let Some(gate) = self.gate.as_ref()
            && let Some(outcome) = gate.observe_after_run(&self.probe()).await
            && let Some(rejected) = rejected_from_outcome(&outcome)
        {
            return Ok(rejected);
        }
        Ok(check)
    }
}

impl<P: AttachableAi + CliVersionSource + 'static, H: RunMcpHost + 'static> AttachableAi
    for VersionGuardedAi<P, H>
{
    async fn run_with_mcp(
        &self,
        spec: RunSpec,
        link: McpRunLink,
    ) -> Result<Self::Stream, InformationError> {
        self.check_before_run().await?;
        self.inner
            .run_with_mcp(spec, link)
            .await
            .map(|stream| self.wrap(stream))
    }

    async fn resume_with_mcp(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
        link: McpRunLink,
    ) -> Result<Self::Stream, InformationError> {
        self.check_before_run().await?;
        self.inner
            .resume_with_mcp(spec, history, message, link)
            .await
            .map(|stream| self.wrap(stream))
    }

    async fn verify_with_mcp(&self, link: McpRunLink) -> Result<IsolationCheck, InformationError> {
        let check = self.inner.verify_with_mcp(link).await?;
        if check == IsolationCheck::Passed
            && let Some(gate) = self.gate.as_ref()
            && let Some(outcome) = gate.observe_after_run(&self.probe()).await
            && let Some(rejected) = rejected_from_outcome(&outcome)
        {
            return Ok(rejected);
        }
        Ok(check)
    }

    fn stream_provider(stream: &Self::Stream) -> AiProviderKind {
        stream.provider
    }
}
