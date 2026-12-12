use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use application::{
    AiRunId, ChatSessionId, ChatTurnId, JournalWriteError, SystemPortError, ToolName,
};
use application::{JournalRemoval, JournalReviewError};
use domain::JournalReview;
use domain::{
    CalendarDate, CalendarYear, DayNumber, JournalDay, JournalEntry, JournalEntryId, JournalText,
    MonthNumber, Nanosecond, OffsetSeconds, Timestamp, UnixSeconds,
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

struct SilentJournal;

impl AiCommandJournal for SilentJournal {
    fn record(&self, _record: AiCommandRecord) -> BoxFuture<'_, ()> {
        Box::pin(std::future::ready(()))
    }
}

struct Notes {
    days: Vec<JournalDay>,
    reads: AtomicUsize,
}

impl JournalSource for Notes {
    fn days(&self) -> BoxFuture<'_, Result<Vec<JournalDay>, SystemPortError>> {
        let _previous = self.reads.fetch_add(1, Ordering::SeqCst);
        Box::pin(std::future::ready(Ok(self.days.clone())))
    }

    fn write(&self, _text: JournalText) -> BoxFuture<'_, Result<JournalEntry, JournalWriteError>> {
        Box::pin(std::future::pending())
    }

    fn reviews(&self) -> BoxFuture<'_, Result<Vec<JournalReview>, SystemPortError>> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }

    fn review(
        &self,
        _entry: JournalEntryId,
        _text: JournalText,
    ) -> BoxFuture<'_, Result<JournalReview, JournalReviewError>> {
        Box::pin(std::future::pending())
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
    notes: Arc<Notes>,
    _app: tauri::App<MockRuntime>,
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn date(day: u8) -> CalendarDate {
    CalendarDate::from_parts(
        CalendarYear::new(2026),
        MonthNumber::new(12),
        DayNumber::new(day),
    )
    .expect("날짜")
}

fn note(id: u64, seconds: i64, text: &str) -> JournalEntry {
    JournalEntry {
        id: JournalEntryId::new(id),
        date: date(11),
        text: JournalText::try_new(text).expect("글"),
        written_at: at(seconds),
    }
}

fn heavy_day() -> Vec<JournalDay> {
    let mut entries: Vec<JournalEntry> = (1..=9_u64)
        .zip(1_796_914_801_i64..=1_796_914_809)
        .map(|(id, seconds)| note(id, seconds, &format!("{id}{}", "가".repeat(3_998))))
        .collect();
    entries.push(note(10, 1_796_914_900, &"😀".repeat(4_000)));
    vec![
        JournalDay {
            date: date(11),
            entries,
        },
        JournalDay {
            date: date(10),
            entries: vec![JournalEntry {
                date: date(10),
                ..note(11, 1_796_828_400, "전날 적은 짧은 글")
            }],
        },
    ]
}

fn build(budget: ResponseBudget) -> Built {
    let notes = Arc::new(Notes {
        days: heavy_day(),
        reads: AtomicUsize::new(0),
    });
    let source: Arc<dyn JournalSource> = Arc::<Notes>::clone(&notes);
    let app = mock_builder()
        .manage(JournalIpcState::from_source(source))
        .build(mock_context(noop_assets()))
        .expect("앱");
    let slot = Arc::new(AppCommandSlot::<MockRuntime>::default());
    let _bound = slot.bind(app.handle().clone());
    let clock = Arc::new(testkit_ports::SteppedClock::new(at(1_796_920_000)));
    let turns = ChatTurnBook::new();
    let mut registry = ToolRegistry::new();
    register_app_commands(
        &mut registry,
        AppCommandDeps {
            app: slot,
            turns: turns.clone(),
            journal: Arc::new(SilentJournal),
            cursors: make_budgeted_cursor_store(clock, budget),
        },
    )
    .expect("앱 명령 도구 등록");
    Built {
        registry,
        turns,
        notes,
        _app: app,
    }
}

fn run(name: &str) -> AiRunId {
    AiRunId::try_new(name).expect("실행 ID")
}

