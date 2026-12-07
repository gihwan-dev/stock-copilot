use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::sync::{Arc, RwLock};

use application::{
    AiCheckObservation, AiEnvironmentProblem, CheckState, ClaudeLoginProblem, Clock, EventBus,
    IsolationCheck, OrderPrerequisiteProblem, isolation_check_observation,
};
use domain::{DomainEvent, Timestamp};
use serde::Serialize;
use specta::Type;

use super::super::briefing::kst_iso;
use super::{AiLimit, ClaudeInstall};
use crate::ai_runtime::WebModelCheck;
use crate::toss_link::TossConnectionState;

const MAX_CHECK_RECORDS: usize = 50;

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

#[derive(Debug)]
struct BoardInner {
    claude_login: CheckState<ClaudeLoginProblem>,
    ai_environment: CheckState<AiEnvironmentProblem>,
    order_prerequisite: CheckState<OrderPrerequisiteProblem>,
    last_detail: BTreeMap<UiCheckKind, UiCheckDetail>,
    next_sequence: u64,
    records: VecDeque<StoredRecord>,
}

impl Default for BoardInner {
    fn default() -> Self {
        Self {
            claude_login: CheckState::Healthy,
            ai_environment: CheckState::Healthy,
            order_prerequisite: CheckState::Healthy,
            last_detail: BTreeMap::new(),
            next_sequence: 1_u64,
            records: VecDeque::new(),
        }
    }
}

impl BoardInner {
    fn push_if_changed(
        &mut self,
        check: UiCheckKind,
        detail: UiCheckDetail,
        at: Option<Timestamp>,
    ) {
        if self.last_detail.get(&check) == Some(&detail) {
            return;
        }
        let _previous = self.last_detail.insert(check, detail);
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

    pub fn observe_isolation(&self, check: IsolationCheck) {
        let at = self.now();
        let change = self.write_inner(|inner| match check {
            IsolationCheck::Passed => {
                let change = if inner.claude_login == CheckState::Healthy
                    && inner.ai_environment == CheckState::Healthy
                {
                    StateChange::Unchanged
                } else {
                    StateChange::Changed
                };
                if inner.claude_login != CheckState::Healthy {
                    inner.claude_login = CheckState::Healthy;
                    inner.push_if_changed(UiCheckKind::ClaudeLogin, UiCheckDetail::Healthy, at);
                }
                inner.ai_environment = CheckState::Healthy;
                inner.push_if_changed(UiCheckKind::AiEnvironment, UiCheckDetail::Healthy, at);
                change
            }
            IsolationCheck::Rejected(failure) => match isolation_check_observation(failure) {
                AiCheckObservation::Install(_) => {
                    inner.push_if_changed(
                        UiCheckKind::ClaudeInstall,
                        UiCheckDetail::ClaudeMissing,
                        at,
                    );
                    StateChange::Unchanged
                }
                AiCheckObservation::Login(problem) => {
                    let next = CheckState::Problem(problem);
                    let change = if inner.claude_login == next {
                        StateChange::Unchanged
                    } else {
                        StateChange::Changed
                    };
                    inner.claude_login = next;
                    inner.push_if_changed(
                        UiCheckKind::ClaudeLogin,
                        UiCheckDetail::ClaudeSignedOut,
                        at,
                    );
                    change
                }
                AiCheckObservation::Environment(problem) => {
                    let next = CheckState::Problem(problem);
                    let change = if inner.ai_environment == next {
                        StateChange::Unchanged
                    } else {
                        StateChange::Changed
                    };
                    inner.ai_environment = next;
                    inner.push_if_changed(UiCheckKind::AiEnvironment, env_detail(problem), at);
                    change
                }
            },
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
            inner.push_if_changed(UiCheckKind::OrderPrerequisite, order_detail(problem), at);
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
            inner.push_if_changed(UiCheckKind::OrderPrerequisite, UiCheckDetail::Healthy, at);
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
            inner.push_if_changed(UiCheckKind::TossConnection, toss_detail(observed), at);
        });
    }

    pub fn record_claude_install(&self, install: ClaudeInstall) {
        let at = self.now();
        let detail = match install {
            ClaudeInstall::Installed => UiCheckDetail::Healthy,
            ClaudeInstall::Missing => UiCheckDetail::ClaudeMissing,
        };
        self.write_inner(|inner| {
            inner.push_if_changed(UiCheckKind::ClaudeInstall, detail, at);
        });
    }

    pub fn record_ai_limit(&self, limit: AiLimit) {
        let at = self.now();
        let detail = match limit {
            AiLimit::Available => UiCheckDetail::Healthy,
            AiLimit::Waiting(_) => UiCheckDetail::AiLimitWaiting,
        };
        self.write_inner(|inner| {
            inner.push_if_changed(UiCheckKind::AiLimit, detail, at);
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
            inner.push_if_changed(UiCheckKind::WebModel, detail, at);
        });
    }

    #[must_use]
    pub fn observed(&self) -> ObservedSelfCheck {
        self.read_inner(|inner| ObservedSelfCheck {
            claude_login: inner.claude_login,
            ai_environment: inner.ai_environment,
            order_prerequisite: inner.order_prerequisite,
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
