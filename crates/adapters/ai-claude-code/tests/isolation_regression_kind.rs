#[cfg(test)]
mod tests {
    use ai_claude_code::{ClaudeEventDecoder, IsolationExpectation};
    use application::{
        AiEvent, InformationError, IsolationCheck, ResponseMismatch, RunKind, StreamFailure,
        StreamFailureKind,
    };
    use serde_json::json;
    use std::collections::BTreeSet;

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
            Ok(vec![AiEvent::IsolationChecked(IsolationCheck::Passed)])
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
}
