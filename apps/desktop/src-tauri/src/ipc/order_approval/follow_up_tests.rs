use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, RwLock};

use application::DeliveryReport;
use approval_command::execute::{
    ApprovalCommandError, ApprovalCommandOutcome, ApprovalCommandRejection, SubmissionAuditStatus,
};
use approval_command::ports::{
    BrokerOrderRejectionReason, UnknownOrderCause, UnknownOrderRetryStatus,
};
use approval_command::service::OrderApprovalHandler;
use domain::{BrokerOrderId, ClientOrderId, ProposalId};

use super::{
    OrderApprovalRequest, OrderApprovalRuntime, OrderApprovalStatus, SubmittedProposalFollowUp,
};
use crate::ipc::state::BoxFuture;

struct Fixed(ApprovalCommandOutcome);

impl OrderApprovalHandler for Fixed {
    fn request_order_approval<'a>(
        &'a self,
        _proposal_id: &'a ProposalId,
    ) -> Pin<
        Box<dyn Future<Output = Result<ApprovalCommandOutcome, ApprovalCommandError>> + Send + 'a>,
    > {
        let outcome = self.0.clone();
        Box::pin(async move { Ok(outcome) })
    }
}

#[derive(Default)]
struct Recorded(RwLock<Vec<ProposalId>>);

impl SubmittedProposalFollowUp for Recorded {
    fn submitted(&self, proposal: ProposalId) -> BoxFuture<'_, ()> {
        self.0.write().expect("잠금").push(proposal);
        Box::pin(std::future::ready(()))
    }
}

fn submitted() -> ApprovalCommandOutcome {
    ApprovalCommandOutcome::Submitted {
        client_order_id: ClientOrderId::try_new("prop-0001").expect("주문 키"),
        broker_order_id: BrokerOrderId::try_new("broker-1").expect("주문"),
        audit_status: SubmissionAuditStatus::Recorded,
        delivery: DeliveryReport::default(),
    }
}

fn run(outcome: ApprovalCommandOutcome) -> (OrderApprovalStatus, Vec<ProposalId>) {
    let follow_up = Arc::new(Recorded::default());
    let shared: Arc<dyn SubmittedProposalFollowUp> = Arc::<Recorded>::clone(&follow_up);
    let runtime = OrderApprovalRuntime::new(Arc::new(Fixed(outcome))).with_follow_up(shared);
    let response = tauri::async_runtime::block_on(runtime.request(&OrderApprovalRequest {
        proposal_id: String::from("prop-0001"),
    }))
    .expect("응답");
    let calls = follow_up.0.read().expect("잠금").clone();
    (response.status, calls)
}

#[test]
fn a_submitted_order_tells_the_follow_up_which_proposal_was_executed() {
    let (status, calls) = run(submitted());
    assert_eq!(status, OrderApprovalStatus::Submitted);
    assert_eq!(
        calls,
        vec![ProposalId::new(
            ClientOrderId::try_new("prop-0001").expect("주문 키")
        )]
    );
}

#[test]
fn a_rejected_order_is_not_recorded_as_executed() {
    let (status, calls) = run(ApprovalCommandOutcome::Rejected(
        ApprovalCommandRejection::PresenceDenied,
    ));
    assert_eq!(status, OrderApprovalStatus::Rejected);
    assert_eq!(calls, Vec::<ProposalId>::new());
}

fn order_key() -> ClientOrderId {
    ClientOrderId::try_new("prop-0001").expect("주문 키")
}

#[test]
fn a_broker_rejection_or_an_unknown_outcome_is_not_recorded_as_executed() {
    let cases = [
        (
            ApprovalCommandOutcome::BrokerRejected {
                client_order_id: order_key(),
                reason: BrokerOrderRejectionReason::InvalidRequest,
                audit_status: SubmissionAuditStatus::Recorded,
                delivery: DeliveryReport::default(),
            },
            OrderApprovalStatus::BrokerRejected,
        ),
        (
            ApprovalCommandOutcome::OutcomeUnknown {
                client_order_id: order_key(),
                cause: UnknownOrderCause::Transport,
                retry: UnknownOrderRetryStatus::Forbidden,
                audit_status: SubmissionAuditStatus::Recorded,
                delivery: DeliveryReport::default(),
            },
            OrderApprovalStatus::OutcomeUnknown,
        ),
    ];
    for (outcome, expected) in cases {
        let (status, calls) = run(outcome);
        assert_eq!(status, expected);
        assert_eq!(calls, Vec::<ProposalId>::new());
    }
}
