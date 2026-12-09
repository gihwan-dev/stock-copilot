#[cfg(test)]
mod tests {
    use application::{
        AiEvent, AiEventStream, AiProvider, AiRunId, AiUsage, BackgroundPreemption, ChatChunk,
        ChatChunkSink, ChatExecutionMode, ChatHistory, ChatModelConfig, ChatQueueAcquisition,
        ChatQueuePort, ChatRepository, ChatRunLedger, ChatRunLedgerEntry, ChatSequence,
        ChatSessionId, ChatSessionRecord, ChatSessionSummary, ChatSignalState, ChatSinkClosed,
        ChatStopSignal, ChatTurnId, ChatTurnIdentity, Clock, InformationError, IsolationCheck,
        McpConnectionState, ModelSelection, PrewarmChat, PrewarmChatOutcome, ReasoningEffort,
        RecordOutcome, ResetTime, RunKind, RunSpec, SendChatMessage, SendChatOutcome,
        SendChatRequest, SendWarmChatMessage, StoredChatEntry, StoredUserMessage, SystemPortError,
        UserMessageId, WarmChatId, WarmChatProbe, WarmChatRequest, WarmChatRuntime,
        WarmChatSession, WriteCompleted,
    };
    use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds, UntrustedText};
    use std::collections::{BTreeMap, VecDeque};
    use std::future::Future;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, RwLock};
    use std::task::{Context, Poll, Waker};

    fn run<F: Future>(future: F) -> F::Output {
        let mut pinned = std::pin::pin!(future);
        match pinned
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(value) => value,
            Poll::Pending => panic!("immediate future"),
        }
    }

    fn ts(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0_u32),
            OffsetSeconds::new(0_i32),
        )
        .expect("timestamp")
    }

    fn text(raw: &str) -> UntrustedText {
        UntrustedText::try_new(raw).expect("untrusted text")
    }

    fn entry_count(entries: &[StoredChatEntry]) -> ChatSequence {
        let count = u64::try_from(entries.len()).expect("entry count fits in u64");
        ChatSequence::new(count)
    }

    struct FixedClock(Timestamp);
    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            self.0
        }
    }

    struct MemoryStream(VecDeque<AiEvent>);
    impl AiEventStream for MemoryStream {
        fn next(
            &mut self,
        ) -> impl Future<Output = Result<Option<AiEvent>, InformationError>> + Send {
            std::future::ready(Ok(self.0.pop_front()))
        }
    }

    #[derive(Default)]
    struct ColdProvider {
        run_calls: AtomicUsize,
        resume_calls: AtomicUsize,
    }

    impl AiProvider for ColdProvider {
        type Stream = MemoryStream;

        fn run(
            &self,
            _spec: RunSpec,
        ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
            self.run_calls.fetch_add(1_usize, Ordering::SeqCst);
            std::future::ready(Ok(MemoryStream(VecDeque::from([
                AiEvent::IsolationChecked(IsolationCheck::Passed),
                AiEvent::TextDelta(text("cold run fallback")),
            ]))))
        }

        fn resume(
            &self,
            _spec: RunSpec,
            _history: ChatHistory,
            _message: UntrustedText,
        ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
            self.resume_calls.fetch_add(1_usize, Ordering::SeqCst);
            std::future::ready(Ok(MemoryStream(VecDeque::from([
                AiEvent::IsolationChecked(IsolationCheck::Passed),
                AiEvent::TextDelta(text("cold resume fallback")),
            ]))))
        }

        fn usage(&self) -> impl Future<Output = Result<AiUsage, InformationError>> + Send {
            std::future::ready(Ok(AiUsage::Unknown))
        }

        fn interrupt(
            &self,
            _run: &AiRunId,
        ) -> impl Future<Output = Result<(), InformationError>> + Send {
            std::future::ready(Ok(()))
        }

        fn verify_isolation(
            &self,
            _kind: RunKind,
        ) -> impl Future<Output = Result<IsolationCheck, InformationError>> + Send {
            std::future::ready(Ok(IsolationCheck::Passed))
        }
    }

    #[derive(Default)]
    struct FailingSendWarmRuntime {
        ready: RwLock<Option<WarmChatSession>>,
        discarded: RwLock<Vec<WarmChatId>>,
    }

    impl WarmChatRuntime for FailingSendWarmRuntime {
        type Stream = MemoryStream;
        type TurnGuard = ();

        fn prewarm(
            &self,
            request: WarmChatRequest,
        ) -> impl Future<Output = Result<WarmChatProbe, InformationError>> + Send {
            std::future::ready(Ok(WarmChatProbe::new(
                WarmChatId::try_new("warm-broken-1").expect("id"),
                RunKind::Analysis,
                IsolationCheck::Passed,
                McpConnectionState::Connected,
                ChatModelConfig {
                    model: request.model().clone(),
                    effort: request.effort(),
                },
            )))
        }

        fn store_ready(
            &self,
            session: WarmChatSession,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            *self.ready.write().expect("lock") = Some(session);
            std::future::ready(Ok(WriteCompleted))
        }

        fn take_ready(
            &self,
        ) -> impl Future<Output = Result<Option<WarmChatSession>, SystemPortError>> + Send {
            std::future::ready(Ok(self.ready.write().expect("lock").take()))
        }

        fn send_on_warm(
            &self,
            _session: WarmChatSession,
            _spec: RunSpec,
            _history: ChatHistory,
            _message: UntrustedText,
        ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
            std::future::ready(Err(InformationError::Unavailable(ResetTime::NotProvided)))
        }

        fn discard(
            &self,
            id: &WarmChatId,
        ) -> impl Future<Output = Result<(), InformationError>> + Send {
            self.discarded.write().expect("lock").push(id.clone());
            std::future::ready(Ok(()))
        }

        fn begin_turn(&self) -> Self::TurnGuard {}
    }

    struct StoredSession {
        id: ChatSessionId,
        created: Timestamp,
        entries: Vec<StoredChatEntry>,
    }

    #[derive(Default)]
    struct SimpleRepo {
        sessions: RwLock<BTreeMap<String, StoredSession>>,
    }

    impl ChatRepository for SimpleRepo {
        fn ensure_session(
            &self,
            session: &ChatSessionId,
            now: Timestamp,
        ) -> impl Future<Output = Result<ChatSessionRecord, SystemPortError>> + Send {
            let mut map = self.sessions.write().expect("lock");
            let entry = map
                .entry(session.as_str().to_owned())
                .or_insert_with(|| StoredSession {
                    id: session.clone(),
                    created: now,
                    entries: Vec::new(),
                });
            let record = ChatSessionRecord::new(
                ChatSessionSummary::new(
                    entry.id.clone(),
                    entry.created,
                    now,
                    entry_count(&entry.entries),
                ),
                entry.entries.clone(),
            );
            std::future::ready(Ok(record))
        }

        fn append_entry(
            &self,
            session: &ChatSessionId,
            entry: &StoredChatEntry,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            let mut map = self.sessions.write().expect("lock");
            if let Some(stored) = map.get_mut(session.as_str()) {
                stored.entries.push(entry.clone());
            }
            std::future::ready(Ok(WriteCompleted))
        }

        fn load_session(
            &self,
            session: &ChatSessionId,
        ) -> impl Future<Output = Result<Option<ChatSessionRecord>, SystemPortError>> + Send
        {
            let loaded = self
                .sessions
                .read()
                .expect("lock")
                .get(session.as_str())
                .map(|stored| {
                    ChatSessionRecord::new(
                        ChatSessionSummary::new(
                            stored.id.clone(),
                            stored.created,
                            stored.created,
                            entry_count(&stored.entries),
                        ),
                        stored.entries.clone(),
                    )
                });
            std::future::ready(Ok(loaded))
        }

        fn list_sessions(
            &self,
        ) -> impl Future<Output = Result<Vec<ChatSessionSummary>, SystemPortError>> + Send {
            let list = self
                .sessions
                .read()
                .expect("lock")
                .values()
                .map(|stored| {
                    ChatSessionSummary::new(
                        stored.id.clone(),
                        stored.created,
                        stored.created,
                        entry_count(&stored.entries),
                    )
                })
                .collect();
            std::future::ready(Ok(list))
        }

        fn load_user_message(
            &self,
            _session: &ChatSessionId,
            _message_id: &UserMessageId,
        ) -> impl Future<Output = Result<Option<StoredUserMessage>, SystemPortError>> + Send
        {
            std::future::ready(Ok(None))
        }
    }

    #[derive(Default)]
    struct SimpleLedger;
    impl ChatRunLedger for SimpleLedger {
        fn record_chat_run(
            &self,
            _entry: &ChatRunLedgerEntry,
        ) -> impl Future<Output = Result<RecordOutcome, SystemPortError>> + Send {
            std::future::ready(Ok(RecordOutcome::Recorded))
        }
    }

    #[derive(Default)]
    struct SimpleQueue;
    impl ChatQueuePort for SimpleQueue {
        fn acquire_chat(
            &self,
            _run_id: &AiRunId,
        ) -> impl Future<Output = Result<ChatQueueAcquisition, SystemPortError>> + Send {
            std::future::ready(Ok(ChatQueueAcquisition::Acquired {
                preempted_background: BackgroundPreemption::NoneRunning,
            }))
        }

        fn release_chat(
            &self,
            _run_id: &AiRunId,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            std::future::ready(Ok(WriteCompleted))
        }
    }

    #[derive(Default)]
    struct Sink(Vec<ChatChunk>);
    impl ChatChunkSink for Sink {
        fn send(
            &mut self,
            chunk: ChatChunk,
        ) -> impl Future<Output = Result<(), ChatSinkClosed>> + Send {
            self.0.push(chunk);
            std::future::ready(Ok(()))
        }
    }

    struct ActiveStop;
    impl ChatStopSignal for ActiveStop {
        fn state(&self) -> ChatSignalState {
            ChatSignalState::Active
        }
    }

    fn default_config() -> ChatModelConfig {
        ChatModelConfig {
            model: ModelSelection::Default,
            effort: ReasoningEffort::Default,
        }
    }

    fn turn_request(turn: &str, run_id: &str, msg_id: &str, body: &str) -> SendChatRequest {
        SendChatRequest::new(
            ChatTurnIdentity {
                session: ChatSessionId::try_new("sess-fallback").expect("sess"),
                turn: ChatTurnId::try_new(turn).expect("turn"),
                run: AiRunId::try_new(run_id).expect("run"),
            },
            UserMessageId::try_new(msg_id).expect("msg"),
            text(body),
            None,
            default_config(),
        )
    }

    fn stage_broken_warm(warm: &FailingSendWarmRuntime, clock: &FixedClock, id: &str) {
        let prewarmed = run(PrewarmChat::new(warm, clock).execute(WarmChatRequest::new(
            AiRunId::try_new(id).expect("id"),
            default_config(),
        )));
        let PrewarmChatOutcome::Ready(_) = prewarmed else {
            panic!("expected ready prewarm");
        };
    }

    #[test]
    fn send_on_warm_error_discards_slot_and_falls_back_to_cold_run_and_resume() {
        let clock = FixedClock(ts(1_700_000_000_i64));
        let provider = ColdProvider::default();
        let warm = Arc::new(FailingSendWarmRuntime::default());
        let repo = SimpleRepo::default();
        let ledger = SimpleLedger;
        let queue = SimpleQueue;

        stage_broken_warm(warm.as_ref(), &clock, "pw-1");
        let sender = SendChatMessage::new(&provider, &repo, &ledger, &queue, &clock);
        let use_case = SendWarmChatMessage::with_default_max_age(sender, warm.as_ref());
        let mut sink = Sink::default();
        let first_out = run(use_case.execute(
            turn_request("turn-1", "run-1", "msg-1", "첫 질문"),
            &mut sink,
            &ActiveStop,
        ));
        let SendChatOutcome::Completed(first_summary) = first_out else {
            panic!("expected cold fallback completion: {first_out:?}");
        };
        assert_eq!(first_summary.mode(), ChatExecutionMode::FreshAnalysis);
        assert_eq!(provider.run_calls.load(Ordering::SeqCst), 1_usize);
        assert_eq!(
            warm.discarded.read().expect("lock").as_slice(),
            &[WarmChatId::try_new("warm-broken-1").expect("id")]
        );

        stage_broken_warm(warm.as_ref(), &clock, "pw-2");
        let mut sink_two = Sink::default();
        let second_out = run(use_case.execute(
            turn_request("turn-2", "run-2", "msg-2", "이어지는 질문"),
            &mut sink_two,
            &ActiveStop,
        ));
        let SendChatOutcome::Completed(second_summary) = second_out else {
            panic!("expected cold resume fallback completion: {second_out:?}");
        };
        assert_eq!(second_summary.mode(), ChatExecutionMode::ResumedFromHistory);
        assert_eq!(provider.resume_calls.load(Ordering::SeqCst), 1_usize);
        assert_eq!(warm.discarded.read().expect("lock").len(), 2_usize);
    }
}
