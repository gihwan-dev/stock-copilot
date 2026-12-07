use super::RoutedAi;
use application::{
    AiEffortChoice, AiModelChoice, AiPreferences, AiPreferencesRepository, AiProvider, AiRunId,
    AiTask, AiTaskPreference, AiUsage, ChatHistory, InformationError, IsolationCheck,
    IsolationFailure, ResetTime, RunKind, RunSpec, SystemFailure, SystemPort, SystemPortError,
    WriteCompleted,
};
use domain::UntrustedText;
use std::future::{Future, ready};
use std::sync::{Arc, mpsc};
use testkit_ports::chat_fakes::ScriptedAiEventStream;

const UNAVAILABLE: InformationError = InformationError::Unavailable(ResetTime::NotProvided);

struct Verifier {
    answer: Result<IsolationCheck, InformationError>,
    asked: mpsc::Sender<RunKind>,
}

impl AiProvider for Verifier {
    type Stream = ScriptedAiEventStream;

    fn run(
        &self,
        _spec: RunSpec,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        ready(Err(UNAVAILABLE))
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
        let _sent = self.asked.send(kind);
        ready(self.answer)
    }
}

impl application::CliVersionSource for Verifier {
    fn observed_version(&self) -> impl Future<Output = Option<application::CliVersion>> + Send {
        ready(None)
    }
}

enum Stored {
    Nothing,
    Preferences(AiPreferences),
    Unreadable,
}

impl AiPreferencesRepository for Stored {
    fn load_ai_preferences(
        &self,
    ) -> impl Future<Output = Result<Option<AiPreferences>, SystemPortError>> + Send {
        ready(match self {
            Self::Nothing => Ok(None),
            Self::Preferences(preferences) => Ok(Some(preferences.clone())),
            Self::Unreadable => Err(SystemPortError::new(
                SystemPort::Repository,
                SystemFailure::InvalidData,
            )),
        })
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

fn choosing(task: AiTask, model: AiModelChoice) -> Stored {
    let mut preferences = AiPreferences::initial();
    preferences.set_task(AiTaskPreference {
        task,
        model,
        effort: AiEffortChoice::Low,
    });
    Stored::Preferences(preferences)
}

struct Asked {
    claude: Vec<RunKind>,
    antigravity: Vec<RunKind>,
    answer: Result<IsolationCheck, InformationError>,
}

fn verify(
    stored: Stored,
    kind: RunKind,
    claude: Result<IsolationCheck, InformationError>,
    antigravity: Result<IsolationCheck, InformationError>,
) -> Asked {
    let (claude_tx, claude_rx) = mpsc::channel();
    let (codex_tx, codex_rx) = mpsc::channel();
    let (antigravity_tx, antigravity_rx) = mpsc::channel();
    let router = RoutedAi::new(
        Arc::new(Verifier {
            answer: claude,
            asked: claude_tx,
        }),
        Arc::new(Verifier {
            answer: Ok(IsolationCheck::Rejected(IsolationFailure::NotInstalled)),
            asked: codex_tx,
        }),
        Arc::new(Verifier {
            answer: antigravity,
            asked: antigravity_tx,
        }),
        Arc::new(stored),
    );
    let answer = run(router.verify_isolation(kind));
    assert_eq!(
        codex_rx.try_iter().count(),
        0_usize,
        "Codex에는 묻지 않는다"
    );
    Asked {
        claude: claude_rx.try_iter().collect(),
        antigravity: antigravity_rx.try_iter().collect(),
        answer,
    }
}

const REJECTED: IsolationCheck = IsolationCheck::Rejected(IsolationFailure::PermissionMode);

#[test]
fn collection_check_also_asks_antigravity_when_collection_is_routed_to_it() {
    let asked = verify(
        choosing(AiTask::Collection, AiModelChoice::GeminiNeon),
        RunKind::Collection,
        Ok(IsolationCheck::Passed),
        Ok(REJECTED),
    );
    assert_eq!(asked.claude, vec![RunKind::Collection]);
    assert_eq!(asked.antigravity, vec![RunKind::Collection]);
    assert_eq!(asked.answer, Ok(REJECTED));

    let passing = verify(
        choosing(AiTask::Collection, AiModelChoice::GeminiNeon),
        RunKind::Collection,
        Ok(IsolationCheck::Passed),
        Ok(IsolationCheck::Passed),
    );
    assert_eq!(passing.antigravity, vec![RunKind::Collection]);
    assert_eq!(passing.answer, Ok(IsolationCheck::Passed));

    let broken = verify(
        choosing(AiTask::Collection, AiModelChoice::GeminiNeon),
        RunKind::Collection,
        Ok(IsolationCheck::Passed),
        Err(UNAVAILABLE),
    );
    assert_eq!(broken.answer, Err(UNAVAILABLE));
}

#[test]
fn antigravity_is_not_asked_when_it_serves_no_task_of_that_kind() {
    for (label, stored, kind) in [
        ("기본값", Stored::Nothing, RunKind::Collection),
        ("읽기 실패", Stored::Unreadable, RunKind::Collection),
        (
            "다른 제공자",
            choosing(AiTask::Collection, AiModelChoice::Haiku),
            RunKind::Collection,
        ),
        (
            "분석 검증",
            choosing(AiTask::Collection, AiModelChoice::GeminiNeon),
            RunKind::Analysis,
        ),
    ] {
        let asked = verify(stored, kind, Ok(IsolationCheck::Passed), Ok(REJECTED));
        assert_eq!(asked.claude, vec![kind], "{label}");
        assert_eq!(asked.antigravity, Vec::new(), "{label}");
        assert_eq!(asked.answer, Ok(IsolationCheck::Passed), "{label}");
    }
}

#[test]
fn analysis_check_also_asks_antigravity_when_an_analysis_task_is_routed_to_it() {
    for model in [
        AiModelChoice::GeminiNeon,
        AiModelChoice::GeminiCarbon,
        AiModelChoice::GeminiHydrogen,
    ] {
        let asked = verify(
            choosing(AiTask::Chat, model),
            RunKind::Analysis,
            Ok(IsolationCheck::Passed),
            Ok(REJECTED),
        );
        assert_eq!(asked.claude, vec![RunKind::Analysis], "{model:?}");
        assert_eq!(asked.antigravity, vec![RunKind::Analysis], "{model:?}");
        assert_eq!(asked.answer, Ok(REJECTED), "{model:?}");
    }
}

#[test]
fn a_claude_rejection_or_failure_is_returned_without_asking_antigravity() {
    for claude in [Ok(REJECTED), Err(UNAVAILABLE)] {
        let asked = verify(
            choosing(AiTask::Collection, AiModelChoice::GeminiNeon),
            RunKind::Collection,
            claude,
            Ok(IsolationCheck::Passed),
        );
        assert_eq!(asked.antigravity, Vec::new());
        assert_eq!(asked.answer, claude);
    }
}
