use std::sync::{Arc, RwLock};

use application::{
    JournalRemoval, JournalReviewError, JournalWriteError, RetryDelay, SystemFailure, SystemPort,
    SystemPortError,
};
use domain::{
    CalendarDate, CalendarYear, CommonShare, Currency, DayNumber, DisplayInstrumentName,
    InstrumentId, JournalDay, JournalEntry, JournalEntryId, JournalReview, JournalReviewId,
    JournalText, KoreanMasterDetail, LiquidationTrading, ListingStatus, MasterCode,
    MasterInstrument, MasterInstrumentRow, MasterSecurityType, MonthNumber, Nanosecond, NxtTrading,
    OffsetSeconds, Symbol, Timestamp, TradingSuspension, UnixSeconds,
};
use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};

use super::{
    AddJournalEntryRequest, AddJournalReviewRequest, DeleteJournalEntryRequest, GetJournalRequest,
    JournalIpcState, JournalScope, JournalSource, UiJournal, UiJournalMarket, UiJournalRemoval,
    UiJournalReview, UiJournalSymbol, add_journal_entry, add_journal_review, delete_journal_entry,
    get_journal, get_journal_notes,
};
use crate::holdings_link::InstrumentDirectory;
use crate::ipc::error::IpcErrorKind;
use crate::ipc::state::BoxFuture;
use crate::ipc::tests::assert_response_snapshot;

const DAY_SECONDS: i64 = 86_400;
const DEC_10_KST_MIDNIGHT: i64 = 1_796_828_400;

fn date(day: u8) -> CalendarDate {
    CalendarDate::from_parts(
        CalendarYear::new(2026),
        MonthNumber::new(12),
        DayNumber::new(day),
    )
    .expect("날짜")
}

fn kst(day: u8, hour: i64, minute: i64) -> Timestamp {
    let offset = i64::from(day).wrapping_sub(10).wrapping_mul(DAY_SECONDS);
    Timestamp::from_parts(
        UnixSeconds::new(
            DEC_10_KST_MIDNIGHT
                .wrapping_add(offset)
                .wrapping_add(hour.wrapping_mul(3_600))
                .wrapping_add(minute.wrapping_mul(60)),
        ),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

fn entry(id: u64, day: u8, (hour, minute): (i64, i64), text: &str) -> JournalEntry {
    JournalEntry {
        id: JournalEntryId::new(id),
        date: date(day),
        text: JournalText::try_new(text).expect("글"),
        written_at: kst(day, hour, minute),
    }
}

fn review(id: u64, entry: u64, at: Timestamp, text: &str) -> JournalReview {
    JournalReview {
        id: JournalReviewId::new(id),
        entry: JournalEntryId::new(entry),
        text: JournalText::try_new(text).expect("글"),
        written_at: at,
    }
}

fn broken() -> SystemPortError {
    SystemPortError::new(
        SystemPort::Repository,
        SystemFailure::Unavailable(RetryDelay::Unknown),
    )
}

fn sample_days() -> Vec<JournalDay> {
    vec![
        JournalDay {
            date: date(11),
            entries: vec![
                entry(
                    3,
                    11,
                    (20, 15),
                    "환율이 올라 미국 주식 평가가 좋아졌다. 내일 아침 브리핑에서 다시 본다.",
                ),
                entry(
                    4,
                    11,
                    (21, 32),
                    "반도체 비중이 생각보다 크다.\n실적 발표 전까지는 더 사지 않는다.",
                ),
            ],
        },
        JournalDay {
            date: date(10),
            entries: vec![
                entry(
                    1,
                    10,
                    (9, 12),
                    "장 초반에 급하게 사고 싶었지만 신호를 기다렸다.",
                ),
                entry(
                    2,
                    10,
                    (15, 48),
                    "배당락일이 다가오는 종목을 정리해 둔다. 삼성전자와 069500 부터 본다.",
                ),
            ],
        },
    ]
}

fn sample_reviews() -> Vec<JournalReview> {
    vec![
        review(
            1,
            1,
            kst(10, 21, 5),
            "신호를 기다린 판단은 정해 둔 원칙과 맞습니다. 다음에는 급하게 사고 싶었던 이유를 한 줄 남겨 두면 돌아볼 때 도움이 됩니다.",
        ),
        review(
            2,
            4,
            kst(11, 22, 10),
            "비중이 크다는 걱정과 계속 모으겠다는 계획이 함께 있습니다. 실적 발표 날짜와 지금 비중을 같이 적어 두면 판단을 다시 볼 때 기준이 됩니다.",
        ),
    ]
}

enum Mode {
    Working,
    Broken,
    NoEntry,
    Full,
    Gone,
}

struct Fake {
    mode: Mode,
    reviewed: RwLock<Vec<(JournalEntryId, JournalText)>>,
    removed: RwLock<Vec<JournalEntryId>>,
}

impl Fake {
    fn new(mode: Mode) -> Arc<Self> {
        Arc::new(Self {
            mode,
            reviewed: RwLock::new(Vec::new()),
            removed: RwLock::new(Vec::new()),
        })
    }
}

impl JournalSource for Fake {
    fn days(&self) -> BoxFuture<'_, Result<Vec<JournalDay>, SystemPortError>> {
        Box::pin(std::future::ready(Ok(sample_days())))
    }

    fn write(&self, text: JournalText) -> BoxFuture<'_, Result<JournalEntry, JournalWriteError>> {
        Box::pin(std::future::ready(Ok(JournalEntry {
            text,
            ..entry(5, 11, (21, 45), "자리")
        })))
    }

    fn reviews(&self) -> BoxFuture<'_, Result<Vec<JournalReview>, SystemPortError>> {
        Box::pin(std::future::ready(match self.mode {
            Mode::Broken => Err(broken()),
            Mode::Working | Mode::NoEntry | Mode::Full | Mode::Gone => Ok(sample_reviews()),
        }))
    }

    fn review(
        &self,
        entry: JournalEntryId,
        text: JournalText,
    ) -> BoxFuture<'_, Result<JournalReview, JournalReviewError>> {
        self.reviewed
            .write()
            .expect("잠금")
            .push((entry, text.clone()));
        Box::pin(std::future::ready(match self.mode {
            Mode::Working | Mode::Gone => Ok(JournalReview {
                id: JournalReviewId::new(3),
                entry,
                text,
                written_at: kst(11, 22, 30),
            }),
            Mode::NoEntry => Err(JournalReviewError::NoEntry),
            Mode::Full => Err(JournalReviewError::Full),
            Mode::Broken => Err(JournalReviewError::Storage(broken())),
        }))
    }

    fn remove(
        &self,
        entry: JournalEntryId,
    ) -> BoxFuture<'_, Result<JournalRemoval, SystemPortError>> {
        self.removed.write().expect("잠금").push(entry);
        Box::pin(std::future::ready(match self.mode {
            Mode::Working | Mode::NoEntry | Mode::Full => Ok(JournalRemoval::Removed),
            Mode::Gone => Ok(JournalRemoval::AlreadyGone),
            Mode::Broken => Err(broken()),
        }))
    }
}

