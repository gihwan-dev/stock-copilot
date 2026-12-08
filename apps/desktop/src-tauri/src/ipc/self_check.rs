use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use application::{
    AiEnvironmentProblem, AiJobFinishRecord, AiJobRecordStore, AiPreferencesRepository, AiUsage,
    CheckState, ClassifiedError, ClaudeInstallProblem, ClaudeLoginProblem, Clock,
    DuplicateKeyProblem, IpProblem, ListAiJobUsage, ListAiJobUsageError, ParseDropReason,
    ParseDropStage, RunPurpose, SelfCheckAction, SelfCheckInput, SettingsRepository, SourceStatus,
    SourceStatusRepository, SystemPortError, TossKeyProblem, evaluate_self_check,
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
use super::live_telemetry::managed_now_kst;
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

    pub(crate) async fn source_statuses(&self) -> Result<Vec<SourceStatus>, SystemPortError> {
        self.statuses.list().await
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiOrderReconciliationStatus {
    #[serde(rename = "consistent")]
    Consistent,
    #[serde(rename = "mismatched")]
    Mismatched,
    #[serde(rename = "incomplete")]
    Incomplete,
    #[serde(rename = "failed")]
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiOrderReconciliationIssueKind {
    #[serde(rename = "accepted-but-missing")]
    AcceptedButMissing,
    #[serde(rename = "content-mismatch")]
    ContentMismatch,
    #[serde(rename = "unknown-without-broker-order")]
    UnknownWithoutBrokerOrder,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiOrderReconciliationIssue {
    pub kind: UiOrderReconciliationIssueKind,
    pub client_order_id: String,
    pub broker_order_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiOrderReconciliation {
    pub status: UiOrderReconciliationStatus,
    pub checked_at: String,
    pub issues: Vec<UiOrderReconciliationIssue>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiParseDropStage {
    #[serde(rename = "dart-fundamentals")]
    DartFundamentals,
    #[serde(rename = "sec-fundamentals")]
    SecFundamentals,
    #[serde(rename = "quant-inputs")]
    QuantInputs,
    #[serde(rename = "research-inputs")]
    ResearchInputs,
    #[serde(rename = "disclosures")]
    Disclosures,
    #[serde(rename = "news")]
    News,
    #[serde(rename = "market-candles")]
    MarketCandles,
    #[serde(rename = "order-history")]
    Orders,
    #[serde(rename = "ai-output-verification")]
    AiOutputVerification,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiParseDropReason {
    #[serde(rename = "unmapped-account-label")]
    UnmappedAccountLabel,
    #[serde(rename = "unparseable-amount")]
    UnparseableAmount,
    #[serde(rename = "currency-or-period-mismatch")]
    CurrencyOrPeriodMismatch,
    #[serde(rename = "invalid-row-timestamp")]
    InvalidRowTimestamp,
    #[serde(rename = "unlinked-issuer")]
    UnlinkedIssuer,
    #[serde(rename = "missing-required-field")]
    MissingRequiredField,
    #[serde(rename = "claim-verification-rejected")]
    ClaimVerificationRejected,
    #[serde(rename = "partial-batch-dropped")]
    PartialBatchDropped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiParseDropRow {
    pub source: String,
    pub stage: UiParseDropStage,
    pub reason: UiParseDropReason,
    pub dropped_count: u32,
    pub last_seen_at: String,
    pub detail: String,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_reconciliation: Option<UiOrderReconciliation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[specta(optional)]
    pub parse_drops: Vec<UiParseDropRow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub checked_at: Option<String>,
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

const fn ui_parse_drop_stage(stage: ParseDropStage) -> UiParseDropStage {
    match stage {
        ParseDropStage::DartFundamentals => UiParseDropStage::DartFundamentals,
        ParseDropStage::SecFundamentals => UiParseDropStage::SecFundamentals,
        ParseDropStage::QuantInputs => UiParseDropStage::QuantInputs,
        ParseDropStage::ResearchInputs => UiParseDropStage::ResearchInputs,
        ParseDropStage::Disclosures => UiParseDropStage::Disclosures,
        ParseDropStage::News => UiParseDropStage::News,
        ParseDropStage::MarketCandles => UiParseDropStage::MarketCandles,
        ParseDropStage::Orders => UiParseDropStage::Orders,
        ParseDropStage::AiOutputVerification => UiParseDropStage::AiOutputVerification,
    }
}

const fn ui_parse_drop_reason(reason: ParseDropReason) -> UiParseDropReason {
    match reason {
        ParseDropReason::UnmappedAccountLabel => UiParseDropReason::UnmappedAccountLabel,
        ParseDropReason::UnparseableAmount => UiParseDropReason::UnparseableAmount,
        ParseDropReason::CurrencyOrPeriodMismatch => UiParseDropReason::CurrencyOrPeriodMismatch,
        ParseDropReason::InvalidRowTimestamp => UiParseDropReason::InvalidRowTimestamp,
        ParseDropReason::UnlinkedIssuer => UiParseDropReason::UnlinkedIssuer,
        ParseDropReason::MissingRequiredField => UiParseDropReason::MissingRequiredField,
        ParseDropReason::ClaimVerificationRejected => UiParseDropReason::ClaimVerificationRejected,
        ParseDropReason::PartialBatchDropped => UiParseDropReason::PartialBatchDropped,
    }
}

const fn parse_drop_source_code(stage: ParseDropStage, source: DataSource) -> &'static str {
    match stage {
        ParseDropStage::MarketCandles | ParseDropStage::Orders => "toss-broker",
        ParseDropStage::AiOutputVerification => "ai-analysis",
        ParseDropStage::DartFundamentals
        | ParseDropStage::SecFundamentals
        | ParseDropStage::QuantInputs
        | ParseDropStage::ResearchInputs
        | ParseDropStage::Disclosures
        | ParseDropStage::News => source_code(source),
    }
}

#[must_use]
pub fn parse_drop_rows(
    summaries: &[crate::diagnostics_log::ParseDropSummary],
) -> Vec<UiParseDropRow> {
    summaries
        .iter()
        .filter_map(|summary| {
            Some(UiParseDropRow {
                source: String::from(parse_drop_source_code(summary.stage, summary.source)),
                stage: ui_parse_drop_stage(summary.stage),
                reason: ui_parse_drop_reason(summary.reason),
                dropped_count: summary.dropped_count,
                last_seen_at: kst_iso(summary.last_seen_at)?,
                detail: summary.detail.clone(),
            })
        })
        .collect()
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
        order_reconciliation: None,
        parse_drops: Vec::new(),
        checked_at: None,
    }
}

#[must_use]
pub fn order_reconciliation_view(
    observed: &crate::order_tracking::ObservedReconciliation,
) -> Option<UiOrderReconciliation> {
    match observed {
        crate::order_tracking::ObservedReconciliation::Checked(report) => {
            let status = match report.status() {
                domain::ReconciliationStatus::Consistent => UiOrderReconciliationStatus::Consistent,
                domain::ReconciliationStatus::Mismatched => UiOrderReconciliationStatus::Mismatched,
                domain::ReconciliationStatus::Incomplete => UiOrderReconciliationStatus::Incomplete,
            };
            let issues = report
                .issues()
                .iter()
                .map(|issue| match issue {
                    domain::ReconciliationIssue::AcceptedButMissing {
                        client_order_id,
                        broker_order_id,
                    } => UiOrderReconciliationIssue {
                        kind: UiOrderReconciliationIssueKind::AcceptedButMissing,
                        client_order_id: client_order_id.as_str().to_owned(),
                        broker_order_id: Some(broker_order_id.as_str().to_owned()),
                    },
                    domain::ReconciliationIssue::ContentMismatch {
                        client_order_id,
                        broker_order_id,
                    } => UiOrderReconciliationIssue {
                        kind: UiOrderReconciliationIssueKind::ContentMismatch,
                        client_order_id: client_order_id.as_str().to_owned(),
                        broker_order_id: Some(broker_order_id.as_str().to_owned()),
                    },
                    domain::ReconciliationIssue::UnknownWithoutBrokerOrder { client_order_id } => {
                        UiOrderReconciliationIssue {
                            kind: UiOrderReconciliationIssueKind::UnknownWithoutBrokerOrder,
                            client_order_id: client_order_id.as_str().to_owned(),
                            broker_order_id: None,
                        }
                    }
                })
                .collect();
            Some(UiOrderReconciliation {
                status,
                checked_at: kst_iso(report.checked_at())?,
                issues,
            })
        }
        crate::order_tracking::ObservedReconciliation::Failed { checked_at } => {
            Some(UiOrderReconciliation {
                status: UiOrderReconciliationStatus::Failed,
                checked_at: kst_iso(*checked_at)?,
                issues: Vec::new(),
            })
        }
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

fn current_parse_drops<R: Runtime>(app: &AppHandle<R>) -> Vec<UiParseDropRow> {
    match app.try_state::<Option<Arc<crate::diagnostics_log::DiagnosticsLog>>>() {
        Some(managed_log) => managed_log
            .inner()
            .as_ref()
            .map_or_else(Vec::new, |log| parse_drop_rows(&log.parse_drops())),
        None => parse_drop_rows(&crate::diagnostics_log::parse_drops()),
    }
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
    let order_reconciliation = match app
        .try_state::<crate::order_tracking::OrderTrackingState>()
        .map(|managed| managed.inner().clone())
    {
        Some(tracking) => tracking
            .backend()
            .latest_reconciliation()
            .await
            .as_ref()
            .and_then(order_reconciliation_view),
        None => None,
    };
    let active = active_providers(&state).await;
    let (ai_runtime, ai_runtime_problem) = state.board.runtime_state_for(claude, active);
    Ok(UiStatusView {
        ai_runtime,
        ai_runtime_problem,
        web_model: web_model_view(web_check),
        records: state.board.records(),
        ai_usage: aggregate_ai_usage(&usage_records),
        order_reconciliation,
        parse_drops: current_parse_drops(&app),
        checked_at: managed_now_kst(&app),
        ..status_view(claude, limit, &statuses)
    })
}

#[cfg(test)]
mod tests;
