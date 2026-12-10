use crate::ai_runtime::WarmChatSlot;
use crate::audit_queue::AuditEventQueue;
use crate::ipc::event_bridge::UiEventBridge;
use crate::order_tracking::{HoldingsSyncSlot, OrderTrackingSlot};
use crate::platform::notifier::{DisclosureUrgency, DisclosureUrgencyLookup};
use crate::toss_stream::TossStreamSlot;
use application::{AuditEntry, AuditEventSink, AuditLog, EventSubscriber, SubscriberFailure};
use domain::{DisclosureKey, DomainEvent, DomainEventKind};
use std::collections::BTreeSet;
use std::marker::PhantomData;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tauri::Runtime;

mod price_pacing;
pub use price_pacing::{PRICE_TICK_INTERVAL, PriceTickPacing, TickAdmission};

#[must_use]
pub fn ui_event_kinds() -> BTreeSet<DomainEventKind> {
    BTreeSet::from([
        DomainEventKind::PortfolioSyncRecorded,
        DomainEventKind::TransactionsSyncRecorded,
        DomainEventKind::PriceUpdated,
        DomainEventKind::PriceMoved,
        DomainEventKind::DisclosureArrived,
        DomainEventKind::NewsActivityIncreased,
        DomainEventKind::ProposalCreated,
        DomainEventKind::ProposalExpired,
        DomainEventKind::ProposalApproved,
        DomainEventKind::ProposalRejected,
        DomainEventKind::ProposalSkipped,
        DomainEventKind::OrderSubmitted,
        DomainEventKind::OrderOutcomeUnknown,
        DomainEventKind::BrokerConnectionChanged,
        DomainEventKind::SettingsChanged,
        DomainEventKind::PolicyChanged,
        DomainEventKind::OrderSwitchChanged,
        DomainEventKind::WatchlistChanged,
        DomainEventKind::ThesisUpdated,
        DomainEventKind::SelfCheckChanged,
        DomainEventKind::MarketSessionChanged,
        DomainEventKind::SignalRaised,
        DomainEventKind::SignalCleared,
        DomainEventKind::EstimateSubmitted,
        DomainEventKind::EstimateResolved,
        DomainEventKind::ValuationSnapshotTaken,
        DomainEventKind::OrderRejected,
        DomainEventKind::OrderOutcomeResolved,
        DomainEventKind::OrderFilled,
        DomainEventKind::OrderCancelled,
        DomainEventKind::OrderModified,
        DomainEventKind::CollectionFinished,
        DomainEventKind::NewsClusterGrew,
        DomainEventKind::AiBudgetChanged,
        DomainEventKind::AccountSelectionChanged,
        DomainEventKind::StoredDataChanged,
        DomainEventKind::FxRateUpdated,
        DomainEventKind::DisclosureTriggerRecorded,
        DomainEventKind::SourceStatusChanged,
        DomainEventKind::AiJobFinished,
        DomainEventKind::BriefingFinished,
    ])
}

#[derive(Debug)]
pub struct UiEventSlot<R: Runtime, B = UiEventBridge<R>> {
    bridge: OnceLock<B>,
    price_pacing: OnceLock<Arc<PriceTickPacing>>,
    stream: TossStreamSlot,
    tracking: OrderTrackingSlot,
    holdings_sync: HoldingsSyncSlot,
    warm_chat: WarmChatSlot,
    runtime: PhantomData<fn() -> R>,
}

