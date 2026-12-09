use super::{at, prepared_record};
use crate::{LedgerTxPort, ProductUnknownOrders, StoredSubmissionLedger};
use application::{EventBusBuilder, SettingsRepository};
use approval_command::{
    execute::{ApprovalCommandError, ApprovalCommandOutcome},
    ports::{
        BrokerOrderRejectionReason, SubmissionResponseRecord, SubmissionResponseStatus,
        UnknownOrderCause, UnknownOrderRetryStatus,
    },
    service::OrderApprovalHandler,
};
use domain::{AccountId, BrokerOrderId, LocalSubmissionResult, ProposalId};
use src_tauri::{
    broker_link::AccountSlot,
    ipc::{
        order_approval::{
            OrderApprovalRuntime, OrderApprovalStatus, OrderPrerequisiteObserver,
            SubmissionCompletion, SubmittedProposalFollowUp, wire,
        },
        state::BoxFuture,
    },
    order_tracking::{
        EmptyPreparedReader, HybridSubmissionLedger, OrderSubmissionJournal, OrderTrackingBackend,
        OrderTrackingService, OrderTrackingSlot,
    },
};
use std::sync::{Arc, RwLock};

#[derive(Default)]
struct Observer {
    submitted: RwLock<Vec<ProposalId>>,
    cleared: RwLock<Vec<()>>,
}
impl Observer {
    fn assert_completed_once(&self, proposal: &ProposalId) {
        assert_eq!(
            *self.submitted.read().expect("기록"),
            std::slice::from_ref(proposal)
        );
        assert_eq!(self.cleared.read().expect("기록").len(), 1);
    }
}

impl SubmittedProposalFollowUp for Observer {
    fn submitted(&self, proposal: ProposalId) -> BoxFuture<'_, ()> {
        self.submitted.write().expect("기록").push(proposal);
        Box::pin(std::future::ready(()))
    }
}
impl OrderPrerequisiteObserver for Observer {
    fn on_cleared(&self) -> BoxFuture<'_, ()> {
        self.cleared.write().expect("기록").push(());
        Box::pin(std::future::ready(()))
    }
    fn on_broker_rejected(
        &self,
        _id: ProposalId,
        _reason: BrokerOrderRejectionReason,
    ) -> BoxFuture<'_, ()> {
        panic!("접수 대조 중 거절")
    }
}
struct NoResend;
impl OrderApprovalHandler for NoResend {
    fn request_order_approval<'a>(
        &'a self,
        _id: &'a ProposalId,
    ) -> BoxFuture<'a, Result<ApprovalCommandOutcome, ApprovalCommandError>> {
        panic!("새 주문")
    }
    fn retry_unknown_order<'a>(
        &'a self,
        _id: &'a domain::ClientOrderId,
    ) -> BoxFuture<'a, approval_command::unknown::UnknownRetryOutcome> {
        panic!("대조 후 재전송")
    }
}
async fn enable_orders(repo: &store_sqlite::SqliteRepositories) {
    repo.store_risk_settings(&domain::RiskSettings::new(
        domain::OrderPermission::Enabled,
        domain::SavedMarketOrderSetting::Disabled,
        domain::HoursPermissionState::Disabled,
        domain::WeightCaps::default(),
        domain::RiskAppetite::Neutral,
    ))
    .await
    .expect("설정");
}

fn unknown_order_responses() -> testkit::ServeSequence {
    let empty = super::fixture_response("empty_page.json");
    testkit::serve_sequence(vec![
        super::token_ok("unknown-order-test"),
        empty.clone(),
        empty.clone(),
        super::http_json(
            400,
            "Bad Request",
            r#"{"error":{"code":"invalid-request"}}"#,
        ),
        empty.clone(),
        super::fixture_response("pending_kr_page.json"),
        empty,
    ])
    .expect("조회 서버")
}

#[test]
fn background_match_completes_once_and_retry_reads_the_accepted_order() {
    tauri::async_runtime::block_on(async {
        let journal = Arc::new(OrderSubmissionJournal::new());
        let server = unknown_order_responses();
        let broker = super::unknown_test_broker(server.port()).await;
        let (repo, clock) = super::unknown_test_store().await;
        enable_orders(&repo).await;
        let observer = Arc::new(Observer::default());
        let completion = SubmissionCompletion::new(
            Arc::<Observer>::clone(&observer),
            Arc::<Observer>::clone(&observer),
        );
        let order = freeze_order(&journal);
        let (sender, mut registered) = tokio::sync::mpsc::unbounded_channel();
        let tracking = OrderTrackingSlot::default();
        tracking.bind(Arc::new(TrackingCalls(sender)));
        let service = tracking_service(
            broker,
            &journal,
            (&repo, clock),
            completion.clone(),
            tracking,
        );
        for _ in 0_u8..2 {
            let _report = service.reconcile_now().await;
            assert_eq!(
                journal.freeze().pending(),
                std::slice::from_ref(&order.client_order_id)
            );
            assert!(observer.submitted.read().expect("기록").is_empty());
        }
        let _report = service.reconcile_now().await;
        assert_eq!(
            journal.outcome_of(&order.client_order_id),
            Some(LocalSubmissionResult::Accepted(
                BrokerOrderId::try_new("ord-open-1").expect("번호")
            ))
        );
        assert_eq!(
            journal.freeze().pending(),
            Vec::<domain::ClientOrderId>::new()
        );
        observer.assert_completed_once(&order.proposal_id);
        assert_eq!(
            tokio::time::timeout(std::time::Duration::from_secs(2), registered.recv())
                .await
                .expect("추적 등록"),
            Some((
                order.account_id.clone(),
                BrokerOrderId::try_new("ord-open-1").expect("접수 번호")
            ))
        );
        assert_eq!(server.finish().expect("조회 요청").len(), 7);
        assert_submitted_shortcut(journal, completion, repo, &order.client_order_id).await;
        observer.assert_completed_once(&order.proposal_id);
    });
}

