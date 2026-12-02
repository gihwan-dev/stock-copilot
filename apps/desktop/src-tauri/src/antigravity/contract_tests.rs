use super::{
    AntigravityConfig, AntigravityEventStream, AntigravityHostEnvironment, AntigravityProvider,
};
use crate::ai_runtime::{AttachableAi, McpRunLink, ParentPidBinder};
use application::{
    AiEvent, AiEventStream, AiProvider, AiRunId, AnalysisPrompt, ChatHistory, CollectionQuery,
    CollectionTopic, InformationError, IsolationCheck, IsolationFailure, ModelName, ModelSelection,
    ReasoningEffort, ResetTime, ResponseMismatch, RunInput, RunKind, RunPurpose, RunSpec,
    SecretValue,
};
use domain::{Symbol, UntrustedText};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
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
fn analysis_is_refused_without_spawning() {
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
        Err(UNAVAILABLE)
    );
    assert_eq!(
        run(agy.resume_with_mcp(
            analysis_spec(),
            ChatHistory::new(Vec::new()),
            text("hi"),
            link()
        ))
        .map(|_stream| ()),
        Err(UNAVAILABLE)
    );
    assert_eq!(
        run(agy.run_with_mcp(collection_spec("agy-attached"), link())).map(|_stream| ()),
        Err(UNAVAILABLE)
    );
    assert_eq!(
        run(agy.verify_isolation(RunKind::Analysis)),
        Ok(IsolationCheck::Rejected(IsolationFailure::Tools))
    );
    assert_eq!(
        run(agy.verify_with_mcp(link())),
        Ok(IsolationCheck::Rejected(IsolationFailure::Tools))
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
fn missing_api_key_spawns_nothing() {
    let dir = TempDirGuard::new("nokey");
    let prepared = prepare(dir.path(), "request-review", Vec::new());
    let agy = AntigravityProvider::new(AntigravityConfig::new(
        prepared.executable_path().to_path_buf(),
        dir.path().join("work"),
        AntigravityHostEnvironment::new(
            String::from("/tmp/fake-home"),
            String::from("/usr/bin:/bin"),
            String::from("testuser"),
        ),
        SecretValue::new(b"  ".to_vec()),
        ModelName::try_new("gemini-4-neon").expect("model"),
    ));
    assert_eq!(
        run(agy.run(collection_spec("agy-nokey"))).map(|_stream| ()),
        Err(UNAVAILABLE)
    );
    assert_eq!(
        run(agy.verify_isolation(RunKind::Collection)),
        Ok(IsolationCheck::Rejected(IsolationFailure::ApiKeySource)),
        "키가 없으면 다시 해도 같으므로 실행 실패가 아니라 거부로 답한다"
    );
    assert_eq!(prepared.read_invocations().expect("none").len(), 0_usize);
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
