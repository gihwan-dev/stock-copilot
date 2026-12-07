use super::{RetryWhen, RoutedAi, WebModelCheck};
use application::{
    AiEffortChoice, AiModelChoice, AiPreferences, AiPreferencesRepository, AiProvider, AiRunId,
    AiTask, AiTaskPreference, AiUsage, AnalysisPrompt, ChatHistory, CliVersion, CliVersionSource,
    CollectionQuery, InformationError, IsolationCheck, IsolationFailure, ModelSelection,
    ReasoningEffort, ResetTime, RunInput, RunKind, RunPurpose, RunSpec, SystemPortError,
    WriteCompleted,
};
use domain::UntrustedText;
use std::future::{Future, ready};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, RwLock, mpsc};
use std::time::Duration;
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
    inside: AtomicU8,
    most_inside: AtomicU8,
    seen: mpsc::Sender<Seen>,
}

impl Cli {
    fn new(health: Health, seen: mpsc::Sender<Seen>) -> Self {
        Self {
            health: RwLock::new(health),
            hold: AtomicU8::new(FREE),
            inside: AtomicU8::new(0),
            most_inside: AtomicU8::new(0),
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
        let now_inside = self.inside.fetch_add(1, Ordering::SeqCst).saturating_add(1);
        let _most = self.most_inside.fetch_max(now_inside, Ordering::SeqCst);
        self.wait_while_held();
        let _left = self.inside.fetch_sub(1, Ordering::SeqCst);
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

struct Chosen(RwLock<AiModelChoice>);

impl Chosen {
    fn new(model: AiModelChoice) -> Self {
        Self(RwLock::new(model))
    }
}

impl AiPreferencesRepository for Chosen {
    fn load_ai_preferences(
        &self,
    ) -> impl Future<Output = Result<Option<AiPreferences>, SystemPortError>> + Send {
        let mut preferences = AiPreferences::initial();
        preferences.set_task(AiTaskPreference {
            task: AiTask::Collection,
            model: *self.0.read().expect("선택"),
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

const RETRY_DELAY: Duration = Duration::from_millis(600);

fn pause(span: Duration) {
    let (_keep, wait) = mpsc::channel::<()>();
    match wait.recv_timeout(span) {
        Ok(()) | Err(_) => {}
    }
}

fn settles_to(bench: &Bench, wanted: WebModelCheck) -> WebModelCheck {
    let board = bench.router.web_model_board();
    for _step in 0_u16..1000_u16 {
        if board.current() == wanted {
            break;
        }
        pause(Duration::from_millis(10));
    }
    board.current()
}

fn entered_check(bench: &Bench) -> Option<RunKind> {
    loop {
        match bench.antigravity.recv_timeout(Duration::from_secs(10)) {
            Ok(Seen::Verify(kind)) => break Some(kind),
            Ok(Seen::Run | Seen::Version) => {}
            Err(_timeout) => break None,
        }
    }
}

type Router = RoutedAi<Cli, Cli, Cli, Chosen>;

struct Bench {
    router: Arc<Router>,
    agy: Arc<Cli>,
    chosen: Arc<Chosen>,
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
    let chosen = Arc::new(Chosen::new(collection));
    let router = RoutedAi::new(
        Arc::new(Cli::new(passing, claude_tx)),
        Arc::new(Cli::new(passing, codex_tx)),
        Arc::clone(&agy),
        Arc::clone(&chosen),
    )
    .with_web_model_retry_delay(RETRY_DELAY);
    Bench {
        router: Arc::new(router),
        agy,
        chosen,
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
    pause(RETRY_DELAY.saturating_add(RETRY_DELAY));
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
fn a_missing_api_key_is_a_settled_cause_with_its_own_state() {
    let bench = bench(
        AiModelChoice::GeminiNeon,
        Health {
            check: Ok(IsolationCheck::Rejected(IsolationFailure::ApiKeySource)),
            version: Some("1.5.21"),
        },
    );
    assert_eq!(started(&bench, collection("collect-1")), Err(UNAVAILABLE));
    let board = bench.router.web_model_board();
    assert_eq!(board.current(), WebModelCheck::Blocked);
    let _asked = seen(&bench.antigravity);
    pause(RETRY_DELAY.saturating_add(RETRY_DELAY));
    assert_eq!(started(&bench, collection("collect-2")), Err(UNAVAILABLE));
    assert_eq!(board.current(), WebModelCheck::Blocked);
    assert_eq!(
        seen(&bench.antigravity),
        Vec::new(),
        "확정 실패는 시간이 지나도 다시 점검하지 않는다"
    );
    assert_eq!(started(&bench, analysis("chat-1")), Ok(()));
}

#[test]
fn start_check_also_runs_when_an_analysis_task_is_routed_to_antigravity() {
    struct ChatChosen(AiModelChoice);
    impl AiPreferencesRepository for ChatChosen {
        fn load_ai_preferences(
            &self,
        ) -> impl Future<Output = Result<Option<AiPreferences>, SystemPortError>> + Send {
            let mut preferences = AiPreferences::initial();
            preferences.set_task(AiTaskPreference {
                task: AiTask::Chat,
                model: self.0,
                effort: AiEffortChoice::High,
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
    let (seen_tx, _seen) = mpsc::channel();
    let cli = |health| Arc::new(Cli::new(health, seen_tx.clone()));
    let router = RoutedAi::new(
        cli(HEALTHY),
        cli(HEALTHY),
        cli(Health {
            check: Ok(REJECTED),
            version: Some("1.5.25"),
        }),
        Arc::new(ChatChosen(AiModelChoice::GeminiCarbon)),
    );
    run(router.check_web_model_at_start());
    assert_eq!(router.web_model_board().current(), WebModelCheck::Blocked);
}

#[test]
fn a_transient_failure_is_checked_again_on_a_request_after_the_retry_delay() {
    for (label, check, version) in [
        ("시간 초과·실행 실패", Err(UNAVAILABLE), Some("1.5.21")),
        ("버전 모름", Ok(IsolationCheck::Passed), None),
    ] {
        let bench = bench(AiModelChoice::GeminiNeon, Health { check, version });
        assert_eq!(started(&bench, collection("collect-1")), Err(UNAVAILABLE));
        let _asked = seen(&bench.antigravity);
        *bench.agy.health.write().expect("상태") = HEALTHY;
        pause(Duration::from_millis(150));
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
        assert_eq!(
            settles_to(&bench, WebModelCheck::Retrying(RetryWhen::NextRequest)),
            WebModelCheck::Retrying(RetryWhen::NextRequest),
            "{label}: 기다린 뒤에는 다음 요청이 다시 점검한다"
        );
        assert_eq!(
            seen(&bench.antigravity),
            Vec::new(),
            "{label}: 요청 없이 혼자 다시 점검하지 않는다"
        );
        assert_eq!(started(&bench, collection("collect-3")), Ok(()), "{label}");
        assert_eq!(seen(&bench.antigravity).last(), Some(&Seen::Run), "{label}");
        assert_eq!(
            bench.router.web_model_board().current(),
            WebModelCheck::Verified
        );
    }
}

#[test]
fn a_failure_right_after_the_check_waits_before_it_is_retried() {
    let bench = bench(
        AiModelChoice::GeminiNeon,
        Health {
            check: Err(UNAVAILABLE),
            version: Some("1.5.21"),
        },
    );
    assert_eq!(started(&bench, collection("collect-1")), Err(UNAVAILABLE));
    assert_eq!(
        bench.router.web_model_board().current(),
        WebModelCheck::Retrying(RetryWhen::Later)
    );
}

#[test]
fn an_analysis_run_named_for_antigravity_never_starts_the_collection_check() {
    let bench = bench(
        AiModelChoice::Haiku,
        Health {
            check: Err(UNAVAILABLE),
            version: None,
        },
    );
    let named = RunSpec::new(
        AiRunId::try_new("chat-named").expect("실행 ID"),
        RunInput::Analysis(AnalysisPrompt::try_new("질문").expect("프롬프트")),
        ModelSelection::Named(application::ModelName::try_new("gemini-4-neon").expect("모델")),
        ReasoningEffort::Default,
        RunPurpose::Chat,
    );
    assert_eq!(started(&bench, named), Ok(()));
    assert_eq!(
        seen(&bench.antigravity),
        vec![Seen::Run],
        "분석 입력은 점검 없이 어댑터로 가고 어댑터가 거부한다"
    );
    assert_eq!(
        bench.router.web_model_board().current(),
        WebModelCheck::Unchecked
    );
}

fn waiting_run(bench: &Bench, id: &'static str) -> mpsc::Receiver<Result<(), InformationError>> {
    let (done_tx, done) = mpsc::channel();
    let router = Arc::clone(&bench.router);
    let _waiter = std::thread::spawn(move || {
        let outcome = run(router.run(collection(id))).map(|_stream| ());
        let _sent = done_tx.send(outcome);
    });
    done
}

#[test]
fn a_request_waiting_on_a_check_follows_a_model_change_instead_of_starting_a_new_check() {
    let bench = bench(
        AiModelChoice::GeminiNeon,
        Health {
            check: Ok(REJECTED),
            version: Some("1.5.21"),
        },
    );
    bench.agy.hold.store(HELD, Ordering::SeqCst);
    let done = waiting_run(&bench, "collect-1");
    assert_eq!(entered_check(&bench), Some(RunKind::Analysis));
    *bench.chosen.0.write().expect("선택") = AiModelChoice::Haiku;
    let board = bench.router.web_model_board();
    board.reset();
    assert_eq!(
        done.recv_timeout(Duration::from_secs(10)),
        Ok(Ok(())),
        "기다리던 요청은 바뀐 모델로 간다"
    );
    assert_eq!(seen(&bench.claude), vec![Seen::Run]);
    assert_eq!(board.current(), WebModelCheck::Unchecked);
    bench.agy.hold.store(FREE, Ordering::SeqCst);
    pause(Duration::from_millis(300));
    assert_eq!(
        board.current(),
        WebModelCheck::Unchecked,
        "이전 회차의 실패는 바뀐 선택에 남지 않는다"
    );
    assert_eq!(
        seen(&bench.antigravity),
        Vec::new(),
        "바뀐 뒤에는 새 점검을 띄우지 않는다"
    );
    assert_eq!(started(&bench, collection("collect-2")), Ok(()));
    assert_eq!(seen(&bench.antigravity), Vec::new());
}

#[test]
fn a_new_round_waits_for_the_running_check_so_only_one_check_runs_at_a_time() {
    let bench = bench(AiModelChoice::GeminiNeon, HEALTHY);
    bench.agy.hold.store(HELD, Ordering::SeqCst);
    let done = waiting_run(&bench, "collect-1");
    assert_eq!(entered_check(&bench), Some(RunKind::Analysis));
    bench.router.web_model_board().reset();
    *bench.agy.health.write().expect("상태") = Health {
        check: Ok(IsolationCheck::Passed),
        version: Some("1.5.22"),
    };
    let late = waiting_run(&bench, "collect-2");
    pause(Duration::from_millis(600));
    assert_eq!(
        seen(&bench.antigravity),
        Vec::new(),
        "이전 점검이 도는 동안에는 새 점검을 시작하지 않는다"
    );
    bench.agy.hold.store(FREE, Ordering::SeqCst);
    assert_eq!(done.recv_timeout(Duration::from_secs(10)), Ok(Ok(())));
    assert_eq!(late.recv_timeout(Duration::from_secs(10)), Ok(Ok(())));
    assert_eq!(bench.agy.most_inside.load(Ordering::SeqCst), 1_u8);
    let after = seen(&bench.antigravity);
    assert_eq!(
        after
            .iter()
            .filter(|step| **step == Seen::Verify(RunKind::Collection))
            .count(),
        1_usize,
        "새 회차는 이전 점검이 끝난 뒤 한 번 점검한다: {after:?}"
    );
    assert_eq!(
        bench.router.web_model_board().current(),
        WebModelCheck::Verified
    );
}

#[test]
fn stopping_at_exit_ends_the_running_check_and_starts_no_new_one() {
    let bench = bench(AiModelChoice::GeminiNeon, HEALTHY);
    bench.agy.hold.store(HELD, Ordering::SeqCst);
    let done = waiting_run(&bench, "collect-1");
    assert_eq!(entered_check(&bench), Some(RunKind::Analysis));
    bench
        .router
        .stop_web_model_checks(|| bench.agy.hold.store(FREE, Ordering::SeqCst));
    assert_eq!(
        bench.agy.inside.load(Ordering::SeqCst),
        0_u8,
        "정리가 끝났을 때 점검 스레드도 끝나 있다"
    );
    assert_eq!(
        done.recv_timeout(Duration::from_secs(10)),
        Ok(Err(UNAVAILABLE))
    );
    let _before = seen(&bench.antigravity);
    bench.router.web_model_board().reset();
    assert_eq!(started(&bench, collection("collect-2")), Err(UNAVAILABLE));
    assert_eq!(
        seen(&bench.antigravity),
        Vec::new(),
        "종료를 시작한 뒤에는 점검도 실행도 하지 않는다"
    );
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
            Seen::Verify(RunKind::Analysis),
            Seen::Version,
            Seen::Verify(RunKind::Collection),
            Seen::Version,
            Seen::Run
        ],
        "분석·수집 점검이 모두 끝난 뒤에 실행한다"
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
    let entered = entered_check(&bench);
    assert_eq!(entered, Some(RunKind::Analysis), "점검이 시작돼야 한다");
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
    assert_eq!(crate::antigravity::CHECK_LIMIT, Duration::from_secs(78));
    assert_eq!(
        super::web_model::WEB_MODEL_WAIT_LIMIT,
        Duration::from_secs(82)
    );
    assert_eq!(
        super::web_model::WEB_MODEL_WAIT_LIMIT,
        crate::antigravity::CHECK_LIMIT.saturating_add(super::web_model::WEB_MODEL_WAIT_MARGIN)
    );
    assert_eq!(
        super::web_model::WEB_MODEL_RETRY_DELAY,
        Duration::from_secs(300)
    );
}

#[test]
fn a_rejected_analysis_probe_blocks_the_gate_even_when_collection_passes() {
    struct SplitCli;
    impl AiProvider for SplitCli {
        type Stream = ScriptedAiEventStream;
        fn run(
            &self,
            _spec: RunSpec,
        ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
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
            ready(Ok(match kind {
                RunKind::Analysis => REJECTED,
                RunKind::Collection => IsolationCheck::Passed,
            }))
        }
    }
    impl CliVersionSource for SplitCli {
        fn observed_version(&self) -> impl Future<Output = Option<CliVersion>> + Send {
            ready(CliVersion::try_new("1.5.25").ok())
        }
    }
    let (seen_tx, _seen) = mpsc::channel();
    let claude = Arc::new(Cli::new(HEALTHY, seen_tx.clone()));
    let codex = Arc::new(Cli::new(HEALTHY, seen_tx));
    let router = RoutedAi::new(
        claude,
        codex,
        Arc::new(SplitCli),
        Arc::new(Chosen::new(AiModelChoice::GeminiNeon)),
    );
    assert_eq!(run(router.check_web_model()), WebModelCheck::Blocked);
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
        Arc::new(Chosen::new(AiModelChoice::GeminiNeon)),
    )
    .with_events(Arc::new(builder.build()));
    assert_eq!(run(router.check_web_model()), WebModelCheck::Blocked);
    assert_eq!(
        heard.recv_timeout(Duration::from_secs(10)),
        Ok(domain::DomainEvent::SelfCheckChanged)
    );
}
