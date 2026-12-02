use crate::fixture_tests::{RecordingJob, code_config, kst, runtime};
use crate::{
    AiJobQueue, AiQueueAdmission, AiQueueError, DisabledAiJobQueue, JobActivity, JobConfig,
    JobEnablement, JobError, JobExecutionRecord, JobFuture, JobKind, JobRecordSink, JobRegistry,
    JobRunDetail, JobRunOutcome, JobScheduleOverride, JobTriggers, KstTimeOfDay, ManualRunRequest,
    MissedPolicy, ScheduleRule, ScheduledJob, ScheduledJobId, Scheduler, SchedulerOptions,
    StartupPolicy,
};
use domain::Timestamp;
use std::future::Future;
use std::sync::{Arc, OnceLock, RwLock};
use testkit_ports::SteppedClock;

fn daily(hour: u8, minute: u8) -> ScheduleRule {
    ScheduleRule::DailyKst(KstTimeOfDay::try_new(hour, minute).expect("시각"))
}

fn waiting(id: ScheduledJobId) -> (RecordingJob, Arc<tokio::sync::RwLock<Vec<Timestamp>>>) {
    RecordingJob::new(
        id,
        code_config(daily(4, 0), MissedPolicy::Skip),
        StartupPolicy::WaitForSchedule,
    )
}

fn activity_of<Q: AiJobQueue>(
    scheduler: &Scheduler<SteppedClock, Q>,
    id: ScheduledJobId,
) -> Option<JobActivity> {
    scheduler
        .job_activity()
        .into_iter()
        .find(|(job, _)| *job == id)
        .map(|(_, activity)| activity)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Seen {
    Started(ScheduledJobId),
    Recorded(ScheduledJobId, JobRunOutcome),
}

#[derive(Default)]
struct SeenSink(RwLock<Vec<Seen>>);

impl SeenSink {
    fn push(&self, seen: Seen) {
        self.0.write().expect("기록").push(seen);
    }

    fn seen(&self) -> Vec<Seen> {
        self.0.read().expect("기록").clone()
    }
}

impl JobRecordSink for SeenSink {
    fn record(&self, record: &JobExecutionRecord) {
        self.push(Seen::Recorded(record.id, record.outcome.clone()));
    }

    fn started(&self, id: ScheduledJobId) {
        self.push(Seen::Started(id));
    }
}

fn with_sink<Q: AiJobQueue>(
    queue: Q,
    registry: JobRegistry,
) -> (Scheduler<SteppedClock, Q>, Arc<SeenSink>) {
    let sink = Arc::new(SeenSink::default());
    let records: Arc<dyn JobRecordSink> = Arc::<SeenSink>::clone(&sink);
    let scheduler = Scheduler::with_options(
        Arc::new(SteppedClock::new(kst(2026, 11, 25, 10, 0))),
        Arc::new(queue),
        registry,
        SchedulerOptions {
            records,
            ..SchedulerOptions::default()
        },
    )
    .expect("스케줄러");
    (scheduler, sink)
}

#[test]
fn manual_request_runs_a_job_that_is_not_due_exactly_once() {
    runtime().block_on(async {
        let (job, runs) = waiting(ScheduledJobId::DailyBackup);
        let mut registry = JobRegistry::new();
        registry.register(job).expect("등록");
        let (scheduler, sink) = with_sink(DisabledAiJobQueue, registry);
        assert_eq!(scheduler.tick_once().await.records.len(), 0);
        assert_eq!(
            activity_of(&scheduler, ScheduledJobId::DailyBackup),
            Some(JobActivity::Idle)
        );
        assert_eq!(
            scheduler.request_run(ScheduledJobId::DailyBackup),
            ManualRunRequest::Accepted
        );
        assert_eq!(
            activity_of(&scheduler, ScheduledJobId::DailyBackup),
            Some(JobActivity::Queued)
        );
        assert_eq!(
            scheduler.request_run(ScheduledJobId::DailyBackup),
            ManualRunRequest::AlreadyActive
        );
        let report = scheduler.tick_once().await;
        assert_eq!(report.records.len(), 1);
        assert_eq!(runs.read().await.len(), 1);
        assert_eq!(
            activity_of(&scheduler, ScheduledJobId::DailyBackup),
            Some(JobActivity::Idle)
        );
        assert_eq!(
            sink.seen(),
            vec![
                Seen::Started(ScheduledJobId::DailyBackup),
                Seen::Recorded(
                    ScheduledJobId::DailyBackup,
                    JobRunOutcome::Executed(JobRunDetail::new("ok", 1))
                ),
            ]
        );
        assert_eq!(scheduler.tick_once().await.records.len(), 0);
        assert_eq!(runs.read().await.len(), 1);
    });
}

#[test]
fn manual_request_runs_a_job_the_user_switched_off() {
    runtime().block_on(async {
        let (job, runs) = waiting(ScheduledJobId::MorningBriefing);
        let mut registry = JobRegistry::new();
        registry.register(job).expect("등록");
        let (scheduler, _sink) = with_sink(DisabledAiJobQueue, registry);
        scheduler
            .apply_override(JobScheduleOverride {
                id: ScheduledJobId::MorningBriefing,
                enabled: JobEnablement::Disabled,
                schedule: daily(4, 0),
            })
            .await
            .expect("일정")
            .expect("등록된 작업");
        assert_eq!(
            scheduler.request_run(ScheduledJobId::MorningBriefing),
            ManualRunRequest::Accepted
        );
        scheduler.tick_once().await;
        assert_eq!(runs.read().await.len(), 1);
        scheduler.tick_once().await;
        assert_eq!(runs.read().await.len(), 1);
    });
}

#[test]
fn manual_request_for_an_unregistered_job_is_refused() {
    runtime().block_on(async {
        let (job, _runs) = waiting(ScheduledJobId::DailyBackup);
        let mut registry = JobRegistry::new();
        registry.register(job).expect("등록");
        let (scheduler, _sink) = with_sink(DisabledAiJobQueue, registry);
        assert_eq!(
            scheduler.request_run(ScheduledJobId::EstimateCycle),
            ManualRunRequest::UnknownJob
        );
        assert_eq!(activity_of(&scheduler, ScheduledJobId::EstimateCycle), None);
        assert_eq!(scheduler.tick_once().await.records.len(), 0);
    });
}

struct ProbingJob {
    triggers: Arc<OnceLock<Arc<JobTriggers>>>,
    probed: Arc<RwLock<Vec<ManualRunRequest>>>,
    result: Result<JobRunDetail, JobError>,
}

impl ScheduledJob for ProbingJob {
    fn id(&self) -> ScheduledJobId {
        ScheduledJobId::EstimateCycle
    }

    fn default_config(&self) -> JobConfig {
        code_config(daily(4, 0), MissedPolicy::Skip)
    }

    fn run(&self, _now: Timestamp) -> JobFuture<'_> {
        Box::pin(async move {
            let triggers = self.triggers.get().expect("트리거");
            self.probed
                .write()
                .expect("기록")
                .push(triggers.request(ScheduledJobId::EstimateCycle));
            self.result.clone()
        })
    }
}

