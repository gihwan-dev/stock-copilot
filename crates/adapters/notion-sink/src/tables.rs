use std::collections::{BTreeMap, BTreeSet};

use application::{RowCount, SinkFailure, SinkTable};
use serde_json::{Map, Value, json};

use crate::http::{CallError, NotionHttp, SERVER_RETRIES, Verb};
use crate::schema::{added_columns, column_kinds, renamed_columns, schema};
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Evolved {
    pub(crate) renamed: RowCount,
    pub(crate) added: RowCount,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EvolveFailure {
    Check(SinkFailure),
    Rename(SinkFailure),
    Add(SinkFailure),
}

const fn evolving(table: SinkTable) -> Evolution {
    if renamed_columns(table).is_empty() && added_columns(table).is_empty() {
        Evolution::Settled
    } else {
        Evolution::Evolving
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Evolution {
    Settled,
    Evolving,
}

pub(crate) async fn evolve_columns(
    http: &NotionHttp,
    table: SinkTable,
    database_id: &str,
) -> Result<Evolved, EvolveFailure> {
    match evolving(table) {
        Evolution::Settled => return Ok(Evolved::default()),
        Evolution::Evolving => {}
    }
    let source = data_source(http, database_id)
        .await
        .map_err(EvolveFailure::Check)?;
    evolve_in_source(http, table, &source).await
}

fn checked_names(table: SinkTable, found: &Value) -> Result<BTreeSet<String>, SinkFailure> {
    let properties = found
        .get("properties")
        .and_then(Value::as_object)
        .ok_or(SinkFailure::InvalidResponse)?;
    let mistyped = column_kinds(table)
        .into_iter()
        .filter(|(name, _kind)| {
            renamed_columns(table)
                .iter()
                .find(|(old, _new)| old == name)
                .is_none_or(|(_old, new)| !properties.contains_key(*new))
        })
        .any(|(name, kind)| {
            properties.get(name).is_some_and(|property| {
                property.get("type").and_then(Value::as_str) != Some(kind.type_name())
            })
        });
    if mistyped {
        return Err(SinkFailure::ColumnTypeMismatch);
    }
    Ok(properties.keys().cloned().collect())
}

pub(crate) async fn evolve_in_source(
    http: &NotionHttp,
    table: SinkTable,
    source: &str,
) -> Result<Evolved, EvolveFailure> {
    match evolving(table) {
        Evolution::Settled => return Ok(Evolved::default()),
        Evolution::Evolving => {}
    }
    let url = http
        .url(&format!("/v1/data_sources/{source}"))
        .map_err(EvolveFailure::Check)?;
    let found = http
        .call(Verb::Get, &url, None)
        .await
        .map_err(EvolveFailure::Check)?;
    let mut names = checked_names(table, &found).map_err(EvolveFailure::Check)?;
    let mut evolved = Evolved::default();
    for (old, new) in renamed_columns(table) {
        if names.contains(*new) || !names.contains(*old) {
            continue;
        }
        let body = json!({ "properties": { *old: { "name": new } } });
        http.call(Verb::Patch, &url, Some(&body))
            .await
            .map_err(EvolveFailure::Rename)?;
        names.remove(*old);
        names.insert(String::from(*new));
        evolved.renamed = evolved.renamed.plus_one();
    }
    let missing: Map<String, Value> = added_columns(table)
        .iter()
        .filter(|(name, _kind)| !names.contains(*name))
        .map(|(name, kind)| (String::from(*name), kind.schema()))
        .collect();
    if missing.is_empty() {
        return Ok(evolved);
    }
    let count = RowCount::new(missing.len());
    let body = json!({ "properties": Value::Object(missing) });
    http.call(Verb::Patch, &url, Some(&body))
        .await
        .map_err(EvolveFailure::Add)?;
    evolved.added = count;
    Ok(evolved)
}
