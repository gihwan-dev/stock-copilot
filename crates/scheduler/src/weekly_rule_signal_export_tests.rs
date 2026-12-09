use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, RwLock};
use std::task::{Context, Poll, Waker};

use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};

use crate::{
    JobEnablement, JobError, JobKind, JobRunDetail, KstTimeOfDay, KstWeekday, MissedPolicy,
    ScheduleRule, ScheduledJob, ScheduledJobId, WEEKLY_RULE_SIGNAL_EXPORT_HOUR_KST,
    WEEKLY_RULE_SIGNAL_EXPORT_MINUTE_KST, WeeklyRuleSignalExportJob, WeeklyRuleSignalExportPort,
};

fn block_on<F: Future>(future: F) -> F::Output {
    let mut context = Context::from_waker(Waker::noop());
    let mut pinned = Box::pin(future);
    loop {
        match Pin::as_mut(&mut pinned).poll(&mut context) {
            Poll::Ready(value) => return value,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}

struct StubExportPort {
    outcome: Result<u32, JobError>,
    seen: RwLock<Vec<Timestamp>>,
}

impl StubExportPort {
    fn new(outcome: Result<u32, JobError>) -> Self {
        Self {
            outcome,
            seen: RwLock::new(Vec::new()),
        }
    }
}

impl WeeklyRuleSignalExportPort for StubExportPort {
    fn export(&self, now: Timestamp) -> impl Future<Output = Result<u32, JobError>> + Send {
        self.seen.write().expect("잠금").push(now);
        std::future::ready(self.outcome.clone())
    }
}

fn now_kst() -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(1_795_000_000),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

#[test]
fn weekly_rule_signal_export_job_round_trips_code_schedule_and_outcome() {
    assert_eq!(
        ScheduledJobId::WeeklyRuleSignalExport.as_code(),
        "weekly_rule_signal_export"
    );
    assert_eq!(
        ScheduledJobId::from_code("weekly_rule_signal_export"),
        Some(ScheduledJobId::WeeklyRuleSignalExport)
    );
    assert_eq!(WEEKLY_RULE_SIGNAL_EXPORT_HOUR_KST, 21);
    assert_eq!(WEEKLY_RULE_SIGNAL_EXPORT_MINUTE_KST, 0);

    let ok_port = Arc::new(StubExportPort::new(Ok(42)));
    let ok_job = WeeklyRuleSignalExportJob::new(Arc::clone(&ok_port));
    assert_eq!(ok_job.id(), ScheduledJobId::WeeklyRuleSignalExport);
    let config = ok_job.default_config();
    assert_eq!(config.kind, JobKind::CodeOnly);
    assert_eq!(config.missed_policy, MissedPolicy::CatchUpOnce);
    assert_eq!(config.enabled, JobEnablement::Enabled);
    assert_eq!(
        config.schedule,
        ScheduleRule::WeeklyKst {
            weekday: KstWeekday::Sunday,
            time: KstTimeOfDay::try_new(21, 0).expect("시각"),
        }
    );
    let now = now_kst();
    let detail = block_on(ok_job.run(now)).expect("실행 성공");
    assert_eq!(detail, JobRunDetail::new("rule_signal_exported", 42));
    assert_eq!(*ok_port.seen.read().expect("잠금"), vec![now]);

    let zero_job = WeeklyRuleSignalExportJob::new(Arc::new(StubExportPort::new(Ok(0))));
    let zero_detail = block_on(zero_job.run(now)).expect("0건 성공");
    assert_eq!(zero_detail, JobRunDetail::new("rule_signal_exported", 0));

    let err_job = WeeklyRuleSignalExportJob::new(Arc::new(StubExportPort::new(Err(
        JobError::StorageFailure(String::from("io-failed")),
    ))));
    let failure = block_on(err_job.run(now)).expect_err("실패 전파");
    assert_eq!(failure, JobError::StorageFailure(String::from("io-failed")));
}
