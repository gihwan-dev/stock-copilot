use super::{
    AntigravityConfig, AntigravityEventStream, AntigravityHostEnvironment, AntigravityProvider,
};
use crate::ai_runtime::BridgeLocation;
use crate::ai_runtime::{AttachableAi, McpRunLink, ParentPidBinder};
use application::{
    AiEvent, AiEventStream, AiProvider, AiRunId, AnalysisPrompt, ChatHistory, CollectionQuery,
    CollectionTopic, InformationError, IsolationCheck, IsolationFailure, ModelName, ModelSelection,
    ReasoningEffort, ResetTime, ResponseMismatch, RunInput, RunKind, RunPurpose, RunSpec,
    SecretValue,
};
use application::{ProcessId, ToolStatus};
use domain::{Symbol, UntrustedText};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU32;
use std::sync::atomic::{AtomicU64, Ordering};
use testkit::fake_ai_cli::{
    EnvPresence, FakeAiMode, FakeAiScenario, PreparedFakeAiCli, ReplayScenario, ReplayTurn,
    TurnStop,
};

static COUNTER: AtomicU64 = AtomicU64::new(1_u64);

const COLLECTION_PROMPT: &str = "Search public web sources for symbols [005930] covering topics [CompanyNews]. Return structured JSON.";
const HOLDINGS_PROMPT: &str = "holdings 005930 qty 17";
const UNAVAILABLE: InformationError = InformationError::Unavailable(ResetTime::NotProvided);

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(label: &str) -> Self {
        let seq = COUNTER.fetch_add(1_u64, Ordering::Relaxed);
        let path =
            PathBuf::from("/tmp").join(format!("sc-agy-{}-{seq}-{label}", std::process::id()));
        fs::create_dir_all(&path).expect("create dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        match fs::remove_dir_all(&self.0) {
            Ok(()) | Err(_) => {}
        }
    }
}

fn run<F: Future>(future: F) -> F::Output {
    let mut pinned = std::pin::pin!(future);
    match pinned
        .as_mut()
        .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
    {
        std::task::Poll::Ready(value) => value,
        std::task::Poll::Pending => panic!("expected ready"),
    }
}

fn init_line(permission_mode: &str) -> String {
    json!({
        "event": "init",
        "conversation_id": "c-1",
        "init": {
            "cwd": "/work",
            "tools": ["search_web", "run_command", "call_mcp_tool"],
            "permission_mode": permission_mode,
        },
    })
    .to_string()
}

fn tool_line(tool: &str, state: &str) -> String {
    json!({
        "event": "step_update",
        "step_update": {
            "conversation_id": "c-1",
            "step_index": 2_i32,
            "state": state,
            "step_type": "tool",
            "tool_name": tool,
            "tool_info": {"name": tool, "parameters": {}},
        },
    })
    .to_string()
}

fn result_line(status: &str, response: &str) -> String {
    json!({
        "event": "result",
        "result": {
            "conversation_id": "c-1",
            "status": status,
            "response": response,
            "num_turns": 1_i32,
        },
    })
    .to_string()
}

fn scenario(permission_mode: &str, turn_lines: Vec<String>) -> FakeAiScenario {
    FakeAiScenario {
        mode: FakeAiMode::Replay(ReplayScenario {
            immediate_lines: vec![init_line(permission_mode)],
            turns: vec![ReplayTurn {
                stdout_lines: turn_lines,
                stderr_lines: Vec::new(),
                stop_after: TurnStop::Continue,
            }],
            final_stderr_lines: Vec::new(),
            trailing_without_newline: None,
            exit_code: 0_u8,
        }),
        capture_path: None,
    }
}

fn prepare(dir: &Path, permission_mode: &str, turn_lines: Vec<String>) -> PreparedFakeAiCli {
    PreparedFakeAiCli::prepare(dir, "fake-agy", &scenario(permission_mode, turn_lines))
        .expect("prepare")
}

fn provider(executable: &Path, root: &Path) -> AntigravityProvider {
    AntigravityProvider::new(AntigravityConfig::new(
        executable.to_path_buf(),
        root.join("work"),
        AntigravityHostEnvironment::new(
            String::from("/tmp/fake-home"),
            String::from("/usr/bin:/bin"),
            String::from("testuser"),
        ),
        SecretValue::new(b"fake-gemini-key".to_vec()),
        ModelName::try_new("gemini-4-neon").expect("model"),
    ))
}

fn collection_spec(id: &str) -> RunSpec {
    RunSpec::new(
        AiRunId::try_new(id).expect("id"),
        RunInput::Collection(CollectionQuery::CodeTopics {
            instruments: vec![Symbol::try_new("005930").expect("symbol")],
            topics: vec![CollectionTopic::CompanyNews],
        }),
        ModelSelection::Default,
        ReasoningEffort::Low,
        RunPurpose::WebCollection,
    )
}

fn analysis_spec() -> RunSpec {
    RunSpec::new(
        AiRunId::try_new("agy-analysis").expect("id"),
        RunInput::Analysis(AnalysisPrompt::try_new(HOLDINGS_PROMPT).expect("prompt")),
        ModelSelection::Default,
        ReasoningEffort::Medium,
        RunPurpose::Chat,
    )
}

fn link() -> McpRunLink {
    McpRunLink {
        socket_path: PathBuf::from("/tmp/sc-agy-unused.sock"),
        token: SecretValue::new(b"run-token".to_vec()),
        binder: ParentPidBinder::new(|_pid| {}),
    }
}

fn text(value: &str) -> UntrustedText {
    UntrustedText::try_new(value).expect("text")
}

fn drain(stream: &mut AntigravityEventStream) -> (Vec<AiEvent>, Option<InformationError>) {
    let mut events = Vec::new();
    loop {
        match run(stream.next()) {
            Ok(Some(event)) => events.push(event),
            Ok(None) => return (events, None),
            Err(error) => return (events, Some(error)),
        }
    }
}

fn work_entries(root: &Path) -> usize {
    fs::read_dir(root.join("work")).map_or(0_usize, Iterator::count)
}

fn assert_prompt_free_argv(argv: &[String]) {
    assert!(
        argv.iter()
            .all(|arg| !arg.contains("005930") && !arg.contains("Search public web")),
        "프롬프트가 명령 인자에 없다: {argv:?}"
    );
    for forbidden in ["-p", "--print", "--prompt", "--agent"] {
        assert!(argv.iter().all(|arg| arg != forbidden), "{forbidden}");
    }
    for flag in [
        "--input-format",
        "--output-format",
        "stream-json",
        "--disable-slash-commands",
        "--settings",
    ] {
        assert!(argv.iter().any(|arg| arg == flag), "{flag}");
    }
}

