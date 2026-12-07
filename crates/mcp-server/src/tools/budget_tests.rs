use serde_json::{Value, json};

use super::{ToolErrorCode, encode_tool_success};
use crate::pagination::ResponseBudget;

fn blob(chars: usize) -> Value {
    json!({ "symbol": "263860", "body": "가".repeat(chars) })
}

#[test]
fn a_non_paged_result_over_the_relayed_line_budget_becomes_a_tool_error_not_a_broken_turn() {
    let large = blob(9_000_usize);
    assert!(
        encode_tool_success(large.clone(), ResponseBudget::Characters).is_ok(),
        "기존 3만 자 상한에서는 통과한다"
    );
    assert_eq!(
        encode_tool_success(large, ResponseBudget::AI_CLI_RELAY)
            .err()
            .map(|error| error.code()),
        Some(ToolErrorCode::ResponseTooLarge),
        "CLI 줄 상한을 넘는 결과는 도구 오류로 돌려 턴이 이어진다"
    );
    assert!(
        encode_tool_success(blob(3_000_usize), ResponseBudget::AI_CLI_RELAY).is_ok(),
        "줄 상한 안의 결과는 그대로 간다"
    );
}

#[test]
fn the_relayed_article_body_fits_even_when_every_character_is_korean() {
    let body = blob(ResponseBudget::AI_CLI_RELAY.article_body_chars());
    assert!(
        encode_tool_success(body, ResponseBudget::AI_CLI_RELAY).is_ok(),
        "기사 본문 상한을 꽉 채운 한글 본문도 줄 하나에 들어간다"
    );
}
