use super::{
    CliVersionGate, FileVerifiedCliVersions, ProviderGateStanding, VersionGuardedAi,
    failure_from_observation,
};
use crate::ai_runtime::{
    AiRunObserver, AttachableAi, McpAttachedAi, McpRunLink, McpRunSession, RunMcpHost,
};
use crate::ipc::self_check::{ActiveProviders, SelfCheckBoard, UiCheckDetail, UiCheckKind};
use application::{
    AiEvent, AiEventStream, AiProvider, AiProviderKind, AiRunId, AiUsage, AnalysisPrompt,
    ChatHistory, CheckState, ClaudeLoginProblem, CliVersion, CliVersionGateOutcome,
    CliVersionSource, Clock, EventBus, InformationError, IsolationCheck, IsolationFailure,
    ModelSelection, ReasoningEffort, ResetTime, RunInput, RunKind, RunPurpose, RunSpec,
    SecretValue, VerifiedCliVersions, isolation_check_observation,
};
use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds, UntrustedText};
use std::collections::VecDeque;
use std::fs;
use std::future::Future;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

static SEQ: AtomicU64 = AtomicU64::new(1_u64);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let seq = SEQ.fetch_add(1_u64, Ordering::Relaxed);
        let path = PathBuf::from("/private/tmp")
            .join(format!("sc-cliver-{}-{seq}-{label}", std::process::id()));
        fs::create_dir_all(&path).expect("temp dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _removed = fs::remove_dir_all(&self.0);
    }
}

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(1_800_000_000_i64),
            Nanosecond::new(0_u32),
            OffsetSeconds::new(0_i32),
        )
        .expect("ts")
    }
}

struct DummySession;

impl McpRunSession for DummySession {
    fn link(&self) -> Result<McpRunLink, InformationError> {
        Ok(McpRunLink {
            socket_path: PathBuf::from("/private/tmp/dummy.sock"),
            token: SecretValue::new(b"token".to_vec()),
            binder: crate::ai_runtime::ParentPidBinder::new(|_pid| {}),
        })
    }
}

struct DummyMcpHost;

impl RunMcpHost for DummyMcpHost {
    type Session = DummySession;

    fn open(&self, _run: &AiRunId) -> Result<Self::Session, InformationError> {
        Ok(DummySession)
    }
}

#[derive(Default)]
struct VecStream {
    events: VecDeque<AiEvent>,
    observations: Vec<application::SearchObservation>,
    failure: Option<application::StreamFailure>,
}

impl AiEventStream for VecStream {
    fn next(&mut self) -> impl Future<Output = Result<Option<AiEvent>, InformationError>> {
        std::future::ready(match self.failure {
            Some(_) => Err(InformationError::Unavailable(ResetTime::NotProvided)),
            None => Ok(self.events.pop_front()),
        })
    }

    fn search_observations(&self) -> &[application::SearchObservation] {
        &self.observations
    }

    fn stream_failure(&self) -> Option<application::StreamFailure> {
        self.failure
    }
}

struct ScriptedProvider {
    version: RwLock<Option<String>>,
    analysis_check: RwLock<IsolationCheck>,
    collection_check: RwLock<IsolationCheck>,
    probes: RwLock<Vec<RunKind>>,
    runs: RwLock<Vec<String>>,
    version_on_run: RwLock<Option<String>>,
}

impl ScriptedProvider {
    fn new(version: &str) -> Self {
        Self {
            version: RwLock::new(Some(String::from(version))),
            analysis_check: RwLock::new(IsolationCheck::Passed),
            collection_check: RwLock::new(IsolationCheck::Passed),
            probes: RwLock::new(Vec::new()),
            runs: RwLock::new(Vec::new()),
            version_on_run: RwLock::new(None),
        }
    }

    fn set_version(&self, version: &str) {
        *self.version.write().expect("ver") = Some(String::from(version));
    }

    fn set_analysis_check(&self, check: IsolationCheck) {
        *self.analysis_check.write().expect("ana") = check;
    }

    fn set_collection_check(&self, check: IsolationCheck) {
        *self.collection_check.write().expect("col") = check;
    }

