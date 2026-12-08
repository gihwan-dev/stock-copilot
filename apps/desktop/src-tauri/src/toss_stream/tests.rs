use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use application::SecretValue;
use domain::{AccountId, KnownMarket, MasterInstrumentFacts, Symbol};
use tauri::{AppHandle, Manager, test::MockRuntime};
use tokio::sync::{Mutex, Notify};

use super::{
    NoSymbolTargets, StreamCallOutcome, StreamClient, StreamRuntimeState, StreamStep,
    StreamSymbolTargets, TossStreamRuntime,
};
use crate::broker_link::AccountSlot;
use crate::database::DatabaseState;
use crate::exit::{ExitCode, ExitRequest};
use crate::ipc::state::BoxFuture;
use crate::lifecycle::Lifecycle;
use crate::order_tracking::{
    LoadedOrderHistory, ObservedReconciliation, OrderTrackingBackend, OrderTrackingState,
    TrackingRefreshSummary,
};

struct FakeStreamClient {
    connect_outcome: StreamCallOutcome,
    sync_outcome: StreamCallOutcome,
    reconcile_outcome: StreamCallOutcome,
    connected: AtomicBool,
    sync_calls: AtomicUsize,
    reconcile_calls: AtomicUsize,
    disconnect_calls: AtomicUsize,
    inbound_lock: Mutex<()>,
    step_entered: Notify,
    step_wait: Notify,
}

impl FakeStreamClient {
    fn new(connect_outcome: StreamCallOutcome) -> Self {
        Self {
            connect_outcome,
            sync_outcome: StreamCallOutcome::Ok,
            reconcile_outcome: StreamCallOutcome::Ok,
            connected: AtomicBool::new(false),
            sync_calls: AtomicUsize::new(0),
            reconcile_calls: AtomicUsize::new(0),
            disconnect_calls: AtomicUsize::new(0),
            inbound_lock: Mutex::new(()),
            step_entered: Notify::new(),
            step_wait: Notify::new(),
        }
    }

    fn with_sync_outcome(mut self, outcome: StreamCallOutcome) -> Self {
        self.sync_outcome = outcome;
        self
    }

    fn with_reconcile_outcome(mut self, outcome: StreamCallOutcome) -> Self {
        self.reconcile_outcome = outcome;
        self
    }
}

impl StreamClient for FakeStreamClient {
    fn connect<'a>(&'a self, _token: &'a SecretValue) -> BoxFuture<'a, StreamCallOutcome> {
        let ok = self.connect_outcome == StreamCallOutcome::Ok;
        self.connected.store(ok, Ordering::SeqCst);
        Box::pin(std::future::ready(self.connect_outcome))
    }

    fn disconnect(&self) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            let _guard = self.inbound_lock.lock().await;
            self.connected.store(false, Ordering::SeqCst);
            let _prev = self.disconnect_calls.fetch_add(1, Ordering::SeqCst);
        })
    }

    fn sync_subscriptions<'a>(
        &'a self,
        _accounts: &'a [AccountId],
        _symbols: &'a [(KnownMarket, Symbol)],
    ) -> BoxFuture<'a, StreamCallOutcome> {
        let _prev = self.sync_calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(std::future::ready(self.sync_outcome))
    }

    fn reconcile_orders<'a>(&'a self, _token: &'a SecretValue) -> BoxFuture<'a, StreamCallOutcome> {
        let _prev = self.reconcile_calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(std::future::ready(self.reconcile_outcome))
    }

    fn reconnect_attempt<'a>(
        &'a self,
        _token: &'a SecretValue,
        _attempt: u32,
    ) -> BoxFuture<'a, StreamCallOutcome> {
        Box::pin(std::future::ready(StreamCallOutcome::Failed))
    }

    fn next_step<'a>(&'a self, _token: &'a SecretValue) -> BoxFuture<'a, StreamStep> {
        Box::pin(async move {
            let _guard = self.inbound_lock.lock().await;
            self.step_entered.notify_one();
            self.step_wait.notified().await;
            StreamStep::Active
        })
    }

    fn replace_market_master(&self, _master: MasterInstrumentFacts) {}

    fn is_connected(&self) -> BoxFuture<'_, bool> {
        Box::pin(std::future::ready(self.connected.load(Ordering::SeqCst)))
    }
}

