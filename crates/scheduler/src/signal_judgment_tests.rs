use crate::fixture_tests::{kst, runtime, span_secs};
use crate::{
    DisabledAiJobQueue, JobError, JobRegistry, KstTimeOfDay, ScheduleRule, ScheduledJob,
    ScheduledJobId, Scheduler, SignalJudgmentJob, SignalJudgmentPort, SignalJudgmentTally,
};
use domain::{KnownMarket, Timestamp};
use std::sync::Arc;
use testkit_ports::SteppedClock;
use tokio::sync::RwLock;

struct RecordingJudgment(RwLock<Vec<(KnownMarket, Timestamp)>>);

impl SignalJudgmentPort for RecordingJudgment {
    async fn judge(
        &self,
        market: KnownMarket,
        now: Timestamp,
    ) -> Result<SignalJudgmentTally, JobError> {
        self.0.write().await.push((market, now));
        Ok(SignalJudgmentTally {
            judged: 4,
            estimated: 1,
        })
    }
}

#[test]
fn signal_judgment_runs_after_each_regular_close() {
    runtime().block_on(async {
        let port = Arc::new(RecordingJudgment(RwLock::new(Vec::new())));
        let domestic = SignalJudgmentJob::domestic(Arc::clone(&port));
        let us = SignalJudgmentJob::us(Arc::clone(&port));
        assert_eq!(domestic.id(), ScheduledJobId::SignalJudgment);
        assert_eq!(us.id(), ScheduledJobId::UsSignalJudgment);
        assert_eq!(
            domestic.default_config().schedule,
            ScheduleRule::AfterMarketClose {
                market: KnownMarket::Kr,
                delay: span_secs(2_700),
                fallback: KstTimeOfDay::try_new(16, 15).expect("시각"),
            }
        );
        assert_eq!(
            us.default_config().schedule,
            ScheduleRule::AfterMarketClose {
                market: KnownMarket::Us,
                delay: span_secs(2_100),
                fallback: KstTimeOfDay::try_new(6, 35).expect("시각"),
            }
        );
        let mut registry = JobRegistry::new();
        registry.register(domestic).expect("등록");
        registry.register(us).expect("등록");
        let clock = Arc::new(SteppedClock::new(kst(2026, 11, 25, 12, 0)));
        let scheduler = Scheduler::new(Arc::clone(&clock), Arc::new(DisabledAiJobQueue), registry)
            .expect("스케줄러");
        let before = scheduler.tick_once().await;
        assert_eq!(before.records.len(), 0);
        clock.advance_by(span_secs(4 * 3_600 + 900)).expect("시계");
        let after_close = scheduler.tick_once().await;
        assert_eq!(after_close.records.len(), 1);
        assert_eq!(after_close.records[0].id, ScheduledJobId::SignalJudgment);
        let calls = port.0.read().await;
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, KnownMarket::Kr);
    });
}

#[test]
fn signal_job_codes_round_trip() {
    for id in [
        ScheduledJobId::SignalJudgment,
        ScheduledJobId::UsSignalJudgment,
    ] {
        assert_eq!(ScheduledJobId::from_code(id.as_code()), Some(id));
    }
}
