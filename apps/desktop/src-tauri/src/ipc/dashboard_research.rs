mod deterministic;
mod generate;
mod history;
mod inputs;
use super::{
    briefing::kst_iso,
    error::{IpcError, IpcErrorKind},
    state::BoxFuture,
};
use crate::ports::{PortTypes, Ports};
use application::{Clock, DashboardCacheKey};
use application::{DashboardCache, DashboardCacheDocument};
use history::shown_recently;
use serde::{Deserialize, Serialize};
use specta::Type;
use std::sync::Arc;
use store_sqlite::SqliteRepositories;
use tauri::{AppHandle, Manager, Runtime};
use tokio::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum ResearchStatus {
    #[serde(rename = "ready")]
    Ready,
    #[serde(rename = "empty")]
    Empty,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "refreshing")]
    Refreshing,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum ResearchDetail {
    #[serde(rename = "available")]
    Available,
    #[default]
    #[serde(rename = "unavailable")]
    Unavailable,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ResearchEntry {
    pub symbol: Option<String>,
    pub body: String,
    #[serde(default)]
    #[serde(rename = "displayName")]
    pub display_name: Option<String>,
    #[serde(default)]
    pub detail: ResearchDetail,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ResearchSource {
    pub title: String,
    pub url: Option<String>,
    #[serde(rename = "observedAt")]
    pub observed_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum ResearchNotice {
    #[serde(rename = "krWarningsUnread")]
    KrWarningsUnread,
    #[serde(rename = "usWarningsUnread")]
    UsWarningsUnread,
    #[serde(rename = "aiSummaryWithheld")]
    AiSummaryWithheld,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum UiQuantRole {
    #[serde(rename = "held")]
    Held,
    #[serde(rename = "candidate")]
    Candidate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum UiReviewTier {
    #[serde(rename = "priorityReview")]
    PriorityReview,
    #[serde(rename = "watchPending")]
    WatchPending,
    #[serde(rename = "cautionNeeded")]
    CautionNeeded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum UiSwapHint {
    #[serde(rename = "considerSwap")]
    ConsiderSwap,
    #[serde(rename = "none")]
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum UiComparisonData {
    #[serde(rename = "scored")]
    Scored,
    #[serde(rename = "keyMissing")]
    KeyMissing,
    #[serde(rename = "noFinancials")]
    NoFinancials,
    #[serde(rename = "notCollected")]
    NotCollected,
    #[serde(rename = "shortHistory")]
    ShortHistory,
    #[serde(rename = "fetchFailed")]
    FetchFailed,
    #[serde(rename = "deferred")]
    Deferred,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum UiCautionCode {
    #[serde(rename = "insufficientData")]
    InsufficientData,
    #[serde(rename = "marketWarning")]
    MarketWarning,
    #[serde(rename = "lowLiquidity")]
    LowLiquidity,
    #[serde(rename = "financialDistress")]
    FinancialDistress,
    #[serde(rename = "creditOverheat")]
    CreditOverheat,
    #[serde(rename = "excessiveDilution")]
    ExcessiveDilution,
    #[serde(rename = "earningsIllusion")]
    EarningsIllusion,
    #[serde(rename = "weakQuality")]
    WeakQuality,
    #[serde(rename = "operatingCashLoss")]
    OperatingCashLoss,
    #[serde(rename = "overvalued")]
    Overvalued,
    #[serde(rename = "shortTermOverheated")]
    ShortTermOverheated,
    #[serde(rename = "highCreditOrShort")]
    HighCreditOrShort,
    #[serde(rename = "dilutionWarning")]
    DilutionWarning,
    #[serde(rename = "brokenTrend")]
    BrokenTrend,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct UiQuantScores {
    #[serde(rename = "totalScore")]
    pub total_score: String,
    #[serde(rename = "percentileRank")]
    pub percentile_rank: String,
    #[serde(rename = "qualityScore")]
    pub quality_score: String,
    #[serde(rename = "valueScore")]
    pub value_score: String,
    #[serde(rename = "growthScore")]
    pub growth_score: String,
    #[serde(rename = "momentumScore")]
    pub momentum_score: String,
    pub tier: UiReviewTier,
    #[serde(rename = "swapHint")]
    pub swap_hint: UiSwapHint,
    pub caution: Option<UiCautionCode>,
    #[serde(rename = "fiscalYear")]
    pub fiscal_year: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct UiQuantComparisonRow {
    pub symbol: String,
    #[serde(rename = "displayName")]
    pub display_name: String,
    pub role: UiQuantRole,
    pub detail: ResearchDetail,
    pub data: UiComparisonData,
    pub scores: Option<UiQuantScores>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum UiLayerStatus {
    #[serde(rename = "macroTailwind")]
    MacroTailwind,
    #[serde(rename = "macroNeutral")]
    MacroNeutral,
    #[serde(rename = "macroHeadwind")]
    MacroHeadwind,
    #[serde(rename = "macroKeyMissing")]
    MacroKeyMissing,
    #[serde(rename = "macroUnavailable")]
    MacroUnavailable,
    #[serde(rename = "disclosureReview")]
    DisclosureReview,
    #[serde(rename = "noDisclosure")]
    NoDisclosure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum UiMacroFactorKind {
    #[serde(rename = "longRate")]
    LongRate,
    #[serde(rename = "usdKrw")]
    UsdKrw,
    #[serde(rename = "oilPrice")]
    OilPrice,
    #[serde(rename = "volatility")]
    Volatility,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct UiMacroFactor {
    pub kind: UiMacroFactorKind,
    pub latest: String,
    #[serde(rename = "zScore")]
    pub z_score: String,
    #[serde(rename = "asOf")]
    pub as_of: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct UiResearchLayerCard {
    pub status: UiLayerStatus,
    #[serde(rename = "heldCount")]
    pub held_count: u32,
    pub factors: Vec<UiMacroFactor>,
    pub metrics: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ResearchSection {
    pub status: ResearchStatus,
    #[serde(rename = "asOf")]
    pub as_of: Option<String>,
    pub entries: Vec<ResearchEntry>,
    pub sources: Vec<ResearchSource>,
    #[serde(default)]
    pub notices: Vec<ResearchNotice>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde(rename = "comparisonRows")]
    pub comparison_rows: Vec<UiQuantComparisonRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde(rename = "layerCards")]
    pub layer_cards: Vec<UiResearchLayerCard>,
}

impl ResearchSection {
    fn status(status: ResearchStatus) -> Self {
        Self {
            status,
            as_of: None,
            entries: Vec::new(),
            sources: Vec::new(),
            notices: Vec::new(),
            comparison_rows: Vec::new(),
            layer_cards: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Type)]
pub struct DashboardResearch {
    pub holdings: ResearchSection,
    pub candidates: ResearchSection,
    pub economy: ResearchSection,
}

#[derive(Serialize, Deserialize)]
struct Cached {
    scope: String,
    at: i64,
    section: ResearchSection,
}

type ReadResearch =
    dyn Fn() -> BoxFuture<'static, Result<DashboardResearch, IpcError>> + Send + Sync;
type DiscoverCandidatesJobFn = dyn Fn(
        domain::Timestamp,
    ) -> BoxFuture<'static, Result<scheduler::CandidateDiscoveryOutcome, scheduler::JobError>>
    + Send
    + Sync;
pub struct DashboardReader {
    read: Box<ReadResearch>,
    discover: Box<DiscoverCandidatesJobFn>,
}
impl std::fmt::Debug for DashboardReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DashboardReader")
    }
}

impl DashboardReader {
    pub fn new<R: Runtime, P: PortTypes>(app: AppHandle<R>) -> Self {
        let locks = [
            Arc::new(Mutex::new(None)),
            Arc::new(Mutex::new(None)),
            Arc::new(Mutex::new(None)),
        ];
        let scheduled_app = app.clone();
        let scheduled_lock = Arc::clone(&locks[1]);
        Self {
            read: Box::new(move || {
                let handle = app.clone();
                let [hold_lock, candidate_lock, economy_lock] = locks.clone();
                Box::pin(async move {
                    let ports = handle.try_state::<Ports<P>>().ok_or(IpcError {
                        kind: IpcErrorKind::Retryable,
                    })?;
                    let inventory = inputs::holdings(&ports).await;
                    let (holdings, mut candidates) = match inventory {
                        Ok(book) => (
                            section::<R, P>(
                                &handle,
                                DashboardCacheKey::Holdings,
                                book.clone(),
                                hold_lock,
                            )
                            .await,
                            section::<R, P>(
                                &handle,
                                DashboardCacheKey::Candidates,
                                book,
                                candidate_lock,
                            )
                            .await,
                        ),
                        Err(()) => (
                            ResearchSection::status(ResearchStatus::Failed),
                            ResearchSection::status(ResearchStatus::Failed),
                        ),
                    };
                    let directory = handle.try_state::<crate::holdings_link::InstrumentDirectory>();
                    refresh_details(&mut candidates, directory.as_deref());
                    let economy =
                        section::<R, P>(&handle, DashboardCacheKey::Economy, None, economy_lock)
                            .await;
                    Ok(DashboardResearch {
                        holdings,
                        candidates,
                        economy,
                    })
                })
            }),
            discover: Box::new(move |now| {
                let handle = scheduled_app.clone();
                let lock = Arc::clone(&scheduled_lock);
                Box::pin(async move { run_scheduled_discovery::<R, P>(&handle, now, lock).await })
            }),
        }
    }

    pub fn discover_candidates(
        &self,
        now: domain::Timestamp,
    ) -> BoxFuture<'static, Result<scheduler::CandidateDiscoveryOutcome, scheduler::JobError>> {
        (self.discover)(now)
    }
}

fn same_kst_day(stored_unix: i64, now: domain::Timestamp) -> bool {
    let kst = domain::OffsetSeconds::new(32_400);
    let Ok(stored_ts) = domain::Timestamp::from_parts(
        domain::UnixSeconds::new(stored_unix),
        domain::Nanosecond::new(0),
        domain::OffsetSeconds::new(0),
    ) else {
        return false;
    };
    stored_ts
        .date_at_offset(kst)
        .ok()
        .zip(now.date_at_offset(kst).ok())
        .is_some_and(|(stored_day, current_day)| stored_day == current_day)
}

fn already_discovered_today(payload: Option<&str>, scope: &str, now: domain::Timestamp) -> bool {
    let Some(cached) = payload.and_then(|raw| serde_json::from_str::<Cached>(raw).ok()) else {
        return false;
    };
    if cached.scope != scope {
        return false;
    }
    match cached.section.status {
        ResearchStatus::Ready => {
            fresh(&cached, scope, now).is_some() || same_kst_day(cached.at, now)
        }
        ResearchStatus::Empty => {
            history::rested(DashboardCacheKey::Candidates, payload, scope, now).is_some()
        }
        ResearchStatus::Failed | ResearchStatus::Refreshing => false,
    }
}

fn discovery_outcome(
    section: &ResearchSection,
) -> Result<scheduler::CandidateDiscoveryOutcome, scheduler::JobError> {
    match section.status {
        ResearchStatus::Ready => {
            let count = section.entries.len().max(section.comparison_rows.len());
            let found = u32::try_from(count).ok().unwrap_or(u32::MAX);
            Ok(scheduler::CandidateDiscoveryOutcome::Found(found))
        }
        ResearchStatus::Empty => Ok(scheduler::CandidateDiscoveryOutcome::Empty),
        ResearchStatus::Failed | ResearchStatus::Refreshing => Err(
            scheduler::JobError::ExecutionFailed(String::from("candidate_discovery_incomplete")),
        ),
    }
}

async fn persist_scheduled_discovery(
    rows: &SqliteRepositories,
    kept: Vec<history::Shown>,
    cached: &Cached,
    routes: &[inputs::Route],
) -> Result<(), scheduler::JobError> {
    let stored = history::Stored {
        shown: history::extended(kept, &cached.section, routes, cached.at),
        cached,
    };
    let encoded = serde_json::to_string(&stored)
        .map_err(|error| scheduler::JobError::StorageFailure(format!("{error:?}")))?;
    rows.save_dashboard_section(
        DashboardCacheKey::Candidates,
        DashboardCacheDocument::new(encoded),
    )
    .await
    .map(|_written| ())
    .map_err(|error| scheduler::JobError::StorageFailure(format!("{error:?}")))
}

async fn generate_candidates_with_timeout<R: Runtime, P: PortTypes>(
    handle: &AppHandle<R>,
    ports: &Ports<P>,
    book: &inputs::Book,
    now: domain::Timestamp,
) -> Result<(ResearchSection, Vec<inputs::Route>), scheduler::JobError> {
    tokio::time::timeout(
        std::time::Duration::from_secs(180),
        generate::generate(
            handle,
            ports,
            DashboardCacheKey::Candidates,
            Some(book),
            now,
        ),
    )
    .await
    .map_err(|_elapsed| {
        scheduler::JobError::ExecutionFailed(String::from("candidate_discovery_timeout"))
    })
}

async fn run_scheduled_discovery<R: Runtime, P: PortTypes>(
    handle: &AppHandle<R>,
    now: domain::Timestamp,
    lock: Arc<Mutex<Option<Cached>>>,
) -> Result<scheduler::CandidateDiscoveryOutcome, scheduler::JobError> {
    let ports = handle
        .try_state::<Ports<P>>()
        .ok_or_else(|| scheduler::JobError::PortUnavailable(String::from("ports")))?;
    let rows = handle
        .try_state::<Arc<SqliteRepositories>>()
        .ok_or_else(|| scheduler::JobError::PortUnavailable(String::from("repositories")))?;
    let Some(book) = inputs::holdings(&ports)
        .await
        .map_err(|()| scheduler::JobError::ExecutionFailed(String::from("holdings_unavailable")))?
    else {
        return Ok(scheduler::CandidateDiscoveryOutcome::Empty);
    };
    let scope = book.candidates_scope.clone();
    let mut slot = lock.lock().await;
    let payload = rows
        .dashboard_section(DashboardCacheKey::Candidates)
        .await
        .map_err(|error| scheduler::JobError::StorageFailure(format!("{error:?}")))?;
    if already_discovered_today(
        payload.as_ref().map(DashboardCacheDocument::as_str),
        &scope,
        now,
    ) {
        return Ok(scheduler::CandidateDiscoveryOutcome::AlreadyFresh);
    }
    let kept = history::kept(rows.inner().as_ref(), now)
        .await
        .map_err(|()| scheduler::JobError::StorageFailure(String::from("candidate_history")))?;
    let (result, routes) = generate_candidates_with_timeout(handle, &ports, &book, now).await?;
    if result.status == ResearchStatus::Failed {
        *slot = Some(Cached {
            scope,
            at: *ports.clock.now().utc_seconds().as_i64(),
            section: ResearchSection::status(ResearchStatus::Failed),
        });
        return Err(scheduler::JobError::ExecutionFailed(String::from(
            "candidate_discovery_failed",
        )));
    }
    let cached = Cached {
        scope,
        at: *ports.clock.now().utc_seconds().as_i64(),
        section: result,
    };
    let outcome = discovery_outcome(&cached.section)?;
    persist_scheduled_discovery(&rows, kept, &cached, &routes).await?;
    *slot = None;
    Ok(outcome)
}

fn refresh_details(
    candidates: &mut ResearchSection,
    directory: Option<&crate::holdings_link::InstrumentDirectory>,
) {
    for entry in &mut candidates.entries {
        let found = entry
            .symbol
            .as_ref()
            .and_then(|raw| domain::Symbol::try_new(raw).ok())
            .and_then(|symbol| directory?.name(&symbol));
        entry.detail = match found {
            Some(name) => {
                entry.display_name = Some(name.as_str().to_owned());
                ResearchDetail::Available
            }
            None => ResearchDetail::Unavailable,
        };
    }
    for row in &mut candidates.comparison_rows {
        let found = domain::Symbol::try_new(&row.symbol)
            .ok()
            .and_then(|symbol| directory?.name(&symbol));
        if let Some(name) = found {
            name.as_str().clone_into(&mut row.display_name);
            row.detail = ResearchDetail::Available;
        }
    }
}

fn current_section(
    payload: Option<&str>,
    scope: &str,
    now: domain::Timestamp,
) -> Option<ResearchSection> {
    let cached: Cached = serde_json::from_str(payload?).ok()?;
    fresh(&cached, scope, now)
}

fn fresh(cached: &Cached, scope: &str, now: domain::Timestamp) -> Option<ResearchSection> {
    let ttl = match cached.section.status {
        ResearchStatus::Ready => 21_600,
        ResearchStatus::Failed | ResearchStatus::Empty => 300,
        ResearchStatus::Refreshing => return None,
    };
    let age = now.utc_seconds().as_i64().checked_sub(cached.at)?;
    (cached.scope == scope && (0..ttl).contains(&age)).then(|| cached.section.clone())
}

async fn section<R: Runtime, P: PortTypes>(
    app: &AppHandle<R>,
    key: DashboardCacheKey,
    book: Option<Arc<inputs::Book>>,
    lock: Arc<Mutex<Option<Cached>>>,
) -> ResearchSection {
    let scope = match (key, &book) {
        (DashboardCacheKey::Economy, _) => String::from("market"),
        (DashboardCacheKey::Holdings, Some(value)) => value.holdings_scope.clone(),
        (DashboardCacheKey::Candidates, Some(value)) => value.candidates_scope.clone(),
        (DashboardCacheKey::Holdings | DashboardCacheKey::Candidates, None) => {
            return ResearchSection::status(ResearchStatus::Empty);
        }
    };
    let Ok(guard) = lock.try_lock_owned() else {
        return ResearchSection::status(ResearchStatus::Refreshing);
    };
    let Some(rows) = app
        .try_state::<Arc<SqliteRepositories>>()
        .map(|rows| Arc::clone(rows.inner()))
    else {
        return ResearchSection::status(ResearchStatus::Failed);
    };
    let Some(ports) = app.try_state::<Ports<P>>() else {
        return ResearchSection::status(ResearchStatus::Failed);
    };
    let now = ports.clock.now();
    if let Some(failed) = guard.as_ref().and_then(|cached| fresh(cached, &scope, now)) {
        return failed;
    }
    let Ok(payload) = rows.dashboard_section(key).await else {
        return ResearchSection::status(ResearchStatus::Failed);
    };
    let document = payload.as_ref().map(DashboardCacheDocument::as_str);
    if let Some(section) = current_section(document, &scope, now)
        .or_else(|| history::rested(key, document, &scope, now))
    {
        return section;
    }
    let handle = app.clone();
    let _task = tauri::async_runtime::spawn(async move {
        let mut slot = guard;
        refresh::<R, P>(handle, key, book, scope, &mut slot).await;
    });
    ResearchSection::status(ResearchStatus::Refreshing)
}

async fn refresh<R: Runtime, P: PortTypes>(
    handle: AppHandle<R>,
    key: DashboardCacheKey,
    book: Option<Arc<inputs::Book>>,
    scope: String,
    slot: &mut Option<Cached>,
) {
    let Some(ports) = handle.try_state::<Ports<P>>() else {
        return;
    };
    let Some(rows) = handle.try_state::<Arc<SqliteRepositories>>() else {
        return;
    };
    let trail = match key {
        DashboardCacheKey::Candidates => {
            history::kept(rows.inner().as_ref(), ports.clock.now()).await
        }
        DashboardCacheKey::Holdings | DashboardCacheKey::Economy => Ok(Vec::new()),
    };
    let Ok(kept) = trail else {
        *slot = Some(Cached {
            scope,
            at: *ports.clock.now().utc_seconds().as_i64(),
            section: ResearchSection::status(ResearchStatus::Failed),
        });
        return;
    };
    let (result, routes) = match tokio::time::timeout(
        std::time::Duration::from_secs(180),
        generate::generate(&handle, &ports, key, book.as_deref(), ports.clock.now()),
    )
    .await
    {
        Ok(generated) => generated,
        Err(_elapsed) => (ResearchSection::status(ResearchStatus::Failed), Vec::new()),
    };
    let cached = Cached {
        scope,
        at: *ports.clock.now().utc_seconds().as_i64(),
        section: result,
    };
    let stored = history::Stored {
        shown: history::extended(kept, &cached.section, &routes, cached.at),
        cached: &cached,
    };
    let saved = match serde_json::to_string(&stored) {
        Ok(encoded) => rows
            .save_dashboard_section(key, DashboardCacheDocument::new(encoded))
            .await
            .is_ok(),
        Err(_invalid) => false,
    };
    *slot = if saved {
        None
    } else {
        Some(Cached {
            section: ResearchSection::status(ResearchStatus::Failed),
            ..cached
        })
    };
}

#[tauri::command]
#[specta::specta]
pub async fn get_dashboard_research<R: Runtime>(
    app: AppHandle<R>,
) -> Result<DashboardResearch, IpcError> {
    let reader = app.try_state::<DashboardReader>().ok_or(IpcError {
        kind: IpcErrorKind::Retryable,
    })?;
    (reader.read)().await
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod layer_tests;

#[cfg(test)]
mod deadline_tests;
