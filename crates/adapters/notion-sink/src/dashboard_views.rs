use std::collections::{BTreeMap, BTreeSet};

use application::{RowCount, SinkFailure, SinkTable};
use serde_json::{Map, Value, json};

use crate::dashboard::live;
use crate::dashboard::ranked;
use crate::dashboard_checks::{Check, Drift, Expect, NoteHead, judge, note};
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

    fn property(&self, path: &'static str, name: &str) -> Result<Check, SinkFailure> {
        Ok(Check::new(
            path,
            Expect::Property {
                name: String::from(name),
                id: String::from(self.id_of(name)?),
            },
        ))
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
    checks: Vec<Check>,
}

const CHART_TYPE: &str = "/configuration/chart_type";
const X_PROPERTY: &str = "/configuration/x_axis/property_id";
const Y_PROPERTY: &str = "/configuration/y_axis/property_id";
const Y_AGGREGATOR: &str = "/configuration/y_axis/aggregator";
const STACK_PROPERTY: &str = "/configuration/stack_by/property_id";
const SORT_PROPERTY: &str = "/sorts/0/property";
const SORT_DIRECTION: &str = "/sorts/0/direction";

#[derive(Debug, Clone, Copy)]
struct Axes {
    chart_type: &'static str,
    across: &'static str,
    measure: &'static str,
    stack: Option<&'static str>,
}

fn chart_checks(source: &Source, axes: Axes) -> Result<Vec<Check>, SinkFailure> {
    let mut checks = vec![
        Check::new(CHART_TYPE, Expect::Exact(axes.chart_type)),
        source.property(X_PROPERTY, axes.across)?,
        Check::new(Y_AGGREGATOR, Expect::Exact("sum")),
        source.property(Y_PROPERTY, axes.measure)?,
    ];
    if let Some(stack) = axes.stack {
        checks.push(source.property(STACK_PROPERTY, stack)?);
    }
    Ok(checks)
}

fn sort_checks(source: &Source, column: &str) -> Result<Vec<Check>, SinkFailure> {
    Ok(vec![
        Check::new("/sorts", Expect::Filled),
        source.property(SORT_PROPERTY, column)?,
        Check::new(SORT_DIRECTION, Expect::Exact("descending")),
    ])
}

fn chart(configuration: Value, checks: Vec<Check>) -> Wanted {
    let mut settings = Map::new();
    settings.insert(String::from("configuration"), configuration);
    Wanted {
        kind: "chart",
        settings,
        checks,
    }
}

fn table(configuration: Value, filter: Option<Value>, sorts: Value, checks: Vec<Check>) -> Wanted {
    let mut settings = Map::new();
    settings.insert(String::from("configuration"), configuration);
    settings.insert(String::from("sorts"), sorts);
    if let Some(condition) = filter {
        settings.insert(String::from("filter"), condition);
    }
    Wanted {
        kind: "table",
        settings,
        checks,
    }
}

fn charted(source: &Source, configuration: Value, axes: Axes) -> Result<Wanted, SinkFailure> {
    Ok(chart(configuration, chart_checks(source, axes)?))
}

fn donut(source: &Source, slice: &'static str) -> Result<Wanted, SinkFailure> {
    let configuration = json!({
        "type": "chart", "chart_type": "donut",
        "x_axis": source.select(slice)?, "y_axis": source.sum("평가금액(원)")?,
        "donut_labels": "name_and_value",
    });
    let axes = Axes {
        chart_type: "donut",
        across: slice,
        measure: "평가금액(원)",
        stack: None,
    };
    charted(source, configuration, axes)
}

fn loss_bars(source: &Source) -> Result<Wanted, SinkFailure> {
    let configuration = json!({
        "type": "chart", "chart_type": "column",
        "x_axis": source.select("종목")?, "y_axis": source.sum("원화 손익")?,
        "sort": "y_ascending", "stack_by": source.select(ACCOUNT_PROPERTY)?,
    });
    let axes = Axes {
        chart_type: "column",
        across: "종목",
        measure: "원화 손익",
        stack: Some(ACCOUNT_PROPERTY),
    };
    charted(source, configuration, axes)
}

