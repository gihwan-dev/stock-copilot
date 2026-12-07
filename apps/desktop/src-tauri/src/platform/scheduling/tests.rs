use super::job_records;
use crate::estimate_flow::{EstimateFlow, EstimateFlowSlot, EstimateRuns};
use crate::ipc::state::BoxFuture;
use application::{
    EstimateProgress as _, EstimateStep, IntradayReviewSubject, SingleEstimateOutcome,
};
use domain::{InstrumentId, Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
use scheduler::{
    EstimateCycleTally, EstimateRearm, InstrumentEstimateJob, InstrumentEstimatePort, JobActivity,
    JobError, JobRegistry, ManualRunRequest, ScheduledJobId, Scheduler, SchedulerOptions,
};
use std::future::{Future, ready};
use std::sync::Arc;
use tauri::Manager;
use tauri::test::{mock_builder, mock_context, noop_assets};
use testkit_ports::SteppedClock;

struct BoardFlow(EstimateRuns);

impl EstimateFlow for BoardFlow {
    fn runs(&self) -> Option<EstimateRuns> {
        Some(self.0.clone())
    }

    fn cycle(&self) -> BoxFuture<'_, Result<EstimateCycleTally, JobError>> {
        Box::pin(ready(Ok(EstimateCycleTally::default())))
    }

    fn intraday<'a>(
        &'a self,
        _subject: &'a IntradayReviewSubject,
    ) -> BoxFuture<'a, Result<SingleEstimateOutcome, JobError>> {
        Box::pin(ready(Ok(SingleEstimateOutcome::NoTask)))
    }
}

struct PausingPort(EstimateRuns);

impl InstrumentEstimatePort for PausingPort {
    fn estimate(
        &self,
        instruments: &[InstrumentId],
        _now: Timestamp,
    ) -> impl Future<Output = Result<EstimateCycleTally, JobError>> + Send {
        let held: Vec<&InstrumentId> = instruments.iter().collect();
        self.0.board().mark_each(&held, EstimateStep::Released);
        ready(Ok(EstimateCycleTally::default()))
    }
}

struct AdmittingQueue;

impl scheduler::AiJobQueue for AdmittingQueue {
    fn request_background_slot(
        &self,
        _job: ScheduledJobId,
        _now: Timestamp,
    ) -> impl Future<Output = Result<scheduler::AiQueueAdmission, scheduler::AiQueueError>> + Send
    {
        ready(Ok(scheduler::AiQueueAdmission::Admitted))
    }

    fn release_background_slot(
        &self,
        _job: ScheduledJobId,
        _now: Timestamp,
    ) -> impl Future<Output = Result<(), scheduler::AiQueueError>> + Send {
        ready(Ok(()))
    }
}

fn start() -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(1_800_000_000),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

#[test]
fn without_a_database_a_paused_single_estimate_is_still_requested_again() {
    let runs = EstimateRuns::new();
    let app = mock_builder()
        .manage(EstimateFlowSlot(Arc::new(BoardFlow(runs.clone()))))
        .build(mock_context(noop_assets()))
        .expect("앱");
    let records = job_records(&app, None);
    let rearm = app
        .try_state::<Arc<EstimateRearm>>()
        .map(|state| Arc::clone(state.inner()))
        .expect("다시 요청 장치");
    let mut registry = JobRegistry::new();
    registry
        .register(InstrumentEstimateJob::new(
            Arc::new(PausingPort(runs.clone())),
            Arc::clone(runs.board()),
        ))
        .expect("등록");
    let scheduler = Scheduler::with_options(
        Arc::new(SteppedClock::new(start())),
        Arc::new(AdmittingQueue),
        registry,
        SchedulerOptions {
            records,
            ..SchedulerOptions::default()
        },
    )
    .expect("스케줄러");
    let triggers = scheduler.triggers();
    rearm.bind(Arc::clone(&triggers));
    let instrument = InstrumentId::try_new("sample-a").expect("종목");
    assert_eq!(
        runs.board().request(&triggers, instrument.clone()),
        ManualRunRequest::Accepted
    );
    let report = tauri::async_runtime::block_on(scheduler.tick_once());
    assert_eq!(report.records.len(), 1);
    assert_eq!(runs.board().snapshot().requested, vec![instrument]);
    assert_eq!(
        triggers.activity_of(ScheduledJobId::InstrumentEstimate),
        Some(JobActivity::Queued)
    );
}

#[test]
fn without_an_estimate_flow_no_rearm_is_installed() {
    let app = mock_builder()
        .build(mock_context(noop_assets()))
        .expect("앱");
    let _records = job_records(&app, None);
    assert!(app.try_state::<Arc<EstimateRearm>>().is_none());
}

fn kst_unix(unix_seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(unix_seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

#[test]
fn app_market_calendar_uses_real_exchange_calendar_when_ports_are_managed() {
    let saturday = kst_unix(1_772_859_600);
    let monday_open = kst_unix(1_773_018_000);
    let mut ports = crate::tests::support::ports();
    ports.clock = Arc::new(SteppedClock::new(saturday));
    let clock = Arc::clone(&ports.clock);
    let app = mock_builder()
        .manage(ports)
        .build(mock_context(noop_assets()))
        .expect("앱");
    let calendars = super::app_market_calendar::<
        tauri::test::MockRuntime,
        crate::tests::support::TestPorts,
    >(app.handle());
    assert_eq!(
        scheduler::trading_status_now(calendars.as_ref(), saturday),
        domain::MarketTradingStatus::Closed
    );
    clock.advance_to(monday_open).expect("월요일 장중");
    assert_eq!(
        scheduler::trading_status_now(calendars.as_ref(), monday_open),
        domain::MarketTradingStatus::Open
    );

    let bare = mock_builder()
        .build(mock_context(noop_assets()))
        .expect("포트 없음");
    let fallback = super::app_market_calendar::<
        tauri::test::MockRuntime,
        crate::tests::support::TestPorts,
    >(bare.handle());
    assert_eq!(
        scheduler::trading_status_now(fallback.as_ref(), saturday),
        domain::MarketTradingStatus::Unknown
    );
}
