use std::collections::BTreeMap;

use application::{SinkFailure, TableCounts};
use serde_json::{Value, json};

use crate::http::{CallError, NotionHttp, SERVER_RETRIES, Verb};
use crate::rows::Row;
use crate::schema::KEY_PROPERTY;
use crate::wire::{ExistingRow, Pager, existing_row, notion_id, results};

pub(crate) type Existing = BTreeMap<String, Vec<ExistingRow>>;

type Found = Vec<(usize, String, ExistingRow)>;

fn ordered(found: Found) -> Existing {
    let mut grouped: BTreeMap<String, Vec<(usize, ExistingRow)>> = BTreeMap::new();
    for (position, key, row) in found {
        grouped.entry(key).or_default().push((position, row));
    }
    grouped
        .into_iter()
        .map(|(key, mut rows)| {
            rows.sort_by(|(left_position, left), (right_position, right)| {
                left.created_time
                    .cmp(&right.created_time)
                    .then(left_position.cmp(right_position))
            });
            (key, rows.into_iter().map(|(_position, row)| row).collect())
        })
        .collect()
}

fn query_body(cursor: Option<&String>, filter: Option<&Value>) -> Value {
    let mut body = json!({
        "page_size": 100_u8,
        "sorts": [{ "timestamp": "created_time", "direction": "ascending" }],
    });
    if let (Some(object), Some(next)) = (body.as_object_mut(), cursor) {
        object.insert(String::from("start_cursor"), Value::String(next.clone()));
    }
    if let (Some(object), Some(condition)) = (body.as_object_mut(), filter) {
        object.insert(String::from("filter"), condition.clone());
    }
    body
}

fn absorb_rows(found: &mut Found, listing: &Value) -> Result<(), SinkFailure> {
    let rows = results(listing)?
        .iter()
        .map(existing_row)
        .collect::<Result<Vec<Option<(String, ExistingRow)>>, SinkFailure>>()?;
    for (key, row) in rows.into_iter().flatten() {
        found.push((found.len(), key, row));
    }
    Ok(())
}

async fn query_rows(
    http: &NotionHttp,
    source: &str,
    filter: Option<&Value>,
) -> Result<Existing, SinkFailure> {
    let url = http.url(&format!("/v1/data_sources/{source}/query"))?;
    let mut found = Found::new();
    let mut pager = Pager::default();
    let mut cursor: Option<String> = None;
    loop {
        let body = query_body(cursor.as_ref(), filter);
        let listing = http.call(Verb::Post, &url, Some(&body)).await?;
        absorb_rows(&mut found, &listing)?;
        cursor = pager.advance(&listing)?;
        if cursor.is_none() {
            return Ok(ordered(found));
        }
    }
}

pub(crate) async fn existing(http: &NotionHttp, source: &str) -> Result<Existing, SinkFailure> {
    query_rows(http, source, None).await
}

async fn find_row(
    http: &NotionHttp,
    source: &str,
    key: &str,
) -> Result<Option<String>, SinkFailure> {
    let filter = json!({ "property": KEY_PROPERTY, "title": { "equals": key } });
    let rows = query_rows(http, source, Some(&filter)).await?;
    Ok(rows
        .get(key)
        .and_then(|pages| pages.first())
        .map(|page| page.page_id.clone()))
}

pub(crate) async fn create_row(
    http: &NotionHttp,
    source: &str,
    row: &Row,
) -> Result<String, SinkFailure> {
    let body = json!({
        "parent": { "type": "data_source_id", "data_source_id": source },
        "properties": row.properties,
    });
    let mut attempt: u32 = 0;
    loop {
        let (failure, wait) = match http.create("/v1/pages", &body).await {
            Ok(created) => return notion_id(&created, "/id"),
            Err(CallError::Definite(failure)) => return Err(failure),
            Err(CallError::Uncertain(failure, wait)) => (failure, wait),
        };
        attempt = attempt.saturating_add(1);
        http.back_off(attempt, wait).await;
        if let Some(page_id) = find_row(http, source, &row.key).await? {
            return Ok(page_id);
        }
        if attempt > SERVER_RETRIES {
            return Err(failure);
        }
    }
}

pub(crate) async fn patch_page(
    http: &NotionHttp,
    page_id: &str,
    body: &Value,
) -> Result<(), SinkFailure> {
    let url = http.url(&format!("/v1/pages/{page_id}"))?;
    http.call(Verb::Patch, &url, Some(body))
        .await
        .map(|_page| ())
}

pub(crate) async fn trash(http: &NotionHttp, page_id: &str) -> Result<(), SinkFailure> {
    patch_page(http, page_id, &json!({ "in_trash": true })).await
}

async fn trash_extras(
    http: &NotionHttp,
    extras: Vec<ExistingRow>,
    counts: &mut TableCounts,
) -> Vec<ExistingRow> {
    let mut left = Vec::new();
    for page in extras {
        if trash(http, &page.page_id).await.is_ok() {
            counts.deduplicated = counts.deduplicated.plus_one();
        } else {
            counts.failed = counts.failed.plus_one();
            left.push(page);
        }
    }
    left
}

pub(crate) async fn deduplicate(
    http: &NotionHttp,
    existing: Existing,
    counts: &mut TableCounts,
) -> Existing {
    let mut kept = Existing::new();
    for (key, pages) in existing {
        let mut rest = pages.into_iter();
        let Some(keeper) = rest.next() else {
            continue;
        };
        let mut remaining = vec![keeper];
        remaining.extend(trash_extras(http, rest.collect(), counts).await);
        kept.insert(key, remaining);
    }
    kept
}
