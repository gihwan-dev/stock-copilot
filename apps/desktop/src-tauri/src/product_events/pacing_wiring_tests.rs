use super::{
    PRICE_TICK_INTERVAL, PriceTickPacing, TickAdmission, route_price_tick, trailing_delivery,
};
use application::{Clock, EventSubscriber, SubscriberFailure};
use domain::{DomainEvent, InstrumentId, Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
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

fn wired_app() -> (
    tauri::App<tauri::test::MockRuntime>,
    super::BridgedUiEvents<tauri::test::MockRuntime>,
    std::sync::mpsc::Receiver<String>,
) {
    use tauri::Listener;
    use tauri_specta::Event;
    let app = tauri::test::mock_builder()
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("시험 앱");
    crate::ipc::registry::specta_builder::<tauri::test::MockRuntime>().mount_events(&app);
    let (sender, receiver) = std::sync::mpsc::channel();
    let _listener = app
        .handle()
        .listen_any(crate::ipc::event::UiEvent::NAME, move |event| {
            let _sent = sender.send(event.payload().to_owned());
        });
    let slot = Arc::new(super::UiEventSlot::default());
    assert_eq!(
        slot.pace_price_ticks(PriceTickPacing::new(
            Arc::new(StillClock),
            Duration::from_millis(50)
        )),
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
        slot.bind(crate::ipc::event_bridge::UiEventBridge::new(
            app.handle().clone()
        )),
        super::UiEventBinding::Bound
    );
    (app, super::BridgedUiEvents(slot), receiver)
}

#[test]
fn the_bridged_subscriber_paces_price_ticks_and_sends_the_trailing_one_later() {
    let (_app, subscriber, receiver) = wired_app();
    for symbol in ["005930", "000660", "035420"] {
        assert_eq!(subscriber.on_event(&price(symbol)), Ok(()));
    }
    assert_eq!(subscriber.on_event(&DomainEvent::SettingsChanged), Ok(()));
    let wait = Duration::from_secs(2);
    assert_eq!(
        receiver.recv_timeout(wait).expect("앞 틱"),
        r#"{"PriceUpdated":"005930"}"#
    );
    assert_eq!(
        receiver.recv_timeout(wait).expect("설정 변경"),
        r#""SettingsChanged""#
    );
    assert_eq!(
        receiver.recv_timeout(wait).expect("뒤따름 틱"),
        r#"{"PriceUpdated":"000660"}"#
    );
    assert!(
        receiver.recv_timeout(Duration::from_millis(300)).is_err(),
        "묶인 나머지 틱은 보내지 않는다"
    );
}
