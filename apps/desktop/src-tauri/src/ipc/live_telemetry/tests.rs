use std::sync::Arc;

use application::{Clock, SourceState, SourceStatus};
use domain::{
    DataSource, Nanosecond, OffsetSeconds, SpanSeconds, TimeSpan, Timestamp, UnixSeconds,
};
use scheduler::{
    JobActivity, JobConfig, JobEnablement, JobError, JobKind, JobRunOutcome, JobStatusSnapshot,
    ManualWait, MissedPolicy, ScheduleRule, ScheduledJobId,
};
use tauri::test::{mock_builder, mock_context, noop_assets};

use super::{
    LiveTelemetryClock, PortfolioTimestamps, StreamLinkObservation, TelemetryInputs,
    UiMarketLinkState, UiMarketOpenState, UiTelemetryChannelId, UiTelemetryHealth,
    UiTelemetryTaskKind, UiTelemetryTransport, assemble_live_telemetry,
};
use crate::ipc::dashboard_research::{
    ActiveResearchWork, ResearchDetail, ResearchSection, ResearchStatus, UiComparisonData,
    UiQuantComparisonRow, UiQuantRole,
};
use crate::ipc::data_status::{DataStatusScope, GetDataStatusRequest, get_data_status};
use crate::ipc::self_check::UiCheckDetail;
use crate::ipc::state::SecretPresence;
use crate::toss_link::{
    TossConnectionState, TossKeys, TossLinkBackend, TossLinkResult, TossLinkState,
};

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn base_inputs(now: Timestamp) -> TelemetryInputs {
    TelemetryInputs {
        now,
        stream: None,
        toss_detail: None,
        toss_keys: Some(SecretPresence::Configured),
        cached_kr_open: None,
        cached_us_open: None,
        jobs: Vec::new(),
        job_activity: Vec::new(),
        source_statuses: Vec::new(),
        portfolio: PortfolioTimestamps::default(),
        active_research: Vec::new(),
        active_estimates: Vec::new(),
    }
}

fn job_snapshot(
    id: ScheduledJobId,
    enabled: JobEnablement,
    last_succeeded_at: Option<Timestamp>,
    next_due: Option<Timestamp>,
    last_outcome: Option<JobRunOutcome>,
) -> JobStatusSnapshot {
    JobStatusSnapshot {
        id,
        config: JobConfig {
            kind: JobKind::CodeOnly,
            schedule: ScheduleRule::Interval(
                TimeSpan::try_new(SpanSeconds::new(300), Nanosecond::new(0)).expect("간격"),
            ),
            missed_policy: MissedPolicy::Skip,
            enabled,
        },
        next_due,
        last_evaluated_at: last_succeeded_at,
        last_succeeded_at,
        last_outcome,
        recent_history: Vec::new(),
    }
}

struct FixedClock(Timestamp);

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        self.0
    }
}

#[test]
fn market_link_transitions_cover_connected_reconnecting_and_polling() {
    let kr_open_ts = at(1_795_568_400);
    let mut connected = base_inputs(kr_open_ts);
    connected.stream = Some(StreamLinkObservation::Connected);
    let view = assemble_live_telemetry(&connected).expect("연결");
    assert_eq!(view.server_now, "2026-11-25T10:00:00+09:00");
    assert_eq!(view.kr_market, UiMarketOpenState::Open);
    assert_eq!(view.us_market, UiMarketOpenState::Closed);
    assert_eq!(view.market_link, UiMarketLinkState::StreamConnected);
    assert_eq!(
        view.last_checked_at.as_deref(),
        Some("2026-11-25T10:00:00+09:00")
    );
    assert_eq!(view.channels.len(), 6);
    assert_eq!(view.channels[0].id, UiTelemetryChannelId::TossQuote);
    assert_eq!(view.channels[0].transport, UiTelemetryTransport::Socket);
    assert_eq!(view.channels[0].health, UiTelemetryHealth::Live);
    assert_eq!(view.channels[0].next_check_at, None);

    let mut reconnecting = base_inputs(kr_open_ts);
    reconnecting.stream = Some(StreamLinkObservation::Reconnecting);
    let reconnecting_view = assemble_live_telemetry(&reconnecting).expect("재연결");
    assert_eq!(
        reconnecting_view.market_link,
        UiMarketLinkState::StreamReconnecting
    );
    assert_eq!(
        reconnecting_view.channels[0].transport,
        UiTelemetryTransport::Socket
    );
    assert_eq!(
        reconnecting_view.channels[0].health,
        UiTelemetryHealth::Active
    );

    let mut polling = base_inputs(kr_open_ts);
    polling.stream = Some(StreamLinkObservation::FallbackRest);
    let polling_view = assemble_live_telemetry(&polling).expect("폴링");
    assert_eq!(polling_view.market_link, UiMarketLinkState::Polling);
    assert_eq!(
        polling_view.channels[0].transport,
        UiTelemetryTransport::Polling
    );
    assert_eq!(polling_view.channels[0].health, UiTelemetryHealth::Active);
}

