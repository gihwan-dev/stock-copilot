use scheduler::{
    JobActivity, JobKind, JobStatusSnapshot, ManualRunCancel, ManualRunRequest, ManualWait,
    ScheduledJobId,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, Runtime};

use super::data_status::{UiDataJob, data_job, scheduled_job};
use super::error::{IpcError, IpcErrorKind};
use super::event::UiEvent;
use super::event_bridge::UiEventBridge;
use crate::platform::job_settings::{ScheduleControl, ScheduleIpcState};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct GetJobActivityRequest {
    pub scope: JobActivityScope,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
pub enum JobActivityScope {
    #[serde(rename = "current")]
    Current,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiJobActivity {
    #[serde(rename = "idle")]
    Idle,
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiManualRun {
    #[serde(rename = "available")]
    Available,
    #[serde(rename = "unavailable")]
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiJobActivityRow {
    pub job: UiDataJob,
    pub activity: UiJobActivity,
    pub manual_run: UiManualRun,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiJobActivityView {
    pub jobs: Vec<UiJobActivityRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct RunDataJobRequest {
    pub job: UiDataJob,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiManualRunOutcome {
    #[serde(rename = "accepted")]
    Accepted,
    #[serde(rename = "already-active")]
    AlreadyActive,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiManualRunReceipt {
    pub job: UiDataJob,
    pub outcome: UiManualRunOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct CancelDataJobRequest {
    pub job: UiDataJob,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiManualCancelOutcome {
    #[serde(rename = "cancelled")]
    Cancelled,
    #[serde(rename = "not-waiting")]
    NotWaiting,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiManualCancelReceipt {
    pub job: UiDataJob,
    pub outcome: UiManualCancelOutcome,
}

const fn manual_run(kind: JobKind) -> UiManualRun {
    match kind {
        JobKind::AiBackground => UiManualRun::Available,
        JobKind::CodeOnly => UiManualRun::Unavailable,
    }
}

const fn ui_activity(activity: JobActivity) -> UiJobActivity {
    match activity {
        JobActivity::Idle => UiJobActivity::Idle,
        JobActivity::Queued => UiJobActivity::Queued,
        JobActivity::Waiting(ManualWait::Busy) => UiJobActivity::WaitingBusy,
        JobActivity::Waiting(ManualWait::Limit) => UiJobActivity::WaitingLimit,
        JobActivity::Waiting(ManualWait::Unavailable) => UiJobActivity::WaitingUnavailable,
        JobActivity::Running => UiJobActivity::Running,
    }
}

fn activity_row(
    snapshot: &JobStatusSnapshot,
    activity: &[(ScheduledJobId, JobActivity)],
) -> Option<UiJobActivityRow> {
    let current = activity
        .iter()
        .find(|(id, _)| *id == snapshot.id)
        .map_or(JobActivity::Idle, |(_, found)| *found);
    Some(UiJobActivityRow {
        job: data_job(snapshot.id)?,
        activity: ui_activity(current),
        manual_run: manual_run(snapshot.config.kind),
    })
}

pub async fn load_job_activity(control: &dyn ScheduleControl) -> UiJobActivityView {
    let snapshots = control.all_jobs().await;
    let activity = control.job_activity();
    let mut jobs: Vec<UiJobActivityRow> = snapshots
        .iter()
        .filter_map(|snapshot| activity_row(snapshot, &activity))
        .collect();
    jobs.sort_by_key(|row| row.job);
    UiJobActivityView { jobs }
}

pub async fn request_data_job(
    control: &dyn ScheduleControl,
    request: RunDataJobRequest,
) -> Result<UiManualRunReceipt, IpcError> {
    let id = scheduled_job(request.job);
    let registered = control
        .all_jobs()
        .await
        .into_iter()
        .find(|snapshot| snapshot.id == id)
        .ok_or(IpcError {
            kind: IpcErrorKind::NoData,
        })?;
    if manual_run(registered.config.kind) == UiManualRun::Unavailable {
        return Err(IpcError {
            kind: IpcErrorKind::UserFixable,
        });
    }
    let outcome = match control.request_run(id) {
        ManualRunRequest::Accepted => UiManualRunOutcome::Accepted,
        ManualRunRequest::AlreadyActive => UiManualRunOutcome::AlreadyActive,
        ManualRunRequest::UnknownJob => {
            return Err(IpcError {
                kind: IpcErrorKind::NoData,
            });
        }
    };
    Ok(UiManualRunReceipt {
        job: request.job,
        outcome,
    })
}

pub fn cancel_data_job_request(
    control: &dyn ScheduleControl,
    request: &CancelDataJobRequest,
) -> Result<UiManualCancelReceipt, IpcError> {
    let outcome = match control.cancel_run(scheduled_job(request.job)) {
        ManualRunCancel::Cancelled => UiManualCancelOutcome::Cancelled,
        ManualRunCancel::NotWaiting => UiManualCancelOutcome::NotWaiting,
        ManualRunCancel::UnknownJob => {
            return Err(IpcError {
                kind: IpcErrorKind::NoData,
            });
        }
    };
    Ok(UiManualCancelReceipt {
        job: request.job,
        outcome,
    })
}

fn managed<R: Runtime>(app: &AppHandle<R>) -> Result<ScheduleIpcState, IpcError> {
    app.try_state::<ScheduleIpcState>()
        .map(|state| state.inner().clone())
        .ok_or(IpcError {
            kind: IpcErrorKind::NoData,
        })
}

#[tauri::command]
#[specta::specta]
pub async fn get_job_activity<R: Runtime>(
    app: AppHandle<R>,
    request: GetJobActivityRequest,
) -> Result<UiJobActivityView, IpcError> {
    let GetJobActivityRequest {
        scope: JobActivityScope::Current,
    } = request;
    let control = managed(&app)?;
    Ok(load_job_activity(control.0.as_ref()).await)
}

#[tauri::command]
#[specta::specta]
pub async fn run_data_job<R: Runtime>(
    app: AppHandle<R>,
    request: RunDataJobRequest,
) -> Result<UiManualRunReceipt, IpcError> {
    let control = managed(&app)?;
    let receipt = request_data_job(control.0.as_ref(), request).await?;
    if receipt.outcome == UiManualRunOutcome::Accepted {
        let _sent = UiEventBridge::new(app).emit_ui_event(&UiEvent::JobActivityChanged);
    }
    Ok(receipt)
}

#[tauri::command]
#[specta::specta]
pub async fn cancel_data_job<R: Runtime>(
    app: AppHandle<R>,
    request: CancelDataJobRequest,
) -> Result<UiManualCancelReceipt, IpcError> {
    let control = managed(&app)?;
    let receipt = cancel_data_job_request(control.0.as_ref(), &request)?;
    if receipt.outcome == UiManualCancelOutcome::Cancelled {
        let _sent = UiEventBridge::new(app).emit_ui_event(&UiEvent::JobActivityChanged);
    }
    Ok(receipt)
}

#[cfg(test)]
mod tests;
