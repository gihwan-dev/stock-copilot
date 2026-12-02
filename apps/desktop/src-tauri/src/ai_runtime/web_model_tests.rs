use super::{RoutedAi, WebModelCheck};
use application::{
    AiEffortChoice, AiModelChoice, AiPreferences, AiPreferencesRepository, AiProvider, AiRunId,
    AiTask, AiTaskPreference, AiUsage, AnalysisPrompt, ChatHistory, CliVersion, CliVersionSource,
    CollectionQuery, InformationError, IsolationCheck, IsolationFailure, ModelSelection,
    ReasoningEffort, ResetTime, RunInput, RunKind, RunPurpose, RunSpec, SystemPortError,
    WriteCompleted,
};
use domain::UntrustedText;
use std::future::{Future, ready};
use std::sync::{Arc, mpsc};
use testkit_ports::chat_fakes::ScriptedAiEventStream;

const UNAVAILABLE: InformationError = InformationError::Unavailable(ResetTime::NotProvided);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Seen {
    Run,
    Verify(RunKind),
    Version,
}

struct Cli {
    check: Result<IsolationCheck, InformationError>,
    version: Option<&'static str>,
    seen: mpsc::Sender<Seen>,
}

impl AiProvider for Cli {
    type Stream = ScriptedAiEventStream;

    fn run(
        &self,
        _spec: RunSpec,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        let _sent = self.seen.send(Seen::Run);
        ready(Ok(ScriptedAiEventStream::new(Vec::new())))
    }

    fn resume(
        &self,
        _spec: RunSpec,
        _history: ChatHistory,
        _message: UntrustedText,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        ready(Err(UNAVAILABLE))
    }

    fn usage(&self) -> impl Future<Output = Result<AiUsage, InformationError>> + Send {
        ready(Ok(AiUsage::Unknown))
    }

    fn interrupt(
        &self,
        _run: &AiRunId,
    ) -> impl Future<Output = Result<(), InformationError>> + Send {
        ready(Ok(()))
    }

    fn verify_isolation(
        &self,
        kind: RunKind,
    ) -> impl Future<Output = Result<IsolationCheck, InformationError>> + Send {
        let _sent = self.seen.send(Seen::Verify(kind));
        ready(self.check)
    }
}

impl CliVersionSource for Cli {
    fn observed_version(&self) -> impl Future<Output = Option<CliVersion>> + Send {
        let _sent = self.seen.send(Seen::Version);
        ready(self.version.and_then(|text| CliVersion::try_new(text).ok()))
    }
}

struct Chosen(AiModelChoice);

impl AiPreferencesRepository for Chosen {
    fn load_ai_preferences(
        &self,
    ) -> impl Future<Output = Result<Option<AiPreferences>, SystemPortError>> + Send {
        let mut preferences = AiPreferences::initial();
        preferences.set_task(AiTaskPreference {
            task: AiTask::Collection,
            model: self.0,
            effort: AiEffortChoice::Low,
        });
        ready(Ok(Some(preferences)))
    }

    fn store_ai_preferences(
        &self,
        _preferences: &AiPreferences,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        ready(Ok(WriteCompleted))
    }
}

fn run<F: Future>(future: F) -> F::Output {
    let mut pinned = std::pin::pin!(future);
    match pinned
        .as_mut()
        .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
    {
        std::task::Poll::Ready(value) => value,
        std::task::Poll::Pending => panic!("expected ready"),
    }
}

struct Bench {
    router: RoutedAi<Cli, Cli, Cli, Chosen>,
    claude: mpsc::Receiver<Seen>,
    antigravity: mpsc::Receiver<Seen>,
}

fn bench(
    collection: AiModelChoice,
    check: Result<IsolationCheck, InformationError>,
    version: Option<&'static str>,
) -> Bench {
    let (claude_tx, claude) = mpsc::channel();
    let (codex_tx, _codex) = mpsc::channel();
    let (antigravity_tx, antigravity) = mpsc::channel();
    let passing = |seen| Cli {
        check: Ok(IsolationCheck::Passed),
        version: Some("9.9.9"),
        seen,
    };
    Bench {
        router: RoutedAi::new(
            Arc::new(passing(claude_tx)),
            Arc::new(passing(codex_tx)),
            Arc::new(Cli {
                check,
                version,
                seen: antigravity_tx,
            }),
            Arc::new(Chosen(collection)),
        ),
        claude,
        antigravity,
    }
}

fn spec(id: &str, input: RunInput, purpose: RunPurpose) -> RunSpec {
    RunSpec::new(
        AiRunId::try_new(id).expect("실행 ID"),
        input,
        ModelSelection::Default,
        ReasoningEffort::Default,
        purpose,
    )
}

fn collection(id: &str) -> RunSpec {
    spec(
        id,
        RunInput::Collection(CollectionQuery::CodeTopics {
            instruments: Vec::new(),
            topics: Vec::new(),
        }),
        RunPurpose::WebCollection,
    )
}