#[test]
fn market_link_transitions_cover_closed_and_disconnected() {
    let kr_open_ts = at(1_795_568_400);
    let both_closed_ts = at(1_795_597_200);
    let mut closed = base_inputs(both_closed_ts);
    closed.stream = Some(StreamLinkObservation::Idle);
    let closed_view = assemble_live_telemetry(&closed).expect("장 마감");
    assert_eq!(closed_view.kr_market, UiMarketOpenState::Closed);
    assert_eq!(closed_view.us_market, UiMarketOpenState::Closed);
    assert_eq!(closed_view.market_link, UiMarketLinkState::MarketClosed);
    assert_eq!(closed_view.channels[0].health, UiTelemetryHealth::Closed);

    for detail in [
        UiCheckDetail::TossNeedsKeys,
        UiCheckDetail::TossKeyInvalid,
        UiCheckDetail::TossKeyPermission,
        UiCheckDetail::TossAccountMissing,
        UiCheckDetail::IpNotAllowed,
        UiCheckDetail::TossKeyShared,
    ] {
        let mut broken = base_inputs(kr_open_ts);
        broken.stream = Some(StreamLinkObservation::Connected);
        broken.toss_detail = Some(detail);
        let broken_view = assemble_live_telemetry(&broken).expect("오류");
        assert_eq!(broken_view.market_link, UiMarketLinkState::Disconnected);
        assert_eq!(broken_view.channels[0].health, UiTelemetryHealth::Error);
        assert_eq!(broken_view.channels[1].health, UiTelemetryHealth::Error);
    }

    let mut no_keys = base_inputs(kr_open_ts);
    no_keys.toss_keys = Some(SecretPresence::NotConfigured);
    let no_keys_view = assemble_live_telemetry(&no_keys).expect("키 없음");
    assert_eq!(no_keys_view.market_link, UiMarketLinkState::Disconnected);
}

#[test]
fn market_open_uses_us_dst_and_respects_cached_calendar_override() {
    let us_winter_open = at(1_795_620_000);
    let winter_view = assemble_live_telemetry(&base_inputs(us_winter_open)).expect("겨울 미국장");
    assert_eq!(winter_view.kr_market, UiMarketOpenState::Closed);
    assert_eq!(winter_view.us_market, UiMarketOpenState::Open);
    assert_eq!(winter_view.market_link, UiMarketLinkState::Polling);

    let weekend_ts = at(1_795_827_600);
    let weekend_view = assemble_live_telemetry(&base_inputs(weekend_ts)).expect("주말");
    assert_eq!(weekend_view.kr_market, UiMarketOpenState::Closed);
    assert_eq!(weekend_view.us_market, UiMarketOpenState::Closed);

    let mut overridden = base_inputs(at(1_795_568_400));
    overridden.cached_kr_open = Some(false);
    overridden.cached_us_open = Some(false);
    let overridden_view = assemble_live_telemetry(&overridden).expect("휴장");
    assert_eq!(overridden_view.kr_market, UiMarketOpenState::Closed);
    assert_eq!(overridden_view.market_link, UiMarketLinkState::MarketClosed);
}

fn rich_telemetry_inputs() -> TelemetryInputs {
    let mut inputs = base_inputs(at(1_795_568_400));
    inputs.portfolio = PortfolioTimestamps {
        portfolio_recorded: Some(at(1_795_568_100)),
        latest_holding_observed: Some(at(1_795_568_200)),
        exchange_rate_as_of: Some(at(1_795_567_800)),
    };
    inputs.source_statuses = vec![
        SourceStatus::try_new(
            DataSource::KindDisclosure,
            SourceState::Healthy,
            Some(at(1_795_568_000)),
            Some(at(1_795_568_000)),
        )
        .expect("공시 원천"),
        SourceStatus::try_new(
            DataSource::DartFundamentals,
            SourceState::Healthy,
            Some(at(1_795_567_500)),
            Some(at(1_795_567_500)),
        )
        .expect("재무 원천"),
    ];
    inputs.jobs = vec![
        job_snapshot(
            ScheduledJobId::PortfolioSync,
            JobEnablement::Enabled,
            Some(at(1_795_568_050)),
            Some(at(1_795_568_700)),
            None,
        ),
        job_snapshot(
            ScheduledJobId::NewsCollection,
            JobEnablement::Enabled,
            Some(at(1_795_567_900)),
            Some(at(1_795_569_000)),
            Some(JobRunOutcome::Failed(JobError::CalendarUnavailable)),
        ),
        job_snapshot(
            ScheduledJobId::EstimateCycle,
            JobEnablement::Enabled,
            Some(at(1_795_567_000)),
            Some(at(1_795_570_000)),
            None,
        ),
        job_snapshot(
            ScheduledJobId::DailyBackup,
            JobEnablement::Disabled,
            None,
            Some(at(1_795_599_000)),
            None,
        ),
    ];
    inputs
}

