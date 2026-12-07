use application::{SourceState, SourceStatus};
use domain::DataSource;

use super::{
    AiLimit, ClaudeInstall, GetSelfCheckRequest, UiAiRuntime, UiSelfCheckProblem, self_check_view,
    status_view,
};
use crate::toss_link::TossConnectionState;

fn at(seconds: i64) -> domain::Timestamp {
    domain::Timestamp::from_parts(
        domain::UnixSeconds::new(seconds),
        domain::Nanosecond::new(0),
        domain::OffsetSeconds::new(0),
    )
    .expect("시각")
}

#[test]
fn toss_problems_come_before_claude_and_only_one_shows() {
    assert_eq!(
        self_check_view(
            Some(TossConnectionState::IpNotAllowed),
            ClaudeInstall::Missing
        )
        .problem,
        UiSelfCheckProblem::IpNotAllowed
    );
    assert_eq!(
        self_check_view(
            Some(TossConnectionState::KeyInUse),
            ClaudeInstall::Installed
        )
        .problem,
        UiSelfCheckProblem::TossKeyShared
    );
    assert_eq!(
        self_check_view(
            Some(TossConnectionState::Forbidden),
            ClaudeInstall::Installed
        )
        .problem,
        UiSelfCheckProblem::TossKeyPermission
    );
    let missing = self_check_view(Some(TossConnectionState::Connected), ClaudeInstall::Missing);
    assert_eq!(missing.problem, UiSelfCheckProblem::ClaudeMissing);
    super::super::tests::assert_response_snapshot("get_self_check", &missing);
}

#[test]
fn healthy_or_unknown_state_shows_nothing() {
    for state in [
        None,
        Some(TossConnectionState::Connected),
        Some(TossConnectionState::NeedsKeys),
    ] {
        assert_eq!(
            self_check_view(state, ClaudeInstall::Installed).problem,
            UiSelfCheckProblem::None
        );
    }
}

#[test]
fn status_lists_sources_with_kst_success_time_and_ai_wait() {
    let success = at(1_795_566_600);
    let statuses = vec![
        SourceStatus::try_new(
            DataSource::Yonhap,
            SourceState::Healthy,
            Some(success),
            Some(success),
        )
        .expect("상태"),
        SourceStatus::initial(DataSource::KindDisclosure),
    ];
    let view = status_view(
        ClaudeInstall::Installed,
        AiLimit::Waiting(at(1_795_586_400)),
        &statuses,
    );
    assert_eq!(view.ai_runtime, UiAiRuntime::Ready);
    assert_eq!(
        view.ai_resumes_at.as_deref(),
        Some("2026-11-25T15:00:00+09:00")
    );
    let listed = view.sources.len();
    assert_eq!(listed, 2);
    super::super::tests::assert_response_snapshot("get_status", &view);
}