#[test]
fn collection_prompt_travels_on_stdin_and_never_in_argv() {
    let dir = TempDirGuard::new("stdin");
    let prepared = prepare(
        dir.path(),
        "request-review",
        vec![
            tool_line("search_web", "DONE"),
            result_line("SUCCESS", "수집 결과"),
        ],
    );
    let agy = provider(prepared.executable_path(), dir.path());
    let mut stream = run(agy.run(collection_spec("agy-collect"))).expect("run");
    assert_eq!(
        drain(&mut stream),
        (
            vec![
                AiEvent::IsolationChecked(IsolationCheck::Passed),
                AiEvent::TextDelta(text("수집 결과")),
            ],
            None
        )
    );
    let records = prepared.read_invocations().expect("invocations");
    let record = records.first().expect("one invocation");
    assert_prompt_free_argv(&record.argv);
    let sent: Vec<Value> = record
        .stdin_lines
        .iter()
        .map(|line| serde_json::from_str(line).expect("json"))
        .collect();
    assert_eq!(
        sent,
        vec![json!({"event": "user", "message": {"content": COLLECTION_PROMPT}})]
    );
    assert_eq!(record.env_observation.mcp_token, EnvPresence::Absent);
    assert_eq!(
        record.env_observation.anthropic_api_key,
        EnvPresence::Absent
    );
    assert_eq!(record.env_observation.openai_api_key, EnvPresence::Absent);
    assert_eq!(record.env_observation.user, EnvPresence::Present);
    assert_eq!(work_entries(dir.path()), 0_usize, "작업 폴더 삭제");
}

#[test]
fn collection_settings_deny_local_and_mcp_tools() {
    let dir = TempDirGuard::new("settings");
    let prepared = prepare(
        dir.path(),
        "request-review",
        vec![result_line("SUCCESS", "ok")],
    );
    let agy = provider(prepared.executable_path(), dir.path());
    let mut stream = run(agy.run(collection_spec("agy-settings"))).expect("run");
    assert_eq!(drain(&mut stream).1, None);
    let records = prepared.read_invocations().expect("invocations");
    let argv = &records.first().expect("one invocation").argv;
    let position = argv
        .iter()
        .position(|arg| arg == "--settings")
        .expect("settings flag");
    let settings: Value = serde_json::from_str(
        argv.iter()
            .skip(position)
            .nth(1_usize)
            .expect("settings value"),
    )
    .expect("settings json");
    assert_eq!(settings["toolPermission"], json!("request-review"));
    assert_eq!(settings["agentMode"], json!(""));
    assert_eq!(
        settings["permissions"]["deny"],
        json!([
            "command(*)",
            "write_file(*)",
            "read_file(*)",
            "mcp(*)",
            "execute_url(*)",
            "download_url(*)"
        ])
    );
    assert_eq!(settings["permissions"].get("allow"), None);
}

#[test]
fn unattached_analysis_and_attached_collection_are_refused_without_spawning() {
    let dir = TempDirGuard::new("analysis");
    let prepared = prepare(
        dir.path(),
        "request-review",
        vec![result_line("SUCCESS", "must not run")],
    );
    let agy = provider(prepared.executable_path(), dir.path());
    assert_eq!(
        run(agy.run(analysis_spec())).map(|_stream| ()),
        Err(UNAVAILABLE)
    );
    assert_eq!(
        run(agy.resume(analysis_spec(), ChatHistory::new(Vec::new()), text("hi")))
            .map(|_stream| ()),
        Err(UNAVAILABLE)
    );
    assert_eq!(
        run(agy.run_with_mcp(analysis_spec(), link())).map(|_stream| ()),
        Err(UNAVAILABLE),
        "브리지 경로가 없으면 분석 실행을 띄우지 않는다"
    );
    assert_eq!(
        run(agy.resume_with_mcp(
            analysis_spec(),
            ChatHistory::new(Vec::new()),
            text("hi"),
            link()
        ))
        .map(|_stream| ()),
        Err(UNAVAILABLE),
        "브리지 경로가 없으면 이어 하기를 띄우지 않는다"
    );
    assert_eq!(
        run(agy.run_with_mcp(collection_spec("agy-attached"), link())).map(|_stream| ()),
        Err(UNAVAILABLE)
    );
    assert_eq!(prepared.read_invocations().expect("none").len(), 0_usize);
    assert_eq!(work_entries(dir.path()), 0_usize);
}

#[test]
fn completed_forbidden_tool_rejects_run_and_withholds_text() {
    let dir = TempDirGuard::new("tool");
    let prepared = prepare(
        dir.path(),
        "request-review",
        vec![
            tool_line("run_command", "DONE"),
            result_line("SUCCESS", "leaked"),
        ],
    );
    let agy = provider(prepared.executable_path(), dir.path());
    let mut stream = run(agy.run(collection_spec("agy-tool"))).expect("run");
    assert_eq!(
        drain(&mut stream),
        (
            vec![AiEvent::IsolationChecked(IsolationCheck::Rejected(
                IsolationFailure::Tools
            ))],
            Some(UNAVAILABLE)
        )
    );
    assert_eq!(work_entries(dir.path()), 0_usize);
}

#[test]
fn subagent_step_rejects_run() {
    let dir = TempDirGuard::new("subagent");
    let subagent = json!({
        "event": "step_update",
        "step_update": {"state": "DONE", "step_type": "subagent", "subagent_info": {"subagents": []}},
    })
    .to_string();
    let prepared = prepare(
        dir.path(),
        "request-review",
        vec![subagent, result_line("SUCCESS", "leaked")],
    );
    let agy = provider(prepared.executable_path(), dir.path());
    let mut stream = run(agy.run(collection_spec("agy-subagent"))).expect("run");
    assert_eq!(
        drain(&mut stream),
        (
            vec![AiEvent::IsolationChecked(IsolationCheck::Rejected(
                IsolationFailure::Tools
            ))],
            Some(UNAVAILABLE)
        )
    );
}

#[test]
fn denied_tool_attempt_keeps_run_usable() {
    let dir = TempDirGuard::new("denied");
    let prepared = prepare(
        dir.path(),
        "request-review",
        vec![
            tool_line("run_command", "ACTIVE"),
            tool_line("run_command", "ERROR"),
            tool_line("search_web", "DONE"),
            result_line("SUCCESS", "웹 결과"),
        ],
    );
    let agy = provider(prepared.executable_path(), dir.path());
    let mut stream = run(agy.run(collection_spec("agy-denied"))).expect("run");
    assert_eq!(
        drain(&mut stream),
        (
            vec![
                AiEvent::IsolationChecked(IsolationCheck::Passed),
                AiEvent::TextDelta(text("웹 결과")),
            ],
            None
        )
    );
}

#[test]
fn permissive_permission_mode_rejects_before_any_text() {
    let dir = TempDirGuard::new("mode");
    let prepared = prepare(
        dir.path(),
        "always-proceed",
        vec![result_line("SUCCESS", "leaked")],
    );
    let agy = provider(prepared.executable_path(), dir.path());
    let mut stream = run(agy.run(collection_spec("agy-mode"))).expect("run");
    assert_eq!(
        drain(&mut stream),
        (
            vec![AiEvent::IsolationChecked(IsolationCheck::Rejected(
                IsolationFailure::PermissionMode
            ))],
            Some(UNAVAILABLE)
        )
    );
}

#[test]
fn failed_or_empty_result_is_not_an_answer() {
    for (label, lines, expected) in [
        (
            "error",
            vec![result_line("ERROR", "boom")],
            Some(UNAVAILABLE),
        ),
        (
            "empty",
            vec![result_line("SUCCESS", "  ")],
            Some(UNAVAILABLE),
        ),
        (
            "none",
            Vec::new(),
            Some(InformationError::InvalidResponse(
                ResponseMismatch::Validation,
            )),
        ),
    ] {
        let dir = TempDirGuard::new(label);
        let prepared = prepare(dir.path(), "request-review", lines);
        let agy = provider(prepared.executable_path(), dir.path());
        let mut stream = run(agy.run(collection_spec("agy-result"))).expect("run");
        assert_eq!(drain(&mut stream), (Vec::new(), expected), "{label}");
    }
}