fn trend(source: &Source) -> Result<Wanted, SinkFailure> {
    let configuration = json!({
        "type": "chart", "chart_type": "line",
        "x_axis": { "type": "date", "property_id": source.id_of("날짜")?, "group_by": "day", "sort": { "type": "ascending" } },
        "y_axis": source.sum("총자산(원)")?, "stack_by": source.select(ACCOUNT_PROPERTY)?,
    });
    let axes = Axes {
        chart_type: "line",
        across: "날짜",
        measure: "총자산(원)",
        stack: Some(ACCOUNT_PROPERTY),
    };
    charted(source, configuration, axes)
}

fn concentration(source: &Source) -> Result<Wanted, SinkFailure> {
    Ok(table(
        json!({
            "type": "table",
            "properties": source.visible(&["종목", ACCOUNT_PROPERTY, WEIGHT_PROPERTY, "쏠림", "평가금액(원)"])?,
        }),
        None,
        json!([{ "property": WEIGHT_PROPERTY, "direction": "descending" }]),
        sort_checks(source, WEIGHT_PROPERTY)?,
    ))
}

fn recent_trades(source: &Source) -> Result<Wanted, SinkFailure> {
    let mut checks = sort_checks(source, TRADE_TIME_PROPERTY)?;
    checks.push(Check::new("/filter", Expect::Filled));
    Ok(table(
        json!({ "type": "table" }),
        Some(json!({ "property": TRADE_TIME_PROPERTY, "date": { "past_month": {} } })),
        json!([{ "property": TRADE_TIME_PROPERTY, "direction": "descending" }]),
        checks,
    ))
}

