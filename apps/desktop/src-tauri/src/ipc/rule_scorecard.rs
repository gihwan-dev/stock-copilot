use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use application::{
    ClassifiedError, Clock, ExportRuleSignals, GetRuleSignalScorecard, RuleScorecardError,
    RuleScorecardView, RuleSignalExportReceipt, RuleSignalExportRepository,
    SignalResponseRepository, SystemPortError,
};
use domain::{
    OutcomeHorizon, Ratio, RuleDirectionScore, RuleHorizonScore, RuleInterval, RuleResponseGroup,
    RuleResponseScore, RuleSampleCount, RuleSignalDirection, RuleSignalScorecard, RuleSummary,
    RuleVersionMix,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, Runtime};

use super::briefing::kst_iso;
use super::error::{IpcError, IpcErrorKind};
use super::live_telemetry::managed_now_kst;
use super::portfolio::precision;
use super::state::BoxFuture;
use crate::platform::rule_signal_export::{AtomicRuleSignalExporter, export_directory};

#[cfg(test)]
mod export_tests;
#[cfg(test)]
mod tests;

pub trait RuleScorecardSource: Send + Sync {
    fn load(&self) -> BoxFuture<'_, Result<RuleScorecardView, RuleScorecardError>>;
}

struct RepositoryRuleScorecard<R>(Arc<R>);

impl<R: SignalResponseRepository + 'static> RuleScorecardSource for RepositoryRuleScorecard<R> {
    fn load(&self) -> BoxFuture<'_, Result<RuleScorecardView, RuleScorecardError>> {
        Box::pin(async move { GetRuleSignalScorecard::new(self.0.as_ref()).execute().await })
    }
}

#[derive(Clone)]
pub struct RuleScorecardIpcState(Arc<dyn RuleScorecardSource>);

impl fmt::Debug for RuleScorecardIpcState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RuleScorecardIpcState")
    }
}

impl RuleScorecardIpcState {
    #[must_use]
    pub fn from_repository<R: SignalResponseRepository + 'static>(repository: Arc<R>) -> Self {
        Self(Arc::new(RepositoryRuleScorecard(repository)))
    }

    #[must_use]
    pub fn from_source(source: Arc<dyn RuleScorecardSource>) -> Self {
        Self(source)
    }
}

pub trait RuleSignalExportSource: Send + Sync {
    fn export(
        &self,
        export_dir: PathBuf,
    ) -> BoxFuture<'_, Result<RuleSignalExportReceipt, SystemPortError>>;
}

struct RepositoryRuleSignalExport<R, C> {
    repository: Arc<R>,
    clock: Arc<C>,
}

impl<R: RuleSignalExportRepository + 'static, C: Clock + 'static> RuleSignalExportSource
    for RepositoryRuleSignalExport<R, C>
{
    fn export(
        &self,
        export_dir: PathBuf,
    ) -> BoxFuture<'_, Result<RuleSignalExportReceipt, SystemPortError>> {
        Box::pin(async move {
            let writer = AtomicRuleSignalExporter::new(export_dir);
            ExportRuleSignals::new(self.repository.as_ref(), &writer, self.clock.as_ref())
                .execute()
                .await
        })
    }
}

#[derive(Clone)]
pub struct RuleSignalExportIpcState(Arc<dyn RuleSignalExportSource>);

impl fmt::Debug for RuleSignalExportIpcState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RuleSignalExportIpcState")
    }
}

impl RuleSignalExportIpcState {
    #[must_use]
    pub fn from_repository<R: RuleSignalExportRepository + 'static, C: Clock + 'static>(
        repository: Arc<R>,
        clock: Arc<C>,
    ) -> Self {
        Self(Arc::new(RepositoryRuleSignalExport { repository, clock }))
    }

