use std::fs;
use std::path::Path;
use std::sync::{Arc, RwLock};

use approval_command::execute::ApprovalCommandError;
use approval_command::execute::{ApprovalCommandOutcome, ApprovalCommandRejection};
use approval_command::prepare::PrepareRejection;
use approval_command::service::OrderApprovalHandler;
use domain::ProposalId;
use std::future::Future;
use std::pin::Pin;
use tauri::test::{mock_builder, mock_context, noop_assets};

use serde_json::json;

use super::{
    OrderApprovalArgsError, OrderApprovalReason, OrderApprovalRequest, OrderApprovalResponse,
    OrderApprovalRuntime, OrderApprovalStatus, parse_order_approval_args, request_order_approval,
};

struct RecordingHandler {
    calls: RwLock<Vec<ProposalId>>,
    outcome: ApprovalCommandOutcome,
}

impl RecordingHandler {
    fn new(outcome: ApprovalCommandOutcome) -> Self {
        Self {
            calls: RwLock::new(Vec::new()),
            outcome,
        }
    }

    fn calls(&self) -> Vec<ProposalId> {
        match self.calls.read() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }
}

impl OrderApprovalHandler for RecordingHandler {
    fn request_order_approval<'a>(
        &'a self,
        proposal_id: &'a ProposalId,
    ) -> Pin<
        Box<dyn Future<Output = Result<ApprovalCommandOutcome, ApprovalCommandError>> + Send + 'a>,
    > {
        match self.calls.write() {
            Ok(mut guard) => guard.push(proposal_id.clone()),
            Err(poisoned) => poisoned.into_inner().push(proposal_id.clone()),
        }
        let outcome = self.outcome.clone();
        Box::pin(async move { Ok(outcome) })
    }
}

fn request(id: &str) -> OrderApprovalRequest {
    OrderApprovalRequest {
        proposal_id: String::from(id),
    }
}

