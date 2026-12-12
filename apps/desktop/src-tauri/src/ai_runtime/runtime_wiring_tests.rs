use super::{
    AiRunObserver, AttachableAi, LateAi, McpAttachedAi, McpRunLink, McpRunSession, ObservedAi,
    ObserverFuture, ParentPidBinder, RoutedAi, RunMcpHost, ScheduledRunTracker,
    ScheduledSlotDisposition,
};
use application::{
    AiEvent, AiEventStream, AiJobFinishRecord, AiPreferences, AiPreferencesRepository, AiProvider,
    AiProviderKind, AiRunId, AiUsage, AnalysisPrompt, ChatHistory, CliVersion, CliVersionSource,
    Clock, CollectionQuery, CollectionTopic, InformationError, IsolationCheck, ModelSelection,
    ReasoningEffort, ResetTime, RunInput, RunKind, RunPurpose, RunSpec, SecretValue,
    SystemPortError, TokenCount, TokenUsage, Utilization, WriteCompleted,
};
use domain::{
    Amount, AmountInput, Nanosecond, OffsetSeconds, Probability, Symbol, Timestamp, UnixSeconds,
    UntrustedText,
};
use std::collections::VecDeque;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

struct FixedClock(i64);

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(self.0),
            Nanosecond::new(0_u32),
            OffsetSeconds::new(0_i32),
        )
        .expect("ts")
    }
}

struct DefaultPrefs;

impl AiPreferencesRepository for DefaultPrefs {
    fn load_ai_preferences(
        &self,
    ) -> impl Future<Output = Result<Option<AiPreferences>, SystemPortError>> + Send {
        std::future::ready(Ok(None))
    }

    fn store_ai_preferences(
        &self,
        _preferences: &AiPreferences,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        std::future::ready(Ok(WriteCompleted))
    }
}

struct NoopSession;

impl McpRunSession for NoopSession {
    fn link(&self) -> Result<McpRunLink, InformationError> {
        Ok(McpRunLink {
            socket_path: PathBuf::from("/private/tmp/rt-test.sock"),
            token: SecretValue::new(b"token".to_vec()),
            binder: ParentPidBinder::new(|_pid| {}),
        })
    }
}

struct NoopHost;

impl RunMcpHost for NoopHost {
    type Session = NoopSession;

    fn open(&self, _run: &AiRunId) -> Result<Self::Session, InformationError> {
        Ok(NoopSession)
    }
}

struct QueueStream(VecDeque<Result<AiEvent, InformationError>>);

impl AiEventStream for QueueStream {
    fn next(&mut self) -> impl Future<Output = Result<Option<AiEvent>, InformationError>> {
        let reply = match self.0.pop_front() {
            Some(Ok(event)) => Ok(Some(event)),
            Some(Err(error)) => Err(error),
            None => Ok(None),
        };
        std::future::ready(reply)
    }
}

struct RecordingProvider {
    next_events: RwLock<VecDeque<Result<AiEvent, InformationError>>>,
    interrupted: RwLock<Vec<String>>,
    usage_reply: RwLock<Result<AiUsage, InformationError>>,
}

impl RecordingProvider {
    fn new() -> Self {
        Self {
            next_events: RwLock::new(VecDeque::new()),
            interrupted: RwLock::new(Vec::new()),
            usage_reply: RwLock::new(Ok(AiUsage::Unknown)),
        }
    }

    fn push_events(&self, items: Vec<Result<AiEvent, InformationError>>) {
        let mut guard = self.next_events.write().expect("events");
        guard.extend(items);
    }

    fn set_usage(&self, reply: Result<AiUsage, InformationError>) {
        *self.usage_reply.write().expect("usage") = reply;
    }

    fn interrupted(&self) -> Vec<String> {
        self.interrupted.read().expect("interrupted").clone()
    }
}

impl CliVersionSource for RecordingProvider {
    fn observed_version(&self) -> impl Future<Output = Option<CliVersion>> + Send {
        std::future::ready(CliVersion::try_new("1.0.0").ok())
    }
}

impl AiProvider for RecordingProvider {
    type Stream = QueueStream;

    fn run(&self, _spec: RunSpec) -> impl Future<Output = Result<Self::Stream, InformationError>> {
        let drained: VecDeque<Result<AiEvent, InformationError>> = self
            .next_events
            .write()
            .expect("events")
            .drain(..)
            .collect();
        std::future::ready(Ok(QueueStream(drained)))
    }

