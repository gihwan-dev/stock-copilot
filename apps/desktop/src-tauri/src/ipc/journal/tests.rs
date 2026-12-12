use std::sync::{Arc, RwLock};

use application::{JournalRemoval, JournalReviewError};
use application::{JournalWriteError, RetryDelay, SystemFailure, SystemPort, SystemPortError};
use domain::JournalReview;
use domain::{
    CalendarDate, CalendarYear, DayNumber, JournalDay, JournalEntry, JournalEntryId, JournalText,
    MonthNumber, Nanosecond, OffsetSeconds, TimeError, Timestamp, UnixSeconds,
};
use tauri::test::{mock_builder, mock_context, noop_assets};

use super::{
    AddJournalEntryRequest, GetJournalRequest, JournalIpcState, JournalScope, JournalSource,
    UiJournalDay, UiJournalEntry, add_journal_entry, get_journal,
};
use crate::ipc::error::IpcErrorKind;
use crate::ipc::state::BoxFuture;

fn date(day: u8) -> CalendarDate {
    CalendarDate::from_parts(
        CalendarYear::new(2026),
        MonthNumber::new(12),
        DayNumber::new(day),
    )
    .expect("날짜")
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn entry(id: u64, day: u8, seconds: i64, text: &str) -> JournalEntry {
    JournalEntry {
        id: JournalEntryId::new(id),
        date: date(day),
        text: JournalText::try_new(text).expect("글"),
        written_at: at(seconds),
    }
}

fn broken() -> SystemPortError {
    SystemPortError::new(
        SystemPort::Repository,
        SystemFailure::Unavailable(RetryDelay::Unknown),
    )
}

enum Mode {
    Working,
    Broken,
    BadClock,
}

struct Fake {
    mode: Mode,
    written: RwLock<Vec<JournalText>>,
}

impl Fake {
    fn new(mode: Mode) -> Arc<Self> {
        Arc::new(Self {
            mode,
            written: RwLock::new(Vec::new()),
        })
    }
}

impl JournalSource for Fake {
    fn days(&self) -> BoxFuture<'_, Result<Vec<JournalDay>, SystemPortError>> {
        Box::pin(async move {
            match self.mode {
                Mode::Working | Mode::BadClock => Ok(vec![
                    JournalDay {
                        date: date(11),
                        entries: vec![entry(3, 11, 1_796_914_800, "환율이 올랐다")],
                    },
                    JournalDay {
                        date: date(10),
                        entries: vec![
                            entry(1, 10, 1_796_860_800, "반도체 비중 점검"),
                            entry(2, 10, 1_796_864_400, "내일 다시 본다"),
                        ],
                    },
                ]),
                Mode::Broken => Err(broken()),
            }
        })
    }

    fn write(&self, text: JournalText) -> BoxFuture<'_, Result<JournalEntry, JournalWriteError>> {
        Box::pin(async move {
            match self.mode {
                Mode::Working => {
                    self.written.write().expect("잠금").push(text.clone());
                    Ok(JournalEntry {
                        id: JournalEntryId::new(7),
                        date: date(11),
                        text,
                        written_at: at(1_796_918_400),
                    })
                }
                Mode::Broken => Err(JournalWriteError::Storage(broken())),
                Mode::BadClock => Err(JournalWriteError::Time(TimeError::Overflow)),
            }
        })
    }

    fn reviews(&self) -> BoxFuture<'_, Result<Vec<JournalReview>, SystemPortError>> {
        Box::pin(std::future::ready(match self.mode {
            Mode::Working | Mode::BadClock => Ok(Vec::new()),
            Mode::Broken => Err(broken()),
        }))
    }

    fn review(
        &self,
        _entry: JournalEntryId,
        _text: JournalText,
    ) -> BoxFuture<'_, Result<JournalReview, JournalReviewError>> {
        Box::pin(std::future::ready(Err(JournalReviewError::NoEntry)))
    }

    fn remove(
        &self,
        _entry: JournalEntryId,
    ) -> BoxFuture<'_, Result<JournalRemoval, SystemPortError>> {
        Box::pin(std::future::ready(Ok(JournalRemoval::AlreadyGone)))
    }
}

fn recent() -> GetJournalRequest {
    GetJournalRequest {
        scope: JournalScope::Recent,
    }
}

fn written(text: &str) -> AddJournalEntryRequest {
    AddJournalEntryRequest {
        text: text.to_owned(),
    }
}

fn app_with(source: Option<Arc<Fake>>) -> tauri::App<tauri::test::MockRuntime> {
    let app = mock_builder()
        .build(mock_context(noop_assets()))
        .expect("mock app");
    if let Some(fake) = source {
        let _managed = tauri::Manager::manage(&app, JournalIpcState::from_source(fake));
    }
    app
}

