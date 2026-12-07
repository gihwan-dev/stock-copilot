use super::{ANALYSIS_MCP_SERVER, CatalogStores, allowed_tool_names, analysis_catalog};
use application::{
    AiRunId, EstimateAssignmentRepository, EstimateCommitOutcome, EstimateSubmissionRepository,
    EventBusBuilder, ReasoningEffort, ScorecardObservationRepository, SystemPortError,
};
use domain::{EstimateAssignments, EstimateSubmissionRecord, InstrumentId, ScorecardObservation};
use mcp_server::ToolRegistry;
use serde_json::Value;
use std::future::{Future, ready};
use std::sync::Arc;
use testkit_ports::tool_read_fakes::LatestThesisRepository;

struct ClosedEstimates;

fn closed() -> SystemPortError {
    SystemPortError::new(
        application::SystemPort::Repository,
        application::SystemFailure::Unavailable(application::RetryDelay::Unknown),
    )
}

impl EstimateAssignmentRepository for ClosedEstimates {
    fn load_assignments(
        &self,
    ) -> impl Future<Output = Result<EstimateAssignments<AiRunId>, SystemPortError>> + Send {
        ready(Err(closed()))
    }

    fn commit_assignments(
        &self,
        _previous: &EstimateAssignments<AiRunId>,
        _next: &EstimateAssignments<AiRunId>,
    ) -> impl Future<Output = Result<EstimateCommitOutcome, SystemPortError>> + Send {
        ready(Err(closed()))
    }
}

impl EstimateSubmissionRepository for ClosedEstimates {
    fn submission_records(
        &self,
        _instrument: &InstrumentId,
    ) -> impl Future<
        Output = Result<Vec<EstimateSubmissionRecord<AiRunId, ReasoningEffort>>, SystemPortError>,
    > + Send {
        ready(Err(closed()))
    }

    fn assignments(
        &self,
    ) -> impl Future<Output = Result<EstimateAssignments<AiRunId>, SystemPortError>> + Send {
        ready(Err(closed()))
    }

    fn commit_submission(
        &self,
        _previous: &EstimateAssignments<AiRunId>,
        _next: &EstimateAssignments<AiRunId>,
        _records: &[EstimateSubmissionRecord<AiRunId, ReasoningEffort>],
    ) -> impl Future<Output = Result<EstimateCommitOutcome, SystemPortError>> + Send {
        ready(Err(closed()))
    }
}

impl application::ToolCallHistory for ClosedEstimates {
    fn calls_in_run(
        &self,
        _run: &AiRunId,
    ) -> impl Future<Output = Result<Vec<application::ToolCallRecord>, SystemPortError>> + Send
    {
        ready(Err(closed()))
    }
}

impl application::SettingsRepository for ClosedEstimates {
    fn store_profile(
        &self,
        _profile: &domain::InvestorProfile,
    ) -> impl Future<Output = Result<application::WriteCompleted, SystemPortError>> + Send {
        ready(Err(closed()))
    }

    fn profile(
        &self,
    ) -> impl Future<Output = Result<Option<domain::InvestorProfile>, SystemPortError>> + Send {
        ready(Ok(None))
    }

    fn store_risk_settings(
        &self,
        _settings: &domain::RiskSettings,
    ) -> impl Future<Output = Result<application::WriteCompleted, SystemPortError>> + Send {
        ready(Err(closed()))
    }

    fn risk_settings(
        &self,
    ) -> impl Future<Output = Result<Option<domain::RiskSettings>, SystemPortError>> + Send {
        ready(Err(closed()))
    }
}

impl application::CollectedItemReads for ClosedEstimates {
    fn collected_since(
        &self,
        _kind: application::CollectedKind,
        _since: domain::Timestamp,
    ) -> impl Future<Output = Result<Vec<application::ObservedCollectedItem>, SystemPortError>> + Send
    {
        ready(Err(closed()))
    }

    fn collected_item(
        &self,
        _handle: &application::CollectedItemHandle,
    ) -> impl Future<Output = Result<Option<application::ObservedCollectedItem>, SystemPortError>> + Send
    {
        ready(Err(closed()))
    }
}

impl application::NewsDataSettingsRepository for ClosedEstimates {
    fn load(
        &self,
    ) -> impl Future<Output = Result<Option<application::NewsDataSettings>, SystemPortError>> + Send
    {
        ready(Err(closed()))
    }

    fn store(
        &self,
        _settings: &application::NewsDataSettings,
    ) -> impl Future<Output = Result<application::WriteCompleted, SystemPortError>> + Send {
        ready(Err(closed()))
    }
}

