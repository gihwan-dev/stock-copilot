use crate::fixture_tests::{RecordingJob, code_config, kst, runtime};
use crate::{
    AiJobQueue, AiQueueAdmission, AiQueueError, DisabledAiJobQueue, JobActivity, JobConfig,
    JobError, JobFuture, JobKind, JobRegistry, JobRunDetail, JobRunOutcome, KstTimeOfDay,
    ManualRunCancel, ManualRunRequest, ManualWait, MissedPolicy, ScheduleRule, ScheduledJob,
    ScheduledJobId, Scheduler, StartupPolicy,
};
use domain::Timestamp;
use std::future::Future;
use std::sync::{Arc, RwLock};
use testkit_ports::SteppedClock;

const JOB: ScheduledJobId = ScheduledJobId::MorningBriefing;

fn daily(hour: u8, minute: u8) -> ScheduleRule {
    ScheduleRule::DailyKst(KstTimeOfDay::try_new(hour, minute).expect("시각"))
}

type Gate = Result<AiQueueAdmission, AiQueueError>;

struct GatedQueue(Arc<RwLock<Gate>>);

impl AiJobQueue for GatedQueue {
    fn request_background_slot(
        &self,
        _job: ScheduledJobId,
        _now: Timestamp,
    ) -> impl Future<Output = Result<AiQueueAdmission, AiQueueError>> + Send {
        std::future::ready(*self.0.read().expect("문"))
    }

    fn release_background_slot(
        &self,
        _job: ScheduledJobId,
        _now: Timestamp,
    ) -> impl Future<Output = Result<(), AiQueueError>> + Send {
        std::future::ready(Ok(()))
    }
}

fn activity<Q: AiJobQueue>(scheduler: &Scheduler<SteppedClock, Q>) -> JobActivity {
    scheduler
        .job_activity()
        .into_iter()
        .find(|(id, _)| *id == JOB)
        .map(|(_, found)| found)
        .expect("등록된 작업")
}

async fn next_due<Q: AiJobQueue>(scheduler: &Scheduler<SteppedClock, Q>) -> Option<Timestamp> {
    scheduler
        .status_snapshots()
        .await
        .into_iter()
        .find(|snapshot| snapshot.id == JOB)
        .expect("등록된 작업")
        .next_due
}

async fn last_outcome<Q: AiJobQueue>(
    scheduler: &Scheduler<SteppedClock, Q>,
) -> Option<JobRunOutcome> {
    scheduler
        .status_snapshots()
        .await
        .into_iter()
        .find(|snapshot| snapshot.id == JOB)
        .expect("등록된 작업")
        .last_outcome
}

type Gated = (
    Scheduler<SteppedClock, GatedQueue>,
    Arc<RwLock<Gate>>,
    Arc<tokio::sync::RwLock<Vec<Timestamp>>>,
);

fn gated() -> Gated {
    let gate = Arc::new(RwLock::new(Ok(AiQueueAdmission::PausedForChat)));
    let (job, runs) = RecordingJob::new(
        JOB,
        JobConfig {
            kind: JobKind::AiBackground,
            ..code_config(daily(4, 0), MissedPolicy::Skip)
        },
        StartupPolicy::WaitForSchedule,
    );
    let mut registry = JobRegistry::new();
    registry.register(job).expect("등록");
    let scheduler = Scheduler::new(
        Arc::new(SteppedClock::new(kst(2026, 11, 25, 10, 0))),
        Arc::new(GatedQueue(Arc::clone(&gate))),
        registry,
    )
    .expect("스케줄러");
    (scheduler, gate, runs)
}

fn set(gate: &RwLock<Gate>, next: Gate) {
    *gate.write().expect("문") = next;
}

#[test]
fn manual_ai_run_held_by_chat_keeps_waiting_and_runs_once_the_queue_admits_it() {
    runtime().block_on(async {
        let (scheduler, gate, runs) = gated();
        assert_eq!(scheduler.request_run(JOB), ManualRunRequest::Accepted);
        assert_eq!(scheduler.tick_once().await.records.len(), 0);
        assert_eq!(activity(&scheduler), JobActivity::Waiting(ManualWait::Busy));
        assert_eq!(last_outcome(&scheduler).await, None);
        assert_eq!(scheduler.tick_once().await.records.len(), 0);
        assert_eq!(scheduler.request_run(JOB), ManualRunRequest::AlreadyActive);
        assert_eq!(runs.read().await.len(), 0);
        set(&gate, Ok(AiQueueAdmission::Admitted));
        let ran = scheduler.tick_once().await;
        assert_eq!(
            ran.records[0].outcome,
            JobRunOutcome::Executed(JobRunDetail::new("ok", 1))
        );
        assert_eq!(runs.read().await.len(), 1);
        assert_eq!(activity(&scheduler), JobActivity::Idle);
        assert_eq!(scheduler.tick_once().await.records.len(), 0);
        assert_eq!(runs.read().await.len(), 1);
    });
}