    fn set_version_on_run(&self, version: &str) {
        *self.version_on_run.write().expect("ver_run") = Some(String::from(version));
    }

    fn probes(&self) -> Vec<RunKind> {
        self.probes.read().expect("probes").clone()
    }

    fn clear_probes(&self) {
        self.probes.write().expect("probes").clear();
    }

    fn runs(&self) -> Vec<String> {
        self.runs.read().expect("runs").clone()
    }
}

impl CliVersionSource for ScriptedProvider {
    fn observed_version(&self) -> impl Future<Output = Option<CliVersion>> + Send {
        let parsed = self
            .version
            .read()
            .expect("ver")
            .as_deref()
            .and_then(|raw| CliVersion::try_new(raw).ok());
        std::future::ready(parsed)
    }
}

impl AiProvider for ScriptedProvider {
    type Stream = VecStream;

    fn run(&self, spec: RunSpec) -> impl Future<Output = Result<Self::Stream, InformationError>> {
        self.runs
            .write()
            .expect("runs")
            .push(String::from(spec.id().as_str()));
        let pending = self.version_on_run.write().expect("ver_run").take();
        if let Some(next_version) = pending {
            *self.version.write().expect("ver") = Some(next_version);
        }
        std::future::ready(Ok(VecStream {
            events: VecDeque::from([
                AiEvent::IsolationChecked(IsolationCheck::Passed),
                AiEvent::TextDelta(UntrustedText::try_new("response-body").expect("delta")),
            ]),
            ..VecStream::default()
        }))
    }

    async fn resume(
        &self,
        spec: RunSpec,
        _history: ChatHistory,
        _message: UntrustedText,
    ) -> Result<Self::Stream, InformationError> {
        self.run(spec).await
    }

    fn usage(&self) -> impl Future<Output = Result<AiUsage, InformationError>> {
        std::future::ready(Ok(AiUsage::Unknown))
    }

    fn interrupt(&self, _run: &AiRunId) -> impl Future<Output = Result<(), InformationError>> {
        std::future::ready(Ok(()))
    }

    fn verify_isolation(
        &self,
        kind: RunKind,
    ) -> impl Future<Output = Result<IsolationCheck, InformationError>> {
        self.probes.write().expect("probes").push(kind);
        let check = match kind {
            RunKind::Analysis => *self.analysis_check.read().expect("ana"),
            RunKind::Collection => *self.collection_check.read().expect("col"),
        };
        std::future::ready(Ok(check))
    }
}

impl AttachableAi for ScriptedProvider {
    async fn run_with_mcp(
        &self,
        spec: RunSpec,
        _link: McpRunLink,
    ) -> Result<Self::Stream, InformationError> {
        self.run(spec).await
    }

    async fn resume_with_mcp(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
        _link: McpRunLink,
    ) -> Result<Self::Stream, InformationError> {
        self.resume(spec, history, message).await
    }

    async fn verify_with_mcp(&self, _link: McpRunLink) -> Result<IsolationCheck, InformationError> {
        self.verify_isolation(RunKind::Analysis).await
    }
}

fn analysis_spec(id: &str) -> RunSpec {
    RunSpec::new(
        AiRunId::try_new(id).expect("id"),
        RunInput::Analysis(AnalysisPrompt::try_new("점검").expect("prompt")),
        ModelSelection::Default,
        ReasoningEffort::Default,
        RunPurpose::Chat,
    )
}