#[test]
fn get_journal_shows_days_in_korean_time() {
    let missing =
        tauri::async_runtime::block_on(get_journal(app_with(None).handle().clone(), recent()))
            .expect_err("상태 없음");
    assert_eq!(missing.kind, IpcErrorKind::NoData);
    let app = app_with(Some(Fake::new(Mode::Working)));
    let shown =
        tauri::async_runtime::block_on(get_journal(app.handle().clone(), recent())).expect("일지");
    assert_eq!(
        shown.as_of.as_deref(),
        Some("2026-12-11T00:00:00+09:00"),
        "기준 시점은 마지막으로 적은 시각"
    );
    assert_eq!(
        shown.days,
        vec![
            UiJournalDay {
                date: String::from("2026-12-11T00:00:00+09:00"),
                entries: vec![UiJournalEntry {
                    id: String::from("3"),
                    text: String::from("환율이 올랐다"),
                    written_at: String::from("2026-12-11T00:00:00+09:00"),
                    symbols: Vec::new(),
                    reviews: Vec::new(),
                }],
            },
            UiJournalDay {
                date: String::from("2026-12-10T00:00:00+09:00"),
                entries: vec![
                    UiJournalEntry {
                        id: String::from("1"),
                        text: String::from("반도체 비중 점검"),
                        written_at: String::from("2026-12-10T09:00:00+09:00"),
                        symbols: Vec::new(),
                        reviews: Vec::new(),
                    },
                    UiJournalEntry {
                        id: String::from("2"),
                        text: String::from("내일 다시 본다"),
                        written_at: String::from("2026-12-10T10:00:00+09:00"),
                        symbols: Vec::new(),
                        reviews: Vec::new(),
                    },
                ],
            },
        ]
    );
    let failed = tauri::async_runtime::block_on(get_journal(
        app_with(Some(Fake::new(Mode::Broken))).handle().clone(),
        recent(),
    ))
    .expect_err("저장소 실패");
    assert_eq!(failed.kind, IpcErrorKind::Retryable);
    let _refused = serde_json::from_str::<GetJournalRequest>(r#"{"scope":"recent","extra":1}"#)
        .expect_err("모르는 필드");
    let _unknown =
        serde_json::from_str::<GetJournalRequest>(r#"{"scope":"all"}"#).expect_err("모르는 범위");
}

#[test]
fn add_journal_entry_validates_and_returns_the_saved_entry() {
    let fake = Fake::new(Mode::Working);
    let app = app_with(Some(Arc::clone(&fake)));
    let blank =
        tauri::async_runtime::block_on(add_journal_entry(app.handle().clone(), written("  \n ")))
            .expect_err("빈 글");
    assert_eq!(blank.kind, IpcErrorKind::UserFixable);
    let long = tauri::async_runtime::block_on(add_journal_entry(
        app.handle().clone(),
        written(&"가".repeat(4_001)),
    ))
    .expect_err("긴 글");
    assert_eq!(long.kind, IpcErrorKind::UserFixable);
    assert!(fake.written.read().expect("잠금").is_empty());
    let saved = tauri::async_runtime::block_on(add_journal_entry(
        app.handle().clone(),
        written("  오늘은 관망한다\n"),
    ))
    .expect("저장");
    assert_eq!(saved.date, "2026-12-11T00:00:00+09:00");
    assert_eq!(
        saved.entry,
        UiJournalEntry {
            id: String::from("7"),
            text: String::from("오늘은 관망한다"),
            written_at: String::from("2026-12-11T01:00:00+09:00"),
            symbols: Vec::new(),
            reviews: Vec::new(),
        }
    );
    assert_eq!(
        *fake.written.read().expect("잠금"),
        vec![JournalText::try_new("오늘은 관망한다").expect("글")]
    );
    let _refused =
        serde_json::from_str::<AddJournalEntryRequest>(r#"{"text":"메모","symbol":"005930"}"#)
            .expect_err("모르는 필드");
}

#[test]
fn add_journal_entry_maps_failures() {
    let missing = tauri::async_runtime::block_on(add_journal_entry(
        app_with(None).handle().clone(),
        written("메모"),
    ))
    .expect_err("상태 없음");
    assert_eq!(missing.kind, IpcErrorKind::NoData);
    let broken = tauri::async_runtime::block_on(add_journal_entry(
        app_with(Some(Fake::new(Mode::Broken))).handle().clone(),
        written("메모"),
    ))
    .expect_err("저장 실패");
    assert_eq!(broken.kind, IpcErrorKind::Retryable);
    let clock = tauri::async_runtime::block_on(add_journal_entry(
        app_with(Some(Fake::new(Mode::BadClock))).handle().clone(),
        written("메모"),
    ))
    .expect_err("시각 실패");
    assert_eq!(clock.kind, IpcErrorKind::Bug);
}
