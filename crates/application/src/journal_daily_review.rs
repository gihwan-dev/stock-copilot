use std::future::Future;

use domain::{JournalDay, JournalReview, JournalText, TimeError, journal_days, journal_review_day};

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
    Reviewed(JournalReview),
    NoEntries,
    AlreadyReviewed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DailyJournalReviewError {
    Time(TimeError),
    Storage(SystemPortError),
    Narration(AnalysisFailure),
}

#[derive(Debug)]
pub struct ReviewJournalDay<'a, Repository, Narrator, TimeSource> {
    repository: &'a Repository,
    narrator: &'a Narrator,
    clock: &'a TimeSource,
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
    ) -> Self {
        Self {
            repository,
            narrator,
            clock,
        }
    }

    pub async fn execute(&self) -> Result<DailyJournalReview, DailyJournalReviewError> {
        let target = journal_review_day(self.clock.now()).map_err(DailyJournalReviewError::Time)?;
        let entries = self
            .repository
            .recent_journal_entries(JournalReadLimit::RECENT)
            .await
            .map_err(DailyJournalReviewError::Storage)?;
        let Some(day) = journal_days(entries)
            .into_iter()
            .find(|day| day.date == target)
        else {
            return Ok(DailyJournalReview::NoEntries);
        };
        let Some(last) = day.entries.last().map(|entry| entry.id) else {
            return Ok(DailyJournalReview::NoEntries);
        };
        let reviews = self
            .repository
            .recent_journal_reviews(JournalReadLimit::RECENT)
            .await
            .map_err(DailyJournalReviewError::Storage)?;
        if reviews
            .iter()
            .any(|review| day.entries.iter().any(|entry| entry.id == review.entry))
        {
            return Ok(DailyJournalReview::AlreadyReviewed);
        }
        let text = self
            .narrator
            .narrate(&day)
            .await
            .map_err(DailyJournalReviewError::Narration)?;
        match WriteJournalReview::new(self.repository, self.clock)
            .execute(last, text)
            .await
        {
            Ok(review) => Ok(DailyJournalReview::Reviewed(review)),
            Err(JournalReviewError::NoEntry) => Ok(DailyJournalReview::NoEntries),
            Err(JournalReviewError::Full) => Ok(DailyJournalReview::AlreadyReviewed),
            Err(JournalReviewError::Storage(failure)) => {
                Err(DailyJournalReviewError::Storage(failure))
            }
        }
    }
}
