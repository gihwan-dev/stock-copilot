use super::{
    AiAvailability, AiRunObserver, BridgeLocation, ChatTurnBook, ChatTurnRef, McpRunLink,
    McpRunSession, McpServerHost, McpServerHostParts, RunMcpHost, RunMetadataBook, WarmBoxFuture,
    WarmChatPool, WarmChatSettingsSubscriber, WarmChatSlot, WarmHandle, WarmLiveness,
    WarmPrewarmCancel, WarmPrewarmProbe, WarmProviderBackend, WarmRefillMode,
    warm_chat_event_kinds,
};
use crate::exit::{ExitCode, ExitRequest};
use crate::lifecycle::Lifecycle;
use crate::task_models::{ResolvedChatSettings, resolve_chat_settings};
use application::{
    AiEffortChoice, AiEvent, AiEventStream, AiJobFinishRecord, AiModelChoice, AiPreferences,
    AiPreferencesRepository, AiProvider, AiProviderKind, AiRunId, AiTask, AiTaskPreference,
    AiUsage, ChatExecutionMode, ChatHistory, ChatModelConfig, ChatNumberCheck, ChatNumberEvidence,
    ChatNumberEvidenceSet, ChatSessionId, ChatTurnId, ChatTurnIdentity, ClaudeConfigDir, Clock,
    EventBusBuilder, ExecutablePath, InformationError, IsolationCheck, IsolationFailure, ModelName,
    ModelSelection, PeerProcessInfo, PeerProcessInspector, PeerProcessLookupError, PrewarmChat,
    PrewarmChatOutcome, ProcessId, ReasoningEffort, RecordOutcome, ResetTime, RunKind, RunSpec,
    SendChatMessage, SendChatOutcome, SendChatRequest, SendWarmChatMessage, SystemPortError,
    ToolCallLedger, ToolCallRecord, ToolName, ToolPayloadJson, UserMessageId, WarmChatId,
    WarmChatReadiness, WarmChatRejection, WarmChatRequest, WarmChatRuntime, WarmChatSession,
    WriteCompleted,
};
use domain::{
    DomainEvent, Nanosecond, OffsetSeconds, SpanSeconds, TimeSpan, Timestamp, UnixSeconds,
    UntrustedText,
};
use mcp_server::{
    McpServerConfig, McpTool, PeerInspectorMode, ToolAccessKind, ToolErrorPayload, ToolFuture,
    ToolInvocation, ToolLedgerMode, ToolRegistry, ToolSpec, build_object_schema,
};
use serde_json::{Map, Value, json};
use std::collections::VecDeque;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tauri::Manager;
use testkit_ports::{
    SteppedClock,
    chat_fakes::{
        CollectingChatSink, MemoryChatRepository, MemoryChatRunLedger, ScriptedAiEventStream,
        ScriptedAiProvider, ScriptedChatQueue, ScriptedStopSignal,
    },
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(1_u64);

struct TempMcpDir(PathBuf);

impl TempMcpDir {
    fn new(label: &str) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let seq = TEST_DIR_SEQ.fetch_add(1_u64, Ordering::Relaxed);
        let root = testkit::canonical_temp_dir().expect("canonical tmp");
        let dir = root.join(format!("wc-{label}-{seq}"));
        std::fs::create_dir_all(&dir).expect("temp dir");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700_u32)).expect("chmod");
        Self(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempMcpDir {
    fn drop(&mut self) {
        let _removed = std::fs::remove_dir_all(&self.0);
    }
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0_u32),
        OffsetSeconds::new(0_i32),
    )
    .expect("timestamp")
}

fn span_secs(seconds: u64) -> TimeSpan {
    TimeSpan::try_new(SpanSeconds::new(seconds), Nanosecond::new(0_u32)).expect("span")
}

fn text(raw: &str) -> UntrustedText {
    UntrustedText::try_new(raw).expect("untrusted text")
}

#[derive(Clone)]
struct MutablePreferences {
    prefs: Arc<RwLock<AiPreferences>>,
    fail_reads: Arc<RwLock<PrefsReadMode>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PrefsReadMode {
    Ok,
    Error,
}

impl MutablePreferences {
    fn new(prefs: AiPreferences) -> Self {
        Self {
            prefs: Arc::new(RwLock::new(prefs)),
            fail_reads: Arc::new(RwLock::new(PrefsReadMode::Ok)),
        }
    }

    fn set(&self, next: AiPreferences) {
        *self.prefs.write().expect("prefs write") = next;
    }

    fn set_read_mode(&self, mode: PrefsReadMode) {
        *self.fail_reads.write().expect("mode write") = mode;
    }
}

impl AiPreferencesRepository for MutablePreferences {
    fn load_ai_preferences(
        &self,
    ) -> impl Future<Output = Result<Option<AiPreferences>, SystemPortError>> + Send {
        let mode = *self.fail_reads.read().expect("mode read");
        match mode {
            PrefsReadMode::Ok => {
                std::future::ready(Ok(Some(self.prefs.read().expect("prefs read").clone())))
            }
            PrefsReadMode::Error => std::future::ready(Err(SystemPortError::new(
                application::SystemPort::Repository,
                application::SystemFailure::Unavailable(application::RetryDelay::Unknown),
            ))),
        }
    }

    fn store_ai_preferences(
        &self,
        preferences: &AiPreferences,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        self.set(preferences.clone());
        std::future::ready(Ok(WriteCompleted))
    }
}

#[derive(Default)]
struct MemoryToolLedger {
    records: RwLock<Vec<ToolCallRecord>>,
}

impl ToolCallLedger for MemoryToolLedger {
    fn record_call(
        &self,
        record: &ToolCallRecord,
    ) -> impl Future<Output = Result<RecordOutcome, SystemPortError>> + Send {
        self.records
            .write()
            .expect("ledger write")
            .push(record.clone());
        std::future::ready(Ok(RecordOutcome::Recorded))
    }
}

impl ChatNumberEvidence for MemoryToolLedger {
    fn evidence_for_run(
        &self,
        run: &AiRunId,
    ) -> impl Future<Output = Result<ChatNumberEvidenceSet, SystemPortError>> + Send {
        let payloads: Vec<ToolPayloadJson> = self
            .records
            .read()
            .expect("ledger read")
            .iter()
            .filter(|record| record.run_id() == run)
            .map(|record| record.result_json().clone())
            .collect();
        std::future::ready(Ok(ChatNumberEvidenceSet::Payloads(payloads)))
    }
}

struct CheckingPortfolioTool {
    turns: ChatTurnBook,
    runs: RunMetadataBook,
    seen_turn_hits: Arc<AtomicUsize>,
    seen_metadata_hits: Arc<AtomicUsize>,
}

impl McpTool for CheckingPortfolioTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec::try_new(
            ToolName::try_new("get_portfolio").expect("tool name"),
            "portfolio cash lookup",
            ToolAccessKind::ReadOnly,
            build_object_schema(Map::new(), &[]),
            None,
        )
        .expect("spec")
    }

    fn invoke<'a>(&'a self, invocation: ToolInvocation<'a>) -> ToolFuture<'a> {
        if self.turns.turn_of(invocation.run_id).is_some() {
            self.seen_turn_hits.fetch_add(1_usize, Ordering::SeqCst);
        }
        if self.runs.thesis_metadata(invocation.run_id).is_some() {
            self.seen_metadata_hits.fetch_add(1_usize, Ordering::SeqCst);
        }
        Box::pin(async {
            Ok::<Value, ToolErrorPayload>(json!({
                "cash_krw": "1234567"
            }))
        })
    }
}

#[derive(Default)]
struct TestObserver {
    isolations: RwLock<Vec<(AiProviderKind, IsolationCheck)>>,
    finished: RwLock<Vec<AiJobFinishRecord>>,
}

impl AiRunObserver for TestObserver {
    fn on_isolation(&self, provider: AiProviderKind, check: IsolationCheck) {
        self.isolations
            .write()
            .expect("iso")
            .push((provider, check));
    }

    fn on_finished(&self, record: AiJobFinishRecord) {
        self.finished.write().expect("fin").push(record);
    }
}

struct FakeWarmHandle {
    provider: AiProviderKind,
    max_age_secs: u64,
    alive: Arc<RwLock<WarmLiveness>>,
    shutdown_count: Arc<AtomicUsize>,
    socket_path: PathBuf,
    token_bytes: Vec<u8>,
}

