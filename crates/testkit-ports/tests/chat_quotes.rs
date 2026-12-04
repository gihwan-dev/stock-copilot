#[cfg(test)]
mod tests {
    use application::{
        AiEvent, AiRunId, BackgroundPreemption, ChatFailureReason, ChatModelConfig,
        ChatQueueAcquisition, ChatQuote, ChatQuoteSource, ChatQuoteText, ChatQuotes,
        ChatRepository, ChatScreenContext, ChatSessionId, ChatTurnId, ChatTurnIdentity,
        IsolationCheck, ModelSelection, ReasoningEffort, RunInput, SendChatMessage,
        SendChatOutcome, SendChatRequest, StoredChatContent, UserMessageId,
    };
    use domain::{
        KnownMarket, Nanosecond, OffsetSeconds, Symbol, Timestamp, UnixSeconds, UntrustedText,
    };
    use std::{
        future::Future,
        sync::Arc,
        task::{Context, Poll, Waker},
    };
    use testkit_ports::{
        SteppedClock,
        chat_fakes::{
            AiProviderCall, CollectingChatSink, MemoryChatRepository, MemoryChatRunLedger,
            ScriptedAiEventStream, ScriptedAiProvider, ScriptedChatQueue, ScriptedStopSignal,
            ScriptedStreamStep,
        },
    };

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

    fn quotes(items: &[(&str, &str)]) -> ChatQuotes {
        ChatQuotes::try_new(
            items
                .iter()
                .map(|(source, body)| {
                    ChatQuote::new(
                        ChatQuoteSource::try_new(source).expect("인용 출처"),
                        ChatQuoteText::try_new(body).expect("인용 본문"),
                    )
                })
                .collect(),
        )
        .expect("인용 묶음")
    }

    fn request(turn: &str, body: &str, attached: ChatQuotes) -> SendChatRequest {
        SendChatRequest::new(
            ChatTurnIdentity {
                session: ChatSessionId::try_new("session-1").expect("세션 ID"),
                turn: ChatTurnId::try_new(turn).expect("턴 ID"),
                run: AiRunId::try_new(&format!("run-{turn}")).expect("실행 ID"),
            },
            UserMessageId::try_new(&format!("msg-{turn}")).expect("메시지 ID"),
            text(body),
            Some(ChatScreenContext::new(
                Some(Symbol::try_new("005930").expect("종목")),
                Some(KnownMarket::Kr),
                None,
            )),
            ChatModelConfig {
                model: ModelSelection::Default,
                effort: ReasoningEffort::Medium,
            },
        )
        .with_quotes(attached)
    }

    struct Harness {
        provider: ScriptedAiProvider,
        repo: MemoryChatRepository,
        ledger: MemoryChatRunLedger,
        queue: ScriptedChatQueue,
        clock: Arc<SteppedClock>,
    }

    impl Harness {
        fn new() -> Self {
            let start = Timestamp::from_parts(
                UnixSeconds::new(1_000),
                Nanosecond::new(0),
                OffsetSeconds::new(0),
            )
            .expect("시각");
            Self {
                provider: ScriptedAiProvider::default(),
                repo: MemoryChatRepository::default(),
                ledger: MemoryChatRunLedger::default(),
                queue: ScriptedChatQueue::default(),
                clock: Arc::new(SteppedClock::new(start)),
            }
        }

        fn stream(&self, reply: &str) -> ScriptedAiEventStream {
            ScriptedAiEventStream::with_clock(
                vec![
                    ScriptedStreamStep::Event(AiEvent::IsolationChecked(IsolationCheck::Passed)),
                    ScriptedStreamStep::Event(AiEvent::TextDelta(text(reply))),
                ],
                Arc::clone(&self.clock),
            )
        }

        fn send(&self, request: SendChatRequest) -> SendChatOutcome {
            self.queue
                .set_next_acquisition(ChatQueueAcquisition::Acquired {
                    preempted_background: BackgroundPreemption::NoneRunning,
                });
            let mut sink = CollectingChatSink::default();
            run(SendChatMessage::new(
                &self.provider,
                &self.repo,
                &self.ledger,
                &self.queue,
                self.clock.as_ref(),
            )
            .execute(request, &mut sink, &ScriptedStopSignal::always_active()))
        }
    }

    const BLOCK: &str =
        "> [인용 출처: 내 현황 › 보유 종목]\n> 005930 삼성전자 12주\n> 리밸런싱 계획 메모\n\n";

