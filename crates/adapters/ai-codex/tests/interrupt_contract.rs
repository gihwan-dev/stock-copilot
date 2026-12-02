#[cfg(test)]
mod tests {
    use ai_codex::{
        CodexActivation, CodexAnalysisProfile, CodexApiKeyEnv, CodexEventStream,
        CodexHostEnvironment, CodexProvider, CodexProviderConfig,
    };
    use application::{
        AiEvent, AiEventStream, AiProvider, AiRunId, AnalysisPrompt, InformationError,
        IsolationCheck, ModelName, ModelSelection, ReasoningEffort, ResponseMismatch, RunInput,
        RunPurpose, RunSpec,
    };
    use serde_json::json;
    use std::collections::BTreeSet;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    const PROMPT_LIMIT: Duration = Duration::from_secs(10_u64);
    const POLL_STEP: Duration = Duration::from_millis(20_u64);
    const POLL_ATTEMPTS: u32 = 500_u32;

    static COUNTER: AtomicU64 = AtomicU64::new(1_u64);

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(label: &str) -> Self {
            let seq = COUNTER.fetch_add(1_u64, Ordering::Relaxed);
            let path = PathBuf::from("/tmp")
                .join(format!("sc-codex-int-{}-{seq}-{label}", std::process::id()));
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

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Liveness {
        Alive,
        Gone,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum AfterOutput {
        HangWithChild,
        Exit,
    }

    struct Bystander(std::process::Child);

    impl Bystander {
        fn spawn() -> Self {
            Self(
                Command::new("/bin/sleep")
                    .arg("30")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .expect("bystander"),
            )
        }

        fn liveness(&mut self) -> Liveness {
            match self.0.try_wait() {
                Ok(None) => Liveness::Alive,
                Ok(Some(_)) | Err(_) => Liveness::Gone,
            }
        }
    }

    impl Drop for Bystander {
        fn drop(&mut self) {
            match self.0.kill() {
                Ok(()) | Err(_) => {}
            }
            match self.0.wait() {
                Ok(_) | Err(_) => {}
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

    fn fixture_lines() -> Vec<String> {
        fs::read_to_string(Path::new(
            "../../../fixtures/ai/codex-app-server-analysis.jsonl",
        ))
        .expect("fixture")
        .lines()
        .map(String::from)
        .collect()
    }

    fn write_script(dir: &Path, name: &str, after: AfterOutput) -> PathBuf {
        let script = dir.join(name);
        let lines = fixture_lines();
        let mut body = String::from("#!/bin/sh\nread _thread_start\nread _mcp_list\n");
        for line in lines.iter().take(2_usize) {
            push_print(&mut body, line);
        }
        body.push_str("read _turn_start\n");
        push_print(&mut body, lines.get(2_usize).expect("tool call line"));
        match after {
            AfterOutput::HangWithChild => body.push_str(
                "/bin/sleep 30 &\necho \"$$ $!\" > \"$0.pids.tmp\"\n/bin/mv \"$0.pids.tmp\" \"$0.pids\"\nwait\n",
            ),
            AfterOutput::Exit => body.push_str("exit 0\n"),
        }
        install_script(&script, &body);
        script
    }

    fn install_script(script: &Path, body: &str) {
        fs::write(script, body).expect("write script");
        fs::set_permissions(script, fs::Permissions::from_mode(0o700_u32)).expect("chmod");
    }

    fn write_rejected_script(dir: &Path, name: &str, after_rejection: &str) -> PathBuf {
        let script = dir.join(name);
        let lines = fixture_lines();
        let rejected = json!({"id": 2_i32, "result": {"data": [{"name": "app", "runtimeStatus": "failed", "tools": []}]}})
            .to_string();
        let mut body = String::from("#!/bin/sh\nread _thread_start\nread _mcp_list\n");
        push_print(&mut body, lines.first().expect("thread/start line"));
        push_print(&mut body, &rejected);
        body.push_str(after_rejection);
        install_script(&script, &body);
        script
    }

    fn start_until_rejected(provider: &CodexProvider, id: &str) -> CodexEventStream {
        let mut stream = run(provider.run(spec(id))).expect("run");
        match run(stream.next()).expect("isolation") {
            Some(AiEvent::IsolationChecked(IsolationCheck::Rejected(_))) => {}
            other => panic!("격리 검증이 거절돼야 한다: {other:?}"),
        }
        stream
    }

    fn push_print(body: &mut String, line: &str) {
        assert!(!line.contains('\''), "line is shell-safe");
        body.push_str("printf '%s\\n' '");
        body.push_str(line);
        body.push_str("'\n");
    }

    fn provider(executable: &Path, root: &Path) -> CodexProvider {
        CodexProvider::new(
            CodexProviderConfig::new(
                executable.to_path_buf(),
                root.join("work"),
                CodexHostEnvironment::new(
                    String::from("/tmp/fake-home"),
                    String::from("/usr/bin:/bin"),
                    String::from("testuser"),
                    CodexApiKeyEnv::Absent,
                ),
                CodexAnalysisProfile {
                    expected_mcp_server: String::from("app"),
                    analysis_tools: BTreeSet::from([String::from("get_portfolio")]),
                    mcp_server_config: json!({"command": "/usr/bin/true", "required": true}),
                },
                ModelName::try_new("gpt-6.1-sol").expect("model"),
            )
            .with_allowed_cli_versions(BTreeSet::from([String::from("0.167.1")]))
            .with_activation(CodexActivation::S09Passed),
        )
    }

    fn run_id(id: &str) -> AiRunId {
        AiRunId::try_new(id).expect("id")
    }

    fn spec(id: &str) -> RunSpec {
        RunSpec::new(
            run_id(id),
            RunInput::Analysis(AnalysisPrompt::try_new("portfolio check").expect("prompt")),
            ModelSelection::Default,
            ReasoningEffort::Medium,
            RunPurpose::Chat,
        )
    }

    fn start_until_tool_call(provider: &CodexProvider, id: &str) -> CodexEventStream {
        let mut stream = run(provider.run(spec(id))).expect("run");
        assert_eq!(
            run(stream.next()).expect("isolation"),
            Some(AiEvent::IsolationChecked(IsolationCheck::Passed))
        );
        match run(stream.next()).expect("tool call") {
            Some(AiEvent::ToolCall { .. }) => {}
            other => panic!("도구 호출이 열린 채 멈춰야 한다: {other:?}"),
        }
        stream
    }

    fn parse_pids(text: &str) -> Option<(String, String)> {
        let mut parts = text.split_whitespace();
        Some((String::from(parts.next()?), String::from(parts.next()?)))
    }

    fn pids_of(script: &Path) -> (String, String) {
        let file = PathBuf::from(format!("{}.pids", script.display()));
        for _attempt in 0_u32..POLL_ATTEMPTS {
            if let Some(pids) = fs::read_to_string(&file)
                .ok()
                .as_deref()
                .and_then(parse_pids)
            {
                return pids;
            }
            pause();
        }
        panic!("pid 파일이 생기지 않았다");
    }

    fn pause() {
        let (_keep, wake) = mpsc::channel::<()>();
        match wake.recv_timeout(POLL_STEP) {
            Ok(()) | Err(_) => {}
        }
    }

    fn liveness(pid: &str) -> Liveness {
        let status = Command::new("/bin/kill")
            .args(["-0", pid])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .expect("kill -0");
        if status.success() {
            Liveness::Alive
        } else {
            Liveness::Gone
        }
    }

    fn wait_until_gone(pid: &str) -> Liveness {
        for _attempt in 0_u32..POLL_ATTEMPTS {
            if liveness(pid) == Liveness::Gone {
                return Liveness::Gone;
            }
            pause();
        }
        Liveness::Alive
    }

    type StreamEnd = Option<Result<Option<AiEvent>, InformationError>>;

    const ENDED_CLEANLY: StreamEnd = Some(Ok(None));

    fn next_within_limit(mut stream: CodexEventStream) -> StreamEnd {
        let (tx, rx) = mpsc::channel();
        let _reader = std::thread::spawn(move || {
            let _sent = tx.send(run(stream.next()));
        });
        rx.recv_timeout(PROMPT_LIMIT).ok()
    }

    #[test]
    fn interrupt_kills_the_cli_and_its_children_and_ends_the_stream_cleanly() {
        let dir = TempDirGuard::new("kill");
        let script = write_script(dir.path(), "codex-hang", AfterOutput::HangWithChild);
        let provider = provider(&script, dir.path());
        let stream = start_until_tool_call(&provider, "run-a");
        let (leader, child) = pids_of(&script);
        assert_eq!(liveness(&leader), Liveness::Alive);
        assert_eq!(liveness(&child), Liveness::Alive);

        assert_eq!(run(provider.interrupt(&run_id("run-a"))), Ok(()));

        assert_eq!(
            next_within_limit(stream),
            ENDED_CLEANLY,
            "중단한 실행은 오류 없이 끝난다"
        );
        assert_eq!(wait_until_gone(&leader), Liveness::Gone, "CLI 종료");
        assert_eq!(wait_until_gone(&child), Liveness::Gone, "자식 종료");
        assert_eq!(
            fs::read_dir(dir.path().join("work")).expect("root").count(),
            0,
            "작업 폴더 삭제"
        );
    }

    #[test]
    fn a_run_that_dies_without_interrupt_still_fails() {
        let dir = TempDirGuard::new("died");
        let script = write_script(dir.path(), "codex-exit", AfterOutput::Exit);
        let provider = provider(&script, dir.path());
        let stream = start_until_tool_call(&provider, "run-a");
        assert_eq!(
            next_within_limit(stream),
            Some(Err(InformationError::InvalidResponse(
                ResponseMismatch::Validation
            ))),
            "중단을 요청하지 않은 비정상 종료는 실패로 남는다"
        );
    }

    #[test]
    fn interrupt_leaves_other_runs_and_other_processes_alone() {
        let dir = TempDirGuard::new("others");
        let script_a = write_script(dir.path(), "codex-a", AfterOutput::HangWithChild);
        let script_b = write_script(dir.path(), "codex-b", AfterOutput::HangWithChild);
        let provider_a = provider(&script_a, dir.path());
        let provider_b = provider(&script_b, dir.path());
        let mut bystander = Bystander::spawn();
        let stream_a = start_until_tool_call(&provider_a, "run-a");
        let stream_b = start_until_tool_call(&provider_b, "run-b");
        let _same_id_elsewhere = start_until_tool_call(&provider_b, "run-a");
        let (leader_a, child_a) = pids_of(&script_a);
        let (leader_b, child_b) = pids_of(&script_b);

        assert_eq!(run(provider_a.interrupt(&run_id("run-b"))), Ok(()));
        assert_eq!(run(provider_a.interrupt(&run_id("run-missing"))), Ok(()));
        assert_eq!(
            liveness(&leader_a),
            Liveness::Alive,
            "없는 실행 중단은 무시"
        );
        assert_eq!(liveness(&leader_b), Liveness::Alive);

        assert_eq!(run(provider_a.interrupt(&run_id("run-a"))), Ok(()));
        assert_eq!(next_within_limit(stream_a), ENDED_CLEANLY);
        assert_eq!(wait_until_gone(&leader_a), Liveness::Gone);
        assert_eq!(wait_until_gone(&child_a), Liveness::Gone);
        assert_eq!(liveness(&leader_b), Liveness::Alive, "다른 실행은 그대로");
        assert_eq!(liveness(&child_b), Liveness::Alive);
        assert_eq!(
            bystander.liveness(),
            Liveness::Alive,
            "다른 프로세스는 그대로"
        );

        assert_eq!(run(provider_b.interrupt(&run_id("run-b"))), Ok(()));
        assert_eq!(next_within_limit(stream_b), ENDED_CLEANLY);
        assert_eq!(bystander.liveness(), Liveness::Alive);
    }

    #[test]
    fn interrupting_a_finished_run_is_ignored() {
        let dir = TempDirGuard::new("finished");
        let finished = write_script(dir.path(), "codex-exit", AfterOutput::Exit);
        let hanging = write_script(dir.path(), "codex-hang", AfterOutput::HangWithChild);
        let provider_done = provider(&finished, dir.path());
        let ended = start_until_tool_call(&provider_done, "run-a");
        assert_eq!(
            next_within_limit(ended),
            Some(Err(InformationError::InvalidResponse(
                ResponseMismatch::Validation
            ))),
            "첫 실행은 이미 끝났다"
        );

        let provider_live = provider(&hanging, dir.path());
        let live = start_until_tool_call(&provider_live, "run-a");
        let (leader, child) = pids_of(&hanging);
        let mut bystander = Bystander::spawn();

        assert_eq!(run(provider_done.interrupt(&run_id("run-a"))), Ok(()));
        assert_eq!(run(provider_done.interrupt(&run_id("run-a"))), Ok(()));
        assert_eq!(liveness(&leader), Liveness::Alive);
        assert_eq!(liveness(&child), Liveness::Alive);
        assert_eq!(bystander.liveness(), Liveness::Alive);

        assert_eq!(run(provider_live.interrupt(&run_id("run-a"))), Ok(()));
        assert_eq!(next_within_limit(live), ENDED_CLEANLY);
        assert_eq!(run(provider_live.interrupt(&run_id("run-a"))), Ok(()));
        assert_eq!(bystander.liveness(), Liveness::Alive);
    }

    #[test]
    fn a_cli_that_stops_reading_before_the_turn_is_reported_as_a_failure() {
        let dir = TempDirGuard::new("deaf");
        let script = dir.path().join("codex-deaf");
        let lines = fixture_lines();
        let mut body = String::from("#!/bin/sh\nread _thread_start\nread _mcp_list\nexec 0<&-\n");
        for line in lines.iter().take(2_usize) {
            push_print(&mut body, line);
        }
        body.push_str("exec /bin/sleep 30\n");
        install_script(&script, &body);
        let provider = provider(&script, dir.path());
        let mut stream = run(provider.run(spec("run-a"))).expect("run");
        assert_eq!(
            run(stream.next()).expect("isolation"),
            Some(AiEvent::IsolationChecked(IsolationCheck::Passed))
        );
        assert_eq!(
            next_within_limit(stream),
            Some(Err(InformationError::InvalidResponse(
                ResponseMismatch::Validation
            ))),
            "질문을 넘기지 못한 실행은 정상 종료도 중단도 아닌 실패다"
        );
    }

    #[test]
    fn a_stopped_cli_gets_time_to_exit_on_its_own() {
        let dir = TempDirGuard::new("grace");
        let script = write_rejected_script(
            dir.path(),
            "codex-polite",
            "read _closed\necho done > \"$0.marker\"\nexit 0\n",
        );
        let provider = provider(&script, dir.path());
        let stream = start_until_rejected(&provider, "run-a");
        assert_eq!(next_within_limit(stream), ENDED_CLEANLY);
        assert!(
            PathBuf::from(format!("{}.marker", script.display())).exists(),
            "stdin이 닫힌 뒤 스스로 끝낼 시간을 받았다"
        );
    }

    #[test]
    fn a_stopped_cli_that_never_exits_is_killed_after_the_grace_period() {
        let dir = TempDirGuard::new("stubborn");
        let script = write_rejected_script(
            dir.path(),
            "codex-stubborn",
            "/bin/sleep 30 &\necho \"$$ $!\" > \"$0.pids.tmp\"\n/bin/mv \"$0.pids.tmp\" \"$0.pids\"\nwait\n",
        );
        let provider = provider(&script, dir.path());
        let stream = start_until_rejected(&provider, "run-a");
        let (leader, child) = pids_of(&script);
        assert_eq!(liveness(&leader), Liveness::Alive);
        assert_eq!(next_within_limit(stream), ENDED_CLEANLY);
        assert_eq!(wait_until_gone(&leader), Liveness::Gone, "CLI 종료");
        assert_eq!(wait_until_gone(&child), Liveness::Gone, "자식 종료");
        assert_eq!(
            fs::read_dir(dir.path().join("work")).expect("root").count(),
            0,
            "작업 폴더 삭제"
        );
    }

    #[test]
    fn output_that_ends_before_the_turn_completes_is_a_failure_not_a_clean_end() {
        let dir = TempDirGuard::new("cut-off");
        let script = dir.path().join("codex-cut-off");
        let lines = fixture_lines();
        let delta = lines
            .iter()
            .find(|line| line.contains("item/agentMessage/delta"))
            .expect("delta line");
        let mut body = String::from("#!/bin/sh\nread _thread_start\nread _mcp_list\n");
        for line in lines.iter().take(2_usize) {
            push_print(&mut body, line);
        }
        body.push_str("read _turn_start\n");
        push_print(&mut body, delta);
        body.push_str("exit 0\n");
        install_script(&script, &body);
        let provider = provider(&script, dir.path());
        let mut stream = run(provider.run(spec("run-a"))).expect("run");
        assert_eq!(
            run(stream.next()).expect("isolation"),
            Some(AiEvent::IsolationChecked(IsolationCheck::Passed))
        );
        match run(stream.next()).expect("delta") {
            Some(AiEvent::TextDelta(_)) => {}
            other => panic!("답의 앞부분이 와야 한다: {other:?}"),
        }
        assert_eq!(
            next_within_limit(stream),
            Some(Err(InformationError::InvalidResponse(
                ResponseMismatch::Validation
            ))),
            "열린 도구 호출이 없어도 turn/completed 없이 끝나면 실패다"
        );
    }
}