#[test]
fn file_verified_cli_versions_persists_per_provider_with_0700_0600_permissions() {
    let dir = TempDir::new("persist");
    let nested = dir.path().join("private-data");
    let file = nested.join("verified-cli-versions.json");
    let store = FileVerifiedCliVersions::new(file.clone());

    let claude = store.for_provider(AiProviderKind::Claude);
    let codex = store.for_provider(AiProviderKind::Codex);
    let agy = store.for_provider(AiProviderKind::Antigravity);

    let v_claude = CliVersion::try_new("2.1.10").expect("v");
    let v_codex = CliVersion::try_new("0.167.1").expect("v");
    let v_agy = CliVersion::try_new("1.5.21").expect("v");

    tauri::async_runtime::block_on(async {
        assert_eq!(
            claude.verified().await.expect("empty"),
            Vec::<CliVersion>::new()
        );
        let _claude_ok = claude.record_verified(&v_claude).await.expect("record");
        let _codex_ok = codex.record_verified(&v_codex).await.expect("record");
        let _agy_ok = agy.record_verified(&v_agy).await.expect("record");
    });

    let dir_mode = fs::metadata(&nested).expect("dir").permissions().mode() & 0o777_u32;
    let file_mode = fs::metadata(&file).expect("file").permissions().mode() & 0o777_u32;
    assert_eq!(dir_mode, 0o700_u32);
    assert_eq!(file_mode, 0o600_u32);

    let reloaded = FileVerifiedCliVersions::new(file);
    tauri::async_runtime::block_on(async {
        assert_eq!(
            reloaded
                .for_provider(AiProviderKind::Claude)
                .verified()
                .await
                .expect("claude"),
            vec![v_claude]
        );
        assert_eq!(
            reloaded
                .for_provider(AiProviderKind::Codex)
                .verified()
                .await
                .expect("codex"),
            vec![v_codex]
        );
        assert_eq!(
            reloaded
                .for_provider(AiProviderKind::Antigravity)
                .verified()
                .await
                .expect("agy"),
            vec![v_agy]
        );
    });
}

#[test]
fn corrupted_verified_cli_versions_file_fails_closed() {
    let dir = TempDir::new("corrupt");
    let file = dir.path().join("verified-cli-versions.json");
    fs::write(&file, "{invalid-json").expect("write");
    let store = FileVerifiedCliVersions::new(file);
    let ledger = store.for_provider(AiProviderKind::Claude);

    let err = tauri::async_runtime::block_on(ledger.verified()).expect_err("corrupt file fails");
    let _debug = format!("{err:?}");
}

fn make_guarded(
    file: &Path,
    provider: &Arc<ScriptedProvider>,
    events: &Arc<EventBus>,
    board: &SelfCheckBoard,
    host: &Arc<DummyMcpHost>,
) -> (
    CliVersionGate,
    VersionGuardedAi<ScriptedProvider, DummyMcpHost>,
) {
    let store = FileVerifiedCliVersions::new(file.to_path_buf());
    let gate = CliVersionGate::new(
        AiProviderKind::Claude,
        store.for_provider(AiProviderKind::Claude),
        Arc::clone(events),
        board.clone(),
    );
    let guarded =
        VersionGuardedAi::guarded(Arc::clone(provider), gate.clone(), Some(Arc::clone(host)));
    (gate, guarded)
}

#[test]
fn version_guarded_ai_persists_and_reuses_across_restart() {
    let dir = TempDir::new("gate-reuse");
    let file = dir.path().join("verified-cli-versions.json");
    let events = Arc::new(EventBus::default());
    let clock: Arc<dyn Clock> = Arc::new(FixedClock);
    let board = SelfCheckBoard::new(clock, Arc::clone(&events));
    let host = Arc::new(DummyMcpHost);
    let provider = Arc::new(ScriptedProvider::new("2.1.10"));

    let (_gate_first, guarded_first) = make_guarded(&file, &provider, &events, &board, &host);
    tauri::async_runtime::block_on(async {
        let mut stream = guarded_first
            .run_with_mcp(analysis_spec("run-1"), DummySession.link().expect("link"))
            .await
            .expect("first run passes");
        while let Ok(Some(_event)) = stream.next().await {}
    });
    assert_eq!(
        provider.probes(),
        vec![RunKind::Analysis, RunKind::Collection]
    );
    assert_eq!(provider.runs(), vec![String::from("run-1")]);

    provider.clear_probes();
    let (gate_restarted, guarded_restarted) =
        make_guarded(&file, &provider, &events, &board, &host);
    tauri::async_runtime::block_on(async {
        let outcome = guarded_restarted.ensure_verified().await.expect("outcome");
        assert_eq!(
            outcome,
            CliVersionGateOutcome::AlreadyVerified(CliVersion::try_new("2.1.10").expect("v"))
        );
        let mut stream = guarded_restarted
            .run_with_mcp(analysis_spec("run-2"), DummySession.link().expect("link"))
            .await
            .expect("restarted run uses cached verified version");
        while let Ok(Some(_event)) = stream.next().await {}
    });
    assert_eq!(provider.probes(), vec![RunKind::Analysis]);
    assert_eq!(gate_restarted.standing(), ProviderGateStanding::Allowed);
}

