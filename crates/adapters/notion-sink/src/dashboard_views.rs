use std::collections::{BTreeMap, BTreeSet};

use application::{RowCount, SinkFailure, SinkTable};
use serde_json::{Map, Value, json};

use crate::dashboard::ranked;
use crate::http::{ApiVersion, CallError, NotionHttp, SERVER_RETRIES, Verb};
use crate::schema::{ACCOUNT_PROPERTY, TRADE_TIME_PROPERTY, WEIGHT_PROPERTY};
use crate::sink::NotionPageId;
use crate::tables::{data_source, directory};
use crate::wire::{Pager, notion_id, results};

pub const VIEW_NAMES: [&str; 6] = [
    "종목별 비중",
    "섹터별 비중",
    "종목별 손익",
    "쏠림 표",
    "총자산·손익 추이",
    "최근 거래",
];

const VIEW_TABLES: [SinkTable; 3] = [
    SinkTable::CurrentHoldings,
    SinkTable::AccountSummaries,
    SinkTable::Transactions,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ViewCounts {
    pub created: RowCount,
    pub updated: RowCount,
    pub removed: RowCount,
}

#[derive(Debug, Clone, Copy)]
enum Layout {
    Donut(&'static str),
    LossBars,
    Concentration,
    Trend,
    RecentTrades,
}

#[derive(Debug, Clone, Copy)]
struct Spec {
    name: &'static str,
    table: SinkTable,
    layout: Layout,
}

const SPECS: [Spec; 6] = [
    Spec {
        name: "종목별 비중",
        table: SinkTable::CurrentHoldings,
        layout: Layout::Donut("종목"),
    },
    Spec {
        name: "섹터별 비중",
        table: SinkTable::CurrentHoldings,
        layout: Layout::Donut("섹터"),
    },
    Spec {
        name: "종목별 손익",
        table: SinkTable::CurrentHoldings,
        layout: Layout::LossBars,
    },
    Spec {
        name: "쏠림 표",
        table: SinkTable::CurrentHoldings,
        layout: Layout::Concentration,
    },
    Spec {
        name: "총자산·손익 추이",
        table: SinkTable::AccountSummaries,
        layout: Layout::Trend,
    },
    Spec {
        name: "최근 거래",
        table: SinkTable::Transactions,
        layout: Layout::RecentTrades,
    },
];

#[derive(Debug, Clone)]
struct Source {
    id: String,
    properties: BTreeMap<String, String>,
}

impl Source {
    fn id_of(&self, name: &str) -> Result<&str, SinkFailure> {
        self.properties
            .get(name)
            .map(String::as_str)
            .ok_or(SinkFailure::InvalidResponse)
    }

    fn select(&self, name: &str) -> Result<Value, SinkFailure> {
        Ok(
            json!({ "type": "select", "property_id": self.id_of(name)?, "sort": { "type": "manual" } }),
        )
    }

    fn sum(&self, name: &str) -> Result<Value, SinkFailure> {
        Ok(json!({ "aggregator": "sum", "property_id": self.id_of(name)? }))
    }

    fn visible(&self, names: &[&str]) -> Result<Value, SinkFailure> {
        names
            .iter()
            .map(|name| Ok(json!({ "property_id": self.id_of(name)?, "visible": true })))
            .collect::<Result<Vec<Value>, SinkFailure>>()
            .map(Value::Array)
    }
}

#[derive(Debug, Clone)]
struct Wanted {
    kind: &'static str,
    settings: Map<String, Value>,
}

fn chart(configuration: Value) -> Wanted {
    let mut settings = Map::new();
    settings.insert(String::from("configuration"), configuration);
    Wanted {
        kind: "chart",
        settings,
    }
}

fn table(configuration: Value, filter: Option<Value>, sorts: Value) -> Wanted {
    let mut settings = Map::new();
    settings.insert(String::from("configuration"), configuration);
    settings.insert(String::from("sorts"), sorts);
    if let Some(condition) = filter {
        settings.insert(String::from("filter"), condition);
    }
    Wanted {
        kind: "table",
        settings,
    }
}

fn wanted(layout: Layout, source: &Source) -> Result<Wanted, SinkFailure> {
    Ok(match layout {
        Layout::Donut(axis) => chart(json!({
            "type": "chart", "chart_type": "donut",
            "x_axis": source.select(axis)?, "y_axis": source.sum("평가금액(원)")?,
            "donut_labels": "name_and_value",
        })),
        Layout::LossBars => chart(json!({
            "type": "chart", "chart_type": "column",
            "x_axis": source.select("종목")?, "y_axis": source.sum("원화 손익")?,
            "sort": "y_ascending", "stack_by": source.select(ACCOUNT_PROPERTY)?,
        })),
        Layout::Trend => chart(json!({
            "type": "chart", "chart_type": "line",
            "x_axis": { "type": "date", "property_id": source.id_of("날짜")?, "group_by": "day", "sort": { "type": "ascending" } },
            "y_axis": source.sum("총자산(원)")?, "stack_by": source.select(ACCOUNT_PROPERTY)?,
        })),
        Layout::Concentration => table(
            json!({
                "type": "table",
                "properties": source.visible(&["종목", ACCOUNT_PROPERTY, WEIGHT_PROPERTY, "쏠림", "평가금액(원)"])?,
            }),
            None,
            json!([{ "property": WEIGHT_PROPERTY, "direction": "descending" }]),
        ),
        Layout::RecentTrades => table(
            json!({ "type": "table" }),
            Some(json!({ "property": TRADE_TIME_PROPERTY, "date": { "past_month": {} } })),
            json!([{ "property": TRADE_TIME_PROPERTY, "direction": "descending" }]),
        ),
    })
}

fn covers(actual: &Value, wanted: &Value) -> Option<()> {
    match wanted {
        Value::Object(asked) => {
            let found = actual.as_object()?;
            asked
                .iter()
                .try_for_each(|(key, value)| covers(found.get(key)?, value))
        }
        Value::Array(asked) => {
            let found = actual
                .as_array()
                .filter(|found| found.len() == asked.len())?;
            found
                .iter()
                .zip(asked)
                .try_for_each(|(left, right)| covers(left, right))
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
            (actual == wanted).then_some(())
        }
    }
}

#[derive(Debug, Clone)]
struct Found {
    id: String,
    name: String,
    container: String,
    source: Option<String>,
    kind: Option<String>,
    rank: (bool, Option<String>, usize, String),
    view: Value,
}

fn found_view(view: &Value, order: usize) -> Result<Found, SinkFailure> {
    let id = notion_id(view, "/id")?;
    let text = |pointer: &str| {
        view.pointer(pointer)
            .and_then(Value::as_str)
            .map(String::from)
    };
    Ok(Found {
        name: text("/name").ok_or(SinkFailure::InvalidResponse)?,
        container: notion_id(view, "/parent/database_id")?,
        source: text("/data_source_id"),
        kind: text("/type"),
        rank: ranked(view, order, id.clone()),
        id,
        view: view.clone(),
    })
}

async fn listed_ids(http: &NotionHttp, source: &str) -> Result<Vec<String>, SinkFailure> {
    let mut ids = Vec::new();
    let mut pager = Pager::default();
    let mut cursor: Option<String> = None;
    loop {
        let mut url = http.url("/v1/views")?;
        url.query_pairs_mut()
            .append_pair("data_source_id", source)
            .append_pair("page_size", "100");
        if let Some(next) = cursor.as_deref() {
            url.query_pairs_mut().append_pair("start_cursor", next);
        }
        let listing = http.call_views(Verb::Get, &url, None).await?;
        for item in results(&listing)? {
            ids.push(notion_id(item, "/id")?);
        }
        cursor = pager.advance(&listing)?;
        if cursor.is_none() {
            return Ok(ids);
        }
    }
}

async fn retrieved(
    http: &NotionHttp,
    id: &str,
    order: usize,
) -> Result<Option<Found>, SinkFailure> {
    let url = http.url(&format!("/v1/views/{id}"))?;
    match http.call_views(Verb::Get, &url, None).await {
        Ok(view) => found_view(&view, order).map(Some),
        Err(SinkFailure::ParentNotFound) => Ok(None),
        Err(failure) => Err(failure),
    }
}

fn compact(id: &str) -> String {
    id.chars()
        .filter(|letter| *letter != '-')
        .collect::<String>()
        .to_ascii_lowercase()
}

async fn on_page(
    http: &NotionHttp,
    container: &str,
    page_id: &str,
) -> Result<Option<()>, SinkFailure> {
    let url = http.url(&format!("/v1/databases/{container}"))?;
    match http.call(Verb::Get, &url, None).await {
        Ok(database) => Ok(database
            .pointer("/parent/page_id")
            .and_then(Value::as_str)
            .filter(|parent| compact(parent) == compact(page_id))
            .map(|_parent| ())),
        Err(SinkFailure::ParentNotFound) => Ok(None),
        Err(failure) => Err(failure),
    }
}

#[derive(Debug, Default)]
struct Survey {
    ours: Vec<Found>,
    siblings: BTreeMap<String, usize>,
}

async fn survey(http: &NotionHttp, page_id: &str, sources: &[&str]) -> Result<Survey, SinkFailure> {
    let mut seen = BTreeSet::new();
    let mut every = Vec::new();
    for source in sources {
        for id in listed_ids(http, source).await? {
            if seen.insert(id.clone())
                && let Some(found) = retrieved(http, &id, every.len()).await?
            {
                every.push(found);
            }
        }
    }
    let mut result = Survey::default();
    let mut placed: BTreeMap<String, Option<()>> = BTreeMap::new();
    for found in every {
        let count = result.siblings.entry(found.container.clone()).or_insert(0);
        *count = count.saturating_add(1);
        if !VIEW_NAMES.contains(&found.name.as_str()) {
            continue;
        }
        let here = if let Some(known) = placed.get(&found.container) {
            *known
        } else {
            let known = on_page(http, &found.container, page_id).await?;
            placed.insert(found.container.clone(), known);
            known
        };
        if here.is_some() {
            result.ours.push(found);
        }
    }
    Ok(result)
}

async fn remove(http: &NotionHttp, found: &Found, survey: &mut Survey) -> Result<(), SinkFailure> {
    let siblings = survey.siblings.get(&found.container).copied().unwrap_or(1);
    if siblings > 1 {
        let url = http.url(&format!("/v1/views/{}", found.id))?;
        http.call_views(Verb::Delete, &url, None).await?;
        survey
            .siblings
            .insert(found.container.clone(), siblings.saturating_sub(1));
    } else {
        let url = http.url(&format!("/v1/databases/{}", found.container))?;
        http.call(Verb::Patch, &url, Some(&json!({ "in_trash": true })))
            .await?;
    }
    Ok(())
}

struct Placement<'place> {
    page_id: &'place str,
    spec: Spec,
    source: &'place Source,
    wanted: &'place Wanted,
}

async fn create(http: &NotionHttp, placement: &Placement<'_>) -> Result<(), SinkFailure> {
    let mut fields = placement.wanted.settings.clone();
    fields.insert(String::from("data_source_id"), json!(placement.source.id));
    fields.insert(String::from("name"), json!(placement.spec.name));
    fields.insert(String::from("type"), json!(placement.wanted.kind));
    fields.insert(
        String::from("create_database"),
        json!({ "parent": { "type": "page_id", "page_id": placement.page_id }, "show_data_source_title": false }),
    );
    let body = Value::Object(fields);
    let mut attempt: u32 = 0;
    loop {
        let (failure, wait) = match http
            .once(Verb::Post, "/v1/views", &body, ApiVersion::Views)
            .await
        {
            Ok(_view) => return Ok(()),
            Err(CallError::Definite(failure)) => return Err(failure),
            Err(CallError::Uncertain(failure, wait)) => (failure, wait),
        };
        attempt = attempt.saturating_add(1);
        http.back_off(attempt, wait).await;
        let again = survey(http, placement.page_id, &[placement.source.id.as_str()]).await?;
        if again
            .ours
            .iter()
            .any(|found| found.name == placement.spec.name)
        {
            return Ok(());
        }
        if attempt > SERVER_RETRIES {
            return Err(failure);
        }
    }
}

async fn amend(http: &NotionHttp, found: &Found, wanted: &Wanted) -> Result<(), SinkFailure> {
    let url = http.url(&format!("/v1/views/{}", found.id))?;
    http.call_views(
        Verb::Patch,
        &url,
        Some(&Value::Object(wanted.settings.clone())),
    )
    .await
    .map(|_view| ())
}

fn fits(found: &Found, source: &Source, wanted: &Wanted) -> Option<()> {
    (found.source.as_deref() == Some(source.id.as_str())
        && found.kind.as_deref() == Some(wanted.kind))
    .then_some(())
}

async fn settle(
    http: &NotionHttp,
    placement: &Placement<'_>,
    survey: &mut Survey,
    counts: &mut ViewCounts,
) -> Result<(), SinkFailure> {
    let mut candidates: Vec<Found> = survey
        .ours
        .iter()
        .filter(|found| found.name == placement.spec.name)
        .cloned()
        .collect();
    candidates.sort_by(|left, right| left.rank.cmp(&right.rank));
    let keeper = candidates
        .iter()
        .position(|found| fits(found, placement.source, placement.wanted).is_some());
    for (index, found) in candidates.iter().enumerate() {
        if Some(index) != keeper {
            remove(http, found, survey).await?;
            counts.removed = counts.removed.plus_one();
        }
    }
    match keeper.and_then(|index| candidates.get(index)) {
        None => {
            create(http, placement).await?;
            counts.created = counts.created.plus_one();
        }
        Some(found) => {
            let settled = placement
                .wanted
                .settings
                .iter()
                .try_for_each(|(key, value)| covers(found.view.get(key)?, value));
            if settled.is_none() {
                amend(http, found, placement.wanted).await?;
                counts.updated = counts.updated.plus_one();
            }
        }
    }
    Ok(())
}

async fn property_ids(
    http: &NotionHttp,
    source: &str,
) -> Result<BTreeMap<String, String>, SinkFailure> {
    let url = http.url(&format!("/v1/data_sources/{source}"))?;
    let found = http.call(Verb::Get, &url, None).await?;
    let properties = found
        .get("properties")
        .and_then(Value::as_object)
        .ok_or(SinkFailure::InvalidResponse)?;
    properties
        .iter()
        .map(|(name, property)| {
            property
                .get("id")
                .and_then(Value::as_str)
                .map(|id| (name.clone(), String::from(id)))
                .ok_or(SinkFailure::InvalidResponse)
        })
        .collect()
}

async fn sources(
    http: &NotionHttp,
    parent: &NotionPageId,
) -> Result<BTreeMap<SinkTable, Source>, SinkFailure> {
    let found = directory(http, parent).await?;
    let mut sources = BTreeMap::new();
    for table in VIEW_TABLES {
        let database_id = found.get(&table).ok_or(SinkFailure::TablesMissing)?;
        let id = data_source(http, database_id).await?;
        let properties = property_ids(http, &id).await?;
        sources.insert(table, Source { id, properties });
    }
    Ok(sources)
}

pub(crate) async fn ensure_views(
    http: &NotionHttp,
    parent: &NotionPageId,
    page_id: &str,
) -> Result<ViewCounts, SinkFailure> {
    let sources = sources(http, parent).await?;
    let ids: Vec<&str> = sources.values().map(|source| source.id.as_str()).collect();
    let mut found = survey(http, page_id, &ids).await?;
    let mut counts = ViewCounts::default();
    for spec in SPECS {
        let source = sources.get(&spec.table).ok_or(SinkFailure::TablesMissing)?;
        let wanted = wanted(spec.layout, source)?;
        let placement = Placement {
            page_id,
            spec,
            source,
            wanted: &wanted,
        };
        settle(http, &placement, &mut found, &mut counts).await?;
    }
    Ok(counts)
}
