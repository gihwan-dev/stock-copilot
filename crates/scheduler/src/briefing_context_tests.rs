use crate::fixture_tests::{kst, runtime};
use crate::{
    AiJobQueue, AiQueueAdmission, AiQueueError, BriefingJob, BriefingPort, BriefingRunResult,
    JobConfig, JobEnablement, JobError, JobFuture, JobKind, JobRegistry, JobRunCause,
    JobRunContext, JobRunDetail, JobRunOutcome, KstTimeOfDay, ManualRunRequest, MissedPolicy,
    ScheduleRule, ScheduledJob, ScheduledJobId, Scheduler,
};
use domain::{BriefingKind, Timestamp};
use std::future::Future;
use std::sync::{Arc, RwLock};
use testkit_ports::SteppedClock;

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

fn open_gate(admission: Gate) -> Arc<RwLock<Gate>> {
    Arc::new(RwLock::new(admission))
}

fn set(gate: &RwLock<Gate>, next: Gate) {
    *gate.write().expect("문") = next;
}

struct CountingBriefing {
    calls: RwLock<Vec<BriefingKind>>,
}

impl CountingBriefing {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            calls: RwLock::new(Vec::new()),
        })
    }

    fn call_count(&self) -> usize {
        self.calls.read().expect("호출").len()
    }
}

impl BriefingPort for CountingBriefing {
    fn run(
        &self,
        kind: BriefingKind,
        _now: Timestamp,
    ) -> impl Future<Output = Result<BriefingRunResult, JobError>> + Send {
        self.calls.write().expect("호출").push(kind);
        std::future::ready(Ok(BriefingRunResult::Completed))
    }
}

fn scheduler_with<J: ScheduledJob + 'static>(
    job: J,
    start: Timestamp,
    gate: &Arc<RwLock<Gate>>,
) -> (Scheduler<SteppedClock, GatedQueue>, Arc<SteppedClock>) {
    let mut registry = JobRegistry::new();
    registry.register(job).expect("등록");
    let clock = Arc::new(SteppedClock::new(start));
    let scheduler = Scheduler::new(
        Arc::clone(&clock),
        Arc::new(GatedQueue(Arc::clone(gate))),
        registry,
    )
    .expect("스케줄러");
    (scheduler, clock)
}

fn executed(detail: JobRunDetail) -> JobRunOutcome {
    JobRunOutcome::Executed(detail)
}

#[test]
fn a_manual_briefing_on_a_saturday_still_calls_the_ai_once() {
    runtime().block_on(async {
        let port = CountingBriefing::new();
        let gate = open_gate(Ok(AiQueueAdmission::Admitted));
        let (scheduler, _clock) = scheduler_with(
            BriefingJob::morning(Arc::clone(&port)),
            kst(2026, 11, 28, 10, 0),
            &gate,
        );
        assert_eq!(
            scheduler.request_run(ScheduledJobId::MorningBriefing),
            ManualRunRequest::Accepted
        );
        let report = scheduler.tick_once().await;
        assert_eq!(report.records.len(), 1);
        assert_eq!(
            report.records[0].outcome,
            executed(JobRunDetail::new("briefing_finished", 1))
        );
        assert_eq!(port.call_count(), 1);
    });
}

#[test]
fn a_manual_context_runs_the_briefing_on_a_holiday_and_a_scheduled_one_skips() {
    runtime().block_on(async {
        let port = CountingBriefing::new();
        let job = BriefingJob::closing_review(Arc::clone(&port));
        let holiday = kst(2026, 12, 25, 15, 50);
        let manual = job.run_in(JobRunContext::manual(holiday)).await;
        assert_eq!(manual, Ok(JobRunDetail::new("briefing_finished", 1)));
        assert_eq!(port.call_count(), 1);
        let scheduled = job.run_in(JobRunContext::scheduled(holiday, holiday)).await;
        assert_eq!(scheduled, Ok(JobRunDetail::new("market_closed", 0)));
        assert_eq!(port.call_count(), 1);
    });
}

#[test]
fn a_scheduled_briefing_on_a_saturday_skips_through_the_scheduler() {
    runtime().block_on(async {
        let port = CountingBriefing::new();
        let gate = open_gate(Ok(AiQueueAdmission::Admitted));
        let (scheduler, clock) = scheduler_with(
            BriefingJob::morning(Arc::clone(&port)),
            kst(2026, 11, 28, 8, 0),
            &gate,
        );
        clock
            .advance_to(kst(2026, 11, 28, 8, 20))
            .expect("시각 이동");
        let report = scheduler.tick_once().await;
        assert_eq!(report.records.len(), 1);
        assert_eq!(
            report.records[0].outcome,
            executed(JobRunDetail::new("market_closed", 0))
        );
        assert_eq!(port.call_count(), 0);
    });
}

