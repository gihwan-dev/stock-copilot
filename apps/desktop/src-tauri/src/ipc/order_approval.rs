use std::fmt;
use std::sync::Arc;

use application::ClassifiedError;
use approval_command::execute::{
    ApprovalCommandError, ApprovalCommandOutcome, ApprovalCommandRejection,
};
use approval_command::ports::BrokerOrderRejectionReason;
use approval_command::prepare::{PrepareError, PrepareRejection};
use approval_command::service::OrderApprovalHandler;
use domain::{ClientOrderId, ProposalId};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, Runtime};

use super::error::{IpcError, IpcErrorKind};
use super::state::BoxFuture;

pub trait SubmittedProposalFollowUp: Send + Sync {
    fn submitted(&self, proposal: ProposalId) -> BoxFuture<'_, ()>;
}

pub trait OrderPrerequisiteObserver: Send + Sync {
    fn on_broker_rejected(
        &self,
        proposal: ProposalId,
        reason: BrokerOrderRejectionReason,
    ) -> BoxFuture<'_, ()>;
    fn on_cleared(&self) -> BoxFuture<'_, ()>;
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct OrderApprovalRequest {
    pub proposal_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum OrderApprovalStatus {
    #[serde(rename = "submitted")]
    Submitted,
    #[serde(rename = "rejected")]
    Rejected,
    #[serde(rename = "broker-rejected")]
    BrokerRejected,
    #[serde(rename = "outcome-unknown")]
    OutcomeUnknown,
    #[serde(rename = "unavailable")]
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum OrderApprovalReason {
    #[serde(rename = "none")]
    None,
    #[serde(rename = "presence-denied")]
    PresenceDenied,
    #[serde(rename = "switch-off")]
    SwitchOff,
    #[serde(rename = "hourly-limit")]
    HourlyLimit,
    #[serde(rename = "dialog-in-progress")]
    DialogInProgress,
    #[serde(rename = "cooldown")]
    Cooldown,
    #[serde(rename = "already-consumed")]
    AlreadyConsumed,
    #[serde(rename = "proposal-unavailable")]
    ProposalUnavailable,
    #[serde(rename = "market-closed")]
    MarketClosed,
    #[serde(rename = "conditions-changed")]
    ConditionsChanged,
    #[serde(rename = "high-value-rejected")]
    HighValueRejected,
    #[serde(rename = "symbol-frozen")]
    SymbolFrozen,
    #[serde(rename = "other")]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub struct OrderApprovalResponse {
    pub status: OrderApprovalStatus,
    pub reason: OrderApprovalReason,
}

mod completion;
pub use completion::SubmissionCompletion;

#[derive(Clone)]
pub struct OrderApprovalRuntime {
    journal: Option<Arc<crate::order_tracking::OrderSubmissionJournal>>,
    handler: Arc<dyn OrderApprovalHandler>,
    completion: SubmissionCompletion,
}

impl fmt::Debug for OrderApprovalRuntime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("OrderApprovalRuntime(<redacted>)")
    }
}

impl OrderApprovalRuntime {
    #[must_use]
    pub fn new(handler: Arc<dyn OrderApprovalHandler>) -> Self {
        Self {
            journal: None,
            handler,
            completion: SubmissionCompletion::default(),
        }
    }

    #[must_use]
    pub fn with_journal(
        mut self,
        journal: Arc<crate::order_tracking::OrderSubmissionJournal>,
    ) -> Self {
        self.journal = Some(journal);
        self
    }

    #[must_use]
    pub fn with_follow_up(mut self, follow_up: Arc<dyn SubmittedProposalFollowUp>) -> Self {
        self.completion.follow_up = Some(follow_up);
        self
    }
    #[must_use]
    pub fn with_prerequisite_observer(
        mut self,
        observer: Arc<dyn OrderPrerequisiteObserver>,
    ) -> Self {
        self.completion.prerequisites = Some(observer);
        self
    }

    #[must_use]
    pub fn with_completion(self, completion: SubmissionCompletion) -> Self {
        Self { completion, ..self }
    }

