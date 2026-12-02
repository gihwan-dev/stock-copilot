use crate::fixture_tests::{code_config, kst, runtime};
use crate::{
    AiJobQueue, AiQueueAdmission, AiQueueError, DiscardJobRecords, EstimateBoard,
    EstimateCycleTally, EstimateRearm, EstimateStage, InstrumentEstimateJob,
    InstrumentEstimatePort, JobActivity, JobConfig, JobError, JobFuture, JobKind, JobRegistry,
    JobRunDetail, JobRunOutcome, JobTriggers, ManualRunCancel, ManualRunRequest, ManualWait,
    MissedPolicy, ScheduleRule, ScheduledJob, ScheduledJobId, Scheduler, SchedulerOptions,
};
use application::{EstimateProgress, EstimateStep, SingleEstimateOutcome};
use domain::{InstrumentId, Timestamp};
use std::future::Future;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock, RwLock};
use testkit_ports::SteppedClock;

const SINGLE: ScheduledJobId = ScheduledJobId::InstrumentEstimate;
const CYCLE: ScheduledJobId = ScheduledJobId::EstimateCycle;

type Gate = Result<AiQueueAdmission, AiQueueError>;

type Hook = Box<dyn Fn() + Send + Sync>;

struct GatedQueue {
    gate: Arc<RwLock<Gate>>,
    released: Arc<RwLock<Option<Hook>>>,
}

impl AiJobQueue for GatedQueue {
    fn request_background_slot(
        &self,
        _job: ScheduledJobId,
        _now: Timestamp,
    ) -> impl Future<Output = Result<AiQueueAdmission, AiQueueError>> + Send {
        std::future::ready(*self.gate.read().expect("문"))
    }

    fn release_background_slot(
        &self,
        _job: ScheduledJobId,
        _now: Timestamp,
    ) -> impl Future<Output = Result<(), AiQueueError>> + Send {
        let hook = self.released.write().expect("반납").take();
        if let Some(run) = hook {
            run();
        }
        std::future::ready(Ok(()))
    }
}

fn id(value: &str) -> InstrumentId {
    InstrumentId::try_new(value).expect("종목")
}

#[derive(Default)]
struct ScriptedPort {
    paused: RwLock<Vec<InstrumentId>>,
    board: OnceLock<Arc<EstimateBoard>>,
    calls: RwLock<Vec<Vec<InstrumentId>>>,
    untouched: RwLock<Vec<InstrumentId>>,
    failure: RwLock<Option<JobError>>,
    during: RwLock<Option<Hook>>,
}

impl ScriptedPort {
    fn submit(&self, instruments: &[InstrumentId]) -> EstimateCycleTally {
        let board = self.board.get().expect("보드");
        let untouched = self.untouched.read().expect("제외").clone();
        let paused = self.paused.read().expect("멈춤").clone();
        let mut submitted = 0_u32;
        for instrument in instruments {
            if untouched.contains(instrument) {
                continue;
            }
            if paused.contains(instrument) {
                board.mark_each(&[instrument], EstimateStep::Released);
                continue;
            }
            board.mark(instrument, EstimateStep::Running);
            board.mark(
                instrument,
                EstimateStep::Finished(SingleEstimateOutcome::Submitted),
            );
            submitted = submitted.saturating_add(1);
        }
        EstimateCycleTally {
            attempted: submitted,
            submitted,
        }
    }
}

impl InstrumentEstimatePort for ScriptedPort {
    fn estimate(
        &self,
        instruments: &[InstrumentId],
        _now: Timestamp,
    ) -> impl Future<Output = Result<EstimateCycleTally, JobError>> + Send {
        self.calls.write().expect("호출").push(instruments.to_vec());
        let hook = self.during.write().expect("중간").take();
        if let Some(run) = hook {
            run();
        }
        let failure = self.failure.read().expect("실패").clone();
        std::future::ready(failure.map_or_else(|| Ok(self.submit(instruments)), Err))
    }
}

struct ProbeJob(Hook);

impl ScheduledJob for ProbeJob {
    fn id(&self) -> ScheduledJobId {
        CYCLE
    }

    fn default_config(&self) -> JobConfig {
        code_config(ScheduleRule::EventTriggered, MissedPolicy::Skip)
    }

