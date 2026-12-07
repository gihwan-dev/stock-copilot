#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use application::{AiRunId, StreamLineBytes, ToolName};
    use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
    use mcp_server::{
        DEFAULT_PAGE_LIMIT, PageRequest, PaginationContext, ResponseBudget,
        make_budgeted_cursor_store, paginate_items, relayed_line_bytes,
    };
    use serde_json::{Map, Value, json};
    use testkit_ports::SteppedClock;

    fn clock() -> Arc<SteppedClock> {
        Arc::new(SteppedClock::new(
            Timestamp::from_parts(
                UnixSeconds::new(1_790_000_000_i64),
                Nanosecond::new(0_u32),
                OffsetSeconds::new(0_i32),
            )
            .expect("시각"),
        ))
    }

    fn money(amount: usize) -> Value {
        json!({ "amount": amount.to_string(), "currency": "KRW" })
    }

    fn candle(index: usize) -> Value {
        json!({
            "opened_at": format!("2026-09-{:02}T09:00:00+09:00", index.rem_euclid(28).saturating_add(1)),
            "open": money(54_800_usize.saturating_add(index)),
            "high": money(56_900_usize.saturating_add(index)),
            "low": money(53_100_usize.saturating_add(index)),
            "close": money(55_400_usize.saturating_add(index)),
            "volume": (1_834_567_usize.saturating_add(index)).to_string(),
        })
    }

    fn news(index: usize) -> Value {
        json!({
            "handle": format!("n{index:06}"),
            "title": { "untrusted_text": format!("지니언스, AI 보안 수요 확대에 신고가 경신 {index}") },
            "summary": { "untrusted_text": "지니언스가 AI 보안과 제로트러스트 접근 제어 수요 증가로 \"실적 개선\" 기대가 커지면서 주가가 연일 강세를 보였다. ".repeat(6) },
        })
    }

    fn walk_pages(tool: &str, items: &[Value], limit: Option<u64>) -> Vec<usize> {
        let budget = ResponseBudget::AI_CLI_RELAY;
        let cursors = make_budgeted_cursor_store(clock(), budget);
        let run = AiRunId::try_new("run-relay").expect("실행");
        let name = ToolName::try_new(tool).expect("도구");
        let context = PaginationContext {
            cursors: &cursors,
            run_id: &run,
            tool_name: &name,
            query_fingerprint: "symbol=263860",
        };
        let mut sizes = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let request = PageRequest::from_raw(limit, cursor.as_deref()).expect("요청");
            let page = paginate_items(items, &request, &context, &Map::new()).expect("페이지");
            let rendered = serde_json::to_string(&page).expect("직렬화");
            assert!(
                relayed_line_bytes(&rendered) <= *StreamLineBytes::AI_CLI_LIMIT.as_usize(),
                "{tool}: 모든 페이지가 CLI 줄 상한 안이다"
            );
            sizes.push(
                page.get("returned")
                    .and_then(Value::as_u64)
                    .and_then(|count| usize::try_from(count).ok())
                    .expect("건수"),
            );
            match page.get("next_cursor").and_then(Value::as_str) {
                Some(next) => cursor = Some(next.to_owned()),
                None => return sizes,
            }
        }
    }

    #[test]
    fn three_months_of_daily_candles_arrive_whole_in_two_default_pages() {
        let rows: Vec<Value> = (0_usize..63_usize).map(candle).collect();
        assert_eq!(
            walk_pages("get_candles", &rows, None),
            vec![DEFAULT_PAGE_LIMIT, 13_usize],
            "기본 건수 페이지는 줄지 않고, 석 달치는 커서 한 번으로 끝난다"
        );
    }

    #[test]
    fn a_large_candle_request_shrinks_each_page_and_the_cursor_reaches_every_row() {
        let rows: Vec<Value> = (0_usize..250_usize).map(candle).collect();
        let sizes = walk_pages("get_candles", &rows, Some(200_u64));
        assert!(
            sizes.first().is_some_and(|first| *first < 200_usize),
            "200건 요청은 줄 상한에 맞춰 줄어든다: {sizes:?}"
        );
        assert_eq!(
            sizes.iter().sum::<usize>(),
            250_usize,
            "이어 받으면 빠짐없이 다 온다"
        );
    }

    #[test]
    fn news_pages_with_long_korean_summaries_stay_inside_the_line_limit() {
        let rows: Vec<Value> = (0_usize..50_usize).map(news).collect();
        let sizes = walk_pages("search_news", &rows, None);
        assert!(
            sizes.len() > 1,
            "요약이 긴 뉴스는 여러 페이지로 나뉜다: {sizes:?}"
        );
        assert_eq!(sizes.iter().sum::<usize>(), 50_usize);
    }

    #[test]
    fn the_legacy_character_budget_is_unchanged_for_other_hosts() {
        let text = "a".repeat(25_000_usize);
        assert!(
            ResponseBudget::Characters.admits(&text),
            "3만 자 안이면 받는다"
        );
        assert!(
            !ResponseBudget::AI_CLI_RELAY.admits(&text),
            "같은 결과도 CLI 중계 상한에서는 너무 크다"
        );
    }
}