    async fn resume(
        &self,
        spec: RunSpec,
        _history: ChatHistory,
        _message: UntrustedText,
    ) -> Result<Self::Stream, InformationError> {
        self.run(spec).await
    }

    fn usage(&self) -> impl Future<Output = Result<AiUsage, InformationError>> {
        let reply = *self.usage_reply.read().expect("usage");
        std::future::ready(reply)
    }

    fn interrupt(&self, run: &AiRunId) -> impl Future<Output = Result<(), InformationError>> {
        self.interrupted
            .write()
            .expect("interrupted")
            .push(String::from(run.as_str()));
        std::future::ready(Ok(()))
    }

    fn verify_isolation(
        &self,
        _kind: RunKind,
    ) -> impl Future<Output = Result<IsolationCheck, InformationError>> {
        std::future::ready(Ok(IsolationCheck::Passed))
    }
}

impl AttachableAi for RecordingProvider {
    async fn run_with_mcp(
        &self,
        spec: RunSpec,
        _link: McpRunLink,
    ) -> Result<Self::Stream, InformationError> {
        self.run(spec).await
    }

    async fn resume_with_mcp(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
        _link: McpRunLink,
    ) -> Result<Self::Stream, InformationError> {
        self.resume(spec, history, message).await
    }

    fn verify_with_mcp(
        &self,
        _link: McpRunLink,
    ) -> impl Future<Output = Result<IsolationCheck, InformationError>> {
        std::future::ready(Ok(IsolationCheck::Passed))
    }
}

#[derive(Default)]
struct RecordingObserver {
    events: RwLock<Vec<AiEvent>>,
    usages: RwLock<Vec<AiUsage>>,
    rate_limits: RwLock<Vec<ResetTime>>,
    finished: RwLock<Vec<AiJobFinishRecord>>,
}

impl AiRunObserver for RecordingObserver {
    fn on_isolation(&self, _provider: AiProviderKind, _check: IsolationCheck) {}

    fn on_finished(&self, record: AiJobFinishRecord) {
        self.finished.write().expect("finished").push(record);
    }

    fn on_ai_event<'a>(&'a self, event: &'a AiEvent) -> ObserverFuture<'a> {
        let cloned = event.clone();
        Box::pin(async move {
            self.events.write().expect("events").push(cloned);
        })
    }

    fn on_usage(&self, usage: AiUsage) -> ObserverFuture<'_> {
        Box::pin(async move {
            self.usages.write().expect("usages").push(usage);
        })
    }

    fn on_rate_limited(&self, resets_at: ResetTime) -> ObserverFuture<'_> {
        Box::pin(async move {
            self.rate_limits.write().expect("limits").push(resets_at);
        })
    }
}

fn utilization(raw: &str) -> Utilization {
    let amount = Amount::parse(&AmountInput::new(raw)).expect("amount");
    Utilization::new(Probability::try_new(amount.as_decimal()).expect("prob"))
}

fn spec(id: &str, purpose: RunPurpose) -> RunSpec {
    let input = match purpose {
        RunPurpose::WebCollection => RunInput::Collection(CollectionQuery::CodeTopics {
            instruments: vec![Symbol::try_new("005930").expect("sym")],
            topics: vec![CollectionTopic::CompanyNews],
        }),
        RunPurpose::Chat
        | RunPurpose::MorningBriefing
        | RunPurpose::IntradayMonitoring
        | RunPurpose::ClosingReview
        | RunPurpose::UsMarketCheck
        | RunPurpose::Estimate
        | RunPurpose::DeepResearch
        | RunPurpose::CandidateDiscovery
        | RunPurpose::WeeklyReview
        | RunPurpose::NewsClassification
        | RunPurpose::NewsSummary
        | RunPurpose::ThesisReview
        | RunPurpose::ClaimVerification
        | RunPurpose::PairedComparison
        | RunPurpose::JournalReview => {
            RunInput::Analysis(AnalysisPrompt::try_new("분석").expect("prompt"))
        }
    };
    RunSpec::new(
        AiRunId::try_new(id).expect("id"),
        input,
        ModelSelection::Default,
        ReasoningEffort::Default,
        purpose,
    )
}

