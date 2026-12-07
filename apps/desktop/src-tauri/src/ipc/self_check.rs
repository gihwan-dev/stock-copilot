use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use application::{
    AiEnvironmentProblem, AiJobFinishRecord, AiJobRecordStore, AiPreferencesRepository, AiUsage,
    CheckState, ClassifiedError, ClaudeInstallProblem, ClaudeLoginProblem, Clock,
    DuplicateKeyProblem, IpProblem, ListAiJobUsage, ListAiJobUsageError, RunPurpose,
    SelfCheckAction, SelfCheckInput, SettingsRepository, SourceStatus, SourceStatusRepository,
    SystemPortError, TossKeyProblem, evaluate_self_check,
};
use domain::{DataSource, Nanosecond, OrderPermission, SpanSeconds, TimeSpan, Timestamp};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, Runtime};

mod board;
pub use board::{
    ActiveProviders, ObservedSelfCheck, ProviderPresence, SelfCheckBoard, UiCheckDetail,
    UiCheckKind, UiCheckRecord,
};

use super::briefing::kst_iso;
use super::error::{IpcError, IpcErrorKind};
use super::state::BoxFuture;
use crate::ai_runtime::{WebModelBoard, WebModelCheck};
use crate::toss_link::{TossConnectionState, TossLinkState};

const USAGE_WINDOW_DAYS: u64 = 30;
const SECONDS_PER_DAY: u64 = 86_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaudeInstall {
    Installed,
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiLimit {
    Available,
    Waiting(Timestamp),
}

pub trait AiStatusProbe: Send + Sync {
    fn install(&self) -> ClaudeInstall;
    fn limit(&self) -> BoxFuture<'_, AiLimit>;
    fn usage(&self) -> BoxFuture<'_, AiUsage> {
        Box::pin(std::future::ready(AiUsage::Unknown))
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct MissingAi;

impl AiStatusProbe for MissingAi {
    fn install(&self) -> ClaudeInstall {
        ClaudeInstall::Missing
    }

    fn limit(&self) -> BoxFuture<'_, AiLimit> {
        Box::pin(std::future::ready(AiLimit::Available))
    }
}

pub trait SourceStatusList: Send + Sync {
    fn list(&self) -> BoxFuture<'_, Result<Vec<SourceStatus>, SystemPortError>>;
}

struct RepositorySources<R>(Arc<R>);

impl<R: SourceStatusRepository + 'static> SourceStatusList for RepositorySources<R> {
    fn list(&self) -> BoxFuture<'_, Result<Vec<SourceStatus>, SystemPortError>> {
        Box::pin(self.0.list_all())
    }
}

pub trait AiJobUsageList: Send + Sync {
    fn list_recent(&self) -> BoxFuture<'_, Result<Vec<AiJobFinishRecord>, SystemPortError>>;
}

struct StoredJobUsage<S> {
    store: Arc<S>,
    clock: Arc<dyn Clock>,
}

impl<S: AiJobRecordStore + 'static> AiJobUsageList for StoredJobUsage<S> {
    fn list_recent(&self) -> BoxFuture<'_, Result<Vec<AiJobFinishRecord>, SystemPortError>> {
        Box::pin(async move {
            let now = self.clock.now();
            let span = match TimeSpan::try_new(
                SpanSeconds::new(USAGE_WINDOW_DAYS.saturating_mul(SECONDS_PER_DAY)),
                Nanosecond::new(0),
            ) {
                Ok(value) => value,
                Err(_) => TimeSpan::DAY,
            };
            let from = match now.checked_sub(span) {
                Ok(start) => start,
                Err(_) => now,
            };
            match ListAiJobUsage::new(self.store.as_ref())
                .execute(from, now)
                .await
            {
                Ok(records) => Ok(records),
                Err(ListAiJobUsageError::InvalidWindow) => Ok(Vec::new()),
                Err(ListAiJobUsageError::Storage(error)) => Err(error),
            }
        })
    }
}

pub trait OrdersEnabledProbe: Send + Sync {
    fn orders_permission(&self) -> BoxFuture<'_, Option<OrderPermission>>;
}

struct StoredOrdersPermission<R>(Arc<R>);

impl<R: SettingsRepository + 'static> OrdersEnabledProbe for StoredOrdersPermission<R> {
    fn orders_permission(&self) -> BoxFuture<'_, Option<OrderPermission>> {
        Box::pin(async move {
            self.0
                .risk_settings()
                .await
                .ok()
                .flatten()
                .map(domain::RiskSettings::orders)
        })
    }
}

