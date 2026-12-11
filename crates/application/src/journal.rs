use std::future::Future;

use domain::{
    CalendarDate, JournalDay, JournalEntry, JournalEntryId, JournalText, TimeError, Timestamp,
    journal_date, journal_days,
};

use crate::{Clock, SystemPortError};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JournalReadLimit(u16);

impl JournalReadLimit {
    pub const RECENT: Self = Self(500);

    #[must_use]
    pub const fn as_u16(&self) -> &u16 {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewJournalEntry {
    pub date: CalendarDate,
    pub text: JournalText,
    pub written_at: Timestamp,
}

pub trait JournalRepository: Send + Sync {
    fn append_journal_entry(
        &self,
        entry: &NewJournalEntry,
    ) -> impl Future<Output = Result<JournalEntryId, SystemPortError>> + Send;
    fn recent_journal_entries(
        &self,
        limit: JournalReadLimit,
    ) -> impl Future<Output = Result<Vec<JournalEntry>, SystemPortError>> + Send;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JournalWriteError {
    Clock(TimeError),
    Storage(SystemPortError),
}

#[derive(Debug)]
pub struct WriteJournalEntry<'a, Repository, TimeSource> {
    repository: &'a Repository,
    clock: &'a TimeSource,
}

impl<'a, Repository: JournalRepository, TimeSource: Clock>
    WriteJournalEntry<'a, Repository, TimeSource>
{
    #[must_use]
    pub const fn new(repository: &'a Repository, clock: &'a TimeSource) -> Self {
        Self { repository, clock }
    }

    pub async fn execute(&self, text: JournalText) -> Result<JournalEntry, JournalWriteError> {
        let written_at = self.clock.now();
        let date = journal_date(written_at).map_err(JournalWriteError::Clock)?;
        let fresh = NewJournalEntry {
            date,
            text,
            written_at,
        };
        let id = self
            .repository
            .append_journal_entry(&fresh)
            .await
            .map_err(JournalWriteError::Storage)?;
        Ok(JournalEntry {
            id,
            date: fresh.date,
            text: fresh.text,
            written_at: fresh.written_at,
        })
    }
}

#[derive(Debug)]
pub struct ReadJournal<'a, Repository> {
    repository: &'a Repository,
}

impl<'a, Repository: JournalRepository> ReadJournal<'a, Repository> {
    #[must_use]
    pub const fn new(repository: &'a Repository) -> Self {
        Self { repository }
    }

    pub async fn execute(&self) -> Result<Vec<JournalDay>, SystemPortError> {
        let entries = self
            .repository
            .recent_journal_entries(JournalReadLimit::RECENT)
            .await?;
        Ok(journal_days(entries))
    }
}
