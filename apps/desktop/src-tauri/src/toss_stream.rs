use std::collections::BTreeSet;
use std::fmt;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use application::{EventSubscriber, SecretValue, SubscriberFailure};
use domain::{AccountId, DomainEvent, DomainEventKind, KnownMarket, MasterInstrumentFacts, Symbol};
use tauri::async_runtime::JoinHandle;
use tokio::sync::{Mutex, watch};

use crate::broker_link::AccountSlot;
use crate::ipc::state::BoxFuture;

#[cfg(test)]
mod tests;

const STOP_GRACE_MS: u64 = 500;
const MAX_RECONNECT_ATTEMPTS: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamRuntimeState {
    Idle,
    Connected,
    FallbackRest,
    Shutdown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamStep {
    Active,
    AuthLost,
    TransientDisconnect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamCallOutcome {
    Ok,
    Failed,
}

pub trait StreamClient: Send + Sync {
    fn connect<'a>(&'a self, token: &'a SecretValue) -> BoxFuture<'a, StreamCallOutcome>;
    fn disconnect(&self) -> BoxFuture<'_, ()>;
    fn sync_subscriptions<'a>(
        &'a self,
        accounts: &'a [AccountId],
        symbols: &'a [(KnownMarket, Symbol)],
    ) -> BoxFuture<'a, StreamCallOutcome>;
    fn reconcile_orders<'a>(&'a self, token: &'a SecretValue) -> BoxFuture<'a, StreamCallOutcome>;
    fn reconnect_attempt<'a>(
        &'a self,
        token: &'a SecretValue,
        attempt: u32,
    ) -> BoxFuture<'a, StreamCallOutcome>;
    fn next_step<'a>(&'a self, token: &'a SecretValue) -> BoxFuture<'a, StreamStep>;
    fn replace_market_master(&self, master: MasterInstrumentFacts);
    fn is_connected(&self) -> BoxFuture<'_, bool>;
}

pub trait StreamSymbolTargets: Send + Sync {
    fn symbols(&self) -> BoxFuture<'_, Vec<(KnownMarket, Symbol)>>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct NoSymbolTargets;

impl StreamSymbolTargets for NoSymbolTargets {
    fn symbols(&self) -> BoxFuture<'_, Vec<(KnownMarket, Symbol)>> {
        Box::pin(std::future::ready(Vec::new()))
    }
}

struct ActivePump {
    stop_tx: watch::Sender<bool>,
    task: JoinHandle<()>,
}

struct RuntimeControl {
    pump: Option<ActivePump>,
}

pub struct TossStreamRuntime {
    ws: Arc<dyn StreamClient>,
    accounts: AccountSlot,
    targets: Arc<dyn StreamSymbolTargets>,
    state: RwLock<StreamRuntimeState>,
    reconnecting: AtomicBool,
    control: Mutex<RuntimeControl>,
    subscribe_lock: Mutex<()>,
}

impl fmt::Debug for TossStreamRuntime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TossStreamRuntime")
            .field("state", &self.state())
            .finish_non_exhaustive()
    }
}

fn clone_secret(secret: &SecretValue) -> SecretValue {
    SecretValue::new(secret.as_exposed_secret().to_vec())
}

enum RaceOutcome<First, Second> {
    First(First),
    Second(Second),
}

async fn race_two<F1: Future, F2: Future>(
    first: F1,
    second: F2,
) -> RaceOutcome<F1::Output, F2::Output> {
    let mut first_pin = std::pin::pin!(first);
    let mut second_pin = std::pin::pin!(second);
    std::future::poll_fn(|context| {
        if let std::task::Poll::Ready(value) = first_pin.as_mut().poll(context) {
            return std::task::Poll::Ready(RaceOutcome::First(value));
        }
        if let std::task::Poll::Ready(value) = second_pin.as_mut().poll(context) {
            return std::task::Poll::Ready(RaceOutcome::Second(value));
        }
        std::task::Poll::Pending
    })
    .await
}

async fn wait_stopped(stop_rx: &mut watch::Receiver<bool>) {
    loop {
        if *stop_rx.borrow() {
            return;
        }
        if stop_rx.changed().await.is_err() {
            return;
        }
    }
}

async fn finish_task(mut task: JoinHandle<()>, grace: Duration) {
    if tokio::time::timeout(grace, &mut task).await.is_err() {
        task.abort();
        let _aborted = task.await;
    }
}

