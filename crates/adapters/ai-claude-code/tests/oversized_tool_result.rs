#[cfg(test)]
mod tests {
    use ai_claude_code::{
        ClaudeEventDecoder, IsolationExpectation, MAX_STREAM_LINE_BYTES,
        MAX_TOOL_RESULT_LINE_BYTES, StreamDecodeError,
    };
    use application::{AiEvent, IsolationCheck, RunKind, ToolStatus};
    use serde_json::json;
    use std::collections::BTreeSet;

    const INIT: &str = r#"{"type":"system","subtype":"init","tools":["mcp__app__get_candles"],"mcp_servers":[{"name":"app","status":"connected"}],"model":"claude-opus-5-5","permissionMode":"dontAsk","slash_commands":[],"skills":[],"plugins":[{"name":"cc-plugin-privacy"}],"apiKeySource":"none","claude_code_version":"2.1.322"}"#;
    const TOOL_USE: &str = r#"{"type":"assistant","message":{"model":"claude-opus-5-5","content":[{"type":"tool_use","id":"call_big","name":"mcp__app__get_candles","input":{"symbol":"263860"}}]}}"#;

    fn decoder() -> ClaudeEventDecoder {
        let mut decoder = ClaudeEventDecoder::new(IsolationExpectation::new(
            RunKind::Analysis,
            BTreeSet::from([String::from("mcp__app__get_candles")]),
            Some(String::from("app")),
            BTreeSet::from([String::from("cc-plugin-privacy")]),
            Some(BTreeSet::from([String::from("2.1.322")])),
        ));
        assert_eq!(
            decoder.decode_line(INIT).expect("init"),
            vec![AiEvent::IsolationChecked(IsolationCheck::Passed)]
        );
        let _opened = decoder.decode_line(TOOL_USE).expect("tool use");
        decoder
    }

    fn tool_result_line(body: &str) -> String {
        json!({
            "type": "user",
            "message": {"content": [{
                "type": "tool_result",
                "tool_use_id": "call_big",
                "content": [{"type": "text", "text": body}]
            }]},
            "tool_use_result": {"structuredContent": {"items": body}}
        })
        .to_string()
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
        assert_eq!(status, ToolStatus::Succeeded);
        assert_eq!(kept.len(), 65_535_usize, "3바이트 글자 경계에서 자른다");
        assert!(body.starts_with(&kept), "앞부분을 그대로 보관한다");
        assert_eq!(decoder.finish(), Ok(()), "도구 호출이 닫힌다");
    }

    #[test]
    fn other_lines_past_the_relay_limit_still_fail_closed_with_their_size() {
        let big_text = "x".repeat(MAX_STREAM_LINE_BYTES);
        let assistant = json!({
            "type": "assistant",
            "message": {"model": "claude-opus-5-5", "content": [{"type": "text", "text": big_text}]}
        })
        .to_string();
        assert_eq!(
            decoder().decode_line(&format!("{assistant}\n")),
            Err(StreamDecodeError::LineTooLong {
                byte_len: assistant.len() + 1_usize,
            }),
            "도구 결과가 아닌 큰 줄은 그대로 막는다"
        );
        let broken = format!("{}{{", "x".repeat(MAX_STREAM_LINE_BYTES));
        assert_eq!(
            decoder().decode_line(&broken),
            Err(StreamDecodeError::LineTooLong {
                byte_len: broken.len(),
            })
        );
        let huge = tool_result_line(&"x".repeat(MAX_TOOL_RESULT_LINE_BYTES));
        assert_eq!(
            decoder().decode_line(&huge),
            Err(StreamDecodeError::LineTooLong {
                byte_len: huge.len(),
            }),
            "도구 결과 줄도 상한을 넘으면 막는다"
        );
    }

    #[test]
    fn an_oversized_tool_result_before_the_isolation_check_fails_closed() {
        let mut fresh = ClaudeEventDecoder::new(IsolationExpectation::new(
            RunKind::Analysis,
            BTreeSet::from([String::from("mcp__app__get_candles")]),
            Some(String::from("app")),
            BTreeSet::from([String::from("cc-plugin-privacy")]),
            Some(BTreeSet::from([String::from("2.1.322")])),
        ));
        let line = tool_result_line(&"가".repeat(30_000_usize));
        assert_eq!(
            fresh.decode_line(&line),
            Err(StreamDecodeError::LineTooLong {
                byte_len: line.len(),
            })
        );
    }
}
