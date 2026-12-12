use crate::sql::journal_review_tests as sql_tests;
use crate::{
    Database, DatabasePath, JournalStore, SharedDatabase, SqliteRepositories,
    tests::{Fixture, clock, key, runtime},
};
use application::{
    JournalReadLimit, JournalRemoval, JournalRemovalRepository, JournalRepository,
    JournalReviewAppend, JournalReviewRepository, NewJournalEntry, NewJournalReview,
};
use domain::{
    CalendarDate, CalendarYear, DayNumber, JournalEntryId, JournalReview, JournalReviewId,
    JournalText, MonthNumber, Nanosecond, OffsetSeconds, REVIEWS_PER_ENTRY, Timestamp, UnixSeconds,
};

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

fn entry(seconds: i64) -> NewJournalEntry {
    NewJournalEntry {
        date: CalendarDate::from_parts(
            CalendarYear::new(2026),
            MonthNumber::new(12),
            DayNumber::new(11),
        )
        .expect("날짜"),
        text: JournalText::try_new("메모").expect("글"),
        written_at: at(seconds),
    }
}

fn review(entry: u64, seconds: i64, body: &str) -> NewJournalReview {
    NewJournalReview {
        entry: JournalEntryId::new(entry),
        text: JournalText::try_new(body).expect("글"),
        written_at: at(seconds),
        cap: REVIEWS_PER_ENTRY,
    }
}

#[test]
fn reviews_round_trip_per_entry_through_the_shared_repositories() {
    let fixture = Fixture::new();
    let path = DatabasePath::new(fixture.path());
    runtime().block_on(async {
        let shared = SharedDatabase::new();
        let repos = SqliteRepositories::new(shared.clone());
        shared
            .install(Database::open(&path, &key(), &clock()).expect("열기"))
            .await;
        let first = repos.append_journal_entry(&entry(100)).await.expect("글");
        let second = repos.append_journal_entry(&entry(200)).await.expect("글");
        let later = review(*second.as_u64(), 400, "두 번째 글의 나중 리뷰");
        let earlier = review(*second.as_u64(), 300, "두 번째 글의 먼저 리뷰");
        let other = review(*first.as_u64(), 500, "첫 글 리뷰");
        let mut outcomes = Vec::new();
        for fresh in [&later, &earlier, &other] {
            outcomes.push(repos.append_journal_review(fresh).await.expect("리뷰"));
        }
        assert_eq!(
            outcomes,
            vec![
                JournalReviewAppend::Added(JournalReviewId::new(1)),
                JournalReviewAppend::Added(JournalReviewId::new(2)),
                JournalReviewAppend::Added(JournalReviewId::new(3)),
            ]
        );
        let read = repos
            .recent_journal_reviews(JournalReadLimit::RECENT)
            .await
            .expect("읽기");
        let expected = vec![
            JournalReview {
                id: JournalReviewId::new(3),
                entry: first,
                text: other.text.clone(),
                written_at: other.written_at,
            },
            JournalReview {
                id: JournalReviewId::new(2),
                entry: second,
                text: earlier.text.clone(),
                written_at: earlier.written_at,
            },
            JournalReview {
                id: JournalReviewId::new(1),
                entry: second,
                text: later.text.clone(),
                written_at: later.written_at,
            },
        ];
        assert_eq!(read, expected);
        shared.close().await.expect("닫기");
    });
}

#[test]
fn reviews_refuse_missing_entries_and_stop_at_the_cap() {
    let fixture = Fixture::new();
    let db = Database::open(&DatabasePath::new(fixture.path()), &key(), &clock()).expect("열기");
    runtime().block_on(async {
        let store = JournalStore::new(&db);
        assert_eq!(
            store
                .append_journal_review(&review(1, 10, "없는 글"))
                .await
                .expect("응답"),
            JournalReviewAppend::NoEntry
        );
        assert_eq!(
            store
                .append_journal_review(&review(u64::MAX, 10, "범위 밖 번호"))
                .await
                .expect("응답"),
            JournalReviewAppend::NoEntry
        );
        let id = store.append_journal_entry(&entry(1)).await.expect("글");
        for index in 0..5_i64 {
            let outcome = store
                .append_journal_review(&review(*id.as_u64(), index, "리뷰"))
                .await
                .expect("응답");
            assert_ne!(outcome, JournalReviewAppend::NoEntry);
            assert_ne!(outcome, JournalReviewAppend::Full);
        }
        assert_eq!(
            store
                .append_journal_review(&review(*id.as_u64(), 9, "여섯 번째"))
                .await
                .expect("응답"),
            JournalReviewAppend::Full
        );
        let read = store
            .recent_journal_reviews(JournalReadLimit::RECENT)
            .await
            .expect("읽기");
        assert_eq!(read.len(), 5);
    });
}

