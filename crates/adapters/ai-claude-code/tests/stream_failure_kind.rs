#[cfg(test)]
mod tests {
    use ai_claude_code::{ClaudeCodeConfig, ClaudeCodeProvider, HostEnvironment, McpBridgeConfig};
    use application::{
        AiEvent, AiEventStream, AiProvider, AiRunId, AnalysisPrompt, InformationError,
        IsolationCheck, ModelSelection, ReasoningEffort, ResponseMismatch, RunInput, RunPurpose,
        RunSpec, SecretValue, StreamFailure, StreamFailureKind, StreamLineBytes,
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
                .join("ai-claude-stream-failure-tmp")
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

    fn valid_init_line() -> String {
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

    fn replay(immediate_lines: Vec<String>, trailing: Option<String>) -> FakeAiScenario {
        FakeAiScenario {
            mode: FakeAiMode::Replay(ReplayScenario {
                immediate_lines,
                turns: Vec::new(),
                final_stderr_lines: Vec::new(),
                trailing_without_newline: trailing,
                exit_code: 0_u8,
            }),
            capture_path: None,
        }
    }

    fn provider(dir: &Path, label: &str, scenario: &FakeAiScenario) -> ClaudeCodeProvider {
        let prepared = PreparedFakeAiCli::prepare(dir, label, scenario).expect("prepare");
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

    #[test]
    fn an_oversized_line_reports_its_full_byte_length_and_still_fails_as_schema() {
        run_async(async {
            let dir = TempDirGuard::new("oversized");
            let big = "x".repeat(101_910_usize);
            let provider = provider(
                dir.path(),
                "fake-big",
                &replay(vec![valid_init_line(), big], None),
            );
            let mut stream = provider.run(spec("run-big")).await.expect("run");
            assert_eq!(stream.stream_failure(), None, "시작 전에는 실패가 없다");
            assert_eq!(
                stream.next().await.expect("first"),
                Some(AiEvent::IsolationChecked(IsolationCheck::Passed))
            );
            assert_eq!(
                stream.next().await,
                Err(InformationError::InvalidResponse(ResponseMismatch::Schema)),
                "사용자에게 가는 분류는 그대로다"
            );
            assert_eq!(
                stream.stream_failure(),
                Some(
                    StreamFailure::new(StreamFailureKind::LineTooLong)
                        .with_line_bytes(StreamLineBytes::new(101_911_usize))
                ),
                "줄바꿈까지 센 줄 전체 바이트 수가 남는다"
            );
        });
    }

    #[test]
    fn a_broken_trailing_line_reports_malformed_json() {
        run_async(async {
            let dir = TempDirGuard::new("malformed");
            let provider = provider(
                dir.path(),
                "fake-mal",
                &replay(vec![valid_init_line()], Some(String::from("{broken"))),
            );
            let mut stream = provider.run(spec("run-mal")).await.expect("run");
            assert_eq!(
                stream.next().await.expect("first"),
                Some(AiEvent::IsolationChecked(IsolationCheck::Passed))
            );
            assert_eq!(
                stream.next().await,
                Err(InformationError::InvalidResponse(ResponseMismatch::Schema))
            );
            assert_eq!(
                stream.stream_failure(),
                Some(StreamFailure::new(StreamFailureKind::MalformedJson))
            );
        });
    }
}
