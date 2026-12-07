use std::fmt;
use std::sync::Arc;

use application::{
    AccountNotice, BriefingEntry, BriefingFailure, BriefingOutcome, BriefingRecord,
    BriefingRepository, BriefingSource, ClassifiedError, EvidenceCoverage, EvidenceNumber,
    MarketFigures, MarketNote, ReplyCause, StructuredBriefing, StructuredBriefingRepository,
    SystemPortError,
};
use domain::{
    BriefingCauseKind, BriefingImportance, BriefingRate, CauseCertainty, FigureGap,
    ImportanceReason, InformationSource, KnownMarket, Money, OffsetSeconds, RatioQuotient,
    RiskDisclosureKind, Timestamp, TotalScope,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, Runtime};

use super::error::{IpcError, IpcErrorKind};
use super::event::{UiBriefingId, UiInformationSource};
use super::portfolio::{UiDirection, UiMoney};
use super::state::BoxFuture;

const KST_OFFSET: i32 = 32_400;
const PAST_LIMIT: usize = 30;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct GetBriefingsRequest {
    pub scope: BriefingsScope,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
pub enum BriefingsScope {
    #[serde(rename = "recent")]
    Recent,
    #[serde(rename = "weekly-review")]
    WeeklyReview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiBriefingStatus {
    #[serde(rename = "completed")]
    Completed,
    #[serde(rename = "failed")]
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiBriefingFailure {
    #[serde(rename = "none")]
    None,
    #[serde(rename = "ai-unavailable")]
    AiUnavailable,
    #[serde(rename = "rate-limited")]
    RateLimited,
    #[serde(rename = "empty")]
    Empty,
    #[serde(rename = "rejected")]
    Rejected,
    #[serde(rename = "format")]
    Format,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiBriefingSourceKind {
    #[serde(rename = "web")]
    Web,
    #[serde(rename = "news")]
    News,
    #[serde(rename = "disclosure")]
    Disclosure,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiBriefingSource {
    pub title: String,
    pub url: Option<String>,
    pub kind: UiBriefingSourceKind,
    pub cite: String,
    pub origin: UiInformationSource,
    pub observed_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiBriefingImportance {
    #[serde(rename = "warning")]
    Warning,
    #[serde(rename = "caution")]
    Caution,
    #[serde(rename = "reference")]
    Reference,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiImportanceReason {
    #[serde(rename = "rights-offering")]
    RightsOffering,
    #[serde(rename = "capital-reduction")]
    CapitalReduction,
    #[serde(rename = "inquiry")]
    Inquiry,
    #[serde(rename = "trading-halt")]
    TradingHalt,
    #[serde(rename = "administrative")]
    Administrative,
    #[serde(rename = "material-correction")]
    MaterialCorrection,
    #[serde(rename = "large-contribution")]
    LargeContribution,
    #[serde(rename = "large-move")]
    LargeMove,
    #[serde(rename = "unconfirmed-move")]
    UnconfirmedMove,
    #[serde(rename = "ex-rights")]
    ExRights,
    #[serde(rename = "conflicting-reports")]
    ConflictingReports,
    #[serde(rename = "notable-contribution")]
    NotableContribution,
    #[serde(rename = "routine")]
    Routine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiFigureState {
    #[serde(rename = "known")]
    Known,
    #[serde(rename = "no-daily-change")]
    NoDailyChange,
    #[serde(rename = "no-exchange-rate")]
    NoExchangeRate,
    #[serde(rename = "no-valuation")]
    NoValuation,
    #[serde(rename = "stale-account")]
    StaleAccount,
    #[serde(rename = "market-closed")]
    MarketClosed,
    #[serde(rename = "session-unknown")]
    SessionUnknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiBriefingMarket {
    #[serde(rename = "kr")]
    Kr,
    #[serde(rename = "us")]
    Us,
    #[serde(rename = "other")]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiEvidenceCoverage {
    #[serde(rename = "collected")]
    Collected,
    #[serde(rename = "skipped")]
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiBriefingFigure {
    pub state: UiFigureState,
    pub percent: String,
    pub direction: UiDirection,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiBriefingTotal {
    pub state: UiFigureState,
    pub amount: Option<UiMoney>,
    pub direction: UiDirection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiCauseKind {
    #[serde(rename = "disclosure")]
    Disclosure,
    #[serde(rename = "inquiry")]
    Inquiry,
    #[serde(rename = "ex-dividend")]
    ExDividend,
    #[serde(rename = "news")]
    News,
    #[serde(rename = "supply")]
    Supply,
    #[serde(rename = "market")]
    Market,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiCauseCertainty {
    #[serde(rename = "confirmed")]
    Confirmed,
    #[serde(rename = "candidate")]
    Candidate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiBriefingCause {
    pub kind: UiCauseKind,
    pub certainty: UiCauseCertainty,
    pub text: String,
    pub cites: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiBriefingConflict {
    pub first: String,
    pub second: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiBriefingEntry {
    pub symbol: String,
    pub name: String,
    pub importance: UiBriefingImportance,
    pub reason: UiImportanceReason,
    pub change: UiBriefingFigure,
    pub contribution: UiBriefingFigure,
    pub weight: UiBriefingFigure,
    pub summary: String,
    pub market: UiBriefingMarket,
    pub coverage: UiEvidenceCoverage,
    pub evidence_count: String,
    pub causes: Vec<UiBriefingCause>,
    pub conflicts: Vec<UiBriefingConflict>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiMarketNote {
    pub text: String,
    pub cites: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiTotalScope {
    #[serde(rename = "whole")]
    Whole,
    #[serde(rename = "partial")]
    Partial,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiBriefingAccount {
    #[serde(rename = "ready")]
    Ready,
    #[serde(rename = "not-received")]
    NotReceived,
    #[serde(rename = "sync-failed")]
    SyncFailed,
    #[serde(rename = "access-blocked")]
    AccessBlocked,
    #[serde(rename = "not-connected")]
    NotConnected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiMarketFiguresState {
    #[serde(rename = "listed")]
    Listed,
    #[serde(rename = "unavailable")]
    Unavailable,
    #[serde(rename = "not-included")]
    NotIncluded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiMarketFigures {
    pub state: UiMarketFiguresState,
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiBriefingDigest {
    pub warning_count: String,
    pub caution_count: String,
    pub reference_count: String,
    pub total: UiBriefingTotal,
    pub total_scope: UiTotalScope,
    pub entries: Vec<UiBriefingEntry>,
    pub market: Vec<UiMarketNote>,
    pub market_figures: UiMarketFigures,
    pub account: UiBriefingAccount,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiBriefing {
    pub id: UiBriefingId,
    pub finished_at: String,
    pub status: UiBriefingStatus,
    pub failure: UiBriefingFailure,
    pub body: String,
    pub sources: Vec<UiBriefingSource>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub digest: Option<UiBriefingDigest>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiBriefingsView {
    pub latest: Option<UiBriefing>,
    pub past: Vec<UiBriefing>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weekly_review: Option<super::weekly_review::UiWeeklyReviewView>,
}

pub trait BriefingHistory: Send + Sync {
    fn recent(&self) -> BoxFuture<'_, Result<Vec<BriefingRecord>, SystemPortError>>;
    fn recent_structured(&self) -> BoxFuture<'_, Result<Vec<StructuredBriefing>, SystemPortError>> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }
}

struct RepositoryHistory<R> {
    repository: Arc<R>,
}

impl<R: BriefingRepository + StructuredBriefingRepository + 'static> BriefingHistory
    for RepositoryHistory<R>
{
    fn recent(&self) -> BoxFuture<'_, Result<Vec<BriefingRecord>, SystemPortError>> {
        Box::pin(self.repository.recent())
    }
    fn recent_structured(&self) -> BoxFuture<'_, Result<Vec<StructuredBriefing>, SystemPortError>> {
        Box::pin(self.repository.recent_structured())
    }
}

#[derive(Clone)]
pub struct BriefingIpcState {
    history: Arc<dyn BriefingHistory>,
}

impl fmt::Debug for BriefingIpcState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BriefingIpcState")
    }
}

impl BriefingIpcState {
    #[must_use]
    pub fn from_repository<R: BriefingRepository + StructuredBriefingRepository + 'static>(
        repository: Arc<R>,
    ) -> Self {
        Self {
            history: Arc::new(RepositoryHistory { repository }),
        }
    }

    #[must_use]
    pub fn new(history: Arc<dyn BriefingHistory>) -> Self {
        Self { history }
    }
}

fn two(value: i64) -> String {
    format!("{value:02}")
}

pub(crate) fn kst_iso(at: Timestamp) -> Option<String> {
    let date = at.date_at_offset(OffsetSeconds::new(KST_OFFSET)).ok()?;
    let local = at
        .utc_seconds()
        .as_i64()
        .checked_add(i64::from(KST_OFFSET))?;
    let of_day = local.rem_euclid(86_400);
    Some(format!(
        "{:04}-{}-{}T{}:{}:{}+09:00",
        date.year().as_i32(),
        two(i64::from(*date.month().as_u8())),
        two(i64::from(*date.day().as_u8())),
        two(of_day.div_euclid(3_600)),
        two(of_day.rem_euclid(3_600).div_euclid(60)),
        two(of_day.rem_euclid(60)),
    ))
}

const fn map_failure(failure: BriefingFailure) -> UiBriefingFailure {
    match failure {
        BriefingFailure::ProviderUnavailable | BriefingFailure::IsolationRejected => {
            UiBriefingFailure::AiUnavailable
        }
        BriefingFailure::RateLimited => UiBriefingFailure::RateLimited,
        BriefingFailure::EmptyResult => UiBriefingFailure::Empty,
        BriefingFailure::PromptRejected => UiBriefingFailure::Rejected,
        BriefingFailure::FormatRejected => UiBriefingFailure::Format,
    }
}

fn map_source(index: usize, source: &BriefingSource) -> UiBriefingSource {
    UiBriefingSource {
        title: source.title.as_untrusted_str().to_owned(),
        url: source.url.as_ref().map(|url| url.as_str().to_owned()),
        kind: match source.origin {
            InformationSource::Web => UiBriefingSourceKind::Web,
            InformationSource::News(_) => UiBriefingSourceKind::News,
            InformationSource::Disclosure(_) => UiBriefingSourceKind::Disclosure,
        },
        cite: index.saturating_add(1).to_string(),
        origin: source.origin.clone().into(),
        observed_at: kst_iso(source.observed_at),
    }
}

fn map_record(record: &BriefingRecord) -> Option<UiBriefing> {
    let finished_at = kst_iso(record.finished_at)?;
    let (status, failure, body, cited) = match &record.outcome {
        BriefingOutcome::Completed {
            body,
            sources: origins,
        } => (
            UiBriefingStatus::Completed,
            UiBriefingFailure::None,
            body.as_untrusted_str().to_owned(),
            origins
                .iter()
                .enumerate()
                .map(|(index, source)| map_source(index, source))
                .collect(),
        ),
        BriefingOutcome::Failed(failure) => (
            UiBriefingStatus::Failed,
            map_failure(*failure),
            String::new(),
            Vec::new(),
        ),
    };
    Some(UiBriefing {
        id: record.id.into(),
        finished_at,
        status,
        failure,
        body,
        sources: cited,
        digest: None,
    })
}

const fn figure_state(gap: FigureGap) -> UiFigureState {
    match gap {
        FigureGap::DailyChange => UiFigureState::NoDailyChange,
        FigureGap::ExchangeRate => UiFigureState::NoExchangeRate,
        FigureGap::Valuation => UiFigureState::NoValuation,
        FigureGap::StaleAccount => UiFigureState::StaleAccount,
        FigureGap::MarketClosed => UiFigureState::MarketClosed,
        FigureGap::SessionUnknown => UiFigureState::SessionUnknown,
    }
}

fn map_figure(rate: Result<BriefingRate, FigureGap>) -> UiBriefingFigure {
    let shown = rate
        .ok()
        .zip(super::portfolio::precision(2))
        .map(|(value, digits)| {
            domain::display_quotient_percent(&RatioQuotient::Exact(value.as_ratio()), digits)
        });
    match (shown, rate) {
        (Some((percent, direction)), _) => UiBriefingFigure {
            state: UiFigureState::Known,
            percent: percent.as_str().to_owned(),
            direction: super::portfolio::ui_direction(direction),
        },
        (None, Err(gap)) => UiBriefingFigure {
            state: figure_state(gap),
            percent: String::new(),
            direction: UiDirection::Flat,
        },
        (None, Ok(_)) => UiBriefingFigure {
            state: UiFigureState::NoValuation,
            percent: String::new(),
            direction: UiDirection::Flat,
        },
    }
}

fn map_total(total: Result<Money, FigureGap>) -> UiBriefingTotal {
    let shown = total
        .ok()
        .and_then(|money| super::portfolio::signed(money, Some(String::new())));
    match (shown, total) {
        (Some(signed), _) => UiBriefingTotal {
            state: UiFigureState::Known,
            amount: Some(signed.amount),
            direction: signed.direction,
        },
        (None, Err(gap)) => UiBriefingTotal {
            state: figure_state(gap),
            amount: None,
            direction: UiDirection::Flat,
        },
        (None, Ok(_)) => UiBriefingTotal {
            state: UiFigureState::NoValuation,
            amount: None,
            direction: UiDirection::Flat,
        },
    }
}

const fn map_reason(reason: ImportanceReason) -> UiImportanceReason {
    match reason {
        ImportanceReason::RiskDisclosure(RiskDisclosureKind::RightsOffering) => {
            UiImportanceReason::RightsOffering
        }
        ImportanceReason::RiskDisclosure(RiskDisclosureKind::CapitalReduction) => {
            UiImportanceReason::CapitalReduction
        }
        ImportanceReason::RiskDisclosure(RiskDisclosureKind::Inquiry) => {
            UiImportanceReason::Inquiry
        }
        ImportanceReason::RiskDisclosure(RiskDisclosureKind::TradingHalt) => {
            UiImportanceReason::TradingHalt
        }
        ImportanceReason::RiskDisclosure(RiskDisclosureKind::Administrative) => {
            UiImportanceReason::Administrative
        }
        ImportanceReason::RiskDisclosure(RiskDisclosureKind::MaterialCorrection) => {
            UiImportanceReason::MaterialCorrection
        }
        ImportanceReason::LargeContribution => UiImportanceReason::LargeContribution,
        ImportanceReason::LargeMoveAndWeight => UiImportanceReason::LargeMove,
        ImportanceReason::UnconfirmedMove => UiImportanceReason::UnconfirmedMove,
        ImportanceReason::ExRights => UiImportanceReason::ExRights,
        ImportanceReason::ConflictingReports => UiImportanceReason::ConflictingReports,
        ImportanceReason::NotableContribution => UiImportanceReason::NotableContribution,
        ImportanceReason::Routine => UiImportanceReason::Routine,
    }
}

fn cites(numbers: &[EvidenceNumber]) -> Vec<String> {
    numbers
        .iter()
        .map(|number| number.as_usize().to_string())
        .collect()
}

fn map_cause(cause: &ReplyCause) -> UiBriefingCause {
    UiBriefingCause {
        kind: match cause.kind {
            BriefingCauseKind::Disclosure => UiCauseKind::Disclosure,
            BriefingCauseKind::Inquiry => UiCauseKind::Inquiry,
            BriefingCauseKind::ExDividend => UiCauseKind::ExDividend,
            BriefingCauseKind::News => UiCauseKind::News,
            BriefingCauseKind::Supply => UiCauseKind::Supply,
            BriefingCauseKind::Market => UiCauseKind::Market,
        },
        certainty: match cause.certainty {
            CauseCertainty::Confirmed => UiCauseCertainty::Confirmed,
            CauseCertainty::Candidate => UiCauseCertainty::Candidate,
        },
        text: cause.text.as_untrusted_str().to_owned(),
        cites: cites(&cause.evidence),
    }
}

fn map_entry(entry: &BriefingEntry) -> UiBriefingEntry {
    let mut cited: Vec<&EvidenceNumber> = entry
        .causes
        .iter()
        .flat_map(|cause| cause.evidence.iter())
        .chain(
            entry
                .conflicts
                .iter()
                .flat_map(|conflict| [&conflict.first, &conflict.second]),
        )
        .collect();
    cited.sort();
    cited.dedup();
    UiBriefingEntry {
        symbol: entry.symbol.as_str().to_owned(),
        name: entry.name.as_ref().map_or_else(
            || entry.symbol.as_str().to_owned(),
            |name| name.as_str().to_owned(),
        ),
        importance: match entry.importance {
            BriefingImportance::Warning => UiBriefingImportance::Warning,
            BriefingImportance::Caution => UiBriefingImportance::Caution,
            BriefingImportance::Reference => UiBriefingImportance::Reference,
        },
        reason: map_reason(entry.reason),
        change: map_figure(entry.figures.change()),
        contribution: map_figure(entry.figures.contribution()),
        weight: map_figure(entry.figures.weight()),
        summary: entry
            .summary
            .as_ref()
            .map_or_else(String::new, |summary| summary.as_untrusted_str().to_owned()),
        market: match entry.market {
            Some(KnownMarket::Kr) => UiBriefingMarket::Kr,
            Some(KnownMarket::Us) => UiBriefingMarket::Us,
            None => UiBriefingMarket::Other,
        },
        coverage: match entry.coverage {
            EvidenceCoverage::Collected => UiEvidenceCoverage::Collected,
            EvidenceCoverage::Skipped => UiEvidenceCoverage::Skipped,
        },
        evidence_count: cited.len().to_string(),
        causes: entry.causes.iter().map(map_cause).collect(),
        conflicts: entry
            .conflicts
            .iter()
            .map(|conflict| UiBriefingConflict {
                first: conflict.first.as_usize().to_string(),
                second: conflict.second.as_usize().to_string(),
            })
            .collect(),
    }
}

fn map_note(note: &MarketNote) -> UiMarketNote {
    UiMarketNote {
        text: note.text.as_untrusted_str().to_owned(),
        cites: cites(&note.evidence),
    }
}

fn count(entries: &[BriefingEntry], importance: BriefingImportance) -> String {
    entries
        .iter()
        .filter(|entry| entry.importance == importance)
        .count()
        .to_string()
}

fn map_structured(briefing: &StructuredBriefing) -> Option<UiBriefing> {
    Some(UiBriefing {
        id: briefing.id.into(),
        finished_at: kst_iso(briefing.finished_at)?,
        status: UiBriefingStatus::Completed,
        failure: UiBriefingFailure::None,
        body: String::new(),
        sources: briefing
            .sources
            .iter()
            .enumerate()
            .map(|(index, source)| map_source(index, source))
            .collect(),
        digest: Some(UiBriefingDigest {
            warning_count: count(&briefing.entries, BriefingImportance::Warning),
            caution_count: count(&briefing.entries, BriefingImportance::Caution),
            reference_count: count(&briefing.entries, BriefingImportance::Reference),
            total: map_total(briefing.total_daily),
            total_scope: match briefing.scope {
                TotalScope::Whole => UiTotalScope::Whole,
                TotalScope::Partial => UiTotalScope::Partial,
            },
            entries: briefing.entries.iter().map(map_entry).collect(),
            market: briefing.market.iter().map(map_note).collect(),
            market_figures: map_market_figures(&briefing.market_figures),
            account: match briefing.account {
                AccountNotice::Ready => UiBriefingAccount::Ready,
                AccountNotice::NotReceived => UiBriefingAccount::NotReceived,
                AccountNotice::SyncFailed => UiBriefingAccount::SyncFailed,
                AccountNotice::AccessBlocked => UiBriefingAccount::AccessBlocked,
                AccountNotice::NotConnected => UiBriefingAccount::NotConnected,
            },
        }),
    })
}

fn map_market_figures(figures: &MarketFigures) -> UiMarketFigures {
    match figures {
        MarketFigures::Listed(lines) => UiMarketFigures {
            state: UiMarketFiguresState::Listed,
            lines: lines
                .iter()
                .map(|line| line.as_untrusted_str().to_owned())
                .collect(),
        },
        MarketFigures::Unavailable => UiMarketFigures {
            state: UiMarketFiguresState::Unavailable,
            lines: Vec::new(),
        },
        MarketFigures::NotIncluded => UiMarketFigures {
            state: UiMarketFiguresState::NotIncluded,
            lines: Vec::new(),
        },
    }
}

#[must_use]
pub fn to_briefings_view(records: &[BriefingRecord]) -> UiBriefingsView {
    to_combined_briefings_view(records, &[])
}

#[must_use]
pub fn to_combined_briefings_view(
    records: &[BriefingRecord],
    structured: &[StructuredBriefing],
) -> UiBriefingsView {
    let mut ordered: Vec<(Timestamp, Option<UiBriefing>)> = records
        .iter()
        .map(|record| (record.finished_at, map_record(record)))
        .chain(
            structured
                .iter()
                .map(|briefing| (briefing.finished_at, map_structured(briefing))),
        )
        .collect();
    ordered.sort_by_key(|(finished_at, _)| std::cmp::Reverse(*finished_at));
    let mut mapped = ordered.into_iter().filter_map(|(_, briefing)| briefing);
    let latest = mapped.next();
    let past = mapped.take(PAST_LIMIT).collect();
    UiBriefingsView {
        latest,
        past,
        weekly_review: None,
    }
}

pub async fn load_briefings_view(state: &BriefingIpcState) -> Result<UiBriefingsView, IpcError> {
    let records = state
        .history
        .recent()
        .await
        .map_err(|error| IpcError::from(error.class()))?;
    let structured = state
        .history
        .recent_structured()
        .await
        .map_err(|error| IpcError::from(error.class()))?;
    Ok(to_combined_briefings_view(&records, &structured))
}

#[tauri::command]
#[specta::specta]
pub async fn get_briefings<R: Runtime>(
    app: AppHandle<R>,
    request: GetBriefingsRequest,
) -> Result<UiBriefingsView, IpcError> {
    match request.scope {
        BriefingsScope::Recent => {
            let managed = app
                .try_state::<BriefingIpcState>()
                .map(|state| state.inner().clone());
            match managed {
                Some(state) => load_briefings_view(&state).await,
                None => Err(IpcError {
                    kind: IpcErrorKind::NoData,
                }),
            }
        }
        BriefingsScope::WeeklyReview => {
            let weekly_review = super::weekly_review::load_weekly_review(&app).await?;
            Ok(UiBriefingsView {
                latest: None,
                past: Vec::new(),
                weekly_review: Some(weekly_review),
            })
        }
    }
}

#[cfg(test)]
mod structured_tests;
#[cfg(test)]
mod tests;