#[test]
fn version_guarded_ai_detects_mid_session_upgrade_and_blocks_on_failure() {
    let dir = TempDir::new("gate-upgrade");
    let file = dir.path().join("verified-cli-versions.json");
    let events = Arc::new(EventBus::default());
    let clock: Arc<dyn Clock> = Arc::new(FixedClock);
    let board = SelfCheckBoard::new(clock, Arc::clone(&events));
    let host = Arc::new(DummyMcpHost);
    let provider = Arc::new(ScriptedProvider::new("2.1.10"));
    let (gate, guarded) = make_guarded(&file, &provider, &events, &board, &host);

    tauri::async_runtime::block_on(async {
        let _initial = guarded.ensure_verified().await.expect("initial");
    });
    provider.clear_probes();
    provider.set_version_on_run("2.2.0");
    provider.set_collection_check(IsolationCheck::Rejected(IsolationFailure::Tools));

    tauri::async_runtime::block_on(async {
        let mut stream = guarded
            .run_with_mcp(analysis_spec("run-3"), DummySession.link().expect("link"))
            .await
            .expect("run-3 starts before upgrade observed");
        assert_eq!(
            stream.next().await,
            Err(InformationError::Unavailable(ResetTime::NotProvided))
        );
        assert_eq!(stream.next().await, Ok(None));
        assert_eq!(gate.standing(), ProviderGateStanding::Blocked);
        let blocked = guarded
            .run_with_mcp(analysis_spec("run-4"), DummySession.link().expect("link"))
            .await;
        assert_eq!(
            blocked.expect_err("failed upgrade blocks AI"),
            InformationError::Unavailable(ResetTime::NotProvided)
        );
    });

    assert_eq!(
        provider.probes(),
        vec![
            RunKind::Analysis,
            RunKind::Collection,
            RunKind::Analysis,
            RunKind::Collection
        ]
    );
    let observed = board.observed_for(ActiveProviders::claude_only());
    assert_eq!(
        observed.ai_environment,
        CheckState::Problem(application::AiEnvironmentProblem::Tools)
    );
    assert!(board.records().iter().any(|record| {
        record.check == UiCheckKind::AiEnvironment && record.detail == UiCheckDetail::AiEnvTools
    }));
    let reloaded = FileVerifiedCliVersions::new(file);
    let persisted =
        tauri::async_runtime::block_on(reloaded.for_provider(AiProviderKind::Claude).verified())
            .expect("read");
    assert_eq!(persisted, vec![CliVersion::try_new("2.1.10").expect("v")]);
    provider.set_version("2.1.10");
}

struct BoardObserver(SelfCheckBoard);

impl AiRunObserver for BoardObserver {
    fn on_isolation(&self, provider: AiProviderKind, check: IsolationCheck) {
        self.0.observe_isolation(provider, check);
    }

    fn on_finished(&self, _record: application::AiJobFinishRecord) {}
}

#[test]
fn version_guarded_stream_aborts_fail_closed_without_overwriting_self_check_board() {
    let dir = TempDir::new("stream-abort");
    let file = dir.path().join("verified-cli-versions.json");
    let events = Arc::new(EventBus::default());
    let clock: Arc<dyn Clock> = Arc::new(FixedClock);
    let board = SelfCheckBoard::new(Arc::clone(&clock), Arc::clone(&events));
    let host = Arc::new(DummyMcpHost);
    let provider = Arc::new(ScriptedProvider::new("2.1.10"));
    let (gate, guarded) = make_guarded(&file, &provider, &events, &board, &host);

    tauri::async_runtime::block_on(async {
        let _initial = guarded.ensure_verified().await.expect("initial");
    });
    provider.set_version_on_run("2.2.0");
    provider.set_collection_check(IsolationCheck::Rejected(IsolationFailure::Tools));

    let observer: Arc<dyn AiRunObserver> = Arc::new(BoardObserver(board.clone()));
    let attached = McpAttachedAi::new(Arc::new(guarded), host).with_observer(clock, observer);

    tauri::async_runtime::block_on(async {
        let mut stream = attached
            .run(analysis_spec("run-abort-1"))
            .await
            .expect("run starts before upgrade observed");
        assert_eq!(
            stream.next().await,
            Err(InformationError::Unavailable(ResetTime::NotProvided))
        );
        assert_eq!(stream.next().await, Ok(None));
    });

    assert_eq!(gate.standing(), ProviderGateStanding::Blocked);
    let snapshot = board.observed_for(ActiveProviders::claude_only());
    assert_eq!(
        snapshot.ai_environment,
        CheckState::Problem(application::AiEnvironmentProblem::Tools)
    );
}