impl<R: Runtime, B> Default for UiEventSlot<R, B> {
    fn default() -> Self {
        Self {
            bridge: OnceLock::new(),
            price_pacing: OnceLock::new(),
            stream: TossStreamSlot::default(),
            tracking: OrderTrackingSlot::default(),
            holdings_sync: HoldingsSyncSlot::default(),
            warm_chat: WarmChatSlot::default(),
            runtime: PhantomData,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiEventBinding {
    Bound,
    AlreadyBound,
}

impl<R: Runtime> UiEventSlot<R> {
    pub fn bind(&self, bridge: UiEventBridge<R>) -> UiEventBinding {
        self.attach(bridge)
    }
}

impl<R: Runtime, B> UiEventSlot<R, B> {
    pub fn attach(&self, bridge: B) -> UiEventBinding {
        match self.bridge.set(bridge) {
            Ok(()) => UiEventBinding::Bound,
            Err(_existing) => UiEventBinding::AlreadyBound,
        }
    }

    pub fn pace_price_ticks(&self, pacing: PriceTickPacing) -> UiEventBinding {
        match self.price_pacing.set(Arc::new(pacing)) {
            Ok(()) => UiEventBinding::Bound,
            Err(_existing) => UiEventBinding::AlreadyBound,
        }
    }

    #[must_use]
    pub fn stream_slot(&self) -> TossStreamSlot {
        self.stream.clone()
    }

    #[must_use]
    pub fn tracking_slot(&self) -> OrderTrackingSlot {
        self.tracking.clone()
    }

    #[must_use]
    pub fn holdings_sync_slot(&self) -> HoldingsSyncSlot {
        self.holdings_sync.clone()
    }

    #[must_use]
    pub fn warm_chat_slot(&self) -> WarmChatSlot {
        self.warm_chat.clone()
    }
}

#[derive(Debug)]
pub struct BridgedUiEvents<R: Runtime, B = UiEventBridge<R>>(pub Arc<UiEventSlot<R, B>>);

fn route_price_tick<
    E: EventSubscriber,
    Later: FnOnce(Duration, Arc<PriceTickPacing>, DomainEvent),
>(
    bridge: &E,
    pacing: Option<&Arc<PriceTickPacing>>,
    event: &DomainEvent,
    later: Later,
) -> Result<(), SubscriberFailure> {
    match (event, pacing) {
        (DomainEvent::PriceUpdated(_), Some(gate)) => match gate.admit() {
            TickAdmission::Now => bridge.on_event(event),
            TickAdmission::After(wait) => {
                later(wait, Arc::clone(gate), event.clone());
                Ok(())
            }
            TickAdmission::Skip => Ok(()),
        },
        _ => bridge.on_event(event),
    }
}

async fn trailing_delivery<E: EventSubscriber>(
    wait: Duration,
    gate: &PriceTickPacing,
    emitter: Option<&E>,
    pending: &DomainEvent,
) {
    tokio::time::sleep(wait).await;
    gate.fire();
    if let Some(found) = emitter {
        let _sent = found.on_event(pending);
    }
}

impl<R: Runtime, B: EventSubscriber + 'static> EventSubscriber for BridgedUiEvents<R, B> {
    fn on_event(&self, event: &DomainEvent) -> Result<(), SubscriberFailure> {
        let Some(bridge) = self.0.bridge.get() else {
            return Ok(());
        };
        route_price_tick(
            bridge,
            self.0.price_pacing.get(),
            event,
            |wait, gate, pending| {
                let later = Arc::clone(&self.0);
                let _task = tauri::async_runtime::spawn(async move {
                    trailing_delivery(wait, &gate, later.bridge.get(), &pending).await;
                });
            },
        )
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RecordedTriggerUrgency;

impl DisclosureUrgencyLookup for RecordedTriggerUrgency {
    fn urgency(&self, _key: &DisclosureKey) -> DisclosureUrgency {
        DisclosureUrgency::Urgent
    }
}

pub struct FlushingAuditSink<A> {
    queue: AuditEventQueue,
    audit: Arc<A>,
    order: Arc<tokio::sync::Mutex<()>>,
}

impl<A> std::fmt::Debug for FlushingAuditSink<A> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FlushingAuditSink")
    }
}

impl<A: AuditLog + 'static> FlushingAuditSink<A> {
    #[must_use]
    pub fn new(queue: AuditEventQueue, audit: Arc<A>) -> Self {
        Self {
            queue,
            audit,
            order: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    pub async fn flush(&self) -> Result<usize, application::SystemPortError> {
        flush_in_order(&self.order, &self.queue, self.audit.as_ref()).await
    }
}

async fn flush_in_order<A: AuditLog>(
    order: &tokio::sync::Mutex<()>,
    queue: &AuditEventQueue,
    audit: &A,
) -> Result<usize, application::SystemPortError> {
    let _turn = order.lock().await;
    queue.flush(audit).await
}

impl<A: AuditLog + 'static> AuditEventSink for FlushingAuditSink<A> {
    fn enqueue(&self, entry: AuditEntry) -> Result<(), SubscriberFailure> {
        self.queue.enqueue(entry)?;
        let queue = self.queue.clone();
        let audit = Arc::clone(&self.audit);
        let order = Arc::clone(&self.order);
        let _task = tauri::async_runtime::spawn(async move {
            let _flushed = flush_in_order(&order, &queue, audit.as_ref()).await;
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod pacing_wiring_tests;