pub trait ActiveProvidersProbe: Send + Sync {
    fn active_providers(&self) -> BoxFuture<'_, ActiveProviders>;
}

struct StoredActiveProviders<R>(Arc<R>);

impl<R: AiPreferencesRepository + 'static> ActiveProvidersProbe for StoredActiveProviders<R> {
    fn active_providers(&self) -> BoxFuture<'_, ActiveProviders> {
        Box::pin(async move {
            match self.0.load_ai_preferences().await {
                Ok(Some(stored)) => ActiveProviders::from_preferences(&stored),
                Ok(None) | Err(_) => ActiveProviders::claude_only(),
            }
        })
    }
}

#[derive(Clone)]
pub struct SelfCheckIpcState {
    ai: Arc<dyn AiStatusProbe>,
    statuses: Arc<dyn SourceStatusList>,
    web_model: WebModelBoard,
    board: SelfCheckBoard,
    usage: Option<Arc<dyn AiJobUsageList>>,
    orders: Option<Arc<dyn OrdersEnabledProbe>>,
    providers: Option<Arc<dyn ActiveProvidersProbe>>,
}

impl fmt::Debug for SelfCheckIpcState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SelfCheckIpcState")
    }
}

impl SelfCheckIpcState {
    #[must_use]
    pub fn new<R: SourceStatusRepository + 'static>(
        ai: Arc<dyn AiStatusProbe>,
        repository: Arc<R>,
    ) -> Self {
        Self {
            ai,
            statuses: Arc::new(RepositorySources(repository)),
            web_model: WebModelBoard::default(),
            board: SelfCheckBoard::default(),
            usage: None,
            orders: None,
            providers: None,
        }
    }

    #[must_use]
    pub fn with_web_model(mut self, web_model: WebModelBoard) -> Self {
        self.web_model = web_model;
        self
    }

    #[must_use]
    pub fn with_board(mut self, board: SelfCheckBoard) -> Self {
        self.board = board;
        self
    }

    #[must_use]
    pub fn with_usage_store<S: AiJobRecordStore + 'static>(
        mut self,
        store: Arc<S>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        self.usage = Some(Arc::new(StoredJobUsage { store, clock }));
        self
    }

    #[must_use]
    pub fn with_usage_list(mut self, usage: Arc<dyn AiJobUsageList>) -> Self {
        self.usage = Some(usage);
        self
    }

    #[must_use]
    pub fn with_settings<R: SettingsRepository + 'static>(mut self, settings: Arc<R>) -> Self {
        self.orders = Some(Arc::new(StoredOrdersPermission(settings)));
        self
    }

    #[must_use]
    pub fn with_orders_probe(mut self, orders: Arc<dyn OrdersEnabledProbe>) -> Self {
        self.orders = Some(orders);
        self
    }

    #[must_use]
    pub fn with_preferences<R: AiPreferencesRepository + 'static>(
        mut self,
        preferences: Arc<R>,
    ) -> Self {
        self.providers = Some(Arc::new(StoredActiveProviders(preferences)));
        self
    }

    #[must_use]
    pub fn with_providers_probe(mut self, providers: Arc<dyn ActiveProvidersProbe>) -> Self {
        self.providers = Some(providers);
        self
    }

    #[must_use]
    pub fn with_statuses(ai: Arc<dyn AiStatusProbe>, statuses: Arc<dyn SourceStatusList>) -> Self {
        Self {
            ai,
            statuses,
            web_model: WebModelBoard::default(),
            board: SelfCheckBoard::default(),
            usage: None,
            orders: None,
            providers: None,
        }
    }

    #[must_use]
    pub fn board(&self) -> &SelfCheckBoard {
        &self.board
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
pub enum SelfCheckScope {
    #[serde(rename = "current")]
    Current,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct GetSelfCheckRequest {
    pub scope: SelfCheckScope,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct GetStatusRequest {
    pub scope: SelfCheckScope,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiSelfCheckProblem {
    #[serde(rename = "none")]
    None,
    #[serde(rename = "toss-key-invalid")]
    TossKeyInvalid,
    #[serde(rename = "toss-key-permission")]
    TossKeyPermission,
    #[serde(rename = "toss-account-missing")]
    TossAccountMissing,
    #[serde(rename = "ip-not-allowed")]
    IpNotAllowed,
    #[serde(rename = "toss-key-shared")]
    TossKeyShared,
    #[serde(rename = "claude-missing")]
    ClaudeMissing,
    #[serde(rename = "claude-signed-out")]
    ClaudeSignedOut,
    #[serde(rename = "order-risk-notice")]
    OrderRiskNotice,
    #[serde(rename = "order-exchange-setting")]
    OrderExchangeSetting,
    #[serde(rename = "order-dollar-shortage")]
    OrderDollarShortage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub struct UiSelfCheckView {
    pub problem: UiSelfCheckProblem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiAiRuntime {
    #[serde(rename = "ready")]
    Ready,
    #[serde(rename = "missing")]
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiAiRuntimeProblem {
    #[serde(rename = "claude-signed-out")]
    ClaudeSignedOut,
    #[serde(rename = "ai-env-tools")]
    Tools,
    #[serde(rename = "ai-env-mcp-servers")]
    McpServers,
    #[serde(rename = "ai-env-plugins")]
    Plugins,
    #[serde(rename = "ai-env-skills")]
    Skills,
    #[serde(rename = "ai-env-slash-commands")]
    SlashCommands,
    #[serde(rename = "ai-env-permission-mode")]
    PermissionMode,
    #[serde(rename = "ai-env-api-key-source")]
    ApiKeySource,
    #[serde(rename = "ai-env-cli-version")]
    CliVersion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Type)]
pub enum UiAiTaskKind {
    #[serde(rename = "chat")]
    Chat,
    #[serde(rename = "morning-briefing")]
    MorningBriefing,
    #[serde(rename = "intraday-monitoring")]
    IntradayMonitoring,
    #[serde(rename = "closing-review")]
    ClosingReview,
    #[serde(rename = "us-market-check")]
    UsMarketCheck,
    #[serde(rename = "estimate")]
    Estimate,
    #[serde(rename = "deep-research")]
    DeepResearch,
    #[serde(rename = "candidate-discovery")]
    CandidateDiscovery,
    #[serde(rename = "weekly-review")]
    WeeklyReview,
    #[serde(rename = "news-classification")]
    NewsClassification,
    #[serde(rename = "news-summary")]
    NewsSummary,
    #[serde(rename = "web-collection")]
    WebCollection,
    #[serde(rename = "thesis-review")]
    ThesisReview,
    #[serde(rename = "claim-verification")]
    ClaimVerification,
    #[serde(rename = "paired-comparison")]
    PairedComparison,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiAiUsageRow {
    pub task: UiAiTaskKind,
    pub tokens: String,
    pub seconds: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiSourceStatus {
    pub source: String,
    pub last_success: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiStatusView {
    pub ai_runtime: UiAiRuntime,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ai_runtime_problem: Option<UiAiRuntimeProblem>,
    pub ai_resumes_at: Option<String>,
    pub sources: Vec<UiSourceStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web_model: Option<UiWebModel>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub records: Vec<UiCheckRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ai_usage: Vec<UiAiUsageRow>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiWebModel {
    #[serde(rename = "blocked")]
    Blocked,
    #[serde(rename = "retrying")]
    Retrying,
}

const fn web_model_view(check: WebModelCheck) -> Option<UiWebModel> {
    match check {
        WebModelCheck::Blocked => Some(UiWebModel::Blocked),
        WebModelCheck::Retrying(_) => Some(UiWebModel::Retrying),
        WebModelCheck::Unchecked | WebModelCheck::Checking | WebModelCheck::Verified => None,
    }
}

const fn toss_records(
    state: Option<TossConnectionState>,
) -> (
    CheckState<TossKeyProblem>,
    CheckState<IpProblem>,
    CheckState<DuplicateKeyProblem>,
) {
    match state {
        Some(TossConnectionState::InvalidKey) => (
            CheckState::Problem(TossKeyProblem::InvalidKey),
            CheckState::Healthy,
            CheckState::Healthy,
        ),
        Some(TossConnectionState::Forbidden) => (
            CheckState::Problem(TossKeyProblem::Permissions),
            CheckState::Healthy,
            CheckState::Healthy,
        ),
        Some(TossConnectionState::AccountNotFound) => (
            CheckState::Problem(TossKeyProblem::AccountNotFound),
            CheckState::Healthy,
            CheckState::Healthy,
        ),
        Some(TossConnectionState::IpNotAllowed) => (
            CheckState::Healthy,
            CheckState::Problem(IpProblem::NotAllowed),
            CheckState::Healthy,
        ),
        Some(TossConnectionState::KeyInUse) => (
            CheckState::Healthy,
            CheckState::Healthy,
            CheckState::Problem(DuplicateKeyProblem::CompetingProgram),
        ),
        Some(TossConnectionState::Connected | TossConnectionState::NeedsKeys) | None => (
            CheckState::Healthy,
            CheckState::Healthy,
            CheckState::Healthy,
        ),
    }
}

#[must_use]
pub fn self_check_view(
    toss: Option<TossConnectionState>,
    claude: ClaudeInstall,
) -> UiSelfCheckView {
    self_check_view_with(
        toss,
        claude,
        ObservedSelfCheck {
            claude_login: CheckState::Healthy,
            ai_environment: CheckState::Healthy,
            order_prerequisite: CheckState::Healthy,
        },
        AiUsage::Unknown,
    )
}

#[must_use]
pub fn self_check_view_with(
    toss: Option<TossConnectionState>,
    claude: ClaudeInstall,
    observed: ObservedSelfCheck,
    ai_usage: AiUsage,
) -> UiSelfCheckView {
    let (toss_key, allowed_ip, duplicate_key_use) = toss_records(toss);
    let claude_install = match claude {
        ClaudeInstall::Installed => CheckState::Healthy,
        ClaudeInstall::Missing => CheckState::Problem(ClaudeInstallProblem::NotInstalled),
    };
    let result = evaluate_self_check(
        SelfCheckInput {
            toss_key,
            allowed_ip,
            duplicate_key_use,
            claude_install,
            claude_login: observed.claude_login,
            ai_environment: observed.ai_environment,
            ai_usage,
            order_prerequisite: observed.order_prerequisite,
        },
        Vec::new(),
    );
    let problem = match result.banner {
        None => UiSelfCheckProblem::None,
        Some(SelfCheckAction::TossKey(TossKeyProblem::InvalidKey)) => {
            UiSelfCheckProblem::TossKeyInvalid
        }
        Some(SelfCheckAction::TossKey(TossKeyProblem::Permissions)) => {
            UiSelfCheckProblem::TossKeyPermission
        }
        Some(SelfCheckAction::TossKey(TossKeyProblem::AccountNotFound)) => {
            UiSelfCheckProblem::TossAccountMissing
        }
        Some(SelfCheckAction::RegisterIp) => UiSelfCheckProblem::IpNotAllowed,
        Some(SelfCheckAction::StopOtherProgram) => UiSelfCheckProblem::TossKeyShared,
        Some(SelfCheckAction::InstallClaudeCode) => UiSelfCheckProblem::ClaudeMissing,
        Some(SelfCheckAction::LoginClaudeCode) => UiSelfCheckProblem::ClaudeSignedOut,
        Some(SelfCheckAction::OrderPrerequisite(
            application::OrderPrerequisiteProblem::RiskNotice,
        )) => UiSelfCheckProblem::OrderRiskNotice,
        Some(SelfCheckAction::OrderPrerequisite(
            application::OrderPrerequisiteProblem::ExchangeIntegration,
        )) => UiSelfCheckProblem::OrderExchangeSetting,
        Some(SelfCheckAction::OrderPrerequisite(
            application::OrderPrerequisiteProblem::DollarBuyingPower,
        )) => UiSelfCheckProblem::OrderDollarShortage,
    };
    UiSelfCheckView { problem }
}

const fn ai_task_kind(purpose: RunPurpose) -> UiAiTaskKind {
    match purpose {
        RunPurpose::Chat => UiAiTaskKind::Chat,
        RunPurpose::MorningBriefing => UiAiTaskKind::MorningBriefing,
        RunPurpose::IntradayMonitoring => UiAiTaskKind::IntradayMonitoring,
        RunPurpose::ClosingReview => UiAiTaskKind::ClosingReview,
        RunPurpose::UsMarketCheck => UiAiTaskKind::UsMarketCheck,
        RunPurpose::Estimate => UiAiTaskKind::Estimate,
        RunPurpose::DeepResearch => UiAiTaskKind::DeepResearch,
        RunPurpose::CandidateDiscovery => UiAiTaskKind::CandidateDiscovery,
        RunPurpose::WeeklyReview => UiAiTaskKind::WeeklyReview,
        RunPurpose::NewsClassification => UiAiTaskKind::NewsClassification,
        RunPurpose::NewsSummary => UiAiTaskKind::NewsSummary,
        RunPurpose::WebCollection => UiAiTaskKind::WebCollection,
        RunPurpose::ThesisReview => UiAiTaskKind::ThesisReview,
        RunPurpose::ClaimVerification => UiAiTaskKind::ClaimVerification,
        RunPurpose::PairedComparison => UiAiTaskKind::PairedComparison,
    }
}

const fn env_runtime_problem(problem: AiEnvironmentProblem) -> UiAiRuntimeProblem {
    match problem {
        AiEnvironmentProblem::Tools => UiAiRuntimeProblem::Tools,
        AiEnvironmentProblem::McpServers => UiAiRuntimeProblem::McpServers,
        AiEnvironmentProblem::Plugins => UiAiRuntimeProblem::Plugins,
        AiEnvironmentProblem::Skills => UiAiRuntimeProblem::Skills,
        AiEnvironmentProblem::SlashCommands => UiAiRuntimeProblem::SlashCommands,
        AiEnvironmentProblem::PermissionMode => UiAiRuntimeProblem::PermissionMode,
        AiEnvironmentProblem::ApiKeySource => UiAiRuntimeProblem::ApiKeySource,
        AiEnvironmentProblem::CliVersion => UiAiRuntimeProblem::CliVersion,
    }
}

#[must_use]
pub const fn runtime_status_view(
    claude: ClaudeInstall,
    observed: ObservedSelfCheck,
) -> (UiAiRuntime, Option<UiAiRuntimeProblem>) {
    match claude {
        ClaudeInstall::Missing => (UiAiRuntime::Missing, None),
        ClaudeInstall::Installed => match (observed.claude_login, observed.ai_environment) {
            (CheckState::Problem(ClaudeLoginProblem::LoginRequired), _) => (
                UiAiRuntime::Missing,
                Some(UiAiRuntimeProblem::ClaudeSignedOut),
            ),
            (_, CheckState::Problem(problem)) => {
                (UiAiRuntime::Missing, Some(env_runtime_problem(problem)))
            }
            _ => (UiAiRuntime::Ready, None),
        },
    }
}

#[must_use]
pub fn aggregate_ai_usage(records: &[AiJobFinishRecord]) -> Vec<UiAiUsageRow> {
    let mut totals: BTreeMap<UiAiTaskKind, (u64, u64)> = BTreeMap::new();
    for record in records {
        let tokens = record.tokens();
        let token_sum = tokens
            .input()
            .as_u64()
            .saturating_add(*tokens.output().as_u64())
            .saturating_add(*tokens.cache_read().as_u64())
            .saturating_add(*tokens.cache_creation().as_u64());
        let (seconds, _nanos) = record.timing().span().as_parts();
        let entry = totals
            .entry(ai_task_kind(record.purpose()))
            .or_insert((0_u64, 0_u64));
        entry.0 = entry.0.saturating_add(token_sum);
        entry.1 = entry.1.saturating_add(*seconds.as_u64());
    }
    let mut rows: Vec<(UiAiTaskKind, u64, u64)> = totals
        .into_iter()
        .map(|(task, (tokens, seconds))| (task, tokens, seconds))
        .collect();
    rows.sort_by(|left, right| {
        right
            .1
            .cmp(&left.1)
            .then_with(|| right.2.cmp(&left.2))
            .then_with(|| left.0.cmp(&right.0))
    });
    rows.into_iter()
        .map(|(task, tokens, seconds)| UiAiUsageRow {
            task,
            tokens: tokens.to_string(),
            seconds: seconds.to_string(),
        })
        .collect()
}

const fn source_code(source: DataSource) -> &'static str {
    match source {
        DataSource::KindDisclosure => "kind-disclosure",
        DataSource::DartDisclosureApi => "dart-disclosure-api",
        DataSource::DartDisclosureRss => "dart-disclosure-rss",
        DataSource::DartFundamentals => "dart-fundamentals",
        DataSource::KindCorpList => "kind-corp-list",
        DataSource::Hankyung => "hankyung",
        DataSource::Maekyung => "maekyung",
        DataSource::Yonhap => "yonhap",
        DataSource::Edaily => "edaily",
        DataSource::SegyeFinance => "segye-finance",
        DataSource::GoogleNews => "google-news",
        DataSource::WebSearch => "web-search",
        DataSource::YahooFinance => "yahoo-finance",
        DataSource::SecEdgar => "sec-edgar",
        DataSource::BankOfKorea => "bank-of-korea",
        DataSource::FederalReserve => "federal-reserve",
        DataSource::UsTreasury => "us-treasury",
        DataSource::Fred => "fred",
    }
}

#[must_use]
pub fn status_view(
    claude: ClaudeInstall,
    limit: AiLimit,
    statuses: &[SourceStatus],
) -> UiStatusView {
    let mut rows: Vec<UiSourceStatus> = statuses
        .iter()
        .map(|status| UiSourceStatus {
            source: String::from(source_code(status.source())),
            last_success: status.last_success_at().and_then(kst_iso),
        })
        .collect();
    rows.sort_by(|left, right| left.source.cmp(&right.source));
    UiStatusView {
        ai_runtime: match claude {
            ClaudeInstall::Installed => UiAiRuntime::Ready,
            ClaudeInstall::Missing => UiAiRuntime::Missing,
        },
        ai_runtime_problem: None,
        ai_resumes_at: match limit {
            AiLimit::Available => None,
            AiLimit::Waiting(at) => kst_iso(at),
        },
        sources: rows,
        web_model: None,
        records: Vec::new(),
        ai_usage: Vec::new(),
    }
}

fn managed<R: Runtime>(app: &AppHandle<R>) -> Result<SelfCheckIpcState, IpcError> {
    app.try_state::<SelfCheckIpcState>()
        .map(|state| state.inner().clone())
        .ok_or(IpcError {
            kind: IpcErrorKind::NoData,
        })
}

async fn sync_orders_switch(state: &SelfCheckIpcState) {
    if let Some(orders) = state.orders.as_ref()
        && orders.orders_permission().await == Some(OrderPermission::Disabled)
    {
        state.board.clear_order_prerequisite();
    }
}

async fn active_providers(state: &SelfCheckIpcState) -> ActiveProviders {
    match state.providers.as_ref() {
        Some(probe) => probe.active_providers().await,
        None => ActiveProviders::claude_only(),
    }
}

#[tauri::command]
#[specta::specta]
pub async fn get_self_check<R: Runtime>(
    app: AppHandle<R>,
    request: GetSelfCheckRequest,
) -> Result<UiSelfCheckView, IpcError> {
    let GetSelfCheckRequest {
        scope: SelfCheckScope::Current,
    } = request;
    let state = managed(&app)?;
    let link = app
        .try_state::<TossLinkState>()
        .map(|managed_link| managed_link.inner().clone());
    let toss = match link {
        Some(found) => found.backend().check().await.ok(),
        None => None,
    };
    sync_orders_switch(&state).await;
    let claude = state.ai.install();
    state.board.record_toss_connection(toss);
    state.board.record_claude_install(claude);
    let usage = state.ai.usage().await;
    let active = active_providers(&state).await;
    Ok(self_check_view_with(
        toss,
        claude,
        state.board.observed_for(active),
        usage,
    ))
}

#[tauri::command]
#[specta::specta]
pub async fn get_status<R: Runtime>(
    app: AppHandle<R>,
    request: GetStatusRequest,
) -> Result<UiStatusView, IpcError> {
    let GetStatusRequest {
        scope: SelfCheckScope::Current,
    } = request;
    let state = managed(&app)?;
    let statuses = state
        .statuses
        .list()
        .await
        .map_err(|error| IpcError::from(error.class()))?;
    let usage_records = match state.usage.as_ref() {
        Some(usage) => usage
            .list_recent()
            .await
            .map_err(|error| IpcError::from(error.class()))?,
        None => Vec::new(),
    };
    sync_orders_switch(&state).await;
    let link = app
        .try_state::<TossLinkState>()
        .map(|managed_link| managed_link.inner().clone());
    if let Some(found) = link
        && let Ok(toss) = found.backend().check().await
    {
        state.board.record_toss_connection(Some(toss));
    }
    let claude = state.ai.install();
    let limit = state.ai.limit().await;
    let web_check = state.web_model.current();
    state.board.record_claude_install(claude);
    state.board.record_ai_limit(limit);
    state.board.record_web_model(web_check);
    let active = active_providers(&state).await;
    let (ai_runtime, ai_runtime_problem) = state.board.runtime_state_for(claude, active);
    Ok(UiStatusView {
        ai_runtime,
        ai_runtime_problem,
        web_model: web_model_view(web_check),
        records: state.board.records(),
        ai_usage: aggregate_ai_usage(&usage_records),
        ..status_view(claude, limit, &statuses)
    })
}

#[cfg(test)]
mod tests;
