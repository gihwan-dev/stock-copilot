use std::future::Future;

use domain::{InstrumentId, Timestamp};

use crate::{Clock, SystemPortError, TrackedUniverse, TrackingTarget};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CycleAdmission {
    Admitted,
    Paused { resumes_at: Option<Timestamp> },
}

pub trait BackgroundBudget: Send + Sync {
    fn admit(
        &self,
        now: Timestamp,
    ) -> impl Future<Output = Result<CycleAdmission, SystemPortError>> + Send;
    fn release(&self, now: Timestamp) -> impl Future<Output = Result<(), SystemPortError>> + Send;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SingleEstimateOutcome {
    Submitted,
    NotSubmitted,
    NoTask,
    Failed,
}

pub trait SingleEstimateRunner: Send + Sync {
    fn estimate(
        &self,
        target: &TrackingTarget,
    ) -> impl Future<Output = Result<SingleEstimateOutcome, SystemPortError>> + Send;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EstimateStep {
    Queued,
    Running,
    Finished(SingleEstimateOutcome),
    Released,
}

pub trait EstimateProgress: Send + Sync {
    fn mark(&self, instrument: &InstrumentId, step: EstimateStep);

    fn mark_each(&self, instruments: &[&InstrumentId], step: EstimateStep) {
        for instrument in instruments {
            self.mark(instrument, step);
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct NoEstimateProgress;

impl EstimateProgress for NoEstimateProgress {
    fn mark(&self, _instrument: &InstrumentId, _step: EstimateStep) {}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CycleProgress {
    Finished,
    Paused {
        resume_after: Option<InstrumentId>,
        resumes_at: Option<Timestamp>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EstimateCycleReport {
    pub attempted: Vec<(InstrumentId, SingleEstimateOutcome)>,
    pub progress: CycleProgress,
}

pub struct RunEstimateCycle<'a, Runner, Budget, TimeSource> {
    runner: &'a Runner,
    budget: &'a Budget,
    clock: &'a TimeSource,
    progress: &'a dyn EstimateProgress,
}

impl<Runner, Budget, TimeSource> std::fmt::Debug
    for RunEstimateCycle<'_, Runner, Budget, TimeSource>
{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunEstimateCycle").finish_non_exhaustive()
    }
}

impl<'a, Runner, Budget, TimeSource> RunEstimateCycle<'a, Runner, Budget, TimeSource>
where
    Runner: SingleEstimateRunner,
    Budget: BackgroundBudget,
    TimeSource: Clock,
{
    #[must_use]
    pub const fn new(runner: &'a Runner, budget: &'a Budget, clock: &'a TimeSource) -> Self {
        Self {
            runner,
            budget,
            clock,
            progress: &NoEstimateProgress,
        }
    }

    #[must_use]
    pub const fn observed(mut self, progress: &'a dyn EstimateProgress) -> Self {
        self.progress = progress;
        self
    }

    pub async fn execute(
        &self,
        universe: &TrackedUniverse,
        resume_after: Option<&InstrumentId>,
    ) -> Result<EstimateCycleReport, SystemPortError> {
        let targets = universe.monitoring_targets();
        let start = resume_after
            .and_then(|last| {
                targets
                    .iter()
                    .position(|target| target.instrument() == last)
            })
            .map_or(0_usize, |index| index.saturating_add(1_usize));
        let remaining: Vec<&TrackingTarget> = targets.iter().skip(start).collect();
        self.run_queue(&remaining, resume_after.cloned()).await
    }

    pub async fn execute_selected(
        &self,
        universe: &TrackedUniverse,
        selected: &[InstrumentId],
    ) -> Result<EstimateCycleReport, SystemPortError> {
        let chosen: Vec<&TrackingTarget> = universe
            .estimate_targets()
            .iter()
            .filter(|target| selected.contains(target.instrument()))
            .collect();
        self.run_queue(&chosen, None).await
    }

    async fn run_queue(
        &self,
        queue: &[&TrackingTarget],
        resumed_from: Option<InstrumentId>,
    ) -> Result<EstimateCycleReport, SystemPortError> {
        let queued: Vec<&InstrumentId> = queue.iter().map(|target| target.instrument()).collect();
        self.progress.mark_each(&queued, EstimateStep::Queued);
        let mut attempted = Vec::new();
        let outcome = self.drain_queue(queue, resumed_from, &mut attempted).await;
        let released: Vec<&InstrumentId> = queued.iter().skip(attempted.len()).copied().collect();
        self.progress.mark_each(&released, EstimateStep::Released);
        outcome.map(|progress| EstimateCycleReport {
            attempted,
            progress,
        })
    }

    async fn drain_queue(
        &self,
        queue: &[&TrackingTarget],
        resumed_from: Option<InstrumentId>,
        attempted: &mut Vec<(InstrumentId, SingleEstimateOutcome)>,
    ) -> Result<CycleProgress, SystemPortError> {
        let mut last = resumed_from;
        for target in queue {
            match self.budget.admit(self.clock.now()).await? {
                CycleAdmission::Paused { resumes_at } => {
                    return Ok(CycleProgress::Paused {
                        resume_after: last,
                        resumes_at,
                    });
                }
                CycleAdmission::Admitted => {}
            }
            self.progress
                .mark(target.instrument(), EstimateStep::Running);
            let result = self.runner.estimate(target).await;
            let outcome = match result {
                Ok(outcome) => outcome,
                Err(_error) => SingleEstimateOutcome::Failed,
            };
            self.progress
                .mark(target.instrument(), EstimateStep::Finished(outcome));
            attempted.push((target.instrument().clone(), outcome));
            last = Some(target.instrument().clone());
            self.budget.release(self.clock.now()).await?;
        }
        Ok(CycleProgress::Finished)
    }
}
