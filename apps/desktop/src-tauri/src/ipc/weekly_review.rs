use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use application::{
    AnalysisFailure, ClassifiedError, StoredScorecardUpdate, StoredWeeklyFinding,
    StoredWeeklyFindings, StoredWeeklyNarrative, StoredWeeklyReview, SystemPortError,
    WeeklyReviewReader,
};
use domain::{DisplayInstrumentName, ExcludedSecurityType, SectorId};
use serde::Serialize;
use specta::Type;
use store_sqlite::SqliteRepositories;
use tauri::{AppHandle, Manager, Runtime};

use super::briefing::kst_iso;
use super::error::{IpcError, IpcErrorKind};
use super::live_telemetry::managed_now_kst;
use super::state::BoxFuture;
use crate::holdings_link::InstrumentDirectory;
use crate::platform::job_settings::ScheduleIpcState;
use crate::sector_classes::SectorClasses;

pub trait WeeklyReviewSource: Send + Sync {
    fn latest(&self) -> BoxFuture<'_, Result<Option<StoredWeeklyReview>, SystemPortError>>;
}

struct RepositoryWeeklyReview<R>(Arc<R>);

impl<R: WeeklyReviewReader + 'static> WeeklyReviewSource for RepositoryWeeklyReview<R> {
    fn latest(&self) -> BoxFuture<'_, Result<Option<StoredWeeklyReview>, SystemPortError>> {
        Box::pin(async move { self.0.latest_weekly_review().await })
    }
}

#[derive(Clone)]
pub struct WeeklyReviewIpcState(Arc<dyn WeeklyReviewSource>);

impl fmt::Debug for WeeklyReviewIpcState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("WeeklyReviewIpcState")
    }
}

impl WeeklyReviewIpcState {
    #[must_use]
    pub fn new(source: Arc<dyn WeeklyReviewSource>) -> Self {
        Self(source)
    }

