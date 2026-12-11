use crate::sql::journal_tests as sql_tests;
use crate::{
    Database, DatabasePath, JournalStore, SharedDatabase, SqliteRepositories,
    tests::{Fixture, clock, key, runtime},
};
use application::{JournalReadLimit, JournalRepository, NewJournalEntry};
use domain::{
    CalendarDate, CalendarYear, DayNumber, JournalEntry, JournalEntryId, JournalText, MonthNumber,
    Nanosecond, OffsetSeconds, Timestamp, UnixSeconds,
};

fn at(seconds: i64, nanos: u32) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(nanos),
        OffsetSeconds::new(32_400),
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

fn fresh(day: u8, seconds: i64, nanos: u32, body: &str) -> NewJournalEntry {
    NewJournalEntry {
        date: date(day),
        text: JournalText::try_new(body).expect("글"),
        written_at: at(seconds, nanos),
    }
}

#[test]
fn entries_round_trip_newest_first_through_the_shared_repositories() {
    let fixture = Fixture::new();
    let path = DatabasePath::new(fixture.path());
    runtime().block_on(async {
        let shared = SharedDatabase::new();
        let repos = SqliteRepositories::new(shared.clone());
        shared
            .install(Database::open(&path, &key(), &clock()).expect("열기"))
            .await;
        let first = fresh(10, 1_796_900_000, 0, "반도체 비중이 높다.\n내일 다시 본다.");
        let second = fresh(
            11,
            1_796_920_000,
            5,
            "환율이 올라 미국 주식 평가가 좋아졌다",
        );
        let same_second = fresh(11, 1_796_920_000, 5, "같은 순간 두 번째 메모");
        let mut ids = Vec::new();
        for entry in [&first, &second, &same_second] {
            ids.push(repos.append_journal_entry(entry).await.expect("저장"));
        }
        assert_eq!(
            ids,
            vec![
                JournalEntryId::new(1),
                JournalEntryId::new(2),
                JournalEntryId::new(3)
            ]
        );
        let read = repos
            .recent_journal_entries(JournalReadLimit::RECENT)
            .await
            .expect("읽기");
        let expected: Vec<JournalEntry> = [(3, &same_second), (2, &second), (1, &first)]
            .into_iter()
            .map(|(id, entry)| JournalEntry {
                id: JournalEntryId::new(id),
                date: entry.date,
                text: entry.text.clone(),
                written_at: entry.written_at,
            })
            .collect();
        assert_eq!(read, expected);
        shared.close().await.expect("닫기");
    });
}

#[test]
fn recent_read_stops_at_the_limit() {
    let fixture = Fixture::new();
    let db = Database::open(&DatabasePath::new(fixture.path()), &key(), &clock()).expect("열기");
    runtime().block_on(async {
        let store = JournalStore::new(&db);
        for index in 0_i64..502 {
            store
                .append_journal_entry(&fresh(11, 1_796_900_000_i64.wrapping_add(index), 0, "메모"))
                .await
                .expect("저장");
        }
        let read = store
            .recent_journal_entries(JournalReadLimit::RECENT)
            .await
            .expect("읽기");
        assert_eq!(read.len(), 500);
        assert_eq!(
            read.first().map(|entry| entry.id),
            Some(JournalEntryId::new(502))
        );
        assert_eq!(
            read.last().map(|entry| entry.id),
            Some(JournalEntryId::new(3))
        );
    });
}

#[test]
fn journal_table_checks_its_columns() {
    let fixture = Fixture::new();
    let db = Database::open(&DatabasePath::new(fixture.path()), &key(), &clock()).expect("열기");
    runtime().block_on(async {
        for statement in [
            sql_tests::EMPTY_BODY,
            sql_tests::BAD_MONTH,
            sql_tests::BAD_OFFSET,
            sql_tests::LONG_BODY,
        ] {
            db.write(move |tx| tx.execute(statement, []))
                .await
                .expect_err("거부");
        }
        db.write(|tx| tx.execute(sql_tests::KOREAN_LIMIT_BODY, []))
            .await
            .expect("한글 4000자는 받는다");
        let read = JournalStore::new(&db)
            .recent_journal_entries(JournalReadLimit::RECENT)
            .await
            .expect("읽기");
        assert_eq!(
            read.first()
                .map(|entry| entry.text.as_str().chars().count()),
            Some(4_000)
        );
    });
}

#[test]
fn migration_file_matches_the_embedded_statement() {
    assert_eq!(
        std::fs::read_to_string("migrations/0030_journal_entries.sql").expect("파일"),
        crate::sql::journal::CREATE
    );
}
