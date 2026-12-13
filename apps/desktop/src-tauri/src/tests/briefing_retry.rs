use crate::diagnostics_log::format_line;
use crate::platform::job_settings::job_diagnosis;
use crate::platform::scheduled_ports::briefing_failure_result;
use application::{
    BriefingDiagnosis, DiagnosticEvent, InformationError, IsolationFailure, ProviderFailure,
    ResetTime, StreamFailureKind, TurnFailure,
};
use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
use scheduler::{
    BriefingRunResult, JobError, JobExecutionRecord, JobRunDetail, JobRunOutcome, ScheduledJobId,
};

fn morning_at() -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(1_795_562_400),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

const fn streaming(kind: StreamFailureKind) -> BriefingDiagnosis {
    BriefingDiagnosis::ProviderUnavailable(ProviderFailure::Streaming(
        InformationError::Unavailable(ResetTime::NotProvided),
        Some(kind),
    ))
}

fn line(outcome: JobRunOutcome) -> String {
    let at = morning_at();
    let record = JobExecutionRecord {
        id: ScheduledJobId::MorningBriefing,
        scheduled_for: at,
        evaluated_at: at,
        outcome,
    };
    format_line(at, &DiagnosticEvent::Job(job_diagnosis(&record)))
}

#[test]
fn transient_briefing_failures_ask_the_job_to_retry_and_permanent_ones_do_not() {
    for transient in [
        streaming(StreamFailureKind::TurnFailed(TurnFailure::Overloaded)),
        streaming(StreamFailureKind::TurnFailed(TurnFailure::ServerError)),
        streaming(StreamFailureKind::Disconnected),
        streaming(StreamFailureKind::IdleTimeout),
    ] {
        assert_eq!(
            briefing_failure_result(Some(transient)),
            BriefingRunResult::FailedTransient,
            "{transient:?}"
        );
    }
    for permanent in [
        Some(streaming(StreamFailureKind::TurnFailed(
            TurnFailure::Authentication,
        ))),
        Some(streaming(StreamFailureKind::TurnFailed(
            TurnFailure::UsageLimit,
        ))),
        Some(streaming(StreamFailureKind::TurnFailed(
            TurnFailure::InvalidRequest,
        ))),
        Some(BriefingDiagnosis::RateLimited),
        Some(BriefingDiagnosis::IsolationRejected(
            IsolationFailure::LoginRequired,
        )),
        None,
    ] {
        assert_eq!(
            briefing_failure_result(permanent),
            BriefingRunResult::Failed,
            "{permanent:?}"
        );
    }
}

#[test]
fn briefing_diagnosis_lines_show_the_skip_and_the_retry_attempt() {
    assert_eq!(
        line(JobRunOutcome::Executed(JobRunDetail::new(
            "market_closed",
            0
        ))),
        "2026-11-25T08:20:00+09:00 job id=morning_briefing result=executed summary=market_closed processed=0"
    );
    assert_eq!(
        line(JobRunOutcome::Executed(JobRunDetail::new(
            "briefing_finished attempt=2",
            1
        ))),
        "2026-11-25T08:20:00+09:00 job id=morning_briefing result=executed summary=briefing_finished attempt=2 processed=1"
    );
    assert_eq!(
        line(JobRunOutcome::Failed(JobError::ExecutionFailed(
            String::from("briefing_failed attempt=2")
        ))),
        "2026-11-25T08:20:00+09:00 job id=morning_briefing result=failed reason=execution-failed:briefing_failed attempt=2"
    );
}
