#[cfg(test)]
mod tests {
    use application::{
        AiProvider, AiRunId, AiUsage, ChatHistory, ChatRepository, ChatSequence, ChatSessionId,
        ChatSignalState, ChatTurnId, ChatTurnStatus, ChatWebResearch, ChatWebResearchFailure,
        ChatWebResearchRequest, InformationError, IsolationCheck, ModelSelection, ReasoningEffort,
        RunKind, RunSpec, StoredChatContent, StoredChatEntry, StoredUserMessage, UserMessageId,
    };
    use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds, UntrustedText};
    use std::{
        future::{Future, pending, ready},
        sync::mpsc,
        task::{Context, Poll, Waker},
    };
    use testkit_ports::{
        SteppedClock,
        chat_fakes::{
            MemoryChatRepository, MemoryChatRunLedger, ScriptedAiEventStream, ScriptedStopSignal,
        },
        memory::MemoryReply,
        system_fakes::MemoryAuditLog,
    };

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각")
    }

    fn settle<F: Future>(future: F) -> F::Output {
        let mut pinned = std::pin::pin!(future);
        match pinned
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(value) => value,
            Poll::Pending => panic!("즉시 완료"),
        }
    }

    struct NeverStarts(mpsc::Sender<String>);

    impl AiProvider for NeverStarts {
        type Stream = ScriptedAiEventStream;

        fn run(
            &self,
            _spec: RunSpec,
        ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
            pending()
        }

        fn resume(
            &self,
            _spec: RunSpec,
            _history: ChatHistory,
            _message: UntrustedText,
        ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
            pending()
        }

        fn usage(&self) -> impl Future<Output = Result<AiUsage, InformationError>> + Send {
            ready(Ok(AiUsage::Unknown))
        }

        fn interrupt(
            &self,
            run: &AiRunId,
        ) -> impl Future<Output = Result<(), InformationError>> + Send {
            let _sent = self.0.send(String::from(run.as_str()));
            ready(Ok(()))
        }

        fn verify_isolation(
            &self,
            _kind: RunKind,
        ) -> impl Future<Output = Result<IsolationCheck, InformationError>> + Send {
            ready(Ok(IsolationCheck::Passed))
        }
    }

    fn seeded() -> MemoryChatRepository {
        let session = ChatSessionId::try_new("session-1").expect("세션");
        let repo = MemoryChatRepository::default();
        let _record = settle(repo.ensure_session(&session, at(1_000))).expect("세션");
        let _entry = settle(repo.append_entry(
            &session,
            &StoredChatEntry::new(
                ChatSequence::new(1),
                at(1_000),
                ChatTurnId::try_new("turn-1").expect("턴"),
                StoredChatContent::User(StoredUserMessage::from_store_result(
                    UserMessageId::try_new("msg-1").expect("메시지"),
                    UntrustedText::try_new("실적 발표 반응 찾아봐 줘").expect("글"),
                )),
            ),
        ))
        .expect("저장");
        repo
    }

    #[test]
    fn a_stop_while_the_collection_run_has_not_started_ends_the_wait_and_interrupts_it() {
        for (signal, failure, status) in [
            (
                ChatSignalState::Cancelled,
                ChatWebResearchFailure::Cancelled,
                ChatTurnStatus::Cancelled,
            ),
            (
                ChatSignalState::Interrupted,
                ChatWebResearchFailure::Interrupted,
                ChatTurnStatus::Interrupted,
            ),
        ] {
            let (interrupted_tx, interrupted) = mpsc::channel();
            let provider = NeverStarts(interrupted_tx);
            let repo = seeded();
            let ledger = MemoryChatRunLedger::default();
            let audit = MemoryAuditLog::default();
            audit.script_append().push(MemoryReply::Memory);
            let clock = SteppedClock::new(at(2_000));
            let request = ChatWebResearchRequest::new(
                ChatSessionId::try_new("session-1").expect("세션"),
                ChatTurnId::try_new("turn-1").expect("턴"),
                AiRunId::try_new("collect-1").expect("실행"),
                ModelSelection::Default,
                ReasoningEffort::Low,
            );
            let stop = ScriptedStopSignal::always_active();
            let research = ChatWebResearch::new(&provider, &repo, &ledger, &audit, &clock);
            let mut waiting = std::pin::pin!(research.execute(&request, &stop));
            let mut context = Context::from_waker(Waker::noop());
            assert!(
                waiting.as_mut().poll(&mut context).is_pending(),
                "멈춤이 없으면 시작을 기다린다"
            );
            assert_eq!(interrupted.try_iter().count(), 0_usize);
            stop.set_state(signal);
            match waiting.as_mut().poll(&mut context) {
                Poll::Ready(outcome) => assert_eq!(outcome.map(|_found| ()), Err(failure)),
                Poll::Pending => panic!("멈춤을 보고 끝나야 한다"),
            }
            assert_eq!(
                interrupted.try_iter().collect::<Vec<_>>(),
                vec![String::from("collect-1")]
            );
            assert_eq!(
                ledger
                    .entries()
                    .iter()
                    .map(application::ChatRunLedgerEntry::status)
                    .collect::<Vec<_>>(),
                vec![status]
            );
        }
    }
}
