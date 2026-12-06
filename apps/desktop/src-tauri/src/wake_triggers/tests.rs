use super::{
    ArrivalLog, PriceMoveInput, StoredTriggerUrgency, TriggerInputs, WakeTriggerHub,
    record_price_moves,
};
use crate::platform::notifier::{
    DisclosureUrgency, DisclosureUrgencyLookup, NotificationDispatch, NotificationEventSubscriber,
};
use application::{
    Clock, CollectedEntry, DailyMove, EventBusBuilder, EventSubscriber, LinkedArrival,
    NewsDataSettings, NewsDataSettingsChange, NewsDataSettingsRepository, Notification,
    PublicationTime, SecretValue, SubscriberFailure, WakeTriggerOutcome,
};
use domain::{
    Currency, Disclosure, DisclosureKey, DomainEvent, DomainEventKind, InstrumentId, KindReceiptNo,
    MovePercent, Nanosecond, NewsBurstCount, NewsItem, NewsSource, NormalizedUrl, NumericInput,
    OffsetSeconds, Price, ReceiptNo, Timestamp, UnixSeconds, UntrustedText, WakeThresholds,
};
use std::collections::BTreeSet;
use std::sync::{Arc, RwLock};
use store_sqlite::{SharedDatabase, SqliteRepositories};

struct FixedClock(Timestamp);

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        self.0
    }
}

fn now() -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(1_796_817_600),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

fn id(raw: &str) -> InstrumentId {
    InstrumentId::try_new(raw).expect("종목")
}

fn receipt(raw: &str) -> ReceiptNo {
    ReceiptNo::Kind(KindReceiptNo::try_new(raw).expect("접수"))
}

fn disclosure(raw: &str, title: &str) -> LinkedArrival {
    LinkedArrival {
        entry: CollectedEntry::Disclosure(Disclosure::new(
            receipt(raw),
            NormalizedUrl::try_new(&format!("https://kind.krx.co.kr/d/{raw}")).expect("주소"),
            UntrustedText::try_new(title).expect("제목"),
            None,
        )),
        published_at: PublicationTime::NotProvided,
        collected_at: now(),
        instruments: vec![id("005930")],
    }
}

fn news(path: &str) -> LinkedArrival {
    LinkedArrival {
        entry: CollectedEntry::News(NewsItem::new(
            NewsSource::Yonhap,
            NormalizedUrl::try_new(&format!("https://www.yna.co.kr/{path}")).expect("주소"),
            UntrustedText::try_new("삼성전자 기사").expect("제목"),
            None,
        )),
        published_at: PublicationTime::Known(now()),
        collected_at: now(),
        instruments: vec![id("005930")],
    }
}

fn price(text: &str) -> Price {
    Price::parse(&NumericInput::try_new(text).expect("입력"), Currency::Krw).expect("가격")
}

#[derive(Default)]
struct Dispatched(RwLock<Vec<Notification>>);

struct DispatchTo(Arc<Dispatched>);

impl NotificationDispatch for DispatchTo {
    fn dispatch(&self, notification: Notification) -> Result<(), SubscriberFailure> {
        self.0
            .0
            .write()
            .map_err(|_poison| SubscriberFailure::Unavailable)?
            .push(notification);
        Ok(())
    }
}

#[derive(Default)]
struct Published(RwLock<Vec<DomainEvent>>);

struct PublishTo(Arc<Published>);

impl EventSubscriber for PublishTo {
    fn on_event(&self, event: &DomainEvent) -> Result<(), SubscriberFailure> {
        self.0
            .0
            .write()
            .map_err(|_poison| SubscriberFailure::Unavailable)?
            .push(event.clone());
        Ok(())
    }
}

struct Opened {
    repositories: Arc<SqliteRepositories>,
    directory: std::path::PathBuf,
}

impl Drop for Opened {
    fn drop(&mut self) {
        let _removed = std::fs::remove_dir_all(&self.directory);
    }
}

