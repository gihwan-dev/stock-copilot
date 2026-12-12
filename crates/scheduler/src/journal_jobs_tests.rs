use crate::{
    JobEnablement, JobError, JobKind, JobRunDetail, JournalReviewJob, JournalReviewJobOutcome,
    JournalReviewPort, KstTimeOfDay, MissedPolicy, ScheduleRule, ScheduledJob, ScheduledJobId,
};
use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
use std::sync::Arc;
use tokio::sync::Mutex;

struct StubReview {
    reply: Mutex<Result<JournalReviewJobOutcome, JobError>>,
    calls: Mutex<Vec<Timestamp>>,
}

impl JournalReviewPort for StubReview {
    async fn review_journal_day(
        &self,
        now: Timestamp,
    ) -> Result<JournalReviewJobOutcome, JobError> {
        self.calls.lock().await.push(now);
        self.reply.lock().await.clone()
    }
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

#[test]
fn journal_review_job_is_a_daily_ai_job_at_ten_pm_that_catches_up_once() {
    let port = Arc::new(StubReview {
        reply: Mutex::new(Ok(JournalReviewJobOutcome::NoEntries)),
        calls: Mutex::new(Vec::new()),
    });
    let job = JournalReviewJob::new(port);
    assert_eq!(job.id(), ScheduledJobId::JournalReview);
    assert_eq!(job.id().as_code(), "journal_review");
    assert_eq!(
        ScheduledJobId::from_code("journal_review"),
        Some(ScheduledJobId::JournalReview)
    );
    let config = job.default_config();
    assert_eq!(config.kind, JobKind::AiBackground);
    assert_eq!(config.missed_policy, MissedPolicy::CatchUpOnce);
    assert_eq!(config.enabled, JobEnablement::Enabled);
    assert_eq!(
        config.schedule,
        ScheduleRule::DailyKst(KstTimeOfDay::try_new(22, 0).expect("시각"))
    );
}

#[test]
fn journal_review_job_maps_each_outcome_and_passes_failures_through() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("런타임");
    let cases = [
        (
            Ok(JournalReviewJobOutcome::Reviewed(2)),
            Ok(JobRunDetail::new("journal_review_saved", 2)),
        ),
        (
            Ok(JournalReviewJobOutcome::NoEntries),
            Ok(JobRunDetail::new("journal_review_no_entries", 0)),
        ),
        (
            Ok(JournalReviewJobOutcome::AlreadyReviewed),
            Ok(JobRunDetail::new("journal_review_already_done", 0)),
        ),
        (
            Err(JobError::ExecutionFailed(String::from(
                "journal_ai:Interrupted",
            ))),
            Err(JobError::ExecutionFailed(String::from(
                "journal_ai:Interrupted",
            ))),
        ),
    ];
    for (reply, expected) in cases {
        let port = Arc::new(StubReview {
            reply: Mutex::new(reply),
            calls: Mutex::new(Vec::new()),
        });
        let job = JournalReviewJob::new(Arc::clone(&port));
        let ran = rt.block_on(job.run(at(1_765_544_400)));
        assert_eq!(ran, expected);
        assert_eq!(*rt.block_on(port.calls.lock()), vec![at(1_765_544_400)]);
    }
}