#[test]
fn request_refuses_unknown_fields() {
    let _ok: GetSelfCheckRequest = serde_json::from_str(r#"{"scope":"current"}"#).expect("요청");
    let _extra = serde_json::from_str::<GetSelfCheckRequest>(r#"{"scope":"current","x":1}"#)
        .expect_err("모르는 필드 거부");
}

#[test]
fn only_a_blocked_web_model_check_reaches_the_status_view() {
    use crate::ai_runtime::WebModelCheck;
    assert_eq!(
        super::web_model_view(WebModelCheck::Blocked),
        Some(super::UiWebModel::Blocked)
    );
    for retrying in [
        crate::ai_runtime::RetryWhen::Later,
        crate::ai_runtime::RetryWhen::NextRequest,
    ] {
        assert_eq!(
            super::web_model_view(WebModelCheck::Retrying(retrying)),
            Some(super::UiWebModel::Retrying)
        );
    }
    for quiet in [
        WebModelCheck::Unchecked,
        WebModelCheck::Checking,
        WebModelCheck::Verified,
    ] {
        assert_eq!(super::web_model_view(quiet), None, "{quiet:?}");
    }
    let quiet = status_view(ClaudeInstall::Installed, AiLimit::Available, &[]);
    assert!(
        !serde_json::to_string(&quiet)
            .expect("직렬화")
            .contains("web_model")
    );
    let blocked = super::UiStatusView {
        web_model: super::web_model_view(WebModelCheck::Blocked),
        ..quiet
    };
    assert!(
        serde_json::to_string(&blocked)
            .expect("직렬화")
            .contains(r#""web_model":"blocked""#)
    );
    let retrying = super::UiStatusView {
        web_model: Some(super::UiWebModel::Retrying),
        ..blocked
    };
    assert!(
        serde_json::to_string(&retrying)
            .expect("직렬화")
            .contains(r#""web_model":"retrying""#)
    );
}

fn board_problem(board: &super::SelfCheckBoard) -> UiSelfCheckProblem {
    super::self_check_view_with(
        Some(TossConnectionState::Connected),
        ClaudeInstall::Installed,
        board.observed(),
        application::AiUsage::Unknown,
    )
    .problem
}

#[test]
fn board_tracks_isolation_login_environment_and_order_prerequisite_transitions() {
    let clock = std::sync::Arc::new(testkit_ports::SteppedClock::new(at(1_795_566_600)));
    let events = std::sync::Arc::new(application::EventBusBuilder::default().build());
    let board = super::SelfCheckBoard::new(
        std::sync::Arc::<testkit_ports::SteppedClock>::clone(&clock),
        std::sync::Arc::clone(&events),
    );
    board.observe_isolation(
        application::AiProviderKind::Claude,
        application::IsolationCheck::Rejected(application::IsolationFailure::LoginRequired),
    );
    assert_eq!(board_problem(&board), UiSelfCheckProblem::ClaudeSignedOut);
    assert_eq!(
        super::runtime_status_view(ClaudeInstall::Installed, board.observed()),
        (
            UiAiRuntime::Missing,
            Some(super::UiAiRuntimeProblem::ClaudeSignedOut)
        )
    );

    clock.advance_to(at(1_795_566_660)).expect("advance");
    board.observe_isolation(
        application::AiProviderKind::Claude,
        application::IsolationCheck::Passed,
    );
    assert_eq!(board_problem(&board), UiSelfCheckProblem::None);

    clock.advance_to(at(1_795_566_720)).expect("advance");
    board.observe_isolation(
        application::AiProviderKind::Claude,
        application::IsolationCheck::Rejected(application::IsolationFailure::McpServers),
    );
    assert_eq!(board_problem(&board), UiSelfCheckProblem::None);
    assert_eq!(
        super::runtime_status_view(ClaudeInstall::Installed, board.observed()),
        (
            UiAiRuntime::Missing,
            Some(super::UiAiRuntimeProblem::McpServers)
        )
    );

    clock.advance_to(at(1_795_566_780)).expect("advance");
    board.observe_order_prerequisite(application::OrderPrerequisiteProblem::RiskNotice);
    assert_eq!(board_problem(&board), UiSelfCheckProblem::OrderRiskNotice);

    clock.advance_to(at(1_795_566_840)).expect("advance");
    board.clear_order_prerequisite();
    assert_eq!(board_problem(&board), UiSelfCheckProblem::None);

    board.record_claude_install(ClaudeInstall::Installed);
    board.record_claude_install(ClaudeInstall::Installed);
    let records = board.records();
    assert_eq!(records.len(), 7);
    assert_eq!(records[0].check, super::UiCheckKind::ClaudeInstall);
    assert_eq!(records[0].detail, super::UiCheckDetail::Healthy);
    assert_eq!(records[1].check, super::UiCheckKind::OrderPrerequisite);
    assert_eq!(records[1].detail, super::UiCheckDetail::Healthy);
    assert_eq!(records[2].check, super::UiCheckKind::OrderPrerequisite);
    assert_eq!(records[2].detail, super::UiCheckDetail::OrderRiskNotice);
}

#[test]
fn aggregate_ai_usage_sums_tokens_and_seconds_per_task_deterministically() {
    let make = |id: &str,
                purpose: application::RunPurpose,
                start: i64,
                end: i64,
                input: u64,
                output: u64| {
        let run = application::AiJobRun::new(
            domain::AiJobId::try_new(id).expect("job id"),
            application::RunKind::Analysis,
            purpose,
        );
        let timing = application::AiJobTiming::try_new(at(start), at(end)).expect("timing");
        let tokens = application::TokenUsage::new(
            application::TokenCount::new(input),
            application::TokenCount::new(output),
            application::TokenCount::new(10),
            application::TokenCount::new(5),
        );
        application::AiJobFinishRecord::new(
            run,
            application::AiJobOutcome::Completed,
            timing,
            tokens,
        )
    };
    let rows = super::aggregate_ai_usage(&[
        make("job-1", application::RunPurpose::Chat, 100, 112, 100, 50),
        make("job-2", application::RunPurpose::Chat, 200, 208, 200, 35),
        make(
            "job-3",
            application::RunPurpose::MorningBriefing,
            300,
            330,
            500,
            100,
        ),
    ]);
    assert_eq!(
        rows,
        vec![
            super::UiAiUsageRow {
                task: super::UiAiTaskKind::MorningBriefing,
                tokens: String::from("615"),
                seconds: String::from("30"),
            },
            super::UiAiUsageRow {
                task: super::UiAiTaskKind::Chat,
                tokens: String::from("415"),
                seconds: String::from("20"),
            },
        ]
    );
}

struct ReadyAiProbe;
impl super::AiStatusProbe for ReadyAiProbe {
    fn install(&self) -> ClaudeInstall {
        ClaudeInstall::Installed
    }
    fn limit(&self) -> super::super::state::BoxFuture<'_, AiLimit> {
        Box::pin(std::future::ready(AiLimit::Available))
    }
}

struct EmptySourcesList;
impl super::SourceStatusList for EmptySourcesList {
    fn list(
        &self,
    ) -> super::super::state::BoxFuture<'_, Result<Vec<SourceStatus>, application::SystemPortError>>
    {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }
}

struct MutableOrdersSwitch(std::sync::RwLock<domain::OrderPermission>);
impl super::OrdersEnabledProbe for MutableOrdersSwitch {
    fn orders_permission(
        &self,
    ) -> super::super::state::BoxFuture<'_, Option<domain::OrderPermission>> {
        let current = *self.0.read().expect("lock");
        Box::pin(std::future::ready(Some(current)))
    }
}

fn sample_job_store(now: domain::Timestamp) -> std::sync::Arc<testkit_ports::MemoryAiJobRecords> {
    let store = std::sync::Arc::new(testkit_ports::MemoryAiJobRecords::default());
    let start = now
        .checked_sub(
            domain::TimeSpan::try_new(domain::SpanSeconds::new(100), domain::Nanosecond::new(0))
                .expect("span"),
        )
        .expect("start");
    let end = start
        .checked_add(
            domain::TimeSpan::try_new(domain::SpanSeconds::new(45), domain::Nanosecond::new(0))
                .expect("span"),
        )
        .expect("end");
    let record = application::AiJobFinishRecord::new(
        application::AiJobRun::new(
            domain::AiJobId::try_new("job-status-1").expect("id"),
            application::RunKind::Analysis,
            application::RunPurpose::Estimate,
        ),
        application::AiJobOutcome::Completed,
        application::AiJobTiming::try_new(start, end).expect("timing"),
        application::TokenUsage::new(
            application::TokenCount::new(800),
            application::TokenCount::new(200),
            application::TokenCount::new(0),
            application::TokenCount::new(0),
        ),
    );
    tauri::async_runtime::block_on(application::AiJobRecordStore::store_finished(
        store.as_ref(),
        &record,
    ))
    .expect("store");
    store
}

#[test]
fn status_and_self_check_commands_populate_records_ai_usage_and_clear_on_switch_off() {
    let now = at(1_795_566_600);
    let clock = std::sync::Arc::new(testkit_ports::SteppedClock::new(now));
    let events = std::sync::Arc::new(application::EventBusBuilder::default().build());
    let board = super::SelfCheckBoard::new(
        std::sync::Arc::<testkit_ports::SteppedClock>::clone(&clock),
        std::sync::Arc::clone(&events),
    );
    board.observe_order_prerequisite(application::OrderPrerequisiteProblem::DollarBuyingPower);

    let store = sample_job_store(now);
    let switch = std::sync::Arc::new(MutableOrdersSwitch(std::sync::RwLock::new(
        domain::OrderPermission::Enabled,
    )));
    let state = super::SelfCheckIpcState::with_statuses(
        std::sync::Arc::new(ReadyAiProbe),
        std::sync::Arc::new(EmptySourcesList),
    )
    .with_board(board)
    .with_usage_store(
        store,
        std::sync::Arc::<testkit_ports::SteppedClock>::clone(&clock),
    )
    .with_orders_probe(std::sync::Arc::<MutableOrdersSwitch>::clone(&switch));

    let app = tauri::test::mock_app();
    tauri::Manager::manage(&app, state);
    let handle = app.handle().clone();

    let first_check = tauri::async_runtime::block_on(super::get_self_check(
        handle.clone(),
        GetSelfCheckRequest {
            scope: super::SelfCheckScope::Current,
        },
    ))
    .expect("self check");
    assert_eq!(first_check.problem, UiSelfCheckProblem::OrderDollarShortage);

    let status = tauri::async_runtime::block_on(super::get_status(
        handle.clone(),
        super::GetStatusRequest {
            scope: super::SelfCheckScope::Current,
        },
    ))
    .expect("status");
    assert_eq!(status.ai_runtime, UiAiRuntime::Ready);
    assert_eq!(status.ai_usage.len(), 1);
    assert_eq!(status.ai_usage[0].task, super::UiAiTaskKind::Estimate);
    assert_eq!(status.ai_usage[0].tokens, "1000");
    assert_eq!(status.ai_usage[0].seconds, "45");
    assert_ne!(status.records.len(), 0);

    *switch.0.write().expect("lock") = domain::OrderPermission::Disabled;
    let cleared = tauri::async_runtime::block_on(super::get_self_check(
        handle,
        GetSelfCheckRequest {
            scope: super::SelfCheckScope::Current,
        },
    ))
    .expect("cleared check");
    assert_eq!(cleared.problem, UiSelfCheckProblem::None);
}

#[test]
fn multi_provider_isolation_keeps_claude_login_and_runtime_availability_separate() {
    let clock = std::sync::Arc::new(testkit_ports::SteppedClock::new(at(1_795_566_600)));
    let events = std::sync::Arc::new(application::EventBusBuilder::default().build());
    let board = super::SelfCheckBoard::new(
        std::sync::Arc::<testkit_ports::SteppedClock>::clone(&clock),
        std::sync::Arc::clone(&events),
    );
    let claude_and_codex = super::ActiveProviders {
        claude: super::ProviderPresence::Active,
        codex: super::ProviderPresence::Active,
        antigravity: super::ProviderPresence::Idle,
    };
    let codex_only = super::ActiveProviders {
        claude: super::ProviderPresence::Idle,
        codex: super::ProviderPresence::Active,
        antigravity: super::ProviderPresence::Idle,
    };

    board.observe_isolation(
        application::AiProviderKind::Codex,
        application::IsolationCheck::Rejected(application::IsolationFailure::LoginRequired),
    );
    assert_eq!(
        board.observed_for(claude_and_codex).claude_login,
        application::CheckState::Healthy
    );
    assert_eq!(
        board.runtime_state_for(ClaudeInstall::Installed, claude_and_codex),
        (UiAiRuntime::Ready, None)
    );
    assert_eq!(
        board.runtime_state_for(ClaudeInstall::Installed, codex_only),
        (
            UiAiRuntime::Missing,
            Some(super::UiAiRuntimeProblem::ApiKeySource)
        )
    );

    clock.advance_to(at(1_795_566_660)).expect("advance");
    board.observe_isolation(
        application::AiProviderKind::Claude,
        application::IsolationCheck::Rejected(application::IsolationFailure::LoginRequired),
    );
    assert_eq!(
        board.runtime_state_for(ClaudeInstall::Installed, claude_and_codex),
        (
            UiAiRuntime::Missing,
            Some(super::UiAiRuntimeProblem::ClaudeSignedOut)
        )
    );

    clock.advance_to(at(1_795_566_720)).expect("advance");
    board.observe_isolation(
        application::AiProviderKind::Codex,
        application::IsolationCheck::Passed,
    );
    assert_eq!(
        board.observed_for(claude_and_codex).claude_login,
        application::CheckState::Problem(application::ClaudeLoginProblem::LoginRequired)
    );
    assert_eq!(
        board.runtime_state_for(ClaudeInstall::Installed, claude_and_codex),
        (UiAiRuntime::Ready, None)
    );
}

#[test]
fn active_providers_keeps_default_claude_when_only_some_tasks_are_overridden() {
    let mut partial = application::AiPreferences::initial();
    partial.set_task(application::AiTaskPreference {
        task: application::AiTask::Collection,
        model: application::AiModelChoice::GeminiNeon,
        effort: application::AiEffortChoice::Low,
    });
    let active = super::ActiveProviders::from_preferences(&partial);
    assert_eq!(
        active,
        super::ActiveProviders {
            claude: super::ProviderPresence::Active,
            codex: super::ProviderPresence::Idle,
            antigravity: super::ProviderPresence::Active,
        }
    );

    let board = super::SelfCheckBoard::default();
    board.observe_isolation(
        application::AiProviderKind::Antigravity,
        application::IsolationCheck::Rejected(application::IsolationFailure::McpServers),
    );
    assert_eq!(
        board.runtime_state_for(ClaudeInstall::Installed, active),
        (UiAiRuntime::Ready, None)
    );

    board.observe_isolation(
        application::AiProviderKind::Claude,
        application::IsolationCheck::Rejected(application::IsolationFailure::LoginRequired),
    );
    assert_eq!(
        super::self_check_view_with(
            Some(TossConnectionState::Connected),
            ClaudeInstall::Installed,
            board.observed_for(active),
            application::AiUsage::Unknown,
        )
        .problem,
        UiSelfCheckProblem::ClaudeSignedOut
    );
}

#[test]
fn active_providers_idles_claude_only_when_every_task_is_overridden() {
    let mut full = application::AiPreferences::initial();
    for task in application::AiTask::ALL {
        full.set_task(application::AiTaskPreference {
            task,
            model: application::AiModelChoice::GptSol,
            effort: application::AiEffortChoice::Low,
        });
    }
    let active = super::ActiveProviders::from_preferences(&full);
    assert_eq!(
        active,
        super::ActiveProviders {
            claude: super::ProviderPresence::Idle,
            codex: super::ProviderPresence::Active,
            antigravity: super::ProviderPresence::Idle,
        }
    );

    let board = super::SelfCheckBoard::default();
    board.observe_isolation(
        application::AiProviderKind::Claude,
        application::IsolationCheck::Rejected(application::IsolationFailure::LoginRequired),
    );
    assert_eq!(
        board.observed_for(active).claude_login,
        application::CheckState::Healthy
    );
    assert_eq!(
        board.runtime_state_for(ClaudeInstall::Installed, active),
        (UiAiRuntime::Ready, None)
    );
    board.observe_isolation(
        application::AiProviderKind::Codex,
        application::IsolationCheck::Rejected(application::IsolationFailure::McpServers),
    );
    assert_eq!(
        board.runtime_state_for(ClaudeInstall::Installed, active),
        (
            UiAiRuntime::Missing,
            Some(super::UiAiRuntimeProblem::McpServers)
        )
    );
}
