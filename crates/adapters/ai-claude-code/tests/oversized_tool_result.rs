#[cfg(test)]
mod tests {
    use ai_claude_code::{
        ClaudeCodeConfig, ClaudeCodeProvider, ClaudeEventDecoder, HostEnvironment,
        IsolationExpectation, MAX_STREAM_LINE_BYTES, MAX_TOOL_RESULT_LINE_BYTES, McpBridgeConfig,
        StreamDecodeError,
    };
    use application::{
        AiEvent, AiEventStream, AiProvider, AiRunId, AnalysisPrompt, InformationError,
        IsolationCheck, IsolationFailure, ModelSelection, ReasoningEffort, ResponseMismatch,
        RunInput, RunKind, RunPurpose, RunSpec, SecretValue, StreamFailure, StreamFailureKind,
        StreamLineBytes, ToolStatus,
    };
    use serde_json::{Value, json};
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use testkit::fake_ai_cli::{FakeAiMode, FakeAiScenario, PreparedFakeAiCli, ReplayScenario};

    const INIT: &str = r#"{"type":"system","subtype":"init","tools":["mcp__app__get_candles"],"mcp_servers":[{"name":"app","status":"connected"}],"model":"claude-opus-5-5","permissionMode":"dontAsk","slash_commands":[],"skills":[],"plugins":[{"name":"cc-plugin-privacy"}],"apiKeySource":"none","claude_code_version":"2.1.322"}"#;
    const REJECTED_INIT: &str = r#"{"type":"system","subtype":"init","tools":["mcp__app__get_candles","WebSearch"],"mcp_servers":[{"name":"app","status":"connected"}],"model":"claude-opus-5-5","permissionMode":"dontAsk","slash_commands":[],"skills":[],"plugins":[{"name":"cc-plugin-privacy"}],"apiKeySource":"none","claude_code_version":"2.1.322"}"#;
    const TOOL_USE: &str = r#"{"type":"assistant","message":{"model":"claude-opus-5-5","content":[{"type":"tool_use","id":"call_big","name":"mcp__app__get_candles","input":{"symbol":"263860"}}]}}"#;
    const FINAL_ASSISTANT: &str = r#"{"type":"assistant","message":{"model":"claude-opus-5-5","content":[{"type":"text","text":"완료"}]}}"#;
    const FINAL_RESULT: &str = r#"{"type":"result","subtype":"success","is_error":false}"#;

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
                .join("ai-claude-oversized-tmp")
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

    fn expectation() -> IsolationExpectation {
        IsolationExpectation::new(
            RunKind::Analysis,
            BTreeSet::from([String::from("mcp__app__get_candles")]),
            Some(String::from("app")),
            BTreeSet::from([String::from("cc-plugin-privacy")]),
            Some(BTreeSet::from([String::from("2.1.322")])),
        )
    }

    fn decoder() -> ClaudeEventDecoder {
        let mut decoder = ClaudeEventDecoder::new(expectation());
        assert_eq!(
            decoder.decode_line(INIT).expect("init"),
            vec![AiEvent::IsolationChecked(IsolationCheck::Passed)],
            "초기 격리 확인을 통과한다"
        );
        let _opened = decoder.decode_line(TOOL_USE).expect("tool use");
        decoder
    }

    fn tool_result_line(body: &str) -> String {
        tool_result_with_content(&json!([{"type": "text", "text": body}]), body)
    }

    fn tool_result_with_content(content: &Value, structured: &str) -> String {
        json!({
            "type": "user",
            "message": {"content": [{
                "type": "tool_result",
                "tool_use_id": "call_big",
                "content": content
            }]},
            "tool_use_result": {"structuredContent": {"items": structured}}
        })
        .to_string()
    }

    fn exact_tool_result_line(target_bytes: usize) -> String {
        let prefix = r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"call_big","content":""#;
        let suffix = r#""}]}}"#;
        let pad_len = target_bytes
            .saturating_sub(prefix.len())
            .saturating_sub(suffix.len());
        let line = format!("{prefix}{}{suffix}", "a".repeat(pad_len));
        assert_eq!(line.len(), target_bytes, "정확한 바이트 길이의 줄을 만든다");
        line
    }

