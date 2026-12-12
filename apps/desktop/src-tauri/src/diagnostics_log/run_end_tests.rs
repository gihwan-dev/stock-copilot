use super::format_line;
use application::{
    ChatFailureDiagnosis, ChatFailureReason, DiagnosticEvent, ProcessEnd, ProcessSignalNumber,
    StreamFailure, StreamFailureKind, TurnFailure,
};
use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};

fn chat_line(kind: StreamFailureKind) -> String {
    let at = Timestamp::from_parts(
        UnixSeconds::new(1_800_000_000),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("time");
    format_line(
        at,
        &DiagnosticEvent::ChatTurnFailed(ChatFailureDiagnosis {
            reason: ChatFailureReason::ProviderUnavailable,
            stream: Some(StreamFailure::new(kind)),
            last_tool: None,
        }),
    )
}

#[test]
fn chat_turn_lines_name_the_run_end_cause_in_hyphen_form() {
    let cases = [
        (
            StreamFailureKind::TurnFailed(TurnFailure::UsageLimit),
            "turn-usage-limit",
        ),
        (
            StreamFailureKind::ProcessEnded(ProcessEnd::Signal(ProcessSignalNumber::new(15_i32))),
            "exit-signal-15",
        ),
        (StreamFailureKind::IdleTimeout, "idle-timeout"),
        (StreamFailureKind::Disconnected, "disconnected"),
    ];
    for (kind, code) in cases {
        assert_eq!(
            chat_line(kind),
            format!(
                "2027-01-15T17:00:00+09:00 chat-turn result=failed reason=ProviderUnavailable stream={code}"
            )
        );
    }
}
