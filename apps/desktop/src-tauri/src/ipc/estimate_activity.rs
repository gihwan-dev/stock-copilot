use std::collections::BTreeMap;
use std::sync::Arc;

use domain::{InstrumentId, Symbol};
use scheduler::{
    EstimateBoardSnapshot, EstimateStage, JobActivity, JobTriggers, ManualRunCancel,
    ManualRunRequest, ManualWait, ScheduledJobId,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, Runtime};

use super::error::{IpcError, IpcErrorKind};
use super::job_activity::{UiManualCancelOutcome, UiManualRun, UiManualRunOutcome};
use crate::estimate_flow::{EstimateFlowSlot, EstimateRuns};
use crate::holdings_link::InstrumentDirectory;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct GetEstimateActivityRequest {
    pub scope: EstimateActivityScope,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
pub enum EstimateActivityScope {
    #[serde(rename = "current")]
    Current,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiEstimateActivity {
    #[serde(rename = "queued")]
    Queued,
    #[serde(rename = "waiting-busy")]
    WaitingBusy,
    #[serde(rename = "waiting-limit")]
    WaitingLimit,
    #[serde(rename = "waiting-unavailable")]
    WaitingUnavailable,
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "updated")]
    Updated,
    #[serde(rename = "skipped")]
    Skipped,
    #[serde(rename = "failed")]
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiEstimateActivityRow {
    pub symbol: String,
    pub activity: UiEstimateActivity,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiEstimateActivityView {
    pub instruments: Vec<UiEstimateActivityRow>,
    pub manual_run: UiManualRun,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct RunInstrumentEstimateRequest {
    pub symbol: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiInstrumentRunReceipt {
    pub symbol: String,
    pub outcome: UiManualRunOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct CancelInstrumentEstimateRequest {
    pub symbol: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiInstrumentCancelReceipt {
    pub symbol: String,
    pub outcome: UiManualCancelOutcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EstimateJobs {
    pub cycle: Option<JobActivity>,
    pub single: Option<JobActivity>,
}

impl EstimateJobs {
    #[must_use]
    pub fn of(triggers: &JobTriggers) -> Self {
        Self {
            cycle: triggers.activity_of(ScheduledJobId::EstimateCycle),
            single: triggers.activity_of(ScheduledJobId::InstrumentEstimate),
        }
    }

    fn estimating(self) -> bool {
        self.cycle == Some(JobActivity::Running) || self.single == Some(JobActivity::Running)
    }
}

fn stage_activity(stage: EstimateStage, jobs: EstimateJobs) -> Option<UiEstimateActivity> {
    match stage {
        EstimateStage::Queued | EstimateStage::Running if !jobs.estimating() => None,
        EstimateStage::Queued => Some(UiEstimateActivity::Queued),
        EstimateStage::Running => Some(UiEstimateActivity::Running),
        EstimateStage::Updated => Some(UiEstimateActivity::Updated),
        EstimateStage::Skipped => Some(UiEstimateActivity::Skipped),
        EstimateStage::Failed => Some(UiEstimateActivity::Failed),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StageKind {
    InFlight,
    Settled,
}

const fn stage_kind(stage: EstimateStage) -> StageKind {
    if stage.is_in_flight() {
        StageKind::InFlight
    } else {
        StageKind::Settled
    }
}

const fn requested_activity(single: Option<JobActivity>) -> Option<UiEstimateActivity> {
    match single {
        Some(JobActivity::Queued | JobActivity::Running) => Some(UiEstimateActivity::Queued),
        Some(JobActivity::Waiting(ManualWait::Busy)) => Some(UiEstimateActivity::WaitingBusy),
        Some(JobActivity::Waiting(ManualWait::Limit)) => Some(UiEstimateActivity::WaitingLimit),
        Some(JobActivity::Waiting(ManualWait::Unavailable)) => {
            Some(UiEstimateActivity::WaitingUnavailable)
        }
        Some(JobActivity::Idle) | None => None,
    }
}

pub fn estimate_view<F: Fn(&InstrumentId) -> Option<Symbol>>(
    snapshot: &EstimateBoardSnapshot,
    jobs: EstimateJobs,
    symbol_of: F,
) -> UiEstimateActivityView {
    let staged = |wanted: StageKind| {
        snapshot
            .stages
            .iter()
            .filter(move |(_, stage)| stage_kind(*stage) == wanted)
            .filter_map(|(instrument, stage)| Some((instrument, stage_activity(*stage, jobs)?)))
    };
    let requested = snapshot
        .requested
        .iter()
        .filter_map(|instrument| Some((instrument, requested_activity(jobs.single)?)));
    let rows: BTreeMap<String, UiEstimateActivity> = staged(StageKind::Settled)
        .chain(requested)
        .chain(staged(StageKind::InFlight))
        .filter_map(|(instrument, activity)| {
            Some((symbol_of(instrument)?.as_str().to_owned(), activity))
        })
        .collect();
    UiEstimateActivityView {
        instruments: rows
            .into_iter()
            .map(|(symbol, activity)| UiEstimateActivityRow { symbol, activity })
            .collect(),
        manual_run: match jobs.single {
            Some(_) => UiManualRun::Available,
            None => UiManualRun::Unavailable,
        },
    }
}

const fn error(kind: IpcErrorKind) -> IpcError {
    IpcError { kind }
}

fn listed_instrument(directory: &InstrumentDirectory, raw: &str) -> Result<InstrumentId, IpcError> {
    let symbol = Symbol::try_new(raw).map_err(|_invalid| error(IpcErrorKind::UserFixable))?;
    directory
        .entry(&symbol)
        .map(|entry| entry.master.row().instrument_id.clone())
        .ok_or(error(IpcErrorKind::NoData))
}

pub struct EstimateRunParts<'a> {
    pub runs: &'a EstimateRuns,
    pub triggers: &'a JobTriggers,
    pub directory: &'a InstrumentDirectory,
}

impl std::fmt::Debug for EstimateRunParts<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EstimateRunParts")
    }
}

#[must_use]
pub fn load_estimate_activity(parts: &EstimateRunParts<'_>) -> UiEstimateActivityView {
    estimate_view(
        &parts.runs.board().snapshot(),
        EstimateJobs::of(parts.triggers),
        |instrument| {
            parts
                .directory
                .by_instrument(instrument)
                .map(|entry| entry.master.row().symbol.clone())
        },
    )
}

pub fn request_instrument_estimate(
    parts: &EstimateRunParts<'_>,
    request: RunInstrumentEstimateRequest,
) -> Result<UiInstrumentRunReceipt, IpcError> {
    let instrument = listed_instrument(parts.directory, &request.symbol)?;
    let outcome = match parts.runs.board().request(parts.triggers, instrument) {
        ManualRunRequest::Accepted => UiManualRunOutcome::Accepted,
        ManualRunRequest::AlreadyActive => UiManualRunOutcome::AlreadyActive,
        ManualRunRequest::UnknownJob => return Err(error(IpcErrorKind::NoData)),
    };
    Ok(UiInstrumentRunReceipt {
        symbol: request.symbol,
        outcome,
    })
}

pub fn cancel_instrument_estimate_request(
    parts: &EstimateRunParts<'_>,
    request: CancelInstrumentEstimateRequest,
) -> Result<UiInstrumentCancelReceipt, IpcError> {
    let instrument = listed_instrument(parts.directory, &request.symbol)?;
    let outcome = match parts.runs.board().cancel(parts.triggers, &instrument) {
        ManualRunCancel::Cancelled => UiManualCancelOutcome::Cancelled,
        ManualRunCancel::NotWaiting => UiManualCancelOutcome::NotWaiting,
        ManualRunCancel::UnknownJob => return Err(error(IpcErrorKind::NoData)),
    };
    Ok(UiInstrumentCancelReceipt {
        symbol: request.symbol,
        outcome,
    })
}

#[must_use]
pub fn estimate_runs<R: Runtime>(app: &AppHandle<R>) -> Option<EstimateRuns> {
    let slot = app.try_state::<EstimateFlowSlot>()?;
    slot.0.runs()
}

struct Managed {
    runs: EstimateRuns,
    triggers: Arc<JobTriggers>,
    directory: InstrumentDirectory,
}

impl Managed {
    fn of<R: Runtime>(app: &AppHandle<R>) -> Option<Self> {
        Some(Self {
            runs: estimate_runs(app)?,
            triggers: app
                .try_state::<Arc<JobTriggers>>()
                .map(|state| Arc::clone(state.inner()))?,
            directory: app
                .try_state::<InstrumentDirectory>()
                .map(|state| state.inner().clone())?,
        })
    }

    fn parts(&self) -> EstimateRunParts<'_> {
        EstimateRunParts {
            runs: &self.runs,
            triggers: &self.triggers,
            directory: &self.directory,
        }
    }
}

#[tauri::command]
#[specta::specta]
pub async fn get_estimate_activity<R: Runtime>(
    app: AppHandle<R>,
    request: GetEstimateActivityRequest,
) -> Result<UiEstimateActivityView, IpcError> {
    let GetEstimateActivityRequest {
        scope: EstimateActivityScope::Current,
    } = request;
    Ok(Managed::of(&app).map_or_else(
        || UiEstimateActivityView {
            instruments: Vec::new(),
            manual_run: UiManualRun::Unavailable,
        },
        |managed| load_estimate_activity(&managed.parts()),
    ))
}

#[tauri::command]
#[specta::specta]
pub async fn run_instrument_estimate<R: Runtime>(
    app: AppHandle<R>,
    request: RunInstrumentEstimateRequest,
) -> Result<UiInstrumentRunReceipt, IpcError> {
    let managed = Managed::of(&app).ok_or(error(IpcErrorKind::NoData))?;
    request_instrument_estimate(&managed.parts(), request)
}

#[tauri::command]
#[specta::specta]
pub async fn cancel_instrument_estimate<R: Runtime>(
    app: AppHandle<R>,
    request: CancelInstrumentEstimateRequest,
) -> Result<UiInstrumentCancelReceipt, IpcError> {
    let managed = Managed::of(&app).ok_or(error(IpcErrorKind::NoData))?;
    cancel_instrument_estimate_request(&managed.parts(), request)
}

#[cfg(test)]
mod tests;
