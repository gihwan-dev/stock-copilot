use std::sync::{Arc, RwLock};

use application::{
    AiRunId, ChatSessionId, ChatTurnId, JournalRemoval, JournalReviewError, JournalWriteError,
    SystemPortError, ToolName,
};
use domain::{
    JournalDay, JournalEntry, JournalEntryId, JournalReview, JournalReviewId, JournalText,
    Nanosecond, OffsetSeconds, Timestamp, UnixSeconds,
};
use mcp_server::{
    ResponseBudget, ToolErrorCode, ToolErrorPayload, ToolInvocation, ToolRegistry,
    make_budgeted_cursor_store,
};
use serde_json::{Map, Value, json};
use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};

use super::{
    AiCommandJournal, AiCommandRecord, AppCommandDeps, AppCommandSlot, register_app_commands,
};
use crate::ai_runtime::{ChatTurnBook, ChatTurnRef};
use crate::ipc::journal::{JournalIpcState, JournalSource};
use crate::ipc::state::BoxFuture;

#[derive(Default)]
struct Recorded(RwLock<Vec<&'static str>>);

impl AiCommandJournal for Recorded {
    fn record(&self, record: AiCommandRecord) -> BoxFuture<'_, ()> {
        self.0.write().expect("잠금").push(record.command);
        Box::pin(std::future::ready(()))
    }
}

#[derive(Default)]
struct Reviews {
    written: RwLock<Vec<(JournalEntryId, JournalText)>>,
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

impl JournalSource for Reviews {
    fn days(&self) -> BoxFuture<'_, Result<Vec<JournalDay>, SystemPortError>> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }

    fn write(&self, _text: JournalText) -> BoxFuture<'_, Result<JournalEntry, JournalWriteError>> {
        Box::pin(std::future::pending())
    }

    fn reviews(&self) -> BoxFuture<'_, Result<Vec<JournalReview>, SystemPortError>> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }

    fn review(
        &self,
        entry: JournalEntryId,
        text: JournalText,
    ) -> BoxFuture<'_, Result<JournalReview, JournalReviewError>> {
        self.written
            .write()
            .expect("잠금")
            .push((entry, text.clone()));
        Box::pin(std::future::ready(Ok(JournalReview {
            id: JournalReviewId::new(1),
            entry,
            text,
            written_at: at(1_796_920_000),
        })))
    }

    fn remove(
        &self,
        _entry: JournalEntryId,
    ) -> BoxFuture<'_, Result<JournalRemoval, SystemPortError>> {
        Box::pin(std::future::pending())
    }
}

struct Built {
    registry: ToolRegistry,
    turns: ChatTurnBook,
    reviews: Arc<Reviews>,
    recorded: Arc<Recorded>,
    _app: tauri::App<MockRuntime>,
}

fn build() -> Built {
    let reviews = Arc::new(Reviews::default());
    let source: Arc<dyn JournalSource> = Arc::<Reviews>::clone(&reviews);
    let app = mock_builder()
        .manage(JournalIpcState::from_source(source))
        .build(mock_context(noop_assets()))
        .expect("앱");
    crate::ipc::registry::specta_builder::<MockRuntime>().mount_events(&app);
    let slot = Arc::new(AppCommandSlot::<MockRuntime>::default());
    let _bound = slot.bind(app.handle().clone());
    let clock = Arc::new(testkit_ports::SteppedClock::new(at(1_796_920_000)));
    let turns = ChatTurnBook::new();
    let recorded = Arc::new(Recorded::default());
    let mut registry = ToolRegistry::new();
    register_app_commands(
        &mut registry,
        AppCommandDeps {
            app: slot,
            turns: turns.clone(),
            journal: Arc::<Recorded>::clone(&recorded),
            cursors: make_budgeted_cursor_store(clock, ResponseBudget::Characters),
        },
    )
    .expect("앱 명령 도구 등록");
    Built {
        registry,
        turns,
        reviews,
        recorded,
        _app: app,
    }
}

fn call(
    built: &Built,
    name: &str,
    run_id: &AiRunId,
    arguments: &Value,
) -> Result<Value, ToolErrorPayload> {
    let tool = ToolName::try_new(name)
        .map_err(|_invalid| ToolErrorPayload::invalid_input(None, "도구 이름"))?;
    let (_spec, handler) = built.registry.get(&tool).ok_or_else(|| {
        ToolErrorPayload::non_retryable(ToolErrorCode::UnknownTool, None, "미등록")
    })?;
    let object: Map<String, Value> = arguments
        .as_object()
        .cloned()
        .ok_or_else(|| ToolErrorPayload::invalid_input(None, "인자 객체"))?;
    tauri::async_runtime::block_on(handler.invoke(ToolInvocation {
        run_id,
        arguments: &object,
    }))
}

fn chat(turns: &ChatTurnBook, id: &AiRunId) -> crate::ai_runtime::ChatTurnEntry {
    turns.open(
        id,
        ChatTurnRef {
            session: ChatSessionId::try_new("session-1").expect("세션"),
            turn: ChatTurnId::try_new("turn-1").expect("턴"),
        },
    )
}

#[test]
fn only_a_user_chat_can_write_a_journal_review() {
    let built = build();
    let arguments = json!({"entry_id": "4", "text": "실적 발표 날짜를 함께 적어 두면 좋겠습니다."});
    let estimate = AiRunId::try_new("run-estimate").expect("실행");
    let refused = call(&built, "app_add_journal_review", &estimate, &arguments)
        .expect_err("채팅이 아닌 실행");
    assert_eq!(refused.code(), ToolErrorCode::ForbiddenOperation);
    assert!(built.reviews.written.read().expect("잠금").is_empty());
    assert!(built.recorded.0.read().expect("잠금").is_empty());
    let run = AiRunId::try_new("run-chat").expect("실행");
    let _turn = chat(&built.turns, &run);
    let written = call(&built, "app_add_journal_review", &run, &arguments).expect("채팅은 쓴다");
    assert_eq!(written.get("entry_id"), Some(&json!("4")));
    assert_eq!(
        *built.reviews.written.read().expect("잠금"),
        vec![(
            JournalEntryId::new(4),
            JournalText::try_new("실적 발표 날짜를 함께 적어 두면 좋겠습니다.").expect("글")
        )]
    );
    assert_eq!(
        *built.recorded.0.read().expect("잠금"),
        vec!["add_journal_review"],
        "AI 명령 감사 기록에 남는다"
    );
}

#[test]
fn deleting_journal_notes_is_never_offered_to_the_ai() {
    let built = build();
    let run = AiRunId::try_new("run-chat").expect("실행");
    let _turn = chat(&built.turns, &run);
    for name in ["app_delete_journal_entry", "app_add_journal_entry"] {
        let missing = call(&built, name, &run, &json!({"entry_id": "4"})).expect_err("미등록");
        assert_eq!(missing.code(), ToolErrorCode::UnknownTool, "{name}");
    }
}