    #[must_use]
    pub fn from_repository<R: WeeklyReviewReader + 'static>(repository: Arc<R>) -> Self {
        Self(Arc::new(RepositoryWeeklyReview(repository)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiWeeklyReviewStatus {
    #[serde(rename = "empty")]
    Empty,
    #[serde(rename = "ready")]
    Ready,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiWeeklyFindingsStatus {
    #[serde(rename = "checked")]
    Checked,
    #[serde(rename = "unavailable")]
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiWeeklyFindingKind {
    #[serde(rename = "instrument-cap")]
    InstrumentCap,
    #[serde(rename = "instrument-warning")]
    InstrumentWarning,
    #[serde(rename = "sector-cap")]
    SectorCap,
    #[serde(rename = "excluded-sector")]
    ExcludedSector,
    #[serde(rename = "excluded-type")]
    ExcludedType,
    #[serde(rename = "excluded-non-common-share")]
    ExcludedNonCommonShare,
    #[serde(rename = "sector-unassigned-holdings")]
    SectorUnassignedHoldings,
    #[serde(rename = "minimum-cash")]
    MinimumCash,
    #[serde(rename = "concentration-warning")]
    ConcentrationWarning,
    #[serde(rename = "concentration-unavailable")]
    ConcentrationUnavailable,
    #[serde(rename = "unresolved-principles")]
    UnresolvedPrinciples,
    #[serde(rename = "valuation-unavailable")]
    ValuationUnavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiWeeklySecurityType {
    #[serde(rename = "stock")]
    Stock,
    #[serde(rename = "foreign-stock")]
    ForeignStock,
    #[serde(rename = "depositary-receipt")]
    DepositaryReceipt,
    #[serde(rename = "infrastructure-fund")]
    InfrastructureFund,
    #[serde(rename = "reit")]
    Reit,
    #[serde(rename = "etf")]
    Etf,
    #[serde(rename = "foreign-etf")]
    ForeignEtf,
    #[serde(rename = "etn")]
    Etn,
    #[serde(rename = "stock-warrants")]
    StockWarrants,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiWeeklyFinding {
    pub kind: UiWeeklyFindingKind,
    pub target: Option<String>,
    pub symbol: Option<String>,
    pub security_type: Option<UiWeeklySecurityType>,
    pub count: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiWeeklyScorecardStatus {
    #[serde(rename = "refreshed")]
    Refreshed,
    #[serde(rename = "failed")]
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiWeeklyNarrativeStatus {
    #[serde(rename = "written")]
    Written,
    #[serde(rename = "interrupted")]
    Interrupted,
    #[serde(rename = "unavailable")]
    Unavailable,
    #[serde(rename = "rejected")]
    Rejected,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiWeeklyReviewCard {
    pub week: String,
    pub findings_status: UiWeeklyFindingsStatus,
    pub findings: Vec<UiWeeklyFinding>,
    pub scorecard: UiWeeklyScorecardStatus,
    pub narrative_status: UiWeeklyNarrativeStatus,
    pub narrative: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub checked_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiWeeklyReviewView {
    pub status: UiWeeklyReviewStatus,
    pub card: Option<UiWeeklyReviewCard>,
}

const fn security_type(kind: ExcludedSecurityType) -> UiWeeklySecurityType {
    match kind {
        ExcludedSecurityType::Stock => UiWeeklySecurityType::Stock,
        ExcludedSecurityType::ForeignStock => UiWeeklySecurityType::ForeignStock,
        ExcludedSecurityType::DepositaryReceipt => UiWeeklySecurityType::DepositaryReceipt,
        ExcludedSecurityType::InfrastructureFund => UiWeeklySecurityType::InfrastructureFund,
        ExcludedSecurityType::Reit => UiWeeklySecurityType::Reit,
        ExcludedSecurityType::Etf => UiWeeklySecurityType::Etf,
        ExcludedSecurityType::ForeignEtf => UiWeeklySecurityType::ForeignEtf,
        ExcludedSecurityType::Etn => UiWeeklySecurityType::Etn,
        ExcludedSecurityType::StockWarrants => UiWeeklySecurityType::StockWarrants,
    }
}

fn target_label(symbol: &domain::Symbol, directory: Option<&InstrumentDirectory>) -> String {
    directory.and_then(|dir| dir.name(symbol)).map_or_else(
        || symbol.as_str().to_owned(),
        |name| format!("{} ({})", name.as_str(), symbol.as_str()),
    )
}

fn plain_finding(kind: UiWeeklyFindingKind) -> UiWeeklyFinding {
    UiWeeklyFinding {
        kind,
        target: None,
        symbol: None,
        security_type: None,
        count: None,
    }
}

fn target_finding(
    kind: UiWeeklyFindingKind,
    target: String,
    symbol: Option<String>,
) -> UiWeeklyFinding {
    UiWeeklyFinding {
        kind,
        target: Some(target),
        symbol,
        security_type: None,
        count: None,
    }
}

fn sector_label(sector: &SectorId, names: &BTreeMap<SectorId, DisplayInstrumentName>) -> String {
    names.get(sector).map_or_else(
        || sector.as_str().to_owned(),
        |name| name.as_str().to_owned(),
    )
}

fn map_finding(
    finding: &StoredWeeklyFinding,
    directory: Option<&InstrumentDirectory>,
    sector_names: &BTreeMap<SectorId, DisplayInstrumentName>,
) -> UiWeeklyFinding {
    match finding {
        StoredWeeklyFinding::InstrumentCap(symbol) => target_finding(
            UiWeeklyFindingKind::InstrumentCap,
            target_label(symbol, directory),
            Some(symbol.as_str().to_owned()),
        ),
        StoredWeeklyFinding::InstrumentWarning(symbol) => target_finding(
            UiWeeklyFindingKind::InstrumentWarning,
            target_label(symbol, directory),
            Some(symbol.as_str().to_owned()),
        ),
        StoredWeeklyFinding::SectorCap(sector) => target_finding(
            UiWeeklyFindingKind::SectorCap,
            sector_label(sector, sector_names),
            None,
        ),
        StoredWeeklyFinding::ExcludedSector(sector) => target_finding(
            UiWeeklyFindingKind::ExcludedSector,
            sector_label(sector, sector_names),
            None,
        ),
        StoredWeeklyFinding::ExcludedType(kind) => UiWeeklyFinding {
            kind: UiWeeklyFindingKind::ExcludedType,
            target: None,
            symbol: None,
            security_type: Some(security_type(*kind)),
            count: None,
        },
        StoredWeeklyFinding::ExcludedNonCommonShare => {
            plain_finding(UiWeeklyFindingKind::ExcludedNonCommonShare)
        }
        StoredWeeklyFinding::SectorUnassignedHoldings(count) => UiWeeklyFinding {
            kind: UiWeeklyFindingKind::SectorUnassignedHoldings,
            target: None,
            symbol: None,
            security_type: None,
            count: Some(count.as_u32().to_string()),
        },
        StoredWeeklyFinding::MinimumCash => plain_finding(UiWeeklyFindingKind::MinimumCash),
        StoredWeeklyFinding::ConcentrationWarning => {
            plain_finding(UiWeeklyFindingKind::ConcentrationWarning)
        }
        StoredWeeklyFinding::ConcentrationUnavailable => {
            plain_finding(UiWeeklyFindingKind::ConcentrationUnavailable)
        }
        StoredWeeklyFinding::UnresolvedPrinciples => {
            plain_finding(UiWeeklyFindingKind::UnresolvedPrinciples)
        }
        StoredWeeklyFinding::ValuationUnavailable => {
            plain_finding(UiWeeklyFindingKind::ValuationUnavailable)
        }
    }
}

#[must_use]
pub fn to_weekly_review_view(
    stored: Option<&StoredWeeklyReview>,
    directory: Option<&InstrumentDirectory>,
    sector_names: &BTreeMap<SectorId, DisplayInstrumentName>,
) -> UiWeeklyReviewView {
    let Some(review) = stored else {
        return UiWeeklyReviewView {
            status: UiWeeklyReviewStatus::Empty,
            card: None,
        };
    };
    let week = format!(
        "{:04}-{:02}-{:02}",
        review.week.year().as_i32(),
        review.week.month().as_u8(),
        review.week.day().as_u8()
    );
    let (findings_status, findings) = match &review.findings {
        StoredWeeklyFindings::Checked(items) => (
            UiWeeklyFindingsStatus::Checked,
            items
                .iter()
                .map(|item| map_finding(item, directory, sector_names))
                .collect(),
        ),
        StoredWeeklyFindings::Unavailable(reason) => (
            UiWeeklyFindingsStatus::Unavailable,
            vec![map_finding(reason, directory, sector_names)],
        ),
    };
    let scorecard = match review.scorecard {
        StoredScorecardUpdate::Refreshed => UiWeeklyScorecardStatus::Refreshed,
        StoredScorecardUpdate::Failed => UiWeeklyScorecardStatus::Failed,
    };
    let (narrative_status, narrative) = match &review.narrative {
        StoredWeeklyNarrative::Written(text) => (
            UiWeeklyNarrativeStatus::Written,
            Some(text.as_untrusted_str().to_owned()),
        ),
        StoredWeeklyNarrative::Missing(AnalysisFailure::Interrupted) => {
            (UiWeeklyNarrativeStatus::Interrupted, None)
        }
        StoredWeeklyNarrative::Missing(AnalysisFailure::Unavailable) => {
            (UiWeeklyNarrativeStatus::Unavailable, None)
        }
        StoredWeeklyNarrative::Missing(AnalysisFailure::Rejected) => {
            (UiWeeklyNarrativeStatus::Rejected, None)
        }
    };
    UiWeeklyReviewView {
        status: UiWeeklyReviewStatus::Ready,
        card: Some(UiWeeklyReviewCard {
            week,
            findings_status,
            findings,
            scorecard,
            narrative_status,
            narrative,
            checked_at: None,
        }),
    }
}

async fn weekly_review_checked_at<R: Runtime>(app: &AppHandle<R>) -> Option<String> {
    if let Some(control) = app
        .try_state::<ScheduleIpcState>()
        .map(|state| state.inner().clone())
    {
        let jobs = control.0.all_jobs().await;
        if let Some(ts) = jobs
            .into_iter()
            .find(|job| job.id == scheduler::ScheduledJobId::WeeklyReview)
            .and_then(|job| job.last_succeeded_at)
            .and_then(kst_iso)
        {
            return Some(ts);
        }
    }
    managed_now_kst(app)
}

pub async fn load_weekly_review_view(
    state: &WeeklyReviewIpcState,
    directory: Option<&InstrumentDirectory>,
    sector_names: &BTreeMap<SectorId, DisplayInstrumentName>,
) -> Result<UiWeeklyReviewView, IpcError> {
    match state.0.latest().await {
        Ok(review) => Ok(to_weekly_review_view(
            review.as_ref(),
            directory,
            sector_names,
        )),
        Err(error) => Err(IpcError::from(error.class())),
    }
}

pub async fn load_weekly_review<R: Runtime>(
    app: &AppHandle<R>,
) -> Result<UiWeeklyReviewView, IpcError> {
    let directory = app.try_state::<InstrumentDirectory>();
    let sector_names = match app
        .try_state::<Arc<SectorClasses>>()
        .map(|managed| Arc::clone(managed.inner()))
    {
        Some(service) => service.sector_names().await,
        None => BTreeMap::new(),
    };
    let mut view = if let Some(state) = app
        .try_state::<WeeklyReviewIpcState>()
        .map(|managed| managed.inner().clone())
    {
        load_weekly_review_view(&state, directory.as_deref(), &sector_names).await?
    } else {
        let Some(repositories) = app
            .try_state::<Arc<SqliteRepositories>>()
            .map(|managed| Arc::clone(managed.inner()))
        else {
            return Err(IpcError {
                kind: IpcErrorKind::NoData,
            });
        };
        let state = WeeklyReviewIpcState::from_repository(repositories);
        load_weekly_review_view(&state, directory.as_deref(), &sector_names).await?
    };
    if let Some(card) = view.card.as_mut() {
        card.checked_at = weekly_review_checked_at(app).await;
    }
    Ok(view)
}