fn master(symbol: &str, name: &str, status: ListingStatus) -> MasterInstrument {
    MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new("KOSPI").expect("시장"),
        symbol: Symbol::try_new(symbol).expect("심볼"),
        instrument_id: InstrumentId::try_new(&format!("inst-{symbol}")).expect("ID"),
        name: DisplayInstrumentName::try_new(name).expect("이름"),
        security_type: MasterSecurityType::from_code(MasterCode::try_new("STOCK").expect("유형")),
        currency: Currency::Krw,
        listing_status: status,
        common_share: CommonShare::Common,
        korean_detail: Some(KoreanMasterDetail {
            liquidation: LiquidationTrading::Regular,
            krx: TradingSuspension::Clear,
            nxt: NxtTrading::Unsupported,
        }),
        observed_at: Timestamp::from_parts(
            UnixSeconds::new(1_000),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각"),
    })
    .expect("마스터")
}

fn directory() -> InstrumentDirectory {
    let found = InstrumentDirectory::default();
    found.replace(&[
        master("005930", "삼성전자", ListingStatus::Active),
        master("069500", "KODEX 200", ListingStatus::Active),
        master("999990", "배당락", ListingStatus::Delisted),
    ]);
    found
}

fn app_with(fake: &Arc<Fake>, listed: Option<InstrumentDirectory>) -> tauri::App<MockRuntime> {
    let source: Arc<dyn JournalSource> = Arc::<Fake>::clone(fake);
    let base = mock_builder().manage(JournalIpcState::from_source(source));
    let managed = match listed {
        Some(directory) => base.manage(directory),
        None => base,
    };
    managed.build(mock_context(noop_assets())).expect("앱")
}

fn recent() -> GetJournalRequest {
    GetJournalRequest {
        scope: JournalScope::Recent,
    }
}

fn reviewing(entry_id: &str, text: &str) -> AddJournalReviewRequest {
    AddJournalReviewRequest {
        entry_id: entry_id.to_owned(),
        text: text.to_owned(),
    }
}

fn deleting(entry_id: &str) -> DeleteJournalEntryRequest {
    DeleteJournalEntryRequest {
        entry_id: entry_id.to_owned(),
    }
}

