use std::future::Future;

use domain::{
    JournalDay, JournalEntryId, JournalReview, JournalReviewCutoff, JournalText, TimeError,
    journal_days, journal_review_days,
};

use crate::{
    AnalysisFailure, Clock, JournalReadLimit, JournalRepository, JournalReviewError,
    JournalReviewRepository, SystemPortError, WriteJournalReview,
};

#[cfg(test)]
mod tests;

pub trait JournalDayNarrator: Send + Sync {
    fn narrate(
        &self,
        day: &JournalDay,
    ) -> impl Future<Output = Result<JournalText, AnalysisFailure>> + Send;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DailyJournalReview {
    Reviewed(Vec<JournalReview>),
    NoEntries,
    AlreadyReviewed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DailyJournalReviewError {
    Time(TimeError),
    Storage(SystemPortError),
    Narration(AnalysisFailure),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DailyJournalReviewFailure {
    pub saved: Vec<JournalReview>,
    pub error: DailyJournalReviewError,
}

impl From<DailyJournalReviewError> for DailyJournalReviewFailure {
    fn from(error: DailyJournalReviewError) -> Self {
        Self {
            saved: Vec::new(),
            error,
        }
    }
}

enum ReviewCandidates {
    Settled(DailyJournalReview),
    Pending(Vec<(JournalDay, JournalEntryId)>),
}

#[derive(Debug)]
pub struct ReviewJournalDay<'a, Repository, Narrator, TimeSource> {
    repository: &'a Repository,
    narrator: &'a Narrator,
    clock: &'a TimeSource,
    cutoff: JournalReviewCutoff,
}

impl<'a, Repository, Narrator, TimeSource> ReviewJournalDay<'a, Repository, Narrator, TimeSource>
where
    Repository: JournalRepository + JournalReviewRepository,
    Narrator: JournalDayNarrator,
    TimeSource: Clock,
{
    #[must_use]
    pub const fn new(
        repository: &'a Repository,
        narrator: &'a Narrator,
        clock: &'a TimeSource,
        cutoff: JournalReviewCutoff,
    ) -> Self {
        Self {
            repository,
            narrator,
            clock,
            cutoff,
        }
    }

    pub async fn execute(&self) -> Result<DailyJournalReview, DailyJournalReviewFailure> {
        let pending = match self.candidates().await? {
            ReviewCandidates::Settled(outcome) => return Ok(outcome),
            ReviewCandidates::Pending(pending) => pending,
        };
        let mut saved = Vec::new();
        let mut outcome = DailyJournalReview::AlreadyReviewed;
        for (day, last) in &pending {
            match self.review_one(day, *last).await {
                Ok(DailyJournalReview::Reviewed(mut written)) => saved.append(&mut written),
                Ok(
                    skipped @ (DailyJournalReview::NoEntries | DailyJournalReview::AlreadyReviewed),
                ) => outcome = skipped,
                Err(error) => return Err(DailyJournalReviewFailure { saved, error }),
            }
        }
        if saved.is_empty() {
            Ok(outcome)
        } else {
            Ok(DailyJournalReview::Reviewed(saved))
        }
    }

    async fn candidates(&self) -> Result<ReviewCandidates, DailyJournalReviewError> {
        let targets = journal_review_days(self.clock.now(), self.cutoff)
            .map_err(DailyJournalReviewError::Time)?;
        let entries = self
            .repository
            .recent_journal_entries(JournalReadLimit::RECENT)
            .await
            .map_err(DailyJournalReviewError::Storage)?;
        let mut days: Vec<JournalDay> = journal_days(entries)
            .into_iter()
            .filter(|day| targets.contains(&day.date))
            .collect();
        if days.is_empty() {
            return Ok(ReviewCandidates::Settled(DailyJournalReview::NoEntries));
        }
        days.sort_by_key(|day| day.date);
        let reviews = self
            .repository
            .recent_journal_reviews(JournalReadLimit::RECENT)
            .await
            .map_err(DailyJournalReviewError::Storage)?;
        let pending: Vec<(JournalDay, JournalEntryId)> = days
            .into_iter()
            .filter(|day| {
                !reviews
                    .iter()
                    .any(|review| day.entries.iter().any(|entry| entry.id == review.entry))
            })
            .filter_map(|day| {
                day.entries
                    .last()
                    .map(|entry| entry.id)
                    .map(|last| (day, last))
            })
            .collect();
        if pending.is_empty() {
            Ok(ReviewCandidates::Settled(
                DailyJournalReview::AlreadyReviewed,
            ))
        } else {
            Ok(ReviewCandidates::Pending(pending))
        }
    }

    async fn review_one(
        &self,
        day: &JournalDay,
        last: JournalEntryId,
    ) -> Result<DailyJournalReview, DailyJournalReviewError> {
        let text = self
            .narrator
            .narrate(day)
            .await
            .map_err(DailyJournalReviewError::Narration)?;
        match WriteJournalReview::new(self.repository, self.clock)
            .execute(last, text)
            .await
        {
            Ok(review) => Ok(DailyJournalReview::Reviewed(vec![review])),
            Err(JournalReviewError::NoEntry) => Ok(DailyJournalReview::NoEntries),
            Err(JournalReviewError::Full) => Ok(DailyJournalReview::AlreadyReviewed),
            Err(JournalReviewError::Storage(failure)) => {
                Err(DailyJournalReviewError::Storage(failure))
            }
        }
    }
}