async fn opened(name: &str) -> Opened {
    let directory = std::path::PathBuf::from("../../../target/wake-triggers")
        .join(format!("{name}-{}", std::process::id()));
    let _stale = std::fs::remove_dir_all(&directory);
    let shared = SharedDatabase::new();
    let repositories = Arc::new(SqliteRepositories::new(shared.clone()));
    let path = store_sqlite::DatabasePath::new(directory.join("store.db"));
    crate::database::prepare_directory(&path).expect("폴더");
    let database =
        store_sqlite::Database::open(&path, &SecretValue::new(vec![83; 32]), &FixedClock(now()))
            .expect("열기");
    assert!(shared.install(database).await.is_none());
    Opened {
        repositories,
        directory,
    }
}

async fn save_thresholds(repositories: &SqliteRepositories, percent: u8, per_hour: u8) {
    let mut settings = NewsDataSettings::initial();
    settings
        .apply(NewsDataSettingsChange::Wake(WakeThresholds {
            daily_move: MovePercent::try_new(percent).expect("변동"),
            news_per_hour: NewsBurstCount::try_new(per_hour).expect("건수"),
        }))
        .expect("기준");
    let _saved = NewsDataSettingsRepository::store(repositories, &settings)
        .await
        .expect("저장");
}

fn bus(
    repositories: &Arc<SqliteRepositories>,
    dispatched: &Arc<Dispatched>,
    published: &Arc<Published>,
) -> application::EventBus {
    let mut builder = EventBusBuilder::default();
    let _notifier = builder.subscribe(
        NotificationEventSubscriber::<DispatchTo, StoredTriggerUrgency>::subscribed_kinds(),
        NotificationEventSubscriber::new(
            DispatchTo(Arc::clone(dispatched)),
            StoredTriggerUrgency(Arc::clone(repositories)),
        ),
    );
    let _watch = builder.subscribe(
        BTreeSet::from([
            DomainEventKind::DisclosureTriggerRecorded,
            DomainEventKind::PriceMoved,
            DomainEventKind::NewsActivityIncreased,
        ]),
        PublishTo(Arc::clone(published)),
    );
    builder.build()
}

#[derive(Debug, PartialEq, Eq)]
enum Seen {
    Recorded,
    Already,
    NotWaking,
    Quiet,
}

fn seen(outcomes: &[WakeTriggerOutcome]) -> Vec<Seen> {
    outcomes
        .iter()
        .map(|outcome| match outcome {
            WakeTriggerOutcome::Recorded(..) => Seen::Recorded,
            WakeTriggerOutcome::AlreadyRecorded => Seen::Already,
            WakeTriggerOutcome::DisclosureNotWaking(_) => Seen::NotWaking,
            WakeTriggerOutcome::NotTriggered(_) => Seen::Quiet,
        })
        .collect()
}

fn key(raw: &str) -> DisclosureKey {
    DisclosureKey::from_receipt(receipt(raw))
}

#[test]
fn arrival_log_keeps_every_linked_arrival_in_order() {
    let log = ArrivalLog::default();
    assert_eq!(log.arrivals(), Vec::new());
    log.record(news("a"));
    log.record(disclosure("20261207000001", "매매거래정지"));
    assert_eq!(
        log.arrivals(),
        vec![news("a"), disclosure("20261207000001", "매매거래정지")]
    );
}

#[test]
fn unknown_disclosures_are_not_urgent() {
    let repositories = Arc::new(SqliteRepositories::new(SharedDatabase::new()));
    assert_eq!(
        StoredTriggerUrgency(repositories).urgency(&key("20261207000009")),
        DisclosureUrgency::NonUrgent
    );
}

