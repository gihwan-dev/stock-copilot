use application::SinkFailure;
use serde_json::{Value, json};

use crate::http::{ApiVersion, CallError, NotionHttp, SERVER_RETRIES, Verb};
use crate::sink::NotionPageId;
use crate::wire::{Pager, notion_id, results};

pub const DASHBOARD_TITLE: &str = "계좌 대시보드";
pub const MAX_SUMMARY_LINES: usize = 100;
pub const MAX_SUMMARY_LINE_CHARS: usize = 1999;
pub const SUMMARY_MARK: &str = "마지막 동기화 ";
const PLACEHOLDER: &str =
    "아직 동기화하지 않았습니다. `stock-collect sync`를 실행하면 계좌 요약이 여기에 적힙니다.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageMade {
    Created,
    Existing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryLines(Vec<String>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SummaryLinesError {
    Empty,
    Unmarked,
    TooMany,
    TooLong,
}

impl SummaryLines {
    pub fn try_new(lines: Vec<String>) -> Result<Self, SummaryLinesError> {
        let Some(first) = lines.first() else {
            return Err(SummaryLinesError::Empty);
        };
        if !first.starts_with(SUMMARY_MARK) {
            return Err(SummaryLinesError::Unmarked);
        }
        if lines.len() > MAX_SUMMARY_LINES {
            return Err(SummaryLinesError::TooMany);
        }
        if lines
            .iter()
            .any(|line| line.chars().count() > MAX_SUMMARY_LINE_CHARS)
        {
            return Err(SummaryLinesError::TooLong);
        }
        Ok(Self(lines))
    }

    #[must_use]
    pub fn as_lines(&self) -> &[String] {
        &self.0
    }
}

fn rich_text(lines: &[String]) -> Value {
    let last = lines.len().saturating_sub(1);
    Value::Array(
        lines
            .iter()
            .enumerate()
            .map(|(index, line)| {
                let content = if index == last {
                    line.clone()
                } else {
                    format!("{line}\n")
                };
                json!({ "type": "text", "text": { "content": content } })
            })
            .collect(),
    )
}

fn callout(lines: &[String]) -> Value {
    json!({ "object": "block", "type": "callout", "callout": { "rich_text": rich_text(lines) } })
}

pub(crate) fn live(block: &Value) -> Option<&Value> {
    let gone = ["in_trash", "archived"]
        .iter()
        .any(|field| block.get(*field).and_then(Value::as_bool) == Some(true));
    if gone { None } else { Some(block) }
}

pub(crate) async fn children(http: &NotionHttp, block_id: &str) -> Result<Vec<Value>, SinkFailure> {
    let mut found = Vec::new();
    let mut pager = Pager::default();
    let mut cursor: Option<String> = None;
    loop {
        let mut url = http.url(&format!("/v1/blocks/{block_id}/children"))?;
        url.query_pairs_mut().append_pair("page_size", "100");
        if let Some(next) = cursor.as_deref() {
            url.query_pairs_mut().append_pair("start_cursor", next);
        }
        let listing = http.call(Verb::Get, &url, None).await?;
        found.extend(results(&listing)?.iter().filter_map(live).cloned());
        cursor = pager.advance(&listing)?;
        if cursor.is_none() {
            return Ok(found);
        }
    }
}

fn block_kind(block: &Value) -> Option<&str> {
    block.get("type").and_then(Value::as_str)
}

type Ranked = (bool, Option<String>, usize, String);

pub(crate) fn ranked(block: &Value, order: usize, id: String) -> Ranked {
    let created = block
        .get("created_time")
        .and_then(Value::as_str)
        .map(String::from);
    (created.is_none(), created, order, id)
}

async fn find_page(
    http: &NotionHttp,
    parent: &NotionPageId,
) -> Result<Option<String>, SinkFailure> {
    let mut pages = Vec::new();
    for (order, block) in children(http, parent.as_str()).await?.iter().enumerate() {
        let title = block.pointer("/child_page/title").and_then(Value::as_str);
        if block_kind(block) == Some("child_page") && title == Some(DASHBOARD_TITLE) {
            pages.push(ranked(block, order, notion_id(block, "/id")?));
        }
    }
    pages.sort();
    Ok(pages
        .into_iter()
        .next()
        .map(|(_none, _created, _order, id)| id))
}

pub(crate) async fn ensure_page(
    http: &NotionHttp,
    parent: &NotionPageId,
) -> Result<(String, PageMade), SinkFailure> {
    if let Some(page_id) = find_page(http, parent).await? {
        return Ok((page_id, PageMade::Existing));
    }
    let body = json!({
        "parent": { "type": "page_id", "page_id": parent.as_str() },
        "properties": {
            "title": { "title": [{ "type": "text", "text": { "content": DASHBOARD_TITLE } }] },
        },
        "children": [callout(&[String::from(PLACEHOLDER)])],
    });
    let mut attempt: u32 = 0;
    loop {
        let (failure, wait) = match http.create("/v1/pages", &body).await {
            Ok(created) => return notion_id(&created, "/id").map(|id| (id, PageMade::Created)),
            Err(CallError::Definite(failure)) => return Err(failure),
            Err(CallError::Uncertain(failure, wait)) => (failure, wait),
        };
        attempt = attempt.saturating_add(1);
        http.back_off(attempt, wait).await;
        if let Some(page_id) = find_page(http, parent).await? {
            return Ok((page_id, PageMade::Created));
        }
        if attempt > SERVER_RETRIES {
            return Err(failure);
        }
    }
}

fn first_line(block: &Value) -> String {
    let text: String = block
        .pointer("/callout/rich_text")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            item.get("plain_text")
                .or_else(|| item.pointer("/text/content"))
                .and_then(Value::as_str)
        })
        .collect();
    text.split('\n')
        .next()
        .map_or_else(String::new, String::from)
}

