use crate::registry::{JobFuture, ScheduledJob};
use crate::types::{
    JobConfig, JobEnablement, JobError, JobKind, JobRunDetail, KstTimeOfDay, MissedPolicy,
    ScheduleRule, ScheduledJobId,
};
use domain::Timestamp;
use std::future::Future;
use std::sync::Arc;

pub const JOURNAL_REVIEW_HOUR_KST: u8 = 22;
pub const JOURNAL_REVIEW_MINUTE_KST: u8 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JournalReviewJobOutcome {
    Reviewed(u32),
    NoEntries,
    AlreadyReviewed,
}

pub trait JournalReviewPort: Send + Sync {
    fn review_journal_day(
        &self,
        now: Timestamp,
    ) -> impl Future<Output = Result<JournalReviewJobOutcome, JobError>> + Send;
}

#[derive(Debug)]
pub struct JournalReviewJob<P> {
    port: Arc<P>,
}

impl<P: JournalReviewPort> JournalReviewJob<P> {
    #[must_use]
    pub const fn new(port: Arc<P>) -> Self {
        Self { port }
    }
}

impl<P: JournalReviewPort> ScheduledJob for JournalReviewJob<P> {
    fn id(&self) -> ScheduledJobId {
        ScheduledJobId::JournalReview
    }

    fn default_config(&self) -> JobConfig {
        let schedule =
            match KstTimeOfDay::try_new(JOURNAL_REVIEW_HOUR_KST, JOURNAL_REVIEW_MINUTE_KST) {
                Ok(time) => ScheduleRule::DailyKst(time),
                Err(_) => ScheduleRule::EventTriggered,
            };
        JobConfig {
            kind: JobKind::AiBackground,
            schedule,
            missed_policy: MissedPolicy::CatchUpOnce,
            enabled: JobEnablement::Enabled,
        }
    }

    fn run(&self, now: Timestamp) -> JobFuture<'_> {
        Box::pin(async move {
            let detail = match self.port.review_journal_day(now).await? {
                JournalReviewJobOutcome::Reviewed(count) => {
                    JobRunDetail::new("journal_review_saved", count)
                }
                JournalReviewJobOutcome::NoEntries => {
                    JobRunDetail::new("journal_review_no_entries", 0)
                }
                JournalReviewJobOutcome::AlreadyReviewed => {
                    JobRunDetail::new("journal_review_already_done", 0)
                }
            };
            Ok(detail)
        })
    }
}
