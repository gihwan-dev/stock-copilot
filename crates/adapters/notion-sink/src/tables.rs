use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use application::{SinkFailure, SinkTable};
use serde_json::{Value, json};

use crate::http::{CallError, NotionHttp, SERVER_RETRIES, Verb};
use crate::schema::schema;
use crate::sink::NotionPageId;
use crate::wire::{Pager, child_database_title, notion_id, results};

pub(crate) type Directory = BTreeMap<SinkTable, String>;

fn listed_table(block: &Value) -> Option<SinkTable> {
    let title = child_database_title(block)?;
    SinkTable::ALL
        .into_iter()
        .find(|table| table.to_string() == title)
}

fn absorb_tables(found: &mut Directory, listing: &Value) -> Result<(), SinkFailure> {
    for block in results(listing)? {
        let Some(table) = listed_table(block) else {
            continue;
        };
        match found.entry(table) {
            Entry::Vacant(slot) => {
                slot.insert(notion_id(block, "/id")?);
            }
            Entry::Occupied(_taken) => return Err(SinkFailure::DuplicateTables),
        }
    }
    Ok(())
}

pub(crate) async fn directory(
    http: &NotionHttp,
    page: &NotionPageId,
) -> Result<Directory, SinkFailure> {
    let mut found = Directory::new();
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
