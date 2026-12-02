use super::{RetryFrom, RoutedAi, WebModelCheck};
use application::{
    AiEffortChoice, AiModelChoice, AiPreferences, AiPreferencesRepository, AiProvider, AiRunId,
    AiTask, AiTaskPreference, AiUsage, AnalysisPrompt, ChatHistory, CliVersion, CliVersionSource,
    CollectionQuery, InformationError, IsolationCheck, IsolationFailure, ModelSelection,
    ReasoningEffort, ResetTime, RunInput, RunKind, RunPurpose, RunSpec, SystemPortError,
    WriteCompleted,
};
use domain::{
    Nanosecond, OffsetSeconds, SpanSeconds, TimeSpan, Timestamp, UnixSeconds, UntrustedText,
};
use std::future::{Future, ready};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, RwLock, mpsc};
use std::time::Duration;
use testkit_ports::SteppedClock;
use testkit_ports::chat_fakes::ScriptedAiEventStream;

const UNAVAILABLE: InformationError = InformationError::Unavailable(ResetTime::NotProvided);
const REJECTED: IsolationCheck = IsolationCheck::Rejected(IsolationFailure::PermissionMode);
const HELD: u8 = 1;
const FREE: u8 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Seen {
    Run,
    Verify(RunKind),
    Version,
}

#[derive(Debug, Clone, Copy)]
struct Health {
    check: Result<IsolationCheck, InformationError>,
    version: Option<&'static str>,
}

struct Cli {
    health: RwLock<Health>,
    hold: AtomicU8,
    seen: mpsc::Sender<Seen>,
}

impl Cli {
    fn new(health: Health, seen: mpsc::Sender<Seen>) -> Self {
        Self {
            health: RwLock::new(health),
            hold: AtomicU8::new(FREE),
            seen,
        }
    }

    fn health(&self) -> Health {
        *self.health.read().expect("상태")
    }

    fn wait_while_held(&self) {
        let (_keep, pause) = mpsc::channel::<()>();
        while self.hold.load(Ordering::SeqCst) == HELD {
            match pause.recv_timeout(Duration::from_millis(5)) {
                Ok(()) | Err(_) => {}
            }
        }
    }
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
        self.wait_while_held();
        ready(self.health().check)
    }
}

