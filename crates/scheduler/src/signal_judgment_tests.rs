use crate::fixture_tests::{FixedCalendar, date, kst, runtime, span_secs};
use crate::{
    DisabledAiJobQueue, JobError, JobRegistry, KstTimeOfDay, ScheduleRule, ScheduledJob,
    ScheduledJobId, Scheduler, SchedulerOptions, SignalJudgmentJob, SignalJudgmentPort,
    SignalJudgmentTally,
};
use domain::{
    KnownMarket, MarketCalendar, MarketSession, SessionData, SessionInformation, TimeInterval,
    Timestamp,
};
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

fn kr_session(day: u8, regular: Option<(u8, u8)>) -> MarketSession {
    let regular_market = regular.map(|(hour, minute)| {
        SessionData::try_new(
            TimeInterval::try_new(kst(2026, 11, day, 9, 0), kst(2026, 11, day, hour, minute))
                .expect("정규장"),
            None,
        )
        .expect("세션")
    });
    MarketSession::try_new(
        date(2026, 11, day),
        SessionInformation::Kr {
            pre_market: None,
            regular_market,
            after_market: None,
        },
    )
    .expect("국내 장")
}

#[test]
fn signal_judgment_skips_a_holiday_and_runs_once_per_close() {
    runtime().block_on(async {
        let port = Arc::new(RecordingJudgment(RwLock::new(Vec::new())));
        let mut registry = JobRegistry::new();
        registry
            .register(SignalJudgmentJob::domestic(Arc::clone(&port)))
            .expect("등록");
        let calendar = MarketCalendar::try_new(
            kr_session(24, Some((15, 30))),
            kr_session(25, None),
            kr_session(26, Some((15, 30))),
        )
        .expect("달력");
        let clock = Arc::new(SteppedClock::new(kst(2026, 11, 25, 12, 0)));
        let scheduler = Scheduler::with_options(
            Arc::clone(&clock),
            Arc::new(DisabledAiJobQueue),
            registry,
            SchedulerOptions {
                calendars: Arc::new(FixedCalendar(calendar)),
                ..SchedulerOptions::default()
            },
        )
        .expect("스케줄러");
        let due = scheduler.status_snapshots().await;
        assert_eq!(due[0].next_due, Some(kst(2026, 11, 26, 16, 15)));
        clock.advance_by(span_secs(6 * 3_600)).expect("시계");
        assert_eq!(scheduler.tick_once().await.records.len(), 0);
        clock.advance_by(span_secs(22 * 3_600 + 900)).expect("시계");
        assert_eq!(scheduler.tick_once().await.records.len(), 1);
        assert_eq!(scheduler.tick_once().await.records.len(), 0);
        assert_eq!(port.0.read().await.len(), 1);
    });
}