impl WarmHandle for FakeWarmHandle {
    fn provider(&self) -> AiProviderKind {
        self.provider
    }

    fn max_age(&self) -> TimeSpan {
        span_secs(self.max_age_secs)
    }

    fn liveness(&self) -> WarmBoxFuture<'_, WarmLiveness> {
        Box::pin(async move { *self.alive.read().expect("alive") })
    }

    fn shutdown(self) -> WarmBoxFuture<'static, ()> {
        Box::pin(async move {
            self.shutdown_count.fetch_add(1_usize, Ordering::SeqCst);
        })
    }
}

struct VecEventStream {
    events: VecDeque<AiEvent>,
    end_gate: Option<Arc<tokio::sync::Notify>>,
}

impl VecEventStream {
    fn immediate(events: VecDeque<AiEvent>) -> Self {
        Self {
            events,
            end_gate: None,
        }
    }

    fn gated(events: VecDeque<AiEvent>, gate: Arc<tokio::sync::Notify>) -> Self {
        Self {
            events,
            end_gate: Some(gate),
        }
    }
}

impl AiEventStream for VecEventStream {
    async fn next(&mut self) -> Result<Option<AiEvent>, InformationError> {
        if let Some(event) = self.events.pop_front() {
            return Ok(Some(event));
        }
        if let Some(gate) = self.end_gate.take() {
            gate.notified().await;
        }
        Ok(None)
    }
}

#[derive(Clone, Copy)]
enum PrewarmScript {
    Ready,
    Rejected(IsolationFailure),
    Error,
    HangUntilCancel,
    ReadyAfterGate,
}

#[derive(Clone, Copy)]
enum SendScript {
    Reply(Option<&'static str>),
    GatedReply(&'static str),
    CallPortfolioAndReply(&'static str),
    Fail,
}

struct FakeWarmBackend {
    prewarm_calls: AtomicUsize,
    send_calls: AtomicUsize,
    cancel_calls: Arc<AtomicUsize>,
    shutdown_count: Arc<AtomicUsize>,
    prewarm_mode: RwLock<PrewarmScript>,
    send_mode: RwLock<SendScript>,
    prewarm_entered: Arc<tokio::sync::Notify>,
    prewarm_release: Arc<tokio::sync::Notify>,
    stream_end_gate: Arc<tokio::sync::Notify>,
    last_prewarm_settings: RwLock<Option<ResolvedChatSettings>>,
    last_send_spec: RwLock<Option<RunSpec>>,
    next_alive: Arc<RwLock<WarmLiveness>>,
    claude_max_age: u64,
    codex_max_age: u64,
}

impl FakeWarmBackend {
    fn new() -> Self {
        Self {
            prewarm_calls: AtomicUsize::new(0_usize),
            send_calls: AtomicUsize::new(0_usize),
            cancel_calls: Arc::new(AtomicUsize::new(0_usize)),
            shutdown_count: Arc::new(AtomicUsize::new(0_usize)),
            prewarm_mode: RwLock::new(PrewarmScript::Ready),
            send_mode: RwLock::new(SendScript::Reply(Some("예열 응답입니다."))),
            prewarm_entered: Arc::new(tokio::sync::Notify::new()),
            prewarm_release: Arc::new(tokio::sync::Notify::new()),
            stream_end_gate: Arc::new(tokio::sync::Notify::new()),
            last_prewarm_settings: RwLock::new(None),
            last_send_spec: RwLock::new(None),
            next_alive: Arc::new(RwLock::new(WarmLiveness::Alive)),
            claude_max_age: 600_u64,
            codex_max_age: 240_u64,
        }
    }

    fn build_ready_handle(
        &self,
        settings: &ResolvedChatSettings,
        link: McpRunLink,
    ) -> FakeWarmHandle {
        link.binder
            .bind(ProcessId::try_new(std::process::id()).ok());
        let max_age_secs = match settings.provider {
            AiProviderKind::Claude => self.claude_max_age,
            AiProviderKind::Codex => self.codex_max_age,
            AiProviderKind::Antigravity => 60_u64,
        };
        FakeWarmHandle {
            provider: settings.provider,
            max_age_secs,
            alive: Arc::clone(&self.next_alive),
            shutdown_count: Arc::clone(&self.shutdown_count),
            socket_path: link.socket_path,
            token_bytes: link.token.as_exposed_secret().to_vec(),
        }
    }
}

async fn call_mcp_get_portfolio(socket_path: &PathBuf, token_bytes: &[u8]) {
    let stream = UnixStream::connect(socket_path).await.expect("connect mcp");
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);
    let mut auth = b"AUTH ".to_vec();
    auth.extend_from_slice(token_bytes);
    auth.push(b'\n');
    write_half.write_all(&auth).await.expect("auth");
    write_half.flush().await.expect("flush");
    let init = format!(
        "{}\n",
        json!({
            "jsonrpc": "2.0",
            "id": 1_i32,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "warm-test", "version": "1.0"}
            }
        })
    );
    write_half.write_all(init.as_bytes()).await.expect("init");
    write_half.flush().await.expect("flush");
    let mut line = String::new();
    let _read = tokio::time::timeout(Duration::from_secs(2_u64), reader.read_line(&mut line))
        .await
        .expect("timeout")
        .expect("read");
    let initialized = format!(
        "{}\n",
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
    );
    write_half
        .write_all(initialized.as_bytes())
        .await
        .expect("initialized");
    let call = format!(
        "{}\n",
        json!({
            "jsonrpc": "2.0",
            "id": 2_i32,
            "method": "tools/call",
            "params": {"name": "get_portfolio", "arguments": {}}
        })
    );
    write_half.write_all(call.as_bytes()).await.expect("call");
    write_half.flush().await.expect("flush");
    line.clear();
    let _reply = tokio::time::timeout(Duration::from_secs(2_u64), reader.read_line(&mut line))
        .await
        .expect("timeout")
        .expect("read");
    assert!(line.contains("1234567"), "mcp tool reply: {line}");
}

async fn wait_for_prewarm_cancel(
    cancel: WarmPrewarmCancel,
    cancel_calls: Arc<AtomicUsize>,
    entered: Arc<tokio::sync::Notify>,
) -> Result<WarmPrewarmProbe<FakeWarmHandle>, InformationError> {
    let wake = Arc::new(tokio::sync::Notify::new());
    let wake_on_cancel = Arc::clone(&wake);
    cancel.on_cancel(move || {
        cancel_calls.fetch_add(1_usize, Ordering::SeqCst);
        wake_on_cancel.notify_one();
    });
    entered.notify_one();
    wake.notified().await;
    Err(InformationError::Unavailable(ResetTime::NotProvided))
}

impl WarmProviderBackend for FakeWarmBackend {
    type Handle = FakeWarmHandle;
    type Stream = VecEventStream;

    fn prewarm_with_mcp(
        &self,
        _spec: RunSpec,
        settings: ResolvedChatSettings,
        link: McpRunLink,
        cancel: WarmPrewarmCancel,
    ) -> WarmBoxFuture<'_, Result<WarmPrewarmProbe<Self::Handle>, InformationError>> {
        Box::pin(async move {
            self.prewarm_calls.fetch_add(1_usize, Ordering::SeqCst);
            *self
                .last_prewarm_settings
                .write()
                .expect("prewarm settings") = Some(settings.clone());
            let mode = *self.prewarm_mode.read().expect("mode");
            match mode {
                PrewarmScript::Error => Err(InformationError::Unavailable(ResetTime::NotProvided)),
                PrewarmScript::Rejected(failure) => Ok(WarmPrewarmProbe::Rejected(
                    IsolationCheck::Rejected(failure),
                )),
                PrewarmScript::HangUntilCancel => {
                    wait_for_prewarm_cancel(
                        cancel,
                        Arc::clone(&self.cancel_calls),
                        Arc::clone(&self.prewarm_entered),
                    )
                    .await
                }
                PrewarmScript::ReadyAfterGate => {
                    self.prewarm_entered.notify_one();
                    self.prewarm_release.notified().await;
                    Ok(WarmPrewarmProbe::Ready(
                        self.build_ready_handle(&settings, link),
                    ))
                }
                PrewarmScript::Ready => Ok(WarmPrewarmProbe::Ready(
                    self.build_ready_handle(&settings, link),
                )),
            }
        })
    }

    fn send_on_warm(
        &self,
        handle: Self::Handle,
        spec: RunSpec,
        _history: ChatHistory,
        _message: UntrustedText,
    ) -> WarmBoxFuture<'_, Result<Self::Stream, InformationError>> {
        Box::pin(async move {
            self.send_calls.fetch_add(1_usize, Ordering::SeqCst);
            *self.last_send_spec.write().expect("last spec") = Some(spec);
            let mode = *self.send_mode.read().expect("send mode");
            match mode {
                SendScript::Fail => Err(InformationError::Unavailable(ResetTime::NotProvided)),
                SendScript::Reply(reply) => {
                    let events: VecDeque<AiEvent> = reply
                        .into_iter()
                        .map(|body| AiEvent::TextDelta(text(body)))
                        .collect();
                    Ok(VecEventStream::immediate(events))
                }
                SendScript::GatedReply(body) => Ok(VecEventStream::gated(
                    VecDeque::from([AiEvent::TextDelta(text(body))]),
                    Arc::clone(&self.stream_end_gate),
                )),
                SendScript::CallPortfolioAndReply(body) => {
                    call_mcp_get_portfolio(&handle.socket_path, &handle.token_bytes).await;
                    Ok(VecEventStream::immediate(VecDeque::from([
                        AiEvent::TextDelta(text(body)),
                    ])))
                }
            }
        })
    }
}

