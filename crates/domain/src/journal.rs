use std::collections::BTreeMap;

use crate::{CalendarDate, OffsetSeconds, SpanSeconds, TimeError, Timestamp};

#[cfg(test)]
mod review_day_tests;
#[cfg(test)]
mod tests;

const JOURNAL_DAY_OFFSET: OffsetSeconds = OffsetSeconds::new(32_400);
const JOURNAL_YESTERDAY_OFFSET: OffsetSeconds = OffsetSeconds::new(-54_000);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JournalTextError {
    Empty,
    TooLong,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalText(String);

impl JournalText {
    pub fn try_new(value: &str) -> Result<Self, JournalTextError> {
        let input_max_bytes = 65_536;
        let text_max_chars = 4_000;
        if value.len() > input_max_bytes {
            return Err(JournalTextError::TooLong);
        }
        let unified: String = value
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .chars()
            .filter(|character| !character.is_control() || ['\n', '\t'].contains(character))
            .collect();
        let trimmed = unified.trim();
        if trimmed.is_empty() {
            return Err(JournalTextError::Empty);
        }
        if trimmed.chars().count() > text_max_chars {
            return Err(JournalTextError::TooLong);
        }
        Ok(Self(trimmed.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JournalEntryId(u64);

impl JournalEntryId {
    #[must_use]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn as_u64(&self) -> &u64 {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalEntry {
    pub id: JournalEntryId,
    pub date: CalendarDate,
    pub text: JournalText,
    pub written_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalDay {
    pub date: CalendarDate,
    pub entries: Vec<JournalEntry>,
}

pub fn journal_date(written_at: Timestamp) -> Result<CalendarDate, TimeError> {
    written_at.date_at_offset(JOURNAL_DAY_OFFSET)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JournalReviewCutoff(Option<OffsetSeconds>);

impl JournalReviewCutoff {
    pub fn after_kst_midnight(since: SpanSeconds) -> Result<Self, TimeError> {
        match i32::try_from(*since.as_u64()) {
            Ok(seconds) if seconds < 86_400 && seconds.checked_rem(60) == Some(0) => {
                Ok(Self((seconds >= 43_200).then(|| {
                    OffsetSeconds::new(JOURNAL_DAY_OFFSET.as_i32().saturating_sub(seconds))
                })))
            }
            Ok(_) | Err(_) => Err(TimeError::InvalidComponent),
        }
    }
}

pub fn journal_review_days(
    now: Timestamp,
    cutoff: JournalReviewCutoff,
) -> Result<Vec<CalendarDate>, TimeError> {
    let today = journal_date(now)?;
    let yesterday = now.date_at_offset(JOURNAL_YESTERDAY_OFFSET)?;
    if cutoff
        .0
        .is_some_and(|offset| now.date_at_offset(offset) == Ok(today))
    {
        Ok(vec![yesterday, today])
    } else {
        Ok(vec![yesterday])
    }
}

#[must_use]
pub fn journal_days(entries: Vec<JournalEntry>) -> Vec<JournalDay> {
    let mut grouped: BTreeMap<CalendarDate, Vec<JournalEntry>> = BTreeMap::new();
    for entry in entries {
        grouped.entry(entry.date).or_default().push(entry);
    }
    grouped
        .into_iter()
        .rev()
        .map(|(date, mut day_entries)| {
            day_entries.sort_by_key(|entry| (entry.written_at, entry.id));
            JournalDay {
                date,
                entries: day_entries,
            }
        })
        .collect()
}