#[test]
fn request_accepts_only_proposal_id() {
    assert_eq!(
        serde_json::from_str::<OrderApprovalRequest>(r#"{"proposal_id":"prop-0001"}"#)
            .expect("정상 요청"),
        request("prop-0001")
    );
    for input in [
        r#"{"proposal_id":"prop-0001","quantity":"10"}"#,
        r#"{"proposal_id":"prop-0001","price":"70000"}"#,
        r#"{"proposal_id":"prop-0001","approved":true}"#,
        r#"{"proposal_id":"prop-0001","side":"buy"}"#,
        r#"{"proposalId":"prop-0001"}"#,
        "{}",
    ] {
        assert!(
            serde_json::from_str::<OrderApprovalRequest>(input).is_err(),
            "거부돼야 할 입력: {input}"
        );
    }
}

#[test]
fn command_without_runtime_reports_unavailable() {
    let app = mock_builder()
        .build(mock_context(noop_assets()))
        .expect("mock app");
    let response = tauri::async_runtime::block_on(request_order_approval(
        app.handle().clone(),
        request("prop-0001"),
    ))
    .expect("응답");
    assert_eq!(
        response,
        OrderApprovalResponse {
            status: OrderApprovalStatus::Unavailable,
            reason: OrderApprovalReason::SwitchOff,
        }
    );
}

#[test]
fn command_passes_only_the_proposal_id_to_the_handler() {
    let handler = Arc::new(RecordingHandler::new(ApprovalCommandOutcome::Rejected(
        ApprovalCommandRejection::PresenceDenied,
    )));
    let shared: Arc<dyn OrderApprovalHandler> = Arc::<RecordingHandler>::clone(&handler);
    let app = mock_builder()
        .manage(OrderApprovalRuntime::new(shared))
        .build(mock_context(noop_assets()))
        .expect("mock app");
    let response = tauri::async_runtime::block_on(request_order_approval(
        app.handle().clone(),
        request("prop-0001"),
    ))
    .expect("응답");
    assert_eq!(
        response,
        OrderApprovalResponse {
            status: OrderApprovalStatus::Rejected,
            reason: OrderApprovalReason::PresenceDenied,
        }
    );
    assert_eq!(handler.calls().len(), 1);
    let path = Path::new("ipc/responses/request_order_approval.json");
    let mut actual = serde_json::to_string_pretty(&response).expect("직렬화");
    actual.push('\n');
    let recorded = fs::read_to_string(path).expect("기록된 응답");
    assert_eq!(recorded, actual, "응답 스냅샷 불일치");
}

#[test]
fn invalid_proposal_id_is_rejected_without_calling_the_handler() {
    let handler = Arc::new(RecordingHandler::new(ApprovalCommandOutcome::Rejected(
        ApprovalCommandRejection::Prepare(PrepareRejection::ProposalNotFound),
    )));
    let shared: Arc<dyn OrderApprovalHandler> = Arc::<RecordingHandler>::clone(&handler);
    let runtime = OrderApprovalRuntime::new(shared);
    let response = tauri::async_runtime::block_on(runtime.request(&request(""))).expect("응답");
    assert_eq!(response.status, OrderApprovalStatus::Rejected);
    assert_eq!(response.reason, OrderApprovalReason::ProposalUnavailable);
    assert_eq!(handler.calls(), Vec::<ProposalId>::new());
}

#[test]
fn rejections_map_to_reasons() {
    let cases = [
        (
            ApprovalCommandRejection::OrdersDisabled,
            OrderApprovalReason::SwitchOff,
        ),
        (
            ApprovalCommandRejection::Prepare(PrepareRejection::OrdersDisabled),
            OrderApprovalReason::SwitchOff,
        ),
        (
            ApprovalCommandRejection::Prepare(PrepareRejection::DialogInProgress),
            OrderApprovalReason::DialogInProgress,
        ),
        (
            ApprovalCommandRejection::AlreadyConsumed,
            OrderApprovalReason::AlreadyConsumed,
        ),
        (
            ApprovalCommandRejection::Prepare(PrepareRejection::MarketClosed),
            OrderApprovalReason::MarketClosed,
        ),
    ];
    for (rejection, reason) in cases {
        let mapped = super::map_outcome(&ApprovalCommandOutcome::Rejected(rejection));
        assert_eq!(mapped.status, OrderApprovalStatus::Rejected);
        assert_eq!(mapped.reason, reason);
    }
}

#[test]
fn only_the_proposal_id_is_accepted() {
    let parsed = parse_order_approval_args(json!({"proposalId": "proposal-1"})).expect("제안 ID");
    assert_eq!(parsed.as_client_order_id().as_str(), "proposal-1");
}

#[test]
fn any_other_field_is_rejected_at_deserialization() {
    for extra in [
        json!({"proposalId": "proposal-1", "quantity": "10"}),
        json!({"proposalId": "proposal-1", "price": "70000"}),
        json!({"proposalId": "proposal-1", "side": "buy"}),
        json!({"proposalId": "proposal-1", "approved": true}),
        json!({"quantity": "10"}),
        json!({}),
        json!("proposal-1"),
    ] {
        assert_eq!(
            parse_order_approval_args(extra),
            Err(OrderApprovalArgsError::Malformed)
        );
    }
}

#[test]
fn malformed_proposal_ids_are_rejected() {
    for bad in ["", "has space", "../../etc", &"a".repeat(37)] {
        assert_eq!(
            parse_order_approval_args(json!({"proposalId": bad})),
            Err(OrderApprovalArgsError::InvalidProposalId)
        );
    }
}

#[derive(Debug, PartialEq, Eq)]
enum PrerequisiteEvent {
    Rejected(String, approval_command::ports::BrokerOrderRejectionReason),
    Cleared,
}

#[derive(Default)]
struct RecordingPrerequisiteObserver(RwLock<Vec<PrerequisiteEvent>>);

impl super::OrderPrerequisiteObserver for RecordingPrerequisiteObserver {
    fn on_broker_rejected(
        &self,
        proposal: ProposalId,
        reason: approval_command::ports::BrokerOrderRejectionReason,
    ) -> super::super::state::BoxFuture<'_, ()> {
        self.0
            .write()
            .expect("lock")
            .push(PrerequisiteEvent::Rejected(
                proposal.as_client_order_id().as_str().to_owned(),
                reason,
            ));
        Box::pin(std::future::ready(()))
    }

    fn on_cleared(&self) -> super::super::state::BoxFuture<'_, ()> {
        self.0
            .write()
            .expect("lock")
            .push(PrerequisiteEvent::Cleared);
        Box::pin(std::future::ready(()))
    }
}

