use super::{
    AttachableAi, McpAttachedAi, McpRunLink, McpServerHost, McpServerHostParts, RunMcpHost,
};
use application::{
    AiEvent, AiEventStream, AiProvider, AiRunId, AiUsage, AnalysisPrompt, ChatHistory,
    CollectionQuery, ExecutablePath, InformationError, IsolationCheck, ModelSelection,
    PeerProcessInfo, ProcessId, ReasoningEffort, ResetTime, RunInput, RunKind, RunPurpose, RunSpec,
};
use domain::UntrustedText;
use mcp_server::{McpServerConfig, PeerInspectorMode, ToolLedgerMode, ToolRegistry};
use serde_json::Value;
use std::future::{Future, ready};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;
use testkit_ports::chat_fakes::ScriptedAiEventStream;
use testkit_ports::system_fakes::{MemoryToolCallLedger, ScriptedPeerProcessInspector};

static COUNTER: AtomicU64 = AtomicU64::new(1_u64);
const BRIDGE: &str = "/Applications/Stock Copilot.app/Contents/MacOS/mcp-bridge";

struct TempBase(PathBuf);

impl TempBase {
    fn new() -> Self {
        let seq = COUNTER.fetch_add(1_u64, Ordering::Relaxed);
        Self(PathBuf::from("/private/tmp").join(format!("sc-fd-{}-{seq}", std::process::id())))
    }
}

