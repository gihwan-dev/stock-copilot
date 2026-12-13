use crate::exchange_calendar::{MarketDayStatus, market_day_status};
use crate::registry::{JobFuture, ScheduledJob};
use crate::types::{
    JobAttempt, JobConfig, JobEnablement, JobError, JobKind, JobRunCause, JobRunContext,
    JobRunDetail, KstTimeOfDay, MissedPolicy, ScheduleRule, ScheduledJobId,
};
use domain::{BriefingKind, KnownMarket, Nanosecond, SpanSeconds, TimeSpan, Timestamp};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

pub const PRE_US_MARKET_LEAD_MINUTES: u64 = 40;
pub const BRIEFING_RETRY_PAUSE: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BriefingRunResult {
    Completed,
    Failed,
    FailedTransient,
}

const fn briefing_market(kind: BriefingKind) -> KnownMarket {
    match kind {
        BriefingKind::Morning | BriefingKind::ClosingReview => KnownMarket::Kr,
        BriefingKind::PreUsMarket => KnownMarket::Us,
    }
}

fn briefing_day_status(kind: BriefingKind, scheduled_for: Timestamp) -> MarketDayStatus {
    let market = briefing_market(kind);
    scheduled_for
        .in_exchange_zone(market)
        .map_or(MarketDayStatus::Open, |local| {
            market_day_status(market, local.offset_calendar_date())
        })
}

fn finished(attempt: JobAttempt) -> JobRunDetail {
    JobRunDetail::new("briefing_finished", 1).on_attempt(attempt)
}

fn failed(attempt: JobAttempt) -> JobError {
    match attempt {
        JobAttempt::First => JobError::ExecutionFailed(String::from("briefing_failed")),
        JobAttempt::Retry => JobError::ExecutionFailed(String::from("briefing_failed attempt=2")),
    }
}

pub trait BriefingPort: Send + Sync {
    fn run(
        &self,
        kind: BriefingKind,
        now: Timestamp,
    ) -> impl Future<Output = Result<BriefingRunResult, JobError>> + Send;
    fn run_attempt(
        &self,
        kind: BriefingKind,
        now: Timestamp,
        _attempt: JobAttempt,
    ) -> impl Future<Output = Result<BriefingRunResult, JobError>> + Send {
        self.run(kind, now)
    }
}

fn ai_job(schedule: ScheduleRule) -> JobConfig {
    JobConfig {
        kind: JobKind::AiBackground,
        schedule,
        missed_policy: MissedPolicy::Skip,
        enabled: JobEnablement::Enabled,
    }
}

fn daily(hour: u8, minute: u8) -> ScheduleRule {
    match KstTimeOfDay::try_new(hour, minute) {
        Ok(time) => ScheduleRule::DailyKst(time),
        Err(_) => ScheduleRule::EventTriggered,
    }
}

fn pre_us_rule() -> ScheduleRule {
    let lead_span = TimeSpan::try_new(
        SpanSeconds::new(PRE_US_MARKET_LEAD_MINUTES.saturating_mul(60)),
        Nanosecond::new(0),
    );
    match (lead_span, KstTimeOfDay::try_new(22, 50)) {
        (Ok(lead), Ok(fallback)) => ScheduleRule::BeforeMarketOpen {
            market: KnownMarket::Us,
            lead,
            fallback,
        },
        (Err(_), _) | (_, Err(_)) => ScheduleRule::EventTriggered,
    }
}

#[derive(Debug)]
pub struct BriefingJob<P> {
    kind: BriefingKind,
    port: Arc<P>,
    retry_pause: Duration,
}

impl<P: BriefingPort> BriefingJob<P> {
    #[must_use]
    pub const fn morning(port: Arc<P>) -> Self {
        Self {
            kind: BriefingKind::Morning,
            port,
            retry_pause: BRIEFING_RETRY_PAUSE,
        }
    }

