use super::{
    CancelInstrumentEstimateRequest, EstimateJobs, EstimateRunParts, RunInstrumentEstimateRequest,
    UiEstimateActivity, UiEstimateActivityRow, cancel_instrument_estimate_request, estimate_view,
    load_estimate_activity, request_instrument_estimate,
};
use crate::estimate_flow::EstimateRuns;
use crate::holdings_link::InstrumentDirectory;
use crate::ipc::error::IpcErrorKind;
use crate::ipc::job_activity::{UiManualCancelOutcome, UiManualRun, UiManualRunOutcome};
use domain::{InstrumentId, Nanosecond, OffsetSeconds, Symbol, Timestamp, UnixSeconds};
use scheduler::{
    DisabledAiJobQueue, EstimateBoardSnapshot, EstimateCycleTally, EstimateStage,
    InstrumentEstimateJob, InstrumentEstimatePort, JobActivity, JobError, JobRegistry, JobTriggers,
    ManualWait, Scheduler,
};
use std::future::Future;
use std::sync::Arc;
use testkit_ports::SteppedClock;
use testkit_ports::estimate_fixtures::sample_master;

fn id(value: &str) -> InstrumentId {
    InstrumentId::try_new(value).expect("종목")
}

fn symbol_of(instrument: &InstrumentId) -> Option<Symbol> {
    match instrument.as_str() {
        "kr-a" => Symbol::try_new("005930").ok(),
        "kr-b" => Symbol::try_new("000660").ok(),
        "us-a" => Symbol::try_new("AAPL").ok(),
        "us-b" => Symbol::try_new("MSFT").ok(),
        "us-c" => Symbol::try_new("NVDA").ok(),
        _ => None,
    }
}

fn rows(view: &super::UiEstimateActivityView) -> Vec<(&str, UiEstimateActivity)> {
    view.instruments
        .iter()
        .map(|row| (row.symbol.as_str(), row.activity))
        .collect()
}

fn cycle_snapshot() -> EstimateBoardSnapshot {
    EstimateBoardSnapshot {
        requested: Vec::new(),
        stages: vec![
            (id("kr-a"), EstimateStage::Updated),
            (id("kr-b"), EstimateStage::Running),
            (id("us-a"), EstimateStage::Queued),
            (id("us-b"), EstimateStage::Failed),
            (id("us-c"), EstimateStage::Skipped),
            (id("gone"), EstimateStage::Running),
        ],
    }
}

#[test]
fn a_running_cycle_shows_each_instrument_stage_by_symbol() {
    let view = estimate_view(
        &cycle_snapshot(),
        EstimateJobs {
            cycle: Some(JobActivity::Running),
            single: Some(JobActivity::Idle),
        },
        symbol_of,
    );
    crate::ipc::tests::assert_response_snapshot("get_estimate_activity", &view);
    assert_eq!(
        rows(&view),
        vec![
            ("000660", UiEstimateActivity::Running),
            ("005930", UiEstimateActivity::Updated),
            ("AAPL", UiEstimateActivity::Queued),
            ("MSFT", UiEstimateActivity::Failed),
            ("NVDA", UiEstimateActivity::Skipped),
        ]
    );
    assert_eq!(view.manual_run, UiManualRun::Available);
}

#[test]
fn unfinished_stages_disappear_once_no_estimate_job_is_running() {
    for single in [None, Some(JobActivity::Idle), Some(JobActivity::Queued)] {
        let view = estimate_view(
            &cycle_snapshot(),
            EstimateJobs {
                cycle: Some(JobActivity::Idle),
                single,
            },
            symbol_of,
        );
        assert_eq!(
            rows(&view),
            vec![
                ("005930", UiEstimateActivity::Updated),
                ("MSFT", UiEstimateActivity::Failed),
                ("NVDA", UiEstimateActivity::Skipped),
            ]
        );
    }
    let single = estimate_view(
        &cycle_snapshot(),
        EstimateJobs {
            cycle: None,
            single: Some(JobActivity::Running),
        },
        symbol_of,
    );
    assert_eq!(single.instruments.len(), 5);
}

