use crate::{AnalysisFailure, Clock, PortError, SystemPortError, WriteCompleted};
use domain::{
    CalendarDate, ExcludedSecurityType, Nanosecond, OffsetSeconds, Policy, PolicySecurityFacts,
    PolicyViolation, PortfolioValuation, SectorAssignments, SectorId, SpanSeconds, Symbol,
    TimeError, TimeSpan, Timestamp, UntrustedText, WeeklyReviewSlot, weekly_review_slot,
};
use std::future::Future;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeeklyReviewInputs {
    pub valuation: PortfolioValuation,
    pub assignments: SectorAssignments,
    pub facts: PolicySecurityFacts,
    pub policy: Policy,
}

pub trait WeeklyReviewSource: Send + Sync {
    fn inputs(&self) -> impl Future<Output = Result<WeeklyReviewInputs, PortError>> + Send;
}

pub trait ScorecardRefresh: Send + Sync {
    fn refresh(&self) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send;
}

pub trait WeeklyReviewNarrator: Send + Sync {
    fn narrate(
        &self,
        findings: &WeeklyFindings,
    ) -> impl Future<Output = Result<UntrustedText, AnalysisFailure>> + Send;
}

pub trait WeeklyReviewCards: Send + Sync {
    fn last_week(
        &self,
    ) -> impl Future<Output = Result<Option<CalendarDate>, SystemPortError>> + Send;
    fn save(
        &self,
        card: &WeeklyReviewCard,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WeeklyFindings {
    Checked(Vec<PolicyViolation>),
    Unavailable(PolicyViolation),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScorecardUpdate {
    Refreshed,
    Failed(SystemPortError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WeeklyNarrative {
    Written(UntrustedText),
    Missing(AnalysisFailure),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeeklyReviewCard {
    pub week: CalendarDate,
    pub findings: WeeklyFindings,
    pub scorecard: ScorecardUpdate,
    pub narrative: WeeklyNarrative,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WeeklyReviewRun {
    NotDue,
    AlreadyDone(CalendarDate),
    Saved(WeeklyReviewCard),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WeeklyReviewError {
    Time(TimeError),
    Cards(SystemPortError),
    Inputs(PortError),
}

#[derive(Debug)]
pub struct RunWeeklyReview<'a, Source, Scorecards, Narrator, Cards, Time> {
    pub source: &'a Source,
    pub scorecards: &'a Scorecards,
    pub narrator: &'a Narrator,
    pub cards: &'a Cards,
    pub clock: &'a Time,
}

fn scheduled_review_week(now: Timestamp) -> Result<CalendarDate, TimeError> {
    let kst = OffsetSeconds::new(32_400);
    let unix_day = now
        .utc_seconds()
        .as_i64()
        .saturating_add(32_400_i64)
        .div_euclid(86_400_i64);
    let weekday = unix_day.saturating_add(4).rem_euclid(7);
    let days_since_saturday = weekday.saturating_add(1).rem_euclid(7);
    let shift_seconds = u64::try_from(days_since_saturday.saturating_mul(86_400))
        .map_err(|_error| TimeError::OutOfRange)?;
    let anchor = if shift_seconds == 0 {
        now
    } else {
        let span = TimeSpan::try_new(SpanSeconds::new(shift_seconds), Nanosecond::new(0))?;
        now.checked_sub(span)?
    };
    anchor.date_at_offset(kst)
}

impl<Source, Scorecards, Narrator, Cards, Time>
    RunWeeklyReview<'_, Source, Scorecards, Narrator, Cards, Time>
where
    Source: WeeklyReviewSource,
    Scorecards: ScorecardRefresh,
    Narrator: WeeklyReviewNarrator,
    Cards: WeeklyReviewCards,
    Time: Clock,
{
    pub async fn execute(&self) -> Result<WeeklyReviewRun, WeeklyReviewError> {
        let WeeklyReviewSlot::Due(week) =
            weekly_review_slot(self.clock.now()).map_err(WeeklyReviewError::Time)?
        else {
            return Ok(WeeklyReviewRun::NotDue);
        };
        self.execute_for_week(week).await
    }

    pub async fn execute_scheduled(&self) -> Result<WeeklyReviewRun, WeeklyReviewError> {
        let week = scheduled_review_week(self.clock.now()).map_err(WeeklyReviewError::Time)?;
        self.execute_for_week(week).await
    }

    async fn execute_for_week(
        &self,
        week: CalendarDate,
    ) -> Result<WeeklyReviewRun, WeeklyReviewError> {
        if self
            .cards
            .last_week()
            .await
            .map_err(WeeklyReviewError::Cards)?
            == Some(week)
        {
            return Ok(WeeklyReviewRun::AlreadyDone(week));
        }
        let inputs = self
            .source
            .inputs()
            .await
            .map_err(WeeklyReviewError::Inputs)?;
        let findings =
            match inputs
                .policy
                .check_current(&inputs.valuation, &inputs.assignments, &inputs.facts)
            {
                Ok(violations) => WeeklyFindings::Checked(violations),
                Err(blocked) => WeeklyFindings::Unavailable(blocked),
            };
        let scorecard = match self.scorecards.refresh().await {
            Ok(_written) => ScorecardUpdate::Refreshed,
            Err(error) => ScorecardUpdate::Failed(error),
        };
        let narrative = match self.narrator.narrate(&findings).await {
            Ok(text) => WeeklyNarrative::Written(text),
            Err(failure) => WeeklyNarrative::Missing(failure),
        };
        let card = WeeklyReviewCard {
            week,
            findings,
            scorecard,
            narrative,
        };
        self.cards
            .save(&card)
            .await
            .map_err(WeeklyReviewError::Cards)?;
        Ok(WeeklyReviewRun::Saved(card))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WeeklyHoldingCount(u32);

impl WeeklyHoldingCount {
    #[must_use]
    pub const fn new(count: u32) -> Self {
        Self(count)
    }

    #[must_use]
    pub const fn as_u32(&self) -> &u32 {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoredWeeklyFinding {
    InstrumentCap(Symbol),
    InstrumentWarning(Symbol),
    SectorCap(SectorId),
    ExcludedSector(SectorId),
    ExcludedType(ExcludedSecurityType),
    ExcludedNonCommonShare,
    SectorUnassignedHoldings(WeeklyHoldingCount),
    MinimumCash,
    ConcentrationWarning,
    ConcentrationUnavailable,
    UnresolvedPrinciples,
    ValuationUnavailable,
}

impl From<&PolicyViolation> for StoredWeeklyFinding {
    fn from(violation: &PolicyViolation) -> Self {
        match violation {
            PolicyViolation::InstrumentCap(instrument) => {
                Self::InstrumentCap(instrument.symbol().clone())
            }
            PolicyViolation::InstrumentWarning(instrument) => {
                Self::InstrumentWarning(instrument.symbol().clone())
            }
            PolicyViolation::SectorCap(sector) => Self::SectorCap(sector.clone()),
            PolicyViolation::ExcludedSector(sector) => Self::ExcludedSector(sector.clone()),
            PolicyViolation::ExcludedType(kind) => Self::ExcludedType(*kind),
            PolicyViolation::ExcludedNonCommonShare => Self::ExcludedNonCommonShare,
            PolicyViolation::SectorUnassignedHoldings(count) => Self::SectorUnassignedHoldings(
                WeeklyHoldingCount::new(u32::try_from(count.as_usize()).ok().unwrap_or(u32::MAX)),
            ),
            PolicyViolation::MinimumCash => Self::MinimumCash,
            PolicyViolation::ConcentrationWarning => Self::ConcentrationWarning,
            PolicyViolation::ConcentrationUnavailable => Self::ConcentrationUnavailable,
            PolicyViolation::UnresolvedPrinciples => Self::UnresolvedPrinciples,
            PolicyViolation::CandidateSectorUnassigned
            | PolicyViolation::UnknownSecurityType
            | PolicyViolation::Allocation(_)
            | PolicyViolation::Arithmetic(_)
            | PolicyViolation::InvalidCandidate => Self::ValuationUnavailable,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoredWeeklyFindings {
    Checked(Vec<StoredWeeklyFinding>),
    Unavailable(StoredWeeklyFinding),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoredScorecardUpdate {
    Refreshed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoredWeeklyNarrative {
    Written(UntrustedText),
    Missing(AnalysisFailure),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredWeeklyReview {
    pub week: CalendarDate,
    pub findings: StoredWeeklyFindings,
    pub scorecard: StoredScorecardUpdate,
    pub narrative: StoredWeeklyNarrative,
}

impl From<&WeeklyReviewCard> for StoredWeeklyReview {
    fn from(card: &WeeklyReviewCard) -> Self {
        Self {
            week: card.week,
            findings: match &card.findings {
                WeeklyFindings::Checked(list) => StoredWeeklyFindings::Checked(
                    list.iter().map(StoredWeeklyFinding::from).collect(),
                ),
                WeeklyFindings::Unavailable(reason) => {
                    StoredWeeklyFindings::Unavailable(StoredWeeklyFinding::from(reason))
                }
            },
            scorecard: match card.scorecard {
                ScorecardUpdate::Refreshed => StoredScorecardUpdate::Refreshed,
                ScorecardUpdate::Failed(_) => StoredScorecardUpdate::Failed,
            },
            narrative: match &card.narrative {
                WeeklyNarrative::Written(text) => StoredWeeklyNarrative::Written(text.clone()),
                WeeklyNarrative::Missing(failure) => StoredWeeklyNarrative::Missing(*failure),
            },
        }
    }
}

pub trait WeeklyReviewReader: Send + Sync {
    fn latest_weekly_review(
        &self,
    ) -> impl Future<Output = Result<Option<StoredWeeklyReview>, SystemPortError>> + Send;
}