fn open_chat(turns: &ChatTurnBook, id: &AiRunId) -> crate::ai_runtime::ChatTurnEntry {
    turns.open(
        id,
        ChatTurnRef {
            session: ChatSessionId::try_new("session-1").expect("세션"),
            turn: ChatTurnId::try_new("turn-1").expect("턴"),
        },
    )
}

fn read(built: &Built, run_id: &AiRunId, arguments: &Value) -> Result<Value, ToolErrorPayload> {
    let name = ToolName::try_new("app_get_journal")
        .map_err(|_invalid| ToolErrorPayload::invalid_input(None, "도구 이름"))?;
    let (_spec, handler) = built.registry.get(&name).ok_or_else(|| {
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

fn every_page(built: &Built, run_id: &AiRunId) -> Vec<Value> {
    let mut pages = vec![read(built, run_id, &json!({})).expect("첫 페이지")];
    while let Some(cursor) = pages
        .last()
        .and_then(|page| page.get("next_cursor"))
        .and_then(Value::as_str)
        .map(str::to_owned)
    {
        assert!(pages.len() < 20, "커서가 끝나야 한다");
        pages.push(read(built, run_id, &json!({ "cursor": cursor })).expect("다음 페이지"));
    }
    pages
}

#[test]
fn runs_that_are_not_user_chats_cannot_read_the_journal() {
    let built = build(ResponseBudget::Characters);
    let refused = read(&built, &run("run-estimate"), &json!({})).expect_err("채팅이 아닌 실행");
    assert_eq!(refused.code(), ToolErrorCode::ForbiddenOperation);
    assert_eq!(
        built.notes.reads.load(Ordering::SeqCst),
        0,
        "일지를 읽지 않는다"
    );
    let chat = run("run-chat");
    let _turn = open_chat(&built.turns, &chat);
    let page = read(&built, &chat, &json!({})).expect("채팅은 읽는다");
    assert_eq!(page.get("items_field"), Some(&json!("notes")));
    assert_eq!(built.notes.reads.load(Ordering::SeqCst), 1);
}

#[test]
fn a_day_larger_than_one_page_is_still_read_to_the_end() {
    for budget in [ResponseBudget::Characters, ResponseBudget::AI_CLI_RELAY] {
        let built = build(budget);
        let chat = run("run-chat");
        let _turn = open_chat(&built.turns, &chat);
        let pages = every_page(&built, &chat);
        assert!(pages.len() > 1, "한 날이 여러 페이지로 나뉜다");
        let texts: Vec<String> = pages
            .iter()
            .flat_map(|page| {
                page.get("items")
                    .and_then(Value::as_array)
                    .cloned()
                    .expect("목록")
            })
            .map(|item| {
                item.get("text")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .expect("글")
            })
            .collect();
        assert_eq!(texts.len(), 11, "{budget:?}");
        assert_eq!(texts.last().map(String::as_str), Some("전날 적은 짧은 글"));
        assert!(texts.first().is_some_and(|text| text.starts_with('1')));
        assert_eq!(
            pages.first().and_then(|page| page.get("total")),
            Some(&json!(11_u64))
        );
    }
}

#[test]
fn every_note_carries_its_korean_date_and_time() {
    let built = build(ResponseBudget::Characters);
    let chat = run("run-chat");
    let _turn = open_chat(&built.turns, &chat);
    let pages = every_page(&built, &chat);
    let last = pages
        .iter()
        .flat_map(|page| {
            page.get("items")
                .and_then(Value::as_array)
                .cloned()
                .expect("목록")
        })
        .last()
        .expect("마지막 글");
    assert_eq!(last.get("date"), Some(&json!("2026-12-10T00:00:00+09:00")));
    assert_eq!(
        last.get("written_at"),
        Some(&json!("2026-12-10T00:00:00+09:00"))
    );
    assert_eq!(
        pages.first().and_then(|page| page.get("last_written_at")),
        Some(&json!("2026-12-11T00:01:40+09:00"))
    );
}