    #[must_use]
    pub const fn closing_review(port: Arc<P>) -> Self {
        Self {
            kind: BriefingKind::ClosingReview,
            port,
            retry_pause: BRIEFING_RETRY_PAUSE,
        }
    }

    #[must_use]
    pub const fn pre_us_market(port: Arc<P>) -> Self {
        Self {
            kind: BriefingKind::PreUsMarket,
            port,
            retry_pause: BRIEFING_RETRY_PAUSE,
        }
    }

    #[must_use]
    pub const fn with_retry_pause(mut self, pause: Duration) -> Self {
        self.retry_pause = pause;
        self
    }

    async fn retry(&self, now: Timestamp) -> Result<JobRunDetail, JobError> {
        tokio::time::sleep(self.retry_pause).await;
        match self
            .port
            .run_attempt(self.kind, now, JobAttempt::Retry)
            .await?
        {
            BriefingRunResult::Completed => Ok(finished(JobAttempt::Retry)),
            BriefingRunResult::Failed | BriefingRunResult::FailedTransient => {
                Err(failed(JobAttempt::Retry))
            }
        }
    }
}

impl<P: BriefingPort> ScheduledJob for BriefingJob<P> {
    fn id(&self) -> ScheduledJobId {
        match self.kind {
            BriefingKind::Morning => ScheduledJobId::MorningBriefing,
            BriefingKind::ClosingReview => ScheduledJobId::ClosingReview,
            BriefingKind::PreUsMarket => ScheduledJobId::PreUsMarketCheck,
        }
    }

    fn default_config(&self) -> JobConfig {
        match self.kind {
            BriefingKind::Morning => ai_job(daily(8, 20)),
            BriefingKind::ClosingReview => ai_job(daily(15, 50)),
            BriefingKind::PreUsMarket => ai_job(pre_us_rule()),
        }
    }

    fn run(&self, now: Timestamp) -> JobFuture<'_> {
        self.run_in(JobRunContext::scheduled(now, now))
    }

    fn run_in(&self, context: JobRunContext) -> JobFuture<'_> {
        Box::pin(async move {
            let day_status = match context.cause {
                JobRunCause::Scheduled => briefing_day_status(self.kind, context.scheduled_for),
                JobRunCause::Manual => MarketDayStatus::Open,
            };
            if day_status == MarketDayStatus::Closed {
                return Ok(JobRunDetail::new("market_closed", 0));
            }
            let now = context.now;
            match self
                .port
                .run_attempt(self.kind, now, JobAttempt::First)
                .await?
            {
                BriefingRunResult::Completed => Ok(finished(JobAttempt::First)),
                BriefingRunResult::Failed => Err(failed(JobAttempt::First)),
                BriefingRunResult::FailedTransient => self.retry(now).await,
            }
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EstimateCycleTally {
    pub attempted: u32,
    pub submitted: u32,
}

pub trait EstimateCyclePort: Send + Sync {
    fn run_cycle(
        &self,
        now: Timestamp,
    ) -> impl Future<Output = Result<EstimateCycleTally, JobError>> + Send;
}

#[derive(Debug)]
pub struct EstimateCycleJob<P> {
    port: Arc<P>,
}

impl<P: EstimateCyclePort> EstimateCycleJob<P> {
    #[must_use]
    pub const fn new(port: Arc<P>) -> Self {
        Self { port }
    }
}

impl<P: EstimateCyclePort> ScheduledJob for EstimateCycleJob<P> {
    fn id(&self) -> ScheduledJobId {
        ScheduledJobId::EstimateCycle
    }

    fn default_config(&self) -> JobConfig {
        JobConfig {
            missed_policy: MissedPolicy::CatchUpOnce,
            ..ai_job(daily(1, 0))
        }
    }

    fn run(&self, now: Timestamp) -> JobFuture<'_> {
        Box::pin(async move {
            let tally = self.port.run_cycle(now).await?;
            Ok(JobRunDetail::new("estimates_submitted", tally.submitted))
        })
    }
}