fn ours(block: &Value) -> bool {
    let line = first_line(block);
    block_kind(block) == Some("callout") && (line.starts_with(SUMMARY_MARK) || line == PLACEHOLDER)
}

async fn summary_callout(http: &NotionHttp, page_id: &str) -> Result<Option<String>, SinkFailure> {
    children(http, page_id)
        .await?
        .iter()
        .find(|block| ours(block))
        .map(|block| notion_id(block, "/id"))
        .transpose()
}

pub(crate) async fn refresh_summary(
    http: &NotionHttp,
    page_id: &str,
    lines: &SummaryLines,
) -> Result<(), SinkFailure> {
    let update = json!({ "callout": { "rich_text": rich_text(lines.as_lines()) } });
    let appended = json!({ "children": [callout(lines.as_lines())] });
    let mut attempt: u32 = 0;
    loop {
        if let Some(block_id) = summary_callout(http, page_id).await? {
            let url = http.url(&format!("/v1/blocks/{block_id}"))?;
            return http
                .call(Verb::Patch, &url, Some(&update))
                .await
                .map(|_block| ());
        }
        let path = format!("/v1/blocks/{page_id}/children");
        let failure = match http
            .once(Verb::Patch, &path, &appended, ApiVersion::Pinned)
            .await
        {
            Ok(_listing) => return Ok(()),
            Err(CallError::Definite(failure)) => return Err(failure),
            Err(CallError::Uncertain(failure, wait)) => {
                attempt = attempt.saturating_add(1);
                http.back_off(attempt, wait).await;
                failure
            }
        };
        if attempt > SERVER_RETRIES {
            return Err(failure);
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{PLACEHOLDER, SummaryLines, SummaryLinesError, callout, ours};

    #[test]
    fn only_callouts_opening_with_the_mark_or_the_first_notice_are_ours() {
        let mut mine = callout(&[
            String::from("마지막 동기화 2026-12-16 22:01 (KST)"),
            String::from("계좌 1"),
        ]);
        assert!(ours(&mine));
        assert!(ours(&callout(&[String::from(PLACEHOLDER)])));
        assert!(!ours(&callout(&[
            String::from("내 메모"),
            String::from("마지막 동기화 ")
        ])));
        assert!(!ours(&callout(&[String::from(" 마지막 동기화 2026")])));
        if let Some(fields) = mine.as_object_mut() {
            fields.insert(String::from("type"), json!("quote"));
        }
        assert!(!ours(&mine));
        let shown = json!({ "type": "callout", "callout": { "rich_text": [
            { "plain_text": "마지막 동기화 2026", "text": { "content": "다른 글" } }
        ] } });
        assert!(ours(&shown));
    }

    #[test]
    fn summary_lines_must_open_with_the_mark_and_fit_the_block() {
        assert_eq!(
            SummaryLines::try_new(Vec::new()),
            Err(SummaryLinesError::Empty)
        );
        assert_eq!(
            SummaryLines::try_new(vec![String::from("계좌 1")]),
            Err(SummaryLinesError::Unmarked)
        );
        let mark = String::from("마지막 동기화 2026-12-16 22:01 (KST)");
        assert_eq!(
            SummaryLines::try_new(vec![mark.clone()]).map(|lines| lines.as_lines().to_vec()),
            Ok(vec![mark.clone()])
        );
        assert_eq!(
            SummaryLines::try_new(vec![mark.clone(); 101]),
            Err(SummaryLinesError::TooMany)
        );
        assert_eq!(
            SummaryLines::try_new(vec![mark, "가".repeat(2000)]),
            Err(SummaryLinesError::TooLong)
        );
    }
}
