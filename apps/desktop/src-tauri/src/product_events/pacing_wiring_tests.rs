use super::{
    PRICE_TICK_INTERVAL, PriceTickPacing, TickAdmission, route_price_tick, trailing_delivery,
};
use application::{Clock, EventSubscriber, SubscriberFailure};
use domain::{DomainEvent, InstrumentId, Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, RwLock};
use std::time::Duration;

struct StillClock;

impl Clock for StillClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(1_000),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각")
    }
}

#[derive(Default)]
struct RecordingBridge(RwLock<Vec<DomainEvent>>);

impl RecordingBridge {
    fn delivered(&self) -> Vec<DomainEvent> {
        self.0.read().expect("잠금").clone()
    }
}

impl EventSubscriber for RecordingBridge {
    fn on_event(&self, event: &DomainEvent) -> Result<(), SubscriberFailure> {
        if let Ok(mut seen) = self.0.write() {
            seen.push(event.clone());
        }
        Ok(())
    }
}

type Scheduled = RwLock<Vec<(Duration, Arc<PriceTickPacing>, DomainEvent)>>;

fn price(symbol: &str) -> DomainEvent {
    DomainEvent::PriceUpdated(InstrumentId::try_new(symbol).expect("종목"))
}

fn pacing() -> Arc<PriceTickPacing> {
    Arc::new(PriceTickPacing::new(
        Arc::new(StillClock),
        PRICE_TICK_INTERVAL,
    ))
}

fn route(
    bridge: &RecordingBridge,
    gate: Option<&Arc<PriceTickPacing>>,
    event: &DomainEvent,
    scheduled: &Scheduled,
) {
    let routed = route_price_tick(bridge, gate, event, |wait, held, pending| {
        if let Ok(mut queue) = scheduled.write() {
            queue.push((wait, held, pending));
        }
    });
    assert_eq!(routed, Ok(()));
}

fn scheduled_count(scheduled: &Scheduled) -> usize {
    scheduled.read().expect("잠금").len()
}

#[test]
fn a_burst_of_price_ticks_sends_one_now_schedules_one_trailing_and_drops_the_rest() {
    let bridge = RecordingBridge::default();
    let gate = pacing();
    let scheduled = Scheduled::default();
    for symbol in ["005930", "000660", "035420", "005380"] {
        route(&bridge, Some(&gate), &price(symbol), &scheduled);
    }
    assert_eq!(bridge.delivered(), vec![price("005930")]);
    let queue = scheduled.read().expect("예약").clone();
    assert_eq!(queue.len(), 1_usize);
    let (wait, _held, pending) = queue.first().expect("뒤따름");
    assert_eq!(*wait, PRICE_TICK_INTERVAL);
    assert_eq!(*pending, price("000660"));
}

#[test]
fn events_other_than_price_ticks_are_never_paced() {
    let bridge = RecordingBridge::default();
    let gate = pacing();
    let scheduled = Scheduled::default();
    route(&bridge, Some(&gate), &price("005930"), &scheduled);
    for _repeat in 0_u8..3_u8 {
        route(
            &bridge,
            Some(&gate),
            &DomainEvent::SettingsChanged,
            &scheduled,
        );
    }
    assert_eq!(
        bridge.delivered(),
        vec![
            price("005930"),
            DomainEvent::SettingsChanged,
            DomainEvent::SettingsChanged,
            DomainEvent::SettingsChanged,
        ]
    );
    assert_eq!(scheduled_count(&scheduled), 0_usize);
}

#[test]
fn without_pacing_every_price_tick_is_sent_at_once() {
    let bridge = RecordingBridge::default();
    let scheduled = Scheduled::default();
    for symbol in ["005930", "000660", "035420"] {
        route(&bridge, None, &price(symbol), &scheduled);
    }
    assert_eq!(bridge.delivered().len(), 3_usize);
    assert_eq!(scheduled_count(&scheduled), 0_usize);
}

#[test]
fn the_trailing_delivery_sends_the_pending_tick_and_reopens_the_gate() {
    let bridge = RecordingBridge::default();
    let gate = pacing();
    assert_eq!(gate.admit(), TickAdmission::Now);
    assert_eq!(gate.admit(), TickAdmission::After(PRICE_TICK_INTERVAL));
    assert_eq!(gate.admit(), TickAdmission::Skip);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("런타임");
    runtime.block_on(trailing_delivery(
        Duration::ZERO,
        &gate,
        Some(&bridge),
        &price("000660"),
    ));
    assert_eq!(bridge.delivered(), vec![price("000660")]);
    assert_eq!(gate.admit(), TickAdmission::After(PRICE_TICK_INTERVAL));
}

#[test]
fn a_trailing_delivery_without_a_bridge_still_reopens_the_gate() {
    let gate = pacing();
    assert_eq!(gate.admit(), TickAdmission::Now);
    assert_eq!(gate.admit(), TickAdmission::After(PRICE_TICK_INTERVAL));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("런타임");
    runtime.block_on(trailing_delivery::<RecordingBridge>(
        Duration::ZERO,
        &gate,
        None,
        &price("000660"),
    ));
    assert_eq!(gate.admit(), TickAdmission::After(PRICE_TICK_INTERVAL));
}

struct ForwardingBridge(Sender<DomainEvent>);

impl EventSubscriber for ForwardingBridge {
    fn on_event(&self, event: &DomainEvent) -> Result<(), SubscriberFailure> {
        let _sent = self.0.send(event.clone());
        Ok(())
    }
}

const SHORTEST_WAIT: Duration = Duration::from_nanos(1);
const GIVE_UP: Duration = Duration::from_secs(30);

type Slot = super::UiEventSlot<tauri::test::MockRuntime, ForwardingBridge>;

fn wired_slot() -> (Arc<Slot>, Receiver<DomainEvent>) {
    let (sender, received) = channel();
    let slot: Arc<Slot> = Arc::new(super::UiEventSlot::default());
    assert_eq!(
        slot.pace_price_ticks(PriceTickPacing::new(Arc::new(StillClock), SHORTEST_WAIT)),
        super::UiEventBinding::Bound
    );
    assert_eq!(
        slot.pace_price_ticks(PriceTickPacing::new(
            Arc::new(StillClock),
            PRICE_TICK_INTERVAL
        )),
        super::UiEventBinding::AlreadyBound
    );
    assert_eq!(
        slot.attach(ForwardingBridge(sender)),
        super::UiEventBinding::Bound
    );
    (slot, received)
}

#[test]
fn the_bridged_subscriber_sends_the_leading_tick_other_events_and_one_trailing_tick() {
    let (slot, received) = wired_slot();
    let subscriber = super::BridgedUiEvents(Arc::clone(&slot));
    for event in [
        price("005930"),
        DomainEvent::SettingsChanged,
        price("000660"),
        price("035420"),
        price("005380"),
    ] {
        assert_eq!(subscriber.on_event(&event), Ok(()));
    }
    let mut delivered = Vec::new();
    while delivered.len() < 3_usize {
        delivered.push(received.recv_timeout(GIVE_UP).expect("전달"));
    }
    assert_eq!(
        delivered,
        vec![
            price("005930"),
            DomainEvent::SettingsChanged,
            price("000660"),
        ]
    );
    assert_eq!(received.try_recv(), Err(TryRecvError::Empty));
    let gate = slot.price_pacing.get().expect("페이싱");
    assert_eq!(gate.admit(), TickAdmission::After(SHORTEST_WAIT));
}