    async fn notify_prerequisites(
        &self,
        proposal_id: ProposalId,
        outcome: &ApprovalCommandOutcome,
    ) {
        let Some(observer) = self.completion.prerequisites.as_ref() else {
            return;
        };
        match outcome {
            ApprovalCommandOutcome::BrokerRejected { reason, .. } => {
                observer.on_broker_rejected(proposal_id, *reason).await;
            }
            ApprovalCommandOutcome::OutcomeUnknown { .. }
            | ApprovalCommandOutcome::Rejected(
                ApprovalCommandRejection::OrdersDisabled
                | ApprovalCommandRejection::Prepare(PrepareRejection::OrdersDisabled),
            ) => {
                observer.on_cleared().await;
            }
            ApprovalCommandOutcome::Submitted { .. } | ApprovalCommandOutcome::Rejected(_) => {}
        }
    }

    async fn retry<S: application::SettingsRepository>(
        &self,
        settings: Option<&S>,
        request: &OrderApprovalRequest,
    ) -> Result<OrderApprovalResponse, IpcError> {
        use approval_command::unknown::UnknownRetryOutcome;
        let unknown = response(
            OrderApprovalStatus::OutcomeUnknown,
            OrderApprovalReason::None,
        );
        let id = ClientOrderId::try_new(&request.proposal_id).map_err(|_invalid| IpcError {
            kind: IpcErrorKind::UserFixable,
        })?;
        let proposal = ProposalId::new(id.clone());
        let _guard = match &self.journal {
            Some(journal) => Some(journal.settlement().await),
            None => None,
        };
        if retry_permission(settings).await != Some(domain::OrderPermission::Enabled) {
            return Ok(response(
                OrderApprovalStatus::Rejected,
                OrderApprovalReason::SwitchOff,
            ));
        }
        let Some(journal) = &self.journal else {
            return Ok(unknown);
        };
        if !journal.freeze().pending().contains(&id) {
            return Ok(self.settled_retry(journal, proposal, unknown).await);
        }
        Ok(match self.handler.retry_unknown_order(&id).await {
            UnknownRetryOutcome::Resolved { .. } => {
                self.completion.submitted(proposal).await;
                response(OrderApprovalStatus::Submitted, OrderApprovalReason::None)
            }
            UnknownRetryOutcome::Rejected { reason, .. } => {
                if let Some(observer) = &self.completion.prerequisites {
                    observer.on_broker_rejected(proposal, reason).await;
                }
                response(
                    OrderApprovalStatus::BrokerRejected,
                    map_broker_rejection(reason),
                )
            }
            UnknownRetryOutcome::StillUnknown { .. }
            | UnknownRetryOutcome::WindowExpired
            | UnknownRetryOutcome::NotRetryable
            | UnknownRetryOutcome::ClockRollback => unknown,
        })
    }

    async fn settled_retry(
        &self,
        journal: &crate::order_tracking::OrderSubmissionJournal,
        proposal: ProposalId,
        unknown: OrderApprovalResponse,
    ) -> OrderApprovalResponse {
        match journal.outcome_of(proposal.as_client_order_id()) {
            Some(domain::LocalSubmissionResult::Accepted(_)) => {
                self.completion.submitted(proposal).await;
                response(OrderApprovalStatus::Submitted, OrderApprovalReason::None)
            }
            Some(domain::LocalSubmissionResult::Rejected) => response(
                OrderApprovalStatus::BrokerRejected,
                OrderApprovalReason::Other,
            ),
            Some(domain::LocalSubmissionResult::Unknown) | None => unknown,
        }
    }