#[test]
fn get_journal_puts_reviews_and_linked_instruments_under_each_note() {
    let fake = Fake::new(Mode::Working);
    let app = app_with(&fake, Some(directory()));
    let shown =
        tauri::async_runtime::block_on(get_journal(app.handle().clone(), recent())).expect("일지");
    let linked = shown
        .days
        .get(1)
        .and_then(|day| day.entries.get(1))
        .expect("종목이 든 글");
    assert_eq!(
        linked.symbols,
        vec![
            UiJournalSymbol {
                symbol: String::from("005930"),
                market: UiJournalMarket::Kr,
                name: String::from("삼성전자"),
            },
            UiJournalSymbol {
                symbol: String::from("069500"),
                market: UiJournalMarket::Kr,
                name: String::from("KODEX 200"),
            },
        ]
    );
    assert_eq!(linked.reviews, Vec::new());
    let reviewed = shown
        .days
        .first()
        .and_then(|day| day.entries.get(1))
        .expect("리뷰가 달린 글");
    assert_eq!(reviewed.symbols, Vec::new());
    assert_eq!(
        reviewed
            .reviews
            .iter()
            .map(|item| item.id.as_str())
            .collect::<Vec<_>>(),
        vec!["2"]
    );
    assert_response_snapshot("get_journal", &shown);
    let unlinked = tauri::async_runtime::block_on(get_journal(
        app_with(&fake, None).handle().clone(),
        recent(),
    ))
    .expect("종목 목록 없이도 읽는다");
    assert!(
        unlinked
            .days
            .iter()
            .flat_map(|day| &day.entries)
            .all(|item| item.symbols.is_empty())
    );
    let failed = tauri::async_runtime::block_on(get_journal(
        app_with(&Fake::new(Mode::Broken), None).handle().clone(),
        recent(),
    ))
    .expect_err("리뷰 읽기 실패");
    assert_eq!(failed.kind, IpcErrorKind::Retryable);
}

#[test]
fn ai_notes_carry_ids_links_and_review_counts_but_not_review_text() {
    let fake = Fake::new(Mode::Working);
    let app = app_with(&fake, Some(directory()));
    let notes = tauri::async_runtime::block_on(get_journal_notes(app.handle().clone(), recent()))
        .expect("채팅 일지");
    let shape: Vec<(String, usize, usize)> = notes
        .notes
        .iter()
        .map(|note| (note.id.clone(), note.symbols.len(), note.review_count))
        .collect();
    assert_eq!(
        shape,
        vec![
            (String::from("3"), 0, 0),
            (String::from("4"), 0, 1),
            (String::from("1"), 0, 1),
            (String::from("2"), 2, 0),
        ]
    );
    let rendered = serde_json::to_string(&notes).expect("직렬화");
    assert!(!rendered.contains("돌아볼 때"), "리뷰 본문은 넣지 않는다");
}

#[test]
fn add_journal_review_validates_and_returns_the_saved_review() {
    let fake = Fake::new(Mode::Working);
    let app = app_with(&fake, None);
    for (entry_id, text) in [
        ("abc", "리뷰"),
        ("007", "리뷰"),
        ("-1", "리뷰"),
        ("18446744073709551616", "리뷰"),
        ("4", "  \n "),
    ] {
        let refused = tauri::async_runtime::block_on(add_journal_review(
            app.handle().clone(),
            reviewing(entry_id, text),
        ))
        .expect_err("잘못된 요청");
        assert_eq!(refused.kind, IpcErrorKind::UserFixable, "{entry_id}");
    }
    assert!(fake.reviewed.read().expect("잠금").is_empty());
    let saved = tauri::async_runtime::block_on(add_journal_review(
        app.handle().clone(),
        reviewing("4", "  실적 발표 날짜를 함께 적어 두면 좋겠습니다.\n"),
    ))
    .expect("리뷰");
    assert_eq!(saved.entry_id, "4");
    assert_eq!(
        saved.review,
        UiJournalReview {
            id: String::from("3"),
            text: String::from("실적 발표 날짜를 함께 적어 두면 좋겠습니다."),
            written_at: String::from("2026-12-11T22:30:00+09:00"),
        }
    );
    assert_response_snapshot("add_journal_review", &saved);
    let _refused = serde_json::from_str::<AddJournalReviewRequest>(
        r#"{"entry_id":"4","text":"리뷰","date":"2026-12-11"}"#,
    )
    .expect_err("모르는 필드");
}