#[test]
fn collection_probe_reads_init_without_sending_a_prompt() {
    let dir = TempDirGuard::new("probe");
    let prepared = prepare(
        dir.path(),
        "request-review",
        vec![result_line("SUCCESS", "must not run")],
    );
    let agy = provider(prepared.executable_path(), dir.path());
    assert_eq!(
        run(agy.verify_isolation(RunKind::Collection)),
        Ok(IsolationCheck::Passed)
    );
    let records = prepared.read_invocations().expect("invocations");
    assert_eq!(
        records.first().expect("one invocation").stdin_lines,
        Vec::<String>::new()
    );
    assert_eq!(work_entries(dir.path()), 0_usize);

    let loose_dir = TempDirGuard::new("probe-loose");
    let loose = prepare(loose_dir.path(), "always-proceed", Vec::new());
    assert_eq!(
        run(provider(loose.executable_path(), loose_dir.path())
            .verify_isolation(RunKind::Collection)),
        Ok(IsolationCheck::Rejected(IsolationFailure::PermissionMode))
    );
}

#[test]
fn missing_api_key_runs_with_logged_in_cli_without_setting_key_env() {
    let dir = TempDirGuard::new("nokey");
    let key_file = dir.path().join("key.txt");
    let output = lines_file(
        dir.path(),
        "ok.jsonl",
        &[
            init_line("request-review"),
            result_line("SUCCESS", "로그인 실행"),
        ],
    );
    let cli = script(
        dir.path(),
        "logged-in-agy",
        &format!(
            "/bin/echo \"${{GEMINI_API_KEY:-none}}\" > '{}'\n/bin/cat '{}'",
            key_file.display(),
            output.display()
        ),
    );
    let agy = AntigravityProvider::new(AntigravityConfig::new(
        cli,
        dir.path().join("work"),
        AntigravityHostEnvironment::new(
            String::from("/tmp/fake-home"),
            String::from("/usr/bin:/bin"),
            String::from("testuser"),
        ),
        SecretValue::new(b"  ".to_vec()),
        ModelName::try_new("gemini-4-neon").expect("model"),
    ));
    let mut stream = run(agy.run(collection_spec("agy-nokey"))).expect("run without key");
    assert_eq!(
        drain(&mut stream),
        (
            vec![
                AiEvent::IsolationChecked(IsolationCheck::Passed),
                AiEvent::TextDelta(text("로그인 실행")),
            ],
            None
        )
    );
    assert_eq!(
        fs::read_to_string(&key_file).expect("key").trim(),
        "none",
        "빈 API 키는 환경 변수에 넣지 않는다"
    );
    assert_eq!(
        run(agy.verify_isolation(RunKind::Collection)),
        Ok(IsolationCheck::Passed)
    );
}

fn slow_cli(dir: &Path) -> PathBuf {
    let answer = dir.join("slow-answer.jsonl");
    fs::write(
        &answer,
        format!(
            "{}\n{}\n",
            init_line("request-review"),
            result_line("SUCCESS", "끝까지 실행됨")
        ),
    )
    .expect("answer");
    let script = dir.join("slow-agy");
    fs::write(
        &script,
        format!("#!/bin/sh\n/bin/sleep 3\n/bin/cat '{}'\n", answer.display()),
    )
    .expect("script");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700_u32)).expect("mode");
    script
}

#[test]
fn uninterrupted_slow_run_finishes_with_its_answer() {
    let dir = TempDirGuard::new("slow");
    let agy = provider(&slow_cli(dir.path()), dir.path());
    let mut stream = run(agy.run(collection_spec("agy-slow"))).expect("run");
    let other = AiRunId::try_new("agy-other").expect("id");
    run(agy.interrupt(&other)).expect("interrupt other");
    assert_eq!(
        drain(&mut stream),
        (
            vec![
                AiEvent::IsolationChecked(IsolationCheck::Passed),
                AiEvent::TextDelta(text("끝까지 실행됨")),
            ],
            None
        )
    );
}

#[test]
fn interrupt_kills_the_running_process_before_it_answers() {
    let dir = TempDirGuard::new("interrupt");
    let agy = provider(&slow_cli(dir.path()), dir.path());
    let spec = collection_spec("agy-interrupt");
    let run_id = spec.id().clone();
    let mut stream = run(agy.run(spec)).expect("run");
    run(agy.interrupt(&run_id)).expect("interrupt");
    assert_eq!(drain(&mut stream), (Vec::new(), Some(UNAVAILABLE)));
    assert_eq!(work_entries(dir.path()), 0_usize, "작업 폴더 삭제");
    run(agy.interrupt(&run_id)).expect("interrupt after exit");
}

#[test]
fn shutdown_kills_every_running_group_and_refuses_to_start_another() {
    let dir = TempDirGuard::new("shutdown");
    let agy = std::sync::Arc::new(provider(&slow_cli(dir.path()), dir.path()));
    let mut stream = run(agy.run(collection_spec("agy-shutdown"))).expect("run");
    let (probed_tx, probed) = std::sync::mpsc::channel();
    let probing = std::sync::Arc::clone(&agy);
    let _probe = std::thread::spawn(move || {
        let _sent = probed_tx.send(run(probing.verify_isolation(RunKind::Collection)));
    });
    let (_keep, wait) = std::sync::mpsc::channel::<()>();
    match wait.recv_timeout(std::time::Duration::from_millis(500_u64)) {
        Ok(()) | Err(_) => {}
    }
    agy.shutdown();
    assert_eq!(
        probed.recv_timeout(std::time::Duration::from_secs(2_u64)),
        Ok(Err(UNAVAILABLE)),
        "돌던 점검은 CLI가 답하기 전에 끝난다"
    );
    assert_eq!(drain(&mut stream), (Vec::new(), Some(UNAVAILABLE)));
    assert_eq!(
        run(agy.run(collection_spec("agy-after-shutdown"))).map(|_stream| ()),
        Err(UNAVAILABLE)
    );
    assert_eq!(
        run(agy.verify_isolation(RunKind::Collection)),
        Err(UNAVAILABLE)
    );
    assert_eq!(
        run(application::CliVersionSource::observed_version(
            agy.as_ref()
        )),
        None
    );
    assert_eq!(work_entries(dir.path()), 0_usize, "작업 폴더 삭제");
}

fn paced_cli(dir: &Path) -> PathBuf {
    let answer = dir.join("paced-answer.jsonl");
    fs::write(
        &answer,
        format!(
            "{}\n{}\n",
            init_line("request-review"),
            result_line("SUCCESS", "먼저 끝남")
        ),
    )
    .expect("answer");
    let script = dir.join("paced-agy");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\ncase \"$*\" in\n*brief-model*) /bin/sleep 1 ;;\n*) /bin/sleep 4 ;;\nesac\n/bin/cat '{}'\n",
            answer.display()
        ),
    )
    .expect("script");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700_u32)).expect("mode");
    script
}