#[test]
fn a_requested_instrument_shows_why_it_waits_over_its_last_result() {
    let snapshot = EstimateBoardSnapshot {
        requested: vec![id("us-b"), id("gone")],
        stages: vec![(id("us-b"), EstimateStage::Failed)],
    };
    let cases = [
        (Some(JobActivity::Queued), Some(UiEstimateActivity::Queued)),
        (Some(JobActivity::Running), Some(UiEstimateActivity::Queued)),
        (
            Some(JobActivity::Waiting(ManualWait::Busy)),
            Some(UiEstimateActivity::WaitingBusy),
        ),
        (
            Some(JobActivity::Waiting(ManualWait::Limit)),
            Some(UiEstimateActivity::WaitingLimit),
        ),
        (
            Some(JobActivity::Waiting(ManualWait::Unavailable)),
            Some(UiEstimateActivity::WaitingUnavailable),
        ),
        (Some(JobActivity::Idle), None),
        (None, None),
    ];
    for (single, expected) in cases {
        let view = estimate_view(
            &snapshot,
            EstimateJobs {
                cycle: None,
                single,
            },
            symbol_of,
        );
        assert_eq!(
            view.instruments,
            vec![UiEstimateActivityRow {
                symbol: String::from("MSFT"),
                activity: expected.unwrap_or(UiEstimateActivity::Failed),
            }]
        );
        assert_eq!(
            view.manual_run,
            match single {
                Some(_) => UiManualRun::Available,
                None => UiManualRun::Unavailable,
            }
        );
    }
}

#[test]
fn a_requested_instrument_the_cycle_is_working_on_shows_the_cycle_progress() {
    let snapshot = EstimateBoardSnapshot {
        requested: vec![id("kr-a"), id("us-a"), id("us-b")],
        stages: vec![
            (id("kr-a"), EstimateStage::Running),
            (id("us-a"), EstimateStage::Queued),
            (id("us-b"), EstimateStage::Updated),
        ],
    };
    let view = estimate_view(
        &snapshot,
        EstimateJobs {
            cycle: Some(JobActivity::Running),
            single: Some(JobActivity::Waiting(ManualWait::Busy)),
        },
        symbol_of,
    );
    assert_eq!(
        rows(&view),
        vec![
            ("005930", UiEstimateActivity::Running),
            ("AAPL", UiEstimateActivity::Queued),
            ("MSFT", UiEstimateActivity::WaitingBusy),
        ]
    );
    let stale = estimate_view(
        &snapshot,
        EstimateJobs {
            cycle: Some(JobActivity::Idle),
            single: Some(JobActivity::Waiting(ManualWait::Busy)),
        },
        symbol_of,
    );
    assert_eq!(
        rows(&stale),
        vec![
            ("005930", UiEstimateActivity::WaitingBusy),
            ("AAPL", UiEstimateActivity::WaitingBusy),
            ("MSFT", UiEstimateActivity::WaitingBusy),
        ]
    );
}

struct IdlePort;

impl InstrumentEstimatePort for IdlePort {
    fn estimate(
        &self,
        _instruments: &[InstrumentId],
        _now: Timestamp,
    ) -> impl Future<Output = Result<EstimateCycleTally, JobError>> + Send {
        std::future::ready(Ok(EstimateCycleTally::default()))
    }
}

