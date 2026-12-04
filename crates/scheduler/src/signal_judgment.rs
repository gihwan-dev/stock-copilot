use crate::registry::{JobFuture, ScheduledJob};
use crate::types::{
    JobConfig, JobEnablement, JobError, JobKind, JobRunDetail, KstTimeOfDay, MissedPolicy,
    ScheduleRule, ScheduledJobId,
};
use domain::{KnownMarket, Nanosecond, SpanSeconds, TimeSpan, Timestamp};
use std::future::Future;
use std::sync::Arc;

const KR_DELAY_MINUTES: u64 = 45;
const US_DELAY_MINUTES: u64 = 35;
const SECONDS_PER_MINUTE: u64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SignalJudgmentTally {
    pub judged: u32,
    pub estimated: u32,
}

pub trait SignalJudgmentPort: Send + Sync {
    fn judge(
        &self,
        market: KnownMarket,
        now: Timestamp,
    ) -> impl Future<Output = Result<SignalJudgmentTally, JobError>> + Send;
}

#[derive(Debug)]
pub struct SignalJudgmentJob<P> {
    market: KnownMarket,
    port: Arc<P>,
}

impl<P: SignalJudgmentPort> SignalJudgmentJob<P> {
    #[must_use]
    pub const fn domestic(port: Arc<P>) -> Self {
        Self {
            market: KnownMarket::Kr,
            port,
        }
    }

    #[must_use]
    pub const fn us(port: Arc<P>) -> Self {
        Self {
            market: KnownMarket::Us,
            port,
        }
    }
}

fn after_close(market: KnownMarket) -> ScheduleRule {
    let (wait, hour, minute) = match market {
        KnownMarket::Kr => (KR_DELAY_MINUTES, 16, 15),
        KnownMarket::Us => (US_DELAY_MINUTES, 6, 35),
    };
    let span = TimeSpan::try_new(
        SpanSeconds::new(wait.saturating_mul(SECONDS_PER_MINUTE)),
        Nanosecond::new(0),
    );
    match (span, KstTimeOfDay::try_new(hour, minute)) {
        (Ok(delay), Ok(fallback)) => ScheduleRule::AfterMarketClose {
            market,
            delay,
            fallback,
        },
        (Err(_), _) | (_, Err(_)) => ScheduleRule::EventTriggered,
    }
}

impl<P: SignalJudgmentPort> ScheduledJob for SignalJudgmentJob<P> {
    fn id(&self) -> ScheduledJobId {
        match self.market {
            KnownMarket::Kr => ScheduledJobId::SignalJudgment,
            KnownMarket::Us => ScheduledJobId::UsSignalJudgment,
        }
    }

    fn default_config(&self) -> JobConfig {
        JobConfig {
            kind: JobKind::CodeOnly,
            schedule: after_close(self.market),
            missed_policy: MissedPolicy::CatchUpOnce,
            enabled: JobEnablement::Enabled,
        }
    }

    fn run(&self, now: Timestamp) -> JobFuture<'_> {
        Box::pin(async move {
            let tally = self.port.judge(self.market, now).await?;
            Ok(JobRunDetail::new("signals_judged", tally.judged))
        })
    }
}