    fn holdings() -> ChatQuotes {
        quotes(&[(
            "내 현황 › 보유 종목",
            "005930 삼성전자 12주\n리밸런싱 계획 메모",
        )])
    }

    #[test]
    fn quotes_reach_the_analysis_prompt_as_a_labelled_block_and_never_the_stored_user_sentence() {
        let harness = Harness::new();
        harness.provider.script_run().push(Ok(harness.stream("답")));
        let outcome = harness.send(request("t1", "이 종목 어때?", holdings()));
        let SendChatOutcome::Completed(_) = outcome else {
            panic!("완료 기대: {outcome:?}");
        };
        let Some(AiProviderCall::Run(spec)) = harness.provider.calls().into_iter().next() else {
            panic!("Run 호출 기대");
        };
        let RunInput::Analysis(prompt) = spec.input() else {
            panic!("분석 실행 기대");
        };
        assert_eq!(
            prompt.as_str(),
            format!(
                "[screen_context:symbol=005930,market=KR]\n[answer_mode:short]\n{BLOCK}이 종목 어때?"
            ),
            "인용 줄의 '계획'은 답 모양을 바꾸지 않는다"
        );
        let session = ChatSessionId::try_new("session-1").expect("세션");
        let stored = run(harness
            .repo
            .load_user_message(&session, &UserMessageId::try_new("msg-t1").expect("메시지")))
        .expect("조회")
        .expect("사용자 메시지");
        assert_eq!(
            stored.text().as_untrusted_str(),
            "이 종목 어때?",
            "웹 조사에 넘어가는 저장 원문에는 인용이 없다"
        );
        let record = harness.repo.stored_session(&session).expect("세션");
        let entry = record.entries().first().expect("사용자 항목");
        assert_eq!(entry.quotes(), &holdings(), "인용은 항목 옆에 따로 저장");
        match entry.content() {
            StoredChatContent::User(message) => {
                assert_eq!(message.text().as_untrusted_str(), "이 종목 어때?");
            }
            StoredChatContent::Assistant(_) => panic!("사용자 항목 기대"),
        }
        assert_eq!(
            record
                .summary()
                .title()
                .map(UntrustedText::as_untrusted_str),
            Some("이 종목 어때?"),
            "대화 제목도 직접 쓴 문장만 쓴다"
        );
    }

    #[test]
    fn a_later_turn_replays_earlier_quotes_and_sends_the_new_ones_with_the_message() {
        let harness = Harness::new();
        harness
            .provider
            .script_run()
            .push(Ok(harness.stream("첫 답")));
        harness
            .provider
            .script_resume()
            .push(Ok(harness.stream("둘째 답")));
        let _first = harness.send(request("t1", "이 종목 어때?", holdings()));
        let outcome = harness.send(request(
            "t2",
            "그럼 이건?",
            quotes(&[("브리핑", "장 전 브리핑 b-7")]),
        ));
        let SendChatOutcome::Completed(_) = outcome else {
            panic!("완료 기대: {outcome:?}");
        };
        let calls = harness.provider.calls();
        let Some(AiProviderCall::Resume {
            history, message, ..
        }) = calls.get(1)
        else {
            panic!("둘째 호출은 resume");
        };
        assert_eq!(
            history.messages()[0].text().as_untrusted_str(),
            format!("{BLOCK}이 종목 어때?"),
            "지난 질문은 인용과 함께 다시 들어간다"
        );
        assert_eq!(history.messages()[1].text().as_untrusted_str(), "첫 답");
        assert_eq!(
            message.as_untrusted_str(),
            "> [인용 출처: 브리핑]\n> 장 전 브리핑 b-7\n\n그럼 이건?"
        );
    }

    #[test]
    fn quotes_without_a_typed_question_are_rejected_before_anything_is_stored() {
        let harness = Harness::new();
        let outcome = harness.send(request("t1", "  \n ", holdings()));
        match outcome {
            SendChatOutcome::Failed { reason, .. } => {
                assert_eq!(reason, ChatFailureReason::EmptyMessage);
            }
            SendChatOutcome::Completed(_)
            | SendChatOutcome::Cancelled(_)
            | SendChatOutcome::Interrupted(_)
            | SendChatOutcome::RateLimited { .. } => panic!("실패 기대: {outcome:?}"),
        }
        assert!(harness.provider.calls().is_empty(), "AI 호출 없음");
        let session = ChatSessionId::try_new("session-1").expect("세션");
        assert!(harness.repo.stored_session(&session).is_none(), "저장 없음");
    }
}
