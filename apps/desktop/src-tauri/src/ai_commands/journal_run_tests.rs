use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use application::{
    AiRunId, InformationError, JournalRemoval, JournalReviewError, JournalWriteError, RunPurpose,
    SystemPortError, ToolName,
};
use domain::{
    CalendarDate, CalendarYear, DayNumber, JournalDay, JournalEntry, JournalEntryId, JournalReview,
    JournalText, MonthNumber, Nanosecond, OffsetSeconds, Timestamp, UnixSeconds,
};
use mcp_server::{
    ResponseBudget, ToolAccessKind, ToolErrorCode, ToolErrorPayload, ToolInvocation, ToolRegistry,
    make_budgeted_cursor_store,
};
use serde_json::{Map, Value, json};
use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};

use super::{
    AiCommandJournal, AiCommandRecord, AppCommandDeps, AppCommandSlot, register_app_commands,
};
use crate::ai_runtime::{
    ChatTurnBook, McpRunLink, McpRunSession, McpToolScope, RunMcpHost, mcp_tool_scope,
};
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
    reviews: AtomicUsize,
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
        let _previous = self.reviews.fetch_add(1, Ordering::SeqCst);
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

fn one_day() -> Vec<JournalDay> {
    let date = CalendarDate::from_parts(
        CalendarYear::new(2026),
        MonthNumber::new(12),
        DayNumber::new(11),
    )
    .expect("날짜");
    vec![JournalDay {
        date,
        entries: vec![JournalEntry {
            id: JournalEntryId::new(1),
            date,
            text: JournalText::try_new("신호를 기다렸다").expect("글"),
            written_at: at(1_796_914_801),
        }],
    }]
}

fn build() -> Built {
    let notes = Arc::new(Notes {
        days: one_day(),
        reads: AtomicUsize::new(0),
        reviews: AtomicUsize::new(0),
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
            cursors: make_budgeted_cursor_store(clock, ResponseBudget::Characters),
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

fn call(
    registry: &ToolRegistry,
    tool: &str,
    run_id: &AiRunId,
    arguments: &Value,
) -> Result<Value, ToolErrorPayload> {
    let name = ToolName::try_new(tool)
        .map_err(|_invalid| ToolErrorPayload::invalid_input(None, "도구 이름"))?;
    let (_spec, handler) = registry.get(&name).ok_or_else(|| {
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

fn read_during_review(built: &Built, review: &AiRunId) -> Value {
    let _entry = built.turns.open_journal_review(review);
    call(&built.registry, "app_get_journal", review, &json!({})).expect("읽기")
}

#[test]
fn daily_review_run_reads_the_journal_only_while_it_is_registered() {
    let built = build();
    let review = run("journal-review-1796920000-1");
    let page = read_during_review(&built, &review);
    assert_eq!(page.get("items_field"), Some(&json!("notes")));
    assert_eq!(built.notes.reads.load(Ordering::SeqCst), 1);
    let after =
        call(&built.registry, "app_get_journal", &review, &json!({})).expect_err("끝난 리뷰 실행");
    assert_eq!(after.code(), ToolErrorCode::ForbiddenOperation);
    assert_eq!(built.notes.reads.load(Ordering::SeqCst), 1);
}

#[test]
fn daily_review_run_cannot_write_a_review_through_the_tool() {
    let built = build();
    let review = run("journal-review-1796920000-2");
    let _entry = built.turns.open_journal_review(&review);
    let refused = call(
        &built.registry,
        "app_add_journal_review",
        &review,
        &json!({ "entry_id": "1", "text": "도구로 쓰는 리뷰" }),
    )
    .expect_err("리뷰 실행의 쓰기");
    assert_eq!(refused.code(), ToolErrorCode::ForbiddenOperation);
    assert_eq!(built.notes.reviews.load(Ordering::SeqCst), 0);
}

#[test]
fn unregistered_analysis_run_cannot_read_the_journal() {
    let built = build();
    let refused = call(
        &built.registry,
        "app_get_journal",
        &run("journal-review-forged"),
        &json!({}),
    )
    .expect_err("장부에 없는 실행");
    assert_eq!(refused.code(), ToolErrorCode::ForbiddenOperation);
    assert_eq!(built.notes.reads.load(Ordering::SeqCst), 0);
}

#[test]
fn daily_review_runs_get_only_read_only_tools() {
    let built = build();
    let view = built.registry.read_only();
    let names: Vec<String> = view
        .tool_names()
        .iter()
        .map(|name| name.as_str().to_owned())
        .collect();
    assert!(names.iter().any(|name| name == "app_get_journal"));
    assert!(!names.iter().any(|name| name == "app_add_journal_review"));
    assert!(view.tool_names().iter().all(|name| {
        view.get(name)
            .is_some_and(|(spec, _tool)| spec.access() == ToolAccessKind::ReadOnly)
    }));
    assert!(built.registry.tool_names().iter().any(|name| {
        built
            .registry
            .get(name)
            .is_some_and(|(spec, _tool)| spec.access() == ToolAccessKind::StateChanging)
    }));
    let journal_review = run("journal-review-1796920000-3");
    let _entry = built.turns.open_journal_review(&journal_review);
    let refused = call(
        &view,
        "app_add_journal_review",
        &journal_review,
        &json!({ "entry_id": "1", "text": "글" }),
    )
    .expect_err("목록에 없는 도구");
    assert_eq!(refused.code(), ToolErrorCode::UnknownTool);
}

#[test]
fn only_the_journal_review_purpose_is_limited_to_read_only_tools() {
    for purpose in [
        RunPurpose::Chat,
        RunPurpose::WebCollection,
        RunPurpose::MorningBriefing,
        RunPurpose::IntradayMonitoring,
        RunPurpose::ClosingReview,
        RunPurpose::UsMarketCheck,
        RunPurpose::Estimate,
        RunPurpose::DeepResearch,
        RunPurpose::CandidateDiscovery,
        RunPurpose::WeeklyReview,
        RunPurpose::NewsClassification,
        RunPurpose::NewsSummary,
        RunPurpose::ThesisReview,
        RunPurpose::ClaimVerification,
        RunPurpose::PairedComparison,
    ] {
        assert_eq!(
            mcp_tool_scope(purpose),
            McpToolScope::AllTools,
            "{purpose:?}"
        );
    }
    assert_eq!(
        mcp_tool_scope(RunPurpose::JournalReview),
        McpToolScope::ReadOnly
    );
}

struct UnscopedHost;

struct UnscopedSession;

impl McpRunSession for UnscopedSession {
    fn link(&self) -> Result<McpRunLink, InformationError> {
        Err(InformationError::Unavailable(
            application::ResetTime::NotProvided,
        ))
    }
}

impl RunMcpHost for UnscopedHost {
    type Session = UnscopedSession;

    fn open(&self, _run: &AiRunId) -> Result<Self::Session, InformationError> {
        Ok(UnscopedSession)
    }
}

#[test]
fn a_host_that_cannot_narrow_its_tools_refuses_a_read_only_run() {
    let host = UnscopedHost;
    let id = run("journal-review-1796920000-4");
    host.open_scoped(&id, McpToolScope::AllTools)
        .expect("전체 도구 실행은 연다");
    let refused = host
        .open_scoped(&id, McpToolScope::ReadOnly)
        .err()
        .expect("읽기 전용 실행은 거절한다");
    assert_eq!(
        refused,
        InformationError::Unavailable(application::ResetTime::NotProvided)
    );
}
