#[cfg(test)]
mod tests {
    use ai_claude_code::{ClaudeCodeConfig, ClaudeCodeProvider, HostEnvironment, McpBridgeConfig};
    use application::{
        AiEvent, AiEventStream, AiProvider, AiRunId, AnalysisPrompt, InformationError,
        IsolationCheck, ModelSelection, ProcessEnd, ProcessExitCode, ReasoningEffort, ResetTime,
        RunInput, RunPurpose, RunSpec, SecretValue, StreamFailure, StreamFailureKind, TurnFailure,
    };
    use serde_json::json;
    use std::collections::BTreeSet;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use testkit::fake_ai_cli::{
        FakeAiMode, FakeAiScenario, PreparedFakeAiCli, ReplayScenario, ReplayTurn, TurnStop,
    };

    static COUNTER: AtomicU64 = AtomicU64::new(1_u64);

    const PREFLIGHT_RESULT: &str =
        r#"{"type":"result","subtype":"success","is_error":false,"num_turns":0}"#;
    const ANSWER_TEXT: &str = r#"{"type":"assistant","message":{"model":"claude-opus-5-5","content":[{"type":"text","text":"답"}]}}"#;
    const SUCCESS_RESULT: &str =
        r#"{"type":"result","subtype":"success","is_error":false,"num_turns":1}"#;

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(label: &str) -> Self {
            let seq = COUNTER.fetch_add(1_u64, Ordering::Relaxed);
            let exe = testkit::test_executable().expect("exe");
            let target_dir = exe
                .ancestors()
                .find(|dir| dir.file_name().and_then(|name| name.to_str()) == Some("target"))
                .expect("target dir");
            let path = target_dir
                .join("ai-claude-run-end-tmp")
                .join(format!("{label}-{}-{seq}", std::process::id()));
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

    fn init_line() -> String {
        json!({
            "type": "system",
            "subtype": "init",
            "tools": ["mcp__app__get_portfolio"],
            "mcp_servers": [{"name": "app", "status": "connected"}],
            "model": "claude-opus-5-5",
            "permissionMode": "dontAsk",
            "slash_commands": [],
            "skills": [],
            "plugins": ["cc-plugin-privacy"],
            "apiKeySource": "none",
            "claude_code_version": "2.1.322"
        })
        .to_string()
    }

    fn scenario(turn_lines: &[&str], exit_code: u8) -> FakeAiScenario {
        FakeAiScenario {
            mode: FakeAiMode::Replay(ReplayScenario {
                immediate_lines: Vec::new(),
                turns: vec![
                    ReplayTurn {
                        stdout_lines: vec![init_line(), String::from(PREFLIGHT_RESULT)],
                        stderr_lines: Vec::new(),
                        stop_after: TurnStop::Continue,
                    },
                    ReplayTurn {
                        stdout_lines: turn_lines.iter().map(|line| String::from(*line)).collect(),
                        stderr_lines: Vec::new(),
                        stop_after: TurnStop::Terminate,
                    },
                ],
                final_stderr_lines: Vec::new(),
                trailing_without_newline: None,
                exit_code,
            }),
            capture_path: None,
        }
    }

    fn config_for(executable: PathBuf, dir: &Path, label: &str) -> ClaudeCodeConfig {
        let bridge = McpBridgeConfig::try_new(
            String::from("app"),
            PathBuf::from("/usr/bin/true"),
            Vec::new(),
        )
        .expect("bridge");
        ClaudeCodeConfig::new(
            executable,
            dir.join(format!("work-{label}")),
            String::from("app"),
            BTreeSet::from([String::from("mcp__app__get_portfolio")]),
            BTreeSet::from([String::from("cc-plugin-privacy")]),
        )
        .expect("config")
        .with_allowed_cli_versions(BTreeSet::from([String::from("2.1.322")]))
        .with_host_environment(HostEnvironment::new_clean(
            String::from("/tmp/fake-home"),
            String::from("/usr/bin:/bin"),
            String::from("testuser"),
            Some(String::from("testuser")),
            String::from("/tmp"),
        ))
        .with_mcp_bridge(bridge, SecretValue::new(b"test-token-value".to_vec()))
    }

    fn replay_provider(dir: &Path, label: &str, scenario: &FakeAiScenario) -> ClaudeCodeProvider {
        let prepared = PreparedFakeAiCli::prepare(dir, label, scenario).expect("prepare");
        ClaudeCodeProvider::new(config_for(
            prepared.executable_path().to_path_buf(),
            dir,
            label,
        ))
    }

    fn spec(id: &str) -> RunSpec {
        RunSpec::new(
            AiRunId::try_new(id).expect("run id"),
            RunInput::Analysis(AnalysisPrompt::try_new("hi").expect("prompt")),
            ModelSelection::Default,
            ReasoningEffort::Medium,
            RunPurpose::Chat,
        )
    }

    fn run_async<F: Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime")
            .block_on(future)
    }

    async fn drain_all<S: AiEventStream>(stream: &mut S) -> Result<Vec<AiEvent>, InformationError> {
        let mut events = Vec::new();
        loop {
            match stream.next().await? {
                Some(event) => events.push(event),
                None => return Ok(events),
            }
        }
    }

