use super::{
    CancelDataJobRequest, RunDataJobRequest, UiJobActivity, UiManualCancelOutcome, UiManualRun,
    UiManualRunOutcome, cancel_data_job_request, load_job_activity, request_data_job,
};
use crate::ipc::data_status::UiDataJob;
use crate::ipc::error::IpcErrorKind;
use crate::ipc::state::BoxFuture;
use crate::platform::job_settings::ScheduleControl;
use application::{JobRunEntry, SystemPortError};
use scheduler::{
    JobActivity, JobConfig, JobEnablement, JobKind, JobScheduleChange, JobStatusSnapshot,
    ManualRunCancel, ManualRunRequest, ManualWait, MissedPolicy, ScheduleRule,
    ScheduleSettingsError, ScheduledJobId,
};
use std::sync::RwLock;

fn snapshot(id: ScheduledJobId, kind: JobKind) -> JobStatusSnapshot {
    JobStatusSnapshot {
        id,
        config: JobConfig {
            kind,
            schedule: ScheduleRule::EventTriggered,
            missed_policy: MissedPolicy::Skip,
            enabled: JobEnablement::Enabled,
        },
        next_due: None,
        last_evaluated_at: None,
        last_succeeded_at: None,
        last_outcome: None,
        recent_history: Vec::new(),
    }
}

struct Board {
    jobs: Vec<JobStatusSnapshot>,
    activity: Vec<(ScheduledJobId, JobActivity)>,
    requested: RwLock<Vec<ScheduledJobId>>,
    cancelled: RwLock<Vec<ScheduledJobId>>,
}

impl Board {
    fn new(activity: Vec<(ScheduledJobId, JobActivity)>) -> Self {
        Self {
            jobs: vec![
                snapshot(ScheduledJobId::PreUsMarketCheck, JobKind::AiBackground),
                snapshot(ScheduledJobId::IntradayWatch, JobKind::AiBackground),
                snapshot(ScheduledJobId::EstimateCycle, JobKind::AiBackground),
                snapshot(ScheduledJobId::PortfolioSync, JobKind::CodeOnly),
                snapshot(ScheduledJobId::MorningBriefing, JobKind::AiBackground),
            ],
            activity,
            requested: RwLock::new(Vec::new()),
            cancelled: RwLock::new(Vec::new()),
        }
    }

    fn requested(&self) -> Vec<ScheduledJobId> {
        self.requested.read().expect("요청 기록").clone()
    }
}

impl ScheduleControl for Board {
    fn configurable_jobs(&self) -> BoxFuture<'_, Vec<JobStatusSnapshot>> {
        Box::pin(std::future::ready(Vec::new()))
    }

    fn all_jobs(&self) -> BoxFuture<'_, Vec<JobStatusSnapshot>> {
        Box::pin(std::future::ready(self.jobs.clone()))
    }

    fn change(
        &self,
        change: JobScheduleChange,
    ) -> BoxFuture<'_, Result<JobStatusSnapshot, ScheduleSettingsError>> {
        Box::pin(std::future::ready(Err(
            ScheduleSettingsError::NotConfigurable(change.id),
        )))
    }

    fn recent_runs(
        &self,
        _job: ScheduledJobId,
    ) -> BoxFuture<'_, Result<Vec<JobRunEntry>, SystemPortError>> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }

    fn job_activity(&self) -> Vec<(ScheduledJobId, JobActivity)> {
        self.activity.clone()
    }

    fn cancel_run(&self, job: ScheduledJobId) -> ManualRunCancel {
        let found = self.activity.iter().find(|(id, _)| *id == job);
        match found {
            None => ManualRunCancel::UnknownJob,
            Some((_, JobActivity::Waiting(_))) => {
                self.cancelled.write().expect("취소 기록").push(job);
                ManualRunCancel::Cancelled
            }
            Some((_, JobActivity::Idle | JobActivity::Queued | JobActivity::Running)) => {
                ManualRunCancel::NotWaiting
            }
        }
    }

    fn request_run(&self, job: ScheduledJobId) -> ManualRunRequest {
        let active = self
            .activity
            .iter()
            .any(|(id, activity)| *id == job && *activity != JobActivity::Idle);
        if active {
            return ManualRunRequest::AlreadyActive;
        }
        self.requested.write().expect("요청 기록").push(job);
        ManualRunRequest::Accepted
    }
}

fn run<T>(future: impl Future<Output = T>) -> T {
    tauri::async_runtime::block_on(future)
}

#[test]
fn activity_lists_data_jobs_with_their_state_and_only_ai_jobs_can_be_run_by_hand() {
    let board = Board::new(vec![
        (ScheduledJobId::EstimateCycle, JobActivity::Running),
        (ScheduledJobId::MorningBriefing, JobActivity::Queued),
        (ScheduledJobId::IntradayWatch, JobActivity::Running),
    ]);
    let view = run(load_job_activity(&board));
    crate::ipc::tests::assert_response_snapshot("get_job_activity", &view);
    let rows: Vec<(UiDataJob, UiJobActivity, UiManualRun)> = view
        .jobs
        .iter()
        .map(|row| (row.job, row.activity, row.manual_run))
        .collect();
    assert_eq!(
        rows,
        vec![
            (
                UiDataJob::Holdings,
                UiJobActivity::Idle,
                UiManualRun::Unavailable
            ),
            (
                UiDataJob::Estimates,
                UiJobActivity::Running,
                UiManualRun::Available
            ),
            (
                UiDataJob::MorningBriefing,
                UiJobActivity::Queued,
                UiManualRun::Available
            ),
            (
                UiDataJob::PreUsMarketCheck,
                UiJobActivity::Idle,
                UiManualRun::Available
            ),
        ]
    );
}

