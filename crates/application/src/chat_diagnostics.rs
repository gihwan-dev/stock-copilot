use std::fmt;

use domain::UntrustedText;

use crate::{
    ChatFailureDiagnosis, ChatTurnStatus, DiagnosticEvent, DiagnosticText, DiagnosticsSink,
    StreamFailure,
};

struct SilentDiagnostics;

impl DiagnosticsSink for SilentDiagnostics {
    fn record(&self, _event: &DiagnosticEvent) {}
}

static SILENT_DIAGNOSTICS: SilentDiagnostics = SilentDiagnostics;

#[derive(Debug, Clone)]
pub(crate) struct TurnTrace {
    pub(crate) stream: Option<StreamFailure>,
    pub(crate) last_tool: Option<UntrustedText>,
}

impl TurnTrace {
    pub(crate) const fn empty() -> Self {
        Self {
            stream: None,
            last_tool: None,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ChatDiagnostics<'a>(&'a dyn DiagnosticsSink);

impl fmt::Debug for ChatDiagnostics<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ChatDiagnostics")
    }
}

impl<'a> ChatDiagnostics<'a> {
    pub(crate) const fn silent() -> Self {
        Self(&SILENT_DIAGNOSTICS)
    }

    pub(crate) const fn to(sink: &'a dyn DiagnosticsSink) -> Self {
        Self(sink)
    }

    pub(crate) fn record_turn(self, status: ChatTurnStatus, trace: &TurnTrace) {
        let ChatTurnStatus::Failed(reason) = status else {
            return;
        };
        self.0
            .record(&DiagnosticEvent::ChatTurnFailed(ChatFailureDiagnosis {
                reason,
                stream: trace.stream,
                last_tool: trace
                    .last_tool
                    .as_ref()
                    .map(|tool| DiagnosticText::new(tool.as_untrusted_str())),
            }));
    }
}
