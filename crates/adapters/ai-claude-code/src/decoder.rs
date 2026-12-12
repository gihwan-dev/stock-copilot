use crate::error::{FieldName, SchemaFailure, StreamDecodeError, StreamOrderError};
use crate::isolation::{
    ActiveRecheckOutcome, IsolationExpectation, evaluate_active_init_recheck,
    evaluate_init_isolation, parse_init_snapshot,
};
use crate::parse::{
    ParsedToolName, parse_model_name, parse_reset_time, parse_token_usage, parse_tool_name,
    parse_utilization, parse_web_search_fields, render_tool_result_content, required_object,
    required_str, serialize_untrusted, untrusted,
};
use application::{
    AiEvent, AiUsage, IsolationCheck, IsolationFailure, ModelName, ResetTime, ToolStatus,
    TurnFailure,
};
use domain::UntrustedText;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lifecycle {
    AwaitingInit,
    Active,
    TerminatedAfterRejection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TurnDeltaState {
    NoneYet,
    Streamed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TurnModelSeen {
    No,
    Yes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AssistantOrigin {
    Model,
    Synthetic,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingTool {
    server: UntrustedText,
    tool: UntrustedText,
    args: UntrustedText,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingWebSearch {
    query: UntrustedText,
}

const fn line_too_long(line: &str) -> StreamDecodeError {
    StreamDecodeError::LineTooLong {
        byte_len: line.len(),
    }
}

fn oversized_tool_result_user(parsed: &Value) -> Option<&Map<String, Value>> {
    let object = parsed.as_object()?;
    if object.get("type").and_then(Value::as_str) != Some("user") {
        return None;
    }
    let content = object
        .get("message")
        .and_then(Value::as_object)
        .and_then(|message| message.get("content"))
        .and_then(Value::as_array)?;
    if content.is_empty() {
        return None;
    }
    content
        .iter()
        .all(|block| {
            block
                .as_object()
                .and_then(|item| item.get("type"))
                .and_then(Value::as_str)
                == Some("tool_result")
        })
        .then_some(object)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DecodedLineKind {
    Result,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LastResult {
    NotSeen,
    Succeeded,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeEventDecoder {
    expectation: IsolationExpectation,
    lifecycle: Lifecycle,
    configured_model: Option<ModelName>,
    last_actual_model: Option<ModelName>,
    last_cli_version: Option<String>,
    last_structured_output: Option<Value>,
    last_result_num_turns: Option<u64>,
    last_result: LastResult,
    turn_failure: Option<TurnFailure>,
    last_line_kind: DecodedLineKind,
    turn_model_seen: TurnModelSeen,
    turn_delta_state: TurnDeltaState,
    pending_tools: BTreeMap<String, PendingTool>,
    pending_web_searches: BTreeMap<String, PendingWebSearch>,
    structured_output_calls: BTreeSet<String>,
    observations: Vec<application::SearchObservation>,
}

impl ClaudeEventDecoder {
    pub(crate) fn line_observations(&self) -> &[application::SearchObservation] {
        &self.observations
    }

    #[must_use]
    pub fn new(expectation: IsolationExpectation) -> Self {
        Self {
            expectation,
            lifecycle: Lifecycle::AwaitingInit,
            configured_model: None,
            last_actual_model: None,
            last_cli_version: None,
            last_structured_output: None,
            last_result_num_turns: None,
            last_result: LastResult::NotSeen,
            turn_failure: None,
            last_line_kind: DecodedLineKind::Other,
            turn_model_seen: TurnModelSeen::No,
            turn_delta_state: TurnDeltaState::NoneYet,
            pending_tools: BTreeMap::new(),
            pending_web_searches: BTreeMap::new(),
            structured_output_calls: BTreeSet::new(),
            observations: Vec::new(),
        }
    }

    #[must_use]
    pub fn last_cli_version(&self) -> Option<&str> {
        self.last_cli_version.as_deref()
    }

    #[must_use]
    pub fn last_actual_model(&self) -> Option<&ModelName> {
        self.last_actual_model.as_ref()
    }

    #[must_use]
    pub fn last_structured_output(&self) -> Option<&Value> {
        self.last_structured_output.as_ref()
    }

    #[must_use]
    pub const fn last_result_num_turns(&self) -> Option<u64> {
        self.last_result_num_turns
    }

    pub(crate) const fn last_line_kind(&self) -> DecodedLineKind {
        self.last_line_kind
    }

    pub(crate) const fn last_result(&self) -> LastResult {
        self.last_result
    }

    pub(crate) const fn turn_failure(&self) -> Option<TurnFailure> {
        self.turn_failure
    }

    pub fn decode_line(&mut self, line: &str) -> Result<Vec<AiEvent>, StreamDecodeError> {
        self.observations.clear();
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.trim().is_empty() {
            return Err(StreamDecodeError::EmptyLine);
        }
        if trimmed.len() > crate::process::MAX_STREAM_LINE_BYTES {
            return self.decode_oversized_line(line, trimmed);
        }
        if self.lifecycle == Lifecycle::TerminatedAfterRejection {
            return Err(StreamDecodeError::Order(
                StreamOrderError::EventAfterRejection,
            ));
        }
        let parsed: Value = match serde_json::from_str(trimmed) {
            Ok(value) => value,
            Err(_error) => {
                return Err(StreamDecodeError::MalformedJson {
                    raw: untrusted(trimmed)?,
                });
            }
        };
        let Some(object) = parsed.as_object() else {
            return Err(StreamDecodeError::Schema(SchemaFailure::ExpectedObject));
        };
        let kind = required_str(object, "type", FieldName::Type)?;
        if kind.is_empty() {
            return Err(StreamDecodeError::Schema(SchemaFailure::InvalidFieldType(
                FieldName::Type,
            )));
        }
        self.dispatch_object(kind, object, trimmed)
    }

    fn decode_oversized_line(
        &mut self,
        line: &str,
        trimmed: &str,
    ) -> Result<Vec<AiEvent>, StreamDecodeError> {
        if trimmed.len() > crate::process::MAX_TOOL_RESULT_LINE_BYTES
            || self.lifecycle != Lifecycle::Active
        {
            return Err(line_too_long(line));
        }
        let Ok(parsed) = serde_json::from_str::<Value>(trimmed) else {
            return Err(line_too_long(line));
        };
        let Some(object) = oversized_tool_result_user(&parsed) else {
            return Err(line_too_long(line));
        };
        self.dispatch_object("user", object, trimmed)
    }

    pub fn finish(self) -> Result<(), StreamDecodeError> {
        match self.lifecycle {
            Lifecycle::AwaitingInit => Err(StreamDecodeError::Order(
                StreamOrderError::MissingInitialIsolationCheck,
            )),
            Lifecycle::TerminatedAfterRejection => Ok(()),
            Lifecycle::Active => {
                if self.pending_tools.is_empty()
                    && self.pending_web_searches.is_empty()
                    && self.structured_output_calls.is_empty()
                {
                    Ok(())
                } else {
                    Err(StreamDecodeError::Order(StreamOrderError::UnclosedToolCall))
                }
            }
        }
    }

    fn dispatch_object(
        &mut self,
        kind: &str,
        object: &Map<String, Value>,
        raw_line: &str,
    ) -> Result<Vec<AiEvent>, StreamDecodeError> {
        self.last_line_kind = if kind == "result" {
            DecodedLineKind::Result
        } else {
            DecodedLineKind::Other
        };
        if kind == "system" {
            return self.handle_system(object, raw_line);
        }
        if self.lifecycle == Lifecycle::AwaitingInit {
            return Err(StreamDecodeError::Order(
                StreamOrderError::MissingInitialIsolationCheck,
            ));
        }
        match kind {
            "stream_event" => self.handle_stream_event(object, raw_line),
            "assistant" => self.handle_assistant(object, raw_line),
            "user" => self.handle_user(object),
            "rate_limit_event" => handle_rate_limit(object, raw_line),
            "result" => self.handle_result(object, raw_line),
            _ => Ok(vec![AiEvent::Unknown(untrusted(raw_line)?)]),
        }
    }

    fn handle_system(
        &mut self,
        object: &Map<String, Value>,
        raw_line: &str,
    ) -> Result<Vec<AiEvent>, StreamDecodeError> {
        let subtype = required_str(object, "subtype", FieldName::Subtype)?;
        if subtype == "init" {
            return self.handle_init(object);
        }
        if self.lifecycle == Lifecycle::AwaitingInit {
            return Err(StreamDecodeError::Order(
                StreamOrderError::MissingInitialIsolationCheck,
            ));
        }
        Ok(vec![AiEvent::Unknown(untrusted(raw_line)?)])
    }

    fn handle_init(
        &mut self,
        object: &Map<String, Value>,
    ) -> Result<Vec<AiEvent>, StreamDecodeError> {
        let snapshot = parse_init_snapshot(object)?;
        self.last_cli_version = Some(snapshot.cli_version.clone());
        match self.lifecycle {
            Lifecycle::AwaitingInit => {
                let check = evaluate_init_isolation(&snapshot, &self.expectation);
                self.apply_initial_init(check, snapshot.model.as_deref())
            }
            Lifecycle::Active => match evaluate_active_init_recheck(&snapshot, &self.expectation) {
                ActiveRecheckOutcome::Passed => {
                    self.turn_delta_state = TurnDeltaState::NoneYet;
                    self.turn_model_seen = TurnModelSeen::No;
                    Ok(Vec::new())
                }
                ActiveRecheckOutcome::ExpectedMcpDown => Ok(vec![AiEvent::McpUnavailable]),
                ActiveRecheckOutcome::Regressed(failure) => {
                    self.lifecycle = Lifecycle::TerminatedAfterRejection;
                    Err(StreamDecodeError::Order(
                        StreamOrderError::IsolationRegressed(failure),
                    ))
                }
            },
            Lifecycle::TerminatedAfterRejection => Err(StreamDecodeError::Order(
                StreamOrderError::EventAfterRejection,
            )),
        }
    }

    fn apply_initial_init(
        &mut self,
        check: IsolationCheck,
        raw_model: Option<&str>,
    ) -> Result<Vec<AiEvent>, StreamDecodeError> {
        match check {
            IsolationCheck::Passed => {
                self.lifecycle = Lifecycle::Active;
                if let Some(model) = raw_model {
                    self.configured_model = Some(parse_model_name(model)?);
                }
            }
            IsolationCheck::Rejected(_) => {
                self.lifecycle = Lifecycle::TerminatedAfterRejection;
            }
        }
        Ok(vec![AiEvent::IsolationChecked(check)])
    }

    fn handle_stream_event(
        &mut self,
        object: &Map<String, Value>,
        raw_line: &str,
    ) -> Result<Vec<AiEvent>, StreamDecodeError> {
        let event = required_object(object, "event", FieldName::Event)?;
        let event_type = required_str(event, "type", FieldName::EventType)?;
        if event_type == "content_block_delta" {
            let delta = required_object(event, "delta", FieldName::Delta)?;
            let delta_type = required_str(delta, "type", FieldName::DeltaType)?;
            if delta_type == "text_delta" {
                let text = required_str(delta, "text", FieldName::Text)?;
                self.turn_delta_state = TurnDeltaState::Streamed;
                return Ok(vec![AiEvent::TextDelta(untrusted(text)?)]);
            }
        }
        Ok(vec![AiEvent::Unknown(untrusted(raw_line)?)])
    }

    fn handle_assistant(
        &mut self,
        object: &Map<String, Value>,
        raw_line: &str,
    ) -> Result<Vec<AiEvent>, StreamDecodeError> {
        let message = required_object(object, "message", FieldName::Message)?;
        let content = message
            .get("content")
            .ok_or(StreamDecodeError::Schema(SchemaFailure::MissingField(
                FieldName::Content,
            )))?
            .as_array()
            .ok_or(StreamDecodeError::Schema(SchemaFailure::InvalidFieldType(
                FieldName::Content,
            )))?;
        let mut events = Vec::new();
        let origin = self.collect_assistant_model(message, object, raw_line, &mut events)?;
        if origin == AssistantOrigin::Synthetic {
            self.turn_delta_state = TurnDeltaState::NoneYet;
            return Ok(events);
        }
        for block in content {
            self.handle_assistant_block(block, &mut events)?;
        }
        self.turn_delta_state = TurnDeltaState::NoneYet;
        Ok(events)
    }

    fn collect_assistant_model(
        &mut self,
        message: &Map<String, Value>,
        outer: &Map<String, Value>,
        raw_line: &str,
        events: &mut Vec<AiEvent>,
    ) -> Result<AssistantOrigin, StreamDecodeError> {
        let Some(model_value) = message.get("model") else {
            return Ok(AssistantOrigin::Model);
        };
        if model_value.is_null() {
            return Ok(AssistantOrigin::Model);
        }
        let raw_model = model_value.as_str().ok_or(StreamDecodeError::Schema(
            SchemaFailure::InvalidFieldType(FieldName::Model),
        ))?;
        if raw_model == "<synthetic>" {
            let error_kind = match outer.get("error").or_else(|| message.get("error")) {
                None | Some(Value::Null) => None,
                Some(Value::String(text)) => Some(text.as_str()),
                Some(Value::Bool(_) | Value::Number(_) | Value::Array(_) | Value::Object(_)) => {
                    return Err(StreamDecodeError::Schema(SchemaFailure::InvalidFieldType(
                        FieldName::Error,
                    )));
                }
            };
            self.turn_failure = Some(
                error_kind
                    .and_then(classify_error_code)
                    .or_else(|| synthetic_text_failure(message))
                    .unwrap_or(TurnFailure::Other),
            );
            if error_kind == Some("rate_limit") {
                events.push(AiEvent::RateLimited {
                    resets_at: ResetTime::NotProvided,
                });
            } else {
                events.push(AiEvent::Unknown(untrusted(raw_line)?));
            }
            return Ok(AssistantOrigin::Synthetic);
        }
        let actual = parse_model_name(raw_model)?;
        self.turn_model_seen = TurnModelSeen::Yes;
        self.record_actual_model(actual, events);
        Ok(AssistantOrigin::Model)
    }

    fn record_actual_model(&mut self, actual: ModelName, events: &mut Vec<AiEvent>) {
        if let Some(configured) = &self.configured_model
            && configured != &actual
            && self.last_actual_model.as_ref() != Some(&actual)
        {
            events.push(AiEvent::ModelRerouted(actual.clone()));
        }
        self.last_actual_model = Some(actual.clone());
        events.push(AiEvent::ActualModel(actual));
    }

    fn handle_assistant_block(
        &mut self,
        block: &Value,
        events: &mut Vec<AiEvent>,
    ) -> Result<(), StreamDecodeError> {
        let item =
            block
                .as_object()
                .ok_or(StreamDecodeError::Schema(SchemaFailure::InvalidFieldType(
                    FieldName::Content,
                )))?;
        let block_type = required_str(item, "type", FieldName::BlockType)?;
        match block_type {
            "text" => {
                let text = required_str(item, "text", FieldName::Text)?;
                if self.turn_delta_state == TurnDeltaState::NoneYet {
                    events.push(AiEvent::TextDelta(untrusted(text)?));
                }
                Ok(())
            }
            "tool_use" => self.handle_tool_use(item, events),
            _ => {
                events.push(AiEvent::Unknown(serialize_untrusted(block)?));
                Ok(())
            }
        }
    }

    fn handle_tool_use(
        &mut self,
        item: &Map<String, Value>,
        events: &mut Vec<AiEvent>,
    ) -> Result<(), StreamDecodeError> {
        let id = required_str(item, "id", FieldName::Id)?;
        if id.is_empty() {
            return Err(StreamDecodeError::Schema(SchemaFailure::InvalidFieldType(
                FieldName::Id,
            )));
        }
        if self.pending_tools.contains_key(id)
            || self.pending_web_searches.contains_key(id)
            || self.structured_output_calls.contains(id)
        {
            return Err(StreamDecodeError::Order(
                StreamOrderError::DuplicateToolCallId,
            ));
        }
        let name = required_str(item, "name", FieldName::Name)?;
        if self.expectation.admits_structured_output_call(name) {
            self.structured_output_calls.insert(String::from(id));
            return Ok(());
        }
        let parsed_tool = parse_tool_name(name)?;
        if !self.expectation.expected_tools().contains(name) {
            self.lifecycle = Lifecycle::TerminatedAfterRejection;
            return Err(StreamDecodeError::Order(
                StreamOrderError::IsolationRegressed(IsolationFailure::Tools),
            ));
        }
        let input =
            item.get("input")
                .ok_or(StreamDecodeError::Schema(SchemaFailure::MissingField(
                    FieldName::Input,
                )))?;
        let event = match parsed_tool {
            ParsedToolName::WebSearch => {
                let (query, action) = parse_web_search_fields(input)?;
                self.pending_web_searches.insert(
                    String::from(id),
                    PendingWebSearch {
                        query: query.clone(),
                    },
                );
                AiEvent::WebSearch { query, action }
            }
            ParsedToolName::Mcp { server, tool } => {
                self.register_pending_tool(id, &server, &tool, input)?
            }
            ParsedToolName::Builtin { tool } => self.register_pending_tool(id, "", &tool, input)?,
        };
        events.push(event);
        Ok(())
    }

    fn register_pending_tool(
        &mut self,
        id: &str,
        server_name: &str,
        tool_name: &str,
        input: &Value,
    ) -> Result<AiEvent, StreamDecodeError> {
        let server = untrusted(server_name)?;
        let tool = untrusted(tool_name)?;
        let args = serialize_untrusted(input)?;
        let result = untrusted("")?;
        self.pending_tools.insert(
            String::from(id),
            PendingTool {
                server: server.clone(),
                tool: tool.clone(),
                args: args.clone(),
            },
        );
        Ok(AiEvent::ToolCall {
            server,
            tool,
            args,
            result,
            status: ToolStatus::Running,
        })
    }

    fn handle_user(
        &mut self,
        object: &Map<String, Value>,
    ) -> Result<Vec<AiEvent>, StreamDecodeError> {
        let message = required_object(object, "message", FieldName::Message)?;
        let content = message
            .get("content")
            .ok_or(StreamDecodeError::Schema(SchemaFailure::MissingField(
                FieldName::Content,
            )))?
            .as_array()
            .ok_or(StreamDecodeError::Schema(SchemaFailure::InvalidFieldType(
                FieldName::Content,
            )))?;
        let mut events = Vec::new();
        let structured = match content.as_slice() {
            [_] if object.get("parent_tool_use_id").is_none_or(Value::is_null) => {
                object.get("tool_use_result")
            }
            _ => None,
        };
        for block in content {
            self.handle_user_block(block, structured, &mut events)?;
        }
        Ok(events)
    }

    fn handle_user_block(
        &mut self,
        block: &Value,
        structured: Option<&Value>,
        events: &mut Vec<AiEvent>,
    ) -> Result<(), StreamDecodeError> {
        let item =
            block
                .as_object()
                .ok_or(StreamDecodeError::Schema(SchemaFailure::InvalidFieldType(
                    FieldName::Content,
                )))?;
        let block_type = required_str(item, "type", FieldName::BlockType)?;
        if block_type != "tool_result" {
            events.push(AiEvent::Unknown(serialize_untrusted(block)?));
            return Ok(());
        }
        let tool_use_id = required_str(item, "tool_use_id", FieldName::ToolUseId)?;
        let status = match item.get("is_error") {
            None | Some(Value::Null | Value::Bool(false)) => ToolStatus::Succeeded,
            Some(Value::Bool(true)) => ToolStatus::Failed,
            Some(Value::Number(_) | Value::String(_) | Value::Array(_) | Value::Object(_)) => {
                return Err(StreamDecodeError::Schema(SchemaFailure::InvalidFieldType(
                    FieldName::IsError,
                )));
            }
        };
        if self.structured_output_calls.remove(tool_use_id) {
            return Ok(());
        }
        let result = render_tool_result_content(item.get("content"))?;
        if let Some(pending) = self.pending_tools.remove(tool_use_id) {
            events.push(AiEvent::ToolCall {
                server: pending.server,
                tool: pending.tool,
                args: pending.args,
                result,
                status,
            });
            return Ok(());
        }
        if let Some(pending_search) = self.pending_web_searches.remove(tool_use_id) {
            if status == ToolStatus::Succeeded
                && let Some(output) = structured
            {
                self.observations = crate::search_evidence::extract(output, &pending_search.query);
            }
            let action = match status {
                ToolStatus::Succeeded | ToolStatus::Running => untrusted("completed")?,
                ToolStatus::Failed => untrusted("failed")?,
            };
            events.push(AiEvent::WebSearch {
                query: pending_search.query,
                action,
            });
            return Ok(());
        }
        Err(StreamDecodeError::Order(
            StreamOrderError::UnexpectedToolResult,
        ))
    }

    fn handle_result(
        &mut self,
        object: &Map<String, Value>,
        raw_line: &str,
    ) -> Result<Vec<AiEvent>, StreamDecodeError> {
        let subtype = required_str(object, "subtype", FieldName::Subtype)?;
        let is_error_flag = match object.get("is_error") {
            None | Some(Value::Null | Value::Bool(false)) => ResultOutcome::Ok,
            Some(Value::Bool(true)) => ResultOutcome::Error,
            Some(Value::Number(_) | Value::String(_) | Value::Array(_) | Value::Object(_)) => {
                return Err(StreamDecodeError::Schema(SchemaFailure::InvalidFieldType(
                    FieldName::IsError,
                )));
            }
        };
        let outcome = if is_error_flag == ResultOutcome::Error || subtype != "success" {
            ResultOutcome::Error
        } else {
            ResultOutcome::Ok
        };
        if outcome == ResultOutcome::Ok
            && (!self.pending_tools.is_empty()
                || !self.pending_web_searches.is_empty()
                || !self.structured_output_calls.is_empty())
        {
            return Err(StreamDecodeError::Order(StreamOrderError::UnclosedToolCall));
        }
        let mut events = Vec::new();
        if outcome == ResultOutcome::Error {
            self.drain_failed_pending_items(&mut events)?;
        }
        collect_result_usage(object, &mut events)?;
        self.collect_result_models(object, &mut events)?;
        let rate_limited = collect_result_rate_limit(object, outcome, &mut events)?;
        if outcome == ResultOutcome::Error && rate_limited == RateLimitReported::No {
            events.push(AiEvent::Unknown(untrusted(raw_line)?));
        }
        match outcome {
            ResultOutcome::Ok => {
                self.last_result = LastResult::Succeeded;
                self.turn_failure = None;
            }
            ResultOutcome::Error => {
                self.last_result = LastResult::Failed;
                self.turn_failure = Some(result_failure(
                    object,
                    subtype,
                    rate_limited,
                    self.turn_failure,
                ));
            }
        }
        self.last_result_num_turns = object.get("num_turns").and_then(Value::as_u64);
        self.last_structured_output = match outcome {
            ResultOutcome::Ok => object.get("structured_output").cloned(),
            ResultOutcome::Error => None,
        };
        self.turn_delta_state = TurnDeltaState::NoneYet;
        self.turn_model_seen = TurnModelSeen::No;
        Ok(events)
    }

    fn drain_failed_pending_items(
        &mut self,
        events: &mut Vec<AiEvent>,
    ) -> Result<(), StreamDecodeError> {
        while let Some((_id, tool)) = self.pending_tools.pop_first() {
            events.push(AiEvent::ToolCall {
                server: tool.server,
                tool: tool.tool,
                args: tool.args,
                result: untrusted("turn_failed")?,
                status: ToolStatus::Failed,
            });
        }
        self.structured_output_calls.clear();
        while let Some((_id, search)) = self.pending_web_searches.pop_first() {
            events.push(AiEvent::WebSearch {
                query: search.query,
                action: untrusted("failed")?,
            });
        }
        Ok(())
    }

    fn collect_result_models(
        &mut self,
        object: &Map<String, Value>,
        events: &mut Vec<AiEvent>,
    ) -> Result<(), StreamDecodeError> {
        let Some(model_usage_value) = object.get("modelUsage") else {
            return Ok(());
        };
        if model_usage_value.is_null() {
            return Ok(());
        }
        let model_usage = model_usage_value
            .as_object()
            .ok_or(StreamDecodeError::Schema(SchemaFailure::InvalidFieldType(
                FieldName::ModelUsage,
            )))?;
        let mut models = Vec::new();
        for key in model_usage.keys() {
            if key == "<synthetic>" {
                continue;
            }
            models.push(parse_model_name(key)?);
        }
        if let Some(last) = &self.last_actual_model
            && models.contains(last)
        {
            return Ok(());
        }
        if self.turn_model_seen == TurnModelSeen::Yes {
            return Ok(());
        }
        if let Some(configured) = self.configured_model.clone()
            && models.contains(&configured)
        {
            self.record_actual_model(configured, events);
            return Ok(());
        }
        for model in models {
            if self.last_actual_model.as_ref() != Some(&model) {
                self.record_actual_model(model, events);
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RateLimitReported {
    Yes,
    No,
}

fn collect_result_usage(
    object: &Map<String, Value>,
    events: &mut Vec<AiEvent>,
) -> Result<(), StreamDecodeError> {
    let Some(usage_value) = object.get("usage") else {
        return Ok(());
    };
    if usage_value.is_null() {
        return Ok(());
    }
    let usage = usage_value.as_object().ok_or(StreamDecodeError::Schema(
        SchemaFailure::InvalidFieldType(FieldName::Usage),
    ))?;
    events.push(AiEvent::TokenUsage(parse_token_usage(usage)?));
    Ok(())
}

fn collect_result_rate_limit(
    object: &Map<String, Value>,
    outcome: ResultOutcome,
    events: &mut Vec<AiEvent>,
) -> Result<RateLimitReported, StreamDecodeError> {
    if outcome != ResultOutcome::Error {
        return Ok(RateLimitReported::No);
    }
    let api_error = match object.get("api_error") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.as_str()),
        Some(Value::Bool(_) | Value::Number(_) | Value::Array(_) | Value::Object(_)) => {
            return Err(StreamDecodeError::Schema(SchemaFailure::InvalidFieldType(
                FieldName::ApiError,
            )));
        }
    };
    if api_error == Some("usage_limit_reached") {
        let resets_at = parse_reset_time(object.get("resetsAt"), FieldName::ResetsAt)?;
        events.push(AiEvent::RateLimited { resets_at });
        return Ok(RateLimitReported::Yes);
    }
    Ok(RateLimitReported::No)
}

fn classify_error_code(code: &str) -> Option<TurnFailure> {
    match code {
        "authentication_failed" | "authentication_error" | "oauth_token_expired" => {
            Some(TurnFailure::Authentication)
        }
        "billing_error" => Some(TurnFailure::Billing),
        "rate_limit" | "rate_limit_error" | "usage_limit_reached" => Some(TurnFailure::UsageLimit),
        "overloaded" | "overloaded_error" => Some(TurnFailure::Overloaded),
        "invalid_request" | "invalid_request_error" => Some(TurnFailure::InvalidRequest),
        "server_error" | "api_error" => Some(TurnFailure::ServerError),
        _ => None,
    }
}

const fn classify_error_status(status: u64) -> Option<TurnFailure> {
    match status {
        401 | 403 => Some(TurnFailure::Authentication),
        402 => Some(TurnFailure::Billing),
        429 => Some(TurnFailure::UsageLimit),
        529 => Some(TurnFailure::Overloaded),
        400 | 404 | 413 | 422 => Some(TurnFailure::InvalidRequest),
        500..=599 => Some(TurnFailure::ServerError),
        _ => None,
    }
}

fn classify_error_text(text: &str) -> Option<TurnFailure> {
    let lowered = text.chars().take(512).collect::<String>().to_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|needle| lowered.contains(needle));
    if has(&[
        "/login",
        "invalid api key",
        "authentication",
        "oauth token",
        "not logged in",
    ]) {
        Some(TurnFailure::Authentication)
    } else if has(&["usage limit", "rate limit", "rate_limit"]) {
        Some(TurnFailure::UsageLimit)
    } else if has(&["credit balance", "billing"]) {
        Some(TurnFailure::Billing)
    } else if has(&["overloaded"]) {
        Some(TurnFailure::Overloaded)
    } else if has(&["internal server error"]) {
        Some(TurnFailure::ServerError)
    } else if has(&["invalid_request", "prompt is too long"]) {
        Some(TurnFailure::InvalidRequest)
    } else {
        stated_status(&lowered).and_then(classify_error_status)
    }
}

const STATUS_LEADS: [&str; 5] = ["api error", "status code", "status", "http", "error"];

fn stated_status(lowered: &str) -> Option<u64> {
    STATUS_LEADS.iter().find_map(|lead| {
        lowered
            .match_indices(lead)
            .find_map(|(at, found)| status_after(lowered.get(at.saturating_add(found.len())..)?))
    })
}

fn status_after(rest: &str) -> Option<u64> {
    let trimmed = rest.trim_start_matches([' ', ':', '=']);
    let digits: String = trimmed.chars().take_while(char::is_ascii_digit).collect();
    if digits.len() == 3 {
        digits.parse().ok()
    } else {
        None
    }
}

#[cfg(test)]
mod error_text_tests;

fn synthetic_text_failure(message: &Map<String, Value>) -> Option<TurnFailure> {
    message
        .get("content")
        .and_then(Value::as_array)?
        .iter()
        .filter_map(|block| block.get("text").and_then(Value::as_str))
        .find_map(classify_error_text)
}

fn result_failure(
    object: &Map<String, Value>,
    subtype: &str,
    rate_limited: RateLimitReported,
    earlier: Option<TurnFailure>,
) -> TurnFailure {
    if rate_limited == RateLimitReported::Yes {
        return TurnFailure::UsageLimit;
    }
    if let Some(found) = earlier {
        return found;
    }
    if let Some(found) = object
        .get("api_error")
        .and_then(Value::as_str)
        .and_then(classify_error_code)
    {
        return found;
    }
    if let Some(found) = object
        .get("api_error_status")
        .and_then(Value::as_u64)
        .and_then(classify_error_status)
    {
        return found;
    }
    if let Some(found) = object
        .get("result")
        .and_then(Value::as_str)
        .and_then(classify_error_text)
    {
        return found;
    }
    match subtype {
        "error_max_turns" => TurnFailure::MaxTurns,
        "error_during_execution" => TurnFailure::ExecutionError,
        _ => TurnFailure::Other,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResultOutcome {
    Ok,
    Error,
}

fn handle_rate_limit(
    object: &Map<String, Value>,
    raw_line: &str,
) -> Result<Vec<AiEvent>, StreamDecodeError> {
    let info = required_object(object, "rate_limit_info", FieldName::RateLimitInfo)?;
    let status = required_str(info, "status", FieldName::Status)?;
    let resets_at = parse_reset_time(info.get("resetsAt"), FieldName::ResetsAt)?;
    match status {
        "rejected" => Ok(vec![
            AiEvent::Quota(AiUsage::Waiting(resets_at)),
            AiEvent::RateLimited { resets_at },
        ]),
        "allowed" | "allowed_warning" => {
            let utilization = extract_rate_limit_utilization(info)?;
            let usage = match utilization {
                Some(parsed) => AiUsage::Available(parsed),
                None => AiUsage::Unknown,
            };
            Ok(vec![AiEvent::Quota(usage)])
        }
        _ => Ok(vec![AiEvent::Unknown(untrusted(raw_line)?)]),
    }
}

fn extract_rate_limit_utilization(
    info: &Map<String, Value>,
) -> Result<Option<application::Utilization>, StreamDecodeError> {
    if let Some(direct) = info.get("utilization")
        && !direct.is_null()
    {
        return parse_utilization(direct, FieldName::Utilization).map(Some);
    }
    let windows = match info.get("unifiedWindows") {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Object(map)) => map,
        Some(Value::Bool(_) | Value::Number(_) | Value::String(_) | Value::Array(_)) => {
            return Err(StreamDecodeError::Schema(SchemaFailure::InvalidFieldType(
                FieldName::UnifiedWindows,
            )));
        }
    };
    let mut best: Option<application::Utilization> = None;
    for entry in windows.values() {
        let Some(window) = entry.as_object() else {
            return Err(StreamDecodeError::Schema(SchemaFailure::InvalidFieldType(
                FieldName::UnifiedWindows,
            )));
        };
        let Some(value) = window.get("utilization") else {
            continue;
        };
        if value.is_null() {
            continue;
        }
        let parsed = parse_utilization(value, FieldName::Utilization)?;
        best = match best {
            None => Some(parsed),
            Some(current) if parsed.as_probability() > current.as_probability() => Some(parsed),
            Some(current) => Some(current),
        };
    }
    Ok(best)
}

pub fn decode_stream_lines<'lines, I>(
    expectation: IsolationExpectation,
    lines: I,
) -> Result<Vec<AiEvent>, StreamDecodeError>
where
    I: IntoIterator<Item = &'lines str>,
{
    let mut decoder = ClaudeEventDecoder::new(expectation);
    let mut collected = Vec::new();
    for line in lines {
        collected.extend(decoder.decode_line(line)?);
    }
    decoder.finish()?;
    Ok(collected)
}

pub fn decode_stream_text(
    expectation: IsolationExpectation,
    text: &str,
) -> Result<Vec<AiEvent>, StreamDecodeError> {
    let lines = split_ndjson_lines(text)?;
    decode_stream_lines(expectation, lines)
}

fn split_ndjson_lines(text: &str) -> Result<Vec<&str>, StreamDecodeError> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let without_trailing_newline = text.strip_suffix('\n').unwrap_or(text);
    let lines: Vec<&str> = without_trailing_newline.split('\n').collect();
    if lines.iter().any(|entry| entry.trim().is_empty()) {
        return Err(StreamDecodeError::EmptyLine);
    }
    Ok(lines)
}