    fn kept_succeeded_result(events: &[AiEvent]) -> Option<String> {
        events.iter().find_map(|event| match event {
            AiEvent::ToolCall {
                result,
                status: ToolStatus::Succeeded,
                ..
            } => Some(result.as_untrusted_str().to_owned()),
            AiEvent::IsolationChecked(_)
            | AiEvent::ToolCall {
                status: ToolStatus::Running | ToolStatus::Failed,
                ..
            }
            | AiEvent::TextDelta(_)
            | AiEvent::WebSearch { .. }
            | AiEvent::TokenUsage(_)
            | AiEvent::Quota(_)
            | AiEvent::RateLimited { .. }
            | AiEvent::ModelRerouted(_)
            | AiEvent::ActualModel(_)
            | AiEvent::McpUnavailable
            | AiEvent::Unknown(_) => None,
        })
    }

    fn contains_text_delta(events: &[AiEvent], expected: &str) -> bool {
        events.iter().any(|event| match event {
            AiEvent::TextDelta(text) => text.as_untrusted_str() == expected,
            AiEvent::IsolationChecked(_)
            | AiEvent::ToolCall { .. }
            | AiEvent::WebSearch { .. }
            | AiEvent::TokenUsage(_)
            | AiEvent::Quota(_)
            | AiEvent::RateLimited { .. }
            | AiEvent::ModelRerouted(_)
            | AiEvent::ActualModel(_)
            | AiEvent::McpUnavailable
            | AiEvent::Unknown(_) => false,
        })
    }

    async fn drain_to_error<S: AiEventStream>(stream: &mut S) -> Option<InformationError> {
        loop {
            match stream.next().await {
                Ok(Some(_event)) => {}
                Ok(None) => return None,
                Err(error) => return Some(error),
            }
        }
    }

    fn kept_result(events: &[AiEvent]) -> Option<(String, ToolStatus)> {
        events.iter().find_map(|event| match event {
            AiEvent::ToolCall { result, status, .. } => {
                Some((result.as_untrusted_str().to_owned(), *status))
            }
            AiEvent::IsolationChecked(_)
            | AiEvent::TextDelta(_)
            | AiEvent::WebSearch { .. }
            | AiEvent::TokenUsage(_)
            | AiEvent::Quota(_)
            | AiEvent::RateLimited { .. }
            | AiEvent::ModelRerouted(_)
            | AiEvent::ActualModel(_)
            | AiEvent::McpUnavailable
            | AiEvent::Unknown(_) => None,
        })
    }