fn analysis(id: &str) -> RunSpec {
    spec(
        id,
        RunInput::Analysis(AnalysisPrompt::try_new("질문").expect("프롬프트")),
        RunPurpose::Chat,
    )
}

fn started(bench: &Bench, spec: RunSpec) -> Result<(), InformationError> {
    run(bench.router.run(spec)).map(|_stream| ())
}

const REJECTED: IsolationCheck = IsolationCheck::Rejected(IsolationFailure::PermissionMode);

#[test]
fn a_failed_antigravity_check_blocks_only_collection_routed_to_it_and_keeps_claude_running() {
    for (label, check, version) in [
        ("CLI 없음", Err(UNAVAILABLE), None),
        ("init 거부", Ok(REJECTED), Some("1.5.21")),
        ("실행 실패", Err(UNAVAILABLE), Some("1.5.21")),
        ("버전 모름", Ok(IsolationCheck::Passed), None),
    ] {
        let bench = bench(AiModelChoice::GeminiNeon, check, version);
        assert_eq!(
            started(&bench, collection("collect-1")),
            Err(UNAVAILABLE),
            "{label}"
        );
        assert_eq!(
            bench.router.web_model_board().current(),
            WebModelCheck::Blocked,
            "{label}"
        );
        assert!(
            bench.antigravity.try_iter().all(|seen| seen != Seen::Run),
            "{label}: 막힌 CLI는 실행하지 않는다"
        );
        assert_eq!(started(&bench, analysis("chat-1")), Ok(()), "{label}");
        assert_eq!(
            bench.claude.try_iter().collect::<Vec<_>>(),
            vec![Seen::Run],
            "{label}: 기본 제공자는 점검 없이 그대로 실행한다"
        );
    }
}

#[test]
fn a_collection_request_before_the_check_waits_for_it_and_the_check_runs_once() {
    let bench = bench(
        AiModelChoice::GeminiNeon,
        Ok(IsolationCheck::Passed),
        Some("1.5.21"),
    );
    assert_eq!(
        bench.router.web_model_board().current(),
        WebModelCheck::Unchecked
    );
    assert_eq!(started(&bench, collection("collect-1")), Ok(()));
    assert_eq!(
        bench.antigravity.try_iter().collect::<Vec<_>>(),
        vec![
            Seen::Version,
            Seen::Verify(RunKind::Collection),
            Seen::Version,
            Seen::Run
        ],
        "분석 점검은 묻지 않고 수집 점검이 끝난 뒤에 실행한다"
    );
    assert_eq!(
        bench.router.web_model_board().current(),
        WebModelCheck::Verified
    );
    assert_eq!(started(&bench, collection("collect-2")), Ok(()));
    assert_eq!(
        bench.antigravity.try_iter().collect::<Vec<_>>(),
        vec![Seen::Run]
    );
    assert_eq!(bench.claude.try_iter().count(), 0_usize);
}

#[test]
fn the_start_check_runs_only_when_collection_is_routed_to_antigravity() {
    let idle = bench(AiModelChoice::Haiku, Err(UNAVAILABLE), None);
    run(idle.router.check_web_model_at_start());
    assert_eq!(
        idle.router.web_model_board().current(),
        WebModelCheck::Unchecked
    );
    assert_eq!(idle.antigravity.try_iter().count(), 0_usize);
    assert_eq!(started(&idle, collection("collect-1")), Ok(()));
    assert_eq!(idle.claude.try_iter().collect::<Vec<_>>(), vec![Seen::Run]);

    let serving = bench(AiModelChoice::GeminiNeon, Ok(REJECTED), Some("1.5.21"));
    run(serving.router.check_web_model_at_start());
    assert_eq!(
        serving.router.web_model_board().current(),
        WebModelCheck::Blocked
    );
    assert_eq!(serving.claude.try_iter().count(), 0_usize);
}

struct Heard(mpsc::Sender<domain::DomainEvent>);

impl application::EventSubscriber for Heard {
    fn on_event(&self, event: &domain::DomainEvent) -> Result<(), application::SubscriberFailure> {
        self.0
            .send(event.clone())
            .map_err(|_error| application::SubscriberFailure::Unavailable)
    }
}

#[test]
fn a_settled_check_tells_the_status_screen_to_reload() {
    let (seen_tx, seen_rx) = mpsc::channel();
    let mut builder = application::EventBusBuilder::default();
    let _subscription = builder.subscribe(
        std::collections::BTreeSet::from([domain::DomainEventKind::SelfCheckChanged]),
        Heard(seen_tx),
    );
    let bench = bench(AiModelChoice::GeminiNeon, Ok(REJECTED), Some("1.5.21"));
    let router = bench.router.with_events(Arc::new(builder.build()));
    assert_eq!(run(router.check_web_model()), WebModelCheck::Blocked);
    assert!(
        seen_rx
            .try_iter()
            .any(|event| event == domain::DomainEvent::SelfCheckChanged)
    );
}
