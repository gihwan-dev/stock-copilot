use application::{
    ChatChunk, ChatChunkSink, ChatRepository, ChatSessionId, ChatSessionRecord, ChatSessionSummary,
    ChatSignalState, ChatSinkClosed, ChatStopSignal, ClassifiedError, Clock, SendChatMessage,
    SendChatOutcome, SendChatRequest, SendWarmChatMessage, SystemPortError,
};
use std::collections::BTreeMap;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use tauri::async_runtime::Mutex;

use crate::ports::{PortTypes, Ports};

use super::chat_dto::{
    ActiveChatTurnDto, ActiveTurnStateDto, CancelChatTurnRequest, CancelChatTurnResponse,
    CancelOutcomeDto, ChatChunkDto, ChatChunkEvent, ChatSessionItemDto, GetChatHistoryRequest,
    GetChatHistoryResponse, ResubscribeChatTurnRequest, ResubscribeChatTurnResponse,
    SendChatMessageRequest, SendChatMessageResponse, chunk_to_dto, into_domain_request,
    number_check_dto, outcome_to_response, session_entries_to_dto,
};
use super::error::{IpcError, IpcErrorKind};

pub type ChunkDelivery =
    Arc<dyn Fn(ChatChunkEvent) -> Result<(), ChatSinkClosed> + Send + Sync + 'static>;
type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Default)]
pub struct TurnStopSignal {
    state: AtomicU8,
}

impl TurnStopSignal {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: AtomicU8::new(0),
        }
    }

    pub fn cancel(&self) {
        self.state.store(1, Ordering::SeqCst);
    }
}

impl ChatStopSignal for TurnStopSignal {
    fn state(&self) -> ChatSignalState {
        match self.state.load(Ordering::SeqCst) {
            0 => ChatSignalState::Active,
            1 => ChatSignalState::Cancelled,
            _ => ChatSignalState::Interrupted,
        }
    }
}

struct TurnStreamState {
    session_id: String,
    turn_id: String,
    state: ActiveTurnStateDto,
    next_sequence: u32,
    chunks: Vec<ChatChunkEvent>,
    subscribers: Vec<ChunkDelivery>,
    stop: Arc<TurnStopSignal>,
}

#[derive(Default)]
pub struct ChatStreamHub {
    turns: Mutex<BTreeMap<String, TurnStreamState>>,
    latest_by_session: Mutex<BTreeMap<String, String>>,
}

impl fmt::Debug for ChatStreamHub {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ChatStreamHub(<redacted>)")
    }
}

impl ChatStreamHub {
    pub(super) async fn start_turn(
        &self,
        session_id: String,
        turn_id: String,
        initial_subscriber: ChunkDelivery,
    ) -> Result<Arc<TurnStopSignal>, IpcError> {
        let stop = Arc::new(TurnStopSignal::new());
        let entry = TurnStreamState {
            session_id: session_id.clone(),
            turn_id: turn_id.clone(),
            state: ActiveTurnStateDto::Running,
            next_sequence: 1,
            chunks: Vec::new(),
            subscribers: vec![initial_subscriber],
            stop: Arc::clone(&stop),
        };
        let mut turns = self.turns.lock().await;
        let std::collections::btree_map::Entry::Vacant(slot) = turns.entry(turn_id.clone()) else {
            return Err(IpcError {
                kind: IpcErrorKind::UserFixable,
            });
        };
        slot.insert(entry);
        self.latest_by_session
            .lock()
            .await
            .insert(session_id, turn_id);
        Ok(stop)
    }

    pub async fn publish(&self, turn_id: &str, chunk: &ChatChunk) {
        if let Some(check) = number_check_dto(chunk) {
            self.publish_dto(turn_id, check, ChunkEnd::Continuing).await;
        }
        let end = if is_terminal_chunk(chunk) {
            ChunkEnd::Terminal
        } else {
            ChunkEnd::Continuing
        };
        self.publish_dto(turn_id, chunk_to_dto(chunk), end).await;
    }

