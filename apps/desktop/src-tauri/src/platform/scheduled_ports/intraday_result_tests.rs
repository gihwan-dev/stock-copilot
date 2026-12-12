use super::intraday_review_result;
use application::{
    InformationError, IntradayReviewOutcome, IntradayReviewReport, ProcessEnd, ProcessExitCode,
    ProviderFailure, ResetTime, StreamFailureKind,
};
use scheduler::JobError;

const UNAVAILABLE: InformationError = InformationError::Unavailable(ResetTime::NotProvided);

#[test]
fn a_completed_intraday_review_is_ok() {
    assert_eq!(
        intraday_review_result(IntradayReviewReport {
            outcome: IntradayReviewOutcome::Completed,
            provider: None,
        }),
        Ok(())
    );
}

#[test]
fn a_provider_failure_names_its_stage_and_end_cause() {
    assert_eq!(
        intraday_review_result(IntradayReviewReport {
            outcome: IntradayReviewOutcome::ProviderUnavailable,
            provider: Some(ProviderFailure::Streaming(
                UNAVAILABLE,
                Some(StreamFailureKind::ProcessEnded(ProcessEnd::Code(
                    ProcessExitCode::new(1_i32)
                ))),
            )),
        }),
        Err(JobError::ExecutionFailed(String::from(
            "ProviderUnavailable:stream_unavailable:exit_code_1"
        )))
    );
    assert_eq!(
        intraday_review_result(IntradayReviewReport {
            outcome: IntradayReviewOutcome::ProviderUnavailable,
            provider: Some(ProviderFailure::Start(UNAVAILABLE)),
        }),
        Err(JobError::ExecutionFailed(String::from(
            "ProviderUnavailable:start_unavailable"
        )))
    );
}

#[test]
fn outcomes_without_provider_detail_keep_their_old_reason() {
    assert_eq!(
        intraday_review_result(IntradayReviewReport {
            outcome: IntradayReviewOutcome::ProviderUnavailable,
            provider: None,
        }),
        Err(JobError::ExecutionFailed(String::from(
            "ProviderUnavailable"
        )))
    );
    assert_eq!(
        intraday_review_result(IntradayReviewReport {
            outcome: IntradayReviewOutcome::RateLimited,
            provider: None,
        }),
        Err(JobError::ExecutionFailed(String::from("RateLimited")))
    );
}