fn chat_request(run_id: &str, config: ChatModelConfig) -> SendChatRequest {
    SendChatRequest::new(
        ChatTurnIdentity {
            session: ChatSessionId::try_new("main-chat").expect("sess"),
            turn: ChatTurnId::try_new("turn-1").expect("turn"),
            run: AiRunId::try_new(run_id).expect("run"),
        },
        UserMessageId::try_new("msg-1").expect("msg"),
        text("현금 얼마야"),
        None,
        config,
    )
}

fn default_chat_config() -> ChatModelConfig {
    ChatModelConfig {
        model: ModelSelection::Default,
        effort: ReasoningEffort::Default,
    }
}

struct StubInspector {
    parent_pid: ProcessId,
    executable: ExecutablePath,
}

impl PeerProcessInspector for StubInspector {
    fn inspect(
        &self,
        _pid: ProcessId,
    ) -> impl Future<Output = Result<PeerProcessInfo, PeerProcessLookupError>> + Send {
        std::future::ready(Ok(PeerProcessInfo::new(
            self.parent_pid,
            self.executable.clone(),
        )))
    }
}

fn build_mcp_host(
    base_dir: PathBuf,
    clock: Arc<SteppedClock>,
    registry: Arc<ToolRegistry>,
    ledger: Arc<MemoryToolLedger>,
) -> Arc<McpServerHost<SteppedClock, StubInspector, MemoryToolLedger>> {
    let bridge = BridgeLocation::new();
    let _set = bridge.set(PathBuf::from("/usr/local/bin/mcp-bridge"));
    let parent_pid = ProcessId::try_new(std::process::id()).expect("pid");
    let executable = ExecutablePath::try_new("/usr/local/bin/mcp-bridge").expect("exe");
    Arc::new(McpServerHost::new(McpServerHostParts {
        clock,
        inspector: PeerInspectorMode::Configured(Arc::new(StubInspector {
            parent_pid,
            executable,
        })),
        config: McpServerConfig::default_config().expect("cfg"),
        registry,
        ledger: ToolLedgerMode::Configured(ledger),
        base_dir,
        bridge,
    }))
}

type TestMcpHost = McpServerHost<SteppedClock, StubInspector, MemoryToolLedger>;
type TestWarmPool = WarmChatPool<FakeWarmBackend, TestMcpHost, MutablePreferences, SteppedClock>;

fn block_on_test<F: Future<Output = ()>>(future: F) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt")
        .block_on(future);
}

fn build_test_pool(
    base_dir: &std::path::Path,
    clock: &Arc<SteppedClock>,
    prefs: &Arc<MutablePreferences>,
    refill: WarmRefillMode,
) -> (Arc<FakeWarmBackend>, TestWarmPool) {
    let host = build_mcp_host(
        base_dir.to_path_buf(),
        Arc::clone(clock),
        Arc::new(ToolRegistry::new()),
        Arc::new(MemoryToolLedger::default()),
    );
    let backend = Arc::new(FakeWarmBackend::new());
    let pool = WarmChatPool::builder(
        Arc::clone(&backend),
        host,
        Arc::clone(prefs),
        Arc::clone(clock),
    )
    .with_refill_mode(refill)
    .build();
    (backend, pool)
}

async fn prewarm_default(
    pool: &TestWarmPool,
    clock: &SteppedClock,
    id: &str,
) -> PrewarmChatOutcome {
    PrewarmChat::new(pool, clock)
        .execute(WarmChatRequest::new(
            AiRunId::try_new(id).expect("id"),
            default_chat_config(),
        ))
        .await
}

async fn run_cold_fallback_turn(
    pool: &TestWarmPool,
    clock: &SteppedClock,
    run_id: &str,
    cold_reply: &str,
) -> SendChatOutcome {
    let cold_provider = ScriptedAiProvider::default();
    cold_provider
        .script_run()
        .push(Ok(ScriptedAiEventStream::from_events(vec![
            AiEvent::IsolationChecked(IsolationCheck::Passed),
            AiEvent::TextDelta(text(cold_reply)),
        ])));
    let repo = MemoryChatRepository::default();
    let ledger = MemoryChatRunLedger::default();
    let queue = ScriptedChatQueue::default();
    let sender = SendChatMessage::new(&cold_provider, &repo, &ledger, &queue, clock);
    SendWarmChatMessage::with_default_max_age(sender, pool)
        .execute(
            chat_request(run_id, default_chat_config()),
            &mut CollectingChatSink::default(),
            &ScriptedStopSignal::always_active(),
        )
        .await
}

struct E2ePoolHarness {
    pool: TestWarmPool,
    backend: Arc<FakeWarmBackend>,
    tool_ledger: Arc<MemoryToolLedger>,
    observer: Arc<TestObserver>,
    turn_hits: Arc<AtomicUsize>,
    metadata_hits: Arc<AtomicUsize>,
}

fn setup_e2e_pool(
    base_dir: &std::path::Path,
    clock: &Arc<SteppedClock>,
    turns: &ChatTurnBook,
) -> E2ePoolHarness {
    let runs = RunMetadataBook::new();
    let turn_hits = Arc::new(AtomicUsize::new(0_usize));
    let metadata_hits = Arc::new(AtomicUsize::new(0_usize));
    let mut registry = ToolRegistry::new();
    registry
        .register(Arc::new(CheckingPortfolioTool {
            turns: turns.clone(),
            runs: runs.clone(),
            seen_turn_hits: Arc::clone(&turn_hits),
            seen_metadata_hits: Arc::clone(&metadata_hits),
        }))
        .expect("register");
    let tool_ledger = Arc::new(MemoryToolLedger::default());
    let host = build_mcp_host(
        base_dir.to_path_buf(),
        Arc::clone(clock),
        Arc::new(registry),
        Arc::clone(&tool_ledger),
    );
    let prefs = Arc::new(MutablePreferences::new(AiPreferences::initial()));
    let backend = Arc::new(FakeWarmBackend::new());
    *backend.send_mode.write().expect("mode") =
        SendScript::CallPortfolioAndReply("현재 보유 현금은 1,234,567원입니다.");
    let observer = Arc::new(TestObserver::default());
    let observer_dyn: Arc<dyn AiRunObserver> = Arc::<TestObserver>::clone(&observer);
    let pool = WarmChatPool::builder(Arc::clone(&backend), host, prefs, Arc::clone(clock))
        .with_runs(runs)
        .with_observer(observer_dyn)
        .with_refill_mode(WarmRefillMode::Manual)
        .build();
    E2ePoolHarness {
        pool,
        backend,
        tool_ledger,
        observer,
        turn_hits,
        metadata_hits,
    }
}

