use std::future::Future;
use std::pin::Pin;
use std::sync::RwLock;
use std::task::{Context, Poll, Waker};

use domain::{
    JournalEntryId, JournalReview, JournalReviewId, JournalText, Nanosecond, OffsetSeconds,
    REVIEWS_PER_ENTRY, Timestamp, UnixSeconds,
};

use super::{
    JournalRemoval, JournalRemovalRepository, JournalReviewAppend, JournalReviewError,
    JournalReviewRepository, NewJournalReview, ReadJournalReviews, RemoveJournalEntry,
    WriteJournalReview,
};
use crate::{Clock, JournalReadLimit, RetryDelay, SystemFailure, SystemPort, SystemPortError};

fn block_on<F: Future>(future: F) -> F::Output {
    let mut context = Context::from_waker(Waker::noop());
    let mut pinned = Box::pin(future);
    loop {
        match Pin::as_mut(&mut pinned).poll(&mut context) {
            Poll::Ready(value) => return value,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn broken() -> SystemPortError {
    SystemPortError::new(
        SystemPort::Repository,
        SystemFailure::Unavailable(RetryDelay::Unknown),
    )
}

struct FixedClock(Timestamp);

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        self.0
    }
}

fn review(id: u64, entry: u64, seconds: i64) -> JournalReview {
    JournalReview {
        id: JournalReviewId::new(id),
        entry: JournalEntryId::new(entry),
        text: JournalText::try_new("리뷰").expect("글"),
        written_at: at(seconds),
    }
}

struct Store {
    reply: Result<JournalReviewAppend, SystemPortError>,
    appended: RwLock<Vec<NewJournalReview>>,
    stored: Vec<JournalReview>,
    limits: RwLock<Vec<JournalReadLimit>>,
    removed: RwLock<Vec<JournalEntryId>>,
}

impl Store {
    fn replying(reply: Result<JournalReviewAppend, SystemPortError>) -> Self {
        Self {
            reply,
            appended: RwLock::new(Vec::new()),
            stored: Vec::new(),
            limits: RwLock::new(Vec::new()),
            removed: RwLock::new(Vec::new()),
        }
    }
}

impl JournalReviewRepository for Store {
    fn append_journal_review(
        &self,
        review: &NewJournalReview,
    ) -> impl Future<Output = Result<JournalReviewAppend, SystemPortError>> + Send {
        self.appended.write().expect("잠금").push(review.clone());
        std::future::ready(self.reply)
    }

    fn recent_journal_reviews(
        &self,
        limit: JournalReadLimit,
    ) -> impl Future<Output = Result<Vec<JournalReview>, SystemPortError>> + Send {
        self.limits.write().expect("잠금").push(limit);
        std::future::ready(self.reply.map(|_ok| self.stored.clone()))
    }
}

impl JournalRemovalRepository for Store {
    fn remove_journal_entry(
        &self,
        entry: JournalEntryId,
    ) -> impl Future<Output = Result<JournalRemoval, SystemPortError>> + Send {
        self.removed.write().expect("잠금").push(entry);
        std::future::ready(self.reply.map(|outcome| match outcome {
            JournalReviewAppend::NoEntry => JournalRemoval::AlreadyGone,
            JournalReviewAppend::Added(_) | JournalReviewAppend::Full => JournalRemoval::Removed,
        }))
    }
}

#[test]
fn review_is_stamped_now_and_capped_per_entry() {
    let store = Store::replying(Ok(JournalReviewAppend::Added(JournalReviewId::new(9))));
    let clock = FixedClock(at(1_796_914_800));
    let text = JournalText::try_new("근거가 약한 매수 충동을 잘 참았다").expect("글");
    let written = block_on(
        WriteJournalReview::new(&store, &clock).execute(JournalEntryId::new(4), text.clone()),
    )
    .expect("리뷰");
    assert_eq!(
        written,
        JournalReview {
            id: JournalReviewId::new(9),
            entry: JournalEntryId::new(4),
            text: text.clone(),
            written_at: at(1_796_914_800),
        }
    );
    assert_eq!(
        *store.appended.read().expect("잠금"),
        vec![NewJournalReview {
            entry: JournalEntryId::new(4),
            text,
            written_at: at(1_796_914_800),
            cap: REVIEWS_PER_ENTRY,
        }]
    );
    assert_eq!(*REVIEWS_PER_ENTRY.as_u8(), 5);
}

#[test]
fn review_reports_missing_entry_full_entry_and_storage_failure() {
    let clock = FixedClock(at(1));
    let text = JournalText::try_new("리뷰").expect("글");
    let cases = [
        (
            Ok(JournalReviewAppend::NoEntry),
            JournalReviewError::NoEntry,
        ),
        (Ok(JournalReviewAppend::Full), JournalReviewError::Full),
        (Err(broken()), JournalReviewError::Storage(broken())),
    ];
    for (reply, expected) in cases {
        let store = Store::replying(reply);
        assert_eq!(
            block_on(
                WriteJournalReview::new(&store, &clock)
                    .execute(JournalEntryId::new(1), text.clone())
            ),
            Err(expected)
        );
    }
}

#[test]
fn reviews_read_recent_entries_in_entry_then_time_order() {
    let mut store = Store::replying(Ok(JournalReviewAppend::NoEntry));
    store.stored = vec![review(3, 2, 30), review(1, 1, 50), review(2, 2, 10)];
    let reviews = block_on(ReadJournalReviews::new(&store).execute()).expect("읽기");
    let order: Vec<u64> = reviews.iter().map(|item| *item.id.as_u64()).collect();
    assert_eq!(order, vec![1, 2, 3]);
    assert_eq!(
        *store.limits.read().expect("잠금"),
        vec![JournalReadLimit::RECENT]
    );
    let failing = Store::replying(Err(broken()));
    assert_eq!(
        block_on(ReadJournalReviews::new(&failing).execute()),
        Err(broken())
    );
}

#[test]
fn removal_passes_the_entry_and_its_outcome_through() {
    let gone = Store::replying(Ok(JournalReviewAppend::NoEntry));
    assert_eq!(
        block_on(RemoveJournalEntry::new(&gone).execute(JournalEntryId::new(7))),
        Ok(JournalRemoval::AlreadyGone)
    );
    assert_eq!(
        *gone.removed.read().expect("잠금"),
        vec![JournalEntryId::new(7)]
    );
    let removed = Store::replying(Ok(JournalReviewAppend::Full));
    assert_eq!(
        block_on(RemoveJournalEntry::new(&removed).execute(JournalEntryId::new(7))),
        Ok(JournalRemoval::Removed)
    );
}
