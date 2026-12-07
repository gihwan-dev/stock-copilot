#[cfg(test)]
mod tests {
    use application::{
        AiEvent, AiRunId, ChatChunk, ChatFailureDiagnosis, ChatFailureReason, ChatModelConfig,
        ChatSessionId, ChatTurnId, ChatTurnIdentity, DiagnosticEvent, DiagnosticsSink,
        InformationError, IsolationCheck, ModelSelection, ReasoningEffort, ResponseMismatch,
        SendChatMessage, SendChatOutcome, SendChatRequest, StreamFailure, StreamFailureKind,
        UserMessageId,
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

    fn request() -> SendChatRequest {
        SendChatRequest::new(
            ChatTurnIdentity {
                session: ChatSessionId::try_new("session-i").expect("세션 ID"),
                turn: ChatTurnId::try_new("turn-i").expect("턴 ID"),
                run: AiRunId::try_new("run-i").expect("실행 ID"),
            },
            UserMessageId::try_new("msg-i").expect("메시지 ID"),
            text("보유 종목 알려 줘"),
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

    struct Sent {
        outcome: SendChatOutcome,
        chunks: Vec<ChatChunk>,
        events: Vec<DiagnosticEvent>,
    }

    fn send_failing_midway(kind: StreamFailureKind) -> Sent {
        let provider = ScriptedAiProvider::default();
        provider
            .script_run()
            .push(Ok(ScriptedAiEventStream::new(vec![
                ScriptedStreamStep::Event(AiEvent::IsolationChecked(IsolationCheck::Passed)),
                ScriptedStreamStep::Event(AiEvent::TextDelta(text("보유 종목은"))),
                ScriptedStreamStep::Error(InformationError::InvalidResponse(
                    ResponseMismatch::Validation,
                )),
            ])
            .with_stream_failure(StreamFailure::new(kind))));
        let capture = Capture::default();
        let mut sink = CollectingChatSink::default();
        let outcome = run(SendChatMessage::new(
            &provider,
            &MemoryChatRepository::default(),
            &MemoryChatRunLedger::default(),
            &ScriptedChatQueue::default(),
            &clock(),
        )
        .with_diagnostics(&capture)
        .execute(request(), &mut sink, &ScriptedStopSignal::always_active()));
        Sent {
            outcome,
            chunks: sink.chunks().to_vec(),
            events: capture.0.read().expect("기록").clone(),
        }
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
    fn an_isolation_regression_during_the_turn_fails_as_a_safety_check() {
        let sent = send_failing_midway(StreamFailureKind::IsolationRegressed);
        assert_eq!(
            failure_reason(&sent.outcome),
            Some(ChatFailureReason::IsolationNotVerified),
            "실행 도중 격리가 무너지면 안전 점검 실패다"
        );
        assert_eq!(
            sent.chunks.last(),
            Some(&ChatChunk::Failed(ChatFailureReason::IsolationNotVerified)),
            "화면에도 안전 점검 실패로 알린다"
        );
        assert_eq!(
            sent.events,
            vec![DiagnosticEvent::ChatTurnFailed(ChatFailureDiagnosis {
                reason: ChatFailureReason::IsolationNotVerified,
                stream: Some(StreamFailure::new(StreamFailureKind::IsolationRegressed)),
                last_tool: None,
            })]
        );
    }

    #[test]
    fn other_unreadable_lines_keep_the_response_mismatch_reason() {
        let sent = send_failing_midway(StreamFailureKind::OutOfOrder);
        assert_eq!(
            failure_reason(&sent.outcome),
            Some(ChatFailureReason::InvalidResponse(
                ResponseMismatch::Validation
            )),
            "격리와 무관한 순서 오류는 응답 불일치 그대로다"
        );
    }
}