    fn run(&self, _now: Timestamp) -> JobFuture<'_> {
        (self.0)();
        Box::pin(std::future::ready(Ok(JobRunDetail::new("probe", 0))))
    }
}

struct Rig {
    scheduler: Scheduler<SteppedClock, GatedQueue>,
    triggers: Arc<JobTriggers>,
    board: Arc<EstimateBoard>,
    port: Arc<ScriptedPort>,
    gate: Arc<RwLock<Gate>>,
    released: Arc<RwLock<Option<Hook>>>,
    notices: Arc<AtomicU32>,
}

fn rig_with(first: Gate, extra: Option<ProbeJob>) -> Rig {
    let notices = Arc::new(AtomicU32::new(0));
    let counted = Arc::clone(&notices);
    let board = Arc::new(EstimateBoard::with_notice(Arc::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
    })));
    let port = Arc::new(ScriptedPort::default());
    port.board.set(Arc::clone(&board)).expect("보드 연결");
    let gate = Arc::new(RwLock::new(first));
    let mut registry = JobRegistry::new();
    registry
        .register(InstrumentEstimateJob::new(
            Arc::clone(&port),
            Arc::clone(&board),
        ))
        .expect("등록");
    if let Some(job) = extra {
        registry.register(job).expect("등록");
    }
    let released = Arc::new(RwLock::new(None));
    let rearm = Arc::new(EstimateRearm::new(
        Arc::new(DiscardJobRecords),
        Arc::clone(&board),
    ));
    let scheduler = Scheduler::with_options(
        Arc::new(SteppedClock::new(kst(2026, 11, 25, 10, 0))),
        Arc::new(GatedQueue {
            gate: Arc::clone(&gate),
            released: Arc::clone(&released),
        }),
        registry,
        SchedulerOptions {
            records: Arc::<EstimateRearm>::clone(&rearm),
            ..SchedulerOptions::default()
        },
    )
    .expect("스케줄러");
    let triggers = scheduler.triggers();
    rearm.bind(Arc::clone(&triggers));
    Rig {
        scheduler,
        triggers,
        board,
        port,
        gate,
        released,
        notices,
    }
}

fn rig(first: Gate) -> Rig {
    rig_with(first, None)
}

impl Rig {
    fn request(&self, instrument: &str) -> ManualRunRequest {
        self.board.request(&self.triggers, id(instrument))
    }

    fn cancel(&self, instrument: &str) -> ManualRunCancel {
        self.board.cancel(&self.triggers, &id(instrument))
    }

    fn job(&self) -> Option<JobActivity> {
        self.triggers.activity_of(SINGLE)
    }

    fn stage(&self, instrument: &str) -> Option<EstimateStage> {
        self.board
            .snapshot()
            .stages
            .into_iter()
            .find(|(found, _)| *found == id(instrument))
            .map(|(_, stage)| stage)
    }
}

#[test]
fn requested_instrument_runs_alone_and_ends_updated() {
    runtime().block_on(async {
        let rig = rig(Ok(AiQueueAdmission::Admitted));
        assert_eq!(rig.request("A005930"), ManualRunRequest::Accepted);
        assert_eq!(rig.job(), Some(JobActivity::Queued));
        assert_eq!(rig.board.snapshot().requested, vec![id("A005930")]);
        let report = rig.scheduler.tick_once().await;
        assert_eq!(
            report.records[0].outcome,
            JobRunOutcome::Executed(JobRunDetail::new("instrument_estimates_submitted", 1))
        );
        assert_eq!(
            *rig.port.calls.read().expect("호출"),
            vec![vec![id("A005930")]]
        );
        assert_eq!(rig.stage("A005930"), Some(EstimateStage::Updated));
        assert_eq!(rig.board.snapshot().requested, Vec::new());
        assert_eq!(rig.job(), Some(JobActivity::Idle));
        assert_eq!(rig.scheduler.tick_once().await.records.len(), 0);
        assert!(rig.notices.load(Ordering::SeqCst) >= 3);
    });
}

