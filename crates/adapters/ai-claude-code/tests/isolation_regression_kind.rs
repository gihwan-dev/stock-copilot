#[cfg(test)]
mod tests {
    use ai_claude_code::{
        ClaudeCodeConfig, ClaudeCodeProvider, ClaudeEventDecoder, HostEnvironment,
        IsolationExpectation, McpBridgeConfig,
    };
    use application::{
        AiEvent, AiEventStream, AiProvider, AiRunId, AnalysisPrompt, InformationError,
        IsolationCheck, ModelSelection, ReasoningEffort, ResponseMismatch, RunInput, RunKind,
        RunPurpose, RunSpec, SecretValue, StreamFailure, StreamFailureKind,
    };
    use serde_json::json;
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use testkit::fake_ai_cli::{FakeAiMode, FakeAiScenario, PreparedFakeAiCli, ReplayScenario};

    static COUNTER: AtomicU64 = AtomicU64::new(1_u64);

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
                .join("ai-claude-isolation-reg-tmp")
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

    fn init_line(tools: &[&str]) -> String {
        json!({
            "type": "system",
            "subtype": "init",
            "tools": tools,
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

    fn provider(dir: &Path, label: &str, lines: Vec<String>) -> ClaudeCodeProvider {
        let scenario = FakeAiScenario {
            mode: FakeAiMode::Replay(ReplayScenario {
                immediate_lines: lines,
                turns: Vec::new(),
                final_stderr_lines: Vec::new(),
                trailing_without_newline: None,
                exit_code: 0_u8,
            }),
            capture_path: None,
        };
        let prepared = PreparedFakeAiCli::prepare(dir, label, &scenario).expect("prepare");
        let bridge = McpBridgeConfig::try_new(
            String::from("app"),
            PathBuf::from("/usr/bin/true"),
            Vec::new(),
        )
        .expect("bridge");
        let config = ClaudeCodeConfig::new(
            prepared.executable_path().to_path_buf(),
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
        .with_mcp_bridge(bridge, SecretValue::new(b"test-token-value".to_vec()));
        ClaudeCodeProvider::new(config)
    }

    fn run_async<F: Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime")
            .block_on(future)
    }

    #[test]
    fn a_later_init_that_widens_the_tools_is_reported_as_an_isolation_regression() {
        let mut decoder = ClaudeEventDecoder::new(IsolationExpectation::new(
            RunKind::Analysis,
            BTreeSet::from([String::from("mcp__app__get_portfolio")]),
            Some(String::from("app")),
            BTreeSet::from([String::from("cc-plugin-privacy")]),
            Some(BTreeSet::from([String::from("2.1.322")])),
        ));
        assert_eq!(
            decoder.decode_line(&init_line(&["mcp__app__get_portfolio"])),
            Ok(vec![AiEvent::IsolationChecked(IsolationCheck::Passed)]),
            "첫 초기화는 격리 통과한다"
        );
        let error = decoder
            .decode_line(&init_line(&["mcp__app__get_portfolio", "WebSearch"]))
            .expect_err("두 번째 초기화의 도구가 늘면 막는다");
        assert_eq!(
            error.failure(),
            StreamFailure::new(StreamFailureKind::IsolationRegressed),
            "실패 종류가 격리 퇴행으로 남아야 응용 계층이 안전 점검 실패로 가른다"
        );
        assert_eq!(
            error.to_information_error(),
            InformationError::InvalidResponse(ResponseMismatch::Validation),
            "어댑터의 오류 값 자체는 바뀌지 않는다"
        );
    }

    #[test]
    fn process_stream_records_isolation_regression_failure_on_widened_second_init() {
        run_async(async {
            let dir = TempDirGuard::new("regressed");
            let provider = provider(
                dir.path(),
                "fake-regressed",
                vec![
                    init_line(&["mcp__app__get_portfolio"]),
                    init_line(&["mcp__app__get_portfolio", "WebSearch"]),
                ],
            );
            let spec = RunSpec::new(
                AiRunId::try_new("run-regressed").expect("run id"),
                RunInput::Analysis(AnalysisPrompt::try_new("hi").expect("prompt")),
                ModelSelection::Default,
                ReasoningEffort::Medium,
                RunPurpose::Chat,
            );
            let mut stream = provider.run(spec).await.expect("run");
            assert_eq!(
                stream.next().await.expect("first"),
                Some(AiEvent::IsolationChecked(IsolationCheck::Passed)),
                "첫 초기화는 통과한다"
            );
            assert_eq!(
                stream.next().await,
                Err(InformationError::InvalidResponse(
                    ResponseMismatch::Validation
                )),
                "두 번째 초기화에서 도구가 늘면 검증 오류를 낸다"
            );
            assert_eq!(
                stream.stream_failure(),
                Some(StreamFailure::new(StreamFailureKind::IsolationRegressed)),
                "종단 간 스트림 실패 종류로 격리 퇴행이 남는다"
            );
        });
    }
}
