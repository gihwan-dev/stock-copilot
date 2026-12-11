#[cfg(test)]
mod tests {
    use ai_claude_code::{
        ClaudeCodeConfig, ClaudeCodeProvider, ClaudeEventDecoder, HostEnvironment,
        IsolationExpectation, McpBridgeConfig, STRUCTURED_OUTPUT_TOOL, StreamDecodeError,
        StreamOrderError, StructuredOutputTool, decode_stream_text,
    };
    use application::{
        AiEvent, AiEventStream, AiProvider, AiRunId, AnalysisPrompt, InformationError,
        IsolationCheck, IsolationFailure, ModelSelection, ReasoningEffort, ReplyShape, RunInput,
        RunKind, RunPurpose, RunSpec, SecretValue,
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
    const CLI_VERSION: &str = "2.1.337";
    const PORTFOLIO_TOOL: &str = "mcp__app__get_portfolio";
    const BRIEFING_SCHEMA: &str =
        r#"{"type":"object","properties":{"instruments":{"type":"array"}}}"#;
    const COLLECTION_SCHEMA: &str = r#"{"type":"object","properties":{"a":{"type":"string"}},"required":["a"],"additionalProperties":false}"#;

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(label: &str) -> Self {
            let seq = COUNTER.fetch_add(1_u64, Ordering::Relaxed);
            let path = PathBuf::from("/tmp")
                .join(format!("sc-so227-{}-{seq}-{label}", std::process::id()));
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

    fn init_line(tools: &[&str], mcp_servers: &Value) -> String {
        json!({
            "type": "system",
            "subtype": "init",
            "tools": tools,
            "mcp_servers": mcp_servers,
            "model": "claude-opus-5-5",
            "permissionMode": "dontAsk",
            "slash_commands": [],
            "skills": [],
            "plugins": ["cc-plugin-privacy"],
            "apiKeySource": "none",
            "claude_code_version": CLI_VERSION
        })
        .to_string()
    }

    fn collection_init_with_schema() -> String {
        init_line(&["StructuredOutput", "WebSearch"], &json!([]))
    }

    fn collection_init_without_schema() -> String {
        init_line(&["WebSearch"], &json!([]))
    }

    fn analysis_init(tools: &[&str]) -> String {
        init_line(tools, &json!([{"name": "app", "status": "connected"}]))
    }

    fn structured_tool_use(id: &str) -> String {
        json!({
            "type": "assistant",
            "message": {
                "model": "claude-opus-5-5",
                "content": [{
                    "type": "tool_use",
                    "id": id,
                    "name": "StructuredOutput",
                    "input": {"instruments": []}
                }]
            }
        })
        .to_string()
    }

    fn tool_use(id: &str, name: &str) -> String {
        json!({
            "type": "assistant",
            "message": {
                "model": "claude-opus-5-5",
                "content": [{"type": "tool_use", "id": id, "name": name, "input": {}}]
            }
        })
        .to_string()
    }

    fn structured_tool_result(id: &str) -> String {
        json!({
            "type": "user",
            "message": {
                "role": "user",
                "content": [{
                    "type": "tool_result",
                    "tool_use_id": id,
                    "content": "Structured output provided successfully"
                }]
            }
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

    fn versions() -> BTreeSet<String> {
        BTreeSet::from([String::from(CLI_VERSION)])
    }

    fn collection_expectation() -> IsolationExpectation {
        IsolationExpectation::new(
            RunKind::Collection,
            BTreeSet::from([String::from("WebSearch")]),
            None,
            BTreeSet::from([String::from("cc-plugin-privacy")]),
            Some(versions()),
        )
    }

    fn analysis_expectation() -> IsolationExpectation {
        IsolationExpectation::new(
            RunKind::Analysis,
            BTreeSet::from([String::from(PORTFOLIO_TOOL)]),
            Some(String::from("app")),
            BTreeSet::from([String::from("cc-plugin-privacy")]),
            Some(versions()),
        )
    }

    fn first_check(expectation: IsolationExpectation, lines: &[String]) -> Option<IsolationCheck> {
        let raw = lines.join("\n");
        match decode_stream_text(expectation, &raw) {
            Ok(events) => events.into_iter().find_map(|event| match event {
                AiEvent::IsolationChecked(check) => Some(check),
                AiEvent::TextDelta(_)
                | AiEvent::ToolCall { .. }
                | AiEvent::WebSearch { .. }
                | AiEvent::TokenUsage(_)
                | AiEvent::Quota(_)
                | AiEvent::RateLimited { .. }
                | AiEvent::ModelRerouted(_)
                | AiEvent::ActualModel(_)
                | AiEvent::McpUnavailable
                | AiEvent::Unknown(_) => None,
            }),
            Err(_) => None,
        }
    }

    const REJECTED_TOOLS: Option<IsolationCheck> =
        Some(IsolationCheck::Rejected(IsolationFailure::Tools));

    #[test]
    fn expectation_refuses_the_structured_output_tool_until_a_schema_is_attached() {
        let refused = collection_expectation();
        assert_eq!(refused.structured_output(), StructuredOutputTool::Refused);
        let allowed = collection_expectation().with_structured_output();
        assert_eq!(allowed.structured_output(), StructuredOutputTool::Allowed);
        assert_eq!(allowed.expected_tools(), refused.expected_tools());
        assert_eq!(STRUCTURED_OUTPUT_TOOL, "StructuredOutput");
    }

    #[test]
    fn recorded_cli_2_1_337_schema_init_is_rejected_as_tools_without_the_schema_allowance() {
        let lines = vec![collection_init_with_schema()];
        assert_eq!(
            first_check(collection_expectation(), &lines),
            REJECTED_TOOLS
        );
    }

    #[test]
    fn recorded_cli_2_1_337_schema_init_passes_when_the_run_attaches_a_schema() {
        let lines = vec![collection_init_with_schema()];
        assert_eq!(
            first_check(collection_expectation().with_structured_output(), &lines),
            Some(IsolationCheck::Passed)
        );
    }

    #[test]
    fn schema_runs_still_pass_on_clis_that_do_not_list_the_structured_output_tool() {
        let lines = vec![collection_init_without_schema()];
        assert_eq!(
            first_check(collection_expectation().with_structured_output(), &lines),
            Some(IsolationCheck::Passed)
        );
        assert_eq!(
            first_check(collection_expectation(), &lines),
            Some(IsolationCheck::Passed)
        );
    }

    #[test]
    fn the_schema_allowance_admits_no_other_extra_tool_and_no_duplicate() {
        for tools in [
            vec!["StructuredOutput", "WebSearch", "Bash"],
            vec!["StructuredOutput", "WebSearch", "StructuredOutput"],
            vec!["StructuredOutput"],
            vec!["WebSearch", "WebFetch"],
        ] {
            let lines = vec![init_line(&tools, &json!([]))];
            assert_eq!(
                first_check(collection_expectation().with_structured_output(), &lines),
                REJECTED_TOOLS,
                "{tools:?}"
            );
        }
    }

    #[test]
    fn analysis_schema_init_passes_only_with_the_allowance() {
        let lines = vec![analysis_init(&[PORTFOLIO_TOOL, "StructuredOutput"])];
        assert_eq!(first_check(analysis_expectation(), &lines), REJECTED_TOOLS);
        assert_eq!(
            first_check(analysis_expectation().with_structured_output(), &lines),
            Some(IsolationCheck::Passed)
        );
        let missing_mcp_tool = vec![analysis_init(&["StructuredOutput"])];
        assert_eq!(
            first_check(
                analysis_expectation().with_structured_output(),
                &missing_mcp_tool
            ),
            REJECTED_TOOLS
        );
    }

    #[test]
    fn structured_output_call_is_absorbed_only_when_allowed() {
        let lines = [
            analysis_init(&[PORTFOLIO_TOOL, "StructuredOutput"]),
            structured_tool_use("toolu_so"),
            structured_tool_result("toolu_so"),
            result_line(Some(json!({"instruments": []}))),
        ];
        let raw = lines.join("\n");
        let events = decode_stream_text(analysis_expectation().with_structured_output(), &raw)
            .expect("allowed decode");
        assert_eq!(
            events.first(),
            Some(&AiEvent::IsolationChecked(IsolationCheck::Passed))
        );
        assert!(
            !events.iter().any(|event| match event {
                AiEvent::ToolCall { .. } => true,
                AiEvent::IsolationChecked(_)
                | AiEvent::TextDelta(_)
                | AiEvent::WebSearch { .. }
                | AiEvent::TokenUsage(_)
                | AiEvent::Quota(_)
                | AiEvent::RateLimited { .. }
                | AiEvent::ModelRerouted(_)
                | AiEvent::ActualModel(_)
                | AiEvent::McpUnavailable
                | AiEvent::Unknown(_) => false,
            }),
            "{events:?}"
        );

        let refused_lines = [
            analysis_init(&[PORTFOLIO_TOOL]),
            structured_tool_use("toolu_so"),
            structured_tool_result("toolu_so"),
            result_line(Some(json!({"instruments": []}))),
        ];
        assert_eq!(
            decode_stream_text(analysis_expectation(), &refused_lines.join("\n")),
            Err(StreamDecodeError::Order(
                StreamOrderError::IsolationRegressed(IsolationFailure::Tools)
            ))
        );
    }

    #[test]
    fn the_allowance_does_not_open_other_builtin_tool_calls() {
        let lines = [
            analysis_init(&[PORTFOLIO_TOOL, "StructuredOutput"]),
            tool_use("toolu_bash", "Bash"),
        ];
        assert_eq!(
            decode_stream_text(
                analysis_expectation().with_structured_output(),
                &lines.join("\n")
            ),
            Err(StreamDecodeError::Order(
                StreamOrderError::IsolationRegressed(IsolationFailure::Tools)
            ))
        );
    }

    #[test]
    fn a_repeated_structured_output_call_id_is_refused() {
        let lines = [
            analysis_init(&[PORTFOLIO_TOOL, "StructuredOutput"]),
            structured_tool_use("toolu_so"),
            structured_tool_use("toolu_so"),
        ];
        assert_eq!(
            decode_stream_text(
                analysis_expectation().with_structured_output(),
                &lines.join("\n")
            ),
            Err(StreamDecodeError::Order(
                StreamOrderError::DuplicateToolCallId
            ))
        );
    }

    fn turn(lines: Vec<String>) -> ReplayTurn {
        ReplayTurn {
            stdout_lines: lines,
            stderr_lines: Vec::new(),
            stop_after: TurnStop::Continue,
        }
    }

    fn preflight_turn(init: String) -> ReplayTurn {
        turn(vec![
            init,
            json!({"type": "result", "subtype": "success", "is_error": false, "num_turns": 0_i32})
                .to_string(),
        ])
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

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Schemas {
        Attached,
        Absent,
    }

    fn provider(executable: PathBuf, root: &Path, schemas: Schemas) -> ClaudeCodeProvider {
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
            BTreeSet::from([String::from(PORTFOLIO_TOOL)]),
            BTreeSet::from([String::from("cc-plugin-privacy")]),
        )
        .expect("config")
        .with_allowed_cli_versions(BTreeSet::from([String::from(CLI_VERSION)]))
        .with_host_environment(HostEnvironment::new_clean(
            String::from("/tmp/fake-home"),
            String::from("/usr/bin:/bin"),
            String::from("testuser"),
            Some(String::from("testuser")),
            String::from("/tmp"),
        ))
        .with_mcp_bridge(bridge, SecretValue::new(b"so227-token-value".to_vec()))
        .with_cli_projects_dir(root.join("projects"));
        let configured = match schemas {
            Schemas::Attached => config
                .with_briefing_json_schema(String::from(BRIEFING_SCHEMA))
                .with_collection_json_schema(String::from(COLLECTION_SCHEMA)),
            Schemas::Absent => config,
        };
        ClaudeCodeProvider::new(configured)
    }

    fn briefing_spec(id: &str, shape: ReplyShape) -> RunSpec {
        RunSpec::new(
            AiRunId::try_new(id).expect("run id"),
            RunInput::Analysis(AnalysisPrompt::try_new("check portfolio").expect("prompt")),
            ModelSelection::Default,
            ReasoningEffort::Medium,
            RunPurpose::MorningBriefing,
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

    async fn briefing_events(
        label: &str,
        shape: ReplyShape,
    ) -> Result<Vec<AiEvent>, InformationError> {
        let dir = TempDirGuard::new(label);
        let init = analysis_init(&[PORTFOLIO_TOOL, "StructuredOutput"]);
        let output = json!({"instruments": []});
        let prepared = PreparedFakeAiCli::prepare(
            dir.path(),
            label,
            &scenario(vec![
                preflight_turn(init),
                turn(vec![
                    structured_tool_use("toolu_so"),
                    structured_tool_result("toolu_so"),
                    result_line(Some(output)),
                ]),
            ]),
        )
        .expect("prepare");
        let provider = provider(
            prepared.executable_path().to_path_buf(),
            dir.path(),
            Schemas::Attached,
        );
        let mut stream = provider.run(briefing_spec(label, shape)).await?;
        tokio::time::timeout(RUN_TIMEOUT, drain(&mut stream))
            .await
            .expect("끝난다")
    }

    #[test]
    fn briefing_run_on_cli_2_1_337_replies_with_the_structured_output() {
        run_async(async {
            let events = briefing_events("so-briefing", ReplyShape::BriefingDigest)
                .await
                .expect("briefing stream");
            assert_eq!(
                events.first(),
                Some(&AiEvent::IsolationChecked(IsolationCheck::Passed))
            );
            assert_eq!(texts(&events), vec![json!({"instruments": []}).to_string()]);
        });
    }

    #[test]
    fn free_reply_run_without_a_schema_still_rejects_the_structured_output_tool() {
        run_async(async {
            let outcome = briefing_events("so-free", ReplyShape::Free).await;
            let rejected = outcome.as_ref().is_ok_and(|events| {
                events.contains(&AiEvent::IsolationChecked(IsolationCheck::Rejected(
                    IsolationFailure::Tools,
                )))
            });
            assert!(rejected, "{outcome:?}");
            assert!(
                outcome
                    .as_ref()
                    .is_ok_and(|events| texts(events).is_empty()),
                "{outcome:?}"
            );
        });
    }

    async fn collection_probe(label: &str, init: String, schemas: Schemas) -> IsolationCheck {
        let dir = TempDirGuard::new(label);
        let prepared =
            PreparedFakeAiCli::prepare(dir.path(), label, &scenario(vec![preflight_turn(init)]))
                .expect("prepare");
        let provider = provider(
            prepared.executable_path().to_path_buf(),
            dir.path(),
            schemas,
        );
        tokio::time::timeout(RUN_TIMEOUT, provider.verify_isolation(RunKind::Collection))
            .await
            .expect("끝난다")
            .expect("probe")
    }

    #[test]
    fn collection_gate_probe_on_cli_2_1_337_passes_with_the_collection_schema() {
        run_async(async {
            assert_eq!(
                collection_probe(
                    "so-probe-schema",
                    collection_init_with_schema(),
                    Schemas::Attached
                )
                .await,
                IsolationCheck::Passed
            );
            assert_eq!(
                collection_probe(
                    "so-probe-old-cli",
                    collection_init_without_schema(),
                    Schemas::Attached
                )
                .await,
                IsolationCheck::Passed
            );
        });
    }

    #[test]
    fn collection_gate_probe_without_a_schema_rejects_the_structured_output_tool() {
        run_async(async {
            assert_eq!(
                collection_probe(
                    "so-probe-noschema",
                    collection_init_with_schema(),
                    Schemas::Absent
                )
                .await,
                IsolationCheck::Rejected(IsolationFailure::Tools)
            );
        });
    }

    const MEASURED_TOOL_USE: &str = r#"{"type":"assistant","message":{"model":"claude-opus-5-5","content":[{"type":"tool_use","name":"StructuredOutput","id":"toolu_01measured","input":{"a":"ok"}}]}}"#;
    const MEASURED_TOOL_RESULT: &str = r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"toolu_01measured","content":"Structured output provided successfully"}]}}"#;
    const MEASURED_RESULT: &str =
        r#"{"type":"result","subtype":"success","is_error":false,"structured_output":{"a":"ok"}}"#;

    fn measured_stream() -> Vec<String> {
        vec![
            collection_init_with_schema(),
            String::from(MEASURED_TOOL_USE),
            String::from(MEASURED_TOOL_RESULT),
            String::from(MEASURED_RESULT),
        ]
    }

    #[test]
    fn recorded_cli_2_1_337_structured_output_stream_is_absorbed_and_its_output_kept() {
        let mut decoder =
            ClaudeEventDecoder::new(collection_expectation().with_structured_output());
        let mut events = Vec::new();
        for line in measured_stream() {
            events.extend(decoder.decode_line(&line).expect("measured line decodes"));
        }
        assert_eq!(
            events.first(),
            Some(&AiEvent::IsolationChecked(IsolationCheck::Passed))
        );
        let surfaced: Vec<&AiEvent> = events
            .iter()
            .filter(|event| match event {
                AiEvent::ToolCall { .. } | AiEvent::WebSearch { .. } | AiEvent::Unknown(_) => true,
                AiEvent::IsolationChecked(_)
                | AiEvent::TextDelta(_)
                | AiEvent::TokenUsage(_)
                | AiEvent::Quota(_)
                | AiEvent::RateLimited { .. }
                | AiEvent::ModelRerouted(_)
                | AiEvent::ActualModel(_)
                | AiEvent::McpUnavailable => false,
            })
            .collect();
        assert_eq!(surfaced, Vec::<&AiEvent>::new());
        assert_eq!(decoder.last_structured_output(), Some(&json!({"a": "ok"})));
        assert_eq!(decoder.finish(), Ok(()));
    }

    #[test]
    fn recorded_cli_2_1_337_structured_output_stream_is_refused_without_a_schema() {
        let lines = measured_stream();
        let init_only = collection_init_with_schema();
        assert_eq!(
            decode_stream_text(collection_expectation(), &init_only),
            Ok(vec![AiEvent::IsolationChecked(IsolationCheck::Rejected(
                IsolationFailure::Tools
            ))])
        );
        assert_eq!(
            decode_stream_text(collection_expectation(), &lines.join("\n")),
            Err(StreamDecodeError::Order(
                StreamOrderError::EventAfterRejection
            ))
        );
        let after_passed_init = [
            collection_init_without_schema(),
            String::from(MEASURED_TOOL_USE),
        ];
        assert_eq!(
            decode_stream_text(collection_expectation(), &after_passed_init.join("\n")),
            Err(StreamDecodeError::Order(
                StreamOrderError::IsolationRegressed(IsolationFailure::Tools)
            ))
        );
    }
}