#[test]
fn chat_preemption_forwards_interrupt_to_active_scheduled_provider_run_id() {
    let claude = Arc::new(RecordingProvider::new());
    let codex = Arc::new(RecordingProvider::new());
    let agy = Arc::new(RecordingProvider::new());
    let tracker = ScheduledRunTracker::new();
    let router = Arc::new(
        RoutedAi::new(
            Arc::clone(&claude),
            Arc::clone(&codex),
            Arc::clone(&agy),
            Arc::new(DefaultPrefs),
        )
        .with_scheduled_tracker(tracker.clone()),
    );
    let ai = Arc::new(McpAttachedAi::new(router, Arc::new(NoopHost)));

    tauri::async_runtime::block_on(async {
        let slot_run = AiRunId::try_new("scheduled-slot-1").expect("slot id");
        tracker.begin_slot(slot_run.clone());

        let _active_stream = ai
            .run(spec("briefing-morning-1", RunPurpose::MorningBriefing))
            .await
            .expect("scheduled run starts");
        let _nested_web = ai
            .run(spec("wr-nested-1", RunPurpose::WebCollection))
            .await
            .expect("nested web collection starts");

        ai.interrupt(&slot_run).await.expect("interrupt slot");

        let interrupted = claude.interrupted();
        assert!(interrupted.iter().any(|id| id == "briefing-morning-1"));
        assert!(interrupted.iter().any(|id| id == "wr-nested-1"));

        let next_step = ai
            .run(spec("briefing-step-2", RunPurpose::MorningBriefing))
            .await;
        assert_eq!(
            next_step.expect_err("preempted slot rejects follow-up scheduled step"),
            InformationError::Unavailable(ResetTime::NotProvided)
        );

        let _chat_web = ai
            .run(spec("wr-chat-1", RunPurpose::WebCollection))
            .await
            .expect("chat web collection remains allowed while scheduled slot is preempted");

        assert_eq!(
            tracker.end_slot(&slot_run),
            ScheduledSlotDisposition::Preempted
        );
    });
}

#[test]
fn stream_events_usage_and_rate_limits_notify_observer() {
    let claude = Arc::new(RecordingProvider::new());
    let codex = Arc::new(RecordingProvider::new());
    let agy = Arc::new(RecordingProvider::new());
    let router = Arc::new(RoutedAi::new(
        Arc::clone(&claude),
        Arc::clone(&codex),
        Arc::clone(&agy),
        Arc::new(DefaultPrefs),
    ));
    let clock: Arc<dyn Clock> = Arc::new(FixedClock(1_800_000_000_i64));
    let observer = Arc::new(RecordingObserver::default());
    let observer_dyn: Arc<dyn AiRunObserver> = Arc::<RecordingObserver>::clone(&observer);
    let ai =
        Arc::new(McpAttachedAi::new(router, Arc::new(NoopHost)).with_observer(clock, observer_dyn));

    let resumes = Timestamp::from_parts(
        UnixSeconds::new(1_800_003_600_i64),
        Nanosecond::new(0_u32),
        OffsetSeconds::new(0_i32),
    )
    .expect("ts");

    tauri::async_runtime::block_on(async {
        let observed_usage = AiUsage::Available(utilization("0.72"));
        claude.push_events(vec![Ok(AiEvent::Quota(observed_usage))]);
        let mut stream = ai
            .run(spec("chat-q1", RunPurpose::Chat))
            .await
            .expect("run");
        while let Ok(Some(_event)) = stream.next().await {}
        assert_eq!(
            observer.events.read().expect("events").as_slice(),
            &[AiEvent::Quota(observed_usage)]
        );

        claude.push_events(vec![Err(InformationError::Unavailable(ResetTime::Known(
            resumes,
        )))]);
        let mut limited_stream = ai
            .run(spec("chat-q2", RunPurpose::Chat))
            .await
            .expect("run 2");
        let err = limited_stream
            .next()
            .await
            .expect_err("rate limit error propagates");
        assert_eq!(
            err,
            InformationError::Unavailable(ResetTime::Known(resumes))
        );
        assert_eq!(
            observer.rate_limits.read().expect("limits").as_slice(),
            &[ResetTime::Known(resumes)]
        );

        let polled_usage = AiUsage::Available(utilization("0.45"));
        claude.set_usage(Ok(polled_usage));
        assert_eq!(ai.usage().await.expect("usage"), polled_usage);
        assert_eq!(
            observer.usages.read().expect("usages").as_slice(),
            &[polled_usage]
        );
    });
}