#[test]
fn add_journal_review_maps_missing_full_and_storage_failures() {
    for (mode, kind) in [
        (Mode::NoEntry, IpcErrorKind::UserFixable),
        (Mode::Full, IpcErrorKind::UserFixable),
        (Mode::Broken, IpcErrorKind::Retryable),
    ] {
        let failed = tauri::async_runtime::block_on(add_journal_review(
            app_with(&Fake::new(mode), None).handle().clone(),
            reviewing("4", "리뷰"),
        ))
        .expect_err("실패");
        assert_eq!(failed.kind, kind);
    }
    let missing = tauri::async_runtime::block_on(add_journal_review(
        mock_builder()
            .build(mock_context(noop_assets()))
            .expect("앱")
            .handle()
            .clone(),
        reviewing("4", "리뷰"),
    ))
    .expect_err("상태 없음");
    assert_eq!(missing.kind, IpcErrorKind::NoData);
}

#[test]
fn delete_journal_entry_removes_once_and_repeats_quietly() {
    let fake = Fake::new(Mode::Working);
    let removed = tauri::async_runtime::block_on(delete_journal_entry(
        app_with(&fake, None).handle().clone(),
        deleting("4"),
    ))
    .expect("지우기");
    assert_eq!(removed.outcome, UiJournalRemoval::Removed);
    assert_eq!(removed.entry_id, "4");
    assert_response_snapshot("delete_journal_entry", &removed);
    assert_eq!(
        *fake.removed.read().expect("잠금"),
        vec![JournalEntryId::new(4)]
    );
    let gone = tauri::async_runtime::block_on(delete_journal_entry(
        app_with(&Fake::new(Mode::Gone), None).handle().clone(),
        deleting("4"),
    ))
    .expect("이미 지움");
    assert_eq!(gone.outcome, UiJournalRemoval::AlreadyGone);
    let bad = tauri::async_runtime::block_on(delete_journal_entry(
        app_with(&fake, None).handle().clone(),
        deleting("x"),
    ))
    .expect_err("잘못된 번호");
    assert_eq!(bad.kind, IpcErrorKind::UserFixable);
    let failed = tauri::async_runtime::block_on(delete_journal_entry(
        app_with(&Fake::new(Mode::Broken), None).handle().clone(),
        deleting("4"),
    ))
    .expect_err("저장소 실패");
    assert_eq!(failed.kind, IpcErrorKind::Retryable);
    assert_eq!(fake.removed.read().expect("잠금").len(), 1);
}

#[test]
fn a_new_entry_comes_back_with_its_links_and_no_reviews() {
    let fake = Fake::new(Mode::Working);
    let saved = tauri::async_runtime::block_on(add_journal_entry(
        app_with(&fake, Some(directory())).handle().clone(),
        AddJournalEntryRequest {
            text: String::from("삼성전자는 오늘 관망한다."),
        },
    ))
    .expect("저장");
    let plain = tauri::async_runtime::block_on(add_journal_entry(
        app_with(&fake, Some(directory())).handle().clone(),
        AddJournalEntryRequest {
            text: String::from("오늘은 관망한다."),
        },
    ))
    .expect("저장");
    assert_eq!(plain.entry.symbols, Vec::new());
    assert_response_snapshot("add_journal_entry", &plain);
    assert_eq!(
        saved
            .entry
            .symbols
            .iter()
            .map(|item| item.symbol.as_str())
            .collect::<Vec<_>>(),
        vec!["005930"]
    );
    assert_eq!(saved.entry.reviews, Vec::new());
}

#[test]
fn links_follow_the_directory_after_it_is_replaced() {
    let fake = Fake::new(Mode::Working);
    let shared = InstrumentDirectory::default();
    shared.replace(&[master("069500", "KODEX 200", ListingStatus::Active)]);
    let app = app_with(&fake, Some(shared.clone()));
    let linked = |journal: &UiJournal| -> Vec<String> {
        journal
            .days
            .get(1)
            .and_then(|day| day.entries.get(1))
            .map_or_else(Vec::new, |entry| {
                entry
                    .symbols
                    .iter()
                    .map(|item| item.symbol.clone())
                    .collect()
            })
    };
    let before =
        tauri::async_runtime::block_on(get_journal(app.handle().clone(), recent())).expect("일지");
    let again =
        tauri::async_runtime::block_on(get_journal(app.handle().clone(), recent())).expect("일지");
    assert_eq!(linked(&before), vec![String::from("069500")]);
    assert_eq!(linked(&again), linked(&before));
    shared.replace(&[
        master("005930", "삼성전자", ListingStatus::Active),
        master("069500", "KODEX 200", ListingStatus::Active),
    ]);
    let after =
        tauri::async_runtime::block_on(get_journal(app.handle().clone(), recent())).expect("일지");
    assert_eq!(
        linked(&after),
        vec![String::from("005930"), String::from("069500")]
    );
}
