use super::JsonBriefingReplyReader;
use application::{
    BriefingReply, BriefingReplyReader, EvidenceNumber, MarketNote, ReplyCause, ReplyConflict,
    ReplyInstrument, ReplyRejection,
};
use domain::{BriefingCauseKind, CauseCertainty, Symbol, UntrustedText};

fn text(raw: &str) -> UntrustedText {
    UntrustedText::try_new(raw).expect("text")
}

fn number(value: usize) -> EvidenceNumber {
    EvidenceNumber::try_new(value).expect("number")
}

fn read(raw: &str) -> Result<BriefingReply, ReplyRejection> {
    JsonBriefingReplyReader.read(&text(raw))
}

const FULL: &str = r#"{"instruments":[{"symbol":"005930","summary":"잠정실적 발표 뒤 약세","causes":[{"kind":"news","text":"실적이 예상에 못 미쳤다","certainty":"confirmed","evidence":[1,2]},{"kind":"supply","text":"외국인 매도가 이어졌다","certainty":"candidate","evidence":[3]}],"conflicts":[{"first":1,"second":2}]}],"market":[{"text":"코스피가 올랐다","evidence":[4]}]}"#;

fn full() -> BriefingReply {
    BriefingReply {
        instruments: vec![ReplyInstrument {
            symbol: Symbol::try_new("005930").expect("symbol"),
            summary: text("잠정실적 발표 뒤 약세"),
            causes: vec![
                ReplyCause {
                    kind: BriefingCauseKind::News,
                    text: text("실적이 예상에 못 미쳤다"),
                    certainty: CauseCertainty::Confirmed,
                    evidence: vec![number(1), number(2)],
                },
                ReplyCause {
                    kind: BriefingCauseKind::Supply,
                    text: text("외국인 매도가 이어졌다"),
                    certainty: CauseCertainty::Candidate,
                    evidence: vec![number(3)],
                },
            ],
            conflicts: vec![ReplyConflict {
                first: number(1),
                second: number(2),
            }],
        }],
        market: vec![MarketNote {
            text: text("코스피가 올랐다"),
            evidence: vec![number(4)],
        }],
    }
}

#[test]
fn a_reply_that_follows_the_schema_becomes_typed_values() {
    assert_eq!(read(FULL), Ok(full()));
}

#[test]
fn text_around_the_json_object_is_ignored() {
    let fenced = format!("```json\n{FULL}\n```\n");
    assert_eq!(read(&fenced), Ok(full()));
}

#[test]
fn every_cause_kind_in_the_closed_set_is_read() {
    let table = [
        ("disclosure", BriefingCauseKind::Disclosure),
        ("inquiry", BriefingCauseKind::Inquiry),
        ("ex_dividend", BriefingCauseKind::ExDividend),
        ("news", BriefingCauseKind::News),
        ("supply", BriefingCauseKind::Supply),
        ("market", BriefingCauseKind::Market),
    ];
    for (code, expected) in table {
        let raw = format!(
            r#"{{"instruments":[{{"symbol":"AAPL","summary":"요약","causes":[{{"kind":"{code}","text":"원인","certainty":"candidate","evidence":[1]}}]}}]}}"#
        );
        let reply = read(&raw).expect(code);
        assert_eq!(reply.instruments[0].causes[0].kind, expected, "{code}");
        assert_eq!(reply.instruments[0].conflicts, Vec::new());
        assert_eq!(reply.market, Vec::new());
    }
}