#[test]
fn the_same_instrument_is_not_requested_twice_while_it_waits() {
    runtime().block_on(async {
        let rig = rig(Ok(AiQueueAdmission::PausedForChat));
        assert_eq!(rig.request("A005930"), ManualRunRequest::Accepted);
        assert_eq!(rig.request("A005930"), ManualRunRequest::AlreadyActive);
        assert_eq!(rig.scheduler.tick_once().await.records.len(), 0);
        assert_eq!(rig.job(), Some(JobActivity::Waiting(ManualWait::Busy)));
        assert_eq!(rig.request("A005930"), ManualRunRequest::AlreadyActive);
        assert_eq!(rig.request("AAPL"), ManualRunRequest::Accepted);
        assert_eq!(
            rig.board.snapshot().requested,
            vec![id("A005930"), id("AAPL")]
        );
        assert_eq!(rig.port.calls.read().expect("호출").len(), 0);
    });
}

#[test]
fn waiting_requests_follow_the_ai_limit_and_run_together_once_admitted() {
    runtime().block_on(async {
        let rig = rig(Ok(AiQueueAdmission::BudgetReached { resumes_at: None }));
        assert_eq!(rig.request("A005930"), ManualRunRequest::Accepted);
        assert_eq!(rig.scheduler.tick_once().await.records.len(), 0);
        assert_eq!(rig.job(), Some(JobActivity::Waiting(ManualWait::Limit)));
        assert_eq!(rig.request("AAPL"), ManualRunRequest::Accepted);
        *rig.gate.write().expect("문") = Ok(AiQueueAdmission::Admitted);
        let report = rig.scheduler.tick_once().await;
        assert_eq!(
            report.records[0].outcome,
            JobRunOutcome::Executed(JobRunDetail::new("instrument_estimates_submitted", 2))
        );
        assert_eq!(
            *rig.port.calls.read().expect("호출"),
            vec![vec![id("A005930"), id("AAPL")]]
        );
    });
}

#[test]
fn cancelling_the_last_waiting_instrument_withdraws_the_run() {
    runtime().block_on(async {
        let rig = rig(Ok(AiQueueAdmission::PausedForChat));
        assert_eq!(rig.request("A005930"), ManualRunRequest::Accepted);
        assert_eq!(rig.cancel("A005930"), ManualRunCancel::NotWaiting);
        assert_eq!(rig.scheduler.tick_once().await.records.len(), 0);
        assert_eq!(rig.request("AAPL"), ManualRunRequest::Accepted);
        assert_eq!(rig.cancel("MSFT"), ManualRunCancel::NotWaiting);
        assert_eq!(rig.cancel("A005930"), ManualRunCancel::Cancelled);
        assert_eq!(rig.job(), Some(JobActivity::Waiting(ManualWait::Busy)));
        assert_eq!(rig.board.snapshot().requested, vec![id("AAPL")]);
        assert_eq!(rig.cancel("AAPL"), ManualRunCancel::Cancelled);
        assert_eq!(rig.job(), Some(JobActivity::Idle));
        *rig.gate.write().expect("문") = Ok(AiQueueAdmission::Admitted);
        assert_eq!(rig.scheduler.tick_once().await.records.len(), 0);
        assert_eq!(rig.port.calls.read().expect("호출").len(), 0);
        assert_eq!(rig.cancel("AAPL"), ManualRunCancel::NotWaiting);
    });
}

#[test]
fn an_instrument_the_run_never_reached_ends_failed() {
    runtime().block_on(async {
        let rig = rig(Ok(AiQueueAdmission::Admitted));
        rig.port.untouched.write().expect("제외").push(id("AAPL"));
        assert_eq!(rig.request("A005930"), ManualRunRequest::Accepted);
        assert_eq!(rig.request("AAPL"), ManualRunRequest::Accepted);
        let report = rig.scheduler.tick_once().await;
        assert_eq!(
            report.records[0].outcome,
            JobRunOutcome::Executed(JobRunDetail::new("instrument_estimates_submitted", 1))
        );
        assert_eq!(rig.stage("A005930"), Some(EstimateStage::Updated));
        assert_eq!(rig.stage("AAPL"), Some(EstimateStage::Failed));
    });
}