#[test]
fn held_disclosures_wake_and_only_urgent_ones_notify() {
    tauri::async_runtime::block_on(async {
        let opened = opened("disclosures").await;
        let dispatched = Arc::new(Dispatched::default());
        let published = Arc::new(Published::default());
        let events = bus(&opened.repositories, &dispatched, &published);
        let clock = FixedClock(now());
        let inputs = TriggerInputs {
            repositories: opened.repositories.as_ref(),
            clock: &clock,
            events: &events,
        };
        let hub = WakeTriggerHub::default();
        let held = BTreeSet::from([id("005930")]);
        let arrivals = [
            disclosure("20261207000001", "매매거래정지"),
            disclosure("20261207000002", "유상증자결정"),
            disclosure("20261207000003", "분기보고서"),
        ];
        let outcomes = hub
            .record_arrivals(&inputs, &arrivals, &held)
            .await
            .expect("기록");
        assert_eq!(
            seen(&outcomes),
            vec![Seen::Recorded, Seen::Recorded, Seen::NotWaking]
        );
        assert_eq!(
            dispatched.0.read().expect("잠금").as_slice(),
            &[Notification::UrgentDisclosure]
        );
        assert_eq!(
            published.0.read().expect("잠금").as_slice(),
            &[
                DomainEvent::DisclosureTriggerRecorded(key("20261207000001")),
                DomainEvent::DisclosureTriggerRecorded(key("20261207000002")),
            ]
        );
        let unheld = hub
            .record_arrivals(
                &inputs,
                &[disclosure("20261207000004", "매매거래정지")],
                &BTreeSet::new(),
            )
            .await
            .expect("기록");
        assert_eq!(seen(&unheld), vec![Seen::NotWaking]);
        assert_eq!(dispatched.0.read().expect("잠금").len(), 1);
    });
}

#[test]
fn news_bursts_follow_the_saved_hourly_count_across_rounds() {
    tauri::async_runtime::block_on(async {
        let opened = opened("news").await;
        save_thresholds(&opened.repositories, 5, 2).await;
        let dispatched = Arc::new(Dispatched::default());
        let published = Arc::new(Published::default());
        let events = bus(&opened.repositories, &dispatched, &published);
        let clock = FixedClock(now());
        let inputs = TriggerInputs {
            repositories: opened.repositories.as_ref(),
            clock: &clock,
            events: &events,
        };
        let hub = WakeTriggerHub::default();
        let held = BTreeSet::new();
        let first = hub
            .record_arrivals(&inputs, &[news("a")], &held)
            .await
            .expect("기록");
        assert_eq!(seen(&first), vec![Seen::Quiet]);
        let second = hub
            .record_arrivals(&inputs, &[news("b")], &held)
            .await
            .expect("기록");
        assert_eq!(seen(&second), vec![Seen::Recorded]);
        let third = hub
            .record_arrivals(&inputs, &[news("c")], &held)
            .await
            .expect("기록");
        assert_eq!(seen(&third), vec![Seen::Already]);
        assert_eq!(
            published.0.read().expect("잠금").as_slice(),
            &[DomainEvent::NewsActivityIncreased(id("005930"))]
        );
        assert_eq!(
            hub.record_arrivals(&inputs, &[], &held).await,
            Ok(Vec::new())
        );
        assert_eq!(dispatched.0.read().expect("잠금").len(), 0);
    });
}

#[test]
fn held_price_moves_follow_the_saved_daily_percent_once_a_day() {
    tauri::async_runtime::block_on(async {
        let opened = opened("prices").await;
        let dispatched = Arc::new(Dispatched::default());
        let published = Arc::new(Published::default());
        let events = bus(&opened.repositories, &dispatched, &published);
        let clock = FixedClock(now());
        let inputs = TriggerInputs {
            repositories: opened.repositories.as_ref(),
            clock: &clock,
            events: &events,
        };
        let samsung_move = [PriceMoveInput {
            instrument: id("005930"),
            prices: DailyMove {
                previous_close: price("70000"),
                current: price("72800"),
            },
        }];
        let before = record_price_moves(&inputs, &samsung_move)
            .await
            .expect("판정");
        assert_eq!(seen(&before), vec![Seen::Quiet]);
        save_thresholds(&opened.repositories, 3, 5).await;
        let triggered = record_price_moves(&inputs, &samsung_move)
            .await
            .expect("판정");
        assert_eq!(seen(&triggered), vec![Seen::Recorded]);
        let again = record_price_moves(&inputs, &samsung_move)
            .await
            .expect("판정");
        assert_eq!(seen(&again), vec![Seen::Already]);
        assert_eq!(
            published.0.read().expect("잠금").as_slice(),
            &[DomainEvent::PriceMoved(id("005930"))]
        );
        assert_eq!(dispatched.0.read().expect("잠금").len(), 0);
        assert_eq!(record_price_moves(&inputs, &[]).await, Ok(Vec::new()));
    });
}