#[test]
fn running_an_idle_ai_job_asks_the_scheduler_once() {
    let board = Board::new(Vec::new());
    let receipt = run(request_data_job(
        &board,
        RunDataJobRequest {
            job: UiDataJob::Estimates,
        },
    ))
    .expect("요청");
    crate::ipc::tests::assert_response_snapshot("run_data_job", &receipt);
    assert_eq!(receipt.job, UiDataJob::Estimates);
    assert_eq!(receipt.outcome, UiManualRunOutcome::Accepted);
    assert_eq!(board.requested(), vec![ScheduledJobId::EstimateCycle]);
}

#[test]
fn running_a_job_that_is_already_active_reports_it_without_a_second_request() {
    let board = Board::new(vec![(
        ScheduledJobId::MorningBriefing,
        JobActivity::Running,
    )]);
    let receipt = run(request_data_job(
        &board,
        RunDataJobRequest {
            job: UiDataJob::MorningBriefing,
        },
    ))
    .expect("요청");
    assert_eq!(receipt.outcome, UiManualRunOutcome::AlreadyActive);
    assert_eq!(board.requested().len(), 0);
}

#[test]
fn code_jobs_and_unregistered_jobs_cannot_be_run_by_hand() {
    let board = Board::new(Vec::new());
    let code = run(request_data_job(
        &board,
        RunDataJobRequest {
            job: UiDataJob::Holdings,
        },
    ))
    .expect_err("코드 작업");
    assert_eq!(code.kind, IpcErrorKind::UserFixable);
    let missing = run(request_data_job(
        &board,
        RunDataJobRequest {
            job: UiDataJob::Backup,
        },
    ))
    .expect_err("등록되지 않은 작업");
    assert_eq!(missing.kind, IpcErrorKind::NoData);
    assert_eq!(board.requested().len(), 0);
}

#[test]
fn run_request_accepts_only_known_job_names() {
    let known: RunDataJobRequest =
        serde_json::from_str(r#"{"job":"closing-review"}"#).expect("알려진 작업");
    assert_eq!(known.job, UiDataJob::ClosingReview);
    let _unlisted = serde_json::from_str::<RunDataJobRequest>(r#"{"job":"intraday-watch"}"#)
        .expect_err("화면에 없는 작업");
    let _extra = serde_json::from_str::<RunDataJobRequest>(r#"{"job":"estimates","force":"yes"}"#)
        .expect_err("모르는 필드");
}

#[test]
fn waiting_manual_run_shows_why_it_waits_and_cannot_be_requested_again() {
    let board = Board::new(vec![
        (
            ScheduledJobId::EstimateCycle,
            JobActivity::Waiting(ManualWait::Busy),
        ),
        (
            ScheduledJobId::MorningBriefing,
            JobActivity::Waiting(ManualWait::Limit),
        ),
        (
            ScheduledJobId::PreUsMarketCheck,
            JobActivity::Waiting(ManualWait::Unavailable),
        ),
    ]);
    let shown: Vec<UiJobActivity> = run(load_job_activity(&board))
        .jobs
        .iter()
        .map(|row| row.activity)
        .collect();
    assert_eq!(
        shown,
        vec![
            UiJobActivity::Idle,
            UiJobActivity::WaitingBusy,
            UiJobActivity::WaitingLimit,
            UiJobActivity::WaitingUnavailable,
        ]
    );
    let receipt = run(request_data_job(
        &board,
        RunDataJobRequest {
            job: UiDataJob::Estimates,
        },
    ))
    .expect("요청");
    assert_eq!(receipt.outcome, UiManualRunOutcome::AlreadyActive);
    assert_eq!(board.requested().len(), 0);
}

#[test]
fn cancelling_takes_back_only_a_waiting_manual_run() {
    let board = Board::new(vec![
        (
            ScheduledJobId::EstimateCycle,
            JobActivity::Waiting(ManualWait::Limit),
        ),
        (ScheduledJobId::MorningBriefing, JobActivity::Running),
    ]);
    let receipt = cancel_data_job_request(
        &board,
        &CancelDataJobRequest {
            job: UiDataJob::Estimates,
        },
    )
    .expect("취소");
    crate::ipc::tests::assert_response_snapshot("cancel_data_job", &receipt);
    assert_eq!(receipt.outcome, UiManualCancelOutcome::Cancelled);
    let running = cancel_data_job_request(
        &board,
        &CancelDataJobRequest {
            job: UiDataJob::MorningBriefing,
        },
    )
    .expect("실행 중");
    assert_eq!(running.outcome, UiManualCancelOutcome::NotWaiting);
    let missing = cancel_data_job_request(
        &board,
        &CancelDataJobRequest {
            job: UiDataJob::Backup,
        },
    )
    .expect_err("등록되지 않은 작업");
    assert_eq!(missing.kind, IpcErrorKind::NoData);
    assert_eq!(
        *board.cancelled.read().expect("취소 기록"),
        vec![ScheduledJobId::EstimateCycle]
    );
}