fn wanted(layout: Layout, source: &Source) -> Result<Wanted, SinkFailure> {
    match layout {
        Layout::Donut(axis) => donut(source, axis),
        Layout::LossBars => loss_bars(source),
        Layout::Trend => trend(source),
        Layout::Concentration => concentration(source),
        Layout::RecentTrades => recent_trades(source),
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

fn found_view(view: &Value, order: usize) -> Result<Option<Found>, SinkFailure> {
    let id = notion_id(view, "/id")?;
    let text = |pointer: &str| {
        view.pointer(pointer)
            .and_then(Value::as_str)
            .map(String::from)
    };
    let Ok(container) = notion_id(view, "/parent/database_id") else {
        return Ok(None);
    };
    Ok(Some(Found {
        name: view
            .pointer("/name")
            .and_then(Value::as_str)
            .map_or_else(String::new, String::from),
        container,
        source: text("/data_source_id"),
        kind: text("/type"),
        rank: ranked(view, order, id.clone()),
        id,
        view: view.clone(),
    }))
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
        Ok(view) => found_view(&view, order),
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

const MAX_BLOCK_HOPS: usize = 3;

async fn found_or_gone(http: &NotionHttp, path: &str) -> Result<Option<Value>, SinkFailure> {
    let url = http.url(path)?;
    match http.call(Verb::Get, &url, None).await {
        Ok(found) => Ok(Some(found)),
        Err(SinkFailure::ParentNotFound) => Ok(None),
        Err(failure) => Err(failure),
    }
}

enum Step {
    Mine,
    NotMine,
    Up(String),
}

fn step(holder: &Value, page_id: &str) -> Step {
    if live(holder).is_none() {
        return Step::NotMine;
    }
    if let Some(parent) = holder.pointer("/parent/page_id").and_then(Value::as_str) {
        return if compact(parent) == compact(page_id) {
            Step::Mine
        } else {
            Step::NotMine
        };
    }
    holder
        .pointer("/parent/block_id")
        .and_then(Value::as_str)
        .map_or(Step::NotMine, |block| Step::Up(String::from(block)))
}

async fn on_page(
    http: &NotionHttp,
    container: &str,
    page_id: &str,
) -> Result<Option<()>, SinkFailure> {
    let Some(mut holder) = found_or_gone(http, &format!("/v1/databases/{container}")).await? else {
        return Ok(None);
    };
    for _hop in 0..MAX_BLOCK_HOPS {
        match step(&holder, page_id) {
            Step::Mine => return Ok(Some(())),
            Step::NotMine => return Ok(None),
            Step::Up(block) => match found_or_gone(http, &format!("/v1/blocks/{block}")).await? {
                Some(above) => holder = above,
                None => return Ok(None),
            },
        }
    }
    match step(&holder, page_id) {
        Step::Mine => Ok(Some(())),
        Step::NotMine | Step::Up(_) => Ok(None),
    }
}

#[derive(Debug, Default)]
struct Survey {
    ours: Vec<Found>,
    siblings: BTreeMap<String, usize>,
    notes: Vec<String>,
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

async fn remove(
    http: &NotionHttp,
    found: &Found,
    survey: &mut Survey,
) -> Result<Option<()>, SinkFailure> {
    let siblings = survey.siblings.get(&found.container).copied().unwrap_or(1);
    if siblings <= 1 {
        return Ok(None);
    }
    let url = http.url(&format!("/v1/views/{}", found.id))?;
    http.call_views(Verb::Delete, &url, None).await?;
    survey
        .siblings
        .insert(found.container.clone(), siblings.saturating_sub(1));
    Ok(Some(()))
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
        if again.ours.iter().any(|found| {
            found.name == placement.spec.name
                && fits(found, placement.source, placement.wanted).is_some()
        }) {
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

const fn head<'note>(placement: &'note Placement<'_>, result: &'note str) -> NoteHead<'note> {
    NoteHead {
        name: placement.spec.name,
        kind: placement.wanted.kind,
        result,
    }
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
        .filter(|found| {
            found.name == placement.spec.name
                && fits(found, placement.source, placement.wanted).is_some()
        })
        .cloned()
        .collect();
    candidates.sort_by(|left, right| left.rank.cmp(&right.rank));
    for found in candidates.iter().skip(1) {
        let result = match remove(http, found, survey).await? {
            Some(()) => {
                counts.removed = counts.removed.plus_one();
                "removed"
            }
            None => "kept",
        };
        survey
            .notes
            .push(note(head(placement, result), &[], Some(&found.view)));
    }
    match candidates.first() {
        None => {
            create(http, placement).await?;
            counts.created = counts.created.plus_one();
            survey
                .notes
                .push(note(head(placement, "created"), &[], None));
        }
        Some(found) => {
            let (drift, checks) = judge(&found.view, &placement.wanted.checks);
            let result = match drift {
                Drift::Settled => "same",
                Drift::Drifted => {
                    amend(http, found, placement.wanted).await?;
                    counts.updated = counts.updated.plus_one();
                    "patched"
                }
            };
            survey
                .notes
                .push(note(head(placement, result), &checks, Some(&found.view)));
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

async fn settle_all(
    http: &NotionHttp,
    sources: &BTreeMap<SinkTable, Source>,
    page_id: &str,
    found: &mut Survey,
) -> Result<ViewCounts, SinkFailure> {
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
        settle(http, &placement, found, &mut counts).await?;
    }
    Ok(counts)
}

pub(crate) async fn ensure_views(
    http: &NotionHttp,
    parent: &NotionPageId,
    page_id: &str,
    notes: &mut Vec<String>,
) -> Result<ViewCounts, SinkFailure> {
    let sources = sources(http, parent).await?;
    let ids: Vec<&str> = sources.values().map(|source| source.id.as_str()).collect();
    let mut found = survey(http, page_id, &ids).await?;
    let settled = settle_all(http, &sources, page_id, &mut found).await;
    notes.append(&mut found.notes);
    settled
}
