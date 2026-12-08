use crate::registry::{JobFuture, ScheduledJob};
use crate::types::{
    JobConfig, JobEnablement, JobError, JobKind, JobRunDetail, KstTimeOfDay, KstWeekday,
    MissedPolicy, ScheduleRule, ScheduledJobId,
};
use domain::Timestamp;
use std::future::Future;
use std::sync::Arc;

pub const CANDIDATE_DISCOVERY_HOUR_KST: u8 = 16;
pub const CANDIDATE_DISCOVERY_MINUTE_KST: u8 = 15;
pub const WEEKLY_REVIEW_HOUR_KST: u8 = 9;
pub const WEEKLY_REVIEW_MINUTE_KST: u8 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandidateDiscoveryOutcome {
    Found(u32),
    Empty,
    AlreadyFresh,
}

pub trait CandidateDiscoveryPort: Send + Sync {
    fn discover(
        &self,
        now: Timestamp,
    ) -> impl Future<Output = Result<CandidateDiscoveryOutcome, JobError>> + Send;
}

#[derive(Debug)]
pub struct CandidateDiscoveryJob<P> {
    port: Arc<P>,
}

impl<P: CandidateDiscoveryPort> CandidateDiscoveryJob<P> {
    #[must_use]
    pub const fn new(port: Arc<P>) -> Self {
        Self { port }
    }
}

fn daily(hour: u8, minute: u8) -> ScheduleRule {
    match KstTimeOfDay::try_new(hour, minute) {
        Ok(time) => ScheduleRule::DailyKst(time),
        Err(_) => ScheduleRule::EventTriggered,
    }
}

fn weekly_saturday(hour: u8, minute: u8) -> ScheduleRule {
    match KstTimeOfDay::try_new(hour, minute) {
        Ok(time) => ScheduleRule::WeeklyKst {
            weekday: KstWeekday::Saturday,
            time,
        },
        Err(_) => ScheduleRule::EventTriggered,
    }
}

impl<P: CandidateDiscoveryPort> ScheduledJob for CandidateDiscoveryJob<P> {
    fn id(&self) -> ScheduledJobId {
        ScheduledJobId::CandidateDiscovery
    }

    fn default_config(&self) -> JobConfig {
        JobConfig {
            kind: JobKind::AiBackground,
            schedule: daily(CANDIDATE_DISCOVERY_HOUR_KST, CANDIDATE_DISCOVERY_MINUTE_KST),
            missed_policy: MissedPolicy::CatchUpOnce,
            enabled: JobEnablement::Enabled,
        }
    }

    fn run(&self, now: Timestamp) -> JobFuture<'_> {
        Box::pin(async move {
            match self.port.discover(now).await? {
                CandidateDiscoveryOutcome::Found(count) => {
                    Ok(JobRunDetail::new("candidates_discovered", count))
                }
                CandidateDiscoveryOutcome::Empty => Ok(JobRunDetail::new("candidates_empty", 0)),
                CandidateDiscoveryOutcome::AlreadyFresh => {
                    Ok(JobRunDetail::new("candidates_already_fresh", 0))
                }
            }
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeeklyReviewJobOutcome {
    Saved { findings: u32 },
    AlreadyDone,
    NotDue,
}

pub trait WeeklyReviewPort: Send + Sync {
    fn run_weekly_review(
        &self,
        now: Timestamp,
    ) -> impl Future<Output = Result<WeeklyReviewJobOutcome, JobError>> + Send;
}

#[derive(Debug)]
pub struct WeeklyReviewJob<P> {
    port: Arc<P>,
}

impl<P: WeeklyReviewPort> WeeklyReviewJob<P> {
    #[must_use]
    pub const fn new(port: Arc<P>) -> Self {
        Self { port }
    }
}

impl<P: WeeklyReviewPort> ScheduledJob for WeeklyReviewJob<P> {
    fn id(&self) -> ScheduledJobId {
        ScheduledJobId::WeeklyReview
    }

    fn default_config(&self) -> JobConfig {
        JobConfig {
            kind: JobKind::AiBackground,
            schedule: weekly_saturday(WEEKLY_REVIEW_HOUR_KST, WEEKLY_REVIEW_MINUTE_KST),
            missed_policy: MissedPolicy::CatchUpOnce,
            enabled: JobEnablement::Enabled,
        }
    }

    fn run(&self, now: Timestamp) -> JobFuture<'_> {
        Box::pin(async move {
            match self.port.run_weekly_review(now).await? {
                WeeklyReviewJobOutcome::Saved { findings } => {
                    Ok(JobRunDetail::new("weekly_review_saved", findings))
                }
                WeeklyReviewJobOutcome::AlreadyDone => {
                    Ok(JobRunDetail::new("weekly_review_already_done", 0))
                }
                WeeklyReviewJobOutcome::NotDue => Ok(JobRunDetail::new("weekly_review_not_due", 0)),
            }
        })
    }
}