enum ReconnectResult {
    Reconnected,
    Stopped,
    Fallback,
}

async fn attempt_reconnect(
    ws: &dyn StreamClient,
    token: &SecretValue,
    stop_rx: &mut watch::Receiver<bool>,
) -> ReconnectResult {
    for attempt in 0_u32..MAX_RECONNECT_ATTEMPTS {
        let outcome = race_two(wait_stopped(stop_rx), ws.reconnect_attempt(token, attempt)).await;
        match outcome {
            RaceOutcome::First(()) => return ReconnectResult::Stopped,
            RaceOutcome::Second(StreamCallOutcome::Ok) => return ReconnectResult::Reconnected,
            RaceOutcome::Second(StreamCallOutcome::Failed) => {}
        }
    }
    ReconnectResult::Fallback
}

struct ReconnectGuard<'a>(&'a AtomicBool);

impl<'a> ReconnectGuard<'a> {
    fn acquire(flag: &'a AtomicBool) -> Self {
        flag.store(true, Ordering::SeqCst);
        Self(flag)
    }
}

impl Drop for ReconnectGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

async fn run_event_pump(
    runtime: Arc<TossStreamRuntime>,
    token: SecretValue,
    mut stop_rx: watch::Receiver<bool>,
) {
    loop {
        let outcome = race_two(wait_stopped(&mut stop_rx), runtime.ws.next_step(&token)).await;
        let RaceOutcome::Second(step) = outcome else {
            break;
        };
        match step {
            StreamStep::Active => {}
            StreamStep::AuthLost => {
                runtime.mark_fallback_unless_shutdown();
                break;
            }
            StreamStep::TransientDisconnect => {
                let result = {
                    let _guard = ReconnectGuard::acquire(&runtime.reconnecting);
                    attempt_reconnect(runtime.ws.as_ref(), &token, &mut stop_rx).await
                };
                match result {
                    ReconnectResult::Reconnected => {}
                    ReconnectResult::Stopped => break,
                    ReconnectResult::Fallback => {
                        runtime.ws.disconnect().await;
                        runtime.mark_fallback_unless_shutdown();
                        break;
                    }
                }
            }
        }
    }
}

impl TossStreamRuntime {
    #[must_use]
    pub fn new(
        ws: Arc<dyn StreamClient>,
        accounts: AccountSlot,
        targets: Arc<dyn StreamSymbolTargets>,
    ) -> Self {
        Self {
            ws,
            accounts,
            targets,
            state: RwLock::new(StreamRuntimeState::Idle),
            reconnecting: AtomicBool::new(false),
            control: Mutex::new(RuntimeControl { pump: None }),
            subscribe_lock: Mutex::new(()),
        }
    }

    #[must_use]
    pub fn is_reconnecting(&self) -> bool {
        self.reconnecting.load(Ordering::SeqCst)
    }

    #[must_use]
    pub fn account_count(&self) -> usize {
        self.accounts.current().len()
    }

    #[must_use]
    pub fn state(&self) -> StreamRuntimeState {
        match self.state.read() {
            Ok(guard) => *guard,
            Err(poisoned) => *poisoned.into_inner(),
        }
    }

    fn set_state(&self, next: StreamRuntimeState) {
        match self.state.write() {
            Ok(mut guard) => *guard = next,
            Err(poisoned) => *poisoned.into_inner() = next,
        }
    }

    fn mark_fallback_unless_shutdown(&self) {
        match self.state.write() {
            Ok(mut guard) => {
                if *guard != StreamRuntimeState::Shutdown {
                    *guard = StreamRuntimeState::FallbackRest;
                }
            }
            Err(poisoned) => {
                let mut inner = poisoned.into_inner();
                if *inner != StreamRuntimeState::Shutdown {
                    *inner = StreamRuntimeState::FallbackRest;
                }
            }
        }
    }

    pub fn replace_market_master(&self, master: MasterInstrumentFacts) {
        self.ws.replace_market_master(master);
    }

    async fn stop_pump(&self) {
        let active = self.control.lock().await.pump.take();
        if let Some(pump) = active {
            let _stopped = pump.stop_tx.send(true);
            finish_task(pump.task, Duration::from_millis(STOP_GRACE_MS)).await;
        }
        self.reconnecting.store(false, Ordering::SeqCst);
    }

