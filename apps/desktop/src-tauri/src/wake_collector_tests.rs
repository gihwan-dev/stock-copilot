use application::{
    AiReadPolicy, AliasName, Clock, CollectedEntry, CollectedObservation, ConditionalGet,
    DataAvailability, EventSubscriber, FeedCursor, FeedSource, InformationError, NewsDataSettings,
    NewsDataSettingsChange, NewsDataSettingsRepository, NewsFeed, NewsMetadata, PublicationTime,
    Retention, SecretValue, StockAlias, SubscriberFailure, UserAgentRequirement,
};
use domain::{
    DomainEvent, DomainEventKind, InstrumentId, MovePercent, NewsBurstCount, NewsItem, NewsSource,
    NormalizedUrl, UntrustedText, WakeThresholds,
};
use src_tauri::collected_links::CollectedLinker;
use src_tauri::platform::collector::{AppFeedRunner, FeedRunner};
use src_tauri::platform::notifier::{FilteredNotifier, NotificationPreferences};
use src_tauri::platform::system_notification::SystemNotificationDelivery;
use src_tauri::wake_triggers::WakeTriggerHub;
use std::collections::BTreeSet;
use std::sync::{Arc, RwLock};
use store_sqlite::{SharedDatabase, SqliteRepositories};

type Items = DataAvailability<(Vec<CollectedObservation>, FeedCursor)>;

struct BurstFeed(RwLock<Option<Items>>);

impl NewsFeed for BurstFeed {
    fn source(&self) -> FeedSource {
        FeedSource::News(NewsSource::Yonhap)
    }
    fn metadata(&self) -> NewsMetadata {
        NewsMetadata::new(
            Retention::NotStored,
            AiReadPolicy::TitleOnly,
            ConditionalGet::Unsupported,
            UserAgentRequirement::Standard,
        )
    }
    fn new_items(
        &self,
        _since: FeedCursor,
    ) -> impl Future<Output = Result<Items, InformationError>> + Send {
        let reply = match self.0.write() {
            Ok(mut guard) => guard.take(),
            Err(poisoned) => poisoned.into_inner().take(),
        };
        std::future::ready(Ok(reply.unwrap_or(DataAvailability::NoData)))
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

fn samsung() -> InstrumentId {
    InstrumentId::try_new("005930").expect("종목")
}

fn burst(clock: &platform_macos::SystemClock) -> BurstFeed {
    let observations = ["a", "b"]
        .into_iter()
        .map(|path| {
            CollectedObservation::new(
                CollectedEntry::News(NewsItem::new(
                    NewsSource::Yonhap,
                    NormalizedUrl::try_new(&format!("https://www.yna.co.kr/wake/{path}"))
                        .expect("주소"),
                    UntrustedText::try_new("삼성전자 대규모 계약").expect("제목"),
                    None,
                )),
                PublicationTime::Known(clock.now()),
                clock.now(),
            )
        })
        .collect();
    BurstFeed(RwLock::new(Some(DataAvailability::Available((
        observations,
        FeedCursor::Start,
    )))))
}

fn saved_settings() -> NewsDataSettings {
    let mut settings = NewsDataSettings::initial();
    settings
        .apply(NewsDataSettingsChange::AddAlias(StockAlias {
            instrument: samsung(),
            alias: AliasName::try_new("삼성전자").expect("약칭"),
        }))
        .expect("약칭");
    settings
        .apply(NewsDataSettingsChange::Wake(WakeThresholds {
            daily_move: MovePercent::try_new(5).expect("변동"),
            news_per_hour: NewsBurstCount::try_new(2).expect("건수"),
        }))
        .expect("기준");
    settings
}

#[test]
fn collected_news_burst_records_a_wake_trigger_with_the_saved_hourly_count() {
    let shared = SharedDatabase::new();
    let repositories = Arc::new(SqliteRepositories::new(shared.clone()));
    let published = Arc::new(Published::default());
    let mut builder = application::EventBusBuilder::default();
    let _watch = builder.subscribe(
        BTreeSet::from([
            DomainEventKind::NewsActivityIncreased,
            DomainEventKind::DisclosureTriggerRecorded,
            DomainEventKind::PriceMoved,
        ]),
        PublishTo(Arc::clone(&published)),
    );
    let events = Arc::new(builder.build());
    let clock = Arc::new(platform_macos::SystemClock::new().expect("시계"));
    let notifier = Arc::new(FilteredNotifier::new(
        SystemNotificationDelivery::<tauri::Wry>::new(Arc::default()),
        NotificationPreferences::default(),
    ));
    let ai = super::ai_composition_tests::without_claude(&clock, &events, &repositories);
    let toss = super::product_toss(&clock, &events, &repositories).expect("토스 조립");
    let ports: src_tauri::ports::Ports<super::AppPortTypes> =
        super::product_ports(&repositories, (notifier, &toss), &clock, events, ai);
    let app = tauri::test::mock_builder()
        .manage(ports)
        .manage(Arc::new(WakeTriggerHub::default()))
        .manage(CollectedLinker(Arc::new(super::AliasTitleLinker)))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("앱");
    let runner = AppFeedRunner::<tauri::test::MockRuntime, super::AppPortTypes, BurstFeed>::new(
        app.handle().clone(),
        repositories.as_ref().clone(),
        burst(&clock),
    );
    let directory = std::path::PathBuf::from("../../../target/wake-collector")
        .join(format!("burst-{}", std::process::id()));
    tauri::async_runtime::block_on(async {
        let path = store_sqlite::DatabasePath::new(directory.join("store.db"));
        src_tauri::database::prepare_directory(&path).expect("폴더");
        let database =
            store_sqlite::Database::open(&path, &SecretValue::new(vec![83; 32]), clock.as_ref())
                .expect("열기");
        assert!(shared.install(database).await.is_none());
        let _saved = NewsDataSettingsRepository::store(repositories.as_ref(), &saved_settings())
            .await
            .expect("설정");
        let collected = runner.collect(FeedCursor::Start).await.expect("수집");
        assert_eq!(*collected.news.as_u32(), 2);
        let _closed = shared.close().await;
    });
    assert_eq!(
        published.0.read().expect("잠금").as_slice(),
        &[DomainEvent::NewsActivityIncreased(samsung())]
    );
    let _cleaned = std::fs::remove_dir_all(&directory);
}