fn probing(
    result: Result<JobRunDetail, JobError>,
) -> (
    Scheduler<SteppedClock, DisabledAiJobQueue>,
    Arc<RwLock<Vec<ManualRunRequest>>>,
) {
    let triggers = Arc::new(OnceLock::new());
    let probed = Arc::new(RwLock::new(Vec::new()));
    let mut registry = JobRegistry::new();
    registry
        .register(ProbingJob {
            triggers: Arc::clone(&triggers),
            probed: Arc::clone(&probed),
            result,
        })
        .expect("등록");
    let (scheduler, _sink) = with_sink(DisabledAiJobQueue, registry);
    triggers.set(scheduler.triggers()).expect("한 번만 묶는다");
    (scheduler, probed)
}

#[test]
fn request_during_a_run_is_refused_and_does_not_queue_a_second_run() {
    runtime().block_on(async {
        let (scheduler, probed) = probing(Ok(JobRunDetail::new("ok", 1)));
        assert_eq!(
            scheduler.request_run(ScheduledJobId::EstimateCycle),
            ManualRunRequest::Accepted
        );
        assert_eq!(scheduler.tick_once().await.records.len(), 1);
        assert_eq!(
            *probed.read().expect("기록"),
            vec![ManualRunRequest::AlreadyActive]
        );
        assert_eq!(scheduler.tick_once().await.records.len(), 0);
    });
}

#[test]
fn failed_run_returns_to_idle_so_the_user_can_try_again() {
    runtime().block_on(async {
        let (scheduler, probed) = probing(Err(JobError::ExecutionFailed(String::from("boom"))));
        assert_eq!(
            scheduler.request_run(ScheduledJobId::EstimateCycle),
            ManualRunRequest::Accepted
        );
        let report = scheduler.tick_once().await;
        assert_eq!(
            report.records[0].outcome,
            JobRunOutcome::Failed(JobError::ExecutionFailed(String::from("boom")))
        );
        assert_eq!(
            activity_of(&scheduler, ScheduledJobId::EstimateCycle),
            Some(JobActivity::Idle)
        );
        assert_eq!(
            scheduler.request_run(ScheduledJobId::EstimateCycle),
            ManualRunRequest::Accepted
        );
        scheduler.tick_once().await;
        assert_eq!(probed.read().expect("기록").len(), 2);
    });
}

struct PausedQueue;

impl AiJobQueue for PausedQueue {
    fn request_background_slot(
        &self,
        _job: ScheduledJobId,
        _now: Timestamp,
    ) -> impl Future<Output = Result<AiQueueAdmission, AiQueueError>> + Send {
        std::future::ready(Ok(AiQueueAdmission::PausedForChat))
    }

    fn release_background_slot(
        &self,
        _job: ScheduledJobId,
        _now: Timestamp,
    ) -> impl Future<Output = Result<(), AiQueueError>> + Send {
        std::future::ready(Ok(()))
    }
}

#[test]
fn manual_ai_run_held_by_the_ai_queue_is_recorded_as_waiting_and_never_starts() {
    runtime().block_on(async {
        let (job, runs) = RecordingJob::new(
            ScheduledJobId::MorningBriefing,
            JobConfig {
                kind: JobKind::AiBackground,
                ..code_config(daily(4, 0), MissedPolicy::Skip)
            },
            StartupPolicy::WaitForSchedule,
        );
        let mut registry = JobRegistry::new();
        registry.register(job).expect("등록");
        let (scheduler, sink) = with_sink(PausedQueue, registry);
        assert_eq!(
            scheduler.request_run(ScheduledJobId::MorningBriefing),
            ManualRunRequest::Accepted
        );
        scheduler.tick_once().await;
        assert_eq!(runs.read().await.len(), 0);
        assert_eq!(
            sink.seen(),
            vec![Seen::Recorded(
                ScheduledJobId::MorningBriefing,
                JobRunOutcome::DeferredByAiQueue { resumes_at: None }
            )]
        );
        assert_eq!(
            activity_of(&scheduler, ScheduledJobId::MorningBriefing),
            Some(JobActivity::Idle)
        );
        assert_eq!(scheduler.tick_once().await.records.len(), 0);
    });
}
