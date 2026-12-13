#[cfg(test)]
mod tests {
    use application::{
        BriefingDiagnosis, BriefingRetry, InformationError, IsolationFailure, ProcessEnd,
        ProcessExitCode, ProcessSignalNumber, ProviderFailure, ResetTime, ResponseMismatch,
        StreamFailureKind, TurnFailure,
    };

    const UNAVAILABLE: InformationError = InformationError::Unavailable(ResetTime::NotProvided);

    const fn streaming(kind: StreamFailureKind) -> BriefingDiagnosis {
        BriefingDiagnosis::ProviderUnavailable(ProviderFailure::Streaming(UNAVAILABLE, Some(kind)))
    }

    #[test]
    fn overload_server_error_disconnect_idle_timeout_and_abnormal_process_end_are_transient() {
        for kind in [
            StreamFailureKind::TurnFailed(TurnFailure::Overloaded),
            StreamFailureKind::TurnFailed(TurnFailure::ServerError),
            StreamFailureKind::Disconnected,
            StreamFailureKind::IdleTimeout,
            StreamFailureKind::ProcessEnded(ProcessEnd::Signal(ProcessSignalNumber::new(9))),
            StreamFailureKind::ProcessEnded(ProcessEnd::KilledAfterGrace),
            StreamFailureKind::ProcessEnded(ProcessEnd::StatusUnknown),
        ] {
            assert_eq!(
                streaming(kind).retry(),
                BriefingRetry::Transient,
                "{kind:?}"
            );
        }
    }

    #[test]
    fn authentication_limits_bad_requests_exit_codes_and_reply_faults_are_permanent() {
        for kind in [
            StreamFailureKind::TurnFailed(TurnFailure::Authentication),
            StreamFailureKind::TurnFailed(TurnFailure::Billing),
            StreamFailureKind::TurnFailed(TurnFailure::UsageLimit),
            StreamFailureKind::TurnFailed(TurnFailure::InvalidRequest),
            StreamFailureKind::TurnFailed(TurnFailure::MaxTurns),
            StreamFailureKind::TurnFailed(TurnFailure::ExecutionError),
            StreamFailureKind::TurnFailed(TurnFailure::Other),
            StreamFailureKind::ProcessEnded(ProcessEnd::Code(ProcessExitCode::new(1))),
            StreamFailureKind::ProcessEnded(ProcessEnd::Code(ProcessExitCode::new(0))),
            StreamFailureKind::LineTooLong,
            StreamFailureKind::MalformedJson,
            StreamFailureKind::EmptyLine,
            StreamFailureKind::UnexpectedShape,
            StreamFailureKind::FieldTooLong,
            StreamFailureKind::InvalidValue,
            StreamFailureKind::OutOfOrder,
            StreamFailureKind::IsolationRegressed,
            StreamFailureKind::PreflightMismatch,
            StreamFailureKind::MissingReply,
        ] {
            assert_eq!(
                streaming(kind).retry(),
                BriefingRetry::Permanent,
                "{kind:?}"
            );
        }
    }

    #[test]
    fn failures_without_a_stream_cause_are_permanent() {
        for diagnosis in [
            BriefingDiagnosis::ProviderUnavailable(ProviderFailure::Start(UNAVAILABLE)),
            BriefingDiagnosis::ProviderUnavailable(ProviderFailure::Streaming(UNAVAILABLE, None)),
            BriefingDiagnosis::ProviderUnavailable(ProviderFailure::Streaming(
                InformationError::InvalidResponse(ResponseMismatch::Schema),
                None,
            )),
            BriefingDiagnosis::IsolationRejected(IsolationFailure::LoginRequired),
            BriefingDiagnosis::RateLimited,
            BriefingDiagnosis::EmptyResult,
            BriefingDiagnosis::PromptRejected,
            BriefingDiagnosis::FormatRejected,
        ] {
            assert_eq!(diagnosis.retry(), BriefingRetry::Permanent, "{diagnosis:?}");
        }
    }
}
