pub(crate) mod deterministic;
pub(crate) mod generate;
mod history;
pub(crate) mod inputs;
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
pub enum ResearchReason {
    #[serde(rename = "noConnectorOrAccount")]
    NoConnectorOrAccount,
    #[serde(rename = "noHoldings")]
    NoHoldings,
    #[serde(rename = "noQualifiedCandidates")]
    NoQualifiedCandidates,
    #[serde(rename = "notRunYet")]
    NotRunYet,
    #[serde(rename = "accountSyncPending")]
    AccountSyncPending,
    #[serde(rename = "accountSyncFailed")]
    AccountSyncFailed,
    #[serde(rename = "marketDataUnavailable")]
    MarketDataUnavailable,
    #[serde(rename = "aiUnavailable")]
    AiUnavailable,
    #[serde(rename = "timedOut")]
    TimedOut,
    #[serde(rename = "storageUnavailable")]
    StorageUnavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum ResearchNotice {
    #[serde(rename = "krWarningsUnread")]
    KrWarningsUnread,
    #[serde(rename = "usWarningsUnread")]
    UsWarningsUnread,
    #[serde(rename = "aiSummaryWithheld")]
    AiSummaryWithheld,
    #[serde(rename = "partialAccountSync")]
    PartialAccountSync,
    #[serde(rename = "aiSummaryUnavailable")]
    AiSummaryUnavailable,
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
pub enum UiRecommendationGrade {
    #[serde(rename = "strongRecommend")]
    StrongRecommend,
    #[serde(rename = "positiveReview")]
    PositiveReview,
    #[serde(rename = "neutralWatch")]
    NeutralWatch,
    #[serde(rename = "cautiousHold")]
    CautiousHold,
    #[serde(rename = "avoid")]
    Avoid,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum UiCandidateMarket {
    #[default]
    #[serde(rename = "kr")]
    Kr,
    #[serde(rename = "us")]
    Us,
}

impl UiCandidateMarket {
    #[must_use]
    pub const fn from_known(market: domain::KnownMarket) -> Self {
        match market {
            domain::KnownMarket::Kr => Self::Kr,
            domain::KnownMarket::Us => Self::Us,
        }
    }

    #[must_use]
    pub fn infer(symbol: &str) -> Self {
        Self::from_known(crate::remembered_fundamentals::infer_symbol_market(symbol))
    }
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
    #[serde(rename = "secContactMissing")]
    SecContactMissing,
    #[serde(rename = "noFinancials")]
    NoFinancials,
    #[serde(rename = "financialFormat")]
    FinancialFormat,
    #[serde(rename = "unreadableStatements")]
    UnreadableStatements,
    #[serde(rename = "noShareCount")]
    NoShareCount,
    #[serde(rename = "notCommonShare")]
    NotCommonShare,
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

const fn default_grade_for_legacy() -> UiRecommendationGrade {
    UiRecommendationGrade::NeutralWatch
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
    #[serde(default = "default_grade_for_legacy")]
    pub grade: UiRecommendationGrade,
    #[serde(default)]
    #[serde(rename = "vsWeakestHolding")]
    pub vs_weakest_holding: Option<String>,
    #[serde(rename = "swapHint")]
    pub swap_hint: UiSwapHint,
    pub caution: Option<UiCautionCode>,
    #[serde(rename = "fiscalYear")]
    pub fiscal_year: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct UiResearchProgress {
    pub completed: String,
    pub total: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveResearchWork {
    Holdings,
    Candidates,
    Economy,
    Backfill,
}

mod wire {
    use super::{
        ResearchDetail, ResearchEntry, ResearchNotice, ResearchReason, ResearchSource,
        ResearchStatus, UiCandidateMarket, UiComparisonData, UiQuantRole, UiQuantScores,
        UiResearchLayerCard, UiResearchProgress,
    };
    use serde::{Deserialize, Serialize};
    use specta::Type;

    #[derive(Debug, Clone, Serialize, Deserialize, Type)]
    pub(super) struct UiQuantComparisonRow {
        pub(super) symbol: String,
        #[serde(rename = "displayName")]
        pub(super) display_name: String,
        #[serde(default)]
        pub(super) market: UiCandidateMarket,
        pub(super) role: UiQuantRole,
        pub(super) detail: ResearchDetail,
        pub(super) data: UiComparisonData,
        pub(super) scores: Option<UiQuantScores>,
    }

    #[derive(Debug, Clone, Serialize, Deserialize, Type)]
    pub(super) struct ResearchSection {
        pub(super) status: ResearchStatus,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[specta(optional)]
        pub(super) reason: Option<ResearchReason>,
        #[serde(rename = "asOf")]
        pub(super) as_of: Option<String>,
        pub(super) entries: Vec<ResearchEntry>,
        pub(super) sources: Vec<ResearchSource>,
        #[serde(default)]
        pub(super) notices: Vec<ResearchNotice>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[serde(rename = "comparisonRows")]
        pub(super) comparison_rows: Vec<UiQuantComparisonRow>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[serde(rename = "layerCards")]
        pub(super) layer_cards: Vec<UiResearchLayerCard>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[specta(optional)]
        pub(super) progress: Option<UiResearchProgress>,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    from = "wire::UiQuantComparisonRow",
    into = "wire::UiQuantComparisonRow"
)]
pub struct UiQuantComparisonRow {
    pub symbol: String,
    pub display_name: String,
    pub role: UiQuantRole,
    pub detail: ResearchDetail,
    pub data: UiComparisonData,
    pub scores: Option<UiQuantScores>,
}

impl From<UiQuantComparisonRow> for wire::UiQuantComparisonRow {
    fn from(row: UiQuantComparisonRow) -> Self {
        let market = UiCandidateMarket::infer(&row.symbol);
        Self {
            symbol: row.symbol,
            display_name: row.display_name,
            market,
            role: row.role,
            detail: row.detail,
            data: row.data,
            scores: row.scores,
        }
    }
}

impl From<wire::UiQuantComparisonRow> for UiQuantComparisonRow {
    fn from(wire: wire::UiQuantComparisonRow) -> Self {
        Self {
            symbol: wire.symbol,
            display_name: wire.display_name,
            role: wire.role,
            detail: wire.detail,
            data: wire.data,
            scores: wire.scores,
        }
    }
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

fn section_progress(rows: &[UiQuantComparisonRow]) -> Option<UiResearchProgress> {
    let total = rows.len();
    let deferred = rows
        .iter()
        .filter(|row| match row.data {
            UiComparisonData::Deferred => true,
            UiComparisonData::Scored
            | UiComparisonData::KeyMissing
            | UiComparisonData::SecContactMissing
            | UiComparisonData::NoFinancials
            | UiComparisonData::FinancialFormat
            | UiComparisonData::UnreadableStatements
            | UiComparisonData::NoShareCount
            | UiComparisonData::NotCommonShare
            | UiComparisonData::NotCollected
            | UiComparisonData::ShortHistory
            | UiComparisonData::FetchFailed => false,
        })
        .count();
    if deferred == 0 {
        return None;
    }
    Some(UiResearchProgress {
        completed: total.saturating_sub(deferred).to_string(),
        total: total.to_string(),
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(from = "wire::ResearchSection", into = "wire::ResearchSection")]
pub struct ResearchSection {
    pub status: ResearchStatus,
    pub reason: Option<ResearchReason>,
    pub as_of: Option<String>,
    pub entries: Vec<ResearchEntry>,
    pub sources: Vec<ResearchSource>,
    pub notices: Vec<ResearchNotice>,
    pub comparison_rows: Vec<UiQuantComparisonRow>,
    pub layer_cards: Vec<UiResearchLayerCard>,
}

impl From<ResearchSection> for wire::ResearchSection {
    fn from(section: ResearchSection) -> Self {
        let progress = section_progress(&section.comparison_rows);
        Self {
            status: section.status,
            reason: section.reason,
            as_of: section.as_of,
            entries: section.entries,
            sources: section.sources,
            notices: section.notices,
            comparison_rows: section
                .comparison_rows
                .into_iter()
                .map(wire::UiQuantComparisonRow::from)
                .collect(),
            layer_cards: section.layer_cards,
            progress,
        }
    }
}

impl From<wire::ResearchSection> for ResearchSection {
    fn from(wire: wire::ResearchSection) -> Self {
        Self {
            status: wire.status,
            reason: wire.reason,
            as_of: wire.as_of,
            entries: wire.entries,
            sources: wire.sources,
            notices: wire.notices,
            comparison_rows: wire
                .comparison_rows
                .into_iter()
                .map(UiQuantComparisonRow::from)
                .collect(),
            layer_cards: wire.layer_cards,
        }
    }
}

impl ResearchSection {
    fn status(status: ResearchStatus) -> Self {
        Self {
            status,
            reason: None,
            as_of: None,
            entries: Vec::new(),
            sources: Vec::new(),
            notices: Vec::new(),
            comparison_rows: Vec::new(),
            layer_cards: Vec::new(),
        }
    }

    fn with_reason(status: ResearchStatus, reason: ResearchReason) -> Self {
        Self {
            reason: Some(reason),
            ..Self::status(status)
        }
    }

    fn push_notice(&mut self, notice: ResearchNotice) {
        if !self.notices.contains(&notice) {
            self.notices.push(notice);
        }
    }
}

#[derive(Debug, Clone, Serialize, Type)]
pub struct DashboardResearch {
    #[specta(type = wire::ResearchSection)]
    pub holdings: ResearchSection,
    #[specta(type = wire::ResearchSection)]
    pub candidates: ResearchSection,
    #[specta(type = wire::ResearchSection)]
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
    locks: [Arc<Mutex<Option<Cached>>>; 3],
    backfill: Arc<Mutex<DeferredBackfillTracker>>,
}
impl std::fmt::Debug for DashboardReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DashboardReader")
    }
}

async fn read_dashboard<R: Runtime, P: PortTypes>(
    handle: AppHandle<R>,
    locks: [Arc<Mutex<Option<Cached>>>; 3],
    backfill: Arc<Mutex<DeferredBackfillTracker>>,
) -> Result<DashboardResearch, IpcError> {
    let [hold_lock, candidate_lock, economy_lock] = locks;
    let ports = handle.try_state::<Ports<P>>().ok_or(IpcError {
        kind: IpcErrorKind::Retryable,
    })?;
    let accounts = inputs::selected_accounts(&ports);
    let account_ids = inputs::account_ids(&accounts);
    let inventory = inputs::holdings_for(&ports, &accounts).await;
    let (holdings, mut candidates) = match inventory {
        Ok(book) => {
            let holdings = section::<R, P>(
                &handle,
                DashboardCacheKey::Holdings,
                book.clone(),
                hold_lock,
            )
            .await;
            let candidates = section::<R, P>(
                &handle,
                DashboardCacheKey::Candidates,
                book.clone(),
                Arc::clone(&candidate_lock),
            )
            .await;
            schedule_deferred_backfill_if_needed::<R, P>(
                &handle,
                book,
                &candidates,
                candidate_lock,
                backfill,
            )
            .await;
            (holdings, candidates)
        }
        Err(failure) => (
            fallback_on_inventory_failure::<R, P>(
                &handle,
                DashboardCacheKey::Holdings,
                &account_ids,
                failure,
            )
            .await,
            fallback_on_inventory_failure::<R, P>(
                &handle,
                DashboardCacheKey::Candidates,
                &account_ids,
                failure,
            )
            .await,
        ),
    };
    let directory = handle.try_state::<crate::holdings_link::InstrumentDirectory>();
    refresh_details(&mut candidates, directory.as_deref());
    let economy = section::<R, P>(&handle, DashboardCacheKey::Economy, None, economy_lock).await;
    Ok(DashboardResearch {
        holdings,
        candidates,
        economy,
    })
}

impl DashboardReader {
    pub fn new<R: Runtime, P: PortTypes>(app: AppHandle<R>) -> Self {
        let locks = [
            Arc::new(Mutex::new(None)),
            Arc::new(Mutex::new(None)),
            Arc::new(Mutex::new(None)),
        ];
        let _memory_registered = app.manage(deterministic::ComparisonMemory::default());
        let backfill = Arc::new(Mutex::new(DeferredBackfillTracker::default()));
        let scheduled_app = app.clone();
        let scheduled_lock = Arc::clone(&locks[1]);
        let reader_locks = locks.clone();
        let reader_backfill = Arc::clone(&backfill);
        Self {
            read: Box::new(move || {
                let handle = app.clone();
                let locks_copy = locks.clone();
                let backfill_copy = Arc::clone(&backfill);
                Box::pin(
                    async move { read_dashboard::<R, P>(handle, locks_copy, backfill_copy).await },
                )
            }),
            discover: Box::new(move |now| {
                let handle = scheduled_app.clone();
                let lock = Arc::clone(&scheduled_lock);
                Box::pin(async move { run_scheduled_discovery::<R, P>(&handle, now, lock).await })
            }),
            locks: reader_locks,
            backfill: reader_backfill,
        }
    }

    #[must_use]
    pub fn active_work(&self) -> Vec<ActiveResearchWork> {
        let mut active = Vec::new();
        for (lock, work) in [
            (&self.locks[0], ActiveResearchWork::Holdings),
            (&self.locks[1], ActiveResearchWork::Candidates),
            (&self.locks[2], ActiveResearchWork::Economy),
        ] {
            if lock.try_lock().is_err() {
                active.push(work);
            }
        }
        if self
            .backfill
            .try_lock()
            .is_ok_and(|guard| guard.in_flight == BackfillFlight::Running)
        {
            active.push(ActiveResearchWork::Backfill);
        }
        active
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

const READY_TTL_SECONDS: i64 = 21_600;
const STALE_READY_TTL_SECONDS: i64 = 604_800;
const RETRY_TTL_SECONDS: i64 = 300;
const DEFERRED_BACKFILL_INTERVAL_SECONDS: i64 = 60;
const MAX_DEFERRED_BACKFILL_ATTEMPTS: u8 = 3;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum BackfillFlight {
    #[default]
    Idle,
    Running,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BackfillClaim {
    Claimed,
    Skipped,
}

#[derive(Debug, Default)]
struct DeferredBackfillTracker {
    report_key: Option<(String, i64)>,
    attempts: u8,
    last_attempt_at: Option<i64>,
    in_flight: BackfillFlight,
}

impl DeferredBackfillTracker {
    fn try_claim(&mut self, scope: &str, report_at: i64, now_unix: i64) -> BackfillClaim {
        match self.in_flight {
            BackfillFlight::Running => return BackfillClaim::Skipped,
            BackfillFlight::Idle => {}
        }
        let same_report = self
            .report_key
            .as_ref()
            .is_some_and(|(stored_scope, stored_at)| {
                stored_scope == scope && *stored_at == report_at
            });
        if !same_report {
            self.report_key = Some((scope.to_owned(), report_at));
            self.attempts = 0_u8;
            self.last_attempt_at = None;
        }
        if self.attempts >= MAX_DEFERRED_BACKFILL_ATTEMPTS {
            return BackfillClaim::Skipped;
        }
        let anchor = self.last_attempt_at.unwrap_or(report_at);
        let ready = now_unix
            .checked_sub(anchor)
            .is_some_and(|elapsed| elapsed >= DEFERRED_BACKFILL_INTERVAL_SECONDS);
        if !ready {
            return BackfillClaim::Skipped;
        }
        self.attempts = self.attempts.saturating_add(1_u8);
        self.last_attempt_at = Some(now_unix);
        self.in_flight = BackfillFlight::Running;
        BackfillClaim::Claimed
    }

    const fn pending_round(&self) -> BackfillRound {
        if self.attempts >= MAX_DEFERRED_BACKFILL_ATTEMPTS {
            BackfillRound::Final
        } else {
            BackfillRound::Retry
        }
    }

    fn finish(&mut self, finished_unix: i64) {
        self.in_flight = BackfillFlight::Idle;
        self.last_attempt_at = Some(
            self.last_attempt_at
                .map_or(finished_unix, |prev| prev.max(finished_unix)),
        );
    }
}

struct DeferredBackfillTarget {
    scope: String,
    at: i64,
    candidate_pool: Vec<domain::Symbol>,
}

fn has_deferred_comparison_rows(section: &ResearchSection) -> bool {
    section.comparison_rows.iter().any(|row| match row.data {
        UiComparisonData::Deferred => true,
        UiComparisonData::Scored
        | UiComparisonData::KeyMissing
        | UiComparisonData::SecContactMissing
        | UiComparisonData::NoFinancials
        | UiComparisonData::FinancialFormat
        | UiComparisonData::UnreadableStatements
        | UiComparisonData::NoShareCount
        | UiComparisonData::NotCommonShare
        | UiComparisonData::NotCollected
        | UiComparisonData::ShortHistory
        | UiComparisonData::FetchFailed => false,
    })
}

fn deferred_candidate_pool(section: &ResearchSection) -> Vec<domain::Symbol> {
    section
        .comparison_rows
        .iter()
        .filter(|row| match row.role {
            UiQuantRole::Candidate => true,
            UiQuantRole::Held => false,
        })
        .filter_map(|row| domain::Symbol::try_new(&row.symbol).ok())
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BackfillRound {
    Retry,
    Final,
}

#[derive(Clone, Copy)]
struct BackfillJob<'a> {
    target: &'a DeferredBackfillTarget,
    round: BackfillRound,
}

enum BackfillOutcome {
    Rows(Vec<UiQuantComparisonRow>),
    TimedOut,
}

fn settle_final_round(rows: Vec<UiQuantComparisonRow>) -> Vec<UiQuantComparisonRow> {
    rows.into_iter()
        .map(|mut row| {
            row.data = match row.data {
                UiComparisonData::Deferred => UiComparisonData::FetchFailed,
                kept @ (UiComparisonData::Scored
                | UiComparisonData::KeyMissing
                | UiComparisonData::SecContactMissing
                | UiComparisonData::NoFinancials
                | UiComparisonData::FinancialFormat
                | UiComparisonData::UnreadableStatements
                | UiComparisonData::NoShareCount
                | UiComparisonData::NotCommonShare
                | UiComparisonData::NotCollected
                | UiComparisonData::ShortHistory
                | UiComparisonData::FetchFailed) => kept,
            };
            row
        })
        .collect()
}

const fn is_scored(data: UiComparisonData) -> bool {
    match data {
        UiComparisonData::Scored => true,
        UiComparisonData::Deferred
        | UiComparisonData::KeyMissing
        | UiComparisonData::SecContactMissing
        | UiComparisonData::NoFinancials
        | UiComparisonData::FinancialFormat
        | UiComparisonData::UnreadableStatements
        | UiComparisonData::NoShareCount
        | UiComparisonData::NotCommonShare
        | UiComparisonData::NotCollected
        | UiComparisonData::ShortHistory
        | UiComparisonData::FetchFailed => false,
    }
}

fn keeps_every_score(shown: &[UiQuantComparisonRow], next: &[UiQuantComparisonRow]) -> bool {
    shown.iter().filter(|row| is_scored(row.data)).all(|row| {
        next.iter()
            .any(|kept| kept.symbol == row.symbol && kept.role == row.role && is_scored(kept.data))
    })
}

fn backfilled_rows(
    shown: &[UiQuantComparisonRow],
    outcome: BackfillOutcome,
    round: BackfillRound,
) -> Option<Vec<UiQuantComparisonRow>> {
    let replacement = match outcome {
        BackfillOutcome::Rows(rows) => Some(rows),
        BackfillOutcome::TimedOut => None,
    }
    .filter(|rows| {
        rows.iter().any(|row| match row.role {
            UiQuantRole::Candidate => true,
            UiQuantRole::Held => false,
        }) && keeps_every_score(shown, rows)
    });
    match (round, replacement) {
        (BackfillRound::Retry, Some(rows)) => Some(rows),
        (BackfillRound::Retry, None) => None,
        (BackfillRound::Final, Some(rows)) => Some(settle_final_round(rows)),
        (BackfillRound::Final, None) => Some(settle_final_round(shown.to_vec())),
    }
}

async fn persist_backfilled_rows<Rows: DashboardCache>(
    rows: &Rows,
    candidate_lock: &Mutex<Option<Cached>>,
    job: BackfillJob<'_>,
    outcome: BackfillOutcome,
    now: domain::Timestamp,
) {
    let BackfillJob { target, round } = job;
    let _guard = candidate_lock.lock().await;
    let Ok(payload) = rows.dashboard_section(DashboardCacheKey::Candidates).await else {
        return;
    };
    let document = payload.as_ref().map(DashboardCacheDocument::as_str);
    let Some(mut latest) = document.and_then(|raw| serde_json::from_str::<Cached>(raw).ok()) else {
        return;
    };
    if latest.scope != target.scope
        || latest.at != target.at
        || latest.section.status != ResearchStatus::Ready
    {
        return;
    }
    let Some(next_rows) = backfilled_rows(&latest.section.comparison_rows, outcome, round) else {
        return;
    };
    let preserved_shown = history::trail(document, now);
    latest.section.comparison_rows = next_rows;
    let stored = history::Stored {
        shown: preserved_shown,
        cached: &latest,
    };
    if let Ok(encoded) = serde_json::to_string(&stored) {
        let _saved = rows
            .save_dashboard_section(
                DashboardCacheKey::Candidates,
                DashboardCacheDocument::new(encoded),
            )
            .await;
    }
}

async fn backfill_deferred_with_store<R: Runtime, P: PortTypes, Rows: DashboardCache>(
    handle: &AppHandle<R>,
    rows: &Rows,
    book: Option<&inputs::Book>,
    candidate_lock: &Mutex<Option<Cached>>,
    target: &DeferredBackfillTarget,
) {
    backfill_deferred_round::<R, P, Rows>(
        handle,
        rows,
        book,
        candidate_lock,
        BackfillJob {
            target,
            round: BackfillRound::Retry,
        },
    )
    .await;
}

async fn backfill_deferred_round<R: Runtime, P: PortTypes, Rows: DashboardCache>(
    handle: &AppHandle<R>,
    rows: &Rows,
    book: Option<&inputs::Book>,
    candidate_lock: &Mutex<Option<Cached>>,
    job: BackfillJob<'_>,
) {
    let Some(ports) = handle.try_state::<Ports<P>>() else {
        return;
    };
    let now = ports.clock.now();
    let outcome = tokio::time::timeout(
        std::time::Duration::from_secs(150),
        deterministic::build_comparison_rows_in(
            handle,
            &ports,
            deterministic::ComparisonScope {
                book,
                candidate_pool: &job.target.candidate_pool,
                now,
            },
            Some(&deterministic::ReportKey {
                scope: job.target.scope.clone(),
                at: job.target.at,
            }),
        ),
    )
    .await
    .map_or(BackfillOutcome::TimedOut, BackfillOutcome::Rows);
    persist_backfilled_rows(rows, candidate_lock, job, outcome, ports.clock.now()).await;
}

async fn load_deferred_backfill_target<Rows: DashboardCache>(
    rows: &Rows,
    scope: &str,
    resolved: &ResearchSection,
) -> Option<DeferredBackfillTarget> {
    let candidate_pool = deferred_candidate_pool(resolved);
    if candidate_pool.is_empty() {
        return None;
    }
    let payload = rows
        .dashboard_section(DashboardCacheKey::Candidates)
        .await
        .ok()?;
    let cached: Cached = payload
        .as_ref()
        .map(DashboardCacheDocument::as_str)
        .and_then(|raw| serde_json::from_str(raw).ok())?;
    if cached.scope != scope
        || cached.section.status != ResearchStatus::Ready
        || !has_deferred_comparison_rows(&cached.section)
    {
        return None;
    }
    Some(DeferredBackfillTarget {
        scope: cached.scope,
        at: cached.at,
        candidate_pool,
    })
}

async fn run_backfill_round<R: Runtime, P: PortTypes, Rows: DashboardCache>(
    handle: &AppHandle<R>,
    store: &Rows,
    book: Option<&inputs::Book>,
    candidate_lock: &Mutex<Option<Cached>>,
    job: BackfillJob<'_>,
) {
    match job.round {
        BackfillRound::Retry => {
            backfill_deferred_with_store::<R, P, Rows>(
                handle,
                store,
                book,
                candidate_lock,
                job.target,
            )
            .await;
        }
        BackfillRound::Final => {
            backfill_deferred_round::<R, P, Rows>(handle, store, book, candidate_lock, job).await;
        }
    }
}

async fn schedule_deferred_backfill_if_needed<R: Runtime, P: PortTypes>(
    app: &AppHandle<R>,
    book: Option<Arc<inputs::Book>>,
    resolved: &ResearchSection,
    candidate_lock: Arc<Mutex<Option<Cached>>>,
    backfill: Arc<Mutex<DeferredBackfillTracker>>,
) {
    if resolved.status != ResearchStatus::Ready || !has_deferred_comparison_rows(resolved) {
        return;
    }
    let Some(current_book) = book else {
        return;
    };
    let Some(ports) = app.try_state::<Ports<P>>() else {
        return;
    };
    let Some(rows) = app.try_state::<Arc<SqliteRepositories>>() else {
        return;
    };
    let Some(target) = load_deferred_backfill_target(
        rows.inner().as_ref(),
        &current_book.candidates_scope,
        resolved,
    )
    .await
    else {
        return;
    };
    let now_unix = *ports.clock.now().utc_seconds().as_i64();
    let claim = backfill
        .lock()
        .await
        .try_claim(&target.scope, target.at, now_unix);
    match claim {
        BackfillClaim::Skipped => return,
        BackfillClaim::Claimed => {}
    }
    let round = backfill.lock().await.pending_round();
    let handle = app.clone();
    let _task = tauri::async_runtime::spawn(async move {
        if let Some(store) = handle.try_state::<Arc<SqliteRepositories>>() {
            run_backfill_round::<R, P, SqliteRepositories>(
                &handle,
                store.inner().as_ref(),
                Some(current_book.as_ref()),
                &candidate_lock,
                BackfillJob {
                    target: &target,
                    round,
                },
            )
            .await;
        }
        let finished_unix = handle
            .try_state::<Ports<P>>()
            .map_or(now_unix, |state| *state.clock.now().utc_seconds().as_i64());
        backfill.lock().await.finish(finished_unix);
    });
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

async fn generate_candidates_or_forget<R: Runtime, P: PortTypes>(
    handle: &AppHandle<R>,
    ports: &Ports<P>,
    book: &inputs::Book,
    now: domain::Timestamp,
) -> Result<(ResearchSection, Vec<inputs::Route>), scheduler::JobError> {
    forget_when_failed(
        handle,
        generate_candidates_with_timeout(handle, ports, book, now).await,
    )
    .await
}

async fn forget_when_failed<R: Runtime>(
    handle: &AppHandle<R>,
    generated: Result<(ResearchSection, Vec<inputs::Route>), scheduler::JobError>,
) -> Result<(ResearchSection, Vec<inputs::Route>), scheduler::JobError> {
    let failed = generated
        .as_ref()
        .map_or(true, |(section, _routes)| is_failed_status(section.status));
    if failed {
        deterministic::forget_unsealed_comparison(handle).await;
    }
    generated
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

const fn is_failed_status(status: ResearchStatus) -> bool {
    match status {
        ResearchStatus::Failed => true,
        ResearchStatus::Ready | ResearchStatus::Empty | ResearchStatus::Refreshing => false,
    }
}

fn store_failed_slot<P: PortTypes>(
    slot: &mut Option<Cached>,
    ports: &Ports<P>,
    scope: String,
    section: ResearchSection,
) {
    *slot = Some(Cached {
        scope,
        at: *ports.clock.now().utc_seconds().as_i64(),
        section,
    });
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
    let Some(book) = inputs::holdings(&ports).await.map_err(|_failure| {
        scheduler::JobError::ExecutionFailed(String::from("holdings_unavailable"))
    })?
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
    let (result, routes) = match generate_candidates_or_forget(handle, &ports, &book, now).await {
        Ok(generated) => generated,
        Err(error) => {
            store_failed_slot(
                &mut slot,
                &ports,
                scope,
                ResearchSection::with_reason(ResearchStatus::Failed, ResearchReason::TimedOut),
            );
            return Err(error);
        }
    };
    if is_failed_status(result.status) {
        store_failed_slot(&mut slot, &ports, scope, result);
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
    seal_candidate_report(handle, DashboardCacheKey::Candidates, &cached).await;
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
        ResearchStatus::Ready => READY_TTL_SECONDS,
        ResearchStatus::Failed | ResearchStatus::Empty => RETRY_TTL_SECONDS,
        ResearchStatus::Refreshing => return None,
    };
    let age = now.utc_seconds().as_i64().checked_sub(cached.at)?;
    (cached.scope == scope && (0..ttl).contains(&age)).then(|| cached.section.clone())
}

const fn inventory_failure_reason(failure: inputs::InventoryFailure) -> ResearchReason {
    match failure {
        inputs::InventoryFailure::SyncPending => ResearchReason::AccountSyncPending,
        inputs::InventoryFailure::SyncFailed => ResearchReason::AccountSyncFailed,
        inputs::InventoryFailure::StorageFailed => ResearchReason::StorageUnavailable,
    }
}

fn recent_ready_section(
    payload: Option<&str>,
    key: DashboardCacheKey,
    accounts: &[i64],
    now: domain::Timestamp,
) -> Option<ResearchSection> {
    if accounts.is_empty() {
        return None;
    }
    let cached: Cached = serde_json::from_str(payload?).ok()?;
    match cached.section.status {
        ResearchStatus::Ready => {}
        ResearchStatus::Empty | ResearchStatus::Failed | ResearchStatus::Refreshing => return None,
    }
    let cached_accounts = inputs::scope_accounts(key, &cached.scope)?;
    if cached_accounts.as_slice() != accounts {
        return None;
    }
    let age = now.utc_seconds().as_i64().checked_sub(cached.at)?;
    (0..STALE_READY_TTL_SECONDS)
        .contains(&age)
        .then_some(cached.section)
}

fn stale_ready_section(
    payload: Option<&str>,
    key: DashboardCacheKey,
    book: Option<&inputs::Book>,
    now: domain::Timestamp,
) -> Option<ResearchSection> {
    let cached: Cached = serde_json::from_str(payload?).ok()?;
    match cached.section.status {
        ResearchStatus::Ready => {}
        ResearchStatus::Empty | ResearchStatus::Failed | ResearchStatus::Refreshing => return None,
    }
    let scope_matches = match key {
        DashboardCacheKey::Economy => cached.scope == "market",
        DashboardCacheKey::Holdings | DashboardCacheKey::Candidates => {
            let accounts = book.map_or(&[][..], inputs::Book::account_ids);
            !accounts.is_empty()
                && inputs::scope_accounts(key, &cached.scope)
                    .is_some_and(|cached_accounts| cached_accounts.as_slice() == accounts)
        }
    };
    if !scope_matches {
        return None;
    }
    let age = now.utc_seconds().as_i64().checked_sub(cached.at)?;
    (0..STALE_READY_TTL_SECONDS)
        .contains(&age)
        .then_some(cached.section)
}

fn refreshing_with_stale(stale: Option<ResearchSection>) -> ResearchSection {
    match stale {
        Some(previous) => ResearchSection {
            status: ResearchStatus::Refreshing,
            reason: None,
            ..previous
        },
        None => ResearchSection::status(ResearchStatus::Refreshing),
    }
}

async fn fallback_with_cache<Rows: DashboardCache>(
    rows: Option<&Rows>,
    now: domain::Timestamp,
    key: DashboardCacheKey,
    accounts: &[i64],
    failure: inputs::InventoryFailure,
) -> ResearchSection {
    match failure {
        inputs::InventoryFailure::StorageFailed => {
            return ResearchSection::with_reason(
                ResearchStatus::Failed,
                ResearchReason::StorageUnavailable,
            );
        }
        inputs::InventoryFailure::SyncPending | inputs::InventoryFailure::SyncFailed => {}
    }
    if let Some(store) = rows
        && let Ok(payload) = store.dashboard_section(key).await
        && let Some(mut cached) = recent_ready_section(
            payload.as_ref().map(DashboardCacheDocument::as_str),
            key,
            accounts,
            now,
        )
    {
        cached.push_notice(ResearchNotice::PartialAccountSync);
        return cached;
    }
    ResearchSection::with_reason(ResearchStatus::Failed, inventory_failure_reason(failure))
}

async fn fallback_on_inventory_failure<R: Runtime, P: PortTypes>(
    app: &AppHandle<R>,
    key: DashboardCacheKey,
    accounts: &[i64],
    failure: inputs::InventoryFailure,
) -> ResearchSection {
    let Some(ports) = app.try_state::<Ports<P>>() else {
        return ResearchSection::with_reason(
            ResearchStatus::Failed,
            inventory_failure_reason(failure),
        );
    };
    let rows = app.try_state::<Arc<SqliteRepositories>>();
    fallback_with_cache(
        rows.as_deref().map(Arc::as_ref),
        ports.clock.now(),
        key,
        accounts,
        failure,
    )
    .await
}

struct EmptySection {
    scope: String,
    section: ResearchSection,
}

enum SectionScope {
    Scope(String),
    PersistEmpty(EmptySection),
    Immediate(ResearchSection),
}

fn resolve_scope(key: DashboardCacheKey, book: Option<&inputs::Book>) -> SectionScope {
    match (key, book) {
        (DashboardCacheKey::Economy, _) => SectionScope::Scope(String::from("market")),
        (DashboardCacheKey::Holdings, Some(value)) if !value.has_holdings() => {
            SectionScope::PersistEmpty(EmptySection {
                scope: value.holdings_scope.clone(),
                section: ResearchSection::with_reason(
                    ResearchStatus::Empty,
                    ResearchReason::NoHoldings,
                ),
            })
        }
        (DashboardCacheKey::Holdings, Some(value)) => {
            SectionScope::Scope(value.holdings_scope.clone())
        }
        (DashboardCacheKey::Candidates, Some(value)) => {
            SectionScope::Scope(value.candidates_scope.clone())
        }
        (DashboardCacheKey::Holdings | DashboardCacheKey::Candidates, None) => {
            SectionScope::Immediate(ResearchSection::with_reason(
                ResearchStatus::Empty,
                ResearchReason::NoConnectorOrAccount,
            ))
        }
    }
}

fn is_recorded_no_holdings(cached: &Cached, scope: &str) -> bool {
    if cached.scope != scope {
        return false;
    }
    match cached.section.status {
        ResearchStatus::Empty => match cached.section.reason {
            Some(ResearchReason::NoHoldings) => true,
            Some(
                ResearchReason::NoConnectorOrAccount
                | ResearchReason::NoQualifiedCandidates
                | ResearchReason::NotRunYet
                | ResearchReason::AccountSyncPending
                | ResearchReason::AccountSyncFailed
                | ResearchReason::MarketDataUnavailable
                | ResearchReason::AiUnavailable
                | ResearchReason::TimedOut
                | ResearchReason::StorageUnavailable,
            )
            | None => false,
        },
        ResearchStatus::Ready | ResearchStatus::Failed | ResearchStatus::Refreshing => false,
    }
}

async fn persist_empty_section<Rows: DashboardCache>(
    rows: Option<&Rows>,
    now: domain::Timestamp,
    key: DashboardCacheKey,
    empty: EmptySection,
    lock: Arc<Mutex<Option<Cached>>>,
) -> ResearchSection {
    let Some(store) = rows else {
        return empty.section;
    };
    let Ok(mut guard) = lock.try_lock_owned() else {
        return ResearchSection::status(ResearchStatus::Refreshing);
    };
    let Ok(existing) = store.dashboard_section(key).await else {
        return ResearchSection::with_reason(
            ResearchStatus::Failed,
            ResearchReason::StorageUnavailable,
        );
    };
    let already_recorded = existing
        .as_ref()
        .map(DashboardCacheDocument::as_str)
        .and_then(|raw| serde_json::from_str::<Cached>(raw).ok())
        .is_some_and(|cached| is_recorded_no_holdings(&cached, &empty.scope));
    if !already_recorded {
        let cached = Cached {
            scope: empty.scope,
            at: *now.utc_seconds().as_i64(),
            section: empty.section.clone(),
        };
        let Ok(encoded) = serde_json::to_string(&cached) else {
            return ResearchSection::with_reason(
                ResearchStatus::Failed,
                ResearchReason::StorageUnavailable,
            );
        };
        if store
            .save_dashboard_section(key, DashboardCacheDocument::new(encoded))
            .await
            .is_err()
        {
            return ResearchSection::with_reason(
                ResearchStatus::Failed,
                ResearchReason::StorageUnavailable,
            );
        }
    }
    *guard = None;
    empty.section
}

enum SectionResolution {
    Done(ResearchSection),
    NeedsRefresh {
        scope: String,
        guard: tokio::sync::OwnedMutexGuard<Option<Cached>>,
        stale: Option<ResearchSection>,
    },
}

async fn resolve_while_refreshing<R: Runtime, P: PortTypes, Rows: DashboardCache>(
    app: &AppHandle<R>,
    rows: Option<&Rows>,
    key: DashboardCacheKey,
    book: Option<&inputs::Book>,
) -> ResearchSection {
    let Some(store) = rows else {
        return ResearchSection::status(ResearchStatus::Refreshing);
    };
    let Ok(payload) = store.dashboard_section(key).await else {
        return ResearchSection::with_reason(
            ResearchStatus::Failed,
            ResearchReason::StorageUnavailable,
        );
    };
    let stale = app.try_state::<Ports<P>>().and_then(|ports| {
        stale_ready_section(
            payload.as_ref().map(DashboardCacheDocument::as_str),
            key,
            book,
            ports.clock.now(),
        )
    });
    refreshing_with_stale(stale)
}

async fn resolve_section_with_store<R: Runtime, P: PortTypes, Rows: DashboardCache>(
    app: &AppHandle<R>,
    rows: Option<&Rows>,
    key: DashboardCacheKey,
    book: Option<&inputs::Book>,
    lock: Arc<Mutex<Option<Cached>>>,
) -> SectionResolution {
    let scope = match resolve_scope(key, book) {
        SectionScope::Scope(value) => value,
        SectionScope::Immediate(immediate) => return SectionResolution::Done(immediate),
        SectionScope::PersistEmpty(empty) => {
            let Some(ports) = app.try_state::<Ports<P>>() else {
                return SectionResolution::Done(ResearchSection::with_reason(
                    ResearchStatus::Failed,
                    ResearchReason::StorageUnavailable,
                ));
            };
            return SectionResolution::Done(
                persist_empty_section(rows, ports.clock.now(), key, empty, lock).await,
            );
        }
    };
    let Ok(guard) = lock.try_lock_owned() else {
        return SectionResolution::Done(
            resolve_while_refreshing::<R, P, Rows>(app, rows, key, book).await,
        );
    };
    let Some(store) = rows else {
        return SectionResolution::Done(ResearchSection::with_reason(
            ResearchStatus::Failed,
            ResearchReason::StorageUnavailable,
        ));
    };
    let Some(ports) = app.try_state::<Ports<P>>() else {
        return SectionResolution::Done(ResearchSection::with_reason(
            ResearchStatus::Failed,
            ResearchReason::StorageUnavailable,
        ));
    };
    let now = ports.clock.now();
    if let Some(failed) = guard.as_ref().and_then(|cached| fresh(cached, &scope, now)) {
        return SectionResolution::Done(failed);
    }
    let Ok(payload) = store.dashboard_section(key).await else {
        return SectionResolution::Done(ResearchSection::with_reason(
            ResearchStatus::Failed,
            ResearchReason::StorageUnavailable,
        ));
    };
    let document = payload.as_ref().map(DashboardCacheDocument::as_str);
    if let Some(found) = current_section(document, &scope, now)
        .or_else(|| history::rested(key, document, &scope, now))
    {
        return SectionResolution::Done(found);
    }
    let stale = stale_ready_section(document, key, book, now);
    SectionResolution::NeedsRefresh {
        scope,
        guard,
        stale,
    }
}

async fn section<R: Runtime, P: PortTypes>(
    app: &AppHandle<R>,
    key: DashboardCacheKey,
    book: Option<Arc<inputs::Book>>,
    lock: Arc<Mutex<Option<Cached>>>,
) -> ResearchSection {
    let rows = app.try_state::<Arc<SqliteRepositories>>();
    match resolve_section_with_store::<R, P, SqliteRepositories>(
        app,
        rows.as_deref().map(Arc::as_ref),
        key,
        book.as_deref(),
        lock,
    )
    .await
    {
        SectionResolution::Done(resolved) => resolved,
        SectionResolution::NeedsRefresh {
            scope,
            guard,
            stale,
        } => {
            let handle = app.clone();
            let _task = tauri::async_runtime::spawn(async move {
                let mut slot = guard;
                refresh::<R, P>(handle, key, book, scope, &mut slot).await;
            });
            refreshing_with_stale(stale)
        }
    }
}

async fn persist_refreshed_section<Store: DashboardCache + Sync>(
    rows: &Store,
    key: DashboardCacheKey,
    kept: Vec<history::Shown>,
    routes: &[inputs::Route],
    cached: Cached,
) -> Option<Cached> {
    let stored = history::Stored {
        shown: history::extended(kept, &cached.section, routes, cached.at),
        cached: &cached,
    };
    let saved = match serde_json::to_string(&stored) {
        Ok(encoded) => rows
            .save_dashboard_section(key, DashboardCacheDocument::new(encoded))
            .await
            .is_ok(),
        Err(_invalid) => false,
    };
    if saved {
        None
    } else {
        Some(Cached {
            section: ResearchSection::with_reason(
                ResearchStatus::Failed,
                ResearchReason::StorageUnavailable,
            ),
            ..cached
        })
    }
}

pub(crate) fn merge_withheld_fallback(
    mut fresh: ResearchSection,
    previous: Option<&ResearchSection>,
) -> ResearchSection {
    if fresh.entries.is_empty()
        && fresh.notices.contains(&ResearchNotice::AiSummaryWithheld)
        && let Some(prev) = previous
        && !prev.entries.is_empty()
    {
        fresh.entries.clone_from(&prev.entries);
    }
    fresh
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
    let previous = rows
        .dashboard_section(key)
        .await
        .ok()
        .flatten()
        .and_then(|doc| {
            stale_ready_section(Some(doc.as_str()), key, book.as_deref(), ports.clock.now())
        });
    let trail = match key {
        DashboardCacheKey::Candidates => {
            history::kept(rows.inner().as_ref(), ports.clock.now()).await
        }
        DashboardCacheKey::Holdings | DashboardCacheKey::Economy => Ok(Vec::new()),
    };
    let Ok(kept) = trail else {
        store_failed_slot(
            slot,
            &ports,
            scope,
            ResearchSection::with_reason(
                ResearchStatus::Failed,
                ResearchReason::StorageUnavailable,
            ),
        );
        return;
    };
    let (result, routes) = generate_or_time_out(&handle, &ports, key, book.as_deref()).await;
    let section = merge_withheld_fallback(result, previous.as_ref());
    let cached = Cached {
        scope,
        at: *ports.clock.now().utc_seconds().as_i64(),
        section,
    };
    *slot = settle_refreshed(
        &handle,
        rows.inner().as_ref(),
        Refreshed {
            key,
            kept,
            routes,
            cached,
        },
    )
    .await;
}

async fn generate_or_time_out<R: Runtime, P: PortTypes>(
    handle: &AppHandle<R>,
    ports: &Ports<P>,
    key: DashboardCacheKey,
    book: Option<&inputs::Book>,
) -> (ResearchSection, Vec<inputs::Route>) {
    match tokio::time::timeout(
        std::time::Duration::from_secs(180),
        generate::generate(handle, ports, key, book, ports.clock.now()),
    )
    .await
    {
        Ok(generated) => generated,
        Err(_elapsed) => (
            ResearchSection::with_reason(ResearchStatus::Failed, ResearchReason::TimedOut),
            Vec::new(),
        ),
    }
}

struct Refreshed {
    key: DashboardCacheKey,
    kept: Vec<history::Shown>,
    routes: Vec<inputs::Route>,
    cached: Cached,
}

async fn settle_refreshed<R: Runtime, Store: DashboardCache + Sync>(
    handle: &AppHandle<R>,
    store: &Store,
    refreshed: Refreshed,
) -> Option<Cached> {
    seal_candidate_report(handle, refreshed.key, &refreshed.cached).await;
    if is_failed_status(refreshed.cached.section.status) {
        return Some(refreshed.cached);
    }
    persist_refreshed_section(
        store,
        refreshed.key,
        refreshed.kept,
        &refreshed.routes,
        refreshed.cached,
    )
    .await
}

async fn seal_candidate_report<R: Runtime>(
    handle: &AppHandle<R>,
    key: DashboardCacheKey,
    cached: &Cached,
) {
    match (key, is_failed_status(cached.section.status)) {
        (DashboardCacheKey::Candidates, false) => {
            deterministic::seal_comparison_memory(
                handle,
                deterministic::ReportKey {
                    scope: cached.scope.clone(),
                    at: cached.at,
                },
            )
            .await;
        }
        (DashboardCacheKey::Candidates, true) => {
            deterministic::forget_unsealed_comparison(handle).await;
        }
        (DashboardCacheKey::Holdings | DashboardCacheKey::Economy, false | true) => {}
    }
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

#[cfg(test)]
mod reason_tests;

#[cfg(test)]
mod throughput_tests;

#[cfg(test)]
mod multi_market_tests;

#[cfg(test)]
mod swr_tests;

#[cfg(test)]
mod transient_tests;

#[cfg(test)]
mod financial_gap_tests;

#[cfg(test)]
mod comparison_memory_tests;

#[cfg(test)]
mod backfill_round_tests;

#[cfg(test)]
mod ready_sector_tests;

#[cfg(test)]
mod financial_sector_tests;

#[cfg(test)]
mod report_memory_tests;

#[cfg(test)]
mod score_keeping_tests;