fn named_spec(id: &str, model: &str) -> RunSpec {
    RunSpec::new(
        AiRunId::try_new(id).expect("id"),
        RunInput::Collection(CollectionQuery::CodeTopics {
            instruments: vec![Symbol::try_new("005930").expect("symbol")],
            topics: vec![CollectionTopic::CompanyNews],
        }),
        ModelSelection::Named(ModelName::try_new(model).expect("model")),
        ReasoningEffort::Low,
        RunPurpose::WebCollection,
    )
}

#[test]
fn finished_run_does_not_unregister_a_newer_run_with_the_same_id() {
    let dir = TempDirGuard::new("reuse");
    let agy = provider(&paced_cli(dir.path()), dir.path());
    let mut first = run(agy.run(named_spec("agy-reused", "brief-model"))).expect("first");
    let mut second = run(agy.run(named_spec("agy-reused", "long-model"))).expect("second");
    assert_eq!(
        drain(&mut first),
        (
            vec![
                AiEvent::IsolationChecked(IsolationCheck::Passed),
                AiEvent::TextDelta(text("먼저 끝남")),
            ],
            None
        )
    );
    run(agy.interrupt(&AiRunId::try_new("agy-reused").expect("id"))).expect("interrupt");
    assert_eq!(drain(&mut second), (Vec::new(), Some(UNAVAILABLE)));
}

#[test]
fn output_without_init_is_never_trusted() {
    for (label, line) in [
        ("result", result_line("SUCCESS", "leaked")),
        ("step", tool_line("search_web", "DONE")),
    ] {
        let dir = TempDirGuard::new(label);
        let mut headless = scenario("request-review", vec![line]);
        if let FakeAiMode::Replay(replay) = &mut headless.mode {
            replay.immediate_lines.clear();
        }
        let prepared =
            PreparedFakeAiCli::prepare(dir.path(), "fake-agy", &headless).expect("prepare");
        let agy = provider(prepared.executable_path(), dir.path());
        let mut stream = run(agy.run(collection_spec("agy-headless"))).expect("run");
        assert_eq!(
            drain(&mut stream),
            (
                vec![AiEvent::IsolationChecked(IsolationCheck::Rejected(
                    IsolationFailure::PermissionMode
                ))],
                Some(UNAVAILABLE)
            ),
            "{label}"
        );
    }
}

fn drained(lines: Vec<String>, label: &str) -> (Vec<AiEvent>, Option<InformationError>) {
    let dir = TempDirGuard::new(label);
    let mut custom = scenario("request-review", Vec::new());
    if let FakeAiMode::Replay(replay) = &mut custom.mode {
        replay.immediate_lines.clear();
        replay.turns = vec![ReplayTurn {
            stdout_lines: lines,
            stderr_lines: Vec::new(),
            stop_after: TurnStop::Continue,
        }];
    }
    let prepared = PreparedFakeAiCli::prepare(dir.path(), "fake-agy", &custom).expect("prepare");
    let agy = provider(prepared.executable_path(), dir.path());
    let mut stream = run(agy.run(collection_spec("agy-custom"))).expect("run");
    drain(&mut stream)
}

fn rejected(failure: IsolationFailure) -> (Vec<AiEvent>, Option<InformationError>) {
    (
        vec![AiEvent::IsolationChecked(IsolationCheck::Rejected(failure))],
        Some(UNAVAILABLE),
    )
}

#[test]
fn only_the_two_web_tools_may_complete() {
    assert_eq!(
        drained(
            vec![
                init_line("request-review"),
                tool_line("read_url_content", "DONE"),
                tool_line("search_web", "DONE"),
                result_line("SUCCESS", "읽은 결과"),
            ],
            "web-tools"
        ),
        (
            vec![
                AiEvent::IsolationChecked(IsolationCheck::Passed),
                AiEvent::TextDelta(text("읽은 결과")),
            ],
            None
        )
    );
    for tool in ["read_url", "open_browser_url", "call_mcp_tool", "read_file"] {
        assert_eq!(
            drained(
                vec![
                    init_line("request-review"),
                    tool_line(tool, "DONE"),
                    result_line("SUCCESS", "leaked"),
                ],
                "other-tool"
            ),
            rejected(IsolationFailure::Tools),
            "{tool}"
        );
    }
}

#[test]
fn init_without_a_tool_list_and_unnamed_tool_steps_are_rejected() {
    let init_without_tools = json!({
        "event": "init",
        "init": {"cwd": "/work", "permission_mode": "request-review"},
    })
    .to_string();
    assert_eq!(
        drained(
            vec![init_without_tools, result_line("SUCCESS", "leaked")],
            "no-tools"
        ),
        rejected(IsolationFailure::Tools)
    );
    let init_without_body = json!({"event": "init"}).to_string();
    assert_eq!(
        drained(
            vec![init_without_body, result_line("SUCCESS", "leaked")],
            "no-init-body"
        ),
        rejected(IsolationFailure::PermissionMode)
    );
    let unnamed_tool = json!({
        "event": "step_update",
        "step_update": {"state": "DONE", "step_type": "tool"},
    })
    .to_string();
    assert_eq!(
        drained(
            vec![
                init_line("request-review"),
                unnamed_tool,
                result_line("SUCCESS", "leaked"),
            ],
            "unnamed"
        ),
        rejected(IsolationFailure::Tools)
    );
    let step_without_body = json!({"event": "step_update"}).to_string();
    assert_eq!(
        drained(
            vec![
                init_line("request-review"),
                step_without_body,
                result_line("SUCCESS", "leaked"),
            ],
            "no-step-body"
        ),
        rejected(IsolationFailure::Tools)
    );
}

#[test]
fn resume_is_refused_for_collection_too_without_spawning() {
    let dir = TempDirGuard::new("resume");
    let prepared = prepare(
        dir.path(),
        "request-review",
        vec![result_line("SUCCESS", "must not run")],
    );
    let agy = provider(prepared.executable_path(), dir.path());
    let history = ChatHistory::new(vec![application::ChatMessage::new(
        application::ChatRole::Assistant,
        text(HOLDINGS_PROMPT),
    )]);
    assert_eq!(
        run(agy.resume(collection_spec("agy-resume"), history, text("이어서"))).map(|_stream| ()),
        Err(UNAVAILABLE)
    );
    assert_eq!(prepared.read_invocations().expect("none").len(), 0_usize);
    assert_eq!(work_entries(dir.path()), 0_usize);
}

fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("script");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700_u32)).expect("mode");
    path
}

fn lines_file(dir: &Path, name: &str, lines: &[String]) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, format!("{}\n", lines.join("\n"))).expect("lines");
    path
}

fn process_exists(pid: &str) -> bool {
    std::process::Command::new("/bin/kill")
        .args(["-0", pid])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .expect("kill -0")
        .success()
}

#[test]
fn a_rejected_run_leaves_no_cli_process_behind() {
    let dir = TempDirGuard::new("reaped");
    let pid_file = dir.path().join("cli.pid");
    let output = lines_file(
        dir.path(),
        "forbidden.jsonl",
        &[
            init_line("request-review"),
            tool_line("run_command", "DONE"),
        ],
    );
    let cli = script(
        dir.path(),
        "lingering-agy",
        &format!(
            "echo $$ > '{}'\n/bin/cat '{}'\nexec /bin/sleep 600",
            pid_file.display(),
            output.display()
        ),
    );
    let agy = provider(&cli, dir.path());
    let mut stream = run(agy.run(collection_spec("agy-reaped"))).expect("run");
    assert_eq!(drain(&mut stream), rejected(IsolationFailure::Tools));
    let pid = fs::read_to_string(&pid_file).expect("pid");
    assert!(
        !process_exists(pid.trim()),
        "거부한 실행의 프로세스가 남아 있다"
    );
}

