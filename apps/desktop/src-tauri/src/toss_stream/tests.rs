use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use application::SecretValue;
use domain::{AccountId, KnownMarket, MasterInstrumentFacts, Symbol};
use tokio::sync::Notify;

use super::{
    NoSymbolTargets, StreamCallOutcome, StreamClient, StreamRuntimeState, StreamStep,
    StreamSymbolTargets, TossStreamRuntime,
};
use crate::broker_link::AccountSlot;
use crate::ipc::state::BoxFuture;

struct FakeStreamClient {
    connect_outcome: StreamCallOutcome,
    connected: AtomicBool,
    sync_calls: AtomicUsize,
    reconcile_calls: AtomicUsize,
    disconnect_calls: AtomicUsize,
    step_wait: Notify,
}

impl FakeStreamClient {
    fn new(connect_outcome: StreamCallOutcome) -> Self {
        Self {
            connect_outcome,
            connected: AtomicBool::new(false),
            sync_calls: AtomicUsize::new(0),
            reconcile_calls: AtomicUsize::new(0),
            disconnect_calls: AtomicUsize::new(0),
            step_wait: Notify::new(),
        }
    }
}

impl StreamClient for FakeStreamClient {
    fn connect<'a>(&'a self, _token: &'a SecretValue) -> BoxFuture<'a, StreamCallOutcome> {
        let ok = self.connect_outcome == StreamCallOutcome::Ok;
        self.connected.store(ok, Ordering::SeqCst);
        Box::pin(std::future::ready(self.connect_outcome))
    }

    fn disconnect(&self) -> BoxFuture<'_, ()> {
        self.connected.store(false, Ordering::SeqCst);
        let _prev = self.disconnect_calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(std::future::ready(()))
    }

    fn sync_subscriptions<'a>(
        &'a self,
        _accounts: &'a [AccountId],
        _symbols: &'a [(KnownMarket, Symbol)],
    ) -> BoxFuture<'a, StreamCallOutcome> {
        let _prev = self.sync_calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(std::future::ready(StreamCallOutcome::Ok))
    }

    fn reconcile_orders<'a>(&'a self, _token: &'a SecretValue) -> BoxFuture<'a, StreamCallOutcome> {
        let _prev = self.reconcile_calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(std::future::ready(StreamCallOutcome::Ok))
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
