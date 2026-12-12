use std::future::Future;

use domain::{
    JournalEntryId, JournalReview, JournalReviewCount, JournalReviewId, JournalText,
    REVIEWS_PER_ENTRY, Timestamp,
};

use crate::{Clock, JournalReadLimit, SystemPortError};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewJournalReview {
    pub entry: JournalEntryId,
    pub text: JournalText,
    pub written_at: Timestamp,
    pub cap: JournalReviewCount,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JournalReviewAppend {
    Added(JournalReviewId),
    NoEntry,
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JournalRemoval {
    Removed,
    AlreadyGone,
}

pub trait JournalReviewRepository: Send + Sync {
    fn append_journal_review(
        &self,
        review: &NewJournalReview,
    ) -> impl Future<Output = Result<JournalReviewAppend, SystemPortError>> + Send;
    fn recent_journal_reviews(
        &self,
        limit: JournalReadLimit,
    ) -> impl Future<Output = Result<Vec<JournalReview>, SystemPortError>> + Send;
}

pub trait JournalRemovalRepository: Send + Sync {
    fn remove_journal_entry(
        &self,
        entry: JournalEntryId,
    ) -> impl Future<Output = Result<JournalRemoval, SystemPortError>> + Send;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JournalReviewError {
    NoEntry,
    Full,
    Storage(SystemPortError),
}

#[derive(Debug)]
pub struct WriteJournalReview<'a, Repository, TimeSource> {
    repository: &'a Repository,
    clock: &'a TimeSource,
}

impl<'a, Repository: JournalReviewRepository, TimeSource: Clock>
    WriteJournalReview<'a, Repository, TimeSource>
{
    #[must_use]
    pub const fn new(repository: &'a Repository, clock: &'a TimeSource) -> Self {
        Self { repository, clock }
    }

    pub async fn execute(
        &self,
        entry: JournalEntryId,
        text: JournalText,
    ) -> Result<JournalReview, JournalReviewError> {
        let fresh = NewJournalReview {
            entry,
            text,
            written_at: self.clock.now(),
            cap: REVIEWS_PER_ENTRY,
        };
        match self
            .repository
            .append_journal_review(&fresh)
            .await
            .map_err(JournalReviewError::Storage)?
        {
            JournalReviewAppend::Added(id) => Ok(JournalReview {
                id,
                entry: fresh.entry,
                text: fresh.text,
                written_at: fresh.written_at,
            }),
            JournalReviewAppend::NoEntry => Err(JournalReviewError::NoEntry),
            JournalReviewAppend::Full => Err(JournalReviewError::Full),
        }
    }
}

#[derive(Debug)]
pub struct ReadJournalReviews<'a, Repository> {
    repository: &'a Repository,
}

impl<'a, Repository: JournalReviewRepository> ReadJournalReviews<'a, Repository> {
    #[must_use]
    pub const fn new(repository: &'a Repository) -> Self {
        Self { repository }
    }

    pub async fn execute(&self) -> Result<Vec<JournalReview>, SystemPortError> {
        let mut reviews = self
            .repository
            .recent_journal_reviews(JournalReadLimit::RECENT)
            .await?;
        reviews.sort_by_key(|review| (review.entry, review.written_at, review.id));
        Ok(reviews)
    }
}

#[derive(Debug)]
pub struct RemoveJournalEntry<'a, Repository> {
    repository: &'a Repository,
}

impl<'a, Repository: JournalRemovalRepository> RemoveJournalEntry<'a, Repository> {
    #[must_use]
    pub const fn new(repository: &'a Repository) -> Self {
        Self { repository }
    }

    pub async fn execute(&self, entry: JournalEntryId) -> Result<JournalRemoval, SystemPortError> {
        self.repository.remove_journal_entry(entry).await
    }
}
