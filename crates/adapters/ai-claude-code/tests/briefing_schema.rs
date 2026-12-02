#[cfg(test)]
mod tests {
    use ai_claude_code::{ClaudeCodeConfig, ClaudeCodeProvider, HostEnvironment, McpBridgeConfig};
    use application::{
        AiEvent, AiEventStream, AiProvider, AiRunId, AnalysisPrompt, InformationError,
        ModelSelection, ReasoningEffort, ReplyShape, RunInput, RunPurpose, RunSpec, SecretValue,
    };
    use serde_json::{Value, json};
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;
    use testkit::fake_ai_cli::{
        FakeAiMode, FakeAiScenario, PreparedFakeAiCli, ReplayScenario, ReplayTurn, TurnStop,
    };

    static COUNTER: AtomicU64 = AtomicU64::new(1_u64);
    const RUN_TIMEOUT: Duration = Duration::from_secs(20);
    const SCHEMA: &str = r#"{"type":"object","properties":{"instruments":{"type":"array"}}}"#;

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(label: &str) -> Self {
            let seq = COUNTER.fetch_add(1_u64, Ordering::Relaxed);
            let path =
                PathBuf::from("/tmp").join(format!("sc-ai17-{}-{seq}-{label}", std::process::id()));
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

    fn run_async<F: Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime")
            .block_on(future)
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

    fn turn(lines: Vec<String>) -> ReplayTurn {
        ReplayTurn {
            stdout_lines: lines,
            stderr_lines: Vec::new(),
            stop_after: TurnStop::Continue,
        }
    }

    fn preflight_turn() -> ReplayTurn {
        turn(vec![
            init_line(),
            json!({"type": "result", "subtype": "success", "is_error": false, "num_turns": 0_i32})
                .to_string(),
        ])
    }

    fn text_line(text: &str) -> String {
        json!({
            "type": "assistant",
            "message": {"model": "claude-opus-5-5", "content": [{"type": "text", "text": text}]}
        })
        .to_string()
    }

    fn result_line(output: Option<Value>) -> String {
        let mut line =
            json!({"type": "result", "subtype": "success", "is_error": false, "num_turns": 1_i32});
        if let (Some(value), Some(object)) = (output, line.as_object_mut()) {
            object.insert(String::from("structured_output"), value);
        }
        line.to_string()
    }

    fn scenario(turns: Vec<ReplayTurn>) -> FakeAiScenario {
        FakeAiScenario {
            mode: FakeAiMode::Replay(ReplayScenario {
                immediate_lines: Vec::new(),
                turns,
                final_stderr_lines: Vec::new(),
                trailing_without_newline: None,
                exit_code: 0_u8,
            }),
            capture_path: None,
        }
    }

    fn provider(executable: PathBuf, root: &Path) -> ClaudeCodeProvider {
        let bridge = McpBridgeConfig::try_new(
            String::from("app"),
            PathBuf::from("/usr/bin/true"),
            Vec::new(),
        )
        .expect("bridge");
        let config = ClaudeCodeConfig::new(
            executable,
            root.join("work"),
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
        .with_mcp_bridge(bridge, SecretValue::new(b"schema-token-value".to_vec()))
        .with_briefing_json_schema(String::from(SCHEMA))
        .with_cli_projects_dir(root.join("projects"));
        ClaudeCodeProvider::new(config)
    }

    fn spec(id: &str, purpose: RunPurpose, shape: ReplyShape) -> RunSpec {
        RunSpec::new(
            AiRunId::try_new(id).expect("run id"),
            RunInput::Analysis(AnalysisPrompt::try_new("check portfolio").expect("prompt")),
            ModelSelection::Default,
            ReasoningEffort::Medium,
            purpose,
        )
        .with_reply_shape(shape)
    }

    async fn drain<S: AiEventStream>(stream: &mut S) -> Result<Vec<AiEvent>, InformationError> {
        let mut events = Vec::new();
        while let Some(event) = stream.next().await? {
            events.push(event);
        }
        Ok(events)
    }

    fn texts(events: &[AiEvent]) -> Vec<String> {
        events
            .iter()
            .filter_map(|event| match event {
                AiEvent::TextDelta(text) => Some(String::from(text.as_untrusted_str())),
                AiEvent::IsolationChecked(_)
                | AiEvent::ToolCall { .. }
                | AiEvent::WebSearch { .. }
                | AiEvent::TokenUsage(_)
                | AiEvent::Quota(_)
                | AiEvent::RateLimited { .. }
                | AiEvent::ModelRerouted(_)
                | AiEvent::ActualModel(_)
                | AiEvent::McpUnavailable
                | AiEvent::Unknown(_) => None,
            })
            .collect()
    }

    struct Replayed {
        texts: Vec<String>,
        argv: Vec<String>,
    }

    async fn replay(
        label: &str,
        purpose: RunPurpose,
        shape: ReplyShape,
        answer: Vec<String>,
    ) -> Replayed {
        let dir = TempDirGuard::new(label);
        let prepared = PreparedFakeAiCli::prepare(
            dir.path(),
            label,
            &scenario(vec![preflight_turn(), turn(answer)]),
        )
        .expect("prepare");
        let provider = provider(prepared.executable_path().to_path_buf(), dir.path());
        let mut stream = provider
            .run(spec(label, purpose, shape))
            .await
            .expect("run");
        let events = tokio::time::timeout(RUN_TIMEOUT, drain(&mut stream))
            .await
            .expect("끝난다")
            .expect("stream");
        Replayed {
            texts: texts(&events),
            argv: prepared
                .read_invocations()
                .expect("invocations")
                .first()
                .expect("one")
                .argv
                .clone(),
        }
    }

    fn schema_arg(argv: &[String]) -> Option<&str> {
        argv.iter()
            .position(|arg| arg == "--json-schema")
            .and_then(|index| argv.get(index.saturating_add(1)))
            .map(String::as_str)
    }

    #[test]
    fn briefing_runs_pass_the_schema_and_reply_with_the_structured_output_only() {
        run_async(async {
            for (label, purpose) in [
                ("schema-morning", RunPurpose::MorningBriefing),
                ("schema-closing", RunPurpose::ClosingReview),
                ("schema-us", RunPurpose::UsMarketCheck),
            ] {
                let output = json!({"instruments": [], "market": []});
                let replayed = replay(
                    label,
                    purpose,
                    ReplyShape::BriefingDigest,
                    vec![
                        text_line("설명을 덧붙인 글"),
                        result_line(Some(output.clone())),
                    ],
                )
                .await;
                assert_eq!(schema_arg(&replayed.argv), Some(SCHEMA), "{label}");
                assert_eq!(replayed.texts, vec![output.to_string()], "{label}");
            }
        });
    }

    #[test]
    fn briefing_runs_without_structured_output_fall_back_to_the_written_text() {
        run_async(async {
            let replayed = replay(
                "schema-fallback",
                RunPurpose::ClosingReview,
                ReplyShape::BriefingDigest,
                vec![
                    text_line("{\"instruments\":[]"),
                    text_line("}"),
                    result_line(None),
                ],
            )
            .await;
            assert_eq!(replayed.texts, vec![String::from("{\"instruments\":[]}")]);
        });
    }

    #[test]
    fn free_text_runs_get_no_schema_even_for_briefing_purposes() {
        run_async(async {
            for (label, purpose) in [
                ("schema-chat", RunPurpose::Chat),
                ("schema-old-morning", RunPurpose::MorningBriefing),
                ("schema-old-closing", RunPurpose::ClosingReview),
                ("schema-old-us", RunPurpose::UsMarketCheck),
            ] {
                let replayed = replay(
                    label,
                    purpose,
                    ReplyShape::Free,
                    vec![
                        text_line("첫 글"),
                        result_line(Some(json!({"instruments": []}))),
                    ],
                )
                .await;
                assert_eq!(schema_arg(&replayed.argv), None, "{label}");
                assert_eq!(replayed.texts, vec![String::from("첫 글")], "{label}");
            }
        });
    }
}