#[test]
fn a_friday_closing_review_pushed_past_midnight_by_the_limit_still_runs() {
    runtime().block_on(async {
        let port = CountingBriefing::new();
        let resume = kst(2026, 11, 28, 0, 30);
        let gate = open_gate(Ok(AiQueueAdmission::BudgetReached {
            resumes_at: Some(resume),
        }));
        let (scheduler, clock) = scheduler_with(
            BriefingJob::closing_review(Arc::clone(&port)),
            kst(2026, 11, 27, 15, 0),
            &gate,
        );
        clock
            .advance_to(kst(2026, 11, 27, 15, 50))
            .expect("시각 이동");
        let deferred = scheduler.tick_once().await;
        assert_eq!(
            deferred.records[0].outcome,
            JobRunOutcome::DeferredByAiQueue {
                resumes_at: Some(resume)
            }
        );
        assert_eq!(port.call_count(), 0);
        set(&gate, Ok(AiQueueAdmission::Admitted));
        clock.advance_to(resume).expect("시각 이동");
        let resumed = scheduler.tick_once().await;
        assert_eq!(resumed.records.len(), 1);
        assert_eq!(
            resumed.records[0].outcome,
            executed(JobRunDetail::new("briefing_finished", 1))
        );
        assert_eq!(port.call_count(), 1);
    });
}

struct ContextJob {
    contexts: Arc<RwLock<Vec<JobRunContext>>>,
}

impl ScheduledJob for ContextJob {
    fn id(&self) -> ScheduledJobId {
        ScheduledJobId::ClosingReview
    }

    fn default_config(&self) -> JobConfig {
        JobConfig {
            kind: JobKind::AiBackground,
            schedule: ScheduleRule::DailyKst(KstTimeOfDay::try_new(15, 50).expect("시각")),
            missed_policy: MissedPolicy::Skip,
            enabled: JobEnablement::Enabled,
        }
    }

    fn run(&self, now: Timestamp) -> JobFuture<'_> {
        self.run_in(JobRunContext::scheduled(now, now))
    }

    fn run_in(&self, context: JobRunContext) -> JobFuture<'_> {
        self.contexts.write().expect("문맥").push(context);
        Box::pin(std::future::ready(Ok(JobRunDetail::new("ok", 1))))
    }
}

#[test]
fn repeated_deferrals_keep_the_original_slot_and_the_next_run_gets_a_fresh_one() {
    runtime().block_on(async {
        let contexts = Arc::new(RwLock::new(Vec::new()));
        let first_resume = kst(2026, 11, 28, 0, 30);
        let second_resume = kst(2026, 11, 28, 1, 0);
        let gate = open_gate(Ok(AiQueueAdmission::BudgetReached {
            resumes_at: Some(first_resume),
        }));
        let (scheduler, clock) = scheduler_with(
            ContextJob {
                contexts: Arc::clone(&contexts),
            },
            kst(2026, 11, 27, 15, 0),
            &gate,
        );
        clock
            .advance_to(kst(2026, 11, 27, 15, 50))
            .expect("시각 이동");
        scheduler.tick_once().await;
        set(
            &gate,
            Ok(AiQueueAdmission::RateLimited {
                resumes_at: Some(second_resume),
            }),
        );
        clock.advance_to(first_resume).expect("시각 이동");
        scheduler.tick_once().await;
        set(&gate, Ok(AiQueueAdmission::Admitted));
        clock.advance_to(second_resume).expect("시각 이동");
        scheduler.tick_once().await;
        clock
            .advance_to(kst(2026, 11, 28, 15, 50))
            .expect("시각 이동");
        scheduler.tick_once().await;
        let seen = contexts.read().expect("문맥").clone();
        assert_eq!(
            seen,
            vec![
                JobRunContext {
                    cause: JobRunCause::Scheduled,
                    scheduled_for: kst(2026, 11, 27, 15, 50),
                    now: second_resume,
                },
                JobRunContext {
                    cause: JobRunCause::Scheduled,
                    scheduled_for: kst(2026, 11, 28, 15, 50),
                    now: kst(2026, 11, 28, 15, 50),
                },
            ]
        );
    });
}

#[test]
fn a_manual_run_reaches_the_job_as_manual_with_its_own_time() {
    runtime().block_on(async {
        let contexts = Arc::new(RwLock::new(Vec::new()));
        let gate = open_gate(Ok(AiQueueAdmission::Admitted));
        let (scheduler, _clock) = scheduler_with(
            ContextJob {
                contexts: Arc::clone(&contexts),
            },
            kst(2026, 11, 28, 10, 0),
            &gate,
        );
        assert_eq!(
            scheduler.request_run(ScheduledJobId::ClosingReview),
            ManualRunRequest::Accepted
        );
        scheduler.tick_once().await;
        assert_eq!(
            contexts.read().expect("문맥").clone(),
            vec![JobRunContext::manual(kst(2026, 11, 28, 10, 0))]
        );
    });
}
