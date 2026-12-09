use super::{
    OrderApprovalHandler, OrderApprovalReason, OrderApprovalRequest, OrderApprovalRuntime,
    OrderApprovalStatus, OrderPrerequisiteObserver, SubmittedProposalFollowUp,
};
use crate::ipc::state::BoxFuture;
use crate::order_tracking::{OrderSubmissionJournal, unknown_tests::pending_order};
use approval_command::execute::{
    ApprovalCommandError, ApprovalCommandOutcome, SubmissionAuditStatus,
};
use approval_command::ports::{
    BrokerOrderRejectionReason, SubmissionResponseRecord, SubmissionResponseStatus,
    UnknownOrderCause, UnknownOrderRetryStatus,
};
use approval_command::unknown::UnknownRetryOutcome;
use domain::{
    BrokerOrderId, ClientOrderId, LocalSubmissionResult, OrderPermission, ProposalId, RiskSettings,
};
use std::sync::{Arc, RwLock};
use testkit_ports::memory::MemoryReply;

#[derive(Debug, PartialEq, Eq)]
enum Call {
    Retry(ClientOrderId),
    Submitted(ProposalId),
    Cleared,
    Rejected(ProposalId, BrokerOrderRejectionReason),
}

#[derive(Default)]
struct Observations(RwLock<Vec<Call>>);

impl SubmittedProposalFollowUp for Observations {
    fn submitted(&self, proposal: ProposalId) -> BoxFuture<'_, ()> {
        self.0
            .write()
            .expect("기록")
            .push(Call::Submitted(proposal));
        Box::pin(std::future::ready(()))
    }
}
impl OrderPrerequisiteObserver for Observations {
    fn on_cleared(&self) -> BoxFuture<'_, ()> {
        self.0.write().expect("기록").push(Call::Cleared);
        Box::pin(std::future::ready(()))
    }
    fn on_broker_rejected(
        &self,
        proposal: ProposalId,
        reason: BrokerOrderRejectionReason,
    ) -> BoxFuture<'_, ()> {
        self.0
            .write()
            .expect("기록")
            .push(Call::Rejected(proposal, reason));
        Box::pin(std::future::ready(()))
    }
}

struct ScriptedRetry {
    outcome: UnknownRetryOutcome,
    observations: Arc<Observations>,
    journal: Arc<OrderSubmissionJournal>,
    order: approval_command::ports::PreparedSubmissionRecord,
}

impl OrderApprovalHandler for ScriptedRetry {
    fn request_order_approval<'a>(
        &'a self,
        _id: &'a ProposalId,
    ) -> BoxFuture<'a, Result<ApprovalCommandOutcome, ApprovalCommandError>> {
        panic!("이미 승인한 주문")
    }

    fn retry_unknown_order<'a>(
        &'a self,
        id: &'a ClientOrderId,
    ) -> BoxFuture<'a, UnknownRetryOutcome> {
        self.observations
            .0
            .write()
            .expect("기록")
            .push(Call::Retry(id.clone()));
        let record_status = match &self.outcome {
            UnknownRetryOutcome::Resolved {
                broker_order_id, ..
            } => Some(SubmissionResponseStatus::Accepted {
                broker_order_id: broker_order_id.clone(),
            }),
            UnknownRetryOutcome::Rejected { reason, .. } => {
                Some(SubmissionResponseStatus::Rejected { reason: *reason })
            }
            UnknownRetryOutcome::StillUnknown { cause, retry, .. } => {
                Some(SubmissionResponseStatus::Unknown {
                    cause: *cause,
                    retry: *retry,
                })
            }
            UnknownRetryOutcome::WindowExpired
            | UnknownRetryOutcome::NotRetryable
            | UnknownRetryOutcome::ClockRollback => None,
        };
        if let Some(status) = record_status {
            let tracked = self.journal.record_outcome(&SubmissionResponseRecord {
                client_order_id: id.clone(),
                recorded_at: self.order.prepared_at,
                status,
            });
            if let UnknownRetryOutcome::Resolved {
                broker_order_id, ..
            } = &self.outcome
            {
                assert_eq!(
                    tracked,
                    Some((self.order.account_id.clone(), broker_order_id.clone()))
                );
            }
        }
        Box::pin(std::future::ready(self.outcome.clone()))
    }
}

fn settings(
    permission: Option<OrderPermission>,
) -> testkit_ports::memory::MemorySettingsRepository {
    let repository = testkit_ports::memory::MemorySettingsRepository::default();
    let settings = permission.map(|orders| {
        RiskSettings::new(
            orders,
            domain::SavedMarketOrderSetting::Disabled,
            domain::HoursPermissionState::Disabled,
            domain::WeightCaps::default(),
            domain::RiskAppetite::Neutral,
        )
    });
    repository
        .script_risk_settings()
        .push(MemoryReply::Return(Ok(settings)));
    repository
}

struct Fixture {
    runtime: OrderApprovalRuntime,
    journal: Arc<OrderSubmissionJournal>,
    calls: Arc<Observations>,
    id: ClientOrderId,
}

impl Fixture {
    fn new(outcome: UnknownRetryOutcome) -> Self {
        let journal = Arc::new(OrderSubmissionJournal::new());
        let order = pending_order(&journal);
        let id = order.client_order_id.clone();
        let calls = Arc::new(Observations::default());
        let handler = ScriptedRetry {
            outcome,
            journal: Arc::clone(&journal),
            order,
            observations: Arc::clone(&calls),
        };
        let runtime = OrderApprovalRuntime::new(Arc::new(handler))
            .with_journal(Arc::clone(&journal))
            .with_follow_up(Arc::<Observations>::clone(&calls))
            .with_prerequisite_observer(Arc::<Observations>::clone(&calls));
        Self {
            runtime,
            journal,
            calls,
            id,
        }
    }