#[test]
fn a_run_paused_midway_keeps_the_rest_waiting_and_runs_it_once_the_wait_ends() {
    runtime().block_on(async {
        let rig = rig(Ok(AiQueueAdmission::Admitted));
        let (board, triggers) = (Arc::clone(&rig.board), Arc::clone(&rig.triggers));
        let (gate, port) = (Arc::clone(&rig.gate), Arc::clone(&rig.port));
        *rig.port.during.write().expect("중간") = Some(Box::new(move || {
            assert_eq!(
                board.request(&triggers, id("AAPL")),
                ManualRunRequest::Accepted
            );
            *gate.write().expect("문") = Ok(AiQueueAdmission::PausedForChat);
            port.paused.write().expect("멈춤").push(id("AAPL"));
        }));
        assert_eq!(rig.request("A005930"), ManualRunRequest::Accepted);
        let report = rig.scheduler.tick_once().await;
        assert_eq!(
            report.records[0].outcome,
            JobRunOutcome::Executed(JobRunDetail::new("instrument_estimates_submitted", 1))
        );
        assert_eq!(
            *rig.port.calls.read().expect("호출"),
            vec![vec![id("A005930")], vec![id("AAPL")]]
        );
        assert_eq!(rig.stage("A005930"), Some(EstimateStage::Updated));
        assert_eq!(rig.stage("AAPL"), None);
        assert_eq!(rig.board.snapshot().requested, vec![id("AAPL")]);
        assert_eq!(rig.job(), Some(JobActivity::Queued));
        assert_eq!(rig.scheduler.tick_once().await.records.len(), 0);
        assert_eq!(rig.job(), Some(JobActivity::Waiting(ManualWait::Busy)));
        assert_eq!(rig.request("AAPL"), ManualRunRequest::AlreadyActive);
        assert_eq!(rig.port.calls.read().expect("호출").len(), 2);
        rig.port.paused.write().expect("멈춤").clear();
        *rig.gate.write().expect("문") = Ok(AiQueueAdmission::Admitted);
        let _resumed = rig.scheduler.tick_once().await;
        assert_eq!(rig.stage("AAPL"), Some(EstimateStage::Updated));
        assert_eq!(rig.board.snapshot().requested, Vec::new());
        assert_eq!(rig.job(), Some(JobActivity::Idle));
    });
}

#[test]
fn a_paused_request_can_be_cancelled_while_it_waits_again() {
    runtime().block_on(async {
        let rig = rig(Ok(AiQueueAdmission::Admitted));
        rig.port.paused.write().expect("멈춤").push(id("AAPL"));
        assert_eq!(rig.request("AAPL"), ManualRunRequest::Accepted);
        let _paused = rig.scheduler.tick_once().await;
        *rig.gate.write().expect("문") = Ok(AiQueueAdmission::BudgetReached { resumes_at: None });
        let _held = rig.scheduler.tick_once().await;
        assert_eq!(rig.job(), Some(JobActivity::Waiting(ManualWait::Limit)));
        assert_eq!(rig.cancel("AAPL"), ManualRunCancel::Cancelled);
        assert_eq!(rig.job(), Some(JobActivity::Idle));
        assert_eq!(rig.board.snapshot().requested, Vec::new());
        assert_eq!(rig.stage("AAPL"), None);
    });
}

#[test]
fn a_broken_run_does_not_put_released_instruments_back() {
    runtime().block_on(async {
        let rig = rig(Ok(AiQueueAdmission::Admitted));
        let board = Arc::clone(&rig.board);
        *rig.port.during.write().expect("중간") = Some(Box::new(move || {
            board.mark_each(&[&id("AAPL")], EstimateStep::Released);
        }));
        *rig.port.failure.write().expect("실패") =
            Some(JobError::PortUnavailable(String::from("estimate-flow")));
        assert_eq!(rig.request("AAPL"), ManualRunRequest::Accepted);
        let _broken = rig.scheduler.tick_once().await;
        assert_eq!(rig.stage("AAPL"), Some(EstimateStage::Failed));
        assert_eq!(rig.board.snapshot().requested, Vec::new());
        assert_eq!(rig.job(), Some(JobActivity::Idle));
    });
}