    async fn publish_dto(&self, turn_id: &str, dto: ChatChunkDto, end: ChunkEnd) {
        let mut guard = self.turns.lock().await;
        let Some(turn) = guard.get_mut(turn_id) else {
            return;
        };
        let sequence = turn.next_sequence;
        turn.next_sequence = sequence.saturating_add(1);
        let event = ChatChunkEvent {
            sequence,
            turn_id: turn.turn_id.clone(),
            chunk: dto,
        };
        turn.chunks.push(event.clone());
        if end == ChunkEnd::Terminal {
            turn.state = ActiveTurnStateDto::Finished;
        }
        turn.subscribers
            .retain(|subscriber| subscriber(event.clone()).is_ok());
    }

    pub async fn mark_finished(&self, turn_id: &str) {
        let mut guard = self.turns.lock().await;
        if let Some(turn) = guard.get_mut(turn_id) {
            turn.state = ActiveTurnStateDto::Finished;
        }
    }

    pub async fn active_turn_for_session(&self, session_id: &str) -> Option<ActiveChatTurnDto> {
        let latest = self
            .latest_by_session
            .lock()
            .await
            .get(session_id)
            .cloned()?;
        let guard = self.turns.lock().await;
        let turn = guard.get(&latest)?;
        if turn.session_id != session_id {
            return None;
        }
        let last_sequence = turn.next_sequence.saturating_sub(1);
        Some(ActiveChatTurnDto {
            turn_id: turn.turn_id.clone(),
            last_sequence,
            state: turn.state,
        })
    }

    pub async fn resubscribe(
        &self,
        turn_id: &str,
        after_sequence: u32,
        subscriber: ChunkDelivery,
    ) -> Result<ResubscribeChatTurnResponse, IpcError> {
        let mut guard = self.turns.lock().await;
        let Some(turn) = guard.get_mut(turn_id) else {
            return Err(IpcError {
                kind: IpcErrorKind::NoData,
            });
        };
        let mut replayed: u32 = 0;
        let mut open = true;
        for event in turn
            .chunks
            .iter()
            .filter(|event| event.sequence > after_sequence)
        {
            if subscriber(event.clone()).is_err() {
                open = false;
                break;
            }
            replayed = replayed.saturating_add(1);
        }
        if open && turn.state == ActiveTurnStateDto::Running {
            turn.subscribers.push(subscriber);
        }
        Ok(ResubscribeChatTurnResponse {
            turn_id: turn.turn_id.clone(),
            replayed_count: replayed,
            state: turn.state,
        })
    }

    pub async fn cancel(&self, turn_id: &str) -> CancelChatTurnResponse {
        let guard = self.turns.lock().await;
        let outcome = match guard.get(turn_id) {
            Some(turn) if turn.state == ActiveTurnStateDto::Running => {
                turn.stop.cancel();
                CancelOutcomeDto::Signaled
            }
            Some(_) | None => CancelOutcomeDto::NotRunning,
        };
        CancelChatTurnResponse {
            turn_id: turn_id.to_owned(),
            outcome,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChunkEnd {
    Terminal,
    Continuing,
}

const fn is_terminal_chunk(chunk: &ChatChunk) -> bool {
    match chunk {
        ChatChunk::TextDelta(_)
        | ChatChunk::ToolCallStarted { .. }
        | ChatChunk::ToolCallFinished { .. }
        | ChatChunk::Card(_)
        | ChatChunk::Sources(_) => false,
        ChatChunk::Done(_)
        | ChatChunk::Cancelled
        | ChatChunk::Interrupted
        | ChatChunk::RateLimited { .. }
        | ChatChunk::Failed(_) => true,
    }
}

pub struct HubChunkSink {
    turn_id: String,
    hub: Arc<ChatStreamHub>,
}

impl fmt::Debug for HubChunkSink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HubChunkSink")
            .field("turn_id", &self.turn_id)
            .finish_non_exhaustive()
    }
}

impl HubChunkSink {
    #[must_use]
    pub const fn new(turn_id: String, hub: Arc<ChatStreamHub>) -> Self {
        Self { turn_id, hub }
    }
}

impl ChatChunkSink for HubChunkSink {
    async fn send(&mut self, chunk: ChatChunk) -> Result<(), ChatSinkClosed> {
        self.hub.publish(&self.turn_id, &chunk).await;
        Ok(())
    }
}

pub trait ChatBackend: Send + Sync {
    fn sessions(&self) -> BoxFuture<'_, Result<Vec<ChatSessionSummary>, SystemPortError>>;
    fn create(
        &self,
        session: ChatSessionId,
    ) -> BoxFuture<'_, Result<ChatSessionRecord, SystemPortError>>;