struct QueueApprovalHandler(
    RwLock<std::collections::VecDeque<Result<ApprovalCommandOutcome, ApprovalCommandError>>>,
);

impl OrderApprovalHandler for QueueApprovalHandler {
    fn request_order_approval<'a>(
        &'a self,
        _proposal_id: &'a ProposalId,
    ) -> Pin<
        Box<dyn Future<Output = Result<ApprovalCommandOutcome, ApprovalCommandError>> + Send + 'a>,
    > {
        let reply = self
            .0
            .write()
            .expect("lock")
            .pop_front()
            .expect("scripted outcome");
        Box::pin(std::future::ready(reply))
    }
}

#[test]
fn prerequisite_observer_records_broker_rejections_and_clears_on_submit_or_switch_off() {
    let client_order_id = domain::ClientOrderId::try_new("proposal-prereq-1").expect("id");
    let order_id = domain::BrokerOrderId::try_new("ord-1").expect("order id");
    let handler = Arc::new(QueueApprovalHandler(RwLock::new(
        std::collections::VecDeque::from([
            Ok(ApprovalCommandOutcome::BrokerRejected {
                client_order_id: client_order_id.clone(),
                reason: approval_command::ports::BrokerOrderRejectionReason::PrerequisiteRequired,
                audit_status: approval_command::execute::SubmissionAuditStatus::Recorded,
                delivery: application::DeliveryReport::default(),
            }),
            Ok(ApprovalCommandOutcome::Submitted {
                client_order_id: client_order_id.clone(),
                broker_order_id: order_id,
                audit_status: approval_command::execute::SubmissionAuditStatus::Recorded,
                delivery: application::DeliveryReport::default(),
            }),
            Ok(ApprovalCommandOutcome::BrokerRejected {
                client_order_id,
                reason:
                    approval_command::ports::BrokerOrderRejectionReason::InvestorExchangeNotIntegrated,
                audit_status: approval_command::execute::SubmissionAuditStatus::Recorded,
                delivery: application::DeliveryReport::default(),
            }),
            Ok(ApprovalCommandOutcome::Rejected(
                ApprovalCommandRejection::OrdersDisabled,
            )),
        ]),
    )));
    let observer = Arc::new(RecordingPrerequisiteObserver::default());
    let runtime =
        OrderApprovalRuntime::new(handler)
            .with_prerequisite_observer(Arc::<RecordingPrerequisiteObserver>::clone(&observer));
    let request = OrderApprovalRequest {
        proposal_id: String::from("proposal-prereq-1"),
    };
    tauri::async_runtime::block_on(async {
        for _step in 0_u8..4_u8 {
            let _response = runtime.request(&request).await.expect("request");
        }
    });
    assert_eq!(
        *observer.0.read().expect("lock"),
        vec![
            PrerequisiteEvent::Rejected(
                String::from("proposal-prereq-1"),
                approval_command::ports::BrokerOrderRejectionReason::PrerequisiteRequired,
            ),
            PrerequisiteEvent::Cleared,
            PrerequisiteEvent::Rejected(
                String::from("proposal-prereq-1"),
                approval_command::ports::BrokerOrderRejectionReason::InvestorExchangeNotIntegrated,
            ),
            PrerequisiteEvent::Cleared,
        ]
    );
}