#[test]
fn failure_from_observation_maps_install_and_login_accurately() {
    let all = [
        IsolationFailure::NotInstalled,
        IsolationFailure::LoginRequired,
        IsolationFailure::Tools,
        IsolationFailure::McpServers,
        IsolationFailure::Plugins,
        IsolationFailure::Skills,
        IsolationFailure::SlashCommands,
        IsolationFailure::PermissionMode,
        IsolationFailure::ApiKeySource,
        IsolationFailure::CliVersion,
    ];
    for failure in all {
        let observation = isolation_check_observation(failure);
        assert_eq!(failure_from_observation(observation), failure);
    }

    let dir = TempDir::new("install-login");
    let file = dir.path().join("verified-cli-versions.json");
    let events = Arc::new(EventBus::default());
    let clock: Arc<dyn Clock> = Arc::new(FixedClock);
    let board = SelfCheckBoard::new(clock, Arc::clone(&events));
    let host = Arc::new(DummyMcpHost);
    let provider = Arc::new(ScriptedProvider::new("2.1.10"));
    let (_gate, guarded) = make_guarded(&file, &provider, &events, &board, &host);

    provider.set_analysis_check(IsolationCheck::Rejected(IsolationFailure::NotInstalled));
    tauri::async_runtime::block_on(async {
        let _outcome = guarded.ensure_verified().await.expect("outcome");
    });
    assert!(board.records().iter().any(|record| {
        record.check == UiCheckKind::ClaudeInstall && record.detail == UiCheckDetail::ClaudeMissing
    }));

    provider.set_analysis_check(IsolationCheck::Rejected(IsolationFailure::LoginRequired));
    tauri::async_runtime::block_on(async {
        let _outcome = guarded.ensure_verified().await.expect("outcome");
    });
    assert_eq!(
        board
            .observed_for(ActiveProviders::claude_only())
            .claude_login,
        CheckState::Problem(ClaudeLoginProblem::LoginRequired)
    );
    assert!(board.records().iter().any(|record| {
        record.check == UiCheckKind::ClaudeLogin && record.detail == UiCheckDetail::ClaudeSignedOut
    }));
}

#[test]
fn file_verified_cli_versions_rejects_symlink_target_and_symlink_parent() {
    let dir = TempDir::new("symlink");
    let real_file = dir.path().join("real.json");
    fs::write(&real_file, "{\"claude\":[\"2.1.10\"]}").expect("real");
    let linked_file = dir.path().join("verified-cli-versions.json");
    std::os::unix::fs::symlink(&real_file, &linked_file).expect("symlink file");

    let target_store = FileVerifiedCliVersions::new(linked_file);
    let target_ledger = target_store.for_provider(AiProviderKind::Claude);
    let next_ver = CliVersion::try_new("2.1.11").expect("v");
    tauri::async_runtime::block_on(async {
        let _read_err = target_ledger
            .verified()
            .await
            .expect_err("symlink target read rejected");
        let _write_err = target_ledger
            .record_verified(&next_ver)
            .await
            .expect_err("symlink target write rejected");
    });
    assert_eq!(
        fs::read_to_string(&real_file).expect("unchanged"),
        "{\"claude\":[\"2.1.10\"]}"
    );

    let real_parent = dir.path().join("real-parent");
    fs::create_dir_all(&real_parent).expect("parent");
    let linked_parent = dir.path().join("linked-parent");
    std::os::unix::fs::symlink(&real_parent, &linked_parent).expect("symlink parent");
    let parent_file = linked_parent.join("verified-cli-versions.json");
    let parent_store = FileVerifiedCliVersions::new(parent_file);
    let parent_ledger = parent_store.for_provider(AiProviderKind::Claude);
    tauri::async_runtime::block_on(async {
        let _read_err = parent_ledger
            .verified()
            .await
            .expect_err("symlink parent read rejected");
        let _write_err = parent_ledger
            .record_verified(&next_ver)
            .await
            .expect_err("symlink parent write rejected");
    });
    assert!(!real_parent.join("verified-cli-versions.json").exists());
}