    fn retry(&self, permission: Option<OrderPermission>) -> super::OrderApprovalResponse {
        tauri::async_runtime::block_on(self.runtime.retry(
            Some(&settings(permission)),
            &OrderApprovalRequest {
                proposal_id: self.id.as_str().to_owned(),
            },
        ))
        .expect("응답")
    }

    fn assert_locked(&self) {
        assert_eq!(
            self.journal.freeze().pending(),
            std::slice::from_ref(&self.id)
        );
        assert_eq!(
            self.journal.outcome_of(&self.id),
            Some(LocalSubmissionResult::Unknown)
        );
    }
}

#[test]
fn disabled_or_unset_switch_keeps_the_freeze_and_never_calls_retry() {
    let fixture = Fixture::new(UnknownRetryOutcome::NotRetryable);
    for setting in [None, Some(OrderPermission::Disabled)] {
        let answer = fixture.retry(setting);
        assert_eq!(
            (answer.status, answer.reason),
            (
                OrderApprovalStatus::Rejected,
                OrderApprovalReason::SwitchOff
            )
        );
        fixture.assert_locked();
        assert!(fixture.calls.0.read().expect("기록").is_empty());
    }
}

#[test]
fn accepted_retry_and_subsequent_shortcut_share_one_completion() {
    let broker = BrokerOrderId::try_new("accepted").expect("주문 번호");
    let fixture = Fixture::new(UnknownRetryOutcome::Resolved {
        broker_order_id: broker.clone(),
        audit_status: SubmissionAuditStatus::Recorded,
        delivery: application::DeliveryReport::default(),
    });
    for _ in 0_u8..2 {
        assert_eq!(
            fixture.retry(Some(OrderPermission::Enabled)).status,
            OrderApprovalStatus::Submitted
        );
    }
    assert_eq!(
        fixture.journal.outcome_of(&fixture.id),
        Some(LocalSubmissionResult::Accepted(broker))
    );
    assert_eq!(
        fixture.journal.freeze().pending(),
        Vec::<ClientOrderId>::new()
    );
    assert_eq!(
        *fixture.calls.0.read().expect("기록"),
        [
            Call::Retry(fixture.id.clone()),
            Call::Submitted(ProposalId::new(fixture.id)),
            Call::Cleared
        ]
    );
}

#[test]
fn rejected_retry_clears_freeze_and_reports_prerequisite() {
    let reason = BrokerOrderRejectionReason::PrerequisiteRequired;
    let fixture = Fixture::new(UnknownRetryOutcome::Rejected {
        reason,
        audit_status: SubmissionAuditStatus::Recorded,
        delivery: application::DeliveryReport::default(),
    });
    assert_eq!(
        fixture.retry(Some(OrderPermission::Enabled)).status,
        OrderApprovalStatus::BrokerRejected
    );
    assert_eq!(
        fixture.journal.outcome_of(&fixture.id),
        Some(LocalSubmissionResult::Rejected)
    );
    assert_eq!(
        fixture.journal.freeze().pending(),
        Vec::<ClientOrderId>::new()
    );
    assert_eq!(
        *fixture.calls.0.read().expect("기록"),
        [
            Call::Retry(fixture.id.clone()),
            Call::Rejected(ProposalId::new(fixture.id), reason)
        ]
    );
}

#[test]
fn unresolved_retries_preserve_freeze_and_emit_no_completion() {
    for outcome in [
        UnknownRetryOutcome::StillUnknown {
            cause: UnknownOrderCause::Transport,
            retry: UnknownOrderRetryStatus::Eligible,
            audit_status: SubmissionAuditStatus::Recorded,
        },
        UnknownRetryOutcome::WindowExpired,
        UnknownRetryOutcome::NotRetryable,
        UnknownRetryOutcome::ClockRollback,
    ] {
        let fixture = Fixture::new(outcome);
        assert_eq!(
            fixture.retry(Some(OrderPermission::Enabled)).status,
            OrderApprovalStatus::OutcomeUnknown
        );
        fixture.assert_locked();
        assert_eq!(
            *fixture.calls.0.read().expect("기록"),
            [Call::Retry(fixture.id)]
        );
    }
}

#[test]
fn accepted_entry_without_prior_notification_completes_on_first_retry() {
    let fixture = Fixture::new(UnknownRetryOutcome::NotRetryable);
    let recorded = fixture.journal.pending()[0].2.sent_at;
    let tracked = fixture.journal.record_outcome(&SubmissionResponseRecord {
        client_order_id: fixture.id.clone(),
        recorded_at: recorded,
        status: SubmissionResponseStatus::Accepted {
            broker_order_id: BrokerOrderId::try_new("received").expect("접수 번호"),
        },
    });
    assert!(tracked.is_some());
    for _ in 0_u8..2 {
        assert_eq!(
            fixture.retry(Some(OrderPermission::Enabled)).status,
            OrderApprovalStatus::Submitted
        );
    }
    assert_eq!(
        *fixture.calls.0.read().expect("기록"),
        [Call::Submitted(ProposalId::new(fixture.id)), Call::Cleared]
    );
}