impl application::WatchlistRepository for ClosedEstimates {
    fn load(&self) -> impl Future<Output = Result<application::Watchlist, SystemPortError>> + Send {
        ready(Err(closed()))
    }

    fn store(
        &self,
        _previous: &application::Watchlist,
        _next: &application::Watchlist,
    ) -> impl Future<Output = Result<application::WatchlistStoreOutcome, SystemPortError>> + Send
    {
        ready(Err(closed()))
    }
}

impl application::AuditLog for ClosedEstimates {
    fn append(
        &self,
        _entry: &application::AuditEntry,
    ) -> impl Future<Output = Result<application::RecordOutcome, SystemPortError>> + Send {
        ready(Err(closed()))
    }

    fn verify(
        &self,
    ) -> impl Future<Output = Result<application::AuditIntegrity, SystemPortError>> + Send {
        ready(Err(closed()))
    }
}

impl application::ChatRepository for ClosedEstimates {
    fn ensure_session(
        &self,
        _session: &application::ChatSessionId,
        _now: domain::Timestamp,
    ) -> impl Future<Output = Result<application::ChatSessionRecord, SystemPortError>> + Send {
        ready(Err(closed()))
    }

    fn load_session(
        &self,
        _session: &application::ChatSessionId,
    ) -> impl Future<Output = Result<Option<application::ChatSessionRecord>, SystemPortError>> + Send
    {
        ready(Err(closed()))
    }

    fn list_sessions(
        &self,
    ) -> impl Future<Output = Result<Vec<application::ChatSessionSummary>, SystemPortError>> + Send
    {
        ready(Err(closed()))
    }

    fn append_entry(
        &self,
        _session: &application::ChatSessionId,
        _entry: &application::StoredChatEntry,
    ) -> impl Future<Output = Result<application::WriteCompleted, SystemPortError>> + Send {
        ready(Err(closed()))
    }

    fn load_user_message(
        &self,
        _session: &application::ChatSessionId,
        _message_id: &application::UserMessageId,
    ) -> impl Future<Output = Result<Option<application::StoredUserMessage>, SystemPortError>> + Send
    {
        ready(Err(closed()))
    }
}

impl application::ChatRunLedger for ClosedEstimates {
    fn record_chat_run(
        &self,
        _entry: &application::ChatRunLedgerEntry,
    ) -> impl Future<Output = Result<application::RecordOutcome, SystemPortError>> + Send {
        ready(Err(closed()))
    }
}

struct NoBodies;

impl crate::mcp_sources::ArticleBodies for NoBodies {
    fn fetch(
        &self,
        _source: &domain::NewsSource,
        _url: &domain::NormalizedUrl,
        _settings: &application::NewsDataSettings,
    ) -> impl Future<Output = Result<domain::UntrustedText, application::ArticleFetchFailure>> + Send
    {
        ready(Err(application::ArticleFetchFailure::NotFound))
    }
}

impl ScorecardObservationRepository for ClosedEstimates {
    fn scorecard_observations(
        &self,
    ) -> impl Future<Output = Result<Vec<ScorecardObservation>, SystemPortError>> + Send {
        ready(Err(closed()))
    }
}

fn catalog() -> ToolRegistry {
    let clock = Arc::new(testkit_ports::SteppedClock::new(
        domain::Timestamp::from_parts(
            domain::UnixSeconds::new(1_790_000_000_i64),
            domain::Nanosecond::new(0_u32),
            domain::OffsetSeconds::new(0_i32),
        )
        .expect("시각"),
    ));
    analysis_catalog(
        &clock,
        CatalogStores {
            theses: Arc::new(LatestThesisRepository::default()),
            estimates: Arc::new(ClosedEstimates),
            bodies: Arc::new(NoBodies),
            collector:
                Arc::new(
                    crate::ai_runtime::AiAvailability::<
                        testkit_ports::chat_fakes::ScriptedAiProvider,
                    >::Missing,
                ),
            runs: crate::ai_runtime::RunMetadataBook::new(),
            turns: crate::ai_runtime::ChatTurnBook::new(),
            events: Arc::new(EventBusBuilder::default().build()),
            market: crate::broker_link::BrokerMarketTools::unconnected(),
            portfolio: crate::mcp_portfolio::CatalogPortfolio::default(),
            estimate_runs: crate::estimate_flow::EstimateRunBook::new(),
        },
    )
    .expect("제품 카탈로그")
}

