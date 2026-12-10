use crate::briefing_failure_code::briefing_failure_code;
use crate::fixture_tests::{kst, runtime};
use crate::{BriefingJob, BriefingPort, BriefingRunResult, JobError, ScheduledJob};
use application::{
    BriefingDiagnosis, CredentialSource, InformationError, IsolationFailure, ProviderFailure,
    ResetTime, ResponseMismatch, StreamFailureKind,
};
use domain::{BriefingKind, Timestamp};
use std::future::Future;
use std::sync::Arc;

struct DiagnosedBriefing(BriefingDiagnosis);

impl BriefingPort for DiagnosedBriefing {
    fn run(
        &self,
        _kind: BriefingKind,
        _now: Timestamp,
    ) -> impl Future<Output = Result<BriefingRunResult, JobError>> + Send {
        std::future::ready(Ok(BriefingRunResult::FailedWith(self.0)))
    }
}

const UNAVAILABLE: InformationError = InformationError::Unavailable(ResetTime::NotProvided);

#[test]
fn every_briefing_failure_reason_has_its_own_fixed_code() {
    let cases = [
        (
            BriefingDiagnosis::RateLimited,
            "briefing_failed:rate_limited",
        ),
        (
            BriefingDiagnosis::EmptyResult,
            "briefing_failed:empty_result",
        ),
        (
            BriefingDiagnosis::PromptRejected,
            "briefing_failed:prompt_rejected",
        ),
        (
            BriefingDiagnosis::FormatRejected,
            "briefing_failed:format_rejected",
        ),
        (
            BriefingDiagnosis::ProviderUnavailable(ProviderFailure::Start(UNAVAILABLE)),
            "briefing_failed:provider_unavailable:start_unavailable",
        ),
        (
            BriefingDiagnosis::IsolationRejected(IsolationFailure::Tools),
            "briefing_failed:isolation_rejected:tools",
        ),
    ];
    for (diagnosis, expected) in cases {
        assert_eq!(briefing_failure_code(diagnosis), expected);
    }
}

#[test]
fn provider_failure_code_names_the_call_stage_error_kind_and_stream_failure() {
    let cases = [
        (ProviderFailure::Start(UNAVAILABLE), "start_unavailable"),
        (
            ProviderFailure::Start(InformationError::InvalidResponse(ResponseMismatch::Schema)),
            "start_invalid_schema",
        ),
        (
            ProviderFailure::Start(InformationError::InvalidResponse(
                ResponseMismatch::Validation,
            )),
            "start_invalid_validation",
        ),
        (
            ProviderFailure::Start(InformationError::InvalidCredential(CredentialSource::Dart)),
            "start_invalid_credential",
        ),
        (
            ProviderFailure::Stream(UNAVAILABLE, None),
            "stream_unavailable",
        ),
        (
            ProviderFailure::Stream(UNAVAILABLE, Some(StreamFailureKind::MissingReply)),
            "stream_unavailable:missing_reply",
        ),
        (
            ProviderFailure::Stream(
                InformationError::InvalidResponse(ResponseMismatch::Validation),
                Some(StreamFailureKind::PreflightMismatch),
            ),
            "stream_invalid_validation:preflight_mismatch",
        ),
    ];
    for (provider, expected) in cases {
        assert_eq!(
            briefing_failure_code(BriefingDiagnosis::ProviderUnavailable(provider)),
            format!("briefing_failed:provider_unavailable:{expected}")
        );
    }
}

#[test]
fn stream_failure_kinds_map_to_distinct_snake_case_codes() {
    let cases = [
        (StreamFailureKind::LineTooLong, "line_too_long"),
        (StreamFailureKind::MalformedJson, "malformed_json"),
        (StreamFailureKind::EmptyLine, "empty_line"),
        (StreamFailureKind::UnexpectedShape, "unexpected_shape"),
        (StreamFailureKind::FieldTooLong, "field_too_long"),
        (StreamFailureKind::InvalidValue, "invalid_value"),
        (StreamFailureKind::OutOfOrder, "out_of_order"),
        (StreamFailureKind::IsolationRegressed, "isolation_regressed"),
        (StreamFailureKind::PreflightMismatch, "preflight_mismatch"),
        (StreamFailureKind::MissingReply, "missing_reply"),
    ];
    for (kind, expected) in cases {
        assert_eq!(
            briefing_failure_code(BriefingDiagnosis::ProviderUnavailable(
                ProviderFailure::Stream(UNAVAILABLE, Some(kind))
            )),
            format!("briefing_failed:provider_unavailable:stream_unavailable:{expected}")
        );
    }
}

#[test]
fn isolation_failure_causes_map_to_distinct_snake_case_codes() {
    let cases = [
        (IsolationFailure::Tools, "tools"),
        (IsolationFailure::McpServers, "mcp_servers"),
        (IsolationFailure::Plugins, "plugins"),
        (IsolationFailure::Skills, "skills"),
        (IsolationFailure::SlashCommands, "slash_commands"),
        (IsolationFailure::PermissionMode, "permission_mode"),
        (IsolationFailure::ApiKeySource, "api_key_source"),
        (IsolationFailure::CliVersion, "cli_version"),
        (IsolationFailure::LoginRequired, "login_required"),
        (IsolationFailure::NotInstalled, "not_installed"),
    ];
    for (cause, expected) in cases {
        assert_eq!(
            briefing_failure_code(BriefingDiagnosis::IsolationRejected(cause)),
            format!("briefing_failed:isolation_rejected:{expected}")
        );
    }
}

#[test]
fn diagnosed_briefing_failure_is_recorded_with_its_code() {
    runtime().block_on(async {
        let port = Arc::new(DiagnosedBriefing(BriefingDiagnosis::IsolationRejected(
            IsolationFailure::LoginRequired,
        )));
        let outcome = BriefingJob::pre_us_market(port)
            .run(kst(2026, 12, 11, 22, 50))
            .await;
        assert_eq!(
            outcome,
            Err(JobError::ExecutionFailed(String::from(
                "briefing_failed:isolation_rejected:login_required"
            )))
        );
    });
}
