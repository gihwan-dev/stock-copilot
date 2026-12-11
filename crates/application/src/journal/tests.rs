use std::future::Future;
use std::pin::Pin;
use std::sync::RwLock;
use std::task::{Context, Poll, Waker};

use domain::{
    CalendarDate, CalendarYear, DayNumber, JournalEntry, JournalEntryId, JournalText, MonthNumber,
    Nanosecond, OffsetSeconds, Timestamp, UnixSeconds,
};

use super::{
    JournalReadLimit, JournalRepository, JournalWriteError, NewJournalEntry, ReadJournal,
    WriteJournalEntry,
};
use crate::{Clock, RetryDelay, SystemFailure, SystemPort, SystemPortError};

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

fn date(day: u8) -> CalendarDate {
    CalendarDate::from_parts(
        CalendarYear::new(2026),
        MonthNumber::new(12),
        DayNumber::new(day),
    )
    .expect("날짜")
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

#[derive(Default)]
struct Store {
    written: RwLock<Vec<NewJournalEntry>>,
    stored: Vec<JournalEntry>,
    limits: RwLock<Vec<JournalReadLimit>>,
    failing: Option<SystemPortError>,
}

impl JournalRepository for Store {
    fn append_journal_entry(
        &self,
        entry: &NewJournalEntry,
    ) -> impl Future<Output = Result<JournalEntryId, SystemPortError>> + Send {
        std::future::ready(self.failing.map_or_else(
            || {
                let mut written = self.written.write().expect("잠금");
                written.push(entry.clone());
                Ok(JournalEntryId::new(
                    u64::try_from(written.len()).expect("개수"),
                ))
            },
            Err,
        ))
    }

    fn recent_journal_entries(
        &self,
        limit: JournalReadLimit,
    ) -> impl Future<Output = Result<Vec<JournalEntry>, SystemPortError>> + Send {
        self.limits.write().expect("잠금").push(limit);
        std::future::ready(self.failing.map_or_else(|| Ok(self.stored.clone()), Err))
    }
}

#[test]
fn write_stamps_now_and_the_korean_day() {
    let store = Store::default();
    let korean_midnight = 1_796_914_800_i64;
    let clock = FixedClock(at(korean_midnight));
    let text = JournalText::try_new("실적 발표 전에 비중을 줄일지 고민").expect("글");
    let entry =
        block_on(WriteJournalEntry::new(&store, &clock).execute(text.clone())).expect("저장");
    assert_eq!(entry.id, JournalEntryId::new(1));
    assert_eq!(entry.date, date(11));
    assert_eq!(entry.written_at, at(korean_midnight));
    assert_eq!(entry.text, text);
    let written = store.written.read().expect("잠금").clone();
    assert_eq!(
        written,
        vec![NewJournalEntry {
            date: date(11),
            text,
            written_at: at(korean_midnight),
        }]
    );
}

#[test]
fn write_reports_storage_failure() {
    let store = Store {
        failing: Some(broken()),
        ..Store::default()
    };
    let clock = FixedClock(at(1_796_914_800));
    let text = JournalText::try_new("메모").expect("글");
    assert_eq!(
        block_on(WriteJournalEntry::new(&store, &clock).execute(text)),
        Err(JournalWriteError::Storage(broken()))
    );
}

#[test]
fn read_groups_recent_entries_by_day() {
    let entry = |id: u64, day: u8, seconds: i64| JournalEntry {
        id: JournalEntryId::new(id),
        date: date(day),
        text: JournalText::try_new("글").expect("글"),
        written_at: at(seconds),
    };
    let store = Store {
        stored: vec![entry(3, 11, 30), entry(2, 10, 20), entry(1, 10, 10)],
        ..Store::default()
    };
    let days = block_on(ReadJournal::new(&store).execute()).expect("읽기");
    let shape: Vec<(CalendarDate, usize)> = days
        .iter()
        .map(|day| (day.date, day.entries.len()))
        .collect();
    assert_eq!(shape, vec![(date(11), 1), (date(10), 2)]);
    assert_eq!(
        days.get(1)
            .and_then(|day| day.entries.first())
            .map(|item| item.id),
        Some(JournalEntryId::new(1))
    );
    assert_eq!(
        *store.limits.read().expect("잠금"),
        vec![JournalReadLimit::RECENT]
    );
    assert_eq!(*JournalReadLimit::RECENT.as_u16(), 500);
}

#[test]
fn read_reports_storage_failure() {
    let store = Store {
        failing: Some(broken()),
        ..Store::default()
    };
    assert_eq!(block_on(ReadJournal::new(&store).execute()), Err(broken()));
}