    pub async fn request(
        &self,
        request: &OrderApprovalRequest,
    ) -> Result<OrderApprovalResponse, IpcError> {
        let Ok(client_order_id) = ClientOrderId::try_new(&request.proposal_id) else {
            return Ok(response(
                OrderApprovalStatus::Rejected,
                OrderApprovalReason::ProposalUnavailable,
            ));
        };
        let proposal_id = ProposalId::new(client_order_id);
        match self.handler.request_order_approval(&proposal_id).await {
            Ok(outcome) => {
                if let ApprovalCommandOutcome::Submitted { .. } = &outcome {
                    self.completion.submitted(proposal_id.clone()).await;
                }
                self.notify_prerequisites(proposal_id, &outcome).await;
                Ok(map_outcome(&outcome))
            }
            Err(error) => Err(map_error(&error)),
        }
    }
}

async fn retry_permission<S: application::SettingsRepository>(
    settings: Option<&S>,
) -> Option<domain::OrderPermission> {
    settings?
        .risk_settings()
        .await
        .ok()
        .flatten()
        .map(domain::RiskSettings::orders)
}

const fn response(
    status: OrderApprovalStatus,
    reason: OrderApprovalReason,
) -> OrderApprovalResponse {
    OrderApprovalResponse { status, reason }
}

fn map_outcome(outcome: &ApprovalCommandOutcome) -> OrderApprovalResponse {
    match outcome {
        ApprovalCommandOutcome::Rejected(rejection) => {
            response(OrderApprovalStatus::Rejected, map_rejection(rejection))
        }
        ApprovalCommandOutcome::Submitted { .. } => {
            response(OrderApprovalStatus::Submitted, OrderApprovalReason::None)
        }
        ApprovalCommandOutcome::BrokerRejected { reason, .. } => response(
            OrderApprovalStatus::BrokerRejected,
            map_broker_rejection(*reason),
        ),
        ApprovalCommandOutcome::OutcomeUnknown { .. } => response(
            OrderApprovalStatus::OutcomeUnknown,
            OrderApprovalReason::None,
        ),
    }
}

const fn map_broker_rejection(reason: BrokerOrderRejectionReason) -> OrderApprovalReason {
    match reason {
        BrokerOrderRejectionReason::ConfirmHighValueRequired => {
            OrderApprovalReason::HighValueRejected
        }
        BrokerOrderRejectionReason::InvalidRequest
        | BrokerOrderRejectionReason::AccountHeaderRequired
        | BrokerOrderRejectionReason::AuthenticationRequired
        | BrokerOrderRejectionReason::AccessForbidden
        | BrokerOrderRejectionReason::OppositePendingOrderExists
        | BrokerOrderRejectionReason::InsufficientBuyingPower
        | BrokerOrderRejectionReason::InsufficientSellableQuantity
        | BrokerOrderRejectionReason::OrderHoursClosed
        | BrokerOrderRejectionReason::StockRestricted
        | BrokerOrderRejectionReason::PriceOutOfRange
        | BrokerOrderRejectionReason::OrderTypeNotAllowed
        | BrokerOrderRejectionReason::PrerequisiteRequired
        | BrokerOrderRejectionReason::MarketNotSupportedForStock
        | BrokerOrderRejectionReason::InvestorExchangeNotIntegrated
        | BrokerOrderRejectionReason::AmountOrderOutsideRegularHours
        | BrokerOrderRejectionReason::FractionalQuantityOutsideRegularHours
        | BrokerOrderRejectionReason::AccountRestricted
        | BrokerOrderRejectionReason::MaxOrderAmountExceeded
        | BrokerOrderRejectionReason::IdempotencyKeyConflict
        | BrokerOrderRejectionReason::RateLimited
        | BrokerOrderRejectionReason::OtherRejected => OrderApprovalReason::Other,
    }
}

const fn map_rejection(rejection: &ApprovalCommandRejection) -> OrderApprovalReason {
    match rejection {
        ApprovalCommandRejection::Prepare(prepare) => map_prepare_rejection(prepare),
        ApprovalCommandRejection::PresenceDenied
        | ApprovalCommandRejection::PresenceUnavailable => OrderApprovalReason::PresenceDenied,
        ApprovalCommandRejection::OrdersDisabled => OrderApprovalReason::SwitchOff,
        ApprovalCommandRejection::HourlyLimitExceeded { .. } => OrderApprovalReason::HourlyLimit,
        ApprovalCommandRejection::AlreadyConsumed => OrderApprovalReason::AlreadyConsumed,
        ApprovalCommandRejection::PostPresenceConditionsChanged(_)
        | ApprovalCommandRejection::PostPresenceRecheckFailed(_) => {
            OrderApprovalReason::ConditionsChanged
        }
        ApprovalCommandRejection::SymbolFrozen => OrderApprovalReason::SymbolFrozen,
        ApprovalCommandRejection::ClockRollback | ApprovalCommandRejection::OrderKeyMismatch => {
            OrderApprovalReason::Other
        }
    }
}

const fn map_prepare_rejection(rejection: &PrepareRejection) -> OrderApprovalReason {
    match rejection {
        PrepareRejection::DialogInProgress => OrderApprovalReason::DialogInProgress,
        PrepareRejection::RejectionCooldown { .. } => OrderApprovalReason::Cooldown,
        PrepareRejection::OrdersDisabled => OrderApprovalReason::SwitchOff,
        PrepareRejection::HourlyLimitExceeded { .. } => OrderApprovalReason::HourlyLimit,
        PrepareRejection::AlreadyConsumed => OrderApprovalReason::AlreadyConsumed,
        PrepareRejection::ProposalNotFound
        | PrepareRejection::ProposalExpired
        | PrepareRejection::EstimatePriceOutOfRange => OrderApprovalReason::ProposalUnavailable,
        PrepareRejection::MarketClosed => OrderApprovalReason::MarketClosed,
        PrepareRejection::GateRejected(_)
        | PrepareRejection::ExecutionCheckFailed(_)
        | PrepareRejection::ObservationInvalid => OrderApprovalReason::ConditionsChanged,
        PrepareRejection::SymbolFrozen => OrderApprovalReason::SymbolFrozen,
        PrepareRejection::ClockRollback | PrepareRejection::SummaryFailed(_) => {
            OrderApprovalReason::Other
        }
    }
}

fn map_error(error: &ApprovalCommandError) -> IpcError {
    match error {
        ApprovalCommandError::Broker(port)
        | ApprovalCommandError::Prepare(PrepareError::Broker(port)) => IpcError::from(port.class()),
        ApprovalCommandError::Storage(system)
        | ApprovalCommandError::Prepare(PrepareError::Storage(system)) => {
            IpcError::from(system.class())
        }
        ApprovalCommandError::Gate(_) | ApprovalCommandError::Prepare(PrepareError::Gate(_)) => {
            IpcError {
                kind: IpcErrorKind::Retryable,
            }
        }
    }
}

pub async fn request_order_approval<R: Runtime>(
    app: AppHandle<R>,
    request: OrderApprovalRequest,
) -> Result<OrderApprovalResponse, IpcError> {
    let managed = app
        .try_state::<OrderApprovalRuntime>()
        .map(|state| state.inner().clone());
    match managed {
        Some(runtime) => runtime.request(&request).await,
        None => Ok(response(
            OrderApprovalStatus::Unavailable,
            OrderApprovalReason::SwitchOff,
        )),
    }
}

pub mod wire {
    use super::{
        AppHandle, Deserialize, IpcError, Manager, OrderApprovalReason, OrderApprovalRequest,
        OrderApprovalResponse, OrderApprovalRuntime, OrderApprovalStatus, Runtime, Type, response,
    };

