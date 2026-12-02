use crate::activity::{JobActivity, ManualRunCancel, ManualRunRequest};
use crate::briefing_jobs::EstimateCycleTally;
use crate::engine::{JobRecordSink, JobTriggers};
use crate::registry::{JobFuture, ScheduledJob};
use crate::types::{
    JobConfig, JobEnablement, JobError, JobExecutionRecord, JobKind, JobRunDetail, MissedPolicy,
    ScheduleRule, ScheduledJobId,
};
use application::{EstimateProgress, EstimateStep, SingleEstimateOutcome};
use domain::{InstrumentId, Timestamp};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{Debug, Formatter};
use std::future::Future;
use std::sync::{Arc, OnceLock, RwLock, RwLockReadGuard, RwLockWriteGuard};

const SINGLE: ScheduledJobId = ScheduledJobId::InstrumentEstimate;
const CYCLE: ScheduledJobId = ScheduledJobId::EstimateCycle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EstimateStage {
    Queued,
    Running,
    Updated,
    Skipped,
    Failed,
}

impl EstimateStage {
    #[must_use]
    pub const fn is_in_flight(self) -> bool {
        match self {
            Self::Queued | Self::Running => true,
            Self::Updated | Self::Skipped | Self::Failed => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EstimateBoardSnapshot {
    pub requested: Vec<InstrumentId>,
    pub stages: Vec<(InstrumentId, EstimateStage)>,
}

pub type EstimateNotice = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum BatchFlow {
    #[default]
    Steady,
    Paused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BatchResult {
    Completed,
    Broken,
}

#[derive(Debug, Default)]
struct BoardState {
    requested: BTreeSet<InstrumentId>,
    stages: BTreeMap<InstrumentId, EstimateStage>,
    batch: BTreeSet<InstrumentId>,
    flow: BatchFlow,
}

impl BoardState {
    fn in_flight(&self, instrument: &InstrumentId) -> bool {
        self.stages
            .get(instrument)
            .is_some_and(|stage| stage.is_in_flight())
    }

    fn apply(&mut self, instrument: &InstrumentId, step: EstimateStep) {
        match stage_after(step) {
            Some(reached) => {
                self.stages.insert(instrument.clone(), reached);
                if !reached.is_in_flight() {
                    self.requested.remove(instrument);
                }
            }
            None if self.in_flight(instrument) => {
                self.stages.remove(instrument);
                if self.batch.contains(instrument) {
                    self.requested.insert(instrument.clone());
                    self.flow = BatchFlow::Paused;
                }
            }
            None => {}
        }
    }

    fn open_batch(&mut self) -> Vec<InstrumentId> {
        let batch = self.requested.clone();
        self.requested.clear();
        for instrument in &batch {
            self.stages
                .insert(instrument.clone(), EstimateStage::Queued);
        }
        self.flow = BatchFlow::Steady;
        self.batch.clone_from(&batch);
        batch.into_iter().collect()
    }

    fn close_batch(&mut self, result: BatchResult) -> BatchFlow {
        let batch = self.batch.clone();
        self.batch.clear();
        for instrument in &batch {
            if result == BatchResult::Broken {
                self.requested.remove(instrument);
            }
            if self.in_flight(instrument)
                || !(self.stages.contains_key(instrument) || self.requested.contains(instrument))
            {
                self.stages
                    .insert(instrument.clone(), EstimateStage::Failed);
            }
        }
        let flow = self.flow;
        self.flow = BatchFlow::Steady;
        match result {
            BatchResult::Completed => flow,
            BatchResult::Broken => BatchFlow::Steady,
        }
    }
}

pub struct EstimateBoard {
    state: RwLock<BoardState>,
    notice: EstimateNotice,
}

impl Debug for EstimateBoard {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EstimateBoard").finish_non_exhaustive()
    }
}

impl Default for EstimateBoard {
    fn default() -> Self {
        Self::with_notice(Arc::new(|| {}))
    }
}

fn running(triggers: &JobTriggers, id: ScheduledJobId) -> bool {
    triggers.activity_of(id) == Some(JobActivity::Running)
}

impl EstimateBoard {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_notice(notice: EstimateNotice) -> Self {
        Self {
            state: RwLock::new(BoardState::default()),
            notice,
        }
    }

    fn read(&self) -> RwLockReadGuard<'_, BoardState> {
        match self.state.read() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn write(&self) -> RwLockWriteGuard<'_, BoardState> {
        match self.state.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    #[must_use]
    pub fn snapshot(&self) -> EstimateBoardSnapshot {
        let state = self.read();
        EstimateBoardSnapshot {
            requested: state.requested.iter().cloned().collect(),
            stages: state
                .stages
                .iter()
                .map(|(instrument, stage)| (instrument.clone(), *stage))
                .collect(),
        }
    }

    #[must_use]
    pub fn request(&self, triggers: &JobTriggers, instrument: InstrumentId) -> ManualRunRequest {
        let outcome = Self::admit(&mut self.write(), triggers, instrument);
        if outcome == ManualRunRequest::Accepted {
            (self.notice)();
        }
        outcome
    }

    fn admit(
        state: &mut BoardState,
        triggers: &JobTriggers,
        instrument: InstrumentId,
    ) -> ManualRunRequest {
        let single = triggers.activity_of(SINGLE);
        let estimating = single == Some(JobActivity::Running) || running(triggers, CYCLE);
        if estimating && state.in_flight(&instrument) {
            return ManualRunRequest::AlreadyActive;
        }
        match single {
            None => ManualRunRequest::UnknownJob,
            Some(activity) => {
                let joined = if state.requested.insert(instrument) {
                    ManualRunRequest::Accepted
                } else {
                    ManualRunRequest::AlreadyActive
                };
                if activity == JobActivity::Idle {
                    let _queued = triggers.request(SINGLE);
                }
                joined
            }
        }
    }

    #[must_use]
    pub fn rearm(&self, triggers: &JobTriggers) -> ManualRunRequest {
        if self.read().requested.is_empty() {
            return ManualRunRequest::AlreadyActive;
        }
        triggers.request(SINGLE)
    }

    #[must_use]
    pub fn cancel(&self, triggers: &JobTriggers, instrument: &InstrumentId) -> ManualRunCancel {
        let outcome = Self::withdraw(&mut self.write(), triggers, instrument);
        if outcome == ManualRunCancel::Cancelled {
            (self.notice)();
        }
        outcome
    }

    fn withdraw(
        state: &mut BoardState,
        triggers: &JobTriggers,
        instrument: &InstrumentId,
    ) -> ManualRunCancel {
        match triggers.activity_of(SINGLE) {
            None => ManualRunCancel::UnknownJob,
            Some(JobActivity::Waiting(_)) if state.requested.remove(instrument) => {
                if state.requested.is_empty() {
                    let _withdrawn = triggers.cancel(SINGLE);
                }
                ManualRunCancel::Cancelled
            }
            Some(
                JobActivity::Idle
                | JobActivity::Queued
                | JobActivity::Waiting(_)
                | JobActivity::Running,
            ) => ManualRunCancel::NotWaiting,
        }
    }

    fn take_requested(&self) -> Vec<InstrumentId> {
        let batch = self.write().open_batch();
        if !batch.is_empty() {
            (self.notice)();
        }
        batch
    }

    fn settle(&self, result: BatchResult) -> BatchFlow {
        let flow = self.write().close_batch(result);
        (self.notice)();
        flow
    }
}

const fn stage_after(step: EstimateStep) -> Option<EstimateStage> {
    match step {
        EstimateStep::Queued => Some(EstimateStage::Queued),
        EstimateStep::Running => Some(EstimateStage::Running),
        EstimateStep::Finished(SingleEstimateOutcome::Submitted) => Some(EstimateStage::Updated),
        EstimateStep::Finished(SingleEstimateOutcome::NoTask) => Some(EstimateStage::Skipped),
        EstimateStep::Finished(
            SingleEstimateOutcome::NotSubmitted | SingleEstimateOutcome::Failed,
        ) => Some(EstimateStage::Failed),
        EstimateStep::Released => None,
    }
}

impl EstimateProgress for EstimateBoard {
    fn mark(&self, instrument: &InstrumentId, step: EstimateStep) {
        self.write().apply(instrument, step);
        match step {
            EstimateStep::Finished(_) => {}
            EstimateStep::Queued | EstimateStep::Running | EstimateStep::Released => {
                (self.notice)();
            }
        }
    }

    fn mark_each(&self, instruments: &[&InstrumentId], step: EstimateStep) {
        if instruments.is_empty() {
            return;
        }
        {
            let mut state = self.write();
            for instrument in instruments {
                state.apply(instrument, step);
            }
        }
        (self.notice)();
    }
}

pub struct EstimateRearm {
    inner: Arc<dyn JobRecordSink>,
    board: Arc<EstimateBoard>,
    triggers: OnceLock<Arc<JobTriggers>>,
}

impl Debug for EstimateRearm {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EstimateRearm").finish_non_exhaustive()
    }
}

impl EstimateRearm {
    #[must_use]
    pub const fn new(inner: Arc<dyn JobRecordSink>, board: Arc<EstimateBoard>) -> Self {
        Self {
            inner,
            board,
            triggers: OnceLock::new(),
        }
    }

    pub fn bind(&self, triggers: Arc<JobTriggers>) {
        let _bound = self.triggers.set(triggers);
    }
}

impl JobRecordSink for EstimateRearm {
    fn record(&self, record: &JobExecutionRecord) {
        self.inner.record(record);
        if record.id == SINGLE
            && let Some(triggers) = self.triggers.get()
        {
            let _queued = self.board.rearm(triggers);
        }
    }

    fn started(&self, id: ScheduledJobId) {
        self.inner.started(id);
    }

    fn held(&self, id: ScheduledJobId) {
        self.inner.held(id);
    }
}

pub trait InstrumentEstimatePort: Send + Sync {
    fn estimate(
        &self,
        instruments: &[InstrumentId],
        now: Timestamp,
    ) -> impl Future<Output = Result<EstimateCycleTally, JobError>> + Send;
}

#[derive(Debug)]
pub struct InstrumentEstimateJob<P> {
    port: Arc<P>,
    board: Arc<EstimateBoard>,
}

impl<P: InstrumentEstimatePort> InstrumentEstimateJob<P> {
    #[must_use]
    pub const fn new(port: Arc<P>, board: Arc<EstimateBoard>) -> Self {
        Self { port, board }
    }

    async fn drain(&self, now: Timestamp) -> Result<JobRunDetail, JobError> {
        let mut submitted = 0_u32;
        let mut first_failure = None;
        loop {
            let batch = self.board.take_requested();
            if batch.is_empty() {
                break;
            }
            let flow = match self.port.estimate(&batch, now).await {
                Ok(tally) => {
                    submitted = submitted.saturating_add(tally.submitted);
                    self.board.settle(BatchResult::Completed)
                }
                Err(error) => {
                    first_failure = first_failure.or(Some(error));
                    self.board.settle(BatchResult::Broken)
                }
            };
            if flow == BatchFlow::Paused {
                break;
            }
        }
        match first_failure {
            Some(error) => Err(error),
            None => Ok(JobRunDetail::new(
                "instrument_estimates_submitted",
                submitted,
            )),
        }
    }
}

impl<P: InstrumentEstimatePort> ScheduledJob for InstrumentEstimateJob<P> {
    fn id(&self) -> ScheduledJobId {
        SINGLE
    }

    fn default_config(&self) -> JobConfig {
        JobConfig {
            kind: JobKind::AiBackground,
            schedule: ScheduleRule::EventTriggered,
            missed_policy: MissedPolicy::Skip,
            enabled: JobEnablement::Enabled,
        }
    }

    fn run(&self, now: Timestamp) -> JobFuture<'_> {
        Box::pin(self.drain(now))
    }
}
