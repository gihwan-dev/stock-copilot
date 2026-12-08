#[cfg(test)]
mod tests {
    use src_tauri::{
        database::{DatabaseFactory, DatabaseStatus},
        ipc::{dashboard_research::DashboardReader, state::ScreenState},
        lifecycle::Lifecycle,
        ports::{PortTypes, Ports},
        product_events::UiEventSlot,
        unavailable::{Unavailable, UnavailableFeed},
    };
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use store_sqlite::{Database, DatabasePath, SharedDatabase, SqliteRepositories};
    use tauri::Manager;
    use tauri::test::{mock_builder, mock_context, noop_assets};
    use testkit_ports::memory::MemoryReply;

    #[derive(Debug)]
    struct StartupTestPorts;

    impl PortTypes for StartupTestPorts {
        type BrokerRead = testkit_ports::scripted::ScriptedBrokerRead;
        type MarketInfo = Unavailable;
        type MacroSeries = Unavailable;
        type NewsFeed = UnavailableFeed;
        type Fundamentals = Unavailable;
        type AiProvider = testkit_ports::chat_fakes::ScriptedAiProvider;
        type ChatRepository = testkit_ports::chat_fakes::MemoryChatRepository;
        type ChatRunLedger = testkit_ports::chat_fakes::MemoryChatRunLedger;
        type ChatQueuePort = testkit_ports::chat_fakes::ScriptedChatQueue;
        type WarmChatRuntime = testkit_ports::chat_fakes::ScriptedWarmChatRuntime;
        type AiJobQueue = scheduler::DisabledAiJobQueue;
        type PortfolioRepository = testkit_ports::memory::MemoryPortfolioRepository;
        type TransactionRepository = Unavailable;
        type MarketDataRepository = Unavailable;
        type NewsRepository = Unavailable;
        type ThesisRepository = Unavailable;
        type EstimateRepository = Unavailable;
        type SignalRepository = Unavailable;
        type ProposalRepository = Unavailable;
        type ValuationRepository = Unavailable;
        type SettingsRepository = testkit_ports::memory::MemorySettingsRepository;
        type AuditLog = Unavailable;
        type SecretStore = testkit_ports::system_fakes::MemorySecretStore;
        type Clock = testkit_ports::SteppedClock;
        type Notifier = Unavailable;
        type UserPresence = testkit_ports::ScriptedPresence;
    }

    fn startup_ports(db_path: std::path::PathBuf) -> Ports<StartupTestPorts> {
        let ts = domain::Timestamp::from_parts(
            domain::UnixSeconds::new(1_700_000_000),
            domain::Nanosecond::new(0),
            domain::OffsetSeconds::new(0),
        )
        .expect("시각");
        let clock = Arc::new(testkit_ports::SteppedClock::new(ts));
        let factory_clock = Arc::clone(&clock);
        Ports {
            broker_read: Arc::new(testkit_ports::scripted::ScriptedBrokerRead::default()),
            market_info: Arc::new(Unavailable),
            macro_series: Arc::new(Unavailable),
            news_feeds: Vec::new(),
            fundamentals: Arc::new(Unavailable),
            ai_provider: Arc::new(testkit_ports::chat_fakes::ScriptedAiProvider::default()),
            chat_repository: Arc::new(testkit_ports::chat_fakes::MemoryChatRepository::default()),
            chat_ledger: Arc::new(testkit_ports::chat_fakes::MemoryChatRunLedger::default()),
            chat_queue: Arc::new(testkit_ports::chat_fakes::ScriptedChatQueue::default()),
            warm_chat: Arc::new(testkit_ports::chat_fakes::ScriptedWarmChatRuntime::default()),
            ai_jobs: Arc::new(scheduler::DisabledAiJobQueue),
            portfolios: Arc::new(testkit_ports::memory::MemoryPortfolioRepository::default()),
            transactions: Arc::new(Unavailable),
            market_data: Arc::new(Unavailable),
            news: Arc::new(Unavailable),
            theses: Arc::new(Unavailable),
            estimates: Arc::new(Unavailable),
            signals: Arc::new(Unavailable),
            proposals: Arc::new(Unavailable),
            valuations: Arc::new(Unavailable),
            settings: Arc::new(testkit_ports::memory::MemorySettingsRepository::default()),
            audit: Arc::new(Unavailable),
            secrets: Arc::new(testkit_ports::system_fakes::MemorySecretStore::default()),
            clock,
            notifier: Arc::new(Unavailable),
            presence: Arc::new(testkit_ports::ScriptedPresence::new([], [])),
            events: Arc::new(application::EventBusBuilder::default().build()),
            saved_accounts: src_tauri::broker_link::AccountSlot::default(),
            database: Arc::new(DatabaseFactory(Box::new(move |_requested, key| {
                Database::open(
                    &DatabasePath::new(db_path.clone()),
                    &key,
                    factory_clock.as_ref(),
                )
            }))),
        }
    }