#[test]
fn warm_hit_rebinds_mcp_run_id_populates_books_and_passes_number_check() {
    block_on_test(async {
        let base_dir = TempMcpDir::new("e2e-hit");
        let clock = Arc::new(SteppedClock::new(at(1_700_000_000_i64)));
        let turns = ChatTurnBook::new();
        let harness = setup_e2e_pool(base_dir.path(), &clock, &turns);
        let PrewarmChatOutcome::Ready(_) =
            prewarm_default(&harness.pool, clock.as_ref(), "warm-prewarm-hit").await
        else {
            panic!("expected ready prewarm");
        };
        assert!(harness.pool.has_ready_session().await);

        let cold_provider = ScriptedAiProvider::default();
        let repo = MemoryChatRepository::default();
        let chat_ledger = MemoryChatRunLedger::default();
        let queue = ScriptedChatQueue::default();
        let req = chat_request("turn-run-42", default_chat_config());
        let _turn_guard = turns.open(
            req.run_id(),
            ChatTurnRef {
                session: req.session_id().clone(),
                turn: req.turn_id().clone(),
            },
        );
        let sender =
            SendChatMessage::new(&cold_provider, &repo, &chat_ledger, &queue, clock.as_ref())
                .with_number_evidence(harness.tool_ledger.as_ref());
        let outcome = SendWarmChatMessage::with_default_max_age(sender, &harness.pool)
            .execute(
                req,
                &mut CollectingChatSink::default(),
                &ScriptedStopSignal::always_active(),
            )
            .await;

        let SendChatOutcome::Completed(summary) = outcome else {
            panic!("expected warm hit completion: {outcome:?}");
        };
        assert_eq!(summary.mode(), ChatExecutionMode::WarmPreverified);
        assert_eq!(summary.number_check(), Some(ChatNumberCheck::Verified));
        assert!(cold_provider.calls().is_empty(), "zero cold spawns");
        assert_eq!(
            harness.backend.prewarm_calls.load(Ordering::SeqCst),
            1_usize
        );
        assert_eq!(harness.backend.send_calls.load(Ordering::SeqCst), 1_usize);
        assert_eq!(harness.turn_hits.load(Ordering::SeqCst), 1_usize);
        assert_eq!(harness.metadata_hits.load(Ordering::SeqCst), 1_usize);
        assert_eq!(
            harness.observer.finished.read().expect("fin").len(),
            1_usize
        );

        harness.pool.shutdown_pool().await;
    });
}

#[test]
fn settings_change_event_invalidates_changed_model_and_preserves_matching() {
    block_on_test(async {
        let base_dir = TempMcpDir::new("settings-evt");
        let clock = Arc::new(SteppedClock::new(at(1_700_000_000_i64)));
        let prefs = Arc::new(MutablePreferences::new(AiPreferences::initial()));
        let (backend, pool) =
            build_test_pool(base_dir.path(), &clock, &prefs, WarmRefillMode::Manual);
        let slot = WarmChatSlot::default();
        slot.bind(Arc::new(pool.clone()));
        let mut bus_builder = EventBusBuilder::default();
        bus_builder.subscribe(warm_chat_event_kinds(), WarmChatSettingsSubscriber(slot));
        let bus = bus_builder.build();

        let _ready = prewarm_default(&pool, clock.as_ref(), "pw-s1").await;
        assert!(pool.has_ready_session().await);
        pool.invalidate_for_settings_change().await;
        assert!(pool.has_ready_session().await);
        assert_eq!(backend.shutdown_count.load(Ordering::SeqCst), 0_usize);

        let mut changed_model = AiPreferences::initial();
        changed_model.set_task(AiTaskPreference {
            task: AiTask::Chat,
            model: AiModelChoice::Sonnet,
            effort: AiEffortChoice::Medium,
        });
        prefs.set(changed_model);
        let _delivery = bus.publish(DomainEvent::SettingsChanged);
        tokio::time::sleep(Duration::from_millis(50_u64)).await;
        assert!(!pool.has_ready_session().await);
        assert_eq!(backend.shutdown_count.load(Ordering::SeqCst), 1_usize);

        pool.shutdown_pool().await;
    });
}

#[test]
fn config_dir_mismatch_falls_back_cold_and_antigravity_is_excluded() {
    block_on_test(async {
        let base_dir = TempMcpDir::new("settings-dir");
        let clock = Arc::new(SteppedClock::new(at(1_700_000_000_i64)));
        let prefs = Arc::new(MutablePreferences::new(AiPreferences::initial()));
        let (backend, pool) =
            build_test_pool(base_dir.path(), &clock, &prefs, WarmRefillMode::Manual);

        let _ready = prewarm_default(&pool, clock.as_ref(), "pw-s2").await;
        let mut changed_dir = AiPreferences::initial();
        changed_dir.set_config_dir(Some(
            ClaudeConfigDir::try_new("/tmp/custom-claude-dir").expect("dir"),
        ));
        prefs.set(changed_dir);

        let outcome =
            run_cold_fallback_turn(&pool, clock.as_ref(), "turn-after-dir", "새 설정 콜드 답변")
                .await;
        let SendChatOutcome::Completed(summary) = outcome else {
            panic!("expected cold fallback completion: {outcome:?}");
        };
        assert_eq!(summary.mode(), ChatExecutionMode::FreshAnalysis);
        assert_eq!(backend.send_calls.load(Ordering::SeqCst), 0_usize);
        assert_eq!(backend.shutdown_count.load(Ordering::SeqCst), 1_usize);

        let mut antigravity_prefs = AiPreferences::initial();
        antigravity_prefs.set_task(AiTaskPreference {
            task: AiTask::Chat,
            model: AiModelChoice::GeminiNeon,
            effort: AiEffortChoice::High,
        });
        prefs.set(antigravity_prefs);
        let before_ag = backend.prewarm_calls.load(Ordering::SeqCst);
        let ag_outcome = prewarm_default(&pool, clock.as_ref(), "pw-ag").await;
        let PrewarmChatOutcome::Rejected(WarmChatRejection::ProviderError(_)) = ag_outcome else {
            panic!("expected Antigravity provider error");
        };
        assert_eq!(backend.prewarm_calls.load(Ordering::SeqCst), before_ag);

        pool.shutdown_pool().await;
    });
}

#[test]
fn stale_codex_dead_process_isolation_rejection_and_send_failure_fallback() {
    block_on_test(async {
        let base_dir = TempMcpDir::new("fallback");
        let clock = Arc::new(SteppedClock::new(at(1_700_000_000_i64)));
        let mut codex_prefs = AiPreferences::initial();
        codex_prefs.set_task(AiTaskPreference {
            task: AiTask::Chat,
            model: AiModelChoice::GptSol,
            effort: AiEffortChoice::High,
        });
        let prefs = Arc::new(MutablePreferences::new(codex_prefs));
        let (backend, pool) =
            build_test_pool(base_dir.path(), &clock, &prefs, WarmRefillMode::Manual);

        let _ready = prewarm_default(&pool, clock.as_ref(), "pw-codex-1").await;
        clock.advance_by(span_secs(241_u64)).expect("advance");
        assert!(pool.take_ready().await.expect("take").is_none());
        assert_eq!(backend.shutdown_count.load(Ordering::SeqCst), 1_usize);

        let _ready_dead = prewarm_default(&pool, clock.as_ref(), "pw-dead").await;
        *backend.next_alive.write().expect("alive") = WarmLiveness::Exited;
        assert!(pool.take_ready().await.expect("take").is_none());
        assert_eq!(backend.shutdown_count.load(Ordering::SeqCst), 2_usize);

        *backend.next_alive.write().expect("alive") = WarmLiveness::Alive;
        *backend.prewarm_mode.write().expect("mode") =
            PrewarmScript::Rejected(IsolationFailure::McpServers);
        let rejected = prewarm_default(&pool, clock.as_ref(), "pw-rej").await;
        assert_eq!(
            rejected,
            PrewarmChatOutcome::Rejected(WarmChatRejection::IsolationRejected(
                IsolationFailure::McpServers
            ))
        );

        *backend.prewarm_mode.write().expect("mode") = PrewarmScript::Ready;
        *backend.send_mode.write().expect("send") = SendScript::Fail;
        let _ready_fail = prewarm_default(&pool, clock.as_ref(), "pw-send-fail").await;
        let outcome =
            run_cold_fallback_turn(&pool, clock.as_ref(), "turn-fail-recover", "콜드 복구 성공")
                .await;
        let SendChatOutcome::Completed(summary) = outcome else {
            panic!("expected cold fallback completion: {outcome:?}");
        };
        assert_eq!(summary.mode(), ChatExecutionMode::FreshAnalysis);

        pool.shutdown_pool().await;
    });
}

