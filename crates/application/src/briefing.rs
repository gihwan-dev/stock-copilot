use crate::{
    AiEvent, AiEventStream, AiRunId, InformationError, IsolationCheck, IsolationFailure,
    ProcessEnd, RunPurpose, StreamFailureKind, SystemPortError, TurnFailure, WriteCompleted,
};
use domain::{
    BriefingId, BriefingKind, InformationSource, NormalizedUrl, Timestamp, UntrustedText,
};
use std::future::Future;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BriefingSource {
    pub title: UntrustedText,
    pub url: Option<NormalizedUrl>,
    pub origin: InformationSource,
    pub observed_at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BriefingFailure {
    ProviderUnavailable,
    IsolationRejected,
    RateLimited,
    EmptyResult,
    PromptRejected,
    FormatRejected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderFailure {
    Start(InformationError),
    Streaming(InformationError, Option<StreamFailureKind>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BriefingDiagnosis {
    ProviderUnavailable(ProviderFailure),
    IsolationRejected(IsolationFailure),
    RateLimited,
    EmptyResult,
    PromptRejected,
    FormatRejected,
}

impl BriefingDiagnosis {
    #[must_use]
    pub const fn failure(self) -> BriefingFailure {
        match self {
            Self::ProviderUnavailable(_) => BriefingFailure::ProviderUnavailable,
            Self::IsolationRejected(_) => BriefingFailure::IsolationRejected,
            Self::RateLimited => BriefingFailure::RateLimited,
            Self::EmptyResult => BriefingFailure::EmptyResult,
            Self::PromptRejected => BriefingFailure::PromptRejected,
            Self::FormatRejected => BriefingFailure::FormatRejected,
        }
    }

    #[must_use]
    pub const fn retry(self) -> BriefingRetry {
        match self {
            Self::ProviderUnavailable(ProviderFailure::Streaming(_, Some(kind))) => {
                stream_retry(kind)
            }
            Self::ProviderUnavailable(
                ProviderFailure::Start(_) | ProviderFailure::Streaming(_, None),
            )
            | Self::IsolationRejected(_)
            | Self::RateLimited
            | Self::EmptyResult
            | Self::PromptRejected
            | Self::FormatRejected => BriefingRetry::Permanent,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BriefingRetry {
    Transient,
    Permanent,
}

const fn stream_retry(kind: StreamFailureKind) -> BriefingRetry {
    match kind {
        StreamFailureKind::TurnFailed(TurnFailure::Overloaded | TurnFailure::ServerError)
        | StreamFailureKind::ProcessEnded(
            ProcessEnd::Signal(_) | ProcessEnd::KilledAfterGrace | ProcessEnd::StatusUnknown,
        )
        | StreamFailureKind::IdleTimeout
        | StreamFailureKind::Disconnected => BriefingRetry::Transient,
        StreamFailureKind::TurnFailed(
            TurnFailure::Authentication
            | TurnFailure::Billing
            | TurnFailure::UsageLimit
            | TurnFailure::InvalidRequest
            | TurnFailure::MaxTurns
            | TurnFailure::ExecutionError
            | TurnFailure::Other,
        )
        | StreamFailureKind::ProcessEnded(ProcessEnd::Code(_))
        | StreamFailureKind::LineTooLong
        | StreamFailureKind::MalformedJson
        | StreamFailureKind::EmptyLine
        | StreamFailureKind::UnexpectedShape
        | StreamFailureKind::FieldTooLong
        | StreamFailureKind::InvalidValue
        | StreamFailureKind::OutOfOrder
        | StreamFailureKind::IsolationRegressed
        | StreamFailureKind::PreflightMismatch
        | StreamFailureKind::MissingReply => BriefingRetry::Permanent,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BriefingOutcome {
    Completed {
        body: UntrustedText,
        sources: Vec<BriefingSource>,
    },
    Failed(BriefingFailure),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BriefingRecord {
    pub id: BriefingId,
    pub finished_at: Timestamp,
    pub outcome: BriefingOutcome,
}

pub trait BriefingRepository: Send + Sync {
    fn save(
        &self,
        record: &BriefingRecord,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send;
    fn find(
        &self,
        id: &BriefingId,
    ) -> impl Future<Output = Result<Option<BriefingRecord>, SystemPortError>> + Send;
    fn recent(&self) -> impl Future<Output = Result<Vec<BriefingRecord>, SystemPortError>> + Send;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BriefingRunError {
    Time,
    Context(SystemPortError),
    Storage(SystemPortError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CollectionStep {
    Collect,
    AnalysisOnly,
}

pub(crate) const fn collection_step(kind: BriefingKind) -> CollectionStep {
    match kind {
        BriefingKind::Morning | BriefingKind::PreUsMarket => CollectionStep::Collect,
        BriefingKind::ClosingReview => CollectionStep::AnalysisOnly,
    }
}

pub(crate) const fn purpose(kind: BriefingKind) -> RunPurpose {
    match kind {
        BriefingKind::Morning => RunPurpose::MorningBriefing,
        BriefingKind::ClosingReview => RunPurpose::ClosingReview,
        BriefingKind::PreUsMarket => RunPurpose::UsMarketCheck,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RunPhase {
    Collect,
    Analysis,
    Retry,
}

pub(crate) fn run_id(kind: BriefingKind, now: Timestamp, run_phase: RunPhase) -> Option<AiRunId> {
    let seconds = *now.utc_seconds().as_i64();
    let phase = match run_phase {
        RunPhase::Collect => "collect",
        RunPhase::Analysis => "analysis",
        RunPhase::Retry => "retry",
    };
    let code = match kind {
        BriefingKind::Morning => "morning",
        BriefingKind::ClosingReview => "closing",
        BriefingKind::PreUsMarket => "pre-us",
    };
    AiRunId::try_new(&format!("briefing-{code}-{phase}-{seconds}")).ok()
}

#[derive(Debug)]
pub(crate) enum Drained {
    Text(UntrustedText),
    Failed(BriefingDiagnosis),
}

pub(crate) async fn drain<S: AiEventStream>(stream: &mut S) -> Drained {
    let mut text = String::new();
    loop {
        match stream.next().await {
            Ok(Some(event)) => match event {
                AiEvent::TextDelta(delta) => text.push_str(delta.as_untrusted_str()),
                AiEvent::IsolationChecked(IsolationCheck::Rejected(cause)) => {
                    return Drained::Failed(BriefingDiagnosis::IsolationRejected(cause));
                }
                AiEvent::RateLimited { .. } => {
                    return Drained::Failed(BriefingDiagnosis::RateLimited);
                }
                AiEvent::IsolationChecked(IsolationCheck::Passed)
                | AiEvent::ToolCall { .. }
                | AiEvent::WebSearch { .. }
                | AiEvent::TokenUsage(_)
                | AiEvent::Quota(_)
                | AiEvent::ModelRerouted(_)
                | AiEvent::ActualModel(_)
                | AiEvent::McpUnavailable
                | AiEvent::Unknown(_) => {}
            },
            Ok(None) => {
                let mut end = text.len().min(65_536);
                while !text.is_char_boundary(end) {
                    end = end.saturating_sub(1);
                }
                let body = text
                    .get(..end)
                    .and_then(|slice| UntrustedText::try_new(slice).ok())
                    .unwrap_or_else(UntrustedText::empty);
                return Drained::Text(body);
            }
            Err(error) => {
                return Drained::Failed(BriefingDiagnosis::ProviderUnavailable(
                    ProviderFailure::Streaming(
                        error,
                        stream.stream_failure().map(|failure| failure.kind()),
                    ),
                ));
            }
        }
    }
}
