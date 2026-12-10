use application::{
    BriefingDiagnosis, InformationError, IsolationFailure, ProviderFailure, ResponseMismatch,
    StreamFailureKind,
};

pub(crate) fn briefing_failure_code(diagnosis: BriefingDiagnosis) -> String {
    match diagnosis {
        BriefingDiagnosis::ProviderUnavailable(provider) => {
            format!(
                "briefing_failed:provider_unavailable:{}",
                provider_code(provider)
            )
        }
        BriefingDiagnosis::IsolationRejected(cause) => {
            format!(
                "briefing_failed:isolation_rejected:{}",
                isolation_code(cause)
            )
        }
        BriefingDiagnosis::RateLimited => String::from("briefing_failed:rate_limited"),
        BriefingDiagnosis::EmptyResult => String::from("briefing_failed:empty_result"),
        BriefingDiagnosis::PromptRejected => String::from("briefing_failed:prompt_rejected"),
        BriefingDiagnosis::FormatRejected => String::from("briefing_failed:format_rejected"),
    }
}

fn provider_code(provider: ProviderFailure) -> String {
    match provider {
        ProviderFailure::Start(error) => format!("start_{}", error_code(error)),
        ProviderFailure::Stream(error, None) => format!("stream_{}", error_code(error)),
        ProviderFailure::Stream(error, Some(kind)) => {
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