#[test]
fn auto_refill_stops_after_single_failure_and_refills_after_consumption() {
    block_on_test(async {
        let base_dir = TempMcpDir::new("auto-refill");
        let clock = Arc::new(SteppedClock::new(at(1_700_000_000_i64)));
        let prefs = Arc::new(MutablePreferences::new(AiPreferences::initial()));
        let (backend, pool) =
            build_test_pool(base_dir.path(), &clock, &prefs, WarmRefillMode::Auto);
        *backend.prewarm_mode.write().expect("mode") = PrewarmScript::Error;

        let slot = WarmChatSlot::default();
        slot.bind(Arc::new(pool.clone()));
        slot.schedule_prewarm();
        tokio::time::sleep(Duration::from_millis(60_u64)).await;
        assert_eq!(backend.prewarm_calls.load(Ordering::SeqCst), 1_usize);

        *backend.prewarm_mode.write().expect("mode") = PrewarmScript::Ready;
        slot.schedule_prewarm();
        tokio::time::sleep(Duration::from_millis(60_u64)).await;
        assert!(pool.has_ready_session().await);

        let warm_out =
            run_cold_fallback_turn(&pool, clock.as_ref(), "turn-auto-refill", "unused").await;
        let SendChatOutcome::Completed(summary) = warm_out else {
            panic!("expected completed warm turn");
        };
        assert_eq!(summary.mode(), ChatExecutionMode::WarmPreverified);
        tokio::time::sleep(Duration::from_millis(60_u64)).await;
        assert!(pool.has_ready_session().await);

        pool.shutdown_pool().await;
    });
}

#[derive(Default)]
struct RecordingExitRequest {
    prevented: AtomicUsize,
}

impl ExitRequest for RecordingExitRequest {
    fn prevent(&self) {
        self.prevented.fetch_add(1_usize, Ordering::SeqCst);
    }
}

#[test]
fn app_exit_shuts_down_warm_chat_slot_and_rejects_future_prewarm() {
    block_on_test(async {
        let base_dir = TempMcpDir::new("exit");
        let clock = Arc::new(SteppedClock::new(at(1_700_000_000_i64)));
        let prefs = Arc::new(MutablePreferences::new(AiPreferences::initial()));
        let (backend, pool) =
            build_test_pool(base_dir.path(), &clock, &prefs, WarmRefillMode::Manual);
        let _ready = prewarm_default(&pool, clock.as_ref(), "pw-exit").await;
        assert!(pool.has_ready_session().await);

        let slot = WarmChatSlot::default();
        slot.bind(Arc::new(pool.clone()));
        let app = tauri::test::mock_app();
        app.manage(slot);
        app.manage(Lifecycle::new(
            tauri::async_runtime::spawn(std::future::pending()),
            crate::database::DatabaseState::NotConfigured,
        ));
        let finished = Arc::new(tokio::sync::Notify::new());
        let finished_notify = Arc::clone(&finished);
        let request = RecordingExitRequest::default();
        crate::exit::request(
            app.handle(),
            &request,
            ExitCode::new(0_i32),
            Arc::new(
                move |_handle: &tauri::AppHandle<tauri::test::MockRuntime>, _code: ExitCode| {
                    finished_notify.notify_one();
                },
            ),
        );
        tokio::time::timeout(Duration::from_secs(2_u64), finished.notified())
            .await
            .expect("exit finished");

        assert_eq!(request.prevented.load(Ordering::SeqCst), 1_usize);
        assert_eq!(backend.shutdown_count.load(Ordering::SeqCst), 1_usize);
        assert!(!pool.has_ready_session().await);
        let after = prewarm_default(&pool, clock.as_ref(), "pw-after-exit").await;
        let PrewarmChatOutcome::Rejected(WarmChatRejection::ProviderError(_)) = after else {
            panic!("expected prewarm rejection after exit");
        };
    });
}

#[test]
fn resolve_chat_settings_and_missing_availability_cover_all_providers() {
    let mut prefs = AiPreferences::initial();
    prefs.set_config_dir(Some(
        ClaudeConfigDir::try_new("/tmp/claude-cfg").expect("dir"),
    ));
    let claude = resolve_chat_settings(&prefs, &ModelSelection::Default, ReasoningEffort::Default);
    assert_eq!(claude.provider, AiProviderKind::Claude);
    assert_eq!(claude.config_dir, Some(PathBuf::from("/tmp/claude-cfg")));

    let codex_explicit = resolve_chat_settings(
        &prefs,
        &ModelSelection::Named(ModelName::try_new("gpt-6.1-sol").expect("model")),
        ReasoningEffort::Low,
    );
    assert_eq!(codex_explicit.provider, AiProviderKind::Codex);
    assert_eq!(codex_explicit.effort, ReasoningEffort::Low);
    assert_eq!(codex_explicit.config_dir, None);

    let ag_explicit = resolve_chat_settings(
        &prefs,
        &ModelSelection::Named(ModelName::try_new("gemini-4-neon").expect("model")),
        ReasoningEffort::Default,
    );
    assert_eq!(ag_explicit.provider, AiProviderKind::Antigravity);
    assert_eq!(ag_explicit.config_dir, None);

    block_on_test(async {
        let missing_warm: AiAvailability<crate::unavailable::Unavailable> = AiAvailability::Missing;
        assert!(missing_warm.take_ready().await.expect("take").is_none());
        let prewarm_res = missing_warm
            .prewarm(WarmChatRequest::new(
                AiRunId::try_new("missing-pw").expect("id"),
                default_chat_config(),
            ))
            .await;
        let Err(InformationError::Unavailable(_)) = prewarm_res else {
            panic!("expected unavailable on missing warm prewarm");
        };
        missing_warm
            .discard(&WarmChatId::try_new("missing-id").expect("id"))
            .await
            .expect("discard ok");
    });
}

#[test]
fn shutdown_and_settings_change_cancel_inflight_hung_prewarm_immediately() {
    block_on_test(async {
        let base_dir = TempMcpDir::new("hang");
        let clock = Arc::new(SteppedClock::new(at(1_700_000_000_i64)));
        let prefs = Arc::new(MutablePreferences::new(AiPreferences::initial()));
        let (backend, pool) =
            build_test_pool(base_dir.path(), &clock, &prefs, WarmRefillMode::Auto);
        *backend.prewarm_mode.write().expect("mode") = PrewarmScript::HangUntilCancel;

        let slot = WarmChatSlot::default();
        slot.bind(Arc::new(pool.clone()));
        slot.schedule_prewarm();
        tokio::time::sleep(Duration::from_millis(40_u64)).await;
        assert_eq!(
            backend.prewarm_calls.load(Ordering::SeqCst),
            1_usize,
            "inflight prewarm started"
        );

        let mut changed = AiPreferences::initial();
        changed.set_task(AiTaskPreference {
            task: AiTask::Chat,
            model: AiModelChoice::Sonnet,
            effort: AiEffortChoice::Medium,
        });
        prefs.set(changed);
        tokio::time::timeout(
            Duration::from_secs(2_u64),
            pool.invalidate_for_settings_change(),
        )
        .await
        .expect("settings invalidation unblocks hung prewarm");
        assert!(
            backend.cancel_calls.load(Ordering::SeqCst) >= 1_usize,
            "settings change cancelled inflight prewarm"
        );

        tokio::time::sleep(Duration::from_millis(40_u64)).await;
        tokio::time::timeout(Duration::from_secs(2_u64), pool.shutdown_pool())
            .await
            .expect("shutdown_pool must not deadlock on hung prewarm");
        assert!(
            backend.cancel_calls.load(Ordering::SeqCst) >= 2_usize,
            "shutdown cancelled second inflight prewarm"
        );
        assert!(
            !pool.has_ready_session().await,
            "no ready session after shutdown"
        );
    });
}

fn default_chat_spec(run_id: &str, prompt: &str) -> RunSpec {
    RunSpec::new(
        AiRunId::try_new(run_id).expect("id"),
        application::RunInput::Analysis(
            application::AnalysisPrompt::try_new(prompt).expect("prompt"),
        ),
        ModelSelection::Default,
        ReasoningEffort::Default,
        application::RunPurpose::Chat,
    )
}