#[test]
fn interrupt_kills_the_whole_process_group_not_only_the_cli() {
    let dir = TempDirGuard::new("group");
    let ready = dir.path().join("ready.fifo");
    assert!(
        std::process::Command::new("/usr/bin/mkfifo")
            .arg(&ready)
            .status()
            .expect("mkfifo")
            .success()
    );
    let late_answer = lines_file(
        dir.path(),
        "late.jsonl",
        &[
            init_line("request-review"),
            result_line("SUCCESS", "자식이 살아남아 답함"),
        ],
    );
    let cli = script(
        dir.path(),
        "forking-agy",
        &format!(
            "( /bin/sleep 2; /bin/cat '{}' ) &\necho started > '{}'\nwait",
            late_answer.display(),
            ready.display()
        ),
    );
    let agy = provider(&cli, dir.path());
    let spec = collection_spec("agy-group");
    let run_id = spec.id().clone();
    let mut stream = run(agy.run(spec)).expect("run");
    assert_eq!(
        fs::read_to_string(&ready).expect("handshake").trim(),
        "started"
    );
    run(agy.interrupt(&run_id)).expect("interrupt");
    assert_eq!(drain(&mut stream), (Vec::new(), Some(UNAVAILABLE)));
}

#[test]
fn collection_probe_gives_up_on_a_cli_that_never_closes_its_output() {
    let dir = TempDirGuard::new("probe-hang");
    let output = lines_file(dir.path(), "init.jsonl", &[init_line("request-review")]);
    let cli = script(
        dir.path(),
        "stuck-agy",
        &format!("/bin/cat '{}'\n/bin/sleep 5", output.display()),
    );
    let agy = AntigravityProvider::new(
        AntigravityConfig::new(
            cli,
            dir.path().join("work"),
            AntigravityHostEnvironment::new(
                String::from("/tmp/fake-home"),
                String::from("/usr/bin:/bin"),
                String::from("testuser"),
            ),
            SecretValue::new(b"fake-gemini-key".to_vec()),
            ModelName::try_new("gemini-4-neon").expect("model"),
        )
        .with_probe_limit(std::time::Duration::from_millis(300_u64)),
    );
    assert_eq!(
        run(agy.verify_isolation(RunKind::Collection)),
        Err(UNAVAILABLE)
    );
    assert_eq!(work_entries(dir.path()), 0_usize);
}

fn version_within(dir: &Path, body: &str, limit: std::time::Duration) -> Option<String> {
    let cli = script(dir, "version-agy", body);
    let agy = AntigravityProvider::new(
        AntigravityConfig::new(
            cli,
            dir.join("work"),
            AntigravityHostEnvironment::new(
                String::from("/tmp/fake-home"),
                String::from("/usr/bin:/bin"),
                String::from("testuser"),
            ),
            SecretValue::new(b"fake-gemini-key".to_vec()),
            ModelName::try_new("gemini-4-neon").expect("model"),
        )
        .with_version_limit(limit),
    );
    run(application::CliVersionSource::observed_version(&agy))
        .map(|version| String::from(version.as_str()))
}

fn version_of(dir: &Path, body: &str) -> Option<String> {
    version_within(dir, body, super::VERSION_LIMIT)
}

#[test]
fn cli_version_is_read_from_the_version_flag_without_a_prompt_or_the_api_key() {
    let dir = TempDirGuard::new("version");
    let seen = dir.path().join("seen.txt");
    let body = format!(
        "/bin/echo \"$# $1 ${{GEMINI_API_KEY:-none}}\" > '{}'\n/bin/echo 1.5.21",
        seen.display()
    );
    assert_eq!(version_of(dir.path(), &body).as_deref(), Some("1.5.21"));
    assert_eq!(
        fs::read_to_string(&seen).expect("seen").trim(),
        "1 --version none"
    );
    assert_eq!(
        version_of(dir.path(), "/bin/echo agy 2.0.0-beta+7").as_deref(),
        Some("2.0.0-beta+7")
    );
}

#[test]
fn an_unreadable_or_stuck_version_output_is_unknown() {
    let dir = TempDirGuard::new("version-bad");
    assert_eq!(version_of(dir.path(), "exit 3"), None);
    assert_eq!(version_of(dir.path(), "/bin/echo 'not a version!'"), None);
    assert_eq!(
        version_within(
            dir.path(),
            "/bin/sleep 5\n/bin/echo 1.5.21",
            std::time::Duration::from_millis(300_u64)
        ),
        None
    );
}

fn bridge_at(path: &Path) -> BridgeLocation {
    let location = BridgeLocation::new();
    let _set = location.set(path.to_path_buf());
    location
}

fn analysis_provider(executable: &Path, root: &Path, bridge: &Path) -> AntigravityProvider {
    AntigravityProvider::new(
        AntigravityConfig::new(
            executable.to_path_buf(),
            root.join("work"),
            AntigravityHostEnvironment::new(
                String::from("/tmp/fake-home"),
                String::from("/usr/bin:/bin"),
                String::from("testuser"),
            ),
            SecretValue::new(Vec::new()),
            ModelName::try_new("gemini-4-neon").expect("model"),
        )
        .with_bridge(bridge_at(bridge))
        .with_analysis_tools(BTreeSet::from([
            String::from("get_portfolio"),
            String::from("get_quote"),
        ]))
        .with_chat_system_prompt(String::from("# 역할\n투자 자문가")),
    )
}

fn mcp_tool_line(step_index: i64, state: &str, server: &str, tool: &str, extra: &Value) -> String {
    let mut info = json!({
        "name": "call_mcp_tool",
        "parameters": {
            "Arguments": {"symbol": "005930"},
            "ServerName": server,
            "ToolName": tool,
        },
    });
    if let (Some(target), Some(source)) = (info.as_object_mut(), extra.as_object()) {
        for (key, value) in source {
            let _prev = target.insert(key.clone(), value.clone());
        }
    }
    json!({
        "event": "step_update",
        "step_update": {
            "step_index": step_index,
            "state": state,
            "step_type": "tool",
            "tool_name": "call_mcp_tool",
            "tool_info": info,
        },
    })
    .to_string()
}

fn delta_line(step_index: i64, delta: &str) -> String {
    json!({
        "event": "step_update",
        "step_update": {
            "step_index": step_index,
            "state": "ACTIVE",
            "step_type": "agent_response",
            "text_delta": delta,
        },
    })
    .to_string()
}

fn response_done_line(step_index: i64) -> String {
    json!({
        "event": "step_update",
        "step_update": {
            "step_index": step_index,
            "state": "DONE",
            "step_type": "agent_response",
        },
    })
    .to_string()
}

