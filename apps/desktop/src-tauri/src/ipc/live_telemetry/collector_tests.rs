use super::{
    LiveTelemetryClock, PortfolioTimestamps, TelemetryInputs, UiTelemetryChannelId,
    UiTelemetryHealth, UiTelemetryTask, UiTelemetryTaskKind, assemble_live_telemetry,
    load_live_telemetry,
};
use crate::platform::collector::{
    CollectionPlanner, CollectorActivityState, CollectorTelemetryBoard, FeedCollectorWorker,
    FeedRoundFuture, FeedRunner, OffHoursPlanner, PlanFuture, ReusedPlan, ScheduledFeed,
    SwitchFuture,
};
use application::{
    CollectedCount, CollectionTarget, FeedCursor, FeedRound, FeedRoundOutcome, InformationError,
    ResetTime, SourceAttemptOutcome, SourceStatus,
};
use domain::{DataSource, Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::task::{Context, Waker};
use std::time::Duration;
use tauri::test::{mock_builder, mock_context, noop_assets};
use testkit_ports::SteppedClock;
use tokio::sync::Notify;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn news_channel(view: &super::UiLiveTelemetry) -> &super::UiTelemetryChannel {
    view.channels
        .iter()
        .find(|row| row.id == UiTelemetryChannelId::DisclosuresNews)
        .expect("공시·뉴스")
}

struct PausedFeed(Arc<Notify>);

impl FeedRunner for PausedFeed {
    fn collect(&self, cursor: FeedCursor) -> FeedRoundFuture<'_> {
        Box::pin(async move {
            self.0.notified().await;
            Ok(FeedRound {
                source: DataSource::Yonhap,
                cursor,
                outcome: FeedRoundOutcome::NoData,
                news: CollectedCount::default(),
                disclosures: CollectedCount::default(),
            })
        })
    }
}

#[test]
fn managed_collector_reports_running_then_its_next_attempt_without_a_news_job() {
    let now = at(1_795_568_400);
    let clock = Arc::new(SteppedClock::new(now));
    let board = CollectorTelemetryBoard::default();
    let app = mock_builder()
        .manage(board.clone())
        .manage(LiveTelemetryClock::new(Arc::<SteppedClock>::clone(&clock)))
        .build(mock_context(noop_assets()))
        .expect("앱");
    let release = Arc::new(Notify::new());
    let worker = FeedCollectorWorker::new(
        vec![ScheduledFeed::new(
            CollectionTarget::PressRss,
            Arc::new(PausedFeed(Arc::clone(&release))),
        )],
        Arc::new(OffHoursPlanner),
        clock,
        Duration::from_secs(30),
    )
    .with_telemetry(board.clone());
    tauri::async_runtime::block_on(async {
        let mut round = Box::pin(worker.collect_due());
        assert!(
            round
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        assert_eq!(
            board.snapshot().activity(),
            CollectorActivityState::Running { started_at: now }
        );
        let running = load_live_telemetry(app.handle()).await.expect("수집 중");

        assert_eq!(news_channel(&running).health, UiTelemetryHealth::Active);
        assert_eq!(
            running.active_tasks,
            vec![UiTelemetryTask {
                kind: UiTelemetryTaskKind::OtherJob,
                detail: Some("공시·뉴스 수집".to_owned())
            }]
        );
        release.notify_one();
        assert_eq!(round.await.attempted, 1);
        assert_eq!(board.snapshot().activity(), CollectorActivityState::Idle);
        assert_eq!(board.snapshot().next_check_at(), Some(at(1_795_570_200)));
        let idle = load_live_telemetry(app.handle()).await.expect("수집 완료");

        assert_eq!(news_channel(&idle).health, UiTelemetryHealth::Idle);
        assert_eq!(
            news_channel(&idle).next_check_at.as_deref(),
            Some("2026-11-25T10:30:00+09:00")
        );
        assert_eq!(idle.active_tasks, Vec::<UiTelemetryTask>::new());
    });
}

#[test]
fn dropping_an_in_progress_collection_restores_idle() {
    let now = at(1_000_000);
    let board = CollectorTelemetryBoard::default();
    let worker = FeedCollectorWorker::new(
        vec![ScheduledFeed::new(
            CollectionTarget::PressRss,
            Arc::new(PausedFeed(Arc::new(Notify::new()))),
        )],
        Arc::new(OffHoursPlanner),
        Arc::new(SteppedClock::new(now)),
        Duration::from_secs(30),
    )
    .with_telemetry(board.clone());
    let during_collection = {
        let mut round = Box::pin(worker.collect_due());
        assert!(
            round
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        board.snapshot().activity()
    };
    assert_eq!(
        during_collection,
        CollectorActivityState::Running { started_at: now }
    );
    assert_eq!(board.snapshot().activity(), CollectorActivityState::Idle);
}

#[test]
fn only_failures_across_all_observed_news_sources_mark_the_channel_as_failed() {
    let now = at(1_000_000);
    let failure =
        SourceAttemptOutcome::Failed(InformationError::Unavailable(ResetTime::NotProvided));
    let mut inputs = TelemetryInputs {
        now,
        stream: None,
        toss_detail: None,
        toss_keys: None,
        cached_kr_open: None,
        cached_us_open: None,
        jobs: Vec::new(),
        job_activity: Vec::new(),
        source_statuses: vec![
            SourceStatus::initial(DataSource::Hankyung),
            SourceStatus::initial(DataSource::Fred)
                .apply_attempt(now, SourceAttemptOutcome::Succeeded),
        ],
        portfolio: PortfolioTimestamps::default(),
        active_research: Vec::new(),
        active_estimates: Vec::new(),
    };
    let health = |telemetry: &TelemetryInputs| {
        news_channel(&assemble_live_telemetry(telemetry).expect("조회")).health
    };
    assert_eq!(health(&inputs), UiTelemetryHealth::Idle);
    for source in [DataSource::Yonhap, DataSource::KindDisclosure] {
        inputs
            .source_statuses
            .push(SourceStatus::initial(source).apply_attempt(now, failure));
    }
    assert_eq!(health(&inputs), UiTelemetryHealth::Error);
    inputs.source_statuses.push(
        SourceStatus::initial(DataSource::Edaily)
            .apply_attempt(now, SourceAttemptOutcome::Succeeded),
    );
    assert_eq!(health(&inputs), UiTelemetryHealth::Idle);
}

struct DisabledPress;

impl CollectionPlanner for DisabledPress {
    fn plan(&self) -> PlanFuture<'_> {
        OffHoursPlanner.plan()
    }

    fn disabled(&self) -> SwitchFuture<'_> {
        Box::pin(std::future::ready(BTreeSet::from([DataSource::Yonhap])))
    }
}