#[test]
fn product_catalog_serves_exactly_the_documented_tools_list() {
    let actual = serde_json::to_value(catalog().list_rmcp_tools()).expect("직렬화");
    let golden: Value = serde_json::from_str(
        &std::fs::read_to_string("../../../fixtures/mcp/tools_list.json").expect("골든"),
    )
    .expect("골든 JSON");
    assert_eq!(actual, golden);
}

#[test]
fn allowed_tools_are_the_catalog_under_the_app_server_name_only() {
    let registry = catalog();
    let allowed = allowed_tool_names(ANALYSIS_MCP_SERVER, &registry);
    assert_eq!(allowed.len(), registry.tool_names().len());
    assert_eq!(allowed.len(), 20_usize);
    for name in &allowed {
        let tool = name
            .strip_prefix("mcp__stock__")
            .expect("앱 MCP 서버 도구만");
        for forbidden in [
            "order", "approve", "approval", "setting", "secret", "key", "token",
        ] {
            assert!(!tool.contains(forbidden), "{name}");
        }
    }
    for expected in [
        "mcp__stock__get_portfolio",
        "mcp__stock__get_estimate_task",
        "mcp__stock__submit_estimate",
        "mcp__stock__update_thesis",
        "mcp__stock__request_web_research",
        "mcp__stock__read_article",
    ] {
        assert!(allowed.contains(expected), "{expected}");
    }
}

#[test]
fn profile_tool_reads_the_saved_investor_profile_from_settings() {
    use application::ProfileSource;
    let stored = super::StoredProfile(Arc::new(ClosedEstimates));
    assert_eq!(tauri::async_runtime::block_on(stored.profile()), Ok(None));
}

fn relayed_cli_line(rendered: &str) -> String {
    let structured: Value = serde_json::from_str(rendered).expect("도구 결과 JSON");
    let block = serde_json::json!([{ "type": "text", "text": rendered }]);
    serde_json::json!({
        "type": "user",
        "message": {
            "role": "user",
            "content": [{
                "tool_use_id": "toolu_01ABCDEFGHIJKLMNOPQRSTUVWX",
                "type": "tool_result",
                "content": block,
            }],
        },
        "parent_tool_use_id": null,
        "session_id": "00000000-0000-0000-0000-000000000000",
        "uuid": "00000000-0000-0000-0000-000000000000",
        "timestamp": "2026-12-07T01:27:00.000Z",
        "tool_use_result": { "content": block, "structuredContent": structured },
    })
    .to_string()
}

fn largest_admitted_page(budget: mcp_server::ResponseBudget) -> String {
    let row = serde_json::json!({
        "handle": "n000001",
        "title": { "untrusted_text": "지니언스 \"AI 보안\" 신고가\\경신\n제로트러스트\t확대" },
        "summary": { "untrusted_text": "증권가는 \"목표가\"를 올렸다.\r\n해외 매출 비중 확대와 공공 수주가 근거다." },
    });
    let mut rows = Vec::new();
    let mut admitted = String::new();
    loop {
        rows.push(row.clone());
        let page = serde_json::json!({
            "items": rows,
            "total": 500_u64,
            "returned": rows.len(),
            "next_cursor": "0123456789abcdef0123456789abcdef",
        })
        .to_string();
        if !budget.admits(&page) {
            return admitted;
        }
        admitted = page;
    }
}

#[test]
fn the_production_tool_budget_and_the_ai_cli_line_limit_stay_in_step() {
    use mcp_server::{ResponseBudget, relayed_line_bytes};
    assert_eq!(
        catalog().budget(),
        super::ANALYSIS_RESPONSE_BUDGET,
        "운영 카탈로그는 CLI 줄 상한에 맞춘 응답 상한을 쓴다"
    );
    assert_eq!(
        super::ANALYSIS_RESPONSE_BUDGET,
        ResponseBudget::RelayedLine(application::StreamLineBytes::new(
            ai_claude_code::MAX_STREAM_LINE_BYTES
        )),
        "MCP 응답 상한은 CLI 줄 상한과 같은 값에서 나온다"
    );
    let page = largest_admitted_page(super::ANALYSIS_RESPONSE_BUDGET);
    assert!(!page.is_empty(), "최소 한 건은 들어간다");
    let line = relayed_cli_line(&page);
    assert!(
        line.len() < ai_claude_code::MAX_STREAM_LINE_BYTES,
        "상한 안에서 가장 큰 결과도 CLI가 세 번 실은 줄 하나에 들어간다: {} 바이트",
        line.len()
    );
    assert!(
        relayed_line_bytes(&page) >= line.len(),
        "줄 크기 어림은 실제 줄보다 작지 않다"
    );
}