    #[must_use]
    pub fn from_source(source: Arc<dyn RuleSignalExportSource>) -> Self {
        Self(source)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
pub enum RuleScorecardScope {
    #[serde(rename = "all")]
    All,
    #[serde(rename = "export-rule-signals")]
    ExportRuleSignals,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct GetRuleSignalScorecardRequest {
    pub scope: RuleScorecardScope,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiRuleScorecardStatus {
    #[serde(rename = "empty")]
    Empty,
    #[serde(rename = "ready")]
    Ready,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiRuleVersionNote {
    #[serde(rename = "current-only")]
    CurrentOnly,
    #[serde(rename = "older-excluded")]
    OlderExcluded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiRuleDirection {
    #[serde(rename = "buy")]
    Buy,
    #[serde(rename = "sell")]
    Sell,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiRuleHorizon {
    #[serde(rename = "5")]
    Five,
    #[serde(rename = "20")]
    Twenty,
    #[serde(rename = "60")]
    Sixty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiRuleResponseGroup {
    #[serde(rename = "executed")]
    Executed,
    #[serde(rename = "skipped")]
    Skipped,
    #[serde(rename = "unanswered")]
    Unanswered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiRuleReadiness {
    #[serde(rename = "too-few")]
    TooFew,
    #[serde(rename = "ready")]
    Ready,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiRuleInterval {
    pub low: String,
    pub high: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiRuleSummary {
    pub readiness: UiRuleReadiness,
    pub stock: Option<String>,
    pub benchmark: Option<String>,
    pub excess: Option<String>,
    pub mae: Option<String>,
    pub interval: Option<UiRuleInterval>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiRuleResponse {
    pub group: UiRuleResponseGroup,
    pub resolved: String,
    pub summary: UiRuleSummary,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiRuleHorizonScore {
    pub horizon: UiRuleHorizon,
    pub resolved: String,
    pub pending: String,
    pub unavailable: String,
    pub summary: UiRuleSummary,
    pub responses: Vec<UiRuleResponse>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiRuleScore {
    pub direction: UiRuleDirection,
    pub signals: String,
    pub horizons: Vec<UiRuleHorizonScore>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiRuleSignalExportSummary {
    pub exported_count: String,
    pub saved_path: String,
    pub exported_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiRuleScorecard {
    pub status: UiRuleScorecardStatus,
    pub version: UiRuleVersionNote,
    pub older: String,
    pub minimum: String,
    pub rules: Vec<UiRuleScore>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub as_of: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub export_summary: Option<UiRuleSignalExportSummary>,
}

fn percent(ratio: &Ratio) -> Option<String> {
    Some(
        domain::display_percent(ratio, precision(1)?)
            .as_str()
            .to_owned(),
    )
}

fn count(value: RuleSampleCount) -> String {
    value.as_usize().to_string()
}

fn summary(value: RuleSummary) -> Option<UiRuleSummary> {
    Some(match value {
        RuleSummary::TooFew => UiRuleSummary {
            readiness: UiRuleReadiness::TooFew,
            stock: None,
            benchmark: None,
            excess: None,
            mae: None,
            interval: None,
        },
        RuleSummary::Ready(ready) => UiRuleSummary {
            readiness: UiRuleReadiness::Ready,
            stock: Some(percent(&ready.stock())?),
            benchmark: Some(percent(&ready.benchmark())?),
            excess: Some(percent(&ready.excess())?),
            mae: Some(percent(&ready.mae())?),
            interval: match ready.interval() {
                RuleInterval::Ready { lower, upper } => Some(UiRuleInterval {
                    low: percent(&lower)?,
                    high: percent(&upper)?,
                }),
                RuleInterval::NeedsMoreDays => None,
            },
        },
    })
}

const fn group(value: RuleResponseGroup) -> UiRuleResponseGroup {
    match value {
        RuleResponseGroup::Executed => UiRuleResponseGroup::Executed,
        RuleResponseGroup::Skipped => UiRuleResponseGroup::Skipped,
        RuleResponseGroup::Unanswered => UiRuleResponseGroup::Unanswered,
    }
}

fn response(value: &RuleResponseScore) -> Option<UiRuleResponse> {
    Some(UiRuleResponse {
        group: group(value.group()),
        resolved: count(value.resolved()),
        summary: summary(value.summary())?,
    })
}

const fn horizon(value: OutcomeHorizon) -> UiRuleHorizon {
    match value {
        OutcomeHorizon::Five => UiRuleHorizon::Five,
        OutcomeHorizon::Twenty => UiRuleHorizon::Twenty,
        OutcomeHorizon::Sixty => UiRuleHorizon::Sixty,
    }
}

fn horizon_score(value: &RuleHorizonScore) -> Option<UiRuleHorizonScore> {
    Some(UiRuleHorizonScore {
        horizon: horizon(value.horizon()),
        resolved: count(value.resolved()),
        pending: count(value.pending()),
        unavailable: count(value.unavailable()),
        summary: summary(value.summary())?,
        responses: value
            .responses()
            .iter()
            .map(response)
            .collect::<Option<Vec<_>>>()?,
    })
}

fn rule(value: &RuleDirectionScore) -> Option<UiRuleScore> {
    Some(UiRuleScore {
        direction: match value.direction() {
            RuleSignalDirection::Buy => UiRuleDirection::Buy,
            RuleSignalDirection::Sell => UiRuleDirection::Sell,
        },
        signals: count(value.signals()),
        horizons: value
            .horizons()
            .iter()
            .map(horizon_score)
            .collect::<Option<Vec<_>>>()?,
    })
}

fn empty() -> UiRuleScorecard {
    UiRuleScorecard {
        status: UiRuleScorecardStatus::Empty,
        version: UiRuleVersionNote::CurrentOnly,
        older: String::from("0"),
        minimum: count(domain::RULE_SCORECARD_MIN_SAMPLES),
        rules: Vec::new(),
        as_of: None,
        export_summary: None,
    }
}

fn ready(card: &RuleSignalScorecard) -> Option<UiRuleScorecard> {
    let (version, older) = match card.version_mix() {
        RuleVersionMix::CurrentOnly => (UiRuleVersionNote::CurrentOnly, String::from("0")),
        RuleVersionMix::OlderExcluded(older) => (UiRuleVersionNote::OlderExcluded, count(older)),
    };
    Some(UiRuleScorecard {
        status: UiRuleScorecardStatus::Ready,
        version,
        older,
        minimum: count(domain::RULE_SCORECARD_MIN_SAMPLES),
        rules: card
            .directions()
            .iter()
            .map(rule)
            .collect::<Option<Vec<_>>>()?,
        as_of: None,
        export_summary: None,
    })
}

pub fn to_rule_scorecard(
    loaded: Result<RuleScorecardView, RuleScorecardError>,
) -> Result<UiRuleScorecard, IpcError> {
    match loaded {
        Ok(RuleScorecardView::NoSignals) => Ok(empty()),
        Ok(RuleScorecardView::Ready(card)) => ready(&card).ok_or(IpcError {
            kind: IpcErrorKind::Bug,
        }),
        Err(RuleScorecardError::Storage(failure)) => Err(IpcError::from(failure.class())),
        Err(RuleScorecardError::Arithmetic(_)) => Err(IpcError {
            kind: IpcErrorKind::Bug,
        }),
    }
}

fn to_export_summary(
    receipt: &RuleSignalExportReceipt,
) -> Result<UiRuleSignalExportSummary, IpcError> {
    let exported_at = kst_iso(receipt.exported_at()).ok_or(IpcError {
        kind: IpcErrorKind::Bug,
    })?;
    Ok(UiRuleSignalExportSummary {
        exported_count: receipt.entry_count().as_usize().to_string(),
        saved_path: receipt.latest_path().as_path().display().to_string(),
        exported_at,
    })
}

#[tauri::command]
#[specta::specta]
pub async fn get_rule_signal_scorecard<R: Runtime>(
    app: AppHandle<R>,
    request: GetRuleSignalScorecardRequest,
) -> Result<UiRuleScorecard, IpcError> {
    match request.scope {
        RuleScorecardScope::All => {
            let state = app
                .try_state::<RuleScorecardIpcState>()
                .map(|managed| managed.inner().clone())
                .ok_or(IpcError {
                    kind: IpcErrorKind::NoData,
                })?;
            let mut view = to_rule_scorecard(state.0.load().await)?;
            view.as_of = managed_now_kst(&app);
            Ok(view)
        }
        RuleScorecardScope::ExportRuleSignals => {
            let export_state = app
                .try_state::<RuleSignalExportIpcState>()
                .map(|managed| managed.inner().clone())
                .ok_or(IpcError {
                    kind: IpcErrorKind::NoData,
                })?;
            let data_dir = app.path().app_data_dir().map_err(|_error| IpcError {
                kind: IpcErrorKind::NoData,
            })?;
            let receipt = export_state
                .0
                .export(export_directory(&data_dir))
                .await
                .map_err(|failure| IpcError::from(failure.class()))?;
            let summary = to_export_summary(&receipt)?;
            let mut view = match app
                .try_state::<RuleScorecardIpcState>()
                .map(|managed| managed.inner().clone())
            {
                Some(state) => to_rule_scorecard(state.0.load().await)?,
                None => empty(),
            };
            view.as_of = managed_now_kst(&app);
            view.export_summary = Some(summary);
            Ok(view)
        }
    }
}