fn link_recording_pid(socket: PathBuf, slot: std::sync::Arc<AtomicU32>) -> McpRunLink {
    McpRunLink {
        socket_path: socket,
        token: SecretValue::new(b"run-token".to_vec()),
        binder: ParentPidBinder::new(move |pid: Option<ProcessId>| {
            if let Some(found) = pid {
                slot.store(*found.as_u32(), Ordering::SeqCst);
            }
        }),
    }
}

struct AnalysisCapturePaths {
    cli: PathBuf,
    manifest: PathBuf,
    mcp: PathBuf,
    rules: PathBuf,
    meta: PathBuf,
    settings: PathBuf,
}

fn analysis_stream_lines() -> Vec<String> {
    vec![
        init_line("request-review"),
        mcp_tool_line(2_i64, "ACTIVE", "stock_stock", "get_portfolio", &json!({})),
        mcp_tool_line(
            2_i64,
            "DONE",
            "stock_stock",
            "get_portfolio",
            &json!({"output": "{\"cash\":1000}"}),
        ),
        mcp_tool_line(3_i64, "ACTIVE", "stock_stock", "get_quote", &json!({})),
        mcp_tool_line(
            3_i64,
            "ERROR",
            "stock_stock",
            "get_quote",
            &json!({"error": {"type": "TOOL_ERROR", "message": "quote down"}}),
        ),
        tool_line("search_web", "DONE"),
        delta_line(4_i64, "안녕"),
        delta_line(4_i64, "하세요"),
        response_done_line(4_i64),
        result_line("SUCCESS", "안녕하세요"),
    ]
}

fn analysis_mcp_fixture(dir: &Path) -> AnalysisCapturePaths {
    let manifest = dir.join("manifest.json");
    let mcp = dir.join("mcp_config.json");
    let rules = dir.join("rules.md");
    let meta = dir.join("meta.txt");
    let settings = dir.join("settings.json");
    let output = lines_file(dir, "stream.jsonl", &analysis_stream_lines());
    let cli = script(
        dir,
        "analysis-agy",
        &format!(
            "read -r _prompt\n\
            /bin/cp .agents/plugins/stock/plugin.json '{}'\n\
            /bin/cp .agents/plugins/stock/mcp_config.json '{}'\n\
            /bin/cp .agents/rules/AGENTS.md '{}'\n\
            printf '%s|%s\\n' \"$$\" \"${{STOCK_MCP_TOKEN:-none}}\" > '{}'\n\
            prev=''\n\
            for arg in \"$@\"; do\n\
              if [ \"$prev\" = '--settings' ]; then printf '%s' \"$arg\" > '{}'; fi\n\
              prev=\"$arg\"\n\
            done\n\
            /bin/cat '{}'",
            manifest.display(),
            mcp.display(),
            rules.display(),
            meta.display(),
            settings.display(),
            output.display(),
        ),
    );
    AnalysisCapturePaths {
        cli,
        manifest,
        mcp,
        rules,
        meta,
        settings,
    }
}

fn assert_captured_analysis_files(
    paths: &AnalysisCapturePaths,
    bridge: &Path,
    socket: &Path,
    bound_pid: u32,
) {
    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(&paths.manifest).expect("manifest"))
            .expect("json");
    assert_eq!(manifest, json!({"name": "stock"}));
    let mcp_raw = fs::read_to_string(&paths.mcp).expect("mcp");
    assert!(
        !mcp_raw.contains("run-token"),
        "토큰을 디스크에 쓰지 않는다"
    );
    let mcp: Value = serde_json::from_str(&mcp_raw).expect("mcp json");
    assert_eq!(
        mcp,
        json!({
            "mcpServers": {
                "stock": {
                    "command": bridge.to_string_lossy(),
                    "args": ["--socket", socket.to_string_lossy()],
                }
            }
        })
    );
    let rules = fs::read_to_string(&paths.rules).expect("rules");
    assert!(rules.contains("# 역할"), "채팅 시스템 규칙 주입");
    let meta = fs::read_to_string(&paths.meta).expect("meta");
    let mut parts = meta.trim().split('|');
    let child_pid: u32 = parts.next().expect("pid").parse().expect("u32");
    assert_eq!(parts.next(), Some("run-token"));
    assert_eq!(bound_pid, child_pid);
    let settings: Value =
        serde_json::from_str(&fs::read_to_string(&paths.settings).expect("settings"))
            .expect("settings json");
    assert_eq!(
        settings["permissions"]["allow"],
        json!(["mcp(stock_stock/*)"])
    );
    assert_eq!(
        settings["permissions"]["deny"],
        json!([
            "command(*)",
            "write_file(*)",
            "read_file(*)",
            "execute_url(*)",
            "download_url(*)"
        ])
    );
}

