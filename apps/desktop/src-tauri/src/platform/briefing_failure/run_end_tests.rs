use super::briefing_failure_event;
use crate::diagnostics_log::format_line;
use application::{
    BriefingDiagnosis, InformationError, ProcessEnd, ProcessExitCode, ProcessSignalNumber,
    ProviderFailure, ResetTime, StreamFailureKind, TurnFailure,
};
use domain::{BriefingKind, Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};

const UNAVAILABLE: InformationError = InformationError::Unavailable(ResetTime::NotProvided);

fn reason(kind: StreamFailureKind) -> String {
    let at = Timestamp::from_parts(
        UnixSeconds::new(1_796_000_000),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각");
    let written = format_line(
        at,
        &briefing_failure_event(
            BriefingKind::Morning,
            Some(BriefingDiagnosis::ProviderUnavailable(
                ProviderFailure::Streaming(UNAVAILABLE, Some(kind)),
            )),
        ),
    );
    let (_stamp, rest) = written.split_once(' ').expect("시각 뒤 내용");
    rest.strip_prefix(
        "job id=briefing-failure result=failed reason=morning_briefing:provider_unavailable:",
    )
    .unwrap_or_else(|| panic!("진단 줄 형식: {rest}"))
    .to_owned()
}

#[test]
fn each_failed_turn_kind_has_its_own_short_code() {
    let cases = [
        (TurnFailure::Authentication, "authentication"),
        (TurnFailure::Billing, "billing"),
        (TurnFailure::UsageLimit, "usage_limit"),
        (TurnFailure::Overloaded, "overloaded"),
        (TurnFailure::InvalidRequest, "invalid_request"),
        (TurnFailure::ServerError, "server_error"),
        (TurnFailure::MaxTurns, "max_turns"),
        (TurnFailure::ExecutionError, "execution_error"),
        (TurnFailure::Other, "other"),
    ];
    for (turn, code) in cases {
        assert_eq!(
            reason(StreamFailureKind::TurnFailed(turn)),
            format!("stream_unavailable:turn_{code}")
        );
    }
}

#[test]
fn process_ends_timeouts_and_disconnects_have_their_own_short_code() {
    let cases = [
        (
            StreamFailureKind::ProcessEnded(ProcessEnd::Code(ProcessExitCode::new(1_i32))),
            "exit_code_1",
        ),
        (
            StreamFailureKind::ProcessEnded(ProcessEnd::Signal(ProcessSignalNumber::new(9_i32))),
            "exit_signal_9",
        ),
        (
            StreamFailureKind::ProcessEnded(ProcessEnd::KilledAfterGrace),
            "exit_killed_after_grace",
        ),
        (
            StreamFailureKind::ProcessEnded(ProcessEnd::StatusUnknown),
            "exit_status_unknown",
        ),
        (StreamFailureKind::IdleTimeout, "idle_timeout"),
        (StreamFailureKind::Disconnected, "disconnected"),
    ];
    for (kind, code) in cases {
        assert_eq!(reason(kind), format!("stream_unavailable:{code}"));
    }
}