struct FixedTargets(Vec<(KnownMarket, Symbol)>);

impl StreamSymbolTargets for FixedTargets {
    fn symbols(&self) -> BoxFuture<'_, Vec<(KnownMarket, Symbol)>> {
        let list = self.0.clone();
        Box::pin(std::future::ready(list))
    }
}

#[derive(Default)]
struct DummyTracking(AtomicBool);

impl OrderTrackingBackend for DummyTracking {
    fn track_order(
        &self,
        _account: AccountId,
        _order_id: domain::BrokerOrderId,
    ) -> BoxFuture<'_, ()> {
        Box::pin(std::future::ready(()))
    }

    fn refresh_tracked(&self) -> BoxFuture<'_, TrackingRefreshSummary> {
        Box::pin(std::future::ready(TrackingRefreshSummary::default()))
    }

    fn reconcile_now(&self) -> BoxFuture<'_, Option<ObservedReconciliation>> {
        Box::pin(std::future::ready(None))
    }

    fn latest_reconciliation(&self) -> BoxFuture<'_, Option<ObservedReconciliation>> {
        Box::pin(std::future::ready(None))
    }

    fn load_order_history(
        &self,
    ) -> BoxFuture<'_, Result<LoadedOrderHistory, crate::ipc::error::IpcError>> {
        Box::pin(std::future::ready(Err(crate::ipc::error::IpcError {
            kind: crate::ipc::error::IpcErrorKind::NoData,
        })))
    }

    fn shutdown(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct CountingExitRequest(AtomicUsize);

impl ExitRequest for CountingExitRequest {
    fn prevent(&self) {
        let _prev = self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn runtime_connects_syncs_reconciles_and_shuts_down_cleanly() {
    tauri::async_runtime::block_on(async {
        let client = Arc::new(FakeStreamClient::new(StreamCallOutcome::Ok));
        let runtime = Arc::new(TossStreamRuntime::new(
            Arc::<FakeStreamClient>::clone(&client),
            AccountSlot::with(vec![AccountId::new(21)]),
            Arc::new(FixedTargets(vec![(
                KnownMarket::Kr,
                Symbol::try_new("005930").expect("sym"),
            )])),
        ));
        let token = SecretValue::new(b"tok-unit".to_vec());
        runtime.handle_reconnect(&token).await;
        assert_eq!(runtime.state(), StreamRuntimeState::Connected);
        assert!(runtime.is_connected().await);
        runtime.handle_resubscribe().await;
        runtime.handle_reconcile_orders(&token).await;
        assert_eq!(client.sync_calls.load(Ordering::SeqCst), 1);
        assert_eq!(client.reconcile_calls.load(Ordering::SeqCst), 1);

        runtime.shutdown().await;
        assert_eq!(runtime.state(), StreamRuntimeState::Shutdown);
        assert!(!runtime.is_connected().await);
        assert!(client.disconnect_calls.load(Ordering::SeqCst) >= 1);
    });
}

#[test]
fn failed_connect_transitions_runtime_to_rest_fallback() {
    tauri::async_runtime::block_on(async {
        let client = Arc::new(FakeStreamClient::new(StreamCallOutcome::Failed));
        let runtime = Arc::new(TossStreamRuntime::new(
            client,
            AccountSlot::default(),
            Arc::new(NoSymbolTargets),
        ));
        let token = SecretValue::new(b"tok-fail".to_vec());
        runtime.handle_reconnect(&token).await;
        assert_eq!(runtime.state(), StreamRuntimeState::FallbackRest);
        assert!(!runtime.is_connected().await);
        runtime.shutdown().await;
        assert_eq!(runtime.state(), StreamRuntimeState::Shutdown);
    });
}

#[test]
fn sync_and_reconcile_failures_stop_pump_and_disconnect_without_deadlock() {
    tauri::async_runtime::block_on(async {
        let sync_client = Arc::new(
            FakeStreamClient::new(StreamCallOutcome::Ok)
                .with_sync_outcome(StreamCallOutcome::Failed),
        );
        let sync_runtime = Arc::new(TossStreamRuntime::new(
            Arc::<FakeStreamClient>::clone(&sync_client),
            AccountSlot::with(vec![AccountId::new(21)]),
            Arc::new(NoSymbolTargets),
        ));
        let token = SecretValue::new(b"tok-sync-fail".to_vec());
        sync_runtime.handle_reconnect(&token).await;
        sync_client.step_entered.notified().await;
        tokio::time::timeout(Duration::from_secs(2), sync_runtime.sync_subscriptions())
            .await
            .expect("sync failure must stop pump before disconnect without deadlock");
        assert_eq!(sync_runtime.state(), StreamRuntimeState::FallbackRest);
        assert!(!sync_runtime.is_connected().await);
        assert_eq!(sync_client.disconnect_calls.load(Ordering::SeqCst), 1);

        let rec_client = Arc::new(
            FakeStreamClient::new(StreamCallOutcome::Ok)
                .with_reconcile_outcome(StreamCallOutcome::Failed),
        );
        let rec_runtime = Arc::new(TossStreamRuntime::new(
            Arc::<FakeStreamClient>::clone(&rec_client),
            AccountSlot::with(vec![AccountId::new(21)]),
            Arc::new(NoSymbolTargets),
        ));
        rec_runtime.handle_reconnect(&token).await;
        rec_client.step_entered.notified().await;
        tokio::time::timeout(
            Duration::from_secs(2),
            rec_runtime.handle_reconcile_orders(&token),
        )
        .await
        .expect("reconcile failure must stop pump and disconnect without deadlock");
        assert_eq!(rec_runtime.state(), StreamRuntimeState::FallbackRest);
        assert!(!rec_runtime.is_connected().await);
        assert_eq!(rec_client.disconnect_calls.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn exit_request_shuts_down_stream_and_tracking_asynchronously_without_block_on_panic() {
    let app = tauri::test::mock_app();
    let client = Arc::new(FakeStreamClient::new(StreamCallOutcome::Ok));
    let stream = Arc::new(TossStreamRuntime::new(
        Arc::<FakeStreamClient>::clone(&client),
        AccountSlot::with(vec![AccountId::new(21)]),
        Arc::new(NoSymbolTargets),
    ));
    let tracking = Arc::new(DummyTracking::default());
    tauri::async_runtime::block_on(async {
        stream
            .handle_reconnect(&SecretValue::new(b"tok-exit".to_vec()))
            .await;
        client.step_entered.notified().await;
    });
    assert_eq!(stream.state(), StreamRuntimeState::Connected);
    app.manage(Lifecycle::new(
        tauri::async_runtime::spawn(std::future::pending()),
        DatabaseState::NotConfigured,
    ));
    app.manage(Arc::clone(&stream));
    app.manage(OrderTrackingState::new(Arc::<DummyTracking>::clone(
        &tracking,
    )));
    let request = CountingExitRequest::default();
    let (tx, rx) = std::sync::mpsc::channel();
    let observed_stream = Arc::clone(&stream);
    let observed_tracking = Arc::clone(&tracking);
    let finish = Arc::new(move |_handle: &AppHandle<MockRuntime>, code: ExitCode| {
        assert_eq!(observed_stream.state(), StreamRuntimeState::Shutdown);
        assert!(observed_tracking.0.load(Ordering::SeqCst));
        tx.send(code).expect("종료 통지");
    });
    crate::exit::request(app.handle(), &request, ExitCode::new(0), finish);
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(5))
            .expect("비동기 종료 완료"),
        ExitCode::new(0)
    );
    assert_eq!(client.disconnect_calls.load(Ordering::SeqCst), 1);
}