impl Drop for TempBase {
    fn drop(&mut self) {
        match std::fs::remove_dir_all(&self.0) {
            Ok(()) | Err(_) => {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Call {
    Run(RunKind),
    Resume(RunKind),
    RunWithMcp,
    ResumeWithMcp,
    VerifyWithMcp,
    Verify(RunKind),
    Interrupt,
    Usage,
}

struct RecordingAi {
    calls: mpsc::Sender<Call>,
    links: mpsc::Sender<McpRunLink>,
}

impl RecordingAi {
    fn record(&self, call: Call) {
        let _sent = self.calls.send(call);
    }

    fn keep(&self, call: Call, link: McpRunLink) {
        self.record(call);
        let _sent = self.links.send(link);
    }
}

fn stream() -> ScriptedAiEventStream {
    ScriptedAiEventStream::from_events(vec![
        AiEvent::IsolationChecked(IsolationCheck::Passed),
        AiEvent::TextDelta(UntrustedText::try_new("ok").expect("text")),
    ])
}

impl AiProvider for RecordingAi {
    type Stream = ScriptedAiEventStream;

    fn run(
        &self,
        spec: RunSpec,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        self.record(Call::Run(spec.kind()));
        ready(Ok(stream()))
    }

    fn resume(
        &self,
        spec: RunSpec,
        _history: ChatHistory,
        _message: UntrustedText,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        self.record(Call::Resume(spec.kind()));
        ready(Ok(stream()))
    }

    fn usage(&self) -> impl Future<Output = Result<AiUsage, InformationError>> + Send {
        self.record(Call::Usage);
        ready(Ok(AiUsage::Unknown))
    }

    fn interrupt(
        &self,
        _run: &AiRunId,
    ) -> impl Future<Output = Result<(), InformationError>> + Send {
        self.record(Call::Interrupt);
        ready(Ok(()))
    }

    fn verify_isolation(
        &self,
        kind: RunKind,
    ) -> impl Future<Output = Result<IsolationCheck, InformationError>> + Send {
        self.record(Call::Verify(kind));
        ready(Ok(IsolationCheck::Passed))
    }
}

impl AttachableAi for RecordingAi {
    fn run_with_mcp(
        &self,
        _spec: RunSpec,
        link: McpRunLink,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        self.keep(Call::RunWithMcp, link);
        ready(Ok(stream()))
    }

    fn resume_with_mcp(
        &self,
        _spec: RunSpec,
        _history: ChatHistory,
        _message: UntrustedText,
        link: McpRunLink,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        self.keep(Call::ResumeWithMcp, link);
        ready(Ok(stream()))
    }

    fn verify_with_mcp(
        &self,
        link: McpRunLink,
    ) -> impl Future<Output = Result<IsolationCheck, InformationError>> + Send {
        let check = if link.socket_path.exists() {
            IsolationCheck::Passed
        } else {
            IsolationCheck::Rejected(application::IsolationFailure::McpServers)
        };
        self.keep(Call::VerifyWithMcp, link);
        ready(Ok(check))
    }
}

fn clock() -> Arc<testkit_ports::SteppedClock> {
    Arc::new(testkit_ports::SteppedClock::new(
        domain::Timestamp::from_parts(
            domain::UnixSeconds::new(1_790_000_000_i64),
            domain::Nanosecond::new(0_u32),
            domain::OffsetSeconds::new(0_i32),
        )
        .expect("시각"),
    ))
}

fn parent_pid() -> ProcessId {
    ProcessId::try_new(4242_u32).expect("pid")
}

fn host(
    base: &Path,
    inspector: PeerInspectorMode<ScriptedPeerProcessInspector>,
) -> McpServerHost<testkit_ports::SteppedClock, ScriptedPeerProcessInspector, MemoryToolCallLedger>
{
    McpServerHost::new(McpServerHostParts {
        clock: clock(),
        inspector,
        config: McpServerConfig::default_config().expect("설정"),
        registry: Arc::new(ToolRegistry::new()),
        ledger: ToolLedgerMode::Configured(Arc::new(MemoryToolCallLedger::recording())),
        base_dir: base.join("m"),
        bridge: bridge_at(BRIDGE),
    })
}

fn bridge_at(path: &str) -> super::BridgeLocation {
    let location = super::BridgeLocation::new();
    assert_eq!(location.set(PathBuf::from(path)), Ok(()));
    location
}

fn matching_inspector() -> PeerInspectorMode<ScriptedPeerProcessInspector> {
    PeerInspectorMode::Configured(Arc::new(ScriptedPeerProcessInspector::new([Ok(
        PeerProcessInfo::new(
            parent_pid(),
            ExecutablePath::try_new(BRIDGE).expect("브리지"),
        ),
    )])))
}

fn analysis(id: &str) -> RunSpec {
    RunSpec::new(
        AiRunId::try_new(id).expect("id"),
        RunInput::Analysis(AnalysisPrompt::try_new("보유 종목 확인").expect("prompt")),
        ModelSelection::Default,
        ReasoningEffort::Default,
        RunPurpose::Chat,
    )
}

fn collection(id: &str) -> RunSpec {
    RunSpec::new(
        AiRunId::try_new(id).expect("id"),
        RunInput::Collection(CollectionQuery::CodeTopics {
            instruments: Vec::new(),
            topics: Vec::new(),
        }),
        ModelSelection::Fast,
        ReasoningEffort::Low,
        RunPurpose::WebCollection,
    )
}

fn read_line(reader: &mut BufReader<UnixStream>) -> Option<Value> {
    let mut line = String::new();
    match reader.read_line(&mut line) {
        Ok(0_usize) | Err(_) => None,
        Ok(_) => serde_json::from_str(line.trim_end()).ok(),
    }
}

fn list_tools_over(socket: PathBuf, token: Vec<u8>) -> Option<Value> {
    std::thread::spawn(move || {
        let stream = UnixStream::connect(&socket).ok()?;
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .ok()?;
        let mut writer = stream.try_clone().ok()?;
        let mut reader = BufReader::new(stream);
        let mut payload = b"AUTH ".to_vec();
        payload.extend_from_slice(&token);
        payload.extend_from_slice(b"\n{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{},\"clientInfo\":{\"name\":\"t\",\"version\":\"0\"}}}\n");
        writer.write_all(&payload).ok()?;
        let _init = read_line(&mut reader)?;
        writer
            .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\",\"params\":{}}\n")
            .ok()?;
        read_line(&mut reader)
    })
    .join()
    .ok()
    .flatten()
}

fn wrapper(
    base: &Path,
    inspector: PeerInspectorMode<ScriptedPeerProcessInspector>,
) -> (
    McpAttachedAi<
        RecordingAi,
        McpServerHost<
            testkit_ports::SteppedClock,
            ScriptedPeerProcessInspector,
            MemoryToolCallLedger,
        >,
    >,
    Recorded,
) {
    let (calls, call_rx) = mpsc::channel();
    let (links, link_rx) = mpsc::channel();
    (
        McpAttachedAi::new(
            Arc::new(RecordingAi { calls, links }),
            Arc::new(host(base, inspector)),
        ),
        Recorded {
            calls: call_rx,
            links: link_rx,
        },
    )
}

struct Recorded {
    calls: mpsc::Receiver<Call>,
    links: mpsc::Receiver<McpRunLink>,
}

impl Recorded {
    fn next_call(&self) -> Option<Call> {
        self.calls.try_recv().ok()
    }

    fn take_link(&self, expected: Call) -> McpRunLink {
        assert_eq!(self.next_call(), Some(expected));
        self.links.try_recv().expect("첨부")
    }
}

async fn drain<S: AiEventStream>(stream: &mut S) -> usize {
    let mut count = 0_usize;
    while let Ok(Some(_event)) = stream.next().await {
        count = count.saturating_add(1);
    }
    count
}

#[test]
fn analysis_run_serves_its_own_mcp_server_and_closes_it_when_the_stream_ends() {
    tauri::async_runtime::block_on(async {
        let base = TempBase::new();
        let (ai, calls) = wrapper(&base.0, matching_inspector());
        let mut stream = ai.run(analysis("chat-run-1")).await.expect("실행");
        let link = calls.take_link(Call::RunWithMcp);
        assert!(link.socket_path.starts_with(base.0.join("m")));
        assert!(link.socket_path.exists(), "실행 중에는 소켓이 있다");
        link.binder.bind(Some(parent_pid()));
        let tools = list_tools_over(
            link.socket_path.clone(),
            link.token.as_exposed_secret().to_vec(),
        )
        .expect("tools/list 응답");
        assert_eq!(
            tools.pointer("/result/tools"),
            Some(&Value::Array(Vec::new()))
        );
        assert_eq!(drain(&mut stream).await, 2_usize);
        assert!(!link.socket_path.exists(), "스트림이 끝나면 소켓을 지운다");
        assert!(
            list_tools_over(
                link.socket_path.clone(),
                link.token.as_exposed_secret().to_vec()
            )
            .is_none(),
            "끝난 실행의 토큰으로는 연결할 수 없다"
        );
    });
}

#[test]
fn each_analysis_run_gets_a_distinct_socket_and_token() {
    tauri::async_runtime::block_on(async {
        let base = TempBase::new();
        let (ai, calls) = wrapper(&base.0, matching_inspector());
        let _first = ai.run(analysis("chat-run-a")).await.expect("첫 실행");
        let _second = ai
            .resume(
                analysis("chat-run-b"),
                ChatHistory::new(Vec::new()),
                UntrustedText::try_new("다음").expect("text"),
            )
            .await
            .expect("둘째 실행");
        let first = calls.take_link(Call::RunWithMcp);
        let second = calls.take_link(Call::ResumeWithMcp);
        assert_ne!(first.socket_path, second.socket_path);
        assert_ne!(
            first.token.as_exposed_secret(),
            second.token.as_exposed_secret()
        );
    });
}

async fn tools_reachable(
    inspector: PeerInspectorMode<ScriptedPeerProcessInspector>,
    bound: Option<ProcessId>,
) -> bool {
    let base = TempBase::new();
    let (ai, calls) = wrapper(&base.0, inspector);
    let _stream = ai.run(analysis("chat-run-peer")).await.expect("실행");
    let link = calls.take_link(Call::RunWithMcp);
    if bound.is_some() {
        link.binder.bind(bound);
    }
    list_tools_over(
        link.socket_path.clone(),
        link.token.as_exposed_secret().to_vec(),
    )
    .is_some()
}

#[test]
fn unbound_or_mismatched_peer_cannot_reach_the_run_server() {
    tauri::async_runtime::block_on(async {
        assert!(tools_reachable(matching_inspector(), Some(parent_pid())).await);
        assert!(
            !tools_reachable(matching_inspector(), None).await,
            "CLI PID를 묶기 전에는 거부"
        );
        assert!(
            !tools_reachable(
                matching_inspector(),
                Some(ProcessId::try_new(7_u32).expect("pid"))
            )
            .await,
            "다른 부모 PID는 거부"
        );
        assert!(
            !tools_reachable(PeerInspectorMode::Unconfigured, Some(parent_pid())).await,
            "상대 확인 수단이 없으면 거부"
        );
    });
}

#[test]
fn collection_runs_never_open_an_mcp_server() {
    tauri::async_runtime::block_on(async {
        let base = TempBase::new();
        let (ai, calls) = wrapper(&base.0, matching_inspector());
        let mut stream = ai.run(collection("collect-1")).await.expect("수집");
        let _resumed = ai
            .resume(
                collection("collect-2"),
                ChatHistory::new(Vec::new()),
                UntrustedText::try_new("x").expect("text"),
            )
            .await
            .expect("수집 재개");
        assert_eq!(drain(&mut stream).await, 2_usize);
        assert_eq!(calls.next_call(), Some(Call::Run(RunKind::Collection)));
        assert_eq!(calls.next_call(), Some(Call::Resume(RunKind::Collection)));
        assert!(
            !base.0.join("m").exists(),
            "수집 실행은 소켓 폴더도 만들지 않는다"
        );
    });
}

#[test]
fn isolation_probe_for_analysis_uses_a_live_run_server_and_delegates_the_rest() {
    tauri::async_runtime::block_on(async {
        let base = TempBase::new();
        let (ai, calls) = wrapper(&base.0, matching_inspector());
        assert_eq!(
            ai.verify_isolation(RunKind::Analysis).await,
            Ok(IsolationCheck::Passed)
        );
        assert_eq!(calls.next_call(), Some(Call::VerifyWithMcp));
        assert_eq!(
            ai.verify_isolation(RunKind::Collection).await,
            Ok(IsolationCheck::Passed)
        );
        assert_eq!(calls.next_call(), Some(Call::Verify(RunKind::Collection)));
        assert_eq!(ai.usage().await, Ok(AiUsage::Unknown));
        assert_eq!(calls.next_call(), Some(Call::Usage));
        assert_eq!(
            ai.interrupt(&AiRunId::try_new("chat-run-1").expect("id"))
                .await,
            Ok(())
        );
        assert_eq!(calls.next_call(), Some(Call::Interrupt));
    });
}

#[test]
fn analysis_run_fails_closed_without_calling_the_cli_when_the_server_cannot_start() {
    tauri::async_runtime::block_on(async {
        let base = TempBase::new();
        let long = base.0.join("x".repeat(120_usize));
        let (sender, calls) = mpsc::channel();
        let (links, _link_rx) = mpsc::channel();
        let ai = McpAttachedAi::new(
            Arc::new(RecordingAi {
                calls: sender,
                links,
            }),
            Arc::new(host(&long, matching_inspector())),
        );
        assert_eq!(
            ai.run(analysis("chat-run-long")).await.err(),
            Some(InformationError::Unavailable(ResetTime::NotProvided))
        );
        assert!(calls.try_recv().is_err(), "CLI를 띄우지 않는다");
    });
}

#[test]
fn host_reports_the_registry_it_serves() {
    let base = TempBase::new();
    let served = host(&base.0, matching_inspector());
    assert!(served.registry().is_empty());
    let opened = served.open(&AiRunId::try_new("outside-runtime").expect("id"));
    assert_eq!(
        opened.err(),
        Some(InformationError::Unavailable(ResetTime::NotProvided)),
        "런타임 밖에서는 서버를 띄우지 않는다"
    );
}

#[test]
fn missing_cli_makes_every_ai_call_unavailable_without_touching_the_runner() {
    tauri::async_runtime::block_on(async {
        let ai = super::AiAvailability::<RecordingAi>::Missing;
        let unavailable = Some(InformationError::Unavailable(ResetTime::NotProvided));
        assert_eq!(ai.run(analysis("chat-missing")).await.err(), unavailable);
        assert_eq!(
            ai.resume(
                collection("collect-missing"),
                ChatHistory::new(Vec::new()),
                UntrustedText::try_new("x").expect("text"),
            )
            .await
            .err(),
            unavailable
        );
        assert_eq!(ai.usage().await.err(), unavailable);
        assert_eq!(
            ai.verify_isolation(RunKind::Analysis).await.err(),
            unavailable
        );
        let (calls, call_rx) = mpsc::channel();
        let (links, _link_rx) = mpsc::channel();
        let ready = super::AiAvailability::Ready(RecordingAi { calls, links });
        let _stream = ready.run(collection("collect-ready")).await.expect("수집");
        assert_eq!(
            call_rx.try_recv().ok(),
            Some(Call::Run(RunKind::Collection))
        );
    });
}

#[test]
fn analysis_runs_stay_closed_until_the_bridge_location_is_known() {
    tauri::async_runtime::block_on(async {
        let base = TempBase::new();
        let (calls, call_rx) = mpsc::channel();
        let (links, _link_rx) = mpsc::channel();
        let location = super::BridgeLocation::new();
        let ai = McpAttachedAi::new(
            Arc::new(RecordingAi { calls, links }),
            Arc::new(McpServerHost::new(McpServerHostParts {
                clock: clock(),
                inspector: matching_inspector(),
                config: McpServerConfig::default_config().expect("설정"),
                registry: Arc::new(ToolRegistry::new()),
                ledger: ToolLedgerMode::Configured(Arc::new(MemoryToolCallLedger::recording())),
                base_dir: base.0.join("m"),
                bridge: location.clone(),
            })),
        );
        assert_eq!(
            ai.run(analysis("chat-no-bridge")).await.err(),
            Some(InformationError::Unavailable(ResetTime::NotProvided))
        );
        assert!(call_rx.try_recv().is_err(), "CLI를 띄우지 않는다");
        assert!(!base.0.join("m").exists());
        assert_eq!(location.set(PathBuf::from(BRIDGE)), Ok(()));
        assert_eq!(
            location.set(PathBuf::from("/tmp/other")),
            Err(PathBuf::from("/tmp/other")),
            "한 번 정한 위치는 바꾸지 않는다"
        );
        let _stream = ai.run(analysis("chat-bridge")).await.expect("실행");
        assert_eq!(call_rx.try_recv().ok(), Some(Call::RunWithMcp));
    });
}

#[test]
fn analysis_run_registers_thesis_metadata_only_while_it_runs() {
    tauri::async_runtime::block_on(async {
        let base = TempBase::new();
        let (calls, _call_rx) = mpsc::channel();
        let (links, _link_rx) = mpsc::channel();
        let book = super::RunMetadataBook::new();
        let ai = McpAttachedAi::new(
            Arc::new(RecordingAi { calls, links }),
            Arc::new(host(&base.0, matching_inspector())),
        )
        .with_runs(book.clone());
        let run = AiRunId::try_new("chat-meta").expect("id");
        let mut stream = ai.run(analysis("chat-meta")).await.expect("실행");
        let metadata = book.thesis_metadata(&run).expect("등록");
        assert_eq!(metadata.model.as_untrusted_str(), "default");
        assert_eq!(metadata.prompt_version.as_untrusted_str(), "Chat");
        assert_eq!(drain(&mut stream).await, 2_usize);
        assert_eq!(book.thesis_metadata(&run), None, "실행이 끝나면 지운다");
        let _collect = ai.run(collection("collect-meta")).await.expect("수집");
        assert_eq!(
            book.thesis_metadata(&AiRunId::try_new("collect-meta").expect("id")),
            None,
            "수집 실행은 등록하지 않는다"
        );
    });
}

struct FixedHasher;

impl application::PromptHasher for FixedHasher {
    fn digest(
        &self,
        source: &application::PromptSource,
    ) -> Result<application::PromptDigest, application::PromptLocationError> {
        let mark = if source.as_str() == "보유 종목 확인" {
            "ab"
        } else {
            "cd"
        };
        application::PromptDigest::try_new(&mark.repeat(32))
    }
}

#[test]
fn thesis_metadata_records_the_digest_of_the_prompt_actually_sent() {
    tauri::async_runtime::block_on(async {
        let base = TempBase::new();
        let (calls, _call_rx) = mpsc::channel();
        let (links, _link_rx) = mpsc::channel();
        let book = super::RunMetadataBook::new().with_hasher(Arc::new(FixedHasher));
        let ai = McpAttachedAi::new(
            Arc::new(RecordingAi { calls, links }),
            Arc::new(host(&base.0, matching_inspector())),
        )
        .with_runs(book.clone());
        let _stream = ai.run(analysis("chat-digest")).await.expect("실행");
        let metadata = book
            .thesis_metadata(&AiRunId::try_new("chat-digest").expect("id"))
            .expect("등록");
        assert_eq!(
            metadata.prompt_version.as_untrusted_str(),
            "Chat@sha256:abababababababab"
        );
    });
}

struct MeteredAi;

struct MeteredStream(std::collections::VecDeque<AiEvent>);

impl AiEventStream for MeteredStream {
    fn next(&mut self) -> impl Future<Output = Result<Option<AiEvent>, InformationError>> + Send {
        ready(Ok(self.0.pop_front()))
    }
}

impl AiProvider for MeteredAi {
    type Stream = MeteredStream;
    fn run(
        &self,
        _spec: RunSpec,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        ready(Ok(MeteredStream(std::collections::VecDeque::from([
            AiEvent::IsolationChecked(IsolationCheck::Passed),
            AiEvent::TokenUsage(application::TokenUsage::new(
                application::TokenCount::new(120),
                application::TokenCount::new(45),
                application::TokenCount::new(10),
                application::TokenCount::new(5),
            )),
        ]))))
    }
    fn resume(
        &self,
        _spec: RunSpec,
        _history: ChatHistory,
        _message: UntrustedText,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        ready(Ok(MeteredStream(std::collections::VecDeque::new())))
    }
    fn usage(&self) -> impl Future<Output = Result<AiUsage, InformationError>> + Send {
        ready(Ok(AiUsage::Unknown))
    }
    fn interrupt(
        &self,
        _run: &AiRunId,
    ) -> impl Future<Output = Result<(), InformationError>> + Send {
        ready(Ok(()))
    }
    fn verify_isolation(
        &self,
        _kind: RunKind,
    ) -> impl Future<Output = Result<IsolationCheck, InformationError>> + Send {
        ready(Ok(IsolationCheck::Rejected(
            application::IsolationFailure::LoginRequired,
        )))
    }
}

impl AttachableAi for MeteredAi {
    fn run_with_mcp(
        &self,
        spec: RunSpec,
        _link: McpRunLink,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        self.run(spec)
    }
    fn resume_with_mcp(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
        _link: McpRunLink,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        self.resume(spec, history, message)
    }
    fn verify_with_mcp(
        &self,
        _link: McpRunLink,
    ) -> impl Future<Output = Result<IsolationCheck, InformationError>> + Send {
        self.verify_isolation(RunKind::Analysis)
    }
}

#[derive(Default)]
struct CapturingObserver {
    isolations: std::sync::RwLock<Vec<(application::AiProviderKind, IsolationCheck)>>,
    finished: std::sync::RwLock<Vec<application::AiJobFinishRecord>>,
}

impl super::AiRunObserver for CapturingObserver {
    fn on_isolation(&self, provider: application::AiProviderKind, check: IsolationCheck) {
        self.isolations
            .write()
            .expect("lock")
            .push((provider, check));
    }
    fn on_finished(&self, record: application::AiJobFinishRecord) {
        self.finished.write().expect("lock").push(record);
    }
}

fn timestamp(seconds: i64) -> domain::Timestamp {
    domain::Timestamp::from_parts(
        domain::UnixSeconds::new(seconds),
        domain::Nanosecond::new(0),
        domain::OffsetSeconds::new(0),
    )
    .expect("time")
}

#[test]
fn attached_ai_observer_records_isolation_and_finished_token_usage() {
    tauri::async_runtime::block_on(async {
        let base = TempBase::new();
        let clock = Arc::new(testkit_ports::SteppedClock::new(timestamp(1_795_566_600)));
        let observer = Arc::new(CapturingObserver::default());
        let ai = McpAttachedAi::new(
            Arc::new(MeteredAi),
            Arc::new(host(&base.0, matching_inspector())),
        )
        .with_observer(
            Arc::<testkit_ports::SteppedClock>::clone(&clock),
            Arc::<CapturingObserver>::clone(&observer),
        );
        let mut stream = ai.run(analysis("chat-metered")).await.expect("run");
        assert_eq!(
            stream.next().await,
            Ok(Some(AiEvent::IsolationChecked(IsolationCheck::Passed)))
        );
        let usage_event = stream.next().await.expect("token event").expect("some");
        assert_eq!(
            usage_event,
            AiEvent::TokenUsage(application::TokenUsage::new(
                application::TokenCount::new(120),
                application::TokenCount::new(45),
                application::TokenCount::new(10),
                application::TokenCount::new(5),
            ))
        );
        clock.advance_to(timestamp(1_795_566_618)).expect("advance");
        assert_eq!(stream.next().await, Ok(None));
        assert_eq!(
            ai.verify_isolation(RunKind::Analysis).await,
            Ok(IsolationCheck::Rejected(
                application::IsolationFailure::LoginRequired
            ))
        );
        assert_eq!(
            *observer.isolations.read().expect("lock"),
            vec![
                (application::AiProviderKind::Claude, IsolationCheck::Passed),
                (
                    application::AiProviderKind::Claude,
                    IsolationCheck::Rejected(application::IsolationFailure::LoginRequired),
                ),
            ]
        );
        let finished = observer.finished.read().expect("lock").clone();
        assert_eq!(finished.len(), 1);
        assert_eq!(finished[0].purpose(), RunPurpose::Chat);
        assert_eq!(finished[0].outcome(), application::AiJobOutcome::Completed);
        assert_eq!(*finished[0].tokens().input().as_u64(), 120);
        assert_eq!(*finished[0].tokens().output().as_u64(), 45);
        assert_eq!(*finished[0].timing().span().as_parts().0.as_u64(), 18);
    });
}

struct ScriptedProvider {
    stream_check: IsolationCheck,
    verify_check: IsolationCheck,
}

impl AiProvider for ScriptedProvider {
    type Stream = MeteredStream;
    fn run(
        &self,
        _spec: RunSpec,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        ready(Ok(MeteredStream(std::collections::VecDeque::from([
            AiEvent::IsolationChecked(self.stream_check),
        ]))))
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
        ready(Ok(AiUsage::Unknown))
    }
    fn interrupt(
        &self,
        _run: &AiRunId,
    ) -> impl Future<Output = Result<(), InformationError>> + Send {
        ready(Ok(()))
    }
    fn verify_isolation(
        &self,
        _kind: RunKind,
    ) -> impl Future<Output = Result<IsolationCheck, InformationError>> + Send {
        ready(Ok(self.verify_check))
    }
}

impl application::CliVersionSource for ScriptedProvider {
    fn observed_version(&self) -> impl Future<Output = Option<application::CliVersion>> + Send {
        ready(None)
    }
}

impl AttachableAi for ScriptedProvider {
    fn run_with_mcp(
        &self,
        spec: RunSpec,
        _link: McpRunLink,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        self.run(spec)
    }
    fn resume_with_mcp(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
        _link: McpRunLink,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        self.resume(spec, history, message)
    }
    fn verify_with_mcp(
        &self,
        _link: McpRunLink,
    ) -> impl Future<Output = Result<IsolationCheck, InformationError>> + Send {
        self.verify_isolation(RunKind::Analysis)
    }
}

struct FixedPreferences(application::AiPreferences);

impl application::AiPreferencesRepository for FixedPreferences {
    fn load_ai_preferences(
        &self,
    ) -> impl Future<
        Output = Result<Option<application::AiPreferences>, application::SystemPortError>,
    > + Send {
        ready(Ok(Some(self.0.clone())))
    }
    fn store_ai_preferences(
        &self,
        _preferences: &application::AiPreferences,
    ) -> impl Future<Output = Result<application::WriteCompleted, application::SystemPortError>> + Send
    {
        ready(Ok(application::WriteCompleted))
    }
}

fn multi_provider_preferences() -> application::AiPreferences {
    let mut prefs = application::AiPreferences::initial();
    prefs.set_task(application::AiTaskPreference {
        task: application::AiTask::Estimate,
        model: application::AiModelChoice::GptSol,
        effort: application::AiEffortChoice::Low,
    });
    prefs.set_task(application::AiTaskPreference {
        task: application::AiTask::Collection,
        model: application::AiModelChoice::GeminiNeon,
        effort: application::AiEffortChoice::Low,
    });
    prefs
}

#[test]
fn attached_routed_ai_attributes_isolation_events_to_actual_provider() {
    tauri::async_runtime::block_on(async {
        let base = TempBase::new();
        let routed = super::RoutedAi::new(
            Arc::new(ScriptedProvider {
                stream_check: IsolationCheck::Rejected(
                    application::IsolationFailure::LoginRequired,
                ),
                verify_check: IsolationCheck::Passed,
            }),
            Arc::new(ScriptedProvider {
                stream_check: IsolationCheck::Passed,
                verify_check: IsolationCheck::Passed,
            }),
            Arc::new(ScriptedProvider {
                stream_check: IsolationCheck::Passed,
                verify_check: IsolationCheck::Rejected(application::IsolationFailure::McpServers),
            }),
            Arc::new(FixedPreferences(multi_provider_preferences())),
        );
        let observer = Arc::new(CapturingObserver::default());
        let ai = McpAttachedAi::new(
            Arc::new(routed),
            Arc::new(host(&base.0, matching_inspector())),
        )
        .with_observer(clock(), Arc::<CapturingObserver>::clone(&observer));

        let mut chat = ai.run(analysis("chat-claude")).await.expect("claude");
        assert_eq!(drain(&mut chat).await, 1_usize);
        let estimate_spec = RunSpec::new(
            AiRunId::try_new("est-codex").expect("id"),
            RunInput::Analysis(AnalysisPrompt::try_new("추정").expect("prompt")),
            ModelSelection::Default,
            ReasoningEffort::Default,
            RunPurpose::Estimate,
        );
        let mut estimate = ai.run(estimate_spec).await.expect("codex");
        assert_eq!(drain(&mut estimate).await, 1_usize);
        let _verify = ai
            .verify_isolation(RunKind::Collection)
            .await
            .expect("verify");

        assert_eq!(
            *observer.isolations.read().expect("lock"),
            vec![
                (
                    application::AiProviderKind::Claude,
                    IsolationCheck::Rejected(application::IsolationFailure::LoginRequired),
                ),
                (application::AiProviderKind::Codex, IsolationCheck::Passed),
                (application::AiProviderKind::Claude, IsolationCheck::Passed),
                (
                    application::AiProviderKind::Antigravity,
                    IsolationCheck::Rejected(application::IsolationFailure::McpServers),
                ),
            ]
        );
    });
}

struct ObservedStream(Vec<application::SearchObservation>);

impl AiEventStream for ObservedStream {
    fn next(&mut self) -> impl Future<Output = Result<Option<AiEvent>, InformationError>> + Send {
        ready(Ok(None))
    }

    fn search_observations(&self) -> &[application::SearchObservation] {
        &self.0
    }
}

struct ObservedProvider(Vec<application::SearchObservation>);

impl AiProvider for ObservedProvider {
    type Stream = ObservedStream;

    fn run(
        &self,
        _spec: RunSpec,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        ready(Ok(ObservedStream(self.0.clone())))
    }

    fn resume(
        &self,
        _spec: RunSpec,
        _history: ChatHistory,
        _message: UntrustedText,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        ready(Ok(ObservedStream(self.0.clone())))
    }

    fn usage(&self) -> impl Future<Output = Result<AiUsage, InformationError>> + Send {
        ready(Ok(AiUsage::Unknown))
    }

    fn interrupt(
        &self,
        _run: &AiRunId,
    ) -> impl Future<Output = Result<(), InformationError>> + Send {
        ready(Ok(()))
    }

    fn verify_isolation(
        &self,
        _kind: RunKind,
    ) -> impl Future<Output = Result<IsolationCheck, InformationError>> + Send {
        ready(Ok(IsolationCheck::Passed))
    }
}

impl AttachableAi for ObservedProvider {
    fn run_with_mcp(
        &self,
        _spec: RunSpec,
        _link: McpRunLink,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        ready(Ok(ObservedStream(self.0.clone())))
    }

    fn resume_with_mcp(
        &self,
        _spec: RunSpec,
        _history: ChatHistory,
        _message: UntrustedText,
        _link: McpRunLink,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        ready(Ok(ObservedStream(self.0.clone())))
    }

    fn verify_with_mcp(
        &self,
        _link: McpRunLink,
    ) -> impl Future<Output = Result<IsolationCheck, InformationError>> + Send {
        ready(Ok(IsolationCheck::Passed))
    }
}

impl super::CliVersionSource for ObservedProvider {
    fn observed_version(&self) -> impl Future<Output = Option<super::CliVersion>> + Send {
        ready(None)
    }
}

#[test]
fn product_ai_stack_delegates_search_observations_through_availability_attached_and_routed() {
    tauri::async_runtime::block_on(async {
        let base = TempBase::new();
        let obs = application::SearchObservation {
            query: UntrustedText::try_new("삼성전자 실적").expect("질의"),
            source_date: None,
            url: domain::NormalizedUrl::try_new("https://example.com/research").expect("주소"),
            title: UntrustedText::try_new("실적 자료").expect("제목"),
        };
        let claude = Arc::new(ObservedProvider(vec![obs.clone()]));
        let codex = Arc::new(ObservedProvider(Vec::new()));
        let anti = Arc::new(ObservedProvider(Vec::new()));
        let routed = super::RoutedAi::new(
            claude,
            codex,
            anti,
            Arc::new(FixedPreferences(application::AiPreferences::initial())),
        );
        let attached = McpAttachedAi::new(
            Arc::new(routed),
            Arc::new(host(&base.0, matching_inspector())),
        );
        let stack = super::AiAvailability::Ready(attached);
        let spec = RunSpec::new(
            AiRunId::try_new("obs-stack-1").expect("id"),
            RunInput::Collection(CollectionQuery::CodeTopics {
                instruments: vec![domain::Symbol::try_new("005930").expect("종목")],
                topics: vec![application::CollectionTopic::Earnings],
            }),
            ModelSelection::Fast,
            ReasoningEffort::Low,
            RunPurpose::WebCollection,
        );
        let mut stream = stack.run(spec).await.expect("실행");
        assert_eq!(stream.next().await.expect("종료"), None);
        assert_eq!(stream.search_observations(), std::slice::from_ref(&obs));
    });
}

struct GateAwareProvider {
    verify: Result<IsolationCheck, InformationError>,
    reply: &'static str,
}

impl GateAwareProvider {
    fn text_stream(&self) -> MeteredStream {
        MeteredStream(std::collections::VecDeque::from([
            AiEvent::IsolationChecked(IsolationCheck::Passed),
            AiEvent::TextDelta(UntrustedText::try_new(self.reply).expect("text")),
        ]))
    }
}

impl AiProvider for GateAwareProvider {
    type Stream = MeteredStream;

    fn run(
        &self,
        _spec: RunSpec,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        ready(Ok(self.text_stream()))
    }

    fn resume(
        &self,
        _spec: RunSpec,
        _history: ChatHistory,
        _message: UntrustedText,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        ready(Ok(self.text_stream()))
    }

    fn usage(&self) -> impl Future<Output = Result<AiUsage, InformationError>> + Send {
        ready(Ok(AiUsage::Unknown))
    }

    fn interrupt(
        &self,
        _run: &AiRunId,
    ) -> impl Future<Output = Result<(), InformationError>> + Send {
        ready(Ok(()))
    }

    fn verify_isolation(
        &self,
        _kind: RunKind,
    ) -> impl Future<Output = Result<IsolationCheck, InformationError>> + Send {
        ready(self.verify)
    }
}

impl super::CliVersionSource for GateAwareProvider {
    fn observed_version(&self) -> impl Future<Output = Option<super::CliVersion>> + Send {
        ready(super::CliVersion::try_new("1.5.25").ok())
    }
}

impl AttachableAi for GateAwareProvider {
    fn run_with_mcp(
        &self,
        _spec: RunSpec,
        _link: McpRunLink,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        ready(Ok(self.text_stream()))
    }

    fn resume_with_mcp(
        &self,
        _spec: RunSpec,
        _history: ChatHistory,
        _message: UntrustedText,
        _link: McpRunLink,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        ready(Ok(self.text_stream()))
    }

    fn verify_with_mcp(
        &self,
        _link: McpRunLink,
    ) -> impl Future<Output = Result<IsolationCheck, InformationError>> + Send {
        ready(self.verify)
    }
}

fn antigravity_briefing_preferences() -> application::AiPreferences {
    let mut prefs = application::AiPreferences::initial();
    for task in [
        application::AiTask::Briefing,
        application::AiTask::Collection,
        application::AiTask::Chat,
    ] {
        prefs.set_task(application::AiTaskPreference {
            task,
            model: application::AiModelChoice::GeminiNeon,
            effort: application::AiEffortChoice::Low,
        });
    }
    prefs
}

async fn collect_text<S: AiEventStream>(stream: &mut S) -> String {
    let mut output = String::new();
    while let Ok(Some(event)) = stream.next().await {
        if let AiEvent::TextDelta(chunk) = event {
            output.push_str(chunk.as_untrusted_str());
        }
    }
    output
}

fn gated_antigravity_router(
    verify: Result<IsolationCheck, InformationError>,
    reply: &'static str,
) -> super::RoutedAi<GateAwareProvider, GateAwareProvider, GateAwareProvider, FixedPreferences> {
    let healthy = |text| {
        Arc::new(GateAwareProvider {
            verify: Ok(IsolationCheck::Passed),
            reply: text,
        })
    };
    super::RoutedAi::new(
        healthy("claude-reply"),
        healthy("codex-reply"),
        Arc::new(GateAwareProvider { verify, reply }),
        Arc::new(FixedPreferences(antigravity_briefing_preferences())),
    )
}

async fn assert_antigravity_analysis_bypasses_gate(
    label: &str,
    verify: Result<IsolationCheck, InformationError>,
    expected_gate: super::WebModelCheck,
) {
    let base = TempBase::new();
    let reply = r#"{"instruments":[],"market":[]}"#;
    let routed = gated_antigravity_router(verify, reply);
    assert_eq!(routed.check_web_model().await, expected_gate, "{label}");
    let observer = Arc::new(CapturingObserver::default());
    let ai = McpAttachedAi::new(
        Arc::new(routed),
        Arc::new(host(&base.0, matching_inspector())),
    )
    .with_observer(clock(), Arc::<CapturingObserver>::clone(&observer));
    assert_eq!(
        ai.run(collection("briefing-collect-gated"))
            .await
            .map(|_stream| ()),
        Err(InformationError::Unavailable(ResetTime::NotProvided)),
        "{label}: collection stays gated"
    );
    let briefing_spec = RunSpec::new(
        AiRunId::try_new("briefing-morning-analysis").expect("id"),
        RunInput::Analysis(AnalysisPrompt::try_new("아침 브리핑").expect("prompt")),
        ModelSelection::Default,
        ReasoningEffort::Default,
        RunPurpose::MorningBriefing,
    )
    .with_reply_shape(application::ReplyShape::BriefingDigest);
    let mut briefing_stream = ai.run(briefing_spec).await.expect("morning briefing");
    assert_eq!(collect_text(&mut briefing_stream).await, reply, "{label}");
    let mut resumed = ai
        .resume(
            analysis("chat-resume-gated"),
            ChatHistory::new(Vec::new()),
            UntrustedText::try_new("이어서 질문").expect("text"),
        )
        .await
        .expect("resume");
    assert_eq!(collect_text(&mut resumed).await, reply, "{label}");
    let passed = (
        application::AiProviderKind::Antigravity,
        IsolationCheck::Passed,
    );
    assert_eq!(
        *observer.isolations.read().expect("lock"),
        vec![passed, passed],
        "{label}"
    );
    let finished = observer.finished.read().expect("lock").clone();
    assert_eq!(finished.len(), 2_usize, "{label}");
    assert_eq!(finished[0].purpose(), RunPurpose::MorningBriefing);
    assert_eq!(finished[0].outcome(), application::AiJobOutcome::Completed);
    assert_eq!(finished[1].purpose(), RunPurpose::Chat);
    assert_eq!(finished[1].outcome(), application::AiJobOutcome::Completed);
}

#[test]
fn attached_antigravity_morning_briefing_runs_even_when_web_model_gate_is_blocked_or_retrying() {
    tauri::async_runtime::block_on(async {
        assert_antigravity_analysis_bypasses_gate(
            "blocked",
            Ok(IsolationCheck::Rejected(
                application::IsolationFailure::PermissionMode,
            )),
            super::WebModelCheck::Blocked,
        )
        .await;
        assert_antigravity_analysis_bypasses_gate(
            "retrying",
            Err(InformationError::Unavailable(ResetTime::NotProvided)),
            super::WebModelCheck::Retrying(super::RetryWhen::Later),
        )
        .await;
    });
}
