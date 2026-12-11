use super::{briefing_failure_event, record_briefing_failure};
use crate::diagnostics_log::format_line;
use application::{
    BriefingDiagnosis, CredentialSource, DiagnosticEvent, DiagnosticsSink, InformationError,
    IsolationFailure, ProviderFailure, ResetTime, ResponseMismatch, StreamFailureKind,
};
use domain::{BriefingKind, Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
use std::sync::RwLock;

const UNAVAILABLE: InformationError = InformationError::Unavailable(ResetTime::NotProvided);

fn line(kind: BriefingKind, diagnosis: Option<BriefingDiagnosis>) -> String {
    let at = Timestamp::from_parts(
        UnixSeconds::new(1_796_000_000),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각");
    format_line(at, &briefing_failure_event(kind, diagnosis))
}

fn reason(kind: BriefingKind, diagnosis: Option<BriefingDiagnosis>) -> String {
    let written = line(kind, diagnosis);
    let (_stamp, rest) = written.split_once(' ').expect("시각 뒤 내용");
    let prefix = "job id=briefing-failure result=failed reason=";
    rest.strip_prefix(prefix)
        .unwrap_or_else(|| panic!("진단 줄 형식: {rest}"))
        .to_owned()
}

#[test]
fn a_briefing_failure_is_written_as_its_own_job_line_with_kind_and_reason() {
    let written = line(
        BriefingKind::ClosingReview,
        Some(BriefingDiagnosis::FormatRejected),
    );
    assert_eq!(
        written.split_once(' ').map(|(_stamp, rest)| rest),
        Some("job id=briefing-failure result=failed reason=closing_review:format_rejected")
    );
}

#[test]
fn every_briefing_kind_and_failure_reason_has_a_fixed_code() {
    let kinds = [
        (BriefingKind::Morning, "morning_briefing"),
        (BriefingKind::ClosingReview, "closing_review"),
        (BriefingKind::PreUsMarket, "pre_us_market_check"),
    ];
    let reasons = [
        (BriefingDiagnosis::RateLimited, "rate_limited"),
        (BriefingDiagnosis::EmptyResult, "empty_result"),
        (BriefingDiagnosis::PromptRejected, "prompt_rejected"),
        (BriefingDiagnosis::FormatRejected, "format_rejected"),
        (
            BriefingDiagnosis::ProviderUnavailable(ProviderFailure::Start(UNAVAILABLE)),
            "provider_unavailable:start_unavailable",
        ),
        (
            BriefingDiagnosis::IsolationRejected(IsolationFailure::Tools),
            "isolation_rejected:tools",
        ),
    ];
    for (kind, kind_code) in kinds {
        for (diagnosis, code) in reasons {
            assert_eq!(reason(kind, Some(diagnosis)), format!("{kind_code}:{code}"));
        }
    }
}

#[test]
fn a_failure_without_a_diagnosis_is_written_as_unknown() {
    assert_eq!(
        reason(BriefingKind::Morning, None),
        "morning_briefing:unknown"
    );
}

#[test]
fn provider_failures_name_the_call_stage_error_kind_and_stream_failure() {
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
            ProviderFailure::Streaming(UNAVAILABLE, None),
            "stream_unavailable",
        ),
        (
            ProviderFailure::Streaming(UNAVAILABLE, Some(StreamFailureKind::MissingReply)),
            "stream_unavailable:missing_reply",
        ),
        (
            ProviderFailure::Streaming(
                InformationError::InvalidResponse(ResponseMismatch::Validation),
                Some(StreamFailureKind::PreflightMismatch),
            ),
            "stream_invalid_validation:preflight_mismatch",
        ),
    ];
    for (provider, expected) in cases {
        assert_eq!(
            reason(
                BriefingKind::PreUsMarket,
                Some(BriefingDiagnosis::ProviderUnavailable(provider))
            ),
            format!("pre_us_market_check:provider_unavailable:{expected}")
        );
    }
}

#[test]
fn stream_failure_kinds_have_distinct_codes() {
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
            reason(
                BriefingKind::Morning,
                Some(BriefingDiagnosis::ProviderUnavailable(
                    ProviderFailure::Streaming(UNAVAILABLE, Some(kind))
                ))
            ),
            format!("morning_briefing:provider_unavailable:stream_unavailable:{expected}")
        );
    }
}

#[test]
fn isolation_failure_causes_have_distinct_codes() {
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
            reason(
                BriefingKind::ClosingReview,
                Some(BriefingDiagnosis::IsolationRejected(cause))
            ),
            format!("closing_review:isolation_rejected:{expected}")
        );
    }
}

#[derive(Default)]
struct Kept(RwLock<Vec<DiagnosticEvent>>);

impl DiagnosticsSink for Kept {
    fn record(&self, event: &DiagnosticEvent) {
        self.0.write().expect("잠금").push(event.clone());
    }
}

#[test]
fn recording_a_briefing_failure_writes_one_failure_line_to_the_sink() {
    let sink = Kept::default();
    record_briefing_failure(
        &sink,
        BriefingKind::PreUsMarket,
        Some(BriefingDiagnosis::RateLimited),
    );
    assert_eq!(
        *sink.0.read().expect("잠금"),
        vec![briefing_failure_event(
            BriefingKind::PreUsMarket,
            Some(BriefingDiagnosis::RateLimited)
        )]
    );
}

#[test]
fn a_gate_blocked_start_is_written_as_the_isolation_cause() {
    let refined = super::with_start_block(
        Some(BriefingDiagnosis::ProviderUnavailable(
            ProviderFailure::Start(UNAVAILABLE),
        )),
        Some(IsolationFailure::Tools),
    );
    assert_eq!(
        refined,
        Some(BriefingDiagnosis::IsolationRejected(
            IsolationFailure::Tools
        ))
    );
    assert_eq!(
        reason(BriefingKind::Morning, refined),
        "morning_briefing:isolation_rejected:tools"
    );
}

#[test]
fn without_a_gate_block_or_for_other_reasons_the_diagnosis_is_kept() {
    let start = Some(BriefingDiagnosis::ProviderUnavailable(
        ProviderFailure::Start(UNAVAILABLE),
    ));
    assert_eq!(super::with_start_block(start, None), start);
    let streaming = Some(BriefingDiagnosis::ProviderUnavailable(
        ProviderFailure::Streaming(UNAVAILABLE, None),
    ));
    let kept = [
        streaming,
        Some(BriefingDiagnosis::FormatRejected),
        Some(BriefingDiagnosis::IsolationRejected(
            IsolationFailure::Plugins,
        )),
        Some(BriefingDiagnosis::RateLimited),
        None,
    ];
    for diagnosis in kept {
        assert_eq!(
            super::with_start_block(diagnosis, Some(IsolationFailure::Tools)),
            diagnosis
        );
    }
    assert_eq!(
        reason(
            BriefingKind::PreUsMarket,
            super::with_start_block(start, None)
        ),
        "pre_us_market_check:provider_unavailable:start_unavailable"
    );
}
