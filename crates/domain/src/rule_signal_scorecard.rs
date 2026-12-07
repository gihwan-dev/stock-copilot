use rust_decimal::Decimal;

use crate::performance_arithmetic::Number;
use crate::{
    BootstrapInterval, BootstrapSeed, BuySignalOccurrenceId, CalendarDate, OutcomeHorizon,
    PerformanceError, PerformanceValue, ProposalId, Ratio, ResolvedRuleOutcome,
    RuleSignalDirection, RuleSignalSnapshotId, RuleVersion, StoredRuleOutcomeState, Timestamp,
};

#[cfg(test)]
mod meaning_tests;
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SignalResponseKind {
    Executed,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignalResponse {
    snapshot_id: RuleSignalSnapshotId,
    kind: SignalResponseKind,
    proposal: Option<ProposalId>,
    responded_at: Timestamp,
}

impl SignalResponse {
    #[must_use]
    pub const fn new(
        snapshot_id: RuleSignalSnapshotId,
        kind: SignalResponseKind,
        proposal: Option<ProposalId>,
        responded_at: Timestamp,
    ) -> Self {
        Self {
            snapshot_id,
            kind,
            proposal,
            responded_at,
        }
    }

    #[must_use]
    pub const fn snapshot_id(&self) -> &RuleSignalSnapshotId {
        &self.snapshot_id
    }

    #[must_use]
    pub const fn kind(&self) -> SignalResponseKind {
        self.kind
    }

    #[must_use]
    pub const fn proposal(&self) -> Option<&ProposalId> {
        self.proposal.as_ref()
    }

    #[must_use]
    pub const fn responded_at(&self) -> Timestamp {
        self.responded_at
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSnapshotHead {
    pub snapshot_id: RuleSignalSnapshotId,
    pub occurrence_id: Option<BuySignalOccurrenceId>,
    pub direction: RuleSignalDirection,
}

#[must_use]
pub fn link_current_snapshot(
    heads: &[RuleSnapshotHead],
    direction: RuleSignalDirection,
    occurrence: Option<&BuySignalOccurrenceId>,
) -> Option<RuleSignalSnapshotId> {
    let found = match occurrence {
        Some(wanted) => heads
            .iter()
            .rev()
            .find(|head| head.occurrence_id.as_ref() == Some(wanted)),
        None => heads.last(),
    }?;
    (found.direction == direction).then(|| found.snapshot_id.clone())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleScorecardEntry {
    pub direction: RuleSignalDirection,
    pub rule_version: RuleVersion,
    pub signal_date: CalendarDate,
    pub response: Option<SignalResponseKind>,
    pub outcomes: Vec<(OutcomeHorizon, StoredRuleOutcomeState)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RuleSampleCount(usize);

impl RuleSampleCount {
    #[must_use]
    pub const fn as_usize(&self) -> &usize {
        &self.0
    }
}

pub const RULE_SCORECARD_MIN_SAMPLES: RuleSampleCount = RuleSampleCount(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RuleResponseGroup {
    Executed,
    Skipped,
    Unanswered,
}

impl RuleResponseGroup {
    pub const ALL: [Self; 3] = [Self::Executed, Self::Skipped, Self::Unanswered];

    const fn of(response: Option<SignalResponseKind>) -> Self {
        match response {
            Some(SignalResponseKind::Executed) => Self::Executed,
            Some(SignalResponseKind::Skipped) => Self::Skipped,
            None => Self::Unanswered,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleInterval {
    Ready { lower: Ratio, upper: Ratio },
    NeedsMoreDays,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuleReturnSummary {
    stock: Ratio,
    benchmark: Ratio,
    excess: Ratio,
    mae: Ratio,
    interval: RuleInterval,
}

impl RuleReturnSummary {
    #[must_use]
    pub const fn stock(&self) -> Ratio {
        self.stock
    }

    #[must_use]
    pub const fn benchmark(&self) -> Ratio {
        self.benchmark
    }

    #[must_use]
    pub const fn excess(&self) -> Ratio {
        self.excess
    }

    #[must_use]
    pub const fn mae(&self) -> Ratio {
        self.mae
    }

    #[must_use]
    pub const fn interval(&self) -> RuleInterval {
        self.interval
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleSummary {
    TooFew,
    Ready(RuleReturnSummary),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuleResponseScore {
    group: RuleResponseGroup,
    resolved: RuleSampleCount,
    summary: RuleSummary,
}

impl RuleResponseScore {
    #[must_use]
    pub const fn group(&self) -> RuleResponseGroup {
        self.group
    }

    #[must_use]
    pub const fn resolved(&self) -> RuleSampleCount {
        self.resolved
    }

    #[must_use]
    pub const fn summary(&self) -> RuleSummary {
        self.summary
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleHorizonScore {
    horizon: OutcomeHorizon,
    resolved: RuleSampleCount,
    pending: RuleSampleCount,
    unavailable: RuleSampleCount,
    summary: RuleSummary,
    responses: Vec<RuleResponseScore>,
}

impl RuleHorizonScore {
    #[must_use]
    pub const fn horizon(&self) -> OutcomeHorizon {
        self.horizon
    }

    #[must_use]
    pub const fn resolved(&self) -> RuleSampleCount {
        self.resolved
    }

    #[must_use]
    pub const fn pending(&self) -> RuleSampleCount {
        self.pending
    }

    #[must_use]
    pub const fn unavailable(&self) -> RuleSampleCount {
        self.unavailable
    }

    #[must_use]
    pub const fn summary(&self) -> RuleSummary {
        self.summary
    }

    #[must_use]
    pub fn responses(&self) -> &[RuleResponseScore] {
        &self.responses
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleDirectionScore {
    direction: RuleSignalDirection,
    signals: RuleSampleCount,
    horizons: Vec<RuleHorizonScore>,
}

impl RuleDirectionScore {
    #[must_use]
    pub const fn direction(&self) -> RuleSignalDirection {
        self.direction
    }

    #[must_use]
    pub const fn signals(&self) -> RuleSampleCount {
        self.signals
    }

    #[must_use]
    pub fn horizons(&self) -> &[RuleHorizonScore] {
        &self.horizons
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleVersionMix {
    CurrentOnly,
    OlderExcluded(RuleSampleCount),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSignalScorecard {
    version_mix: RuleVersionMix,
    directions: Vec<RuleDirectionScore>,
}

impl RuleSignalScorecard {
    #[must_use]
    pub const fn version_mix(&self) -> RuleVersionMix {
        self.version_mix
    }

    #[must_use]
    pub fn directions(&self) -> &[RuleDirectionScore] {
        &self.directions
    }
}

#[derive(Debug, Clone, Copy)]
struct Sample {
    day: CalendarDate,
    outcome: ResolvedRuleOutcome,
    group: RuleResponseGroup,
}

fn mean(
    mut values: impl Iterator<Item = Ratio>,
    count: RuleSampleCount,
) -> Result<Ratio, PerformanceError> {
    let total = values.try_fold(Decimal::ZERO, |sum, value| {
        sum.checked_add(value.as_decimal())
            .ok_or(PerformanceError::Arithmetic)
    })?;
    total
        .checked_div(Decimal::from(count.0))
        .map(Ratio::new)
        .ok_or(PerformanceError::Arithmetic)
}

fn interval(samples: &[Sample], seed: BootstrapSeed) -> Result<RuleInterval, PerformanceError> {
    let points: Vec<(CalendarDate, PerformanceValue)> = samples
        .iter()
        .map(|sample| {
            (
                sample.day,
                PerformanceValue::from_number(Number::new(
                    sample.outcome.excess_return().as_decimal(),
                )),
            )
        })
        .collect();
    Ok(match crate::bootstrap::interval(&points, seed)? {
        BootstrapInterval::Ready(edge) => RuleInterval::Ready {
            lower: Ratio::new(edge.lower().number().as_decimal()),
            upper: Ratio::new(edge.upper().number().as_decimal()),
        },
        BootstrapInterval::InsufficientSamples | BootstrapInterval::Withheld(_, _) => {
            RuleInterval::NeedsMoreDays
        }
    })
}

fn stock_move(direction: RuleSignalDirection, net: Ratio) -> Ratio {
    match direction {
        RuleSignalDirection::Buy => net,
        RuleSignalDirection::Sell => {
            let mut decimal = net.as_decimal();
            decimal.set_sign_negative(!decimal.is_sign_negative());
            Ratio::new(decimal)
        }
    }
}

fn summarize(
    samples: &[Sample],
    direction: RuleSignalDirection,
    seed: BootstrapSeed,
) -> Result<RuleSummary, PerformanceError> {
    let count = RuleSampleCount(samples.len());
    if count < RULE_SCORECARD_MIN_SAMPLES {
        return Ok(RuleSummary::TooFew);
    }
    let outcomes = || samples.iter().map(|sample| sample.outcome);
    Ok(RuleSummary::Ready(RuleReturnSummary {
        stock: stock_move(
            direction,
            mean(outcomes().map(ResolvedRuleOutcome::net_return), count)?,
        ),
        benchmark: mean(outcomes().map(ResolvedRuleOutcome::benchmark_return), count)?,
        excess: mean(outcomes().map(ResolvedRuleOutcome::excess_return), count)?,
        mae: mean(outcomes().map(ResolvedRuleOutcome::mae), count)?,
        interval: interval(samples, seed)?,
    }))
}

fn horizon_score(
    entries: &[&RuleScorecardEntry],
    direction: RuleSignalDirection,
    horizon: OutcomeHorizon,
    seed: BootstrapSeed,
) -> Result<RuleHorizonScore, PerformanceError> {
    let mut samples = Vec::new();
    let mut pending = 0_usize;
    let mut unavailable = 0_usize;
    for entry in entries {
        match entry
            .outcomes
            .iter()
            .find(|(recorded, _)| *recorded == horizon)
            .map(|(_, state)| *state)
        {
            Some(StoredRuleOutcomeState::Resolved(outcome)) => samples.push(Sample {
                day: entry.signal_date,
                outcome,
                group: RuleResponseGroup::of(entry.response),
            }),
            Some(StoredRuleOutcomeState::Unavailable(_)) => {
                unavailable = unavailable.wrapping_add(1);
            }
            None => pending = pending.wrapping_add(1),
        }
    }
    let responses = RuleResponseGroup::ALL
        .into_iter()
        .map(|group| {
            let grouped: Vec<Sample> = samples
                .iter()
                .filter(|sample| sample.group == group)
                .copied()
                .collect();
            summarize(&grouped, direction, seed).map(|summary| RuleResponseScore {
                group,
                resolved: RuleSampleCount(grouped.len()),
                summary,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(RuleHorizonScore {
        horizon,
        resolved: RuleSampleCount(samples.len()),
        pending: RuleSampleCount(pending),
        unavailable: RuleSampleCount(unavailable),
        summary: summarize(&samples, direction, seed)?,
        responses,
    })
}

pub fn rule_signal_scorecard(
    entries: &[RuleScorecardEntry],
    current: &RuleVersion,
    seed: BootstrapSeed,
) -> Result<RuleSignalScorecard, PerformanceError> {
    let older = entries
        .iter()
        .filter(|entry| entry.rule_version != *current)
        .count();
    let directions = [RuleSignalDirection::Buy, RuleSignalDirection::Sell]
        .into_iter()
        .map(|direction| {
            let selected: Vec<&RuleScorecardEntry> = entries
                .iter()
                .filter(|entry| entry.rule_version == *current && entry.direction == direction)
                .collect();
            OutcomeHorizon::ALL
                .into_iter()
                .map(|horizon| horizon_score(&selected, direction, horizon, seed))
                .collect::<Result<Vec<_>, _>>()
                .map(|horizons| RuleDirectionScore {
                    direction,
                    signals: RuleSampleCount(selected.len()),
                    horizons,
                })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(RuleSignalScorecard {
        version_mix: if older == 0 {
            RuleVersionMix::CurrentOnly
        } else {
            RuleVersionMix::OlderExcluded(RuleSampleCount(older))
        },
        directions,
    })
}