#[test]
fn preempt_arriving_before_begin_slot_still_blocks_scheduled_run_and_marks_preempted() {
    let claude = Arc::new(RecordingProvider::new());
    let codex = Arc::new(RecordingProvider::new());
    let agy = Arc::new(RecordingProvider::new());
    let tracker = ScheduledRunTracker::new();
    let router = Arc::new(
        RoutedAi::new(
            Arc::clone(&claude),
            Arc::clone(&codex),
            Arc::clone(&agy),
            Arc::new(DefaultPrefs),
        )
        .with_scheduled_tracker(tracker.clone()),
    );
    let ai = Arc::new(McpAttachedAi::new(router, Arc::new(NoopHost)));

    tauri::async_runtime::block_on(async {
        let raced_slot = AiRunId::try_new("scheduled-raced-1").expect("slot id");
        ai.interrupt(&raced_slot)
            .await
            .expect("preempt arrives before begin_slot");

        tracker.begin_slot(raced_slot.clone());

        let blocked = ai
            .run(spec("briefing-raced-1", RunPurpose::MorningBriefing))
            .await;
        assert_eq!(
            blocked.expect_err("raced preempt must block scheduled run"),
            InformationError::Unavailable(ResetTime::NotProvided)
        );
        assert_eq!(
            tracker.end_slot(&raced_slot),
            ScheduledSlotDisposition::Preempted
        );

        let next_slot = AiRunId::try_new("scheduled-clean-2").expect("slot 2");
        tracker.begin_slot(next_slot.clone());
        let _clean = ai
            .run(spec("briefing-clean-2", RunPurpose::MorningBriefing))
            .await
            .expect("fresh slot starts running");
        assert_eq!(
            tracker.end_slot(&next_slot),
            ScheduledSlotDisposition::Running
        );
    });
}

#[test]
fn observed_late_ai_forwards_nested_web_collection_quota_rate_limit_and_tokens() {
    let claude = Arc::new(RecordingProvider::new());
    let codex = Arc::new(RecordingProvider::new());
    let agy = Arc::new(RecordingProvider::new());
    let router = Arc::new(RoutedAi::new(
        Arc::clone(&claude),
        Arc::clone(&codex),
        Arc::clone(&agy),
        Arc::new(DefaultPrefs),
    ));
    let clock: Arc<dyn Clock> = Arc::new(FixedClock(1_800_000_000_i64));
    let observer = Arc::new(RecordingObserver::default());
    let observer_dyn: Arc<dyn AiRunObserver> = Arc::<RecordingObserver>::clone(&observer);
    let collector = LateAi::new();
    collector
        .bind(Arc::new(ObservedAi::new(router, clock, observer_dyn)))
        .expect("bind");

    let resumes = Timestamp::from_parts(
        UnixSeconds::new(1_800_007_200_i64),
        Nanosecond::new(0_u32),
        OffsetSeconds::new(0_i32),
    )
    .expect("ts");
    let quota = AiUsage::Available(utilization("0.65"));
    let tokens = TokenUsage::new(
        TokenCount::new(120_u64),
        TokenCount::new(45_u64),
        TokenCount::new(0_u64),
        TokenCount::new(0_u64),
    );

    tauri::async_runtime::block_on(async {
        claude.push_events(vec![
            Ok(AiEvent::Quota(quota)),
            Ok(AiEvent::TokenUsage(tokens.clone())),
            Ok(AiEvent::RateLimited {
                resets_at: ResetTime::Known(resumes),
            }),
        ]);
        let mut stream = collector
            .run(spec("wr-obs-1", RunPurpose::WebCollection))
            .await
            .expect("nested collection run");
        while let Ok(Some(_event)) = stream.next().await {}
    });

    assert_eq!(
        observer.events.read().expect("events").as_slice(),
        &[
            AiEvent::Quota(quota),
            AiEvent::TokenUsage(tokens.clone()),
            AiEvent::RateLimited {
                resets_at: ResetTime::Known(resumes),
            },
        ]
    );
    let finished = observer.finished.read().expect("finished");
    assert_eq!(finished.len(), 1_usize);
    assert_eq!(finished.first().expect("record").tokens(), &tokens);
}