struct Rig {
    scheduler: Scheduler<SteppedClock, DisabledAiJobQueue>,
    triggers: Arc<JobTriggers>,
    runs: EstimateRuns,
    directory: InstrumentDirectory,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SingleJob {
    Registered,
    Missing,
}

fn rig(job: SingleJob) -> Rig {
    let runs = EstimateRuns::new();
    let mut registry = JobRegistry::new();
    if job == SingleJob::Registered {
        registry
            .register(InstrumentEstimateJob::new(
                Arc::new(IdlePort),
                Arc::clone(runs.board()),
            ))
            .expect("등록");
    }
    let start = Timestamp::from_parts(
        UnixSeconds::new(1_800_000_000),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각");
    let scheduler = Scheduler::new(
        Arc::new(SteppedClock::new(start)),
        Arc::new(DisabledAiJobQueue),
        registry,
    )
    .expect("스케줄러");
    let directory = InstrumentDirectory::default();
    directory.replace(&[sample_master().expect("마스터")]);
    Rig {
        triggers: scheduler.triggers(),
        scheduler,
        runs,
        directory,
    }
}

impl Rig {
    fn parts(&self) -> EstimateRunParts<'_> {
        EstimateRunParts {
            runs: &self.runs,
            triggers: &self.triggers,
            directory: &self.directory,
        }
    }

    fn run(&self, symbol: &str) -> Result<UiManualRunOutcome, IpcErrorKind> {
        request_instrument_estimate(
            &self.parts(),
            RunInstrumentEstimateRequest {
                symbol: symbol.to_owned(),
            },
        )
        .map(|receipt| receipt.outcome)
        .map_err(|error| error.kind)
    }

    fn cancel(&self, symbol: &str) -> Result<UiManualCancelOutcome, IpcErrorKind> {
        cancel_instrument_estimate_request(
            &self.parts(),
            CancelInstrumentEstimateRequest {
                symbol: symbol.to_owned(),
            },
        )
        .map(|receipt| receipt.outcome)
        .map_err(|error| error.kind)
    }
}

#[test]
fn a_tracked_symbol_is_requested_once_waits_for_the_ai_limit_and_can_be_cancelled() {
    let rig = rig(SingleJob::Registered);
    let receipt = request_instrument_estimate(
        &rig.parts(),
        RunInstrumentEstimateRequest {
            symbol: String::from("005930"),
        },
    )
    .expect("요청");
    crate::ipc::tests::assert_response_snapshot("run_instrument_estimate", &receipt);
    assert_eq!(receipt.outcome, UiManualRunOutcome::Accepted);
    assert_eq!(rig.run("005930"), Ok(UiManualRunOutcome::AlreadyActive));
    assert_eq!(
        rows(&load_estimate_activity(&rig.parts())),
        vec![("005930", UiEstimateActivity::Queued)]
    );
    assert_eq!(rig.cancel("005930"), Ok(UiManualCancelOutcome::NotWaiting));
    let report = tauri::async_runtime::block_on(rig.scheduler.tick_once());
    assert_eq!(report.records.len(), 0);
    assert_eq!(
        rows(&load_estimate_activity(&rig.parts())),
        vec![("005930", UiEstimateActivity::WaitingLimit)]
    );
    let cancelled = cancel_instrument_estimate_request(
        &rig.parts(),
        CancelInstrumentEstimateRequest {
            symbol: String::from("005930"),
        },
    )
    .expect("취소");
    crate::ipc::tests::assert_response_snapshot("cancel_instrument_estimate", &cancelled);
    assert_eq!(cancelled.outcome, UiManualCancelOutcome::Cancelled);
    let view = load_estimate_activity(&rig.parts());
    assert_eq!(view.instruments, Vec::new());
    assert_eq!(view.manual_run, UiManualRun::Available);
}

#[test]
fn unknown_symbols_and_an_unregistered_job_are_refused() {
    let rig = rig(SingleJob::Registered);
    assert_eq!(rig.run("999999"), Err(IpcErrorKind::NoData));
    assert_eq!(rig.run(""), Err(IpcErrorKind::UserFixable));
    assert_eq!(rig.cancel("999999"), Err(IpcErrorKind::NoData));
    assert_eq!(rig.runs.board().snapshot().requested, Vec::new());
    let unregistered = self::rig(SingleJob::Missing);
    assert_eq!(unregistered.run("005930"), Err(IpcErrorKind::NoData));
    assert_eq!(unregistered.cancel("005930"), Err(IpcErrorKind::NoData));
    assert_eq!(
        load_estimate_activity(&unregistered.parts()).manual_run,
        UiManualRun::Unavailable
    );
}