#[test]
fn waiting_manual_run_reports_why_it_waits_and_leaves_the_schedule_alone() {
    runtime().block_on(async {
        let (scheduler, gate, runs) = gated();
        let planned = next_due(&scheduler).await;
        assert_eq!(planned, Some(kst(2026, 11, 26, 4, 0)));
        assert_eq!(scheduler.request_run(JOB), ManualRunRequest::Accepted);
        let steps = [
            (
                Ok(AiQueueAdmission::BudgetReached { resumes_at: None }),
                ManualWait::Limit,
            ),
            (Err(AiQueueError::Unavailable), ManualWait::Unavailable),
            (
                Ok(AiQueueAdmission::RateLimited {
                    resumes_at: Some(kst(2026, 11, 25, 15, 0)),
                }),
                ManualWait::Limit,
            ),
            (Ok(AiQueueAdmission::PausedForChat), ManualWait::Busy),
        ];
        for (admission, wait) in steps {
            set(&gate, admission);
            assert_eq!(scheduler.tick_once().await.records.len(), 0);
            assert_eq!(activity(&scheduler), JobActivity::Waiting(wait));
            assert_eq!(next_due(&scheduler).await, planned);
            assert_eq!(last_outcome(&scheduler).await, None);
        }
        assert_eq!(runs.read().await.len(), 0);
    });
}

struct SlowJob {
    clock: Arc<SteppedClock>,
    policy: MissedPolicy,
    finishes_at: RwLock<Option<Timestamp>>,
    fails: RwLock<Option<JobError>>,
    runs: Arc<RwLock<Vec<Timestamp>>>,
}

impl ScheduledJob for SlowJob {
    fn id(&self) -> ScheduledJobId {
        JOB
    }

    fn default_config(&self) -> JobConfig {
        code_config(daily(8, 0), self.policy)
    }

    fn run(&self, now: Timestamp) -> JobFuture<'_> {
        Box::pin(async move {
            self.runs.write().expect("기록").push(now);
            let finish = self.finishes_at.write().expect("종료").take();
            if let Some(end) = finish {
                self.clock.advance_to(end).expect("시계");
            }
            let failure = self.fails.write().expect("실패").take();
            match failure {
                Some(error) => Err(error),
                None => Ok(JobRunDetail::new("ok", 1)),
            }
        })
    }
}

type Slow = (
    Scheduler<SteppedClock, DisabledAiJobQueue>,
    Arc<SteppedClock>,
    Arc<RwLock<Vec<Timestamp>>>,
);

fn slow(policy: MissedPolicy, finishes_at: Option<Timestamp>) -> Slow {
    slow_with(policy, finishes_at, None)
}

fn slow_with(
    policy: MissedPolicy,
    finishes_at: Option<Timestamp>,
    fails: Option<JobError>,
) -> Slow {
    let clock = Arc::new(SteppedClock::new(kst(2026, 11, 25, 7, 58)));
    let runs = Arc::new(RwLock::new(Vec::new()));
    let mut registry = JobRegistry::new();
    registry
        .register(SlowJob {
            clock: Arc::clone(&clock),
            policy,
            finishes_at: RwLock::new(finishes_at),
            fails: RwLock::new(fails),
            runs: Arc::clone(&runs),
        })
        .expect("등록");
    let scheduler = Scheduler::new(Arc::clone(&clock), Arc::new(DisabledAiJobQueue), registry)
        .expect("스케줄러");
    (scheduler, clock, runs)
}

async fn manual_run_across_the_scheduled_time(policy: MissedPolicy, finishes_at: Timestamp) {
    let (scheduler, _clock, runs) = slow(policy, Some(finishes_at));
    assert_eq!(next_due(&scheduler).await, Some(kst(2026, 11, 25, 8, 0)));
    assert_eq!(scheduler.request_run(JOB), ManualRunRequest::Accepted);
    assert_eq!(scheduler.tick_once().await.records.len(), 1);
    assert_eq!(next_due(&scheduler).await, Some(kst(2026, 11, 26, 8, 0)));
    assert_eq!(scheduler.tick_once().await.records.len(), 0);
    assert_eq!(runs.read().expect("기록").len(), 1);
    assert_eq!(
        last_outcome(&scheduler).await,
        Some(JobRunOutcome::Executed(JobRunDetail::new("ok", 1)))
    );
}

#[test]
fn manual_run_that_ends_after_the_scheduled_time_is_not_repeated_or_marked_missed() {
    runtime().block_on(async {
        for policy in [MissedPolicy::Skip, MissedPolicy::CatchUpOnce] {
            manual_run_across_the_scheduled_time(policy, kst(2026, 11, 25, 8, 0)).await;
            manual_run_across_the_scheduled_time(policy, kst(2026, 11, 25, 8, 3)).await;
        }
    });
}