    fn replay(immediate_lines: Vec<String>) -> FakeAiScenario {
        FakeAiScenario {
            mode: FakeAiMode::Replay(ReplayScenario {
                immediate_lines,
                turns: Vec::new(),
                final_stderr_lines: Vec::new(),
                trailing_without_newline: None,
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
            BTreeSet::from([String::from("mcp__app__get_candles")]),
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
    fn a_tool_result_line_past_the_relay_limit_is_kept_with_its_body_cut_on_a_character() {
        let body = "가나다라".repeat(12_000_usize);
        let line = tool_result_line(&body);
        assert!(
            line.len() > MAX_STREAM_LINE_BYTES && line.len() < MAX_TOOL_RESULT_LINE_BYTES,
            "줄은 중계 상한을 넘고 도구 결과 상한 안이다: {}",
            line.len()
        );
        let mut decoder = decoder();
        let events = decoder.decode_line(&line).expect("도구 결과 줄을 받는다");
        let (kept, status) = kept_result(&events).expect("도구 호출 사건");
        assert_eq!(status, ToolStatus::Succeeded, "도구 결과 상태는 성공이다");
        assert_eq!(kept.len(), 65_535_usize, "3바이트 글자 경계에서 자른다");
        assert!(body.starts_with(&kept), "앞부분을 그대로 보관한다");
        assert_eq!(decoder.finish(), Ok(()), "도구 호출이 닫힌다");
    }

    #[test]
    fn oversized_tool_result_content_variants_are_truncated_without_failing() {
        let string_body = "가나다라".repeat(12_000_usize);
        let string_line = tool_result_with_content(&json!(string_body), "ok");
        let mut string_decoder = decoder();
        let string_events = string_decoder
            .decode_line(&string_line)
            .expect("문자열 도구 결과 줄을 받는다");
        let (kept_string, _) = kept_result(&string_events).expect("문자열 도구 호출 사건");
        assert_eq!(
            kept_string.len(),
            65_535_usize,
            "문자열 본문도 글자 경계로 자른다"
        );
        assert!(
            string_body.starts_with(&kept_string),
            "문자열 앞부분을 보존한다"
        );

        let ascii_body = "z".repeat(70_000_usize);
        let array_line = tool_result_with_content(
            &json!([{"type": "text", "text": "first"}, {"type": "text", "text": ascii_body}]),
            "ok",
        );
        let mut array_decoder = decoder();
        let array_events = array_decoder
            .decode_line(&array_line)
            .expect("복수 배열 도구 결과 줄을 받는다");
        let (kept_array, _) = kept_result(&array_events).expect("복수 배열 도구 호출 사건");
        assert_eq!(
            kept_array.len(),
            65_536_usize,
            "배열 직렬화는 64KiB 상한에서 자른다"
        );
        assert!(kept_array.contains("\"first\""), "앞쪽 원소를 보존한다");

        let object_line = tool_result_with_content(&json!({"summary": ascii_body}), "ok");
        let mut object_decoder = decoder();
        let object_events = object_decoder
            .decode_line(&object_line)
            .expect("객체 도구 결과 줄을 받는다");
        let (kept_object, _) = kept_result(&object_events).expect("객체 도구 호출 사건");
        assert_eq!(
            kept_object.len(),
            65_536_usize,
            "객체 직렬화는 64KiB 상한에서 자른다"
        );
        assert!(
            kept_object.starts_with("{\"summary\":\""),
            "객체 앞부분을 보존한다"
        );
    }

    #[test]
    fn other_lines_past_the_relay_limit_still_fail_closed_with_their_size() {
        let big_text = "x".repeat(MAX_STREAM_LINE_BYTES);
        let assistant = json!({
            "type": "assistant",
            "message": {"model": "claude-opus-5-5", "content": [{"type": "text", "text": big_text}]}
        })
        .to_string();
        let assistant_line = format!("{assistant}\n");
        assert_eq!(
            decoder().decode_line(&assistant_line),
            Err(StreamDecodeError::LineTooLong {
                byte_len: assistant_line.len(),
            }),
            "도구 결과가 아닌 큰 줄은 그대로 막는다"
        );
        let broken = format!("{}{{", "x".repeat(MAX_STREAM_LINE_BYTES));
        assert_eq!(
            decoder().decode_line(&broken),
            Err(StreamDecodeError::LineTooLong {
                byte_len: broken.len(),
            }),
            "JSON이 깨진 큰 줄은 그대로 막는다"
        );
        let json_array = json!([big_text]).to_string();
        assert_eq!(
            decoder().decode_line(&json_array),
            Err(StreamDecodeError::LineTooLong {
                byte_len: json_array.len(),
            }),
            "객체가 아닌 큰 JSON 줄은 그대로 막는다"
        );
        let exact = exact_tool_result_line(MAX_TOOL_RESULT_LINE_BYTES);
        let mut exact_decoder = decoder();
        let exact_events = exact_decoder
            .decode_line(&exact)
            .expect("정확히 1MiB인 도구 결과 줄은 수용한다");
        let (kept_exact, _) = kept_result(&exact_events).expect("1MiB 도구 호출 사건");
        assert_eq!(
            kept_exact.len(),
            65_536_usize,
            "1MiB 도구 결과는 64KiB로 자른다"
        );
        let over = exact_tool_result_line(MAX_TOOL_RESULT_LINE_BYTES.saturating_add(1_usize));
        assert_eq!(
            decoder().decode_line(&over),
            Err(StreamDecodeError::LineTooLong {
                byte_len: over.len(),
            }),
            "1MiB를 1바이트 넘으면 막는다"
        );
    }

    #[test]
    fn oversized_non_tool_result_user_lines_fail_closed_as_line_too_long() {
        let pad = "p".repeat(MAX_STREAM_LINE_BYTES);
        let cases = [
            json!({"type": "user", "message": {"content": []}, "pad": pad}).to_string(),
            json!({"type": "user", "pad": pad}).to_string(),
            json!({
                "type": "user",
                "message": {"content": [{"type": "text", "text": pad}]}
            })
            .to_string(),
            json!({
                "type": "user",
                "message": {"content": [
                    {"type": "tool_result", "tool_use_id": "call_big", "content": "ok"},
                    {"type": "text", "text": pad}
                ]}
            })
            .to_string(),
            json!({"type": "user", "message": {"content": [pad]}}).to_string(),
        ];
        for line in cases {
            assert!(
                line.len() > MAX_STREAM_LINE_BYTES && line.len() < MAX_TOOL_RESULT_LINE_BYTES,
                "비도구 결과 user 줄도 중계 상한 초과·1MiB 미만이다"
            );
            assert_eq!(
                decoder().decode_line(&line),
                Err(StreamDecodeError::LineTooLong {
                    byte_len: line.len(),
                }),
                "도구 결과 배열이 아닌 큰 user 줄은 LineTooLong으로 닫힌 거부한다"
            );
        }
    }

    #[test]
    fn an_oversized_tool_result_before_or_after_rejected_isolation_fails_closed() {
        let line = tool_result_line(&"가".repeat(30_000_usize));
        let mut fresh = ClaudeEventDecoder::new(expectation());
        assert_eq!(
            fresh.decode_line(&line),
            Err(StreamDecodeError::LineTooLong {
                byte_len: line.len(),
            }),
            "격리 확인 전 큰 도구 결과 줄은 막는다"
        );
        let mut rejected = ClaudeEventDecoder::new(expectation());
        let first = rejected.decode_line(REJECTED_INIT).expect("rejected init");
        assert_eq!(
            first,
            vec![AiEvent::IsolationChecked(IsolationCheck::Rejected(
                IsolationFailure::Tools,
            ))],
            "초기 격리 실패 시 거부 상태로 전환된다"
        );
        assert_eq!(
            rejected.decode_line(&line),
            Err(StreamDecodeError::LineTooLong {
                byte_len: line.len(),
            }),
            "격리 거부 뒤 큰 도구 결과 줄은 막는다"
        );
    }

    #[test]
    fn process_pipe_accepts_exact_one_mib_tool_result_and_continues_to_final_reply() {
        run_async(async {
            let dir = TempDirGuard::new("pipe-exact-1mib");
            let exact = exact_tool_result_line(MAX_TOOL_RESULT_LINE_BYTES);
            let crlf_line = format!("{exact}\r");
            let provider = provider(
                dir.path(),
                "fake-exact",
                &replay(vec![
                    String::from(INIT),
                    String::from(TOOL_USE),
                    crlf_line,
                    String::from(FINAL_ASSISTANT),
                    String::from(FINAL_RESULT),
                ]),
            );
            let mut stream = provider.run(spec("run-exact")).await.expect("run");
            let mut events = Vec::new();
            while let Some(event) = stream.next().await.expect("stream event") {
                events.push(event);
            }
            assert_eq!(
                stream.stream_failure(),
                None,
                "정상 완료 시 스트림 실패가 없다"
            );
            let kept = kept_succeeded_result(&events).expect("완료된 도구 호출 결과 사건");
            assert_eq!(
                kept.len(),
                65_536_usize,
                "1MiB 도구 결과 본문을 64KiB로 잘라 보관한다"
            );
            assert!(
                contains_text_delta(&events, "완료"),
                "큰 도구 결과 뒤 최종 응답까지 이어진다"
            );
        });
    }

    #[test]
    fn process_pipe_rejects_lines_over_one_mib_and_oversized_non_tool_user_lines() {
        run_async(async {
            let dir = TempDirGuard::new("pipe-reject");
            let over_by_one =
                exact_tool_result_line(MAX_TOOL_RESULT_LINE_BYTES.saturating_add(1_usize));
            let over_by_many =
                exact_tool_result_line(MAX_TOOL_RESULT_LINE_BYTES.saturating_add(24_usize));
            let empty_user = json!({
                "type": "user",
                "message": {"content": []},
                "pad": "p".repeat(MAX_STREAM_LINE_BYTES)
            })
            .to_string();
            let cases = [
                ("over-one", over_by_one),
                ("over-many", over_by_many),
                ("empty-user", empty_user),
            ];
            for (label, bad_line) in cases {
                let expected_bytes = bad_line.len().saturating_add(1_usize);
                let provider = provider(
                    dir.path(),
                    label,
                    &replay(vec![String::from(INIT), String::from(TOOL_USE), bad_line]),
                );
                let mut stream = provider.run(spec(label)).await.expect("run");
                assert_eq!(
                    stream.next().await.expect("init"),
                    Some(AiEvent::IsolationChecked(IsolationCheck::Passed)),
                    "초기 격리는 통과한다"
                );
                let terminal_error = drain_to_error(&mut stream).await;
                assert_eq!(
                    terminal_error,
                    Some(InformationError::InvalidResponse(ResponseMismatch::Schema)),
                    "상한 초과 또는 비도구 user 큰 줄은 Schema 오류로 끝난다"
                );
                assert_eq!(
                    stream.stream_failure(),
                    Some(
                        StreamFailure::new(StreamFailureKind::LineTooLong)
                            .with_line_bytes(StreamLineBytes::new(expected_bytes))
                    ),
                    "정확한 줄 바이트 길이가 LineTooLong으로 기록된다"
                );
            }
        });
    }
}