struct TrackingCalls(tokio::sync::mpsc::UnboundedSender<(AccountId, BrokerOrderId)>);

impl OrderTrackingBackend for TrackingCalls {
    fn track_order(&self, account: AccountId, order_id: BrokerOrderId) -> BoxFuture<'_, ()> {
        self.0.send((account, order_id)).expect("추적 등록");
        Box::pin(std::future::ready(()))
    }
    fn refresh_tracked(&self) -> BoxFuture<'_, src_tauri::order_tracking::TrackingRefreshSummary> {
        panic!("추적 갱신")
    }
    fn reconcile_now(
        &self,
    ) -> BoxFuture<'_, Option<src_tauri::order_tracking::ObservedReconciliation>> {
        panic!("대조 요청")
    }
    fn latest_reconciliation(
        &self,
    ) -> BoxFuture<'_, Option<src_tauri::order_tracking::ObservedReconciliation>> {
        panic!("대조 조회")
    }
    fn load_order_history(
        &self,
    ) -> BoxFuture<
        '_,
        Result<src_tauri::order_tracking::LoadedOrderHistory, src_tauri::ipc::error::IpcError>,
    > {
        panic!("이력 조회")
    }
    fn shutdown(&self) {}
}

fn tracking_service<B: application::BrokerRead + 'static>(
    broker: Arc<B>,
    journal: &Arc<OrderSubmissionJournal>,
    (repo, clock): (
        &Arc<store_sqlite::SqliteRepositories>,
        Arc<platform_macos::SystemClock>,
    ),
    completion: SubmissionCompletion,
    tracking: OrderTrackingSlot,
) -> impl OrderTrackingBackend + use<B> {
    let events = Arc::new(EventBusBuilder::default().build());
    let unknown = ProductUnknownOrders {
        completion,
        broker: Arc::clone(&broker),
        journal: Arc::clone(journal),
        repositories: Arc::clone(repo),
        clock: Arc::clone(&clock),
        events: Arc::clone(&events),
        tx: LedgerTxPort(Arc::new(StoredSubmissionLedger {
            journal: Arc::clone(journal),
            repositories: Arc::clone(repo),
            tracking,
        })),
    };
    let ledger = Arc::new(HybridSubmissionLedger::new(
        Arc::new(EmptyPreparedReader),
        Arc::clone(journal),
    ));
    OrderTrackingService::new(broker, ledger, clock, events, AccountSlot::default())
        .with_unknown_orders(Arc::new(unknown))
}

fn freeze_order(
    journal: &OrderSubmissionJournal,
) -> approval_command::ports::PreparedSubmissionRecord {
    let order = prepared_record("unknown-order", "2", at(1_795_566_595));
    journal.record_prepared(&order);
    let _tracking = journal.record_outcome(&SubmissionResponseRecord {
        client_order_id: order.client_order_id.clone(),
        recorded_at: at(1_795_566_595),
        status: SubmissionResponseStatus::Unknown {
            cause: UnknownOrderCause::Transport,
            retry: UnknownOrderRetryStatus::Eligible,
        },
    });
    order
}
async fn assert_submitted_shortcut(
    journal: Arc<OrderSubmissionJournal>,
    completion: SubmissionCompletion,
    repo: Arc<store_sqlite::SqliteRepositories>,
    id: &domain::ClientOrderId,
) {
    let runtime = OrderApprovalRuntime::new(Arc::new(NoResend))
        .with_journal(journal)
        .with_completion(completion);
    let app = tauri::test::mock_builder()
        .manage(runtime)
        .manage(repo)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("조립");
    let response = wire::request_order_approval(
        app.handle().clone(),
        wire::OrderApprovalInput {
            proposal_id: id.as_str().to_owned(),
            action: wire::OrderApprovalAction::RetryUnknown,
        },
    )
    .await
    .expect("재확인");
    assert_eq!(response.status, OrderApprovalStatus::Submitted);
}
