use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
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

struct StubExportPort(Result<u32, JobError>);

impl WeeklyRuleSignalExportPort for StubExportPort {
    fn export(&self, _now: Timestamp) -> impl Future<Output = Result<u32, JobError>> + Send {
        std::future::ready(self.0.clone())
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
        ScheduledJobId::from_code(ScheduledJobId::WeeklyRuleSignalExport.as_code()),
        Some(ScheduledJobId::WeeklyRuleSignalExport)
    );
    let ok_job = WeeklyRuleSignalExportJob::new(Arc::new(StubExportPort(Ok(42))));
    assert_eq!(ok_job.id(), ScheduledJobId::WeeklyRuleSignalExport);
    let config = ok_job.default_config();
    assert_eq!(config.kind, JobKind::CodeOnly);
    assert_eq!(config.missed_policy, MissedPolicy::CatchUpOnce);
    assert_eq!(config.enabled, JobEnablement::Enabled);
    assert_eq!(
        config.schedule,
        ScheduleRule::WeeklyKst {
            weekday: KstWeekday::Sunday,
            time: KstTimeOfDay::try_new(
                WEEKLY_RULE_SIGNAL_EXPORT_HOUR_KST,
                WEEKLY_RULE_SIGNAL_EXPORT_MINUTE_KST,
            )
            .expect("시각"),
        }
    );
    let detail = block_on(ok_job.run(now_kst())).expect("실행 성공");
    assert_eq!(detail, JobRunDetail::new("rule_signal_exported", 42));

    let err_job = WeeklyRuleSignalExportJob::new(Arc::new(StubExportPort(Err(
        JobError::StorageFailure(String::from("io-failed")),
    ))));
    let failure = block_on(err_job.run(now_kst())).expect_err("실패 전파");
    assert_eq!(failure, JobError::StorageFailure(String::from("io-failed")));
}