#[test]
fn omitted_lists_are_empty() {
    let reply =
        read(r#"{"instruments":[{"symbol":"AAPL","summary":"요약"}],"market":[{"text":"시장"}]}"#)
            .expect("reply");
    assert_eq!(reply.instruments[0].causes, Vec::new());
    assert_eq!(reply.market[0].evidence, Vec::new());
    assert_eq!(read(r#"{"instruments":[]}"#), Ok(BriefingReply::default()));
}

fn shape_violations() -> Vec<(&'static str, &'static str)> {
    vec![
        ("마크다운", "# 오늘의 브리핑\n삼성전자가 올랐습니다 [1]"),
        ("빈 글", " "),
        ("닫히지 않은 JSON", r#"{"instruments":["#),
        ("instruments 없음", r#"{"market":[]}"#),
        (
            "숫자 칸 추가",
            r#"{"instruments":[{"symbol":"AAPL","summary":"요약","change_rate":0.07}]}"#,
        ),
        (
            "중요도 칸 추가",
            r#"{"instruments":[{"symbol":"AAPL","summary":"요약","importance":"warning"}]}"#,
        ),
        (
            "보기 밖 원인 종류",
            r#"{"instruments":[{"symbol":"AAPL","summary":"요약","causes":[{"kind":"rumor","text":"원인","certainty":"candidate","evidence":[1]}]}]}"#,
        ),
        (
            "보기 밖 확실도",
            r#"{"instruments":[{"symbol":"AAPL","summary":"요약","causes":[{"kind":"news","text":"원인","certainty":"likely","evidence":[1]}]}]}"#,
        ),
    ]
}

fn number_violations() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            "근거 번호 0",
            r#"{"instruments":[{"symbol":"AAPL","summary":"요약","causes":[{"kind":"news","text":"원인","certainty":"candidate","evidence":[0]}]}]}"#,
        ),
        (
            "음수 근거 번호",
            r#"{"instruments":[{"symbol":"AAPL","summary":"요약","causes":[{"kind":"news","text":"원인","certainty":"candidate","evidence":[-1]}]}]}"#,
        ),
        (
            "소수 근거 번호",
            r#"{"instruments":[{"symbol":"AAPL","summary":"요약","causes":[{"kind":"news","text":"원인","certainty":"candidate","evidence":[1.5]}]}]}"#,
        ),
        (
            "문자열 근거 번호",
            r#"{"instruments":[{"symbol":"AAPL","summary":"요약","causes":[{"kind":"news","text":"원인","certainty":"candidate","evidence":["1"]}]}]}"#,
        ),
        (
            "근거 칸 없는 원인",
            r#"{"instruments":[{"symbol":"AAPL","summary":"요약","causes":[{"kind":"news","text":"원인","certainty":"candidate"}]}]}"#,
        ),
        (
            "충돌 번호 0",
            r#"{"instruments":[{"symbol":"AAPL","summary":"요약","conflicts":[{"first":0,"second":1}]}]}"#,
        ),
        (
            "충돌 둘째 번호 0",
            r#"{"instruments":[{"symbol":"AAPL","summary":"요약","conflicts":[{"first":1,"second":0}]}]}"#,
        ),
        (
            "잘못된 종목 코드",
            r#"{"instruments":[{"symbol":"삼성 전자","summary":"요약"}]}"#,
        ),
        (
            "시장 항목의 번호 0",
            r#"{"instruments":[],"market":[{"text":"시장","evidence":[0]}]}"#,
        ),
        (
            "시장 항목의 칸 추가",
            r#"{"instruments":[],"market":[{"text":"시장","weight":"5%"}]}"#,
        ),
        ("최상위 칸 추가", r#"{"instruments":[],"total":"1"}"#),
        ("닫는 괄호가 먼저", "} 앞뒤가 바뀐 글 {"),
    ]
}

#[test]
fn anything_outside_the_schema_is_unreadable() {
    for (name, raw) in shape_violations().into_iter().chain(number_violations()) {
        assert_eq!(read(raw), Err(ReplyRejection::Unreadable), "{name}");
    }
}

#[test]
fn text_longer_than_the_untrusted_limit_is_unreadable() {
    let long = "가".repeat(40_000);
    let raw = format!(r#"{{"instruments":[{{"symbol":"AAPL","summary":"{long}"}}]}}"#);
    let outcome = UntrustedText::try_new(&raw).map(|text| JsonBriefingReplyReader.read(&text));
    match outcome {
        Ok(result) => assert_eq!(result, Err(ReplyRejection::Unreadable)),
        Err(_too_long) => {}
    }
}

fn listed(schema: &serde_json::Value, pointer: &str) -> Vec<String> {
    schema
        .pointer(pointer)
        .and_then(serde_json::Value::as_array)
        .expect("list")
        .iter()
        .map(|value| String::from(value.as_str().expect("word")))
        .collect()
}

#[test]
fn reply_schema_names_only_values_the_reader_accepts() {
    let schema: serde_json::Value =
        serde_json::from_str(super::BRIEFING_REPLY_JSON_SCHEMA).expect("schema");
    let cause = "/properties/instruments/items/properties/causes/items";
    let kinds = listed(&schema, &format!("{cause}/properties/kind/enum"));
    let certainties = listed(&schema, &format!("{cause}/properties/certainty/enum"));
    assert_eq!(kinds.len(), 6);
    assert_eq!(certainties.len(), 2);
    for kind in &kinds {
        for certainty in &certainties {
            let raw = format!(
                r#"{{"instruments":[{{"symbol":"005930","summary":"요약","causes":[{{"kind":"{kind}","text":"원인","certainty":"{certainty}","evidence":[1]}}],"conflicts":[]}}],"market":[]}}"#
            );
            assert!(read(&raw).is_ok(), "{kind} {certainty}");
        }
    }
    assert_eq!(
        listed(&schema, "/required"),
        vec![String::from("instruments"), String::from("market")]
    );
    assert_eq!(
        schema.pointer("/additionalProperties"),
        Some(&serde_json::Value::Bool(false))
    );
}

#[test]
fn fenced_json_blocks_with_surrounding_braces_and_prose_are_read() {
    let cases = [
        format!("안내 {{참고}}:\n```json\n{FULL}\n```\n마무리 {{끝}}"),
        format!("요약 결과입니다.\r\n```\r\n{FULL}\r\n```\r\n참고: {{예시}}"),
        format!("  ```JSON\n{FULL}\n  ```\n"),
    ];
    for raw in cases {
        assert_eq!(read(&raw), Ok(full()), "{raw}");
    }
}

#[test]
fn bare_json_with_surrounding_braces_and_escaped_quotes_is_read() {
    let payload =
        r#"{"instruments":[{"symbol":"005930","summary":"요약 \"중괄호 } 포함\""}],"market":[]}"#;
    let wrapped = format!(r#"참고 {{주의}} "안내: {payload} 완료 {{끝}}"#);
    let parsed = read(&wrapped).expect("wrapped");
    assert_eq!(parsed.instruments.len(), 1_usize);
    assert_eq!(
        parsed.instruments[0].symbol,
        Symbol::try_new("005930").expect("symbol")
    );
    assert_eq!(
        parsed.instruments[0].summary,
        text(r#"요약 "중괄호 } 포함""#)
    );
}

#[test]
fn nested_or_fenced_schema_violations_stay_unreadable() {
    let invalid_cases = [
        r#"{"wrapper":{"instruments":[],"market":[]}}"#,
        "```json\n{\"instruments\":[{\"symbol\":\"AAPL\",\"summary\":\"요약\",\"extra\":1}]}\n```",
        "```yaml\n{\"instruments\":[],\"market\":[]}\n```\n{\"bad\":true}",
    ];
    for raw in invalid_cases {
        assert_eq!(read(raw), Err(ReplyRejection::Unreadable), "{raw}");
    }
}