    async fn ended_with(label: &str, turn_lines: &[&str], exit_code: u8) -> Option<StreamFailure> {
        let dir = TempDirGuard::new(label);
        let provider = replay_provider(dir.path(), label, &scenario(turn_lines, exit_code));
        let mut stream = provider
            .run(spec(&format!("run-{label}")))
            .await
            .expect("run");
        assert_eq!(
            stream.next().await.expect("first"),
            Some(AiEvent::IsolationChecked(IsolationCheck::Passed))
        );
        assert_eq!(
            drain_all(&mut stream).await,
            Err(InformationError::Unavailable(ResetTime::NotProvided)),
            "{label}: 사용자에게 가는 분류는 그대로 제공자 사용 불가다"
        );
        stream.stream_failure()
    }

    fn turn_failed(kind: TurnFailure) -> StreamFailure {
        StreamFailure::new(StreamFailureKind::TurnFailed(kind))
    }

    #[test]
    fn a_login_error_turn_is_diagnosed_as_authentication() {
        run_async(async {
            let synthetic = r#"{"type":"assistant","error":"authentication_failed","message":{"model":"<synthetic>","content":[{"type":"text","text":"Invalid API key · Please run /login"}]}}"#;
            let result = r#"{"type":"result","subtype":"success","is_error":true,"api_error_status":401,"terminal_reason":"api_error"}"#;
            assert_eq!(
                ended_with("auth", &[synthetic, result], 1_u8).await,
                Some(turn_failed(TurnFailure::Authentication))
            );
        });
    }

    #[test]
    fn failed_results_are_classified_by_status_text_and_subtype() {
        run_async(async {
            let overloaded =
                r#"{"type":"result","subtype":"success","is_error":true,"api_error_status":529}"#;
            assert_eq!(
                ended_with("overloaded", &[overloaded], 1_u8).await,
                Some(turn_failed(TurnFailure::Overloaded))
            );
            let billing = r#"{"type":"result","subtype":"success","is_error":true,"result":"Credit balance is too low"}"#;
            assert_eq!(
                ended_with("billing", &[billing], 1_u8).await,
                Some(turn_failed(TurnFailure::Billing))
            );
            let max_turns =
                r#"{"type":"result","subtype":"error_max_turns","is_error":true,"num_turns":9}"#;
            assert_eq!(
                ended_with("max-turns", &[ANSWER_TEXT, max_turns], 1_u8).await,
                Some(turn_failed(TurnFailure::MaxTurns))
            );
            let execution =
                r#"{"type":"result","subtype":"error_during_execution","is_error":true}"#;
            assert_eq!(
                ended_with("execution", &[execution], 1_u8).await,
                Some(turn_failed(TurnFailure::ExecutionError))
            );
            let unknown = r#"{"type":"result","subtype":"success","is_error":true}"#;
            assert_eq!(
                ended_with("unknown", &[unknown], 1_u8).await,
                Some(turn_failed(TurnFailure::Other))
            );
        });
    }

    #[test]
    fn a_nonzero_exit_without_a_failed_turn_keeps_its_exit_code() {
        run_async(async {
            assert_eq!(
                ended_with("after-success", &[ANSWER_TEXT, SUCCESS_RESULT], 2_u8).await,
                Some(StreamFailure::new(StreamFailureKind::ProcessEnded(
                    ProcessEnd::Code(ProcessExitCode::new(2_i32))
                )))
            );
            assert_eq!(
                ended_with("no-result", &[ANSWER_TEXT], 3_u8).await,
                Some(StreamFailure::new(StreamFailureKind::ProcessEnded(
                    ProcessEnd::Code(ProcessExitCode::new(3_i32))
                ))),
                "결과 줄 없이 끝난 실행은 종료 코드로 남는다"
            );
        });
    }

    #[test]
    fn a_failed_turn_with_a_clean_exit_still_ends_normally() {
        run_async(async {
            let dir = TempDirGuard::new("clean-exit");
            let unknown = r#"{"type":"result","subtype":"success","is_error":true}"#;
            let provider = replay_provider(dir.path(), "clean-exit", &scenario(&[unknown], 0_u8));
            let mut stream = provider.run(spec("run-clean-exit")).await.expect("run");
            drain_all(&mut stream).await.expect("정상 종료");
            assert_eq!(stream.stream_failure(), None);
        });
    }

    fn write_lingering_cli(path: &Path) {
        let body = format!(
            "#!/bin/sh\nread -r _first\nprintf '%s\\n' '{init}'\nprintf '%s\\n' '{preflight}'\nread -r _second\nprintf '%s\\n' '{answer}'\nprintf '%s\\n' '{result}'\nexec 1>&-\n/bin/sleep 5\nexit 1\n",
            init = init_line(),
            preflight = PREFLIGHT_RESULT,
            answer = ANSWER_TEXT,
            result = SUCCESS_RESULT,
        );
        fs::write(path, body).expect("write script");
        fs::set_permissions(path, fs::Permissions::from_mode(0o700_u32)).expect("chmod");
    }

    #[test]
    fn a_cli_that_lingers_after_a_successful_answer_is_not_reported_as_failed() {
        run_async(async {
            let dir = TempDirGuard::new("linger");
            let cli = dir.path().join("lingering-claude");
            write_lingering_cli(&cli);
            let provider = ClaudeCodeProvider::new(config_for(cli, dir.path(), "linger"));
            let mut stream = provider.run(spec("run-linger")).await.expect("run");
            let events = drain_all(&mut stream)
                .await
                .expect("답을 다 받은 뒤 늦게 끝나는 CLI는 실패가 아니다");
            assert!(
                events.contains(&AiEvent::TextDelta(
                    domain::UntrustedText::try_new("답").expect("text")
                )),
                "답 본문이 전달된다: {events:?}"
            );
            assert_eq!(stream.stream_failure(), None);
        });
    }
}