    fn send_turn(
        &self,
        request: SendChatRequest,
        sink: HubChunkSink,
        stop: Arc<TurnStopSignal>,
    ) -> BoxFuture<'_, SendChatOutcome>;

    fn load_session(
        &self,
        session_id: ChatSessionId,
    ) -> BoxFuture<'_, Result<Option<ChatSessionRecord>, SystemPortError>>;
}

pub struct PortsChatBackend<P: PortTypes> {
    ai_provider: Arc<P::AiProvider>,
    chat_repository: Arc<P::ChatRepository>,
    chat_ledger: Arc<P::ChatRunLedger>,
    chat_queue: Arc<P::ChatQueuePort>,
    warm_chat: Arc<P::WarmChatRuntime>,
    clock: Arc<P::Clock>,
}

impl<P: PortTypes> fmt::Debug for PortsChatBackend<P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PortsChatBackend(<redacted>)")
    }
}

impl<P: PortTypes> PortsChatBackend<P> {
    #[must_use]
    pub fn from_ports(ports: &Ports<P>) -> Self {
        Self {
            ai_provider: Arc::clone(&ports.ai_provider),
            chat_repository: Arc::clone(&ports.chat_repository),
            chat_ledger: Arc::clone(&ports.chat_ledger),
            chat_queue: Arc::clone(&ports.chat_queue),
            warm_chat: Arc::clone(&ports.warm_chat),
            clock: Arc::clone(&ports.clock),
        }
    }
}

impl<P: PortTypes> ChatBackend for PortsChatBackend<P> {
    fn sessions(&self) -> BoxFuture<'_, Result<Vec<ChatSessionSummary>, SystemPortError>> {
        Box::pin(self.chat_repository.list_sessions())
    }

    fn create(
        &self,
        session: ChatSessionId,
    ) -> BoxFuture<'_, Result<ChatSessionRecord, SystemPortError>> {
        Box::pin(async move {
            self.chat_repository
                .ensure_session(&session, self.clock.now())
                .await
        })
    }

    fn send_turn(
        &self,
        request: SendChatRequest,
        mut sink: HubChunkSink,
        stop: Arc<TurnStopSignal>,
    ) -> BoxFuture<'_, SendChatOutcome> {
        Box::pin(async move {
            let sender = SendChatMessage::new(
                self.ai_provider.as_ref(),
                self.chat_repository.as_ref(),
                self.chat_ledger.as_ref(),
                self.chat_queue.as_ref(),
                self.clock.as_ref(),
            )
            .with_number_evidence(self.chat_ledger.as_ref())
            .with_diagnostics(&crate::diagnostics_log::GlobalDiagnostics);
            let use_case =
                SendWarmChatMessage::with_default_max_age(sender, self.warm_chat.as_ref());
            use_case.execute(request, &mut sink, stop.as_ref()).await
        })
    }

    fn load_session(
        &self,
        session_id: ChatSessionId,
    ) -> BoxFuture<'_, Result<Option<ChatSessionRecord>, SystemPortError>> {
        Box::pin(async move { self.chat_repository.load_session(&session_id).await })
    }
}

pub struct ChatIpcState {
    backend: Arc<dyn ChatBackend>,
    hub: Arc<ChatStreamHub>,
    turns: Option<crate::ai_runtime::ChatTurnBook>,
}

impl fmt::Debug for ChatIpcState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ChatIpcState(<redacted>)")
    }
}