#[test]
fn refill_waits_for_active_warm_stream_close_and_early_drop() {
    block_on_test(async {
        let base_dir = TempMcpDir::new("no-dup");
        let clock = Arc::new(SteppedClock::new(at(1_700_000_000_i64)));
        let prefs = Arc::new(MutablePreferences::new(AiPreferences::initial()));
        let (backend, pool) =
            build_test_pool(base_dir.path(), &clock, &prefs, WarmRefillMode::Auto);
        *backend.send_mode.write().expect("send mode") = SendScript::GatedReply("스트리밍 중");

        let _ready = prewarm_default(&pool, clock.as_ref(), "pw-nodup-1").await;
        let session = pool
            .take_ready()
            .await
            .expect("take")
            .expect("ready session");
        let mut stream = pool
            .send_on_warm(
                session,
                default_chat_spec("turn-nodup-1", "질문"),
                ChatHistory::new(Vec::new()),
                text("질문"),
            )
            .await
            .expect("warm stream");
        assert!(stream.next().await.expect("first").is_some(), "got delta");
        tokio::time::sleep(Duration::from_millis(60_u64)).await;
        assert_eq!(
            backend.prewarm_calls.load(Ordering::SeqCst),
            1_usize,
            "no concurrent prewarm spawn while active warm stream is open"
        );
        backend.stream_end_gate.notify_one();
        assert!(stream.next().await.expect("end").is_none(), "stream ended");
        tokio::time::sleep(Duration::from_millis(60_u64)).await;
        assert_eq!(backend.prewarm_calls.load(Ordering::SeqCst), 2_usize);
        assert!(pool.has_ready_session().await);

        let drop_session = pool.take_ready().await.expect("take").expect("ready");
        let drop_stream = pool
            .send_on_warm(
                drop_session,
                default_chat_spec("turn-drop-refill", "중단"),
                ChatHistory::new(Vec::new()),
                text("중단"),
            )
            .await
            .expect("drop warm stream");
        tokio::time::sleep(Duration::from_millis(40_u64)).await;
        assert_eq!(backend.prewarm_calls.load(Ordering::SeqCst), 2_usize);
        {
            let _dropped = drop_stream;
        }
        tokio::time::sleep(Duration::from_millis(60_u64)).await;
        assert_eq!(backend.prewarm_calls.load(Ordering::SeqCst), 3_usize);
        assert!(pool.has_ready_session().await);

        pool.shutdown_pool().await;
    });
}

#[test]
fn cold_fallback_after_expiry_recovers_warm_pool_refill() {
    block_on_test(async {
        let base_dir = TempMcpDir::new("cold-rec");
        let clock = Arc::new(SteppedClock::new(at(1_700_000_000_i64)));
        let prefs = Arc::new(MutablePreferences::new(AiPreferences::initial()));
        let (backend, pool) =
            build_test_pool(base_dir.path(), &clock, &prefs, WarmRefillMode::Auto);

        let _ready = prewarm_default(&pool, clock.as_ref(), "pw-exp-1").await;
        assert_eq!(backend.prewarm_calls.load(Ordering::SeqCst), 1_usize);
        clock.advance_by(span_secs(601_u64)).expect("expire");
        let cold_out =
            run_cold_fallback_turn(&pool, clock.as_ref(), "turn-cold-recover", "콜드 답변").await;
        let SendChatOutcome::Completed(summary) = cold_out else {
            panic!("expected cold fallback completion");
        };
        assert_eq!(summary.mode(), ChatExecutionMode::FreshAnalysis);
        tokio::time::sleep(Duration::from_millis(60_u64)).await;
        assert_eq!(
            backend.prewarm_calls.load(Ordering::SeqCst),
            2_usize,
            "cold fallback turn completion schedules refill"
        );
        assert!(
            pool.has_ready_session().await,
            "pool recovered ready session after cold fallback"
        );

        pool.shutdown_pool().await;
    });
}

#[test]
fn db_preferences_error_refuses_prewarm_and_send_on_warm_passes_resolved_settings() {
    block_on_test(async {
        let base_dir = TempMcpDir::new("db-err");
        let clock = Arc::new(SteppedClock::new(at(1_700_000_000_i64)));
        let mut codex_prefs = AiPreferences::initial();
        codex_prefs.set_task(AiTaskPreference {
            task: AiTask::Chat,
            model: AiModelChoice::GptSol,
            effort: AiEffortChoice::High,
        });
        let prefs = Arc::new(MutablePreferences::new(codex_prefs));
        let (backend, pool) =
            build_test_pool(base_dir.path(), &clock, &prefs, WarmRefillMode::Auto);

        prefs.set_read_mode(PrefsReadMode::Error);
        let PrewarmChatOutcome::Rejected(WarmChatRejection::ProviderError(
            InformationError::Unavailable(_),
        )) = prewarm_default(&pool, clock.as_ref(), "pw-db-err").await
        else {
            panic!("db error must fail prewarm conservatively");
        };
        assert_eq!(backend.prewarm_calls.load(Ordering::SeqCst), 0_usize);

        prefs.set_read_mode(PrefsReadMode::Ok);
        let _ready = prewarm_default(&pool, clock.as_ref(), "pw-codex-ok").await;
        let session = pool.take_ready().await.expect("take").expect("ready");
        let mut stream = pool
            .send_on_warm(
                session,
                default_chat_spec("turn-codex-resolved", "질문"),
                ChatHistory::new(Vec::new()),
                text("질문"),
            )
            .await
            .expect("send on warm");
        while stream.next().await.expect("next").is_some() {}
        let sent_spec = backend
            .last_send_spec
            .read()
            .expect("spec")
            .clone()
            .expect("recorded spec");
        assert_eq!(
            sent_spec.model(),
            &ModelSelection::Named(ModelName::try_new("gpt-6.1-sol").expect("model")),
            "send_on_warm passes resolved model from matched settings"
        );
        assert_eq!(sent_spec.effort(), ReasoningEffort::High);

        tokio::time::sleep(Duration::from_millis(60_u64)).await;
        assert!(pool.has_ready_session().await);
        prefs.set_read_mode(PrefsReadMode::Error);
        assert!(pool.take_ready().await.expect("take").is_none());

        pool.shutdown_pool().await;
    });
}

struct GatedColdStream {
    events: VecDeque<AiEvent>,
    started: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
}

impl AiEventStream for GatedColdStream {
    async fn next(&mut self) -> Result<Option<AiEvent>, InformationError> {
        if let Some(event) = self.events.pop_front() {
            return Ok(Some(event));
        }
        self.started.notify_one();
        self.release.notified().await;
        Ok(None)
    }
}

struct GatedColdProvider {
    started: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
}

impl AiProvider for GatedColdProvider {
    type Stream = GatedColdStream;

    fn run(
        &self,
        _spec: RunSpec,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        std::future::ready(Ok(GatedColdStream {
            events: VecDeque::from([
                AiEvent::IsolationChecked(IsolationCheck::Passed),
                AiEvent::TextDelta(text("콜드 스트리밍 응답")),
            ]),
            started: Arc::clone(&self.started),
            release: Arc::clone(&self.release),
        }))
    }

    fn resume(
        &self,
        spec: RunSpec,
        _history: ChatHistory,
        _message: UntrustedText,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        self.run(spec)
    }

    fn usage(&self) -> impl Future<Output = Result<AiUsage, InformationError>> + Send {
        std::future::ready(Ok(AiUsage::Unknown))
    }

    fn interrupt(
        &self,
        _run: &AiRunId,
    ) -> impl Future<Output = Result<(), InformationError>> + Send {
        std::future::ready(Ok(()))
    }

    fn verify_isolation(
        &self,
        _kind: RunKind,
    ) -> impl Future<Output = Result<IsolationCheck, InformationError>> + Send {
        std::future::ready(Ok(IsolationCheck::Passed))
    }
}

fn spawn_gated_cold_turn(
    pool: TestWarmPool,
    clock: Arc<SteppedClock>,
    started: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
    run_id: String,
) -> tokio::task::JoinHandle<SendChatOutcome> {
    tokio::spawn(async move {
        let cold_provider = GatedColdProvider { started, release };
        let repo = MemoryChatRepository::default();
        let ledger = MemoryChatRunLedger::default();
        let queue = ScriptedChatQueue::default();
        let sender = SendChatMessage::new(&cold_provider, &repo, &ledger, &queue, clock.as_ref());
        SendWarmChatMessage::with_default_max_age(sender, &pool)
            .execute(
                chat_request(&run_id, default_chat_config()),
                &mut CollectingChatSink::default(),
                &ScriptedStopSignal::always_active(),
            )
            .await
    })
}

