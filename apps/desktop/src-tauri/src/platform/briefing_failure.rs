use crate::ai_runtime::cli_versions::GateBlock;
use application::{
    BriefingDiagnosis, DiagnosticEvent, DiagnosticText, DiagnosticsSink, InformationError,
    IsolationFailure, JobDiagnosis, JobRunNote, ProcessEnd, ProviderFailure, ResponseMismatch,
    StreamFailureKind, TurnFailure,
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
    failed_job_event(&failure_reason(kind, diagnosis))
}

fn failure_reason(kind: BriefingKind, diagnosis: Option<BriefingDiagnosis>) -> String {
    format!(
        "{}:{}",
        kind_code(kind),
        diagnosis.map_or_else(|| String::from("unknown"), diagnosis_code)
    )
}

fn failed_job_event(reason: &str) -> DiagnosticEvent {
    DiagnosticEvent::Job(JobDiagnosis {
        job: DiagnosticText::new(BRIEFING_FAILURE_JOB),
        note: JobRunNote::Failed(DiagnosticText::new(reason)),
    })
}

fn failure_reason_after_gate(
    kind: BriefingKind,
    diagnosis: Option<BriefingDiagnosis>,
    gate_block: Option<GateBlock>,
) -> String {
    match (diagnosis, gate_block) {
        (Some(BriefingDiagnosis::ProviderUnavailable(ProviderFailure::Start(_))), Some(block)) => {
            format!(
                "{}:isolation_rejected:{}",
                kind_code(kind),
                gate_block_code(block)
            )
        }
        (kept, _) => failure_reason(kind, kept),
    }
}

#[must_use]
pub fn briefing_failure_event_after_gate(
    kind: BriefingKind,
    diagnosis: Option<BriefingDiagnosis>,
    gate_block: Option<GateBlock>,
) -> DiagnosticEvent {
    failed_job_event(&failure_reason_after_gate(kind, diagnosis, gate_block))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailedAttempt {
    Only,
    BeforeRetry,
    Retry,
}

#[must_use]
pub fn briefing_failure_event_on_attempt(
    kind: BriefingKind,
    diagnosis: Option<BriefingDiagnosis>,
    gate_block: Option<GateBlock>,
    attempt: FailedAttempt,
) -> DiagnosticEvent {
    let reason = failure_reason_after_gate(kind, diagnosis, gate_block);
    match attempt {
        FailedAttempt::Only => failed_job_event(&reason),
        FailedAttempt::BeforeRetry => failed_job_event(&format!("{reason} attempt=1")),
        FailedAttempt::Retry => failed_job_event(&format!("{reason} attempt=2")),
    }
}

pub fn record_briefing_failure_after_gate_for<R: Runtime>(
    app: &AppHandle<R>,
    kind: BriefingKind,
    diagnosis: Option<BriefingDiagnosis>,
    gate_block: Option<GateBlock>,
    attempt: FailedAttempt,
) {
    let global = crate::diagnostics_log::GlobalDiagnostics;
    let managed = app.try_state::<BriefingFailureSink>();
    let sink: &dyn DiagnosticsSink = managed
        .as_ref()
        .map_or(&global, |state| state.inner().0.as_ref());
    sink.record(&briefing_failure_event_on_attempt(
        kind, diagnosis, gate_block, attempt,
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

#[must_use]
pub fn provider_code(provider: ProviderFailure) -> String {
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

#[must_use]
pub fn stream_code(kind: StreamFailureKind) -> String {
    let fixed = match kind {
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
        StreamFailureKind::IdleTimeout => "idle_timeout",
        StreamFailureKind::Disconnected => "disconnected",
        StreamFailureKind::TurnFailed(turn) => return format!("turn_{}", turn_code(turn)),
        StreamFailureKind::ProcessEnded(end) => return process_end_code(end),
    };
    String::from(fixed)
}

const fn turn_code(turn: TurnFailure) -> &'static str {
    match turn {
        TurnFailure::Authentication => "authentication",
        TurnFailure::Billing => "billing",
        TurnFailure::UsageLimit => "usage_limit",
        TurnFailure::Overloaded => "overloaded",
        TurnFailure::InvalidRequest => "invalid_request",
        TurnFailure::ServerError => "server_error",
        TurnFailure::MaxTurns => "max_turns",
        TurnFailure::ExecutionError => "execution_error",
        TurnFailure::Other => "other",
    }
}

fn process_end_code(end: ProcessEnd) -> String {
    match end {
        ProcessEnd::Code(code) => format!("exit_code_{}", code.as_i32()),
        ProcessEnd::Signal(signal) => format!("exit_signal_{}", signal.as_i32()),
        ProcessEnd::KilledAfterGrace => String::from("exit_killed_after_grace"),
        ProcessEnd::StatusUnknown => String::from("exit_status_unknown"),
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
mod run_end_tests;
#[cfg(test)]
mod tests;