impl ChatIpcState {
    #[must_use]
    pub fn from_ports<P: PortTypes>(ports: &Ports<P>) -> Self {
        Self {
            backend: Arc::new(PortsChatBackend::from_ports(ports)),
            hub: Arc::new(ChatStreamHub::default()),
            turns: None,
        }
    }

    #[must_use]
    pub fn with_turns(mut self, turns: Option<crate::ai_runtime::ChatTurnBook>) -> Self {
        self.turns = turns;
        self
    }

    #[must_use]
    pub fn hub(&self) -> Arc<ChatStreamHub> {
        Arc::clone(&self.hub)
    }

    pub async fn send_message(
        &self,
        request: SendChatMessageRequest,
        delivery: ChunkDelivery,
    ) -> Result<SendChatMessageResponse, IpcError> {
        let domain_request = into_domain_request(request)?;
        let session_id = domain_request.session_id().as_str().to_owned();
        let turn_id = domain_request.turn_id().as_str().to_owned();
        let stop = self
            .hub
            .start_turn(session_id, turn_id.clone(), delivery)
            .await?;
        let sink = HubChunkSink::new(turn_id.clone(), Arc::clone(&self.hub));
        let _turn = self.turns.as_ref().map(|book| {
            book.open(
                domain_request.run_id(),
                crate::ai_runtime::ChatTurnRef {
                    session: domain_request.session_id().clone(),
                    turn: domain_request.turn_id().clone(),
                },
            )
        });
        let outcome = self.backend.send_turn(domain_request, sink, stop).await;
        self.hub.mark_finished(&turn_id).await;
        Ok(outcome_to_response(&outcome))
    }

    pub async fn sessions(&self) -> Result<Vec<ChatSessionItemDto>, IpcError> {
        let mut sessions = self
            .backend
            .sessions()
            .await
            .map_err(|error| IpcError::from(error.class()))?;
        sessions.sort_by(|left, right| {
            right
                .updated_at()
                .cmp(&left.updated_at())
                .then_with(|| left.id().as_str().cmp(right.id().as_str()))
        });
        Ok(sessions.iter().map(ChatSessionItemDto::from).collect())
    }

    pub async fn create(
        &self,
        request: GetChatHistoryRequest,
    ) -> Result<ChatSessionItemDto, IpcError> {
        let session = ChatSessionId::try_new(&request.session_id).map_err(|_error| IpcError {
            kind: IpcErrorKind::Bug,
        })?;
        let record = self
            .backend
            .create(session)
            .await
            .map_err(|error| IpcError::from(error.class()))?;
        Ok(ChatSessionItemDto::from(record.summary()))
    }

    pub async fn get_history(
        &self,
        request: GetChatHistoryRequest,
    ) -> Result<GetChatHistoryResponse, IpcError> {
        let session_id =
            ChatSessionId::try_new(&request.session_id).map_err(|_error| IpcError {
                kind: IpcErrorKind::Bug,
            })?;
        let record = self
            .backend
            .load_session(session_id)
            .await
            .map_err(|error| IpcError::from(error.class()))?;
        let active_turn = self.hub.active_turn_for_session(&request.session_id).await;
        Ok(GetChatHistoryResponse {
            session_id: request.session_id,
            entries: session_entries_to_dto(record.as_ref()),
            active_turn,
        })
    }

    pub async fn resubscribe(
        &self,
        request: ResubscribeChatTurnRequest,
        delivery: ChunkDelivery,
    ) -> Result<ResubscribeChatTurnResponse, IpcError> {
        self.hub
            .resubscribe(&request.turn_id, request.after_sequence, delivery)
            .await
    }

    pub async fn cancel(
        &self,
        request: CancelChatTurnRequest,
    ) -> Result<CancelChatTurnResponse, IpcError> {
        Ok(self.hub.cancel(&request.turn_id).await)
    }
}