fn prefs_for_chat(model: AiModelChoice, effort: AiEffortChoice) -> AiPreferences {
    let mut next = AiPreferences::initial();
    next.set_task(AiTaskPreference {
        task: AiTask::Chat,
        model,
        effort,
    });
    next
}

fn build_settings_bus(pool: &TestWarmPool) -> application::EventBus {
    let slot = WarmChatSlot::default();
    slot.bind(Arc::new(pool.clone()));
    let mut bus_builder = EventBusBuilder::default();
    bus_builder.subscribe(warm_chat_event_kinds(), WarmChatSettingsSubscriber(slot));
    bus_builder.build()
}

#[test]
fn settings_change_during_cold_turn_defers_prewarm_until_completion() {
    block_on_test(async {
        let base_dir = TempMcpDir::new("cold-settings-complete");
        let clock = Arc::new(SteppedClock::new(at(1_700_000_000_i64)));
        let prefs = Arc::new(MutablePreferences::new(AiPreferences::initial()));
        let (backend, pool) =
            build_test_pool(base_dir.path(), &clock, &prefs, WarmRefillMode::Auto);
        let bus = build_settings_bus(&pool);
        let started = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let turn = spawn_gated_cold_turn(
            pool.clone(),
            Arc::clone(&clock),
            Arc::clone(&started),
            Arc::clone(&release),
            String::from("cold-settings-1"),
        );
        tokio::time::timeout(Duration::from_secs(2_u64), started.notified())
            .await
            .expect("first cold turn started");
        assert_eq!(backend.prewarm_calls.load(Ordering::SeqCst), 0_usize);

        let sonnet_prefs = prefs_for_chat(AiModelChoice::Sonnet, AiEffortChoice::Medium);
        prefs.set(sonnet_prefs.clone());
        let _delivery = bus.publish(DomainEvent::SettingsChanged);
        tokio::time::sleep(Duration::from_millis(60_u64)).await;
        assert_eq!(backend.prewarm_calls.load(Ordering::SeqCst), 0_usize);
        assert!(!pool.has_ready_session().await);

        release.notify_one();
        let outcome = tokio::time::timeout(Duration::from_secs(2_u64), turn)
            .await
            .expect("first cold turn joined")
            .expect("task ok");
        let SendChatOutcome::Completed(summary) = outcome else {
            panic!("expected cold completion: {outcome:?}");
        };
        assert_eq!(summary.mode(), ChatExecutionMode::FreshAnalysis);

        tokio::time::sleep(Duration::from_millis(60_u64)).await;
        assert_eq!(backend.prewarm_calls.load(Ordering::SeqCst), 1_usize);
        assert!(pool.has_ready_session().await);
        assert_eq!(
            backend.last_prewarm_settings.read().expect("last").clone(),
            Some(resolve_chat_settings(
                &sonnet_prefs,
                &ModelSelection::Default,
                ReasoningEffort::Default
            ))
        );
        pool.shutdown_pool().await;
    });
}

#[test]
fn settings_change_during_cold_turn_defers_prewarm_until_drop() {
    block_on_test(async {
        let base_dir = TempMcpDir::new("cold-settings-drop");
        let clock = Arc::new(SteppedClock::new(at(1_700_000_000_i64)));
        let prefs = Arc::new(MutablePreferences::new(AiPreferences::initial()));
        let (backend, pool) =
            build_test_pool(base_dir.path(), &clock, &prefs, WarmRefillMode::Auto);
        let bus = build_settings_bus(&pool);
        let started = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let turn = spawn_gated_cold_turn(
            pool.clone(),
            Arc::clone(&clock),
            Arc::clone(&started),
            Arc::clone(&release),
            String::from("cold-settings-drop-1"),
        );
        tokio::time::timeout(Duration::from_secs(2_u64), started.notified())
            .await
            .expect("cold turn started");

        let haiku_prefs = prefs_for_chat(AiModelChoice::Haiku, AiEffortChoice::Low);
        prefs.set(haiku_prefs.clone());
        let _delivery = bus.publish(DomainEvent::SettingsChanged);
        tokio::time::sleep(Duration::from_millis(60_u64)).await;
        assert_eq!(backend.prewarm_calls.load(Ordering::SeqCst), 0_usize);

        turn.abort();
        let _aborted = turn.await;
        tokio::time::sleep(Duration::from_millis(60_u64)).await;
        assert_eq!(backend.prewarm_calls.load(Ordering::SeqCst), 1_usize);
        assert!(pool.has_ready_session().await);
        assert_eq!(
            backend.last_prewarm_settings.read().expect("last").clone(),
            Some(resolve_chat_settings(
                &haiku_prefs,
                &ModelSelection::Default,
                ReasoningEffort::Default
            ))
        );
        pool.shutdown_pool().await;
    });
}

struct TrackingMcpSession<S> {
    inner: S,
    revoked_count: Arc<AtomicUsize>,
}

impl<S: McpRunSession> McpRunSession for TrackingMcpSession<S> {
    fn link(&self) -> Result<McpRunLink, InformationError> {
        self.inner.link()
    }

    fn bind_active_run_id(&self, run: &AiRunId) -> Result<(), InformationError> {
        self.inner.bind_active_run_id(run)
    }

    fn revoke(&self) {
        self.revoked_count.fetch_add(1_usize, Ordering::SeqCst);
        self.inner.revoke();
    }
}

struct TrackingMcpHost {
    inner: Arc<TestMcpHost>,
    opened_count: Arc<AtomicUsize>,
    revoked_count: Arc<AtomicUsize>,
}

impl TrackingMcpHost {
    fn new(inner: Arc<TestMcpHost>) -> Self {
        Self {
            inner,
            opened_count: Arc::new(AtomicUsize::new(0_usize)),
            revoked_count: Arc::new(AtomicUsize::new(0_usize)),
        }
    }
}

impl RunMcpHost for TrackingMcpHost {
    type Session = TrackingMcpSession<<TestMcpHost as RunMcpHost>::Session>;

    fn open(&self, run: &AiRunId) -> Result<Self::Session, InformationError> {
        let inner = self.inner.open(run)?;
        self.opened_count.fetch_add(1_usize, Ordering::SeqCst);
        Ok(TrackingMcpSession {
            inner,
            revoked_count: Arc::clone(&self.revoked_count),
        })
    }
}

struct GatedPreferences {
    prefs: AiPreferences,
    entered: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
}

impl AiPreferencesRepository for GatedPreferences {
    fn load_ai_preferences(
        &self,
    ) -> impl Future<Output = Result<Option<AiPreferences>, SystemPortError>> + Send {
        let prefs = self.prefs.clone();
        let entered = Arc::clone(&self.entered);
        let release = Arc::clone(&self.release);
        async move {
            entered.notify_one();
            release.notified().await;
            Ok(Some(prefs))
        }
    }

    fn store_ai_preferences(
        &self,
        _preferences: &AiPreferences,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        std::future::ready(Ok(WriteCompleted))
    }
}

type TrackingWarmPool<R> = WarmChatPool<FakeWarmBackend, TrackingMcpHost, R, SteppedClock>;

fn build_tracking_pool<R>(
    base_dir: &std::path::Path,
    clock: &Arc<SteppedClock>,
    prefs: &Arc<R>,
    refill: WarmRefillMode,
) -> (
    Arc<FakeWarmBackend>,
    Arc<TrackingMcpHost>,
    TrackingWarmPool<R>,
)
where
    R: AiPreferencesRepository + Send + Sync + 'static,
{
    let inner_host = build_mcp_host(
        base_dir.to_path_buf(),
        Arc::clone(clock),
        Arc::new(ToolRegistry::new()),
        Arc::new(MemoryToolLedger::default()),
    );
    let host = Arc::new(TrackingMcpHost::new(inner_host));
    let backend = Arc::new(FakeWarmBackend::new());
    let pool = WarmChatPool::builder(
        Arc::clone(&backend),
        Arc::clone(&host),
        Arc::clone(prefs),
        Arc::clone(clock),
    )
    .with_refill_mode(refill)
    .build();
    (backend, host, pool)
}