#[test]
fn a_request_the_cycle_already_handled_is_dropped_and_not_estimated_again() {
    runtime().block_on(async {
        let rig = rig(Ok(AiQueueAdmission::PausedForChat));
        assert_eq!(rig.request("A005930"), ManualRunRequest::Accepted);
        assert_eq!(rig.request("AAPL"), ManualRunRequest::Accepted);
        let _held = rig.scheduler.tick_once().await;
        rig.board.mark_each(&[&id("A005930")], EstimateStep::Queued);
        rig.board.mark(&id("A005930"), EstimateStep::Running);
        assert_eq!(
            rig.board.snapshot().requested,
            vec![id("A005930"), id("AAPL")]
        );
        rig.board.mark(
            &id("A005930"),
            EstimateStep::Finished(SingleEstimateOutcome::Submitted),
        );
        assert_eq!(rig.board.snapshot().requested, vec![id("AAPL")]);
        *rig.gate.write().expect("문") = Ok(AiQueueAdmission::Admitted);
        let _single = rig.scheduler.tick_once().await;
        assert_eq!(
            *rig.port.calls.read().expect("호출"),
            vec![vec![id("AAPL")]]
        );
        assert_eq!(rig.stage("A005930"), Some(EstimateStage::Updated));
    });
}

#[test]
fn a_run_whose_every_request_the_cycle_handled_estimates_nothing() {
    runtime().block_on(async {
        let rig = rig(Ok(AiQueueAdmission::Admitted));
        assert_eq!(rig.request("A005930"), ManualRunRequest::Accepted);
        rig.board.mark(
            &id("A005930"),
            EstimateStep::Finished(SingleEstimateOutcome::Failed),
        );
        let report = rig.scheduler.tick_once().await;
        assert_eq!(
            report.records[0].outcome,
            JobRunOutcome::Executed(JobRunDetail::new("instrument_estimates_submitted", 0))
        );
        assert_eq!(rig.port.calls.read().expect("호출").len(), 0);
        assert_eq!(rig.stage("A005930"), Some(EstimateStage::Failed));
    });
}

#[test]
fn a_request_made_after_the_last_batch_is_taken_still_runs() {
    runtime().block_on(async {
        let rig = rig(Ok(AiQueueAdmission::Admitted));
        let (board, triggers) = (Arc::clone(&rig.board), Arc::clone(&rig.triggers));
        let seen = Arc::new(RwLock::new(Vec::new()));
        let log = Arc::clone(&seen);
        *rig.released.write().expect("반납") = Some(Box::new(move || {
            let mut outcomes = log.write().expect("기록");
            outcomes.push(triggers.activity_of(SINGLE) == Some(JobActivity::Running));
            outcomes.push(board.request(&triggers, id("AAPL")) == ManualRunRequest::Accepted);
        }));
        assert_eq!(rig.request("A005930"), ManualRunRequest::Accepted);
        let _first = rig.scheduler.tick_once().await;
        assert_eq!(*seen.read().expect("기록"), vec![true, true]);
        assert_eq!(
            *rig.port.calls.read().expect("호출"),
            vec![vec![id("A005930")]]
        );
        assert_eq!(rig.board.snapshot().requested, vec![id("AAPL")]);
        assert_eq!(rig.job(), Some(JobActivity::Queued));
        let _second = rig.scheduler.tick_once().await;
        assert_eq!(
            *rig.port.calls.read().expect("호출"),
            vec![vec![id("A005930")], vec![id("AAPL")]]
        );
        assert_eq!(rig.stage("AAPL"), Some(EstimateStage::Updated));
        assert_eq!(rig.job(), Some(JobActivity::Idle));
    });
}

#[test]
fn queueing_a_whole_cycle_notifies_once_and_finishing_waits_for_the_next_notice() {
    let notices = Arc::new(AtomicU32::new(0));
    let counted = Arc::clone(&notices);
    let board = EstimateBoard::with_notice(Arc::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
    }));
    let (first, second, third) = (id("A"), id("B"), id("C"));
    board.mark_each(&[&first, &second, &third], EstimateStep::Queued);
    assert_eq!(notices.load(Ordering::SeqCst), 1);
    assert_eq!(board.snapshot().stages.len(), 3);
    board.mark(&first, EstimateStep::Running);
    assert_eq!(notices.load(Ordering::SeqCst), 2);
    board.mark(
        &first,
        EstimateStep::Finished(SingleEstimateOutcome::Submitted),
    );
    assert_eq!(notices.load(Ordering::SeqCst), 2);
    board.mark_each(&[&second, &third], EstimateStep::Released);
    assert_eq!(notices.load(Ordering::SeqCst), 3);
    assert_eq!(
        board.snapshot().stages,
        vec![(first, EstimateStage::Updated)]
    );
    board.mark_each(&[], EstimateStep::Released);
    assert_eq!(notices.load(Ordering::SeqCst), 3);
}