#[test]
fn disabled_press_does_not_shorten_the_next_google_news_check() {
    let now = at(1_000_000);
    let board = CollectorTelemetryBoard::default();
    let release = Arc::new(Notify::new());
    release.notify_one();
    let clock = Arc::new(SteppedClock::new(now));
    let planner = ReusedPlan::new(Arc::new(DisabledPress), Arc::<SteppedClock>::clone(&clock));
    let feeds = [
        (CollectionTarget::GoogleNews, DataSource::GoogleNews),
        (CollectionTarget::PressRss, DataSource::Yonhap),
    ]
    .map(|(target, source)| {
        ScheduledFeed::new(target, Arc::new(PausedFeed(Arc::clone(&release)))).with_source(source)
    });
    let worker = FeedCollectorWorker::new(
        Vec::from(feeds),
        Arc::new(planner),
        clock,
        Duration::from_secs(30),
    )
    .with_telemetry(board.clone());
    let mut round = Box::pin(worker.collect_due());
    assert_eq!(
        round.as_mut().poll(&mut Context::from_waker(Waker::noop())),
        std::task::Poll::Ready(crate::platform::collector::CollectorRoundReport {
            attempted: 1,
            failed: 0
        })
    );
    assert_eq!(board.snapshot().next_check_at(), Some(at(1_003_600)));
}

#[test]
fn overdue_at_round_end_retries_one_tick_after_completion() {
    let clock = Arc::new(SteppedClock::new(at(1_000_000)));
    let board = CollectorTelemetryBoard::default();
    let release = Arc::new(Notify::new());
    let worker = FeedCollectorWorker::new(
        vec![ScheduledFeed::new(
            CollectionTarget::PressRss,
            Arc::new(PausedFeed(Arc::clone(&release))),
        )],
        Arc::new(OffHoursPlanner),
        Arc::<SteppedClock>::clone(&clock),
        Duration::from_secs(30),
    )
    .with_telemetry(board.clone());
    let mut round = Box::pin(worker.collect_due());
    assert!(
        round
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
    clock
        .advance_by(
            domain::TimeSpan::try_new(domain::SpanSeconds::new(1_800), Nanosecond::new(0))
                .expect("30분"),
        )
        .expect("시각 이동");
    release.notify_one();
    assert_eq!(tauri::async_runtime::block_on(round).attempted, 1);
    assert_eq!(board.snapshot().next_check_at(), Some(at(1_001_830)));
}