#[test]
fn six_channels_reflect_jobs_sources_and_portfolio_timestamps() {
    let mut inputs = rich_telemetry_inputs();
    inputs.job_activity = vec![
        (ScheduledJobId::PortfolioSync, JobActivity::Running),
        (ScheduledJobId::EstimateCycle, JobActivity::Queued),
    ];
    inputs.active_research = vec![ActiveResearchWork::Candidates];

    let view = assemble_live_telemetry(&inputs).expect("텔레메트리");
    assert_eq!(
        view.last_checked_at.as_deref(),
        Some("2026-11-25T09:56:40+09:00")
    );
    assert_eq!(view.channels[1].id, UiTelemetryChannelId::AccountSync);
    assert_eq!(view.channels[1].health, UiTelemetryHealth::Active);
    assert_eq!(
        view.channels[1].last_received_at.as_deref(),
        Some("2026-11-25T09:55:00+09:00")
    );
    assert_eq!(
        view.channels[1].next_check_at.as_deref(),
        Some("2026-11-25T10:05:00+09:00")
    );
    assert_eq!(view.channels[2].id, UiTelemetryChannelId::ExchangeRate);
    assert_eq!(view.channels[2].health, UiTelemetryHealth::Active);
    assert_eq!(
        view.channels[2].last_received_at.as_deref(),
        Some("2026-11-25T09:50:00+09:00")
    );
    assert_eq!(view.channels[3].id, UiTelemetryChannelId::DisclosuresNews);
    assert_eq!(view.channels[3].health, UiTelemetryHealth::Error);
    assert_eq!(
        view.channels[3].last_received_at.as_deref(),
        Some("2026-11-25T09:53:20+09:00")
    );
    assert_eq!(view.channels[4].id, UiTelemetryChannelId::FundamentalsMacro);
    assert_eq!(view.channels[4].transport, UiTelemetryTransport::OnDemand);
    assert_eq!(view.channels[4].health, UiTelemetryHealth::Active);
    assert_eq!(
        view.channels[4].last_received_at.as_deref(),
        Some("2026-11-25T09:45:00+09:00")
    );
    assert_eq!(view.channels[5].id, UiTelemetryChannelId::AiJobs);
    assert_eq!(view.channels[5].health, UiTelemetryHealth::Active);
    assert_eq!(
        view.channels[5].last_received_at.as_deref(),
        Some("2026-11-25T09:36:40+09:00")
    );
}

#[test]
fn active_tasks_reflect_jobs_research_backfill_and_estimates() {
    let mut inputs = rich_telemetry_inputs();
    inputs.job_activity = vec![
        (ScheduledJobId::PortfolioSync, JobActivity::Running),
        (
            ScheduledJobId::MorningBriefing,
            JobActivity::Waiting(ManualWait::Busy),
        ),
        (ScheduledJobId::EstimateCycle, JobActivity::Queued),
    ];
    inputs.active_research = vec![ActiveResearchWork::Candidates, ActiveResearchWork::Backfill];
    inputs.active_estimates = vec![String::from("005930")];

    let view = assemble_live_telemetry(&inputs).expect("텔레메트리");
    let kinds: Vec<UiTelemetryTaskKind> = view.active_tasks.iter().map(|task| task.kind).collect();
    assert_eq!(
        kinds,
        vec![
            UiTelemetryTaskKind::HoldingsSync,
            UiTelemetryTaskKind::Estimate,
            UiTelemetryTaskKind::Research,
            UiTelemetryTaskKind::Backfill,
            UiTelemetryTaskKind::Estimate,
        ]
    );
    let details: Vec<Option<&str>> = view
        .active_tasks
        .iter()
        .map(|task| task.detail.as_deref())
        .collect();
    assert_eq!(
        details,
        vec![
            None,
            Some("전체 종목"),
            Some("새 종목 후보"),
            None,
            Some("005930"),
        ]
    );
}