#[test]
fn rearming_only_requests_the_job_when_something_is_still_asked() {
    runtime().block_on(async {
        let rig = rig(Ok(AiQueueAdmission::Admitted));
        assert_eq!(
            rig.board.rearm(&rig.triggers),
            ManualRunRequest::AlreadyActive
        );
        assert_eq!(rig.job(), Some(JobActivity::Idle));
    });
}

#[test]
fn a_port_failure_fails_every_requested_instrument_and_the_run() {
    runtime().block_on(async {
        let rig = rig(Ok(AiQueueAdmission::Admitted));
        *rig.port.failure.write().expect("실패") =
            Some(JobError::PortUnavailable(String::from("estimate-flow")));
        assert_eq!(rig.request("A005930"), ManualRunRequest::Accepted);
        let report = rig.scheduler.tick_once().await;
        assert_eq!(
            report.records[0].outcome,
            JobRunOutcome::Failed(JobError::PortUnavailable(String::from("estimate-flow")))
        );
        assert_eq!(rig.stage("A005930"), Some(EstimateStage::Failed));
        assert_eq!(rig.job(), Some(JobActivity::Idle));
        *rig.port.failure.write().expect("실패") = None;
        assert_eq!(rig.request("A005930"), ManualRunRequest::Accepted);
        let _retried = rig.scheduler.tick_once().await;
        assert_eq!(rig.stage("A005930"), Some(EstimateStage::Updated));
    });
}

#[test]
fn a_request_made_while_the_run_is_going_joins_the_same_run() {
    runtime().block_on(async {
        let rig = rig(Ok(AiQueueAdmission::Admitted));
        let board = Arc::clone(&rig.board);
        let triggers = Arc::clone(&rig.triggers);
        let seen = Arc::new(RwLock::new(Vec::new()));
        let log = Arc::clone(&seen);
        *rig.port.during.write().expect("중간") = Some(Box::new(move || {
            let mut outcomes = log.write().expect("기록");
            outcomes.push(board.request(&triggers, id("A005930")));
            outcomes.push(board.request(&triggers, id("AAPL")));
            outcomes.push(board.request(&triggers, id("AAPL")));
        }));
        assert_eq!(rig.request("A005930"), ManualRunRequest::Accepted);
        let report = rig.scheduler.tick_once().await;
        assert_eq!(
            *seen.read().expect("기록"),
            vec![
                ManualRunRequest::AlreadyActive,
                ManualRunRequest::Accepted,
                ManualRunRequest::AlreadyActive,
            ]
        );
        assert_eq!(
            *rig.port.calls.read().expect("호출"),
            vec![vec![id("A005930")], vec![id("AAPL")]]
        );
        assert_eq!(
            report.records[0].outcome,
            JobRunOutcome::Executed(JobRunDetail::new("instrument_estimates_submitted", 2))
        );
        assert_eq!(rig.stage("AAPL"), Some(EstimateStage::Updated));
    });
}

#[test]
fn an_instrument_inside_the_running_cycle_is_not_requested_again() {
    runtime().block_on(async {
        let slot: Arc<OnceLock<(Arc<EstimateBoard>, Arc<JobTriggers>)>> = Arc::new(OnceLock::new());
        let seen = Arc::new(RwLock::new(Vec::new()));
        let (inner, log) = (Arc::clone(&slot), Arc::clone(&seen));
        let probe = ProbeJob(Box::new(move || {
            let (board, triggers) = inner.get().expect("연결");
            board.mark(&id("A005930"), EstimateStep::Queued);
            let mut outcomes = log.write().expect("기록");
            outcomes.push(board.request(triggers, id("A005930")));
            outcomes.push(board.request(triggers, id("AAPL")));
            board.mark(&id("A005930"), EstimateStep::Released);
        }));
        let rig = rig_with(Ok(AiQueueAdmission::Admitted), Some(probe));
        slot.set((Arc::clone(&rig.board), Arc::clone(&rig.triggers)))
            .expect("연결");
        rig.triggers.trigger(CYCLE);
        let _cycle = rig.scheduler.tick_once().await;
        assert_eq!(
            *seen.read().expect("기록"),
            vec![ManualRunRequest::AlreadyActive, ManualRunRequest::Accepted]
        );
        assert_eq!(rig.stage("A005930"), None);
        let _single = rig.scheduler.tick_once().await;
        assert_eq!(
            *rig.port.calls.read().expect("호출"),
            vec![vec![id("AAPL")]]
        );
    });
}