async fn wait_for_ready_session<R>(pool: &TrackingWarmPool<R>)
where
    R: AiPreferencesRepository + Send + Sync + 'static,
{
    for _attempt in 0_usize..100_usize {
        if pool.has_ready_session().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20_u64)).await;
    }
}

#[test]
fn begin_turn_cancels_inflight_prewarm_revokes_mcp_and_refills_on_drop() {
    block_on_test(async {
        let base_dir = TempMcpDir::new("turn-cancel-inflight");
        let clock = Arc::new(SteppedClock::new(at(1_700_000_000_i64)));
        let prefs = Arc::new(MutablePreferences::new(AiPreferences::initial()));
        let (backend, host, pool) =
            build_tracking_pool(base_dir.path(), &clock, &prefs, WarmRefillMode::Auto);
        *backend.prewarm_mode.write().expect("mode") = PrewarmScript::HangUntilCancel;

        let slot = WarmChatSlot::default();
        slot.bind(Arc::new(pool.clone()));
        slot.schedule_prewarm();
        tokio::time::timeout(
            Duration::from_secs(2_u64),
            backend.prewarm_entered.notified(),
        )
        .await
        .expect("inflight prewarm entered");
        assert_eq!(backend.prewarm_calls.load(Ordering::SeqCst), 1_usize);
        assert_eq!(host.opened_count.load(Ordering::SeqCst), 1_usize);
        assert_eq!(host.revoked_count.load(Ordering::SeqCst), 0_usize);

        *backend.prewarm_mode.write().expect("mode") = PrewarmScript::Ready;
        let turn_guard = pool.begin_turn();
        assert_eq!(
            backend.cancel_calls.load(Ordering::SeqCst),
            1_usize,
            "begin_turn must cancel inflight prewarm immediately"
        );
        assert!(
            host.revoked_count.load(Ordering::SeqCst) >= 1_usize,
            "begin_turn must revoke inflight MCP session immediately"
        );
        tokio::time::sleep(Duration::from_millis(50_u64)).await;
        assert_eq!(backend.prewarm_calls.load(Ordering::SeqCst), 1_usize);
        assert!(!pool.has_ready_session().await);
        {
            let _ended = turn_guard;
        }

        wait_for_ready_session(&pool).await;
        assert!(
            pool.has_ready_session().await,
            "auto refill should repopulate ready slot after turn guard drop"
        );
        assert_eq!(backend.prewarm_calls.load(Ordering::SeqCst), 2_usize);

        let reuse_turn_guard = pool.begin_turn();
        assert!(
            pool.has_ready_session().await,
            "begin_turn must preserve already ready warm session"
        );
        {
            let _ended = reuse_turn_guard;
        }

        pool.shutdown_pool().await;
    });
}

#[test]
fn active_chat_turn_blocks_direct_prewarm_and_store_ready() {
    block_on_test(async {
        let base_dir = TempMcpDir::new("turn-blocks-prewarm");
        let clock = Arc::new(SteppedClock::new(at(1_700_000_000_i64)));
        let prefs = Arc::new(MutablePreferences::new(AiPreferences::initial()));
        let (backend, host, pool) =
            build_tracking_pool(base_dir.path(), &clock, &prefs, WarmRefillMode::Manual);

        let direct_turn = pool.begin_turn();
        let direct_outcome = PrewarmChat::new(&pool, clock.as_ref())
            .execute(WarmChatRequest::new(
                AiRunId::try_new("pw-direct-blocked").expect("id"),
                default_chat_config(),
            ))
            .await;
        let PrewarmChatOutcome::Rejected(WarmChatRejection::ProviderError(
            InformationError::Unavailable(_),
        )) = direct_outcome
        else {
            panic!("direct prewarm during active turn must be rejected: {direct_outcome:?}");
        };
        assert_eq!(backend.prewarm_calls.load(Ordering::SeqCst), 0_usize);
        assert_eq!(host.opened_count.load(Ordering::SeqCst), 0_usize);
        assert!(!pool.has_ready_session().await);
        {
            let _ended = direct_turn;
        }

        let probe = pool
            .prewarm(WarmChatRequest::new(
                AiRunId::try_new("pw-staged-before-turn").expect("id"),
                default_chat_config(),
            ))
            .await
            .expect("prewarm staged");
        let readiness = WarmChatReadiness::try_verify(&probe).expect("verified");
        let session = WarmChatSession::new(
            probe.id().clone(),
            readiness,
            probe.model_config(),
            clock.now(),
        );
        let store_turn = pool.begin_turn();
        assert!(
            pool.store_ready(session).await.is_err(),
            "store_ready must reject while chat turn is active"
        );
        assert_eq!(backend.shutdown_count.load(Ordering::SeqCst), 1_usize);
        assert!(host.revoked_count.load(Ordering::SeqCst) >= 1_usize);
        assert!(!pool.has_ready_session().await);
        {
            let _ended = store_turn;
        }

        pool.shutdown_pool().await;
    });
}

#[test]
fn active_chat_turn_blocks_stage_ready_handle_after_prewarm_returns() {
    block_on_test(async {
        let base_dir = TempMcpDir::new("turn-blocks-stage");
        let clock = Arc::new(SteppedClock::new(at(1_700_000_000_i64)));
        let prefs = Arc::new(MutablePreferences::new(AiPreferences::initial()));
        let (backend, _host, pool) =
            build_tracking_pool(base_dir.path(), &clock, &prefs, WarmRefillMode::Manual);
        *backend.prewarm_mode.write().expect("mode") = PrewarmScript::ReadyAfterGate;

        let pool_for_stage = pool.clone();
        let stage_task = tokio::spawn(async move {
            pool_for_stage
                .prewarm(WarmChatRequest::new(
                    AiRunId::try_new("pw-stage-race").expect("id"),
                    default_chat_config(),
                ))
                .await
        });
        tokio::time::timeout(
            Duration::from_secs(2_u64),
            backend.prewarm_entered.notified(),
        )
        .await
        .expect("stage race entered");
        let stage_turn = pool.begin_turn();
        backend.prewarm_release.notify_one();
        let stage_res = tokio::time::timeout(Duration::from_secs(2_u64), stage_task)
            .await
            .expect("stage task joined")
            .expect("stage join ok");
        let Err(InformationError::Unavailable(_)) = stage_res else {
            panic!("stage_ready_handle must reject when chat turn became active: {stage_res:?}");
        };
        assert_eq!(backend.shutdown_count.load(Ordering::SeqCst), 1_usize);
        assert!(!pool.has_ready_session().await);
        {
            let _ended = stage_turn;
        }

        pool.shutdown_pool().await;
    });
}

#[test]
fn begin_turn_during_resolve_settings_blocks_prewarm_spawn() {
    block_on_test(async {
        let base_dir = TempMcpDir::new("turn-resolve-race");
        let clock = Arc::new(SteppedClock::new(at(1_700_000_000_i64)));
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let prefs = Arc::new(GatedPreferences {
            prefs: AiPreferences::initial(),
            entered: Arc::clone(&entered),
            release: Arc::clone(&release),
        });
        let (backend, host, pool) =
            build_tracking_pool(base_dir.path(), &clock, &prefs, WarmRefillMode::Manual);

        let pool_for_prewarm = pool.clone();
        let prewarm_task = tokio::spawn(async move {
            pool_for_prewarm
                .prewarm(WarmChatRequest::new(
                    AiRunId::try_new("pw-resolve-race").expect("id"),
                    default_chat_config(),
                ))
                .await
        });
        tokio::time::timeout(Duration::from_secs(2_u64), entered.notified())
            .await
            .expect("resolve_settings entered");

        let turn_guard = pool.begin_turn();
        release.notify_one();
        let result = tokio::time::timeout(Duration::from_secs(2_u64), prewarm_task)
            .await
            .expect("prewarm task joined")
            .expect("prewarm join ok");
        let Err(InformationError::Unavailable(_)) = result else {
            panic!("prewarm must abort after resolve_settings when chat turn started: {result:?}");
        };
        assert_eq!(
            backend.prewarm_calls.load(Ordering::SeqCst),
            0_usize,
            "no prewarm CLI spawn after turn starts during resolve_settings"
        );
        assert_eq!(
            host.opened_count.load(Ordering::SeqCst),
            0_usize,
            "no MCP session opened after turn starts during resolve_settings"
        );
        assert!(!pool.has_ready_session().await);
        {
            let _ended = turn_guard;
        }

        pool.shutdown_pool().await;
    });
}