struct CachedTossLink(Option<TossConnectionState>);

impl TossLinkBackend for CachedTossLink {
    fn check(&self) -> crate::ipc::state::BoxFuture<'_, TossLinkResult> {
        Box::pin(std::future::ready(Ok(TossConnectionState::NeedsKeys)))
    }

    fn submit(&self, _keys: TossKeys) -> crate::ipc::state::BoxFuture<'_, TossLinkResult> {
        Box::pin(std::future::ready(Ok(TossConnectionState::NeedsKeys)))
    }

    fn cached_state(&self) -> Option<TossConnectionState> {
        self.0
    }
}

#[test]
fn telemetry_reads_cached_toss_link_state_without_touching_settings() {
    let app = mock_builder()
        .build(mock_context(noop_assets()))
        .expect("mock app");
    let _clock = tauri::Manager::manage(
        &app,
        LiveTelemetryClock::new(Arc::new(FixedClock(at(1_795_568_400)))),
    );
    let _link = tauri::Manager::manage(
        &app,
        TossLinkState::new(Arc::new(CachedTossLink(Some(
            TossConnectionState::NeedsKeys,
        )))),
    );
    let view = tauri::async_runtime::block_on(get_data_status(
        app.handle().clone(),
        GetDataStatusRequest {
            scope: DataStatusScope::Telemetry,
        },
    ))
    .expect("텔레메트리 응답");
    let telemetry = view.telemetry.expect("텔레메트리");
    assert_eq!(telemetry.market_link, UiMarketLinkState::Disconnected);
}

#[test]
fn get_data_status_telemetry_scope_returns_live_telemetry_and_requires_clock() {
    let bare = mock_builder()
        .build(mock_context(noop_assets()))
        .expect("mock app");
    let err = tauri::async_runtime::block_on(get_data_status(
        bare.handle().clone(),
        GetDataStatusRequest {
            scope: DataStatusScope::Telemetry,
        },
    ))
    .expect_err("시계 없음");
    assert_eq!(err.kind, crate::ipc::error::IpcErrorKind::NoData);

    let app = mock_builder()
        .build(mock_context(noop_assets()))
        .expect("mock app");
    let _clock = tauri::Manager::manage(
        &app,
        LiveTelemetryClock::new(Arc::new(FixedClock(at(1_795_568_400)))),
    );
    let view = tauri::async_runtime::block_on(get_data_status(
        app.handle().clone(),
        GetDataStatusRequest {
            scope: DataStatusScope::Telemetry,
        },
    ))
    .expect("텔레메트리 응답");
    assert_eq!(view.jobs, Vec::new());
    assert_eq!(
        view.checked_at.as_deref(),
        Some("2026-11-25T10:00:00+09:00")
    );
    let telemetry = view.telemetry.expect("텔레메트리");
    assert_eq!(telemetry.server_now, "2026-11-25T10:00:00+09:00");
    assert_eq!(telemetry.channels.len(), 6);
}

#[test]
fn research_section_wire_serialization_emits_progress_only_when_deferred_rows_exist() {
    let section = ResearchSection {
        status: ResearchStatus::Ready,
        reason: None,
        as_of: Some(String::from("2026-11-25T10:00:00+09:00")),
        entries: Vec::new(),
        sources: Vec::new(),
        notices: Vec::new(),
        comparison_rows: vec![
            UiQuantComparisonRow {
                symbol: String::from("005930"),
                display_name: String::from("삼성전자"),
                role: UiQuantRole::Held,
                detail: ResearchDetail::Available,
                data: UiComparisonData::Scored,
                scores: None,
            },
            UiQuantComparisonRow {
                symbol: String::from("000660"),
                display_name: String::from("SK하이닉스"),
                role: UiQuantRole::Candidate,
                detail: ResearchDetail::Available,
                data: UiComparisonData::Deferred,
                scores: None,
            },
        ],
        layer_cards: Vec::new(),
    };
    let encoded = serde_json::to_value(&section).expect("직렬화");
    assert_eq!(
        encoded.get("progress"),
        Some(&serde_json::json!({"completed": "1", "total": "2"}))
    );

    let done_section = ResearchSection {
        comparison_rows: vec![UiQuantComparisonRow {
            symbol: String::from("005930"),
            display_name: String::from("삼성전자"),
            role: UiQuantRole::Held,
            detail: ResearchDetail::Available,
            data: UiComparisonData::Scored,
            scores: None,
        }],
        ..section
    };
    let done_encoded = serde_json::to_value(&done_section).expect("직렬화");
    assert_eq!(done_encoded.get("progress"), None);
}