#[test]
fn a_stage_left_over_from_an_ended_cycle_does_not_block_a_new_request() {
    runtime().block_on(async {
        let rig = rig(Ok(AiQueueAdmission::Admitted));
        rig.board.mark(&id("A005930"), EstimateStep::Queued);
        assert_eq!(rig.request("A005930"), ManualRunRequest::Accepted);
    });
}

#[test]
fn requests_and_cancels_report_an_unregistered_job() {
    let scheduler = Scheduler::new(
        Arc::new(SteppedClock::new(kst(2026, 11, 25, 10, 0))),
        Arc::new(GatedQueue {
            gate: Arc::new(RwLock::new(Ok(AiQueueAdmission::Admitted))),
            released: Arc::new(RwLock::new(None)),
        }),
        JobRegistry::new(),
    )
    .expect("스케줄러");
    let board = EstimateBoard::new();
    let triggers = scheduler.triggers();
    assert_eq!(
        board.request(&triggers, id("A005930")),
        ManualRunRequest::UnknownJob
    );
    assert_eq!(
        board.cancel(&triggers, &id("A005930")),
        ManualRunCancel::UnknownJob
    );
    assert_eq!(board.snapshot().requested, Vec::new());
}

#[test]
fn progress_marks_map_to_stages_and_release_only_clears_unfinished_ones() {
    let board = EstimateBoard::new();
    let stage = |instrument: &str| {
        board
            .snapshot()
            .stages
            .into_iter()
            .find(|(found, _)| *found == id(instrument))
            .map(|(_, stage)| stage)
    };
    board.mark(&id("A"), EstimateStep::Queued);
    assert_eq!(stage("A"), Some(EstimateStage::Queued));
    board.mark(&id("A"), EstimateStep::Running);
    assert_eq!(stage("A"), Some(EstimateStage::Running));
    for (outcome, expected) in [
        (SingleEstimateOutcome::Submitted, EstimateStage::Updated),
        (SingleEstimateOutcome::NoTask, EstimateStage::Skipped),
        (SingleEstimateOutcome::NotSubmitted, EstimateStage::Failed),
        (SingleEstimateOutcome::Failed, EstimateStage::Failed),
    ] {
        board.mark(&id("A"), EstimateStep::Finished(outcome));
        assert_eq!(stage("A"), Some(expected));
        board.mark(&id("A"), EstimateStep::Released);
        assert_eq!(stage("A"), Some(expected));
    }
    board.mark(&id("B"), EstimateStep::Queued);
    board.mark(&id("B"), EstimateStep::Released);
    assert_eq!(stage("B"), None);
    board.mark(&id("C"), EstimateStep::Running);
    board.mark(&id("C"), EstimateStep::Released);
    assert_eq!(stage("C"), None);
    assert!(EstimateStage::Queued.is_in_flight());
    assert!(!EstimateStage::Updated.is_in_flight());
}

#[test]
fn the_single_estimate_job_is_an_event_triggered_ai_job() {
    let rig = rig(Ok(AiQueueAdmission::Admitted));
    let job = InstrumentEstimateJob::new(Arc::clone(&rig.port), Arc::clone(&rig.board));
    assert_eq!(job.id(), SINGLE);
    assert_eq!(
        job.default_config(),
        JobConfig {
            kind: JobKind::AiBackground,
            ..code_config(ScheduleRule::EventTriggered, MissedPolicy::Skip)
        }
    );
    assert_eq!(SINGLE.as_code(), "instrument_estimate");
    assert_eq!(
        ScheduledJobId::from_code("instrument_estimate"),
        Some(SINGLE)
    );
}
