use application::{
    AiRunId, ChatCard, ChatCardKind, ChatChunk, ChatExecutionMode, ChatFailureReason,
    ChatModelConfig, ChatNumberCheck, ChatQuote, ChatQuoteSource, ChatQuoteText, ChatQuotes,
    ChatScreenContext, ChatSessionId, ChatSessionRecord, ChatSource, ChatSourceKind, ChatTurnId,
    ChatTurnIdentity, ChatTurnStatus, ChatTurnSummary, ModelName, ModelSelection, ReasoningEffort,
    ResetTime, SendChatOutcome, SendChatRequest, StoredChatContent, StoredChatEntry, ToolStatus,
    UserMessageId,
};
use domain::{HorizonSelection, KnownMarket, Symbol, TimeSpan, UntrustedText};
use serde::{Deserialize, Serialize};
use specta::Type;

use super::error::{IpcError, IpcErrorKind};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub enum ChatModelSelectionDto {
    Default,
    Highest,
    Fast,
    Named { name: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub enum ChatReasoningEffortDto {
    Default,
    Low,
    Medium,
    High,
    XHigh,
    Max,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub enum ChatMarketDto {
    Kr,
    Us,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub enum ChatHorizonDto {
    FewDays,
    WeeksToMonths,
    HalfYearOrMore,
    Hours,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct ChatQuoteDto {
    pub source: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct ChatScreenContextDto {
    pub symbol: Option<String>,
    pub market: Option<ChatMarketDto>,
    pub horizon: Option<ChatHorizonDto>,
    #[serde(default)]
    pub quotes: Option<Vec<ChatQuoteDto>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct SendChatMessageRequest {
    pub session_id: String,
    pub turn_id: String,
    pub run_id: String,
    pub user_message_id: String,
    pub message: String,
    pub context: Option<ChatScreenContextDto>,
    pub model: ChatModelSelectionDto,
    pub effort: ChatReasoningEffortDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct GetChatHistoryRequest {
    pub session_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct ResubscribeChatTurnRequest {
    pub turn_id: String,
    pub after_sequence: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct CancelChatTurnRequest {
    pub turn_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum ChatNumberCheckDto {
    NoNumbers,
    Verified,
    Computed,
    Unverified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum ChatToolStatusDto {
    Running,
    Succeeded,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum ChatCardKindDto {
    Signal,
    Proposal,
    Holding,
    Quote,
    Briefing,
    Disclosure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum ChatSourceKindDto {
    Tool,
    Disclosure,
    News,
    Web,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ChatCardDto {
    pub kind: ChatCardKindDto,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ChatSourceDto {
    pub kind: ChatSourceKindDto,
    pub reference: String,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum ChatExecutionModeDto {
    FreshAnalysis,
    ResumedFromHistory,
    WarmPreverified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum ChatFailureReasonDto {
    IsolationRejected,
    IsolationNotVerified,
    McpUnavailable,
    ProviderUnavailable,
    InvalidResponse,
    InvalidCredential,
    ForbiddenToolAttempt,
    EmptyMessage,
    PromptTooLong,
    StorageError,
    QueueBusy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum ChatTurnStatusDto {
    InProgress,
    Completed,
    Cancelled,
    Interrupted,
    RateLimited,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub enum ChatChunkDto {
    TextDelta {
        text: String,
    },
    ToolCallStarted {
        server: String,
        tool: String,
    },
    ToolCallFinished {
        server: String,
        tool: String,
        status: ChatToolStatusDto,
    },
    Card {
        kind: ChatCardKindDto,
        id: String,
    },
    Sources {
        items: Vec<ChatSourceDto>,
    },
    NumberCheck {
        status: ChatNumberCheckDto,
    },
    Done {
        session_id: String,
        turn_id: String,
        run_id: String,
        mode: ChatExecutionModeDto,
        actual_model: Option<String>,
        first_token_latency_ms: Option<u32>,
        finished_at_unix_seconds: String,
    },
    Cancelled,
    Interrupted,
    RateLimited {
        resets_at_unix_seconds: Option<String>,
    },
    Failed {
        reason: ChatFailureReasonDto,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ChatChunkEvent {
    pub sequence: u32,
    pub turn_id: String,
    pub chunk: ChatChunkDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct SendChatMessageResponse {
    pub session_id: String,
    pub turn_id: String,
    pub run_id: String,
    pub status: ChatTurnStatusDto,
    pub mode: ChatExecutionModeDto,
    pub actual_model: Option<String>,
    pub first_token_latency_ms: Option<u32>,
    pub resets_at_unix_seconds: Option<String>,
    pub failure_reason: Option<ChatFailureReasonDto>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum ActiveTurnStateDto {
    Running,
    Finished,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ActiveChatTurnDto {
    pub turn_id: String,
    pub last_sequence: u32,
    pub state: ActiveTurnStateDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub enum StoredChatEntryRoleDto {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct StoredChatEntryDto {
    pub sequence: u32,
    pub at_unix_seconds: String,
    pub turn_id: String,
    pub role: StoredChatEntryRoleDto,
    pub text: String,
    pub status: Option<ChatTurnStatusDto>,
    pub cards: Vec<ChatCardDto>,
    pub sources: Vec<ChatSourceDto>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[specta(optional)]
    pub quotes: Vec<ChatQuoteDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub failure_reason: Option<ChatFailureReasonDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ChatSessionItemDto {
    pub session_id: String,
    pub title: Option<String>,
}

impl From<&application::ChatSessionSummary> for ChatSessionItemDto {
    fn from(summary: &application::ChatSessionSummary) -> Self {
        Self {
            session_id: summary.id().as_str().to_owned(),
            title: summary
                .title()
                .map(|title| title.as_untrusted_str().to_owned()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct GetChatHistoryResponse {
    pub session_id: String,
    pub entries: Vec<StoredChatEntryDto>,
    pub active_turn: Option<ActiveChatTurnDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ResubscribeChatTurnResponse {
    pub turn_id: String,
    pub replayed_count: u32,
    pub state: ActiveTurnStateDto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum CancelOutcomeDto {
    Signaled,
    NotRunning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CancelChatTurnResponse {
    pub turn_id: String,
    pub outcome: CancelOutcomeDto,
}

fn saturate_u32(value: u64) -> u32 {
    let Ok(narrow) = u32::try_from(value) else {
        return u32::MAX;
    };
    narrow
}

#[must_use]
pub fn time_span_to_ms(span: TimeSpan) -> u32 {
    let (seconds, nanos) = span.as_parts();
    let Some(subsec_ms) = nanos.as_u32().checked_div(1_000_000) else {
        return 0;
    };
    let total = seconds
        .as_u64()
        .saturating_mul(1_000)
        .saturating_add(u64::from(subsec_ms));
    saturate_u32(total)
}

#[must_use]
pub fn reset_time_to_string(resets_at: ResetTime) -> Option<String> {
    match resets_at {
        ResetTime::Known(timestamp) => Some(timestamp.utc_seconds().as_i64().to_string()),
        ResetTime::NotProvided => None,
    }
}

pub fn into_domain_request(request: SendChatMessageRequest) -> Result<SendChatRequest, IpcError> {
    let session = ChatSessionId::try_new(&request.session_id).map_err(|_error| IpcError {
        kind: IpcErrorKind::Bug,
    })?;
    let turn = ChatTurnId::try_new(&request.turn_id).map_err(|_error| IpcError {
        kind: IpcErrorKind::Bug,
    })?;
    let run = AiRunId::try_new(&request.run_id).map_err(|_error| IpcError {
        kind: IpcErrorKind::Bug,
    })?;
    let user_message_id =
        UserMessageId::try_new(&request.user_message_id).map_err(|_error| IpcError {
            kind: IpcErrorKind::Bug,
        })?;
    let message = UntrustedText::try_new(&request.message).map_err(|_error| IpcError {
        kind: IpcErrorKind::UserFixable,
    })?;
    let quotes = convert_quotes(request.context.as_ref())?;
    let context = convert_context(request.context)?;
    let model = convert_model(request.model)?;
    let effort = convert_effort(request.effort);
    Ok(SendChatRequest::new(
        ChatTurnIdentity { session, turn, run },
        user_message_id,
        message,
        context,
        ChatModelConfig { model, effort },
    )
    .with_quotes(quotes))
}

fn convert_quotes(context: Option<&ChatScreenContextDto>) -> Result<ChatQuotes, IpcError> {
    let Some(dto) = context else {
        return Ok(ChatQuotes::empty());
    };
    let mut quotes = Vec::new();
    for quote in dto.quotes.iter().flatten() {
        let source = ChatQuoteSource::try_new(&quote.source).map_err(|_error| IpcError {
            kind: IpcErrorKind::UserFixable,
        })?;
        let text = ChatQuoteText::try_new(&quote.text).map_err(|_error| IpcError {
            kind: IpcErrorKind::UserFixable,
        })?;
        quotes.push(ChatQuote::new(source, text));
    }
    ChatQuotes::try_new(quotes).map_err(|_error| IpcError {
        kind: IpcErrorKind::UserFixable,
    })
}

fn quotes_to_dto(quotes: &ChatQuotes) -> Vec<ChatQuoteDto> {
    quotes
        .items()
        .iter()
        .map(|quote| ChatQuoteDto {
            source: quote.source().as_untrusted_str().to_owned(),
            text: quote.text().as_untrusted_str().to_owned(),
        })
        .collect()
}

fn convert_context(
    context: Option<ChatScreenContextDto>,
) -> Result<Option<ChatScreenContext>, IpcError> {
    let Some(dto) = context else {
        return Ok(None);
    };
    let symbol = match dto.symbol {
        Some(raw) => Some(Symbol::try_new(&raw).map_err(|_error| IpcError {
            kind: IpcErrorKind::Bug,
        })?),
        None => None,
    };
    let market = dto.market.map(|value| match value {
        ChatMarketDto::Kr => KnownMarket::Kr,
        ChatMarketDto::Us => KnownMarket::Us,
    });
    let horizon = dto.horizon.map(|value| match value {
        ChatHorizonDto::FewDays => HorizonSelection::FewDays,
        ChatHorizonDto::WeeksToMonths => HorizonSelection::WeeksToMonths,
        ChatHorizonDto::HalfYearOrMore => HorizonSelection::HalfYearOrMore,
        ChatHorizonDto::Hours => HorizonSelection::Hours,
    });
    Ok(Some(ChatScreenContext::new(symbol, market, horizon)))
}

fn convert_model(selection: ChatModelSelectionDto) -> Result<ModelSelection, IpcError> {
    match selection {
        ChatModelSelectionDto::Default => Ok(ModelSelection::Default),
        ChatModelSelectionDto::Highest => Ok(ModelSelection::Highest),
        ChatModelSelectionDto::Fast => Ok(ModelSelection::Fast),
        ChatModelSelectionDto::Named { name } => ModelName::try_new(&name)
            .map(ModelSelection::Named)
            .map_err(|_error| IpcError {
                kind: IpcErrorKind::Bug,
            }),
    }
}

const fn convert_effort(effort: ChatReasoningEffortDto) -> ReasoningEffort {
    match effort {
        ChatReasoningEffortDto::Default => ReasoningEffort::Default,
        ChatReasoningEffortDto::Low => ReasoningEffort::Low,
        ChatReasoningEffortDto::Medium => ReasoningEffort::Medium,
        ChatReasoningEffortDto::High => ReasoningEffort::High,
        ChatReasoningEffortDto::XHigh => ReasoningEffort::XHigh,
        ChatReasoningEffortDto::Max => ReasoningEffort::Max,
    }
}

#[must_use]
pub fn number_check_dto(chunk: &ChatChunk) -> Option<ChatChunkDto> {
    let ChatChunk::Done(summary) = chunk else {
        return None;
    };
    summary
        .number_check()
        .map(|check| ChatChunkDto::NumberCheck {
            status: match check {
                ChatNumberCheck::NoNumbers => ChatNumberCheckDto::NoNumbers,
                ChatNumberCheck::Verified => ChatNumberCheckDto::Verified,
                ChatNumberCheck::Computed => ChatNumberCheckDto::Computed,
                ChatNumberCheck::Unverified => ChatNumberCheckDto::Unverified,
            },
        })
}

pub fn chunk_to_dto(chunk: &ChatChunk) -> ChatChunkDto {
    match chunk {
        ChatChunk::TextDelta(text) => ChatChunkDto::TextDelta {
            text: text.as_untrusted_str().to_owned(),
        },
        ChatChunk::ToolCallStarted { server, tool } => ChatChunkDto::ToolCallStarted {
            server: server.as_untrusted_str().to_owned(),
            tool: tool.as_untrusted_str().to_owned(),
        },
        ChatChunk::ToolCallFinished {
            server,
            tool,
            status,
        } => ChatChunkDto::ToolCallFinished {
            server: server.as_untrusted_str().to_owned(),
            tool: tool.as_untrusted_str().to_owned(),
            status: tool_status_to_dto(*status),
        },
        ChatChunk::Card(card) => ChatChunkDto::Card {
            kind: card_kind_to_dto(card.kind()),
            id: card.id().as_str().to_owned(),
        },
        ChatChunk::Sources(listed) => ChatChunkDto::Sources {
            items: listed.iter().map(source_to_dto).collect(),
        },
        ChatChunk::Done(summary) => done_chunk_to_dto(summary),
        ChatChunk::Cancelled => ChatChunkDto::Cancelled,
        ChatChunk::Interrupted => ChatChunkDto::Interrupted,
        ChatChunk::RateLimited { resets_at } => ChatChunkDto::RateLimited {
            resets_at_unix_seconds: reset_time_to_string(*resets_at),
        },
        ChatChunk::Failed(reason) => ChatChunkDto::Failed {
            reason: failure_reason_to_dto(*reason),
        },
    }
}

fn done_chunk_to_dto(summary: &ChatTurnSummary) -> ChatChunkDto {
    ChatChunkDto::Done {
        session_id: summary.session_id().as_str().to_owned(),
        turn_id: summary.turn_id().as_str().to_owned(),
        run_id: summary.run_id().as_str().to_owned(),
        mode: execution_mode_to_dto(summary.mode()),
        actual_model: summary
            .actual_model()
            .map(|model| model.as_str().to_owned()),
        first_token_latency_ms: summary.first_token_latency().map(time_span_to_ms),
        finished_at_unix_seconds: summary.completed_at().utc_seconds().as_i64().to_string(),
    }
}

pub fn outcome_to_response(outcome: &SendChatOutcome) -> SendChatMessageResponse {
    let (summary, status, resets_at, failure_reason) = match outcome {
        SendChatOutcome::Completed(summary) => (summary, ChatTurnStatusDto::Completed, None, None),
        SendChatOutcome::Cancelled(summary) => (summary, ChatTurnStatusDto::Cancelled, None, None),
        SendChatOutcome::Interrupted(summary) => {
            (summary, ChatTurnStatusDto::Interrupted, None, None)
        }
        SendChatOutcome::RateLimited { summary, resets_at } => (
            summary,
            ChatTurnStatusDto::RateLimited,
            reset_time_to_string(*resets_at),
            None,
        ),
        SendChatOutcome::Failed { summary, reason } => (
            summary,
            ChatTurnStatusDto::Failed,
            None,
            Some(failure_reason_to_dto(*reason)),
        ),
    };
    SendChatMessageResponse {
        session_id: summary.session_id().as_str().to_owned(),
        turn_id: summary.turn_id().as_str().to_owned(),
        run_id: summary.run_id().as_str().to_owned(),
        status,
        mode: execution_mode_to_dto(summary.mode()),
        actual_model: summary
            .actual_model()
            .map(|model| model.as_str().to_owned()),
        first_token_latency_ms: summary.first_token_latency().map(time_span_to_ms),
        resets_at_unix_seconds: resets_at,
        failure_reason,
    }
}

pub fn session_entries_to_dto(session: Option<&ChatSessionRecord>) -> Vec<StoredChatEntryDto> {
    let Some(record) = session else {
        return Vec::new();
    };
    record.entries().iter().map(stored_entry_to_dto).collect()
}

fn stored_entry_to_dto(entry: &StoredChatEntry) -> StoredChatEntryDto {
    let sequence = saturate_u32(*entry.sequence().as_u64());
    let at_unix_seconds = entry.at().utc_seconds().as_i64().to_string();
    let turn_id = entry.turn_id().as_str().to_owned();
    match entry.content() {
        StoredChatContent::User(message) => StoredChatEntryDto {
            sequence,
            at_unix_seconds,
            turn_id,
            role: StoredChatEntryRoleDto::User,
            text: message.text().as_untrusted_str().to_owned(),
            status: None,
            cards: Vec::new(),
            sources: Vec::new(),
            quotes: quotes_to_dto(entry.quotes()),
            failure_reason: None,
        },
        StoredChatContent::Assistant(reply) => StoredChatEntryDto {
            sequence,
            at_unix_seconds,
            turn_id,
            role: StoredChatEntryRoleDto::Assistant,
            text: reply.text().as_untrusted_str().to_owned(),
            status: Some(turn_status_to_dto(reply.status())),
            cards: reply.cards().iter().map(card_to_dto).collect(),
            sources: reply.sources().iter().map(source_to_dto).collect(),
            quotes: Vec::new(),
            failure_reason: stored_failure_reason(reply.status()),
        },
    }
}

const fn tool_status_to_dto(status: ToolStatus) -> ChatToolStatusDto {
    match status {
        ToolStatus::Running => ChatToolStatusDto::Running,
        ToolStatus::Succeeded => ChatToolStatusDto::Succeeded,
        ToolStatus::Failed => ChatToolStatusDto::Failed,
    }
}

const fn card_kind_to_dto(kind: ChatCardKind) -> ChatCardKindDto {
    match kind {
        ChatCardKind::Signal => ChatCardKindDto::Signal,
        ChatCardKind::Proposal => ChatCardKindDto::Proposal,
        ChatCardKind::Holding => ChatCardKindDto::Holding,
        ChatCardKind::Quote => ChatCardKindDto::Quote,
        ChatCardKind::Briefing => ChatCardKindDto::Briefing,
        ChatCardKind::Disclosure => ChatCardKindDto::Disclosure,
    }
}

fn card_to_dto(card: &ChatCard) -> ChatCardDto {
    ChatCardDto {
        kind: card_kind_to_dto(card.kind()),
        id: card.id().as_str().to_owned(),
    }
}

fn source_to_dto(source: &ChatSource) -> ChatSourceDto {
    let kind = match source.kind() {
        ChatSourceKind::Tool => ChatSourceKindDto::Tool,
        ChatSourceKind::Disclosure => ChatSourceKindDto::Disclosure,
        ChatSourceKind::News => ChatSourceKindDto::News,
        ChatSourceKind::Web => ChatSourceKindDto::Web,
    };
    ChatSourceDto {
        kind,
        reference: source.reference().as_untrusted_str().to_owned(),
        url: source.url().map(|url| url.as_str().to_owned()),
    }
}

const fn execution_mode_to_dto(mode: ChatExecutionMode) -> ChatExecutionModeDto {
    match mode {
        ChatExecutionMode::FreshAnalysis => ChatExecutionModeDto::FreshAnalysis,
        ChatExecutionMode::ResumedFromHistory => ChatExecutionModeDto::ResumedFromHistory,
        ChatExecutionMode::WarmPreverified => ChatExecutionModeDto::WarmPreverified,
    }
}

const fn stored_failure_reason(status: ChatTurnStatus) -> Option<ChatFailureReasonDto> {
    match status {
        ChatTurnStatus::Failed(reason) => Some(failure_reason_to_dto(reason)),
        ChatTurnStatus::InProgress
        | ChatTurnStatus::Completed
        | ChatTurnStatus::Cancelled
        | ChatTurnStatus::Interrupted
        | ChatTurnStatus::RateLimited(_) => None,
    }
}

const fn turn_status_to_dto(status: ChatTurnStatus) -> ChatTurnStatusDto {
    match status {
        ChatTurnStatus::InProgress => ChatTurnStatusDto::InProgress,
        ChatTurnStatus::Completed => ChatTurnStatusDto::Completed,
        ChatTurnStatus::Cancelled => ChatTurnStatusDto::Cancelled,
        ChatTurnStatus::Interrupted => ChatTurnStatusDto::Interrupted,
        ChatTurnStatus::RateLimited(_) => ChatTurnStatusDto::RateLimited,
        ChatTurnStatus::Failed(_) => ChatTurnStatusDto::Failed,
    }
}

#[must_use]
pub const fn failure_reason_to_dto(reason: ChatFailureReason) -> ChatFailureReasonDto {
    match reason {
        ChatFailureReason::IsolationRejected(_) => ChatFailureReasonDto::IsolationRejected,
        ChatFailureReason::IsolationNotVerified => ChatFailureReasonDto::IsolationNotVerified,
        ChatFailureReason::McpUnavailable => ChatFailureReasonDto::McpUnavailable,
        ChatFailureReason::ProviderUnavailable => ChatFailureReasonDto::ProviderUnavailable,
        ChatFailureReason::InvalidResponse(_) => ChatFailureReasonDto::InvalidResponse,
        ChatFailureReason::InvalidCredential(_) => ChatFailureReasonDto::InvalidCredential,
        ChatFailureReason::ForbiddenToolAttempt => ChatFailureReasonDto::ForbiddenToolAttempt,
        ChatFailureReason::EmptyMessage => ChatFailureReasonDto::EmptyMessage,
        ChatFailureReason::PromptTooLong => ChatFailureReasonDto::PromptTooLong,
        ChatFailureReason::StorageError(_) => ChatFailureReasonDto::StorageError,
        ChatFailureReason::QueueBusy => ChatFailureReasonDto::QueueBusy,
    }
}

#[cfg(test)]
mod quote_tests {
    use super::{
        ChatModelSelectionDto, ChatQuoteDto, ChatReasoningEffortDto, ChatScreenContextDto,
        SendChatMessageRequest, into_domain_request, session_entries_to_dto,
    };
    use crate::ipc::error::IpcErrorKind;
    use application::{
        ChatQuote, ChatQuoteSource, ChatQuoteText, ChatQuotes, ChatSequence, ChatSessionId,
        ChatSessionRecord, ChatSessionSummary, ChatTurnId, StoredChatContent, StoredChatEntry,
        StoredUserMessage, UserMessageId,
    };
    use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds, UntrustedText};

    fn quote(source: &str, text: &str) -> ChatQuoteDto {
        ChatQuoteDto {
            source: String::from(source),
            text: String::from(text),
        }
    }

    fn request(quotes: Vec<ChatQuoteDto>) -> SendChatMessageRequest {
        SendChatMessageRequest {
            session_id: String::from("s1"),
            turn_id: String::from("t1"),
            run_id: String::from("r1"),
            user_message_id: String::from("m1"),
            message: String::from("이 종목 어때?"),
            context: Some(ChatScreenContextDto {
                symbol: None,
                market: None,
                horizon: None,
                quotes: Some(quotes),
            }),
            model: ChatModelSelectionDto::Default,
            effort: ChatReasoningEffortDto::Medium,
        }
    }

    #[test]
    fn quotes_arrive_inside_the_screen_context_and_stay_apart_from_the_message() {
        let wire = r#"{"session_id":"s1","turn_id":"t1","run_id":"r1","user_message_id":"m1","message":"이 종목 어때?","context":{"symbol":null,"market":null,"horizon":null,"quotes":[{"source":"내 현황 › 보유 종목","text":"005930 삼성전자"}]},"model":"Default","effort":"Medium"}"#;
        let parsed = serde_json::from_str::<SendChatMessageRequest>(wire).expect("요청");
        let domain = into_domain_request(parsed).expect("변환");
        assert_eq!(domain.message().as_untrusted_str(), "이 종목 어때?");
        let items = domain.quotes().items();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].source().as_untrusted_str(), "내 현황 › 보유 종목");
        assert_eq!(items[0].text().as_untrusted_str(), "005930 삼성전자");
        let without = r#"{"session_id":"s1","turn_id":"t1","run_id":"r1","user_message_id":"m1","message":"안녕","context":{"symbol":null,"market":null,"horizon":null},"model":"Default","effort":"Medium"}"#;
        let plain = into_domain_request(
            serde_json::from_str::<SendChatMessageRequest>(without).expect("요청"),
        )
        .expect("변환");
        assert_eq!(plain.quotes().items().len(), 0);
        let extra = r#"{"session_id":"s1","turn_id":"t1","run_id":"r1","user_message_id":"m1","message":"안녕","context":{"symbol":null,"market":null,"horizon":null,"quotes":[{"source":"a","text":"b","order":true}]},"model":"Default","effort":"Medium"}"#;
        serde_json::from_str::<SendChatMessageRequest>(extra).expect_err("모르는 필드");
    }

    #[test]
    fn oversized_empty_or_too_many_quotes_are_refused_as_user_fixable() {
        let long = "가".repeat(2_001);
        for quotes in [
            vec![quote("화면", &long)],
            vec![quote("화면", "  ")],
            vec![quote(" ", "본문")],
            vec![quote(&"가".repeat(81), "본문")],
            vec![quote("화면", "본문"); 6],
        ] {
            let error = into_domain_request(request(quotes)).expect_err("거부");
            assert_eq!(error.kind, IpcErrorKind::UserFixable);
        }
        into_domain_request(request(vec![quote("화면", "본문"); 5])).expect("인용 5개");
    }

    #[test]
    fn history_returns_each_user_entry_with_its_quotes() {
        let at = Timestamp::from_parts(
            UnixSeconds::new(100),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각");
        let entry = StoredChatEntry::new(
            ChatSequence::new(1),
            at,
            ChatTurnId::try_new("t1").expect("턴"),
            StoredChatContent::User(StoredUserMessage::from_store_result(
                UserMessageId::try_new("m1").expect("메시지"),
                UntrustedText::try_new("이 종목 어때?").expect("글"),
            )),
        )
        .with_quotes(
            ChatQuotes::try_new(vec![ChatQuote::new(
                ChatQuoteSource::try_new("브리핑").expect("인용 출처"),
                ChatQuoteText::try_new("b-7").expect("인용 본문"),
            )])
            .expect("묶음"),
        );
        let record = ChatSessionRecord::new(
            ChatSessionSummary::new(
                ChatSessionId::try_new("s1").expect("세션"),
                at,
                at,
                ChatSequence::new(1),
            ),
            vec![entry],
        );
        let entries = session_entries_to_dto(Some(&record));
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].text, "이 종목 어때?");
        assert_eq!(entries[0].quotes, vec![quote("브리핑", "b-7")]);
    }
}