impl CliVersionSource for Cli {
    fn observed_version(&self) -> impl Future<Output = Option<CliVersion>> + Send {
        let _sent = self.seen.send(Seen::Version);
        ready(
            self.health()
                .version
                .and_then(|text| CliVersion::try_new(text).ok()),
        )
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
    tauri::async_runtime::block_on(future)
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn span(seconds: u64) -> TimeSpan {
    TimeSpan::try_new(SpanSeconds::new(seconds), Nanosecond::new(0)).expect("간격")
}

type Router = RoutedAi<Cli, Cli, Cli, Chosen>;

struct Bench {
    router: Arc<Router>,
    agy: Arc<Cli>,
    clock: Arc<SteppedClock>,
    claude: mpsc::Receiver<Seen>,
    antigravity: mpsc::Receiver<Seen>,
}

fn bench(collection: AiModelChoice, health: Health) -> Bench {
    let (claude_tx, claude) = mpsc::channel();
    let (codex_tx, _codex) = mpsc::channel();
    let (antigravity_tx, antigravity) = mpsc::channel();
    let passing = Health {
        check: Ok(IsolationCheck::Passed),
        version: Some("9.9.9"),
    };
    let agy = Arc::new(Cli::new(health, antigravity_tx));
    let clock = Arc::new(SteppedClock::new(at(10_000)));
    let router = RoutedAi::new(
        Arc::new(Cli::new(passing, claude_tx)),
        Arc::new(Cli::new(passing, codex_tx)),
        Arc::clone(&agy),
        Arc::new(Chosen(collection)),
    )
    .with_clock(Arc::<SteppedClock>::clone(&clock));
    Bench {
        router: Arc::new(router),
        agy,
        clock,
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

fn seen(receiver: &mpsc::Receiver<Seen>) -> Vec<Seen> {
    receiver.try_iter().collect()
}

const HEALTHY: Health = Health {
    check: Ok(IsolationCheck::Passed),
    version: Some("1.5.21"),
};

#[test]
fn a_failed_antigravity_check_blocks_only_collection_routed_to_it_and_keeps_claude_running() {
    for (label, check, version) in [
        ("CLI 없음", Err(UNAVAILABLE), None),
        ("init 거부", Ok(REJECTED), Some("1.5.21")),
        ("실행 실패", Err(UNAVAILABLE), Some("1.5.21")),
        ("버전 모름", Ok(IsolationCheck::Passed), None),
    ] {
        let bench = bench(AiModelChoice::GeminiNeon, Health { check, version });
        assert_eq!(
            started(&bench, collection("collect-1")),
            Err(UNAVAILABLE),
            "{label}"
        );
        assert!(
            seen(&bench.antigravity)
                .iter()
                .all(|step| *step != Seen::Run),
            "{label}: 막힌 CLI는 실행하지 않는다"
        );
        assert_eq!(started(&bench, analysis("chat-1")), Ok(()), "{label}");
        assert_eq!(
            seen(&bench.claude),
            vec![Seen::Run],
            "{label}: 기본 제공자는 점검 없이 그대로 실행한다"
        );
    }
}

#[test]
fn a_rejected_init_stays_blocked_until_the_collection_model_is_set_again() {
    let bench = bench(
        AiModelChoice::GeminiNeon,
        Health {
            check: Ok(REJECTED),
            version: Some("1.5.21"),
        },
    );
    assert_eq!(started(&bench, collection("collect-1")), Err(UNAVAILABLE));
    let board = bench.router.web_model_board();
    assert_eq!(board.current(), WebModelCheck::Blocked);
    let _asked = seen(&bench.antigravity);
    *bench.agy.health.write().expect("상태") = HEALTHY;
    let _later = bench.clock.advance_by(span(86_400)).expect("시계");
    assert_eq!(started(&bench, collection("collect-2")), Err(UNAVAILABLE));
    assert_eq!(
        seen(&bench.antigravity),
        Vec::new(),
        "확정 실패는 시간이 지나도 다시 묻지 않는다"
    );
    board.reset();
    assert_eq!(board.current(), WebModelCheck::Unchecked);
    assert_eq!(started(&bench, collection("collect-3")), Ok(()));
    assert_eq!(board.current(), WebModelCheck::Verified);
}

#[test]
fn a_transient_failure_is_checked_again_on_a_request_after_the_retry_delay() {
    for (label, check, version) in [
        ("시간 초과·실행 실패", Err(UNAVAILABLE), Some("1.5.21")),
        ("버전 모름", Ok(IsolationCheck::Passed), None),
    ] {
        let bench = bench(AiModelChoice::GeminiNeon, Health { check, version });
        assert_eq!(started(&bench, collection("collect-1")), Err(UNAVAILABLE));
        assert_eq!(
            bench.router.web_model_board().current(),
            WebModelCheck::Retrying(RetryFrom::FailedAt(at(10_000))),
            "{label}"
        );
        let _asked = seen(&bench.antigravity);
        *bench.agy.health.write().expect("상태") = HEALTHY;
        let _soon = bench.clock.advance_by(span(299)).expect("시계");
        assert_eq!(
            started(&bench, collection("collect-2")),
            Err(UNAVAILABLE),
            "{label}"
        );
        assert_eq!(
            seen(&bench.antigravity),
            Vec::new(),
            "{label}: 기다리는 동안에는 다시 묻지 않는다"
        );
        let _due = bench.clock.advance_by(span(1)).expect("시계");
        assert_eq!(started(&bench, collection("collect-3")), Ok(()), "{label}");
        assert_eq!(seen(&bench.antigravity).last(), Some(&Seen::Run), "{label}");
        assert_eq!(
            bench.router.web_model_board().current(),
            WebModelCheck::Verified
        );
    }
}

#[test]
fn a_collection_request_before_the_check_waits_for_it_and_the_check_runs_once() {
    let bench = bench(AiModelChoice::GeminiNeon, HEALTHY);
    assert_eq!(
        bench.router.web_model_board().current(),
        WebModelCheck::Unchecked
    );
    assert_eq!(started(&bench, collection("collect-1")), Ok(()));
    assert_eq!(
        seen(&bench.antigravity),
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
    assert_eq!(seen(&bench.antigravity), vec![Seen::Run]);
    assert_eq!(bench.claude.try_iter().count(), 0_usize);
}

#[test]
fn a_waiting_request_ends_when_it_is_interrupted_while_the_check_still_runs() {
    let bench = bench(AiModelChoice::GeminiNeon, HEALTHY);
    bench.agy.hold.store(HELD, Ordering::SeqCst);
    let (done_tx, done) = mpsc::channel();
    let router = Arc::clone(&bench.router);
    let waiter = std::thread::spawn(move || {
        let outcome = run(router.run(collection("collect-1"))).map(|_stream| ());
        let _sent = done_tx.send(outcome);
    });
    let entered = loop {
        match bench.antigravity.recv_timeout(Duration::from_secs(10)) {
            Ok(Seen::Verify(kind)) => break Some(kind),
            Ok(Seen::Run | Seen::Version) => {}
            Err(_timeout) => break None,
        }
    };
    assert_eq!(entered, Some(RunKind::Collection), "점검이 시작돼야 한다");
    assert_eq!(
        started(&bench, analysis("chat-1")),
        Ok(()),
        "점검이 도는 동안에도 기본 제공자는 실행한다"
    );
    let stopped = AiRunId::try_new("collect-1").expect("실행 ID");
    run(bench.router.interrupt(&stopped)).expect("중단");
    assert_eq!(
        done.recv_timeout(Duration::from_secs(10)),
        Ok(Err(UNAVAILABLE)),
        "점검이 끝나지 않아도 멈춘 요청은 돌아온다"
    );
    assert_eq!(
        bench.router.web_model_board().current(),
        WebModelCheck::Checking
    );
    bench.agy.hold.store(FREE, Ordering::SeqCst);
    waiter.join().expect("대기 스레드");
    assert_eq!(started(&bench, collection("collect-2")), Ok(()));
    assert!(seen(&bench.antigravity).contains(&Seen::Run));
}

#[test]
fn the_start_check_runs_only_when_collection_is_routed_to_antigravity() {
    let idle = bench(
        AiModelChoice::Haiku,
        Health {
            check: Err(UNAVAILABLE),
            version: None,
        },
    );
    run(idle.router.check_web_model_at_start());
    assert_eq!(
        idle.router.web_model_board().current(),
        WebModelCheck::Unchecked
    );
    assert_eq!(idle.antigravity.try_iter().count(), 0_usize);
    assert_eq!(started(&idle, collection("collect-1")), Ok(()));
    assert_eq!(seen(&idle.claude), vec![Seen::Run]);

    let serving = bench(
        AiModelChoice::GeminiNeon,
        Health {
            check: Ok(REJECTED),
            version: Some("1.5.21"),
        },
    );
    run(serving.router.check_web_model_at_start());
    assert_eq!(
        serving.router.web_model_board().current(),
        WebModelCheck::Blocked
    );
    assert_eq!(serving.claude.try_iter().count(), 0_usize);
}

#[test]
fn the_whole_check_fits_inside_the_wait_limit_a_request_is_given() {
    assert_eq!(crate::antigravity::CHECK_LIMIT, Duration::from_secs(42));
    assert_eq!(
        super::web_model::WEB_MODEL_WAIT_LIMIT,
        Duration::from_secs(45)
    );
    assert_eq!(super::web_model::WEB_MODEL_RETRY_SECONDS, 300_i64);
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
    let (heard_tx, heard) = mpsc::channel();
    let mut builder = application::EventBusBuilder::default();
    let _subscription = builder.subscribe(
        std::collections::BTreeSet::from([domain::DomainEventKind::SelfCheckChanged]),
        Heard(heard_tx),
    );
    let (seen_tx, _seen) = mpsc::channel();
    let cli = |health| Arc::new(Cli::new(health, seen_tx.clone()));
    let router: Router = RoutedAi::new(
        cli(HEALTHY),
        cli(HEALTHY),
        cli(Health {
            check: Ok(REJECTED),
            version: Some("1.5.21"),
        }),
        Arc::new(Chosen(AiModelChoice::GeminiNeon)),
    )
    .with_events(Arc::new(builder.build()));
    assert_eq!(run(router.check_web_model()), WebModelCheck::Blocked);
    assert_eq!(
        heard.recv_timeout(Duration::from_secs(10)),
        Ok(domain::DomainEvent::SelfCheckChanged)
    );
}