    #[derive(Debug, Default, Deserialize, Type)]
    pub enum OrderApprovalAction {
        #[default]
        #[serde(rename = "approve")]
        Approve,
        #[serde(rename = "retry-unknown")]
        RetryUnknown,
    }

    #[derive(Debug, Deserialize, Type)]
    #[serde(deny_unknown_fields)]
    #[specta(skip_attr = "serde")]
    pub struct OrderApprovalInput {
        pub proposal_id: String,
        #[serde(default)]
        #[specta(optional)]
        pub action: OrderApprovalAction,
    }

    #[tauri::command]
    #[specta::specta]
    pub async fn request_order_approval<R: Runtime>(
        app: AppHandle<R>,
        request: OrderApprovalInput,
    ) -> Result<OrderApprovalResponse, IpcError> {
        let input = OrderApprovalRequest {
            proposal_id: request.proposal_id,
        };
        match request.action {
            OrderApprovalAction::Approve => super::request_order_approval(app, input).await,
            OrderApprovalAction::RetryUnknown => match app.try_state::<OrderApprovalRuntime>() {
                Some(runtime) => {
                    runtime
                        .retry(
                            app.try_state::<std::sync::Arc<store_sqlite::SqliteRepositories>>()
                                .as_ref()
                                .map(|repo| repo.inner().as_ref()),
                            &input,
                        )
                        .await
                }
                None => Ok(response(
                    OrderApprovalStatus::Unavailable,
                    OrderApprovalReason::SwitchOff,
                )),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RequestOrderApprovalArgs {
    pub proposal_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderApprovalArgsError {
    Malformed,
    InvalidProposalId,
}

pub fn parse_order_approval_args(
    raw: serde_json::Value,
) -> Result<ProposalId, OrderApprovalArgsError> {
    let args: RequestOrderApprovalArgs =
        serde_json::from_value(raw).map_err(|_error| OrderApprovalArgsError::Malformed)?;
    ClientOrderId::try_new(&args.proposal_id)
        .map(ProposalId::new)
        .map_err(|_error| OrderApprovalArgsError::InvalidProposalId)
}

#[cfg(test)]
mod follow_up_tests;
#[cfg(test)]
mod gate_error_tests;
#[cfg(test)]
mod retry_tests;
#[cfg(test)]
mod tests;