#[test]
fn manual_run_that_ends_before_the_scheduled_time_keeps_the_scheduled_run() {
    runtime().block_on(async {
        let (scheduler, clock, runs) = slow(MissedPolicy::Skip, None);
        assert_eq!(scheduler.request_run(JOB), ManualRunRequest::Accepted);
        assert_eq!(scheduler.tick_once().await.records.len(), 1);
        assert_eq!(next_due(&scheduler).await, Some(kst(2026, 11, 25, 8, 0)));
        assert_eq!(scheduler.tick_once().await.records.len(), 0);
        clock.advance_to(kst(2026, 11, 25, 8, 0)).expect("시계");
        let report = scheduler.tick_once().await;
        assert_eq!(report.records[0].scheduled_for, kst(2026, 11, 25, 8, 0));
        assert_eq!(runs.read().expect("기록").len(), 2);
        assert_eq!(next_due(&scheduler).await, Some(kst(2026, 11, 26, 8, 0)));
    });
}

#[test]
fn manual_run_requested_after_a_missed_window_runs_instead_of_being_skipped() {
    runtime().block_on(async {
        let (scheduler, clock, runs) = slow(MissedPolicy::Skip, None);
        clock.advance_to(kst(2026, 11, 25, 8, 10)).expect("시계");
        assert_eq!(scheduler.request_run(JOB), ManualRunRequest::Accepted);
        let report = scheduler.tick_once().await;
        assert_eq!(
            report.records[0].outcome,
            JobRunOutcome::Executed(JobRunDetail::new("ok", 1))
        );
        assert_eq!(scheduler.tick_once().await.records.len(), 0);
        assert_eq!(runs.read().expect("기록").len(), 1);
        assert_eq!(next_due(&scheduler).await, Some(kst(2026, 11, 26, 8, 0)));
    });
}

#[test]
fn failed_manual_run_across_the_scheduled_time_leaves_the_scheduled_run_to_happen() {
    runtime().block_on(async {
        for policy in [MissedPolicy::Skip, MissedPolicy::CatchUpOnce] {
            let boom = JobError::ExecutionFailed(String::from("boom"));
            let (scheduler, _clock, runs) =
                slow_with(policy, Some(kst(2026, 11, 25, 8, 3)), Some(boom.clone()));
            assert_eq!(scheduler.request_run(JOB), ManualRunRequest::Accepted);
            let failed = scheduler.tick_once().await;
            assert_eq!(failed.records[0].outcome, JobRunOutcome::Failed(boom));
            let retried = scheduler.tick_once().await;
            assert_eq!(
                retried.records[0].outcome,
                JobRunOutcome::Executed(JobRunDetail::new("ok", 1))
            );
            assert_eq!(runs.read().expect("기록").len(), 2);
            assert_eq!(next_due(&scheduler).await, Some(kst(2026, 11, 26, 8, 0)));
            assert_eq!(scheduler.tick_once().await.records.len(), 0);
        }
    });
}

#[test]
fn failed_manual_run_before_the_scheduled_time_keeps_the_schedule() {
    runtime().block_on(async {
        let boom = JobError::ExecutionFailed(String::from("boom"));
        let (scheduler, _clock, runs) = slow_with(MissedPolicy::Skip, None, Some(boom));
        assert_eq!(scheduler.request_run(JOB), ManualRunRequest::Accepted);
        assert_eq!(scheduler.tick_once().await.records.len(), 1);
        assert_eq!(next_due(&scheduler).await, Some(kst(2026, 11, 25, 8, 0)));
        assert_eq!(scheduler.tick_once().await.records.len(), 0);
        assert_eq!(runs.read().expect("기록").len(), 1);
    });
}

#[test]
fn waiting_manual_run_can_be_cancelled_and_then_never_runs() {
    runtime().block_on(async {
        let (scheduler, gate, runs) = gated();
        assert_eq!(scheduler.cancel_run(JOB), ManualRunCancel::NotWaiting);
        assert_eq!(scheduler.request_run(JOB), ManualRunRequest::Accepted);
        assert_eq!(scheduler.cancel_run(JOB), ManualRunCancel::NotWaiting);
        assert_eq!(scheduler.tick_once().await.records.len(), 0);
        assert_eq!(scheduler.cancel_run(JOB), ManualRunCancel::Cancelled);
        assert_eq!(activity(&scheduler), JobActivity::Idle);
        assert_eq!(scheduler.cancel_run(JOB), ManualRunCancel::NotWaiting);
        set(&gate, Ok(AiQueueAdmission::Admitted));
        assert_eq!(scheduler.tick_once().await.records.len(), 0);
        assert_eq!(runs.read().await.len(), 0);
        assert_eq!(last_outcome(&scheduler).await, None);
        assert_eq!(scheduler.request_run(JOB), ManualRunRequest::Accepted);
        assert_eq!(scheduler.tick_once().await.records.len(), 1);
        assert_eq!(runs.read().await.len(), 1);
        assert_eq!(
            scheduler.cancel_run(ScheduledJobId::DailyBackup),
            ManualRunCancel::UnknownJob
        );
    });
}