    fn script_ready_startup(test_ports: &Ports<StartupTestPorts>) {
        test_ports
            .secrets
            .script_load()
            .push(MemoryReply::Return(Ok(Some(
                application::SecretValue::new(vec![0x33_u8; 32]),
            ))));
        test_ports
            .settings
            .script_profile()
            .push(MemoryReply::Return(Ok(None)));
        test_ports
            .settings
            .script_risk_settings()
            .push(MemoryReply::Return(Ok(None)));
        test_ports
            .broker_read
            .script_accounts()
            .push(Ok(domain::BrokerAccountRows::try_new(vec![]).expect("계좌")));
    }

    fn verify_ready_state(
        handle: &tauri::AppHandle<tauri::test::MockRuntime>,
        shared: &SharedDatabase,
    ) {
        assert_eq!(*handle.state::<DatabaseStatus>(), DatabaseStatus::Ready);
        assert!(handle.try_state::<ScreenState>().is_some());
        assert!(handle.try_state::<DashboardReader>().is_some());
        tauri::async_runtime::block_on(async {
            let is_open = shared.read().await.is_some();
            assert!(is_open);
            handle.state::<Lifecycle>().shutdown().await;
        });
        handle
            .get_webview_window("main")
            .expect("주 창")
            .close()
            .expect("창 닫기");
    }

    #[test]
    fn build_app_installs_ready_database_and_screen_states_during_setup() {
        let dir = std::path::PathBuf::from("../../../target/test-startup-persistence")
            .join(format!("run-{}", std::process::id()));
        let _created = std::fs::create_dir_all(&dir);
        let db_file = dir.join("startup.db");
        let _removed = std::fs::remove_file(&db_file);

        let test_ports = startup_ports(db_file);
        script_ready_startup(&test_ports);
        let shared = SharedDatabase::new();
        let repositories = Arc::new(SqliteRepositories::new(shared.clone()));
        let ui_events = Arc::new(UiEventSlot::<tauri::test::MockRuntime>::default());

        let mut context = mock_context(noop_assets());
        context
            .config_mut()
            .app
            .windows
            .push(tauri::utils::config::WindowConfig::default());

        let app = src_tauri::build_app(
            mock_builder()
                .manage(Arc::clone(&repositories))
                .manage(Arc::clone(&ui_events)),
            test_ports,
            context,
        )
        .expect("조립");

        let checked = Arc::new(AtomicBool::new(false));
        let checked_in_run = Arc::clone(&checked);
        let code = app.run_return(move |handle, event| match event {
            tauri::RunEvent::Ready => {
                verify_ready_state(handle, &shared);
                checked_in_run.store(true, Ordering::SeqCst);
            }
            tauri::RunEvent::ExitRequested { .. } => {
                assert!(
                    handle
                        .state::<Lifecycle>()
                        .outcome()
                        .try_lock()
                        .expect("종료")
                        .is_some()
                );
            }
            tauri::RunEvent::Exit
            | tauri::RunEvent::WindowEvent { .. }
            | tauri::RunEvent::WebviewEvent { .. }
            | tauri::RunEvent::Resumed
            | tauri::RunEvent::MainEventsCleared
            | tauri::RunEvent::Opened { .. }
            | tauri::RunEvent::MenuEvent(_)
            | tauri::RunEvent::Reopen { .. }
            | _ => {}
        });
        assert_eq!(code, 0_i32);
        assert!(checked.load(Ordering::SeqCst));
        let _cleaned = std::fs::remove_dir_all(&dir);
    }
}