#[cfg(test)]
mod tests {
    use super::{ChatBackend, ChatStreamHub, HubChunkSink, PortsChatBackend, TurnStopSignal};
    use crate::ports::{PortTypes, Ports};
    use crate::unavailable::{Unavailable, UnavailableFeed};
    use application::{
        AiEvent, AiEventStream, AiProvider, AiRunId, AiUsage, ChatExecutionMode, ChatHistory,
        ChatModelConfig, ChatSessionId, ChatTurnId, ChatTurnIdentity, EventBusBuilder,
        InformationError, IsolationCheck, ModelSelection, ReasoningEffort, ResetTime, RunKind,
        RunSpec, SendChatOutcome, SendChatRequest, SystemPortError, UserMessageId, WarmChatId,
        WarmChatProbe, WarmChatRequest, WarmChatRuntime, WarmChatSession, WriteCompleted,
    };
    use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds, UntrustedText};
    use std::collections::VecDeque;
    use std::future::Future;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;
    use tokio::sync::Notify;

    struct GatedColdStream {
        events: VecDeque<AiEvent>,
        started: Arc<Notify>,
        release: Arc<Notify>,
    }

    impl AiEventStream for GatedColdStream {
        async fn next(&mut self) -> Result<Option<AiEvent>, InformationError> {
            if let Some(event) = self.events.pop_front() {
                return Ok(Some(event));
            }
            self.started.notify_one();
            self.release.notified().await;
            Ok(None)
        }
    }

    struct GatedColdProvider {
        started: Arc<Notify>,
        release: Arc<Notify>,
    }

    impl AiProvider for GatedColdProvider {
        type Stream = GatedColdStream;

        fn run(
            &self,
            _spec: RunSpec,
        ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
            std::future::ready(Ok(GatedColdStream {
                events: VecDeque::from([
                    AiEvent::IsolationChecked(IsolationCheck::Passed),
                    AiEvent::TextDelta(UntrustedText::try_new("콜드 응답").expect("text")),
                ]),
                started: Arc::clone(&self.started),
                release: Arc::clone(&self.release),
            }))
        }

        fn resume(
            &self,
            spec: RunSpec,
            _history: ChatHistory,
            _message: UntrustedText,
        ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
            self.run(spec)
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

    struct TrackingTurnGuard {
        active_turns: Arc<AtomicUsize>,
        finished_calls: Arc<AtomicUsize>,
    }

    impl Drop for TrackingTurnGuard {
        fn drop(&mut self) {
            let _prev = self.active_turns.fetch_sub(1_usize, Ordering::SeqCst);
            self.finished_calls.fetch_add(1_usize, Ordering::SeqCst);
        }
    }

    #[derive(Default)]
    struct TrackingWarmRuntime {
        active_turns: Arc<AtomicUsize>,
        started_calls: Arc<AtomicUsize>,
        finished_calls: Arc<AtomicUsize>,
    }

    impl WarmChatRuntime for TrackingWarmRuntime {
        type Stream = GatedColdStream;
        type TurnGuard = TrackingTurnGuard;

        fn prewarm(
            &self,
            _request: WarmChatRequest,
        ) -> impl Future<Output = Result<WarmChatProbe, InformationError>> + Send {
            std::future::ready(Err(InformationError::Unavailable(ResetTime::NotProvided)))
        }

        fn store_ready(
            &self,
            _session: WarmChatSession,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            std::future::ready(Ok(WriteCompleted))
        }

        fn take_ready(
            &self,
        ) -> impl Future<Output = Result<Option<WarmChatSession>, SystemPortError>> + Send {
            std::future::ready(Ok(None))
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
            _id: &WarmChatId,
        ) -> impl Future<Output = Result<(), InformationError>> + Send {
            std::future::ready(Ok(()))
        }

        fn begin_turn(&self) -> Self::TurnGuard {
            self.active_turns.fetch_add(1_usize, Ordering::SeqCst);
            self.started_calls.fetch_add(1_usize, Ordering::SeqCst);
            TrackingTurnGuard {
                active_turns: Arc::clone(&self.active_turns),
                finished_calls: Arc::clone(&self.finished_calls),
            }
        }
    }

    #[derive(Debug)]
    struct GatedHubPorts;

    impl PortTypes for GatedHubPorts {
        type BrokerRead = testkit_ports::scripted::ScriptedBrokerRead;
        type MarketInfo = Unavailable;
        type MacroSeries = Unavailable;
        type NewsFeed = UnavailableFeed;
        type Fundamentals = Unavailable;
        type AiProvider = GatedColdProvider;
        type ChatRepository = testkit_ports::chat_fakes::MemoryChatRepository;
        type ChatRunLedger = testkit_ports::chat_fakes::MemoryChatRunLedger;
        type ChatQueuePort = testkit_ports::chat_fakes::ScriptedChatQueue;
        type WarmChatRuntime = TrackingWarmRuntime;
        type AiJobQueue = scheduler::DisabledAiJobQueue;
        type PortfolioRepository = testkit_ports::memory::MemoryPortfolioRepository;
        type TransactionRepository = Unavailable;
        type MarketDataRepository = Unavailable;
        type NewsRepository = Unavailable;
        type ThesisRepository = Unavailable;
        type EstimateRepository = Unavailable;
        type SignalRepository = Unavailable;
        type ProposalRepository = Unavailable;
        type ValuationRepository = Unavailable;
        type SettingsRepository = testkit_ports::memory::MemorySettingsRepository;
        type AuditLog = Unavailable;
        type SecretStore = testkit_ports::system_fakes::MemorySecretStore;
        type Clock = testkit_ports::SteppedClock;
        type Notifier = Unavailable;
        type UserPresence = testkit_ports::ScriptedPresence;
    }

    fn build_ports(
        started: Arc<Notify>,
        release: Arc<Notify>,
        warm_chat: Arc<TrackingWarmRuntime>,
    ) -> Ports<GatedHubPorts> {
        let now = Timestamp::from_parts(
            UnixSeconds::new(1_700_000_000_i64),
            Nanosecond::new(0_u32),
            OffsetSeconds::new(0_i32),
        )
        .expect("timestamp");
        Ports {
            broker_read: Arc::new(testkit_ports::scripted::ScriptedBrokerRead::default()),
            market_info: Arc::new(Unavailable),
            macro_series: Arc::new(Unavailable),
            news_feeds: Vec::new(),
            fundamentals: Arc::new(Unavailable),
            ai_provider: Arc::new(GatedColdProvider { started, release }),
            chat_repository: Arc::new(testkit_ports::chat_fakes::MemoryChatRepository::default()),
            chat_ledger: Arc::new(testkit_ports::chat_fakes::MemoryChatRunLedger::default()),
            chat_queue: Arc::new(testkit_ports::chat_fakes::ScriptedChatQueue::default()),
            warm_chat,
            ai_jobs: Arc::new(scheduler::DisabledAiJobQueue),
            portfolios: Arc::new(testkit_ports::memory::MemoryPortfolioRepository::default()),
            transactions: Arc::new(Unavailable),
            market_data: Arc::new(Unavailable),
            news: Arc::new(Unavailable),
            theses: Arc::new(Unavailable),
            estimates: Arc::new(Unavailable),
            signals: Arc::new(Unavailable),
            proposals: Arc::new(Unavailable),
            valuations: Arc::new(Unavailable),
            settings: Arc::new(testkit_ports::memory::MemorySettingsRepository::default()),
            audit: Arc::new(Unavailable),
            secrets: Arc::new(testkit_ports::system_fakes::MemorySecretStore::default()),
            clock: Arc::new(testkit_ports::SteppedClock::new(now)),
            notifier: Arc::new(Unavailable),
            presence: Arc::new(testkit_ports::ScriptedPresence::new([], [])),
            events: Arc::new(EventBusBuilder::default().build()),
            saved_accounts: crate::broker_link::AccountSlot::default(),
            database: Arc::new(crate::database::DatabaseFactory(Box::new(|_path, _key| {
                Err(SystemPortError::new(
                    application::SystemPort::Repository,
                    application::SystemFailure::InvalidData,
                ))
            }))),
        }
    }

    fn chat_request(turn: &str, run: &str, msg: &str) -> SendChatRequest {
        SendChatRequest::new(
            ChatTurnIdentity {
                session: ChatSessionId::try_new("hub-cold-session").expect("session"),
                turn: ChatTurnId::try_new(turn).expect("turn"),
                run: AiRunId::try_new(run).expect("run"),
            },
            UserMessageId::try_new(msg).expect("msg"),
            UntrustedText::try_new("콜드 턴 확인").expect("text"),
            None,
            ChatModelConfig {
                model: ModelSelection::Default,
                effort: ReasoningEffort::Default,
            },
        )
    }

    fn block_on_hub_test<F: Future<Output = ()>>(future: F) {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt")
            .block_on(future);
    }

    #[test]
    fn ports_chat_backend_tracks_cold_turn_lifecycle_on_completion() {
        block_on_hub_test(async {
            let started = Arc::new(Notify::new());
            let release = Arc::new(Notify::new());
            let warm = Arc::new(TrackingWarmRuntime::default());
            let ports = build_ports(
                Arc::clone(&started),
                Arc::clone(&release),
                Arc::clone(&warm),
            );
            let backend = Arc::new(PortsChatBackend::from_ports(&ports));
            let hub = Arc::new(ChatStreamHub::default());
            let turn = tokio::spawn(async move {
                backend
                    .send_turn(
                        chat_request("turn-1", "run-1", "msg-1"),
                        HubChunkSink::new(String::from("turn-1"), hub),
                        Arc::new(TurnStopSignal::new()),
                    )
                    .await
            });
            tokio::time::timeout(Duration::from_secs(2_u64), started.notified())
                .await
                .expect("cold turn started");
            assert_eq!(warm.active_turns.load(Ordering::SeqCst), 1_usize);
            assert_eq!(warm.started_calls.load(Ordering::SeqCst), 1_usize);
            assert_eq!(warm.finished_calls.load(Ordering::SeqCst), 0_usize);

            release.notify_one();
            let outcome = tokio::time::timeout(Duration::from_secs(2_u64), turn)
                .await
                .expect("turn joined")
                .expect("task ok");
            let SendChatOutcome::Completed(summary) = outcome else {
                panic!("expected cold completion: {outcome:?}");
            };
            assert_eq!(summary.mode(), ChatExecutionMode::FreshAnalysis);
            assert_eq!(warm.active_turns.load(Ordering::SeqCst), 0_usize);
            assert_eq!(warm.started_calls.load(Ordering::SeqCst), 1_usize);
            assert_eq!(warm.finished_calls.load(Ordering::SeqCst), 1_usize);
        });
    }

    #[test]
    fn ports_chat_backend_tracks_cold_turn_lifecycle_on_cancel_drop() {
        block_on_hub_test(async {
            let started = Arc::new(Notify::new());
            let release = Arc::new(Notify::new());
            let warm = Arc::new(TrackingWarmRuntime::default());
            let ports = build_ports(
                Arc::clone(&started),
                Arc::clone(&release),
                Arc::clone(&warm),
            );
            let backend = Arc::new(PortsChatBackend::from_ports(&ports));
            let hub = Arc::new(ChatStreamHub::default());
            let turn = tokio::spawn(async move {
                backend
                    .send_turn(
                        chat_request("turn-2", "run-2", "msg-2"),
                        HubChunkSink::new(String::from("turn-2"), hub),
                        Arc::new(TurnStopSignal::new()),
                    )
                    .await
            });
            tokio::time::timeout(Duration::from_secs(2_u64), started.notified())
                .await
                .expect("cold turn started");
            assert_eq!(warm.active_turns.load(Ordering::SeqCst), 1_usize);
            assert_eq!(warm.started_calls.load(Ordering::SeqCst), 1_usize);
            assert_eq!(warm.finished_calls.load(Ordering::SeqCst), 0_usize);

            turn.abort();
            let _aborted = turn.await;
            assert_eq!(warm.active_turns.load(Ordering::SeqCst), 0_usize);
            assert_eq!(warm.started_calls.load(Ordering::SeqCst), 1_usize);
            assert_eq!(warm.finished_calls.load(Ordering::SeqCst), 1_usize);
        });
    }
}
