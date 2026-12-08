use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::sync::{Arc, RwLock};

use application::{
    AiCheckObservation, AiEnvironmentProblem, AiPreferences, AiProviderKind, AiTask, CheckState,
    ClaudeLoginProblem, Clock, EventBus, IsolationCheck, OrderPrerequisiteProblem,
    isolation_check_observation,
};
use domain::{DomainEvent, Timestamp};
use serde::Serialize;
use specta::Type;

use super::super::briefing::kst_iso;
use super::{AiLimit, ClaudeInstall, UiAiRuntime, UiAiRuntimeProblem};
use crate::ai_runtime::WebModelCheck;
use crate::toss_link::TossConnectionState;

const MAX_CHECK_RECORDS: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ProviderSlot {
    Claude,
    Codex,
    Antigravity,
}

impl ProviderSlot {
    const fn of(provider: AiProviderKind) -> Self {
        match provider {
            AiProviderKind::Claude => Self::Claude,
            AiProviderKind::Codex => Self::Codex,
            AiProviderKind::Antigravity => Self::Antigravity,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderPresence {
    Active,
    Idle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActiveProviders {
    pub claude: ProviderPresence,
    pub codex: ProviderPresence,
    pub antigravity: ProviderPresence,
}

impl ActiveProviders {
    #[must_use]
    pub const fn claude_only() -> Self {
        Self {
            claude: ProviderPresence::Active,
            codex: ProviderPresence::Idle,
            antigravity: ProviderPresence::Idle,
        }
    }

    #[must_use]
    pub const fn all() -> Self {
        Self {
            claude: ProviderPresence::Active,
            codex: ProviderPresence::Active,
            antigravity: ProviderPresence::Active,
        }
    }

    #[must_use]
    pub fn from_preferences(preferences: &AiPreferences) -> Self {
        let mut active = Self {
            claude: ProviderPresence::Idle,
            codex: ProviderPresence::Idle,
            antigravity: ProviderPresence::Idle,
        };
        for task in AiTask::ALL {
            let provider = preferences
                .chosen(task)
                .map_or(AiProviderKind::Claude, |chosen| chosen.model.provider());
            match provider {
                AiProviderKind::Claude => active.claude = ProviderPresence::Active,
                AiProviderKind::Codex => active.codex = ProviderPresence::Active,
                AiProviderKind::Antigravity => active.antigravity = ProviderPresence::Active,
            }
        }
        active
    }

    #[must_use]
    pub const fn presence(self, provider: AiProviderKind) -> ProviderPresence {
        match provider {
            AiProviderKind::Claude => self.claude,
            AiProviderKind::Codex => self.codex,
            AiProviderKind::Antigravity => self.antigravity,
        }
    }

    fn selected(self) -> Vec<AiProviderKind> {
        let mut providers = Vec::new();
        for provider in [
            AiProviderKind::Claude,
            AiProviderKind::Codex,
            AiProviderKind::Antigravity,
        ] {
            if self.presence(provider) == ProviderPresence::Active {
                providers.push(provider);
            }
        }
        providers
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Type)]
pub enum UiCheckKind {
    #[serde(rename = "toss-connection")]
    TossConnection,
    #[serde(rename = "claude-install")]
    ClaudeInstall,
    #[serde(rename = "claude-login")]
    ClaudeLogin,
    #[serde(rename = "ai-environment")]
    AiEnvironment,
    #[serde(rename = "ai-limit")]
    AiLimit,
    #[serde(rename = "web-model")]
    WebModel,
    #[serde(rename = "order-prerequisite")]
    OrderPrerequisite,
    #[serde(rename = "order-reconciliation")]
    OrderReconciliation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiCheckDetail {
    #[serde(rename = "healthy")]
    Healthy,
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
    #[serde(rename = "toss-needs-keys")]
    TossNeedsKeys,
    #[serde(rename = "claude-missing")]
    ClaudeMissing,
    #[serde(rename = "claude-signed-out")]
    ClaudeSignedOut,
    #[serde(rename = "ai-env-tools")]
    AiEnvTools,
    #[serde(rename = "ai-env-mcp-servers")]
    AiEnvMcpServers,
    #[serde(rename = "ai-env-plugins")]
    AiEnvPlugins,
    #[serde(rename = "ai-env-skills")]
    AiEnvSkills,
    #[serde(rename = "ai-env-slash-commands")]
    AiEnvSlashCommands,
    #[serde(rename = "ai-env-permission-mode")]
    AiEnvPermissionMode,
    #[serde(rename = "ai-env-api-key-source")]
    AiEnvApiKeySource,
    #[serde(rename = "ai-env-cli-version")]
    AiEnvCliVersion,
    #[serde(rename = "ai-limit-waiting")]
    AiLimitWaiting,
    #[serde(rename = "web-model-blocked")]
    WebModelBlocked,
    #[serde(rename = "web-model-retrying")]
    WebModelRetrying,
    #[serde(rename = "order-risk-notice")]
    OrderRiskNotice,
    #[serde(rename = "order-exchange-setting")]
    OrderExchangeSetting,
    #[serde(rename = "order-dollar-shortage")]
    OrderDollarShortage,
    #[serde(rename = "order-reconciliation-mismatched")]
    OrderReconciliationMismatched,
    #[serde(rename = "order-reconciliation-incomplete")]
    OrderReconciliationIncomplete,
    #[serde(rename = "order-reconciliation-failed")]
    OrderReconciliationFailed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiCheckRecord {
    pub id: String,
    pub at: String,
    pub check: UiCheckKind,
    pub detail: UiCheckDetail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StoredRecord {
    sequence: u64,
    at: Timestamp,
    check: UiCheckKind,
    detail: UiCheckDetail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StateChange {
    Changed,
    Unchanged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ProviderHealth {
    login: CheckState<ClaudeLoginProblem>,
    environment: CheckState<AiEnvironmentProblem>,
}

impl Default for ProviderHealth {
    fn default() -> Self {
        Self {
            login: CheckState::Healthy,
            environment: CheckState::Healthy,
        }
    }
}

#[derive(Debug)]
struct BoardInner {
    claude: ProviderHealth,
    codex: ProviderHealth,
    antigravity: ProviderHealth,
    order_prerequisite: CheckState<OrderPrerequisiteProblem>,
    last_detail: BTreeMap<(UiCheckKind, Option<ProviderSlot>), UiCheckDetail>,
    next_sequence: u64,
    records: VecDeque<StoredRecord>,
}

impl Default for BoardInner {
    fn default() -> Self {
        Self {
            claude: ProviderHealth::default(),
            codex: ProviderHealth::default(),
            antigravity: ProviderHealth::default(),
            order_prerequisite: CheckState::Healthy,
            last_detail: BTreeMap::new(),
            next_sequence: 1_u64,
            records: VecDeque::new(),
        }
    }
}

impl BoardInner {
    const fn provider(&self, provider: AiProviderKind) -> ProviderHealth {
        match provider {
            AiProviderKind::Claude => self.claude,
            AiProviderKind::Codex => self.codex,
            AiProviderKind::Antigravity => self.antigravity,
        }
    }

    const fn provider_mut(&mut self, provider: AiProviderKind) -> &mut ProviderHealth {
        match provider {
            AiProviderKind::Claude => &mut self.claude,
            AiProviderKind::Codex => &mut self.codex,
            AiProviderKind::Antigravity => &mut self.antigravity,
        }
    }

    fn push_if_changed(
        &mut self,
        check: UiCheckKind,
        slot: Option<ProviderSlot>,
        detail: UiCheckDetail,
        at: Option<Timestamp>,
    ) {
        if self.last_detail.get(&(check, slot)) == Some(&detail) {
            return;
        }
        let _previous = self.last_detail.insert((check, slot), detail);
        let Some(timestamp) = at else {
            return;
        };
        let sequence = self.next_sequence;
        self.next_sequence = self.next_sequence.saturating_add(1_u64);
        self.records.push_front(StoredRecord {
            sequence,
            at: timestamp,
            check,
            detail,
        });
        while self.records.len() > MAX_CHECK_RECORDS {
            let _dropped = self.records.pop_back();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObservedSelfCheck {
    pub claude_login: CheckState<ClaudeLoginProblem>,
    pub ai_environment: CheckState<AiEnvironmentProblem>,
    pub order_prerequisite: CheckState<OrderPrerequisiteProblem>,
}

#[derive(Clone, Default)]
pub struct SelfCheckBoard {
    inner: Arc<RwLock<BoardInner>>,
    clock: Option<Arc<dyn Clock>>,
    events: Option<Arc<EventBus>>,
}

impl fmt::Debug for SelfCheckBoard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SelfCheckBoard")
    }
}

const fn env_detail(problem: AiEnvironmentProblem) -> UiCheckDetail {
    match problem {
        AiEnvironmentProblem::Tools => UiCheckDetail::AiEnvTools,
        AiEnvironmentProblem::McpServers => UiCheckDetail::AiEnvMcpServers,
        AiEnvironmentProblem::Plugins => UiCheckDetail::AiEnvPlugins,
        AiEnvironmentProblem::Skills => UiCheckDetail::AiEnvSkills,
        AiEnvironmentProblem::SlashCommands => UiCheckDetail::AiEnvSlashCommands,
        AiEnvironmentProblem::PermissionMode => UiCheckDetail::AiEnvPermissionMode,
        AiEnvironmentProblem::ApiKeySource => UiCheckDetail::AiEnvApiKeySource,
        AiEnvironmentProblem::CliVersion => UiCheckDetail::AiEnvCliVersion,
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

const fn order_detail(problem: OrderPrerequisiteProblem) -> UiCheckDetail {
    match problem {
        OrderPrerequisiteProblem::RiskNotice => UiCheckDetail::OrderRiskNotice,
        OrderPrerequisiteProblem::ExchangeIntegration => UiCheckDetail::OrderExchangeSetting,
        OrderPrerequisiteProblem::DollarBuyingPower => UiCheckDetail::OrderDollarShortage,
    }
}

const fn toss_detail(state: TossConnectionState) -> UiCheckDetail {
    match state {
        TossConnectionState::Connected => UiCheckDetail::Healthy,
        TossConnectionState::NeedsKeys => UiCheckDetail::TossNeedsKeys,
        TossConnectionState::InvalidKey => UiCheckDetail::TossKeyInvalid,
        TossConnectionState::Forbidden => UiCheckDetail::TossKeyPermission,
        TossConnectionState::AccountNotFound => UiCheckDetail::TossAccountMissing,
        TossConnectionState::IpNotAllowed => UiCheckDetail::IpNotAllowed,
        TossConnectionState::KeyInUse => UiCheckDetail::TossKeyShared,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProviderRuntimeState {
    Ready,
    Unavailable(Option<UiAiRuntimeProblem>),
}

const fn provider_runtime_state(
    provider: AiProviderKind,
    claude_install: ClaudeInstall,
    health: ProviderHealth,
) -> ProviderRuntimeState {
    match provider {
        AiProviderKind::Claude => match claude_install {
            ClaudeInstall::Missing => ProviderRuntimeState::Unavailable(None),
            ClaudeInstall::Installed => match (health.login, health.environment) {
                (CheckState::Problem(ClaudeLoginProblem::LoginRequired), _) => {
                    ProviderRuntimeState::Unavailable(Some(UiAiRuntimeProblem::ClaudeSignedOut))
                }
                (_, CheckState::Problem(problem)) => {
                    ProviderRuntimeState::Unavailable(Some(env_runtime_problem(problem)))
                }
                _ => ProviderRuntimeState::Ready,
            },
        },
        AiProviderKind::Codex | AiProviderKind::Antigravity => {
            match (health.login, health.environment) {
                (CheckState::Problem(ClaudeLoginProblem::LoginRequired), _) => {
                    ProviderRuntimeState::Unavailable(Some(UiAiRuntimeProblem::ApiKeySource))
                }
                (_, CheckState::Problem(problem)) => {
                    ProviderRuntimeState::Unavailable(Some(env_runtime_problem(problem)))
                }
                _ => ProviderRuntimeState::Ready,
            }
        }
    }
}

fn resolve_runtime_state(
    inner: &BoardInner,
    claude: ClaudeInstall,
    active: ActiveProviders,
) -> (UiAiRuntime, Option<UiAiRuntimeProblem>) {
    let mut first_problem: Option<Option<UiAiRuntimeProblem>> = None;
    for provider in active.selected() {
        match provider_runtime_state(provider, claude, inner.provider(provider)) {
            ProviderRuntimeState::Ready => return (UiAiRuntime::Ready, None),
            ProviderRuntimeState::Unavailable(problem) => {
                let _kept = first_problem.get_or_insert(problem);
            }
        }
    }
    match first_problem {
        Some(problem) => (UiAiRuntime::Missing, problem),
        None => (UiAiRuntime::Ready, None),
    }
}

fn apply_isolation_passed(
    inner: &mut BoardInner,
    provider: AiProviderKind,
    at: Option<Timestamp>,
) -> StateChange {
    let slot = Some(ProviderSlot::of(provider));
    let before = inner.provider(provider);
    let change = if before.login == CheckState::Healthy && before.environment == CheckState::Healthy
    {
        StateChange::Unchanged
    } else {
        StateChange::Changed
    };
    let entry = inner.provider_mut(provider);
    entry.login = CheckState::Healthy;
    entry.environment = CheckState::Healthy;
    if before.login != CheckState::Healthy {
        inner.push_if_changed(UiCheckKind::ClaudeLogin, slot, UiCheckDetail::Healthy, at);
    }
    inner.push_if_changed(UiCheckKind::AiEnvironment, slot, UiCheckDetail::Healthy, at);
    change
}

fn apply_isolation_rejected(
    inner: &mut BoardInner,
    provider: AiProviderKind,
    observation: AiCheckObservation,
    at: Option<Timestamp>,
) -> StateChange {
    let slot = Some(ProviderSlot::of(provider));
    match observation {
        AiCheckObservation::Install(_) => {
            match provider {
                AiProviderKind::Claude => inner.push_if_changed(
                    UiCheckKind::ClaudeInstall,
                    slot,
                    UiCheckDetail::ClaudeMissing,
                    at,
                ),
                AiProviderKind::Codex | AiProviderKind::Antigravity => inner.push_if_changed(
                    UiCheckKind::AiEnvironment,
                    slot,
                    UiCheckDetail::AiEnvCliVersion,
                    at,
                ),
            }
            StateChange::Unchanged
        }
        AiCheckObservation::Login(problem) => {
            let next = CheckState::Problem(problem);
            let entry = inner.provider_mut(provider);
            let change = if entry.login == next {
                StateChange::Unchanged
            } else {
                StateChange::Changed
            };
            entry.login = next;
            let detail = match provider {
                AiProviderKind::Claude => UiCheckDetail::ClaudeSignedOut,
                AiProviderKind::Codex | AiProviderKind::Antigravity => {
                    UiCheckDetail::AiEnvApiKeySource
                }
            };
            inner.push_if_changed(UiCheckKind::ClaudeLogin, slot, detail, at);
            change
        }
        AiCheckObservation::Environment(problem) => {
            let next = CheckState::Problem(problem);
            let entry = inner.provider_mut(provider);
            let change = if entry.environment == next {
                StateChange::Unchanged
            } else {
                StateChange::Changed
            };
            entry.environment = next;
            inner.push_if_changed(UiCheckKind::AiEnvironment, slot, env_detail(problem), at);
            change
        }
    }
}

impl SelfCheckBoard {
    #[must_use]
    pub fn new(clock: Arc<dyn Clock>, events: Arc<EventBus>) -> Self {
        Self {
            inner: Arc::new(RwLock::new(BoardInner::default())),
            clock: Some(clock),
            events: Some(events),
        }
    }

    fn now(&self) -> Option<Timestamp> {
        self.clock.as_ref().map(|clock| clock.now())
    }

    fn notify(&self, change: StateChange) {
        if change == StateChange::Changed
            && let Some(events) = self.events.as_ref()
        {
            let _delivered = events.publish(DomainEvent::SelfCheckChanged);
        }
    }

    fn write_inner<T>(&self, edit: impl FnOnce(&mut BoardInner) -> T) -> T {
        let mut guard = match self.inner.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        edit(&mut guard)
    }

    fn read_inner<T>(&self, read: impl FnOnce(&BoardInner) -> T) -> T {
        let guard = match self.inner.read() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        read(&guard)
    }

    pub fn observe_isolation(&self, provider: AiProviderKind, check: IsolationCheck) {
        let at = self.now();
        let change = self.write_inner(|inner| match check {
            IsolationCheck::Passed => apply_isolation_passed(inner, provider, at),
            IsolationCheck::Rejected(failure) => {
                apply_isolation_rejected(inner, provider, isolation_check_observation(failure), at)
            }
        });
        self.notify(change);
    }

    pub fn observe_order_prerequisite(&self, problem: OrderPrerequisiteProblem) {
        let at = self.now();
        let change = self.write_inner(|inner| {
            let next = CheckState::Problem(problem);
            let change = if inner.order_prerequisite == next {
                StateChange::Unchanged
            } else {
                StateChange::Changed
            };
            inner.order_prerequisite = next;
            inner.push_if_changed(
                UiCheckKind::OrderPrerequisite,
                None,
                order_detail(problem),
                at,
            );
            change
        });
        self.notify(change);
    }

    pub fn clear_order_prerequisite(&self) {
        let at = self.now();
        let change = self.write_inner(|inner| {
            if inner.order_prerequisite == CheckState::Healthy {
                return StateChange::Unchanged;
            }
            inner.order_prerequisite = CheckState::Healthy;
            inner.push_if_changed(
                UiCheckKind::OrderPrerequisite,
                None,
                UiCheckDetail::Healthy,
                at,
            );
            StateChange::Changed
        });
        self.notify(change);
    }

    pub fn record_toss_connection(&self, state: Option<TossConnectionState>) {
        let Some(observed) = state else {
            return;
        };
        let at = self.now();
        self.write_inner(|inner| {
            inner.push_if_changed(UiCheckKind::TossConnection, None, toss_detail(observed), at);
        });
    }

    pub fn record_claude_install(&self, install: ClaudeInstall) {
        let at = self.now();
        let detail = match install {
            ClaudeInstall::Installed => UiCheckDetail::Healthy,
            ClaudeInstall::Missing => UiCheckDetail::ClaudeMissing,
        };
        self.write_inner(|inner| {
            inner.push_if_changed(UiCheckKind::ClaudeInstall, None, detail, at);
        });
    }

    pub fn record_ai_limit(&self, limit: AiLimit) {
        let at = self.now();
        let detail = match limit {
            AiLimit::Available => UiCheckDetail::Healthy,
            AiLimit::Waiting(_) => UiCheckDetail::AiLimitWaiting,
        };
        self.write_inner(|inner| {
            inner.push_if_changed(UiCheckKind::AiLimit, None, detail, at);
        });
    }

    pub fn record_web_model(&self, check: WebModelCheck) {
        let detail = match check {
            WebModelCheck::Blocked => UiCheckDetail::WebModelBlocked,
            WebModelCheck::Retrying(_) => UiCheckDetail::WebModelRetrying,
            WebModelCheck::Verified => UiCheckDetail::Healthy,
            WebModelCheck::Unchecked | WebModelCheck::Checking => return,
        };
        let at = self.now();
        self.write_inner(|inner| {
            inner.push_if_changed(UiCheckKind::WebModel, None, detail, at);
        });
    }

    pub fn record_order_reconciliation(
        &self,
        observed: &crate::order_tracking::ObservedReconciliation,
    ) {
        let detail = match observed {
            crate::order_tracking::ObservedReconciliation::Checked(report) => match report.status()
            {
                domain::ReconciliationStatus::Consistent => UiCheckDetail::Healthy,
                domain::ReconciliationStatus::Mismatched => {
                    UiCheckDetail::OrderReconciliationMismatched
                }
                domain::ReconciliationStatus::Incomplete => {
                    UiCheckDetail::OrderReconciliationIncomplete
                }
            },
            crate::order_tracking::ObservedReconciliation::Failed { .. } => {
                UiCheckDetail::OrderReconciliationFailed
            }
        };
        let at = self.now();
        let changed = self.write_inner(|inner| {
            let previous = inner
                .last_detail
                .get(&(UiCheckKind::OrderReconciliation, None))
                .copied();
            inner.push_if_changed(UiCheckKind::OrderReconciliation, None, detail, at);
            if previous == Some(detail) {
                StateChange::Unchanged
            } else {
                StateChange::Changed
            }
        });
        self.notify(changed);
    }

    #[must_use]
    pub fn observed(&self) -> ObservedSelfCheck {
        self.observed_for(ActiveProviders::all())
    }

    #[must_use]
    pub fn observed_for(&self, active: ActiveProviders) -> ObservedSelfCheck {
        self.read_inner(|inner| {
            let claude_login = match active.presence(AiProviderKind::Claude) {
                ProviderPresence::Active => inner.claude.login,
                ProviderPresence::Idle => CheckState::Healthy,
            };
            let ai_environment = active
                .selected()
                .into_iter()
                .find_map(|provider| match inner.provider(provider).environment {
                    CheckState::Problem(problem) => Some(CheckState::Problem(problem)),
                    CheckState::Healthy
                    | CheckState::Waiting(_)
                    | CheckState::Bug(_)
                    | CheckState::NoData(_) => None,
                })
                .unwrap_or(CheckState::Healthy);
            ObservedSelfCheck {
                claude_login,
                ai_environment,
                order_prerequisite: inner.order_prerequisite,
            }
        })
    }

    #[must_use]
    pub fn runtime_state_for(
        &self,
        claude: ClaudeInstall,
        active: ActiveProviders,
    ) -> (UiAiRuntime, Option<UiAiRuntimeProblem>) {
        self.read_inner(|inner| resolve_runtime_state(inner, claude, active))
    }

    #[must_use]
    pub fn last_toss_detail(&self) -> Option<UiCheckDetail> {
        self.read_inner(|inner| {
            inner
                .last_detail
                .get(&(UiCheckKind::TossConnection, None))
                .copied()
        })
    }

    #[must_use]
    pub fn records(&self) -> Vec<UiCheckRecord> {
        self.read_inner(|inner| {
            inner
                .records
                .iter()
                .filter_map(|entry| {
                    Some(UiCheckRecord {
                        id: format!("check-{}", entry.sequence),
                        at: kst_iso(entry.at)?,
                        check: entry.check,
                        detail: entry.detail,
                    })
                })
                .collect()
        })
    }
}
