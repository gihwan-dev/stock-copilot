#[cfg(test)]
mod tests {
    use application::{
        AiEvent, AiRunId, ChatFailureDiagnosis, ChatFailureReason, ChatModelConfig, ChatSessionId,
        ChatTurnId, ChatTurnIdentity, DiagnosticEvent, DiagnosticText, DiagnosticsSink,
        InformationError, IsolationCheck, ModelSelection, ReasoningEffort, ResponseMismatch,
        SendChatMessage, SendChatOutcome, SendChatRequest, StreamFailure, StreamFailureKind,
        StreamLineBytes, ToolStatus, UserMessageId,
    };
    use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds, UntrustedText};
    use std::{
        future::Future,
        sync::RwLock,
        task::{Context, Poll, Waker},
    };
    use testkit_ports::{
        SteppedClock,
        chat_fakes::{
            CollectingChatSink, MemoryChatRepository, MemoryChatRunLedger, ScriptedAiEventStream,
            ScriptedAiProvider, ScriptedChatQueue, ScriptedStopSignal, ScriptedStreamStep,
        },
    };

    #[derive(Default)]
    struct Capture(RwLock<Vec<DiagnosticEvent>>);

    impl DiagnosticsSink for Capture {
        fn record(&self, event: &DiagnosticEvent) {
            self.0.write().expect("기록").push(event.clone());
        }
    }

    impl Capture {
        fn events(&self) -> Vec<DiagnosticEvent> {
            self.0.read().expect("기록").clone()
        }
    }

    fn run<F: Future>(future: F) -> F::Output {
        let mut pinned = std::pin::pin!(future);
        match pinned
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(value) => value,
            Poll::Pending => panic!("즉시 완료"),
        }
    }

    fn text(value: &str) -> UntrustedText {
        UntrustedText::try_new(value).expect("비신뢰 텍스트")
    }

    fn request(body: &str) -> SendChatRequest {
        SendChatRequest::new(
            ChatTurnIdentity {
                session: ChatSessionId::try_new("session-d").expect("세션 ID"),
                turn: ChatTurnId::try_new("turn-d").expect("턴 ID"),
                run: AiRunId::try_new("run-d").expect("실행 ID"),
            },
            UserMessageId::try_new("msg-d").expect("메시지 ID"),
            text(body),
            None,
            ChatModelConfig {
                model: ModelSelection::Default,
                effort: ReasoningEffort::Medium,
            },
        )
    }

    fn clock() -> SteppedClock {
        SteppedClock::new(
            Timestamp::from_parts(
                UnixSeconds::new(9_000),
                Nanosecond::new(0),
                OffsetSeconds::new(0),
            )
            .expect("시각"),
        )
    }

    fn tool_call(tool: &str, result: &str, status: ToolStatus) -> ScriptedStreamStep {
        ScriptedStreamStep::Event(AiEvent::ToolCall {
            server: text("stock-copilot"),
            tool: text(tool),
            args: text("{\"symbol\":\"263860\"}"),
            result: text(result),
            status,
        })
    }

    fn send(provider: &ScriptedAiProvider, sink: &Capture) -> SendChatOutcome {
        run(SendChatMessage::new(
            provider,
            &MemoryChatRepository::default(),
            &MemoryChatRunLedger::default(),
            &ScriptedChatQueue::default(),
            &clock(),
        )
        .with_diagnostics(sink)
        .execute(
            request("지니언스 많이 올랐나?"),
            &mut CollectingChatSink::default(),
            &ScriptedStopSignal::always_active(),
        ))
    }

    const fn failure_reason(outcome: &SendChatOutcome) -> Option<ChatFailureReason> {
        match outcome {
            SendChatOutcome::Failed { reason, .. } => Some(*reason),
            SendChatOutcome::Completed(_)
            | SendChatOutcome::Cancelled(_)
            | SendChatOutcome::Interrupted(_)
            | SendChatOutcome::RateLimited { .. } => None,
        }
    }

    #[test]
    fn an_unreadable_tool_result_line_is_logged_with_its_size_and_the_last_tool() {
        let failure = StreamFailure::new(StreamFailureKind::LineTooLong)
            .with_line_bytes(StreamLineBytes::new(101_911));
        let provider = ScriptedAiProvider::default();
        provider
            .script_run()
            .push(Ok(ScriptedAiEventStream::new(vec![
                ScriptedStreamStep::Event(AiEvent::IsolationChecked(IsolationCheck::Passed)),
                tool_call("search_news", "", ToolStatus::Running),
                tool_call("search_news", "{\"items\":[]}", ToolStatus::Succeeded),
                tool_call("get_candles", "", ToolStatus::Running),
                ScriptedStreamStep::Error(InformationError::InvalidResponse(
                    ResponseMismatch::Schema,
                )),
            ])
            .with_stream_failure(failure)));
        let capture = Capture::default();
        let outcome = send(&provider, &capture);
        assert_eq!(
            failure_reason(&outcome),
            Some(ChatFailureReason::InvalidResponse(ResponseMismatch::Schema)),
            "줄 상한 초과는 기존처럼 형식 불일치 실패다"
        );
        assert_eq!(
            capture.events(),
            vec![DiagnosticEvent::ChatTurnFailed(ChatFailureDiagnosis {
                reason: ChatFailureReason::InvalidResponse(ResponseMismatch::Schema),
                stream: Some(failure),
                last_tool: Some(DiagnosticText::new("get_candles")),
            })],
            "실패 한 건에 사유, 디코드 종류, 줄 바이트 수, 마지막 도구가 남는다"
        );
    }

    #[test]
    fn a_completed_turn_writes_nothing_and_a_pre_stream_failure_has_no_stream_detail() {
        let completed = ScriptedAiProvider::default();
        completed
            .script_run()
            .push(Ok(ScriptedAiEventStream::from_events(vec![
                AiEvent::IsolationChecked(IsolationCheck::Passed),
                AiEvent::TextDelta(text("답")),
            ])));
        let quiet = Capture::default();
        let outcome = send(&completed, &quiet);
        assert_eq!(failure_reason(&outcome), None, "{outcome:?}");
        assert_eq!(quiet.events(), Vec::new(), "성공 턴은 남기지 않는다");

        let unavailable = ScriptedAiProvider::default();
        unavailable
            .script_run()
            .push(Err(InformationError::InvalidResponse(
                ResponseMismatch::Validation,
            )));
        let capture = Capture::default();
        let _outcome = send(&unavailable, &capture);
        assert_eq!(
            capture.events(),
            vec![DiagnosticEvent::ChatTurnFailed(ChatFailureDiagnosis {
                reason: ChatFailureReason::InvalidResponse(ResponseMismatch::Validation),
                stream: None,
                last_tool: None,
            })],
            "스트림 전 실패도 한 줄 남되 디코드 정보는 없다"
        );
    }
}
