use std::future::Future;

use domain::{
    BootstrapSeed, HistoricalSignalDirection, InstrumentId, PerformanceError, ProposalId,
    RuleScorecardEntry, RuleSignalDirection, RuleSignalScorecard, RuleSignalSnapshotId,
    RuleSnapshotHead, RuleVersion, SignalResponse, SignalResponseKind, link_current_snapshot,
    rule_signal_scorecard,
};

use crate::{
    Clock, RecordOutcome, SignalRepository, SignalSkip, SignalSkipRepository, SkipReason,
    SkipSignal, StoredSignal, SystemPortError,
};

#[cfg(test)]
mod tests;

const SCORECARD_SEED: BootstrapSeed = BootstrapSeed::new(0x5eed_0081);

pub trait SignalResponseRepository: Send + Sync {
    fn snapshot_heads(
        &self,
        instrument: &InstrumentId,
    ) -> impl Future<Output = Result<Vec<RuleSnapshotHead>, SystemPortError>> + Send;
    fn record_response(
        &self,
        response: &SignalResponse,
    ) -> impl Future<Output = Result<RecordOutcome, SystemPortError>> + Send;
    fn scorecard_entries(
        &self,
    ) -> impl Future<Output = Result<Vec<RuleScorecardEntry>, SystemPortError>> + Send;
}

fn signal_direction(stored: &StoredSignal) -> RuleSignalDirection {
    match stored.signal.display_facts().direction {
        HistoricalSignalDirection::Buy { .. } => RuleSignalDirection::Buy,
        HistoricalSignalDirection::Sell { .. } => RuleSignalDirection::Sell,
    }
}

pub async fn linked_snapshot<Repository: SignalResponseRepository>(
    repository: &Repository,
    instrument: &InstrumentId,
    stored: &StoredSignal,
) -> Result<Option<RuleSignalSnapshotId>, SystemPortError> {
    let heads = repository.snapshot_heads(instrument).await?;
    Ok(link_current_snapshot(
        &heads,
        signal_direction(stored),
        stored
            .occurrence
            .as_ref()
            .map(domain::HistoricalSignalOccurrence::id),
    ))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkipOccurrenceError {
    UnknownSnapshot,
    Storage(SystemPortError),
}

#[derive(Debug)]
pub struct SkipSignalOccurrence<'a, Repository, TimeSource> {
    repository: &'a Repository,
    clock: &'a TimeSource,
}

impl<'a, Repository, TimeSource> SkipSignalOccurrence<'a, Repository, TimeSource>
where
    Repository: SignalResponseRepository + SignalSkipRepository,
    TimeSource: Clock,
{
    #[must_use]
    pub const fn new(repository: &'a Repository, clock: &'a TimeSource) -> Self {
        Self { repository, clock }
    }

    pub async fn execute(
        &self,
        instrument: InstrumentId,
        snapshot: RuleSignalSnapshotId,
        reason: Option<SkipReason>,
    ) -> Result<SignalSkip, SkipOccurrenceError> {
        let heads = self
            .repository
            .snapshot_heads(&instrument)
            .await
            .map_err(SkipOccurrenceError::Storage)?;
        if !heads.iter().any(|head| head.snapshot_id == snapshot) {
            return Err(SkipOccurrenceError::UnknownSnapshot);
        }
        let response = SignalResponse::new(
            snapshot,
            SignalResponseKind::Skipped,
            None,
            self.clock.now(),
        );
        let _outcome = self
            .repository
            .record_response(&response)
            .await
            .map_err(SkipOccurrenceError::Storage)?;
        SkipSignal::new(self.repository, self.clock)
            .execute(instrument, reason)
            .await
            .map_err(SkipOccurrenceError::Storage)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionLink {
    Recorded,
    AlreadyRecorded,
    NoLinkedSignal,
}

#[derive(Debug)]
pub struct RecordSignalExecution<'a, Repository, TimeSource> {
    repository: &'a Repository,
    clock: &'a TimeSource,
}

impl<'a, Repository, TimeSource> RecordSignalExecution<'a, Repository, TimeSource>
where
    Repository: SignalResponseRepository + SignalRepository,
    TimeSource: Clock,
{
    #[must_use]
    pub const fn new(repository: &'a Repository, clock: &'a TimeSource) -> Self {
        Self { repository, clock }
    }

    pub async fn execute(
        &self,
        instrument: &InstrumentId,
        proposal: ProposalId,
    ) -> Result<ExecutionLink, SystemPortError> {
        let current = SignalRepository::snapshot(self.repository, instrument).await?;
        let Some(stored) = current.current else {
            return Ok(ExecutionLink::NoLinkedSignal);
        };
        let Some(snapshot) = linked_snapshot(self.repository, instrument, &stored).await? else {
            return Ok(ExecutionLink::NoLinkedSignal);
        };
        let response = SignalResponse::new(
            snapshot,
            SignalResponseKind::Executed,
            Some(proposal),
            self.clock.now(),
        );
        Ok(match self.repository.record_response(&response).await? {
            RecordOutcome::Recorded => ExecutionLink::Recorded,
            RecordOutcome::AlreadyRecorded => ExecutionLink::AlreadyRecorded,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleScorecardView {
    NoSignals,
    Ready(RuleSignalScorecard),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleScorecardError {
    Storage(SystemPortError),
    Arithmetic(PerformanceError),
}

#[derive(Debug)]
pub struct GetRuleSignalScorecard<'a, Repository> {
    repository: &'a Repository,
}

impl<'a, Repository: SignalResponseRepository> GetRuleSignalScorecard<'a, Repository> {
    #[must_use]
    pub const fn new(repository: &'a Repository) -> Self {
        Self { repository }
    }

    pub async fn execute(&self) -> Result<RuleScorecardView, RuleScorecardError> {
        let entries = self
            .repository
            .scorecard_entries()
            .await
            .map_err(RuleScorecardError::Storage)?;
        if entries.is_empty() {
            return Ok(RuleScorecardView::NoSignals);
        }
        rule_signal_scorecard(&entries, &RuleVersion::current(), SCORECARD_SEED)
            .map(RuleScorecardView::Ready)
            .map_err(RuleScorecardError::Arithmetic)
    }
}