#[test]
fn removing_an_entry_removes_its_reviews_and_is_repeatable() {
    let fixture = Fixture::new();
    let db = Database::open(&DatabasePath::new(fixture.path()), &key(), &clock()).expect("열기");
    runtime().block_on(async {
        let store = JournalStore::new(&db);
        let gone = store.append_journal_entry(&entry(1)).await.expect("글");
        let kept = store.append_journal_entry(&entry(2)).await.expect("글");
        for target in [gone, kept] {
            let _added = store
                .append_journal_review(&review(*target.as_u64(), 3, "리뷰"))
                .await
                .expect("리뷰");
        }
        assert_eq!(
            store.remove_journal_entry(gone).await.expect("지우기"),
            JournalRemoval::Removed
        );
        assert_eq!(
            store.remove_journal_entry(gone).await.expect("다시 지우기"),
            JournalRemoval::AlreadyGone
        );
        assert_eq!(
            store
                .remove_journal_entry(JournalEntryId::new(u64::MAX))
                .await
                .expect("범위 밖"),
            JournalRemoval::AlreadyGone
        );
        let entries = store
            .recent_journal_entries(JournalReadLimit::RECENT)
            .await
            .expect("글 읽기");
        assert_eq!(
            entries.iter().map(|item| item.id).collect::<Vec<_>>(),
            vec![kept]
        );
        let reviews = store
            .recent_journal_reviews(JournalReadLimit::RECENT)
            .await
            .expect("리뷰 읽기");
        assert_eq!(
            reviews.iter().map(|item| item.entry).collect::<Vec<_>>(),
            vec![kept]
        );
    });
}

#[test]
fn reviews_follow_the_recent_entry_window() {
    let fixture = Fixture::new();
    let db = Database::open(&DatabasePath::new(fixture.path()), &key(), &clock()).expect("열기");
    runtime().block_on(async {
        let store = JournalStore::new(&db);
        let oldest = store.append_journal_entry(&entry(1)).await.expect("글");
        let _old_review = store
            .append_journal_review(&review(*oldest.as_u64(), 2, "오래된 글 리뷰"))
            .await
            .expect("리뷰");
        for index in 0_i64..500 {
            let _id = store
                .append_journal_entry(&entry(10_i64.wrapping_add(index)))
                .await
                .expect("글");
        }
        let reviews = store
            .recent_journal_reviews(JournalReadLimit::RECENT)
            .await
            .expect("읽기");
        assert_eq!(reviews, Vec::new());
    });
}

#[test]
fn review_table_checks_its_columns() {
    let fixture = Fixture::new();
    let db = Database::open(&DatabasePath::new(fixture.path()), &key(), &clock()).expect("열기");
    runtime().block_on(async {
        let _id = JournalStore::new(&db)
            .append_journal_entry(&entry(1))
            .await
            .expect("글");
        for statement in [
            sql_tests::ORPHAN_REVIEW,
            sql_tests::EMPTY_REVIEW,
            sql_tests::LONG_REVIEW,
        ] {
            db.write(move |tx| tx.execute(statement, []))
                .await
                .expect_err("거부");
        }
    });
}

#[test]
fn review_migration_file_matches_the_embedded_statement() {
    assert_eq!(
        std::fs::read_to_string("migrations/0031_journal_reviews.sql").expect("파일"),
        crate::sql::journal_review::CREATE
    );
}