    async fn start_pump(self: &Arc<Self>, token: &SecretValue) {
        self.stop_pump().await;
        if self.state() == StreamRuntimeState::Shutdown {
            return;
        }
        let cloned = clone_secret(token);
        let (stop_tx, stop_rx) = watch::channel(false);
        let runner = Arc::clone(self);
        let task = tauri::async_runtime::spawn(async move {
            run_event_pump(runner, cloned, stop_rx).await;
        });
        let mut control = self.control.lock().await;
        control.pump = Some(ActivePump { stop_tx, task });
    }

    pub async fn sync_subscriptions(&self) {
        if self.state() == StreamRuntimeState::Shutdown {
            return;
        }
        let _turn = self.subscribe_lock.lock().await;
        if !self.ws.is_connected().await {
            return;
        }
        let accounts = self.accounts.current();
        let symbols = self.targets.symbols().await;
        if self.ws.sync_subscriptions(&accounts, &symbols).await == StreamCallOutcome::Failed {
            self.stop_pump().await;
            self.ws.disconnect().await;
            self.mark_fallback_unless_shutdown();
        }
    }

    pub async fn handle_close(&self) {
        self.stop_pump().await;
        self.ws.disconnect().await;
        if self.state() != StreamRuntimeState::Shutdown {
            self.set_state(StreamRuntimeState::Idle);
        }
    }

    pub async fn handle_reconnect(self: &Arc<Self>, token: &SecretValue) {
        if self.state() == StreamRuntimeState::Shutdown {
            return;
        }
        match self.ws.connect(token).await {
            StreamCallOutcome::Ok => {
                self.set_state(StreamRuntimeState::Connected);
                self.start_pump(token).await;
            }
            StreamCallOutcome::Failed => {
                self.stop_pump().await;
                self.ws.disconnect().await;
                self.mark_fallback_unless_shutdown();
            }
        }
    }

    pub async fn handle_resubscribe(&self) {
        if self.state() != StreamRuntimeState::Connected {
            return;
        }
        self.sync_subscriptions().await;
    }

    pub async fn handle_reconcile_orders(&self, token: &SecretValue) {
        if self.state() != StreamRuntimeState::Connected {
            return;
        }
        if self.ws.reconcile_orders(token).await == StreamCallOutcome::Failed {
            self.stop_pump().await;
            self.ws.disconnect().await;
            self.mark_fallback_unless_shutdown();
        }
    }

    pub async fn shutdown(&self) {
        self.set_state(StreamRuntimeState::Shutdown);
        self.stop_pump().await;
        self.reconnecting.store(false, Ordering::SeqCst);
        self.ws.disconnect().await;
    }

    pub async fn is_connected(&self) -> bool {
        self.ws.is_connected().await
    }
}

#[derive(Clone, Default)]
pub struct TossStreamSlot(Arc<RwLock<Option<Arc<TossStreamRuntime>>>>);

impl fmt::Debug for TossStreamSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TossStreamSlot")
    }
}

impl TossStreamSlot {
    pub fn bind(&self, runtime: Arc<TossStreamRuntime>) {
        match self.0.write() {
            Ok(mut guard) => *guard = Some(runtime),
            Err(poisoned) => *poisoned.into_inner() = Some(runtime),
        }
    }

    #[must_use]
    pub fn get(&self) -> Option<Arc<TossStreamRuntime>> {
        match self.0.read() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct StreamSubscriptionSubscriber(pub TossStreamSlot);

#[must_use]
pub fn stream_subscription_event_kinds() -> BTreeSet<DomainEventKind> {
    BTreeSet::from([
        DomainEventKind::AccountSelectionChanged,
        DomainEventKind::PortfolioSyncRecorded,
        DomainEventKind::WatchlistChanged,
    ])
}

impl StreamSubscriptionSubscriber {
    fn trigger_sync(&self) {
        if let Some(runtime) = self.0.get() {
            let _task = tauri::async_runtime::spawn(async move {
                runtime.sync_subscriptions().await;
            });
        }
    }
}

impl EventSubscriber for StreamSubscriptionSubscriber {
    fn on_event(&self, event: &DomainEvent) -> Result<(), SubscriberFailure> {
        if stream_subscription_event_kinds().contains(&event.kind()) {
            self.trigger_sync();
        }
        Ok(())
    }
}
