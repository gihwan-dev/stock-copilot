use std::fs;
use std::path::Path;

use domain::{
    CalendarDate, CalendarYear, DataSource, DayNumber, MonthNumber, Nanosecond, SpanSeconds,
    TimeSpan, Timestamp,
};
use serde_json::Value;
use sources::kst_date;

use crate::feeds_records::Gap;
use crate::feeds_store::FileStatuses;

const CATCH_UP_DAYS: i64 = 7;
const SECONDS_PER_DAY: u64 = 86_400;
const HISTORY_FILES: [&str; 5] = [
    "state.json",
    "disclosure.jsonl",
    "news.jsonl",
    "macro.jsonl",
    "dart_pages.json",
];
const DISCLOSURE_FILE: &str = "disclosure.jsonl";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Anchor {
    Day(CalendarDate),
    Unknown,
    Fresh,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum History {
    Empty,
    Present,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Saved {
    kind: Option<CalendarDate>,
    dart: Option<CalendarDate>,
}

#[derive(Debug)]
pub(crate) struct Span {
    pub(crate) dart_days: Vec<CalendarDate>,
    pub(crate) oldest: CalendarDate,
    pub(crate) kind: Gap,
    pub(crate) dart_api: Gap,
    pub(crate) dart_rss: Gap,
}

pub(crate) fn day_of(text: &str) -> Option<CalendarDate> {
    let year = text.get(0..4)?.parse::<i32>().ok()?;
    let month = text.get(5..7)?.parse::<u8>().ok()?;
    let day = text.get(8..10)?.parse::<u8>().ok()?;
    CalendarDate::from_parts(
        CalendarYear::new(year),
        MonthNumber::new(month),
        DayNumber::new(day),
    )
    .ok()
}

fn saved(dir: &Path, today: CalendarDate) -> Saved {
    let mut found = Saved {
        kind: None,
        dart: None,
    };
    let Ok(bytes) = fs::read(dir.join(DISCLOSURE_FILE)) else {
        return found;
    };
    for text in String::from_utf8_lossy(&bytes).lines() {
        let Ok(value) = serde_json::from_str::<Value>(text) else {
            continue;
        };
        let Some(day) = value
            .get("published_at")
            .and_then(Value::as_str)
            .and_then(day_of)
            .filter(|candidate| *candidate <= today)
        else {
            continue;
        };
        match value.get("source").and_then(Value::as_str) {
            Some("Kind") => found.kind = found.kind.max(Some(day)),
            Some("Dart") => found.dart = found.dart.max(Some(day)),
            Some(_) | None => {}
        }
    }
    found
}

fn history(dir: &Path, statuses: &FileStatuses) -> History {
    if statuses.recorded() > 0 || HISTORY_FILES.iter().any(|name| dir.join(name).exists()) {
        History::Present
    } else {
        History::Empty
    }
}

const fn anchor(day: Option<CalendarDate>, history: History) -> Anchor {
    match (day, history) {
        (Some(found), _) => Anchor::Day(found),
        (None, History::Present) => Anchor::Unknown,
        (None, History::Empty) => Anchor::Fresh,
    }
}

fn gap(anchor: Anchor, today: CalendarDate) -> Gap {
    match anchor {
        Anchor::Day(day) if day < today => Gap::Possible,
        Anchor::Unknown => Gap::Possible,
        Anchor::Day(_) | Anchor::Fresh => Gap::Covered,
    }
}

pub(crate) fn days_ago(started: Timestamp, back: i64) -> Option<CalendarDate> {
    let seconds = u64::try_from(back).ok()?.checked_mul(SECONDS_PER_DAY)?;
    let span = TimeSpan::try_new(SpanSeconds::new(seconds), Nanosecond::new(0)).ok()?;
    kst_date(started.checked_sub(span).ok()?)
}

fn dart_days(
    api: Anchor,
    started: Timestamp,
    today: CalendarDate,
) -> Option<(Vec<CalendarDate>, Gap)> {
    let (behind, unknown) = match api {
        Anchor::Day(day) => (*day.days_until(today).ok()?.as_i64(), Gap::Covered),
        Anchor::Unknown => (CATCH_UP_DAYS.saturating_sub(1), Gap::Possible),
        Anchor::Fresh => (0, Gap::Covered),
    };
    let newest_first = 0..=behind.clamp(0, CATCH_UP_DAYS.saturating_sub(1));
    let days = newest_first
        .map(|back| days_ago(started, back))
        .collect::<Option<Vec<CalendarDate>>>()?;
    let shown = if behind >= CATCH_UP_DAYS {
        Gap::Possible
    } else {
        unknown
    };
    Some((days, shown))
}

pub(crate) fn span(
    dir: &Path,
    statuses: &FileStatuses,
    started: Timestamp,
    today: CalendarDate,
) -> Option<Span> {
    let recorded = |source| {
        statuses
            .last_success(source)
            .and_then(kst_date)
            .filter(|day| *day <= today)
    };
    let kind_day = recorded(DataSource::KindDisclosure);
    let api_day = recorded(DataSource::DartDisclosureApi);
    let rss_day = api_day.max(recorded(DataSource::DartDisclosureRss));
    let backup = match (kind_day, rss_day) {
        (Some(_), Some(_)) => Saved {
            kind: None,
            dart: None,
        },
        (None, _) | (_, None) => saved(dir, today),
    };
    let past = history(dir, statuses);
    let kind = anchor(kind_day.or(backup.kind), past);
    let api = anchor(api_day, past);
    let rss = anchor(rss_day.or(backup.dart), past);
    let (days, dart_api) = dart_days(api, started, today)?;
    Some(Span {
        dart_days: days,
        oldest: days_ago(started, CATCH_UP_DAYS.saturating_sub(1))?,
        kind: gap(kind, today),
        dart_api,
        dart_rss: gap(rss, today),
    })
}
