use std::collections::BTreeMap;

use application::{RowCount, SinkFailure, SinkTable};
use serde_json::{Value, json};

use crate::http::{CallError, NotionHttp, SERVER_RETRIES, Verb};
use crate::schema::{renamed_columns, schema};
use crate::sink::NotionPageId;
use crate::wire::{Pager, child_database_title, notion_id, results};

pub(crate) type Directory = BTreeMap<SinkTable, String>;

fn listed_table(block: &Value) -> Option<SinkTable> {
    let title = child_database_title(block)?;
    SinkTable::ALL
        .into_iter()
        .find(|table| table.to_string() == title)
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Candidate {
    created_time: Option<String>,
    order: usize,
    id: String,
}

type Candidates = BTreeMap<SinkTable, Vec<Candidate>>;

fn absorb_tables(found: &mut Candidates, listing: &Value) -> Result<(), SinkFailure> {
    for block in results(listing)? {
        let Some(table) = listed_table(block) else {
            continue;
        };
        let order = found.values().map(Vec::len).sum();
        let candidate = Candidate {
            created_time: block
                .get("created_time")
                .and_then(Value::as_str)
                .map(String::from),
            order,
            id: notion_id(block, "/id")?,
        };
        found.entry(table).or_default().push(candidate);
    }
    Ok(())
}

async fn listed_candidates(
    http: &NotionHttp,
    page: &NotionPageId,
) -> Result<Candidates, SinkFailure> {
    let mut found = Candidates::new();
    let mut pager = Pager::default();
    let mut cursor: Option<String> = None;
    loop {
        let mut url = http.url(&format!("/v1/blocks/{}/children", page.as_str()))?;
        url.query_pairs_mut().append_pair("page_size", "100");
        if let Some(next) = cursor.as_deref() {
            url.query_pairs_mut().append_pair("start_cursor", next);
        }
        let listing = http.call(Verb::Get, &url, None).await?;
        absorb_tables(&mut found, &listing)?;
        cursor = pager.advance(&listing)?;
        if cursor.is_none() {
            return Ok(found);
        }
    }
}

async fn discard_empty_duplicate(http: &NotionHttp, database_id: &str) -> Result<(), SinkFailure> {
    let source = data_source(http, database_id).await?;
    let query = http.url(&format!("/v1/data_sources/{source}/query"))?;
    let listing = http
        .call(Verb::Post, &query, Some(&json!({ "page_size": 1_u8 })))
        .await?;
    if !results(&listing)?.is_empty() {
        return Err(SinkFailure::DuplicateTables);
    }
    let url = http.url(&format!("/v1/databases/{database_id}"))?;
    http.call(Verb::Patch, &url, Some(&json!({ "in_trash": true })))
        .await
        .map(|_trashed| ())
}

pub(crate) async fn directory(
    http: &NotionHttp,
    page: &NotionPageId,
) -> Result<Directory, SinkFailure> {
    let mut found = Directory::new();
    for (table, mut candidates) in listed_candidates(http, page).await? {
        candidates.sort_by(|left, right| {
            let left_time = (left.created_time.is_none(), &left.created_time);
            let right_time = (right.created_time.is_none(), &right.created_time);
            left_time
                .cmp(&right_time)
                .then(left.order.cmp(&right.order))
                .then(left.id.cmp(&right.id))
        });
        let mut ranked = candidates.into_iter();
        let Some(keeper) = ranked.next() else {
            continue;
        };
        for extra in ranked {
            discard_empty_duplicate(http, &extra.id).await?;
        }
        found.insert(table, keeper.id);
    }
    Ok(found)
}

pub(crate) async fn data_source(
    http: &NotionHttp,
    database_id: &str,
) -> Result<String, SinkFailure> {
    let url = http.url(&format!("/v1/databases/{database_id}"))?;
    let database = http.call(Verb::Get, &url, None).await?;
    notion_id(&database, "/data_sources/0/id")
}

async fn confirm_created(http: &NotionHttp, created: &Value) -> Result<(), SinkFailure> {
    if notion_id(created, "/data_sources/0/id").is_ok() {
        return Ok(());
    }
    let database_id = notion_id(created, "/id")?;
    data_source(http, &database_id).await.map(|_source| ())
}

pub(crate) async fn create_table(
    http: &NotionHttp,
    page: &NotionPageId,
    table: SinkTable,
) -> Result<(), SinkFailure> {
    let body = json!({
        "parent": { "type": "page_id", "page_id": page.as_str() },
        "title": [{ "type": "text", "text": { "content": table.to_string() } }],
        "initial_data_source": { "properties": schema(table) },
    });
    let mut attempt: u32 = 0;
    loop {
        let (failure, wait) = match http.create("/v1/databases", &body).await {
            Ok(created) => return confirm_created(http, &created).await,
            Err(CallError::Definite(failure)) => return Err(failure),
            Err(CallError::Uncertain(failure, wait)) => (failure, wait),
        };
        attempt = attempt.saturating_add(1);
        http.back_off(attempt, wait).await;
        if directory(http, page).await?.contains_key(&table) {
            return Ok(());
        }
        if attempt > SERVER_RETRIES {
            return Err(failure);
        }
    }
}

const MAX_PROPERTY_ID_CHARS: usize = 200;

fn property_id(
    properties: &serde_json::Map<String, Value>,
    name: &str,
) -> Result<Option<String>, SinkFailure> {
    let Some(found) = properties.get(name) else {
        return Ok(None);
    };
    found
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty() && id.chars().count() <= MAX_PROPERTY_ID_CHARS)
        .map(|id| Some(String::from(id)))
        .ok_or(SinkFailure::InvalidResponse)
}

pub(crate) async fn rename_columns(
    http: &NotionHttp,
    table: SinkTable,
    database_id: &str,
) -> Result<RowCount, SinkFailure> {
    let columns = renamed_columns(table);
    if columns.is_empty() {
        return Ok(RowCount::default());
    }
    let source = data_source(http, database_id).await?;
    let url = http.url(&format!("/v1/data_sources/{source}"))?;
    let found = http.call(Verb::Get, &url, None).await?;
    let properties = found
        .get("properties")
        .and_then(Value::as_object)
        .ok_or(SinkFailure::InvalidResponse)?;
    let mut renamed = RowCount::default();
    for (old, new) in columns {
        if properties.contains_key(*new) {
            continue;
        }
        let Some(id) = property_id(properties, old)? else {
            continue;
        };
        let body = json!({ "properties": { id: { "name": new } } });
        http.call(Verb::Patch, &url, Some(&body)).await?;
        renamed = renamed.plus_one();
    }
    Ok(renamed)
}
