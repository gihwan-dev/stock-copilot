use std::future::Future;
use std::pin::Pin;
use std::sync::RwLock;
use std::task::{Context, Poll, Waker};

use domain::{
    JournalDay, JournalEntry, JournalEntryId, JournalReview, JournalReviewCutoff, JournalReviewId,
    JournalText, Nanosecond, OffsetSeconds, SpanSeconds, TimeError, Timestamp, UnixSeconds,
    journal_date,
};

use super::{
    DailyJournalReview, DailyJournalReviewError, DailyJournalReviewFailure, JournalDayNarrator,
    ReviewJournalDay,
};
use crate::{
    AnalysisFailure, Clock, JournalReadLimit, JournalRepository, JournalReviewAppend,
    JournalReviewRepository, NewJournalEntry, NewJournalReview, RetryDelay, SystemFailure,
    SystemPort, SystemPortError,
};

const DEC_12_KST_MIDNIGHT: i64 = 1_765_465_200;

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

fn kst(day_shift: i64, hour: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(
            DEC_12_KST_MIDNIGHT
                .saturating_add(day_shift.saturating_mul(86_400))
                .saturating_add(hour.saturating_mul(3_600)),
        ),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

fn note(id: u64, written_at: Timestamp, text: &str) -> JournalEntry {
    JournalEntry {
        id: JournalEntryId::new(id),
        date: journal_date(written_at).expect("날짜"),
        text: JournalText::try_new(text).expect("글"),
        written_at,
    }
}

fn review_of(entry: u64) -> JournalReview {
    JournalReview {
        id: JournalReviewId::new(1),
        entry: JournalEntryId::new(entry),
        text: JournalText::try_new("채팅에서 단 리뷰").expect("글"),
        written_at: kst(0, 13),
    }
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

struct Store {
    entries: Result<Vec<JournalEntry>, SystemPortError>,
    reviews: Vec<JournalReview>,
    append: JournalReviewAppend,
    appended: RwLock<Vec<NewJournalReview>>,
}

impl Store {
    fn with(entries: Vec<JournalEntry>, reviews: Vec<JournalReview>) -> Self {
        Self {
            entries: Ok(entries),
            reviews,
            append: JournalReviewAppend::Added(JournalReviewId::new(42)),
            appended: RwLock::new(Vec::new()),
        }
    }
}

impl JournalRepository for Store {
    fn append_journal_entry(
        &self,
        _entry: &NewJournalEntry,
    ) -> impl Future<Output = Result<JournalEntryId, SystemPortError>> + Send {
        std::future::ready(Err(broken()))
    }

    fn recent_journal_entries(
        &self,
        _limit: JournalReadLimit,
    ) -> impl Future<Output = Result<Vec<JournalEntry>, SystemPortError>> + Send {
        std::future::ready(self.entries.clone())
    }
}

impl JournalReviewRepository for Store {
    fn append_journal_review(
        &self,
        review: &NewJournalReview,
    ) -> impl Future<Output = Result<JournalReviewAppend, SystemPortError>> + Send {
        self.appended.write().expect("잠금").push(review.clone());
        std::future::ready(Ok(self.append))
    }

    fn recent_journal_reviews(
        &self,
        _limit: JournalReadLimit,
    ) -> impl Future<Output = Result<Vec<JournalReview>, SystemPortError>> + Send {
        std::future::ready(Ok(self.reviews.clone()))
    }
}

struct Narrator {
    reply: Result<JournalText, AnalysisFailure>,
    later: Option<Result<JournalText, AnalysisFailure>>,
    seen: RwLock<Vec<JournalDay>>,
}

impl Narrator {
    fn replying(reply: Result<&str, AnalysisFailure>) -> Self {
        Self {
            reply: reply.map(|text| JournalText::try_new(text).expect("글")),
            later: None,
            seen: RwLock::new(Vec::new()),
        }
    }
}

impl JournalDayNarrator for Narrator {
    fn narrate(
        &self,
        day: &JournalDay,
    ) -> impl Future<Output = Result<JournalText, AnalysisFailure>> + Send {
        let mut seen = self.seen.write().expect("잠금");
        let reply = match (&self.later, seen.is_empty()) {
            (Some(later), false) => later.clone(),
            (Some(_) | None, _) => self.reply.clone(),
        };
        seen.push(day.clone());
        std::future::ready(reply)
    }
}

fn ten_pm() -> JournalReviewCutoff {
    JournalReviewCutoff::after_kst_midnight(SpanSeconds::new(79_200)).expect("기준 시각")
}

fn run(
    store: &Store,
    narrator: &Narrator,
    now: Timestamp,
) -> Result<DailyJournalReview, DailyJournalReviewFailure> {
    block_on(ReviewJournalDay::new(store, narrator, &FixedClock(now), ten_pm()).execute())
}

fn reviewed_entries(outcome: DailyJournalReview) -> Vec<u64> {
    let DailyJournalReview::Reviewed(reviews) = outcome else {
        panic!("리뷰가 저장되어야 한다: {outcome:?}");
    };
    reviews
        .iter()
        .map(|review| *review.entry.as_u64())
        .collect()
}

fn seen_dates(narrator: &Narrator) -> Vec<Vec<u64>> {
    narrator
        .seen
        .read()
        .expect("잠금")
        .iter()
        .map(|day| day.entries.iter().map(|entry| *entry.id.as_u64()).collect())
        .collect()
}

#[test]
fn evening_run_reviews_that_day_under_its_last_note() {
    let store = Store::with(
        vec![
            note(3, kst(0, 21), "저녁 생각"),
            note(2, kst(0, 9), "아침 생각"),
        ],
        Vec::new(),
    );
    let narrator = Narrator::replying(Ok("오늘 두 글은 같은 걱정을 다룬다."));
    let outcome = run(&store, &narrator, kst(0, 22)).expect("리뷰");
    let DailyJournalReview::Reviewed(reviews) = outcome else {
        panic!("리뷰가 저장되어야 한다: {outcome:?}");
    };
    assert_eq!(reviews.len(), 1);
    assert_eq!(reviews[0].entry, JournalEntryId::new(3));
    assert_eq!(reviews[0].id, JournalReviewId::new(42));
    assert_eq!(reviews[0].written_at, kst(0, 22));
    assert_eq!(seen_dates(&narrator), vec![vec![2, 3]]);
    assert_eq!(store.appended.read().expect("잠금").len(), 1);
}

#[test]
fn run_after_a_failed_day_reviews_that_day_first_and_then_today() {
    let store = Store::with(
        vec![
            note(3, kst(0, 21), "오늘 저녁"),
            note(1, kst(-1, 20), "어제 생각"),
            note(2, kst(-1, 21), "어제 늦게"),
        ],
        Vec::new(),
    );
    let narrator = Narrator::replying(Ok("리뷰"));
    let outcome = run(&store, &narrator, kst(0, 22)).expect("리뷰");
    assert_eq!(reviewed_entries(outcome), vec![2, 3]);
    assert_eq!(seen_dates(&narrator), vec![vec![1, 2], vec![3]]);
}

#[test]
fn afternoon_catch_up_reviews_only_yesterday_and_leaves_today_for_the_regular_run() {
    let notes = vec![
        note(1, kst(-1, 20), "어제 생각"),
        note(2, kst(0, 9), "오늘 아침"),
    ];
    let store = Store::with(notes.clone(), Vec::new());
    let narrator = Narrator::replying(Ok("어제 글 리뷰"));
    assert_eq!(
        reviewed_entries(run(&store, &narrator, kst(0, 15)).expect("리뷰")),
        vec![1]
    );
    assert_eq!(seen_dates(&narrator), vec![vec![1]]);
    let evening = Store::with(notes, vec![review_of(1)]);
    let later = Narrator::replying(Ok("오늘 글 리뷰"));
    assert_eq!(
        reviewed_entries(run(&evening, &later, kst(0, 22)).expect("리뷰")),
        vec![2]
    );
    assert_eq!(seen_dates(&later), vec![vec![2]]);
}

#[test]
fn morning_catch_up_reviews_the_previous_day() {
    let store = Store::with(
        vec![
            note(1, kst(-1, 20), "어제 생각"),
            note(2, kst(0, 8), "오늘 아침"),
        ],
        Vec::new(),
    );
    let narrator = Narrator::replying(Ok("어제 글 리뷰"));
    assert_eq!(
        reviewed_entries(run(&store, &narrator, kst(0, 9)).expect("리뷰")),
        vec![1]
    );
}

#[test]
fn days_older_than_yesterday_or_without_notes_never_call_the_ai() {
    let store = Store::with(vec![note(1, kst(-2, 20), "그제 생각")], Vec::new());
    let narrator = Narrator::replying(Ok("부르면 안 된다"));
    assert_eq!(
        run(&store, &narrator, kst(0, 22)),
        Ok(DailyJournalReview::NoEntries)
    );
    assert!(narrator.seen.read().expect("잠금").is_empty());
    assert!(store.appended.read().expect("잠금").is_empty());
}

#[test]
fn days_with_any_review_are_not_reviewed_again() {
    let store = Store::with(
        vec![
            note(1, kst(0, 9), "아침"),
            note(2, kst(0, 21), "저녁"),
            note(3, kst(-1, 20), "어제"),
        ],
        vec![review_of(1), review_of(3)],
    );
    let narrator = Narrator::replying(Ok("부르면 안 된다"));
    assert_eq!(
        run(&store, &narrator, kst(0, 22)),
        Ok(DailyJournalReview::AlreadyReviewed)
    );
    assert!(narrator.seen.read().expect("잠금").is_empty());
    assert!(store.appended.read().expect("잠금").is_empty());
}

#[test]
fn ai_failure_and_storage_failure_are_reported_without_writing() {
    let store = Store::with(vec![note(1, kst(0, 9), "아침")], Vec::new());
    let narrator = Narrator::replying(Err(AnalysisFailure::Interrupted));
    assert_eq!(
        run(&store, &narrator, kst(0, 22)),
        Err(DailyJournalReviewError::Narration(AnalysisFailure::Interrupted).into())
    );
    assert!(store.appended.read().expect("잠금").is_empty());
    let failing = Store {
        entries: Err(broken()),
        ..Store::with(Vec::new(), Vec::new())
    };
    assert_eq!(
        run(&failing, &narrator, kst(0, 22)),
        Err(DailyJournalReviewError::Storage(broken()).into())
    );
}

#[test]
fn clock_outside_the_calendar_is_a_time_error() {
    let first = Timestamp::from_parts(
        UnixSeconds::new(-62_135_596_800),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("1년 1월 1일");
    let store = Store::with(Vec::new(), Vec::new());
    let narrator = Narrator::replying(Ok("부르면 안 된다"));
    assert_eq!(
        run(&store, &narrator, first),
        Err(DailyJournalReviewError::Time(TimeError::OutOfRange).into())
    );
}

#[test]
fn note_removed_while_reviewing_or_full_is_not_an_error() {
    let mut gone = Store::with(vec![note(1, kst(0, 9), "아침")], Vec::new());
    gone.append = JournalReviewAppend::NoEntry;
    let narrator = Narrator::replying(Ok("리뷰"));
    assert_eq!(
        run(&gone, &narrator, kst(0, 22)),
        Ok(DailyJournalReview::NoEntries)
    );
    let mut full = Store::with(vec![note(1, kst(0, 9), "아침")], Vec::new());
    full.append = JournalReviewAppend::Full;
    assert_eq!(
        run(&full, &narrator, kst(0, 22)),
        Ok(DailyJournalReview::AlreadyReviewed)
    );
}

#[test]
fn failure_on_the_later_day_still_hands_back_the_review_already_saved() {
    let store = Store::with(
        vec![
            note(1, kst(-1, 20), "어제 생각"),
            note(2, kst(0, 21), "오늘 저녁"),
        ],
        Vec::new(),
    );
    let narrator = Narrator {
        later: Some(Err(AnalysisFailure::Interrupted)),
        ..Narrator::replying(Ok("어제 글 리뷰"))
    };
    let failure = run(&store, &narrator, kst(0, 22)).expect_err("뒷날 실패");
    assert_eq!(
        failure.error,
        DailyJournalReviewError::Narration(AnalysisFailure::Interrupted)
    );
    let saved: Vec<u64> = failure
        .saved
        .iter()
        .map(|review| *review.entry.as_u64())
        .collect();
    assert_eq!(saved, vec![1]);
    assert_eq!(store.appended.read().expect("잠금").len(), 1);
    assert_eq!(seen_dates(&narrator), vec![vec![1], vec![2]]);
}