fn search_record(query: &str) -> application::SearchObservation {
    application::SearchObservation {
        query: UntrustedText::try_new(query).expect("query"),
        source_date: None,
        url: domain::NormalizedUrl::try_new("https://example.com/report").expect("url"),
        title: UntrustedText::try_new("report").expect("title"),
    }
}

#[test]
fn terminal_metadata_after_normal_exhaustion_keeps_search_records() {
    let provider = Arc::new(ScriptedProvider::new("2.1.10"));
    let guarded = VersionGuardedAi::<_, DummyMcpHost>::unguarded(provider);
    let observations = vec![search_record("first"), search_record("second")];
    let mut stream = guarded.wrap_stream(VecStream {
        observations: observations.clone(),
        ..VecStream::default()
    });
    tauri::async_runtime::block_on(async {
        assert_eq!(stream.next().await, Ok(None));
        assert_eq!(stream.search_observations(), observations);
        assert_eq!(stream.stream_failure(), None);
    });
}

#[test]
fn terminal_metadata_after_inner_error_keeps_provider_failure() {
    let provider = Arc::new(ScriptedProvider::new("2.1.10"));
    let guarded = VersionGuardedAi::<_, DummyMcpHost>::unguarded(provider);
    let failure = application::StreamFailure::new(application::StreamFailureKind::MalformedJson);
    let mut stream = guarded.wrap_stream(VecStream {
        failure: Some(failure),
        ..VecStream::default()
    });
    tauri::async_runtime::block_on(async {
        assert_eq!(
            stream.next().await,
            Err(InformationError::Unavailable(ResetTime::NotProvided))
        );
        assert_eq!(stream.stream_failure(), Some(failure));
        assert_eq!(stream.next().await, Ok(None));
    });
}

#[test]
fn terminal_metadata_after_version_block_preserves_search_and_reports_isolation_regression() {
    let dir = TempDir::new("blocked-metadata");
    let events = Arc::new(EventBus::default());
    let board = SelfCheckBoard::new(Arc::new(FixedClock), Arc::clone(&events));
    let provider = Arc::new(ScriptedProvider::new("2.1.10"));
    let (_gate, guarded) = make_guarded(
        &dir.path().join("ledger.json"),
        &provider,
        &events,
        &board,
        &Arc::new(DummyMcpHost),
    );
    let observations = vec![search_record("before upgrade")];
    tauri::async_runtime::block_on(async {
        guarded
            .ensure_allowed_for_run()
            .await
            .expect("initial version allowed");
        let mut stream = guarded.wrap_stream(VecStream {
            events: VecDeque::from([AiEvent::IsolationChecked(IsolationCheck::Passed)]),
            observations: observations.clone(),
            ..VecStream::default()
        });
        provider.set_version("2.2.0");
        provider.set_collection_check(IsolationCheck::Rejected(IsolationFailure::Tools));
        assert_eq!(
            stream.next().await,
            Err(InformationError::Unavailable(ResetTime::NotProvided))
        );
        assert_eq!(
            stream.stream_failure(),
            Some(application::StreamFailure::new(
                application::StreamFailureKind::IsolationRegressed
            ))
        );
        assert_eq!(stream.search_observations(), observations);
        assert!(stream.inner.is_none());
        assert_eq!(stream.next().await, Ok(None));
    });
}

