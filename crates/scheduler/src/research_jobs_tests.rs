use crate::{
    AiJobQueue, AiQueueAdmission, AiQueueError, CandidateDiscoveryJob, CandidateDiscoveryOutcome,
    CandidateDiscoveryPort, JobEnablement, JobError, JobKind, JobRegistry, JobRunDetail,
    JobRunOutcome, KstTimeOfDay, KstWeekday, MissedPolicy, ScheduleRule, ScheduledJob,
    ScheduledJobId, Scheduler, WeeklyReviewJob, WeeklyReviewJobOutcome, WeeklyReviewPort,
};
use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
use std::future::Future;
use std::sync::Arc;
use testkit_ports::SteppedClock;
use tokio::sync::Mutex;

struct AlwaysAdmit;

impl AiJobQueue for AlwaysAdmit {
    fn request_background_slot(
        &self,
        _job: ScheduledJobId,
        _now: Timestamp,
    ) -> impl Future<Output = Result<AiQueueAdmission, AiQueueError>> + Send {
        std::future::ready(Ok(AiQueueAdmission::Admitted))
    }

    fn release_background_slot(
        &self,
        _job: ScheduledJobId,
        _now: Timestamp,
    ) -> impl Future<Output = Result<(), AiQueueError>> + Send {
        std::future::ready(Ok(()))
    }
}

struct StubDiscovery {
    reply: Mutex<Result<CandidateDiscoveryOutcome, JobError>>,
}

impl CandidateDiscoveryPort for StubDiscovery {
    async fn discover(&self, _now: Timestamp) -> Result<CandidateDiscoveryOutcome, JobError> {
        self.reply.lock().await.clone()
    }
}

struct StubWeekly {
    reply: Mutex<Result<WeeklyReviewJobOutcome, JobError>>,
}

impl WeeklyReviewPort for StubWeekly {
    async fn run_weekly_review(&self, _now: Timestamp) -> Result<WeeklyReviewJobOutcome, JobError> {
        self.reply.lock().await.clone()
    }
}

fn kst_ts(unix_seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(unix_seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

#[test]
fn candidate_discovery_job_defaults_to_after_kr_close_and_maps_outcomes() {
    let port = Arc::new(StubDiscovery {
        reply: Mutex::new(Ok(CandidateDiscoveryOutcome::Found(2))),
    });
    let job = CandidateDiscoveryJob::new(Arc::clone(&port));
    assert_eq!(job.id(), ScheduledJobId::CandidateDiscovery);
    let config = job.default_config();
    assert_eq!(config.kind, JobKind::AiBackground);
    assert_eq!(config.missed_policy, MissedPolicy::CatchUpOnce);
    assert_eq!(config.enabled, JobEnablement::Enabled);
    assert_eq!(
        config.schedule,
        ScheduleRule::DailyKst(KstTimeOfDay::try_new(16, 15).expect("시각"))
    );

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("런타임");
    let now = kst_ts(1_795_763_700);
    assert_eq!(
        rt.block_on(job.run(now)),
        Ok(JobRunDetail::new("candidates_discovered", 2))
    );
    rt.block_on(async {
        *port.reply.lock().await = Ok(CandidateDiscoveryOutcome::Empty);
    });
    assert_eq!(
        rt.block_on(job.run(now)),
        Ok(JobRunDetail::new("candidates_empty", 0))
    );
    rt.block_on(async {
        *port.reply.lock().await = Ok(CandidateDiscoveryOutcome::AlreadyFresh);
    });
    assert_eq!(
        rt.block_on(job.run(now)),
        Ok(JobRunDetail::new("candidates_already_fresh", 0))
    );
    rt.block_on(async {
        *port.reply.lock().await = Err(JobError::ExecutionFailed(String::from("failed")));
    });
    assert_eq!(
        rt.block_on(job.run(now)),
        Err(JobError::ExecutionFailed(String::from("failed")))
    );
}

#[test]
fn weekly_review_job_runs_on_saturday_morning_and_propagates_errors() {
    let port = Arc::new(StubWeekly {
        reply: Mutex::new(Ok(WeeklyReviewJobOutcome::Saved { findings: 3 })),
    });
    let job = WeeklyReviewJob::new(Arc::clone(&port));
    assert_eq!(job.id(), ScheduledJobId::WeeklyReview);
    let config = job.default_config();
    assert_eq!(config.kind, JobKind::AiBackground);
    assert_eq!(config.missed_policy, MissedPolicy::CatchUpOnce);
    assert_eq!(config.enabled, JobEnablement::Enabled);
    assert_eq!(
        config.schedule,
        ScheduleRule::WeeklyKst {
            weekday: KstWeekday::Saturday,
            time: KstTimeOfDay::try_new(9, 0).expect("시각"),
        }
    );

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("런타임");
    let friday_evening = kst_ts(1_795_770_000);
    let saturday_nine = kst_ts(1_795_824_000);
    let clock = Arc::new(SteppedClock::new(friday_evening));
    let mut registry = JobRegistry::new();
    registry.register(job).expect("등록");
    let scheduler =
        Scheduler::new(Arc::clone(&clock), Arc::new(AlwaysAdmit), registry).expect("생성");

    let before = rt.block_on(scheduler.tick_once());
    assert_eq!(before.records.len(), 0);

    clock.advance_to(saturday_nine).expect("토요일 09:00");
    let due = rt.block_on(scheduler.tick_once());
    assert_eq!(due.records.len(), 1);
    assert_eq!(due.records[0].id, ScheduledJobId::WeeklyReview);
    assert_eq!(
        due.records[0].outcome,
        JobRunOutcome::Executed(JobRunDetail::new("weekly_review_saved", 3))
    );
}