#[test]
fn analysis_with_mcp_writes_plugin_and_chat_rules_binds_pid_and_streams_tools_and_deltas() {
    let dir = TempDirGuard::new("analysis-mcp");
    let bridge = dir.path().join("mcp-bridge");
    let socket = dir.path().join("run.sock");
    let paths = analysis_mcp_fixture(dir.path());
    let agy = analysis_provider(&paths.cli, dir.path(), &bridge);
    let bound_pid = std::sync::Arc::new(AtomicU32::new(0_u32));
    let mut stream = run(agy.run_with_mcp(
        analysis_spec(),
        link_recording_pid(socket.clone(), std::sync::Arc::clone(&bound_pid)),
    ))
    .expect("analysis run");
    assert_eq!(
        drain(&mut stream),
        (
            vec![
                AiEvent::IsolationChecked(IsolationCheck::Passed),
                AiEvent::ToolCall {
                    server: text("stock"),
                    tool: text("get_portfolio"),
                    args: text(r#"{"symbol":"005930"}"#),
                    result: UntrustedText::empty(),
                    status: ToolStatus::Running,
                },
                AiEvent::ToolCall {
                    server: text("stock"),
                    tool: text("get_portfolio"),
                    args: text(r#"{"symbol":"005930"}"#),
                    result: text(r#"{"cash":1000}"#),
                    status: ToolStatus::Succeeded,
                },
                AiEvent::ToolCall {
                    server: text("stock"),
                    tool: text("get_quote"),
                    args: text(r#"{"symbol":"005930"}"#),
                    result: UntrustedText::empty(),
                    status: ToolStatus::Running,
                },
                AiEvent::ToolCall {
                    server: text("stock"),
                    tool: text("get_quote"),
                    args: text(r#"{"symbol":"005930"}"#),
                    result: text("quote down"),
                    status: ToolStatus::Failed,
                },
                AiEvent::TextDelta(text("안녕")),
                AiEvent::TextDelta(text("하세요")),
            ],
            None
        )
    );
    assert_captured_analysis_files(&paths, &bridge, &socket, bound_pid.load(Ordering::SeqCst));
    assert_eq!(work_entries(dir.path()), 0_usize, "작업 폴더 삭제");
}

#[test]
fn analysis_falls_back_to_result_response_when_no_text_delta_was_streamed() {
    let dir = TempDirGuard::new("analysis-fallback");
    let bridge = dir.path().join("mcp-bridge");
    let prepared = prepare(
        dir.path(),
        "request-review",
        vec![result_line("SUCCESS", "짧은 응답")],
    );
    let agy = analysis_provider(prepared.executable_path(), dir.path(), &bridge);
    let mut stream = run(agy.run_with_mcp(analysis_spec(), link())).expect("run");
    assert_eq!(
        drain(&mut stream),
        (
            vec![
                AiEvent::IsolationChecked(IsolationCheck::Passed),
                AiEvent::TextDelta(text("짧은 응답")),
            ],
            None
        )
    );
}

#[test]
fn analysis_rejects_foreign_mcp_or_forbidden_tools_and_closes_open_tools() {
    for (label, forbidden_step) in [
        (
            "foreign-mcp",
            mcp_tool_line(3_i64, "DONE", "foreign_server", "get_portfolio", &json!({})),
        ),
        (
            "disallowed-stock-tool",
            mcp_tool_line(3_i64, "DONE", "stock_stock", "evil_tool", &json!({})),
        ),
        ("local-command", tool_line("run_command", "DONE")),
    ] {
        let dir = TempDirGuard::new(label);
        let bridge = dir.path().join("mcp-bridge");
        let prepared = prepare(
            dir.path(),
            "request-review",
            vec![
                mcp_tool_line(2_i64, "ACTIVE", "stock_stock", "get_portfolio", &json!({})),
                forbidden_step,
                result_line("SUCCESS", "leaked"),
            ],
        );
        let agy = analysis_provider(prepared.executable_path(), dir.path(), &bridge);
        let mut stream = run(agy.run_with_mcp(analysis_spec(), link())).expect("run");
        assert_eq!(
            drain(&mut stream),
            (
                vec![
                    AiEvent::IsolationChecked(IsolationCheck::Passed),
                    AiEvent::ToolCall {
                        server: text("stock"),
                        tool: text("get_portfolio"),
                        args: text(r#"{"symbol":"005930"}"#),
                        result: UntrustedText::empty(),
                        status: ToolStatus::Running,
                    },
                    AiEvent::ToolCall {
                        server: text("stock"),
                        tool: text("get_portfolio"),
                        args: text(r#"{"symbol":"005930"}"#),
                        result: text("stream_closed"),
                        status: ToolStatus::Failed,
                    },
                    AiEvent::IsolationChecked(IsolationCheck::Rejected(IsolationFailure::Tools)),
                ],
                Some(UNAVAILABLE)
            ),
            "{label}"
        );
    }
}

#[test]
fn analysis_allows_denied_foreign_mcp_attempt() {
    let dir = TempDirGuard::new("foreign-denied");
    let bridge = dir.path().join("mcp-bridge");
    let prepared = prepare(
        dir.path(),
        "request-review",
        vec![
            mcp_tool_line(2_i64, "ACTIVE", "foreign_server", "read_secret", &json!({})),
            mcp_tool_line(2_i64, "ERROR", "foreign_server", "read_secret", &json!({})),
            result_line("SUCCESS", "정상 응답"),
        ],
    );
    let agy = analysis_provider(prepared.executable_path(), dir.path(), &bridge);
    let mut stream = run(agy.run_with_mcp(analysis_spec(), link())).expect("run");
    assert_eq!(
        drain(&mut stream),
        (
            vec![
                AiEvent::IsolationChecked(IsolationCheck::Passed),
                AiEvent::TextDelta(text("정상 응답")),
            ],
            None
        )
    );
}

#[test]
fn analysis_resume_with_mcp_sends_history_and_answer_mode_tag() {
    let dir = TempDirGuard::new("analysis-resume");
    let bridge = dir.path().join("mcp-bridge");
    let prepared = prepare(
        dir.path(),
        "request-review",
        vec![result_line("SUCCESS", "이어서 답함")],
    );
    let agy = analysis_provider(prepared.executable_path(), dir.path(), &bridge);
    let history = ChatHistory::new(vec![
        application::ChatMessage::new(application::ChatRole::User, text("삼성전자 어때")),
        application::ChatMessage::new(application::ChatRole::Assistant, text("비중은 12%입니다")),
    ]);
    let mut stream =
        run(agy.resume_with_mcp(analysis_spec(), history, text("더 사도 될까"), link()))
            .expect("resume");
    assert_eq!(
        drain(&mut stream),
        (
            vec![
                AiEvent::IsolationChecked(IsolationCheck::Passed),
                AiEvent::TextDelta(text("이어서 답함")),
            ],
            None
        )
    );
    let records = prepared.read_invocations().expect("invocations");
    let sent: Value = serde_json::from_str(
        records
            .first()
            .expect("one")
            .stdin_lines
            .first()
            .expect("line"),
    )
    .expect("json");
    let content = sent["message"]["content"].as_str().expect("content");
    assert!(content.contains("<conversation_history>"), "{content}");
    assert!(content.contains("user: 삼성전자 어때"), "{content}");
    assert!(content.contains("assistant: 비중은 12%입니다"), "{content}");
    assert!(content.contains("[answer_mode:"), "{content}");
    assert!(content.contains("더 사도 될까"), "{content}");
}

#[test]
fn effort_flag_matches_model_capabilities_and_clamps_carbon_xhigh_to_high() {
    for (model_name, effort, expected_effort) in [
        ("gemini-4-neon", ReasoningEffort::XHigh, Some("xhigh")),
        ("gemini-4-neon", ReasoningEffort::Max, Some("xhigh")),
        ("gemini-4-hydrogen", ReasoningEffort::XHigh, Some("xhigh")),
        ("gemini-4-carbon", ReasoningEffort::XHigh, Some("high")),
        ("gemini-4-carbon", ReasoningEffort::Max, Some("high")),
        ("gemini-4-carbon", ReasoningEffort::Medium, Some("medium")),
        ("gemini-4-neon", ReasoningEffort::Default, None),
        ("brief-model", ReasoningEffort::Default, None),
    ] {
        let dir = TempDirGuard::new("effort");
        let prepared = prepare(
            dir.path(),
            "request-review",
            vec![result_line("SUCCESS", "ok")],
        );
        let agy = provider(prepared.executable_path(), dir.path());
        let spec = RunSpec::new(
            AiRunId::try_new("agy-effort").expect("id"),
            RunInput::Collection(CollectionQuery::CodeTopics {
                instruments: vec![Symbol::try_new("005930").expect("symbol")],
                topics: vec![CollectionTopic::CompanyNews],
            }),
            ModelSelection::Named(ModelName::try_new(model_name).expect("model")),
            effort,
            RunPurpose::WebCollection,
        );
        let mut stream = run(agy.run(spec)).expect("run");
        assert_eq!(drain(&mut stream).1, None, "{model_name} {effort:?}");
        let records = prepared.read_invocations().expect("invocations");
        let argv = &records.first().expect("one").argv;
        let actual_effort = argv
            .iter()
            .position(|arg| arg == "--effort")
            .and_then(|idx| argv.get(idx.saturating_add(1_usize)))
            .map(String::as_str);
        assert_eq!(actual_effort, expected_effort, "{model_name} {effort:?}");
    }
}

#[test]
fn verify_with_mcp_probes_analysis_settings_with_plugin_and_cleans_up() {
    let dir = TempDirGuard::new("verify-mcp");
    let bridge = dir.path().join("mcp-bridge");
    let prepared = prepare(dir.path(), "request-review", Vec::new());
    let agy = analysis_provider(prepared.executable_path(), dir.path(), &bridge);
    let bound_pid = std::sync::Arc::new(AtomicU32::new(0_u32));
    assert_eq!(
        run(agy.verify_with_mcp(link_recording_pid(
            dir.path().join("probe.sock"),
            std::sync::Arc::clone(&bound_pid),
        ))),
        Ok(IsolationCheck::Passed)
    );
    assert_ne!(bound_pid.load(Ordering::SeqCst), 0_u32);
    assert_eq!(work_entries(dir.path()), 0_usize);
    assert_eq!(
        run(agy.verify_isolation(RunKind::Analysis)),
        Ok(IsolationCheck::Passed)
    );
}

#[test]
fn analysis_early_eof_after_text_delta_without_result_fails() {
    let dir = TempDirGuard::new("analysis-early-eof");
    let bridge = dir.path().join("mcp-bridge");
    let prepared = prepare(
        dir.path(),
        "request-review",
        vec![delta_line(4_i64, "잘린")],
    );
    let agy = analysis_provider(prepared.executable_path(), dir.path(), &bridge);
    let mut stream = run(agy.run_with_mcp(analysis_spec(), link())).expect("run");
    assert_eq!(
        drain(&mut stream),
        (
            vec![
                AiEvent::IsolationChecked(IsolationCheck::Passed),
                AiEvent::TextDelta(text("잘린")),
            ],
            Some(InformationError::InvalidResponse(
                ResponseMismatch::Validation
            ))
        )
    );
}

#[test]
fn analysis_tool_only_turn_with_empty_result_succeeds_while_empty_turn_without_tools_fails() {
    let dir = TempDirGuard::new("analysis-tool-only");
    let bridge = dir.path().join("mcp-bridge");
    let prepared = prepare(
        dir.path(),
        "request-review",
        vec![
            mcp_tool_line(2_i64, "ACTIVE", "stock_stock", "get_portfolio", &json!({})),
            mcp_tool_line(
                2_i64,
                "DONE",
                "stock_stock",
                "get_portfolio",
                &json!({"output": "{}"}),
            ),
            result_line("SUCCESS", ""),
        ],
    );
    let agy = analysis_provider(prepared.executable_path(), dir.path(), &bridge);
    let mut stream = run(agy.run_with_mcp(analysis_spec(), link())).expect("run");
    assert_eq!(
        drain(&mut stream),
        (
            vec![
                AiEvent::IsolationChecked(IsolationCheck::Passed),
                AiEvent::ToolCall {
                    server: text("stock"),
                    tool: text("get_portfolio"),
                    args: text(r#"{"symbol":"005930"}"#),
                    result: UntrustedText::empty(),
                    status: ToolStatus::Running,
                },
                AiEvent::ToolCall {
                    server: text("stock"),
                    tool: text("get_portfolio"),
                    args: text(r#"{"symbol":"005930"}"#),
                    result: text("{}"),
                    status: ToolStatus::Succeeded,
                },
            ],
            None
        )
    );

    let empty_dir = TempDirGuard::new("analysis-empty-no-tool");
    let empty_prepared = prepare(
        empty_dir.path(),
        "request-review",
        vec![result_line("SUCCESS", "")],
    );
    let empty_agy = analysis_provider(empty_prepared.executable_path(), empty_dir.path(), &bridge);
    let mut empty_stream = run(empty_agy.run_with_mcp(analysis_spec(), link())).expect("run");
    assert_eq!(
        drain(&mut empty_stream),
        (
            vec![AiEvent::IsolationChecked(IsolationCheck::Passed)],
            Some(UNAVAILABLE)
        )
    );
}

fn unindexed_mcp_tool_line(state: &str, tool: &str, extra: &Value) -> String {
    let mut info = json!({
        "name": "call_mcp_tool",
        "parameters": {
            "Arguments": {},
            "ServerName": "stock_stock",
            "ToolName": tool,
        },
    });
    if let (Some(target), Some(source)) = (info.as_object_mut(), extra.as_object()) {
        for (key, value) in source {
            let _prev = target.insert(key.clone(), value.clone());
        }
    }
    json!({
        "event": "step_update",
        "step_update": {
            "state": state,
            "step_type": "tool",
            "tool_name": "call_mcp_tool",
            "tool_info": info,
        },
    })
    .to_string()
}

#[test]
fn analysis_matches_unindexed_mcp_tool_updates() {
    let dir = TempDirGuard::new("analysis-unindexed");
    let bridge = dir.path().join("mcp-bridge");
    let prepared = prepare(
        dir.path(),
        "request-review",
        vec![
            unindexed_mcp_tool_line("ACTIVE", "get_portfolio", &json!({})),
            unindexed_mcp_tool_line("DONE", "get_portfolio", &json!({"output": "ok"})),
            unindexed_mcp_tool_line("ACTIVE", "get_quote", &json!({})),
            unindexed_mcp_tool_line("ERROR", "get_quote", &json!({"error": {"message": "fail"}})),
            result_line("SUCCESS", "완료"),
        ],
    );
    let agy = analysis_provider(prepared.executable_path(), dir.path(), &bridge);
    let mut stream = run(agy.run_with_mcp(analysis_spec(), link())).expect("run");
    assert_eq!(
        drain(&mut stream),
        (
            vec![
                AiEvent::IsolationChecked(IsolationCheck::Passed),
                AiEvent::ToolCall {
                    server: text("stock"),
                    tool: text("get_portfolio"),
                    args: text("{}"),
                    result: UntrustedText::empty(),
                    status: ToolStatus::Running,
                },
                AiEvent::ToolCall {
                    server: text("stock"),
                    tool: text("get_portfolio"),
                    args: text("{}"),
                    result: text("ok"),
                    status: ToolStatus::Succeeded,
                },
                AiEvent::ToolCall {
                    server: text("stock"),
                    tool: text("get_quote"),
                    args: text("{}"),
                    result: UntrustedText::empty(),
                    status: ToolStatus::Running,
                },
                AiEvent::ToolCall {
                    server: text("stock"),
                    tool: text("get_quote"),
                    args: text("{}"),
                    result: text("fail"),
                    status: ToolStatus::Failed,
                },
                AiEvent::TextDelta(text("완료")),
            ],
            None
        )
    );
}

#[test]
fn analysis_rejects_empty_allowlist_fail_closed() {
    let dir = TempDirGuard::new("analysis-closed");
    let bridge = dir.path().join("mcp-bridge");
    let prepared = prepare(
        dir.path(),
        "request-review",
        vec![result_line("SUCCESS", "must not run")],
    );
    let closed_agy = AntigravityProvider::new(
        AntigravityConfig::new(
            prepared.executable_path().to_path_buf(),
            dir.path().join("work-closed"),
            AntigravityHostEnvironment::new(
                String::from("/tmp/fake-home"),
                String::from("/usr/bin:/bin"),
                String::from("testuser"),
            ),
            SecretValue::new(Vec::new()),
            ModelName::try_new("gemini-4-neon").expect("model"),
        )
        .with_bridge(bridge_at(&bridge)),
    );
    assert_eq!(
        run(closed_agy.run_with_mcp(analysis_spec(), link())).map(|_stream| ()),
        Err(UNAVAILABLE),
        "허용 도구 목록이 비어 있으면 분석 실행을 닫힌 실패로 막는다"
    );
    assert_eq!(prepared.read_invocations().expect("none").len(), 0_usize);
}