fn blocked_by_collection(
    label: &str,
    failure: IsolationFailure,
) -> (
    TempDir,
    CliVersionGate,
    VersionGuardedAi<ScriptedProvider, DummyMcpHost>,
) {
    let dir = TempDir::new(label);
    let file = dir.path().join("verified-cli-versions.json");
    let events = Arc::new(EventBus::default());
    let clock: Arc<dyn Clock> = Arc::new(FixedClock);
    let board = SelfCheckBoard::new(clock, Arc::clone(&events));
    let host = Arc::new(DummyMcpHost);
    let provider = Arc::new(ScriptedProvider::new("2.1.337"));
    provider.set_collection_check(IsolationCheck::Rejected(failure));
    let (gate, guarded) = make_guarded(&file, &provider, &events, &board, &host);
    (dir, gate, guarded)
}

#[test]
fn blocked_gate_marks_its_rejection_cause_when_it_refuses_a_run() {
    let (_dir, gate, guarded) = blocked_by_collection("gate-note-tools", IsolationFailure::Tools);
    assert_eq!(gate.blocked_cause(), None);
    let before = super::start_block_mark();
    let started = tauri::async_runtime::block_on(guarded.run_with_mcp(
        analysis_spec("run-note-1"),
        DummySession.link().expect("link"),
    ));
    assert_eq!(
        started.expect_err("blocked gate refuses the run"),
        InformationError::Unavailable(ResetTime::NotProvided)
    );
    assert_eq!(gate.standing(), ProviderGateStanding::Blocked);
    assert_eq!(
        gate.blocked_cause(),
        Some(super::GateBlock::Rejected(IsolationFailure::Tools))
    );
    let after = super::start_block_mark();
    assert_eq!(
        after.cause_since(before),
        Some(super::GateBlock::Rejected(IsolationFailure::Tools))
    );
    assert_eq!(after.cause_since(after), None);

    let again = tauri::async_runtime::block_on(guarded.run_with_mcp(
        analysis_spec("run-note-2"),
        DummySession.link().expect("link"),
    ));
    let _refused = again.expect_err("still blocked");
    assert_eq!(
        super::start_block_mark().cause_since(after),
        Some(super::GateBlock::Rejected(IsolationFailure::Tools))
    );
}

#[test]
fn an_allowed_gate_leaves_the_start_block_mark_unchanged() {
    let dir = TempDir::new("gate-note-allowed");
    let file = dir.path().join("verified-cli-versions.json");
    let events = Arc::new(EventBus::default());
    let clock: Arc<dyn Clock> = Arc::new(FixedClock);
    let board = SelfCheckBoard::new(clock, Arc::clone(&events));
    let host = Arc::new(DummyMcpHost);
    let provider = Arc::new(ScriptedProvider::new("2.1.337"));
    let (allowed_gate, allowed) = make_guarded(&file, &provider, &events, &board, &host);
    let before = super::start_block_mark();
    let started = tauri::async_runtime::block_on(allowed.run_with_mcp(
        analysis_spec("run-note-3"),
        DummySession.link().expect("link"),
    ));
    let _stream = started.expect("allowed gate starts the run");
    assert_eq!(allowed_gate.standing(), ProviderGateStanding::Allowed);
    assert_eq!(allowed_gate.blocked_cause(), None);
    assert_eq!(super::start_block_mark().cause_since(before), None);
}

#[test]
fn gate_block_cause_keeps_probe_version_and_storage_failures_apart() {
    let version = CliVersion::try_new("2.1.337").expect("v");
    let cases = [
        (
            CliVersionGateOutcome::AlreadyVerified(version.clone()),
            None,
        ),
        (CliVersionGateOutcome::NewlyVerified(version), None),
        (
            CliVersionGateOutcome::Disabled(isolation_check_observation(IsolationFailure::Tools)),
            Some(super::GateBlock::Rejected(IsolationFailure::Tools)),
        ),
        (
            CliVersionGateOutcome::ProbeFailed,
            Some(super::GateBlock::ProbeFailed),
        ),
        (
            CliVersionGateOutcome::VersionUnknown,
            Some(super::GateBlock::VersionUnknown),
        ),
        (
            CliVersionGateOutcome::Storage(super::storage_invalid()),
            Some(super::GateBlock::Storage),
        ),
    ];
    for (outcome, expected) in cases {
        assert_eq!(
            super::gate_block_from_outcome(&outcome),
            expected,
            "{outcome:?}"
        );
    }
}
