use crate::ai_runtime::cli_versions::GateBlock;
use application::{
    BriefingDiagnosis, DiagnosticEvent, DiagnosticText, DiagnosticsSink, InformationError,
    IsolationFailure, JobDiagnosis, JobRunNote, ProviderFailure, ResponseMismatch,
    StreamFailureKind,
};
use domain::BriefingKind;
use std::sync::Arc;
use tauri::{AppHandle, Manager, Runtime};

pub const BRIEFING_FAILURE_JOB: &str = "briefing-failure";

#[must_use]
pub fn briefing_failure_event(
    kind: BriefingKind,
    diagnosis: Option<BriefingDiagnosis>,
) -> DiagnosticEvent {
    DiagnosticEvent::Job(JobDiagnosis {
        job: DiagnosticText::new(BRIEFING_FAILURE_JOB),
        note: JobRunNote::Failed(DiagnosticText::new(&format!(
            "{}:{}",
            kind_code(kind),
            diagnosis.map_or_else(|| String::from("unknown"), diagnosis_code)
        ))),
    })
}

#[must_use]
pub fn briefing_failure_event_after_gate(
    kind: BriefingKind,
    diagnosis: Option<BriefingDiagnosis>,
    gate_block: Option<GateBlock>,
) -> DiagnosticEvent {
    match (diagnosis, gate_block) {
        (Some(BriefingDiagnosis::ProviderUnavailable(ProviderFailure::Start(_))), Some(block)) => {
            DiagnosticEvent::Job(JobDiagnosis {
                job: DiagnosticText::new(BRIEFING_FAILURE_JOB),
                note: JobRunNote::Failed(DiagnosticText::new(&format!(
                    "{}:isolation_rejected:{}",
                    kind_code(kind),
                    gate_block_code(block)
                ))),
            })
        }
        (kept, _) => briefing_failure_event(kind, kept),
    }
}

pub fn record_briefing_failure_after_gate_for<R: Runtime>(
    app: &AppHandle<R>,
    kind: BriefingKind,
    diagnosis: Option<BriefingDiagnosis>,
    gate_block: Option<GateBlock>,
) {
    let global = crate::diagnostics_log::GlobalDiagnostics;
    let managed = app.try_state::<BriefingFailureSink>();
    let sink: &dyn DiagnosticsSink = managed
        .as_ref()
        .map_or(&global, |state| state.inner().0.as_ref());
    sink.record(&briefing_failure_event_after_gate(
        kind, diagnosis, gate_block,
    ));
}

const fn gate_block_code(block: GateBlock) -> &'static str {
    match block {
        GateBlock::Rejected(cause) => isolation_code(cause),
        GateBlock::ProbeFailed => "probe_failed",
        GateBlock::VersionUnknown => "version_unknown",
        GateBlock::Storage => "version_storage",
    }
}

pub fn record_briefing_failure(
    sink: &dyn DiagnosticsSink,
    kind: BriefingKind,
    diagnosis: Option<BriefingDiagnosis>,
) {
    sink.record(&briefing_failure_event(kind, diagnosis));
}

#[derive(Clone)]
pub struct BriefingFailureSink(Arc<dyn DiagnosticsSink>);

impl BriefingFailureSink {
    #[must_use]
    pub fn new(sink: Arc<dyn DiagnosticsSink>) -> Self {
        Self(sink)
    }
}

impl std::fmt::Debug for BriefingFailureSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BriefingFailureSink")
    }
}

pub fn record_briefing_failure_for<R: Runtime>(
    app: &AppHandle<R>,
    kind: BriefingKind,
    diagnosis: Option<BriefingDiagnosis>,
) {
    record_briefing_failure_after_gate_for(app, kind, diagnosis, None);
}

const fn kind_code(kind: BriefingKind) -> &'static str {
    match kind {
        BriefingKind::Morning => "morning_briefing",
        BriefingKind::ClosingReview => "closing_review",
        BriefingKind::PreUsMarket => "pre_us_market_check",
    }
}

fn diagnosis_code(diagnosis: BriefingDiagnosis) -> String {
    match diagnosis {
        BriefingDiagnosis::ProviderUnavailable(provider) => {
            format!("provider_unavailable:{}", provider_code(provider))
        }
        BriefingDiagnosis::IsolationRejected(cause) => {
            format!("isolation_rejected:{}", isolation_code(cause))
        }
        BriefingDiagnosis::RateLimited => String::from("rate_limited"),
        BriefingDiagnosis::EmptyResult => String::from("empty_result"),
        BriefingDiagnosis::PromptRejected => String::from("prompt_rejected"),
        BriefingDiagnosis::FormatRejected => String::from("format_rejected"),
    }
}

fn provider_code(provider: ProviderFailure) -> String {
    match provider {
        ProviderFailure::Start(error) => format!("start_{}", error_code(error)),
        ProviderFailure::Streaming(error, None) => format!("stream_{}", error_code(error)),
        ProviderFailure::Streaming(error, Some(kind)) => {
            format!("stream_{}:{}", error_code(error), stream_code(kind))
        }
    }
}

const fn error_code(error: InformationError) -> &'static str {
    match error {
        InformationError::Unavailable(_) => "unavailable",
        InformationError::InvalidResponse(ResponseMismatch::Schema) => "invalid_schema",
        InformationError::InvalidResponse(ResponseMismatch::Validation) => "invalid_validation",
        InformationError::InvalidCredential(_) => "invalid_credential",
    }
}

const fn stream_code(kind: StreamFailureKind) -> &'static str {
    match kind {
        StreamFailureKind::LineTooLong => "line_too_long",
        StreamFailureKind::MalformedJson => "malformed_json",
        StreamFailureKind::EmptyLine => "empty_line",
        StreamFailureKind::UnexpectedShape => "unexpected_shape",
        StreamFailureKind::FieldTooLong => "field_too_long",
        StreamFailureKind::InvalidValue => "invalid_value",
        StreamFailureKind::OutOfOrder => "out_of_order",
        StreamFailureKind::IsolationRegressed => "isolation_regressed",
        StreamFailureKind::PreflightMismatch => "preflight_mismatch",
        StreamFailureKind::MissingReply => "missing_reply",
    }
}

const fn isolation_code(cause: IsolationFailure) -> &'static str {
    match cause {
        IsolationFailure::Tools => "tools",
        IsolationFailure::McpServers => "mcp_servers",
        IsolationFailure::Plugins => "plugins",
        IsolationFailure::Skills => "skills",
        IsolationFailure::SlashCommands => "slash_commands",
        IsolationFailure::PermissionMode => "permission_mode",
        IsolationFailure::ApiKeySource => "api_key_source",
        IsolationFailure::CliVersion => "cli_version",
        IsolationFailure::LoginRequired => "login_required",
        IsolationFailure::NotInstalled => "not_installed",
    }
}

#[cfg(test)]
mod tests;
