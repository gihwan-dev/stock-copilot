use application::{AiProvider, AiRunId, ChatHistory, InformationError, RunSpec};
use src_tauri::ai_commands::{
    AppCommandDeps, AppCommandSlot, AuditedAiJournal, CurrentProposalCheck, ProposalCheckState,
    register_app_commands,
};
use src_tauri::ai_runtime::{
    AiAvailability, AttachableAi, BridgeLocation, ChatTurnBook, CliVersionGate,
    FileVerifiedCliVersions, LateAi, McpAttachedAi, McpRunLink, McpServerHost, McpServerHostParts,
    ObservedAi, ObserverFuture, ProviderGateStanding, RoutedAi, RunMetadataBook,
    ScheduledRunTracker, ScheduledSlotDisposition, VersionGuardedAi, VersionGuardedStream,
    WarmBoxFuture, WarmChatLifecycle, WarmChatPool, WarmChatSettingsSubscriber, WarmChatSlot,
    WarmHandle, WarmLiveness, WarmPrewarmCancel, WarmPrewarmProbe, WarmProviderBackend,
    WarmRefillMode, WebModelBoard, warm_chat_event_kinds,
};
use src_tauri::antigravity::{AntigravityConfig, AntigravityHostEnvironment, AntigravityProvider};
use src_tauri::audit_queue::AuditEventQueue;
use src_tauri::broker_link::{AccountSelector, BrokerMarketTools};
use src_tauri::collected_links::{CollectedLinker, TitleLinker};
use src_tauri::deep_research_flow::{
    DeepResearchFlowParts, DeepResearchFlowSlot, ProductDeepResearchCycle,
};
use src_tauri::estimate_flow::{
    BackgroundQuota, CalendarDays, EstimateFlow, EstimateFlowParts, EstimateFlowSlot,
    EstimateRunBook, ProductEstimateFlow, ProductMaterials, UnavailableEstimateFlow,
};
use src_tauri::holdings_link::{
    HoldingsListener, InstrumentDirectory, InstrumentMasterFeed, MasterRefresh, PortsHoldingsSync,
    SavedMaster,
};
use src_tauri::ipc::ai_settings::{AiControls, AiSettingsIpcState, BudgetApplied};
use src_tauri::ipc::briefing::BriefingIpcState;
use src_tauri::ipc::important_disclosures::ImportantDisclosureIpcState;
use src_tauri::ipc::instruments::InstrumentsIpcState;
use src_tauri::ipc::journal::JournalIpcState;
use src_tauri::ipc::live_telemetry::LiveTelemetryClock;
use src_tauri::ipc::news_settings::NewsSettingsIpcState;
use src_tauri::ipc::open_external::ExternalLinkRuntime;
use src_tauri::ipc::order_approval::{OrderApprovalRuntime, SubmissionCompletion};
use src_tauri::ipc::public_ip::{LookupFailed, PublicIpLookup, PublicIpRuntime, TextClipboard};
use src_tauri::ipc::rule_scorecard::{RuleScorecardIpcState, RuleSignalExportIpcState};
use src_tauri::ipc::scorecard::ScorecardIpcState;
use src_tauri::ipc::self_check::{
    AiLimit, AiStatusProbe, ClaudeInstall, SelfCheckBoard, SelfCheckIpcState,
};
use src_tauri::ipc::signals::{MarketCalendars, SignalsIpcState};
use src_tauri::ipc::state::BoxFuture;
use src_tauri::ipc::system_data::{DataCare, ExportTarget, SystemDataIpcState};
use src_tauri::ipc::thesis::ThesisIpcState;
use src_tauri::ipc::weekly_review::WeeklyReviewIpcState;
use src_tauri::mcp_catalog::{
    ANALYSIS_MCP_SERVER, CatalogStores, allowed_tool_names, analysis_catalog,
};
use src_tauri::mcp_portfolio::{CatalogPortfolio, StoredPortfolioTools};
use src_tauri::mcp_sources::ArticleBodies;
use src_tauri::order_runtime::{LedgerTxPort, SubmissionLedger, forwarding_bus};
use src_tauri::order_tracking::{
    HoldingsSyncSlot, HybridSubmissionLedger, OrderSubmissionJournal, OrderTrackingBackend,
    OrderTrackingService, OrderTrackingSlot, OrderTrackingState, OrderTrackingSubscriber,
    PreparedSubmission, PreparedSubmissionReader, order_tracking_event_kinds,
};
use src_tauri::platform::collector::{
    CollectorFeed, CollectorFeeds, CollectorTelemetryBoard, SharedFeed,
};
use src_tauri::platform::dart_usage::DartUsageMeter;
use src_tauri::platform::intraday::{BridgedIntradayWatch, IntradayWatchSlot};
use src_tauri::platform::notifier::{
    AsyncRuntimeNotificationDispatch, FilteredNotifier, NotificationDelivery,
    NotificationEventSubscriber, NotificationPreferences,
};
use src_tauri::platform::peer_process::PsPeerInspector;
use src_tauri::platform::resolution::{ResolutionData, ResolutionDataSlot, ResolutionSource};
use src_tauri::platform::rule_signal_export::RULE_SIGNAL_EXPORTS_PARENT;
use src_tauri::platform::scheduling::SpecWatchInputs;
use src_tauri::platform::single_instance::{
    ActivationSlot, InstanceAcquisition, InstanceSlot, SingleInstanceGuard, SocketPath,
    acquire_deferred, attach_to_app,
};
use src_tauri::platform::system_notification::{
    NotificationHandleSlot, SystemNotificationDelivery,
};
use src_tauri::product_events::{
    BridgedUiEvents, FlushingAuditSink, PRICE_TICK_INTERVAL, PriceTickPacing, UiEventSlot,
    ui_event_kinds,
};
use src_tauri::remembered_fundamentals::{
    FundamentalsAccess, FundamentalsGate, GateClearScope, RememberedFundamentals,
    classify_symbol_market, infer_symbol_market,
};
use src_tauri::signal_flow::{
    BridgedSignalPipeline, FlowReestimate, OrderContexts, ProductSignalData, ProductSignalPipeline,
    ProposalInstruments, SignalDataParts, SignalPipelineSlot,
};
use src_tauri::task_models::ResolvedChatSettings;
use src_tauri::toss_link::{
    ProbeFailure, ProbeResult, SharedClock, SharedSecrets, TossLink, TossLinkState, TossProbe,
};
use src_tauri::toss_stream::{
    StreamCallOutcome, StreamClient, StreamStep, StreamSubscriptionSubscriber, StreamSymbolTargets,
    TossStreamRuntime, TossStreamSlot, stream_subscription_event_kinds,
};
use src_tauri::updates;
use src_tauri::updates::tauri_source::{TauriUpdateSource, configured_pubkey};
use src_tauri::wake_triggers::{StoredDisclosureCards, StoredTriggerUrgency, WakeTriggerHub};
use src_tauri::{build_app, run_app};
use src_tauri::{
    database::{DatabaseFactory, DatabaseKeyProvision},
    ports::Ports,
    product_ports::ProductPorts,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use store_sqlite::{SharedDatabase, SqliteRepositories};

fn product_context() -> tauri::Context<tauri::Wry> {
    #[expect(
        clippy::disallowed_macros,
        reason = "tauri::generate_context! expands to include_bytes! and env!"
    )]
    #[expect(
        clippy::disallowed_methods,
        reason = "tauri::generate_context! expands to std::process::exit"
    )]
    #[expect(
        clippy::disallowed_types,
        reason = "tauri::generate_context! expands to std::collections::HashMap"
    )]
    let context = tauri::generate_context!();
    context
}

fn boot_product_clock() -> Result<Arc<platform_macos::SystemClock>, std::io::Error> {
    platform_macos::SystemClock::new()
        .map(Arc::new)
        .map_err(|error| std::io::Error::other(format!("{error:?}")))
}

fn attach_research_flows(
    builder: tauri::Builder<tauri::Wry>,
    (ports, toss): (&Ports<AppPortTypes>, &ProductToss),
    (directory, estimate_runs, clock): (
        &InstrumentDirectory,
        EstimateRunBook,
        &Arc<platform_macos::SystemClock>,
    ),
    flows: (&Arc<SignalPipelineSlot>, SubmissionCompletion),
    order_slots: (&Arc<OrderSubmissionJournal>, &OrderTrackingSlot),
) -> tauri::Builder<tauri::Wry> {
    let estimates =
        product_estimate_flow(ports, toss, (directory, estimate_runs), flows, order_slots);
    let calendars = Arc::clone(&estimates.1);
    let with_est =
        with_estimates(builder, estimates).manage(src_tauri::ipc::signals::PendingSignalOrders {
            journal: Arc::clone(order_slots.0),
            accounts: toss.accounts.clone(),
        });
    match product_deep_research_flow(ports, toss, directory, clock, calendars) {
        Some(slot) => with_est.manage(slot),
        None => with_est,
    }
}

struct EventSlots {
    journal: Arc<OrderSubmissionJournal>,
    notification_handle: Arc<NotificationHandleSlot<tauri::Wry>>,
    notifier: Arc<ProductNotifier>,
    ui_events: Arc<UiEventSlot<tauri::Wry>>,
    intraday: Arc<IntradayWatchSlot>,
    signals: Arc<SignalPipelineSlot>,
    events: Arc<application::EventBus>,
    scheduler_events: Arc<scheduler::SchedulerEventBridge>,
}

fn product_event_slots(
    repositories: &Arc<SqliteRepositories>,
    clock: &Arc<platform_macos::SystemClock>,
) -> EventSlots {
    let journal = Arc::new(OrderSubmissionJournal::new());
    let notification_handle = Arc::new(NotificationHandleSlot::<tauri::Wry>::default());
    let notifier = product_notifier(&notification_handle);
    let ui_events = Arc::new(UiEventSlot::<tauri::Wry>::default());
    let _paced = ui_events.pace_price_ticks(PriceTickPacing::new(
        Arc::<platform_macos::SystemClock>::clone(clock),
        PRICE_TICK_INTERVAL,
    ));
    let intraday = Arc::new(IntradayWatchSlot::new());
    let signals = Arc::new(SignalPipelineSlot::default());
    let (events, scheduler_events) = product_event_bus(ProductSubscribers {
        notifier: Arc::clone(&notifier),
        audit: Arc::clone(repositories),
        clock: Arc::clone(clock),
        ui_events: Arc::clone(&ui_events),
        intraday: Arc::clone(&intraday),
        signals: Arc::clone(&signals),
    });
    EventSlots {
        journal,
        notification_handle,
        notifier,
        ui_events,
        intraday,
        signals,
        events,
        scheduler_events,
    }
}

fn bind_stream_and_tracking(
    ui_events: &UiEventSlot<tauri::Wry>,
    stream: &Arc<TossStreamRuntime>,
) -> (OrderTrackingSlot, HoldingsSyncSlot) {
    ui_events.stream_slot().bind(Arc::clone(stream));
    (ui_events.tracking_slot(), ui_events.holdings_sync_slot())
}

fn product_holdings_and_tracking(
    ports: &Ports<AppPortTypes>,
    toss: &ProductToss,
    (repositories, board, clock, completion): (
        &Arc<SqliteRepositories>,
        &SelfCheckBoard,
        &Arc<platform_macos::SystemClock>,
        SubmissionCompletion,
    ),
    directory: &InstrumentDirectory,
    tracking_slots: (
        (&Arc<OrderSubmissionJournal>, &OrderTrackingSlot),
        &HoldingsSyncSlot,
    ),
) -> (HoldingsListener, OrderTrackingState) {
    ports.fundamentals.inner().bind_directory(directory.clone());
    let holdings = holdings_listener(ports, toss, repositories, directory, clock);
    let order_tracking = product_order_tracking(
        ports,
        toss,
        (repositories, board, completion),
        tracking_slots,
    );
    (holdings, order_tracking)
}

fn manage_tracking_states(
    builder: tauri::Builder<tauri::Wry>,
    toss: &ProductToss,
    clock: &Arc<platform_macos::SystemClock>,
    (diagnostics, turns, app_commands): (
        Option<Arc<src_tauri::diagnostics_log::DiagnosticsLog>>,
        ChatTurnBook,
        Arc<AppCommandSlot<tauri::Wry>>,
    ),
    (holdings, self_check, order_tracking): (
        HoldingsListener,
        SelfCheckIpcState,
        OrderTrackingState,
    ),
) -> tauri::Builder<tauri::Wry> {
    builder
        .manage(diagnostics)
        .manage(turns)
        .manage(app_commands)
        .manage(toss_link_state(toss, holdings.clone(), clock))
        .manage(holdings)
        .manage(self_check)
        .manage(order_tracking)
        .manage(Arc::clone(&toss.stream))
        .manage(LiveTelemetryClock::new(
            Arc::<platform_macos::SystemClock>::clone(clock),
        ))
}

fn boot_ai_and_ports(
    identifier: &str,
    (toss, clock, repositories): (
        &ProductToss,
        &Arc<platform_macos::SystemClock>,
        &Arc<SqliteRepositories>,
    ),
    (notifier, events): (Arc<ProductNotifier>, Arc<application::EventBus>),
    (directory, estimate_runs, turns, app_commands): (
        &InstrumentDirectory,
        &EstimateRunBook,
        &ChatTurnBook,
        &Arc<AppCommandSlot<tauri::Wry>>,
    ),
    warm_chat_slot: &WarmChatSlot,
) -> Result<
    (
        Ports<AppPortTypes>,
        SelfCheckIpcState,
        WebModelParts,
        SelfCheckBoard,
    ),
    std::io::Error,
> {
    let ai = product_ai(
        identifier,
        (toss, clock, &events, repositories),
        (directory, estimate_runs, turns, app_commands),
    )?;
    if let Some(lifecycle) = ai.warm_chat_lifecycle.as_ref() {
        warm_chat_slot.bind(Arc::clone(lifecycle));
    }
    let self_check = product_self_check(&ai, repositories, clock);
    let (web_model, board) = (ai.web_model.clone(), ai.self_check_board.clone());
    let ports = product_ports(repositories, (notifier, toss), clock, events, ai);
    Ok((ports, self_check, web_model, board))
}

const VERIFIED_CLI_VERSIONS_FILE: &str = "verified-cli-versions.json";

fn app_data_directory_in(home: Option<&Path>, identifier: &str) -> Option<PathBuf> {
    Some(
        home?
            .join("Library")
            .join("Application Support")
            .join(identifier),
    )
}

fn app_data_directory(identifier: &str) -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    app_data_directory_in(home.as_deref(), identifier)
}

enum EarlyInstance {
    Primary {
        guard: SingleInstanceGuard,
        activation: ActivationSlot<tauri::Wry>,
    },
    SecondaryNotified,
    Deferred,
}

fn acquire_early_instance(
    app_data: Option<&Path>,
) -> Result<EarlyInstance, Box<dyn std::error::Error>> {
    let Some(directory) = app_data else {
        return Ok(EarlyInstance::Deferred);
    };
    let socket_path = SocketPath::try_new(directory.join("instance.sock"))
        .map_err(|error| std::io::Error::other(format!("{error:?}")))?;
    let (acquisition, activation) = acquire_deferred::<tauri::Wry>(socket_path)
        .map_err(|error| std::io::Error::other(format!("{error:?}")))?;
    Ok(match acquisition {
        InstanceAcquisition::Primary(guard) => EarlyInstance::Primary { guard, activation },
        InstanceAcquisition::SecondaryNotified => EarlyInstance::SecondaryNotified,
    })
}

fn attach_startup_states(
    builder: tauri::Builder<tauri::Wry>,
    app_data: Option<PathBuf>,
    early_guard: Option<SingleInstanceGuard>,
) -> tauri::Builder<tauri::Wry> {
    let with_mirror = match app_data.as_deref() {
        Some(directory) => builder.manage(src_tauri::journal_mirror::JournalMirror::new(
            src_tauri::journal_mirror::journal_folder(directory),
            Arc::new(src_tauri::journal_mirror::MacFolderOpener),
        )),
        None => builder,
    };
    let login_start = login_start_inputs(
        tauri::Env::default().args_os,
        std::env::var_os("HOME").map(PathBuf::from),
        installed_bundle(),
        app_data,
    );
    let with_login = manage_login_start(with_mirror, login_start);
    match early_guard {
        Some(guard) => with_login.manage(InstanceSlot::holding(guard)),
        None => with_login,
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let context = product_context();
    let app_data = app_data_directory(&context.config().identifier);
    let (early_guard, early_activation) = match acquire_early_instance(app_data.as_deref())? {
        EarlyInstance::Primary { guard, activation } => (Some(guard), Some(activation)),
        EarlyInstance::SecondaryNotified => return Ok(()),
        EarlyInstance::Deferred => (None, None),
    };
    boot_and_run_product(context, app_data, early_guard, early_activation)
}

fn boot_and_run_product(
    context: tauri::Context<tauri::Wry>,
    app_data: Option<PathBuf>,
    early_guard: Option<SingleInstanceGuard>,
    early_activation: Option<ActivationSlot<tauri::Wry>>,
) -> Result<(), Box<dyn std::error::Error>> {
    let identifier = context.config().identifier.clone();
    let shared_clock = boot_product_clock()?;
    let diagnostics = product_diagnostics(&identifier, &shared_clock);
    let repositories = Arc::new(SqliteRepositories::new(SharedDatabase::new()));
    let slots = product_event_slots(&repositories, &shared_clock);
    let mut toss = product_toss(&shared_clock, &slots.events, &repositories)?;
    let collector_parts = prepare_collector(&shared_clock, &mut toss);
    let (tracking_slot, holdings_sync_slot) =
        bind_stream_and_tracking(&slots.ui_events, &toss.stream);
    let warm_chat_slot = slots.ui_events.warm_chat_slot();
    let (turns, app_commands) = (ChatTurnBook::new(), Arc::new(AppCommandSlot::default()));
    let (directory, estimate_runs) = (toss.directory.clone(), EstimateRunBook::new());
    let (ports, self_check, web_model, board) = boot_ai_and_ports(
        &identifier,
        (&toss, &shared_clock, &repositories),
        (slots.notifier, slots.events),
        (&directory, &estimate_runs, &turns, &app_commands),
        &warm_chat_slot,
    )?;
    let order_slots = (&slots.journal, &tracking_slot);
    let completion = product_submission_completion(&ports, &directory, &board);
    let (holdings, order_tracking) = product_holdings_and_tracking(
        &ports,
        &toss,
        (&repositories, &board, &shared_clock, completion.clone()),
        &directory,
        (order_slots, &holdings_sync_slot),
    );
    let base = product_builder(
        (slots.scheduler_events, slots.ui_events),
        &repositories,
        &shared_clock,
        collector_parts,
        &ports.fundamentals,
    );
    let with_flows = attach_research_flows(
        base,
        (&ports, &toss),
        (&directory, estimate_runs, &shared_clock),
        (&slots.signals, completion),
        order_slots,
    )
    .manage(slots.notification_handle)
    .manage(slots.intraday)
    .manage(warm_chat_slot);
    let tracked = manage_tracking_states(
        with_flows,
        &toss,
        &shared_clock,
        (diagnostics, turns, app_commands),
        (holdings, self_check, order_tracking),
    )
    .manage_screens(
        &toss,
        &repositories,
        &shared_clock,
        (&ports, &web_model, directory),
    );
    let builder = attach_startup_states(tracked, app_data, early_guard);
    run_primary(build_app(builder, ports, context)?, early_activation)
}

fn product_ai(
    identifier: &str,
    (toss, clock, events, repositories): (
        &ProductToss,
        &Arc<platform_macos::SystemClock>,
        &Arc<application::EventBus>,
        &Arc<SqliteRepositories>,
    ),
    (directory, estimate_runs, turns, app_commands): (
        &InstrumentDirectory,
        &EstimateRunBook,
        &ChatTurnBook,
        &Arc<AppCommandSlot<tauri::Wry>>,
    ),
) -> Result<ProductAiParts, std::io::Error> {
    let setup = discover_ai_setup(
        identifier,
        bundled_bridge(),
        (turns.clone(), Arc::clone(app_commands)),
    )
    .with_market(market_tools(toss, clock, directory))
    .with_portfolio(catalog_portfolio(toss, repositories, directory))
    .with_estimate_runs(estimate_runs.clone());
    let assembled = match app_data_directory(identifier) {
        Some(dir) => {
            let store = FileVerifiedCliVersions::new(dir.join(VERIFIED_CLI_VERSIONS_FILE));
            assemble_ai_with_versions(setup, clock, events, repositories, Some(&store))
        }
        None => assemble_ai(setup, clock, events, repositories),
    };
    assembled.map_err(|error| std::io::Error::other(format!("{error:?}")))
}

fn product_diagnostics(
    identifier: &str,
    clock: &Arc<platform_macos::SystemClock>,
) -> Option<Arc<src_tauri::diagnostics_log::DiagnosticsLog>> {
    let directory = PathBuf::from(std::env::var_os("HOME")?)
        .join("Library")
        .join("Application Support")
        .join(identifier);
    let shared: Arc<dyn application::Clock> = Arc::<platform_macos::SystemClock>::clone(clock);
    let log = src_tauri::diagnostics_log::DiagnosticsLog::start(directory, shared);
    let sink: Arc<dyn application::DiagnosticsSink> =
        Arc::<src_tauri::diagnostics_log::DiagnosticsLog>::clone(&log);
    let _installed = broker_toss::install_diagnostics(sink);
    src_tauri::diagnostics_log::install(&log);
    Some(log)
}

fn product_notifier(handle: &Arc<NotificationHandleSlot<tauri::Wry>>) -> Arc<ProductNotifier> {
    Arc::new(FilteredNotifier::new(
        SystemNotificationDelivery::new(Arc::clone(handle)),
        NotificationPreferences::default(),
    ))
}

type CollectorParts = (
    CollectorFeeds,
    CollectorHttp,
    src_tauri::news_tracking::NewsTracking,
    sources::NewsLinkHints,
);

fn prepare_collector(
    clock: &Arc<platform_macos::SystemClock>,
    toss: &mut ProductToss,
) -> CollectorParts {
    let tracking = src_tauri::news_tracking::NewsTracking::default();
    let hints = sources::NewsLinkHints::default();
    let (feeds, http) = collector_sources(clock, &tracking, &hints);
    toss.dart_usage = Arc::clone(&http.dart_usage);
    toss.dart_http.clone_from(&http.client);
    (feeds, http, tracking, hints)
}

fn news_settings_state(
    toss: &ProductToss,
    repositories: &Arc<SqliteRepositories>,
    clock: &Arc<platform_macos::SystemClock>,
    events: &Arc<application::EventBus>,
) -> NewsSettingsIpcState {
    NewsSettingsIpcState::new(
        Arc::clone(repositories),
        Arc::clone(&toss.secrets),
        Arc::clone(events),
    )
    .with_ecos_secrets(Arc::clone(&toss.secrets), Arc::clone(events))
    .with_routes(Arc::new(StoredRoutes(Arc::clone(repositories))))
    .with_key_probe(Arc::new(SourceKeyProbe::new(clock)))
}

trait ManageScreens {
    fn manage_screens(
        self,
        toss: &ProductToss,
        repositories: &Arc<SqliteRepositories>,
        clock: &Arc<platform_macos::SystemClock>,
        screens: (&Ports<AppPortTypes>, &WebModelParts, InstrumentDirectory),
    ) -> Self;
}

fn build_system_data_state(
    toss: &ProductToss,
    repositories: &Arc<SqliteRepositories>,
    clock: &Arc<platform_macos::SystemClock>,
    ports: &Ports<AppPortTypes>,
) -> SystemDataIpcState {
    let events = &ports.events;
    SystemDataIpcState::new(
        AccountSelector::new(
            Arc::<ProductBroker>::clone(&toss.broker),
            toss.accounts.clone(),
            Arc::clone(events),
        ),
        toss.accounts.clone(),
        (
            Arc::new(ProductDataCare {
                repositories: Arc::clone(repositories),
                secrets: Arc::clone(&toss.secrets),
                fundamentals: Arc::clone(&ports.fundamentals),
                clock: Arc::<platform_macos::SystemClock>::clone(clock),
                events: Arc::clone(events),
            }),
            Arc::new(SavePanelTarget),
        ),
        Arc::clone(repositories),
    )
}

impl ManageScreens for tauri::Builder<tauri::Wry> {
    fn manage_screens(
        self,
        toss: &ProductToss,
        repositories: &Arc<SqliteRepositories>,
        clock: &Arc<platform_macos::SystemClock>,
        screens: (&Ports<AppPortTypes>, &WebModelParts, InstrumentDirectory),
    ) -> Self {
        let (ports, web_model, directory) = screens;
        let events = &ports.events;
        self.manage(market_tools(toss, clock, &directory))
            .manage(
                AiSettingsIpcState::new(
                    Arc::clone(repositories),
                    Arc::clone(events),
                    Arc::new(QueueControls(Arc::clone(&ports.chat_queue))),
                )
                .with_web_model(web_model.board.clone()),
            )
            .manage(web_model.clone())
            .manage(InstrumentsIpcState::new(
                Arc::<ProductBroker>::clone(&toss.broker),
                Arc::clone(repositories),
                Arc::<platform_macos::SystemClock>::clone(clock),
                Arc::clone(events),
            ))
            .manage(Arc::clone(&toss.sectors))
            .manage(Arc::clone(&toss.performance))
            .manage(ThesisIpcState::from_repository(
                Arc::clone(repositories),
                Arc::clone(clock),
                Arc::clone(events),
            ))
            .manage(WeeklyReviewIpcState::from_repository(Arc::clone(
                repositories,
            )))
            .manage(
                SignalsIpcState::new_with_directory(
                    Arc::clone(repositories),
                    Arc::new(TossResolutionSource(Arc::<ProductBroker>::clone(
                        &toss.broker,
                    ))),
                    Arc::<platform_macos::SystemClock>::clone(clock),
                    directory.clone(),
                )
                .with_proposals(Arc::new(StoredCurrentProposals {
                    repositories: Arc::clone(repositories),
                    broker: Arc::<ProductBroker>::clone(&toss.broker),
                })),
            )
            .manage(directory)
            .manage(news_settings_state(toss, repositories, clock, events))
            .manage(build_system_data_state(toss, repositories, clock, ports))
    }
}

const DATABASE_FILES: [&str; 3] = [
    "stock-copilot.db",
    "stock-copilot.db-wal",
    "stock-copilot.db-shm",
];

const WIPED_SECRETS: [application::SecretKey; 7] = [
    application::SecretKey::TossClientId,
    application::SecretKey::TossClientSecret,
    application::SecretKey::TossAccessToken,
    application::SecretKey::DatabaseEncryptionKey,
    application::SecretKey::AuditHmacKey,
    application::SecretKey::DartApiKey,
    application::SecretKey::FredApiKey,
];

struct ProductDataCare<S> {
    repositories: Arc<SqliteRepositories>,
    secrets: Arc<S>,
    fundamentals: Arc<RememberedFundamentals<ProductFundamentals<S>>>,
    clock: Arc<platform_macos::SystemClock>,
    events: Arc<application::EventBus>,
}

fn storage_failure() -> application::SystemPortError {
    application::SystemPortError::new(
        application::SystemPort::Repository,
        application::SystemFailure::Unavailable(application::RetryDelay::Unknown),
    )
}

fn remove_stored_files(data_directory: &Path) -> Result<(), application::SystemPortError> {
    let files = DATABASE_FILES.map(|name| data_directory.join(name));
    for file in files.iter().filter(|file| file.exists()) {
        std::fs::remove_file(file).map_err(|_locked| storage_failure())?;
    }
    let backups = data_directory.join("backups");
    if backups.exists() {
        std::fs::remove_dir_all(&backups).map_err(|_locked| storage_failure())?;
    }
    let cli_versions = data_directory.join(VERIFIED_CLI_VERSIONS_FILE);
    if cli_versions.exists() {
        std::fs::remove_file(&cli_versions).map_err(|_locked| storage_failure())?;
    }
    remove_stored_tree(&data_directory.join(RULE_SIGNAL_EXPORTS_PARENT))?;
    remove_stored_tree(&src_tauri::journal_mirror::journal_folder(data_directory))
}

fn remove_stored_tree(path: &Path) -> Result<(), application::SystemPortError> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() || meta.is_file() => {
            std::fs::remove_file(path).map_err(|_locked| storage_failure())
        }
        Ok(meta) if meta.is_dir() => {
            std::fs::remove_dir_all(path).map_err(|_locked| storage_failure())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Ok(_) | Err(_) => Err(storage_failure()),
    }
}

const EXPORT_FILE_NAME: &str = "stock-copilot-backup.db";

struct SavePanelTarget;

impl ExportTarget for SavePanelTarget {
    fn choose(&self) -> BoxFuture<'_, Option<PathBuf>> {
        Box::pin(async move {
            tauri::async_runtime::spawn_blocking(|| {
                platform_macos::pick_save_path(EXPORT_FILE_NAME)
            })
            .await
            .ok()
            .flatten()
        })
    }
}

fn copy_staged_backup(staging: &Path, target: &Path) -> Result<(), application::SystemPortError> {
    let staged = std::fs::read_dir(staging)
        .map_err(|_unreadable| storage_failure())?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.is_file())
        .ok_or_else(storage_failure)?;
    std::fs::copy(&staged, target).map_err(|_unwritable| storage_failure())?;
    std::fs::remove_dir_all(staging).map_err(|_locked| storage_failure())
}

impl<S: application::SecretStore + application::OptionalSecretStore + 'static> DataCare
    for ProductDataCare<S>
{
    fn export_to(
        &self,
        staging: PathBuf,
        target: PathBuf,
    ) -> BoxFuture<'_, Result<(), application::SystemPortError>> {
        Box::pin(async move {
            if staging.exists() {
                std::fs::remove_dir_all(&staging).map_err(|_locked| storage_failure())?;
            }
            self.back_up(staging.clone()).await?;
            copy_staged_backup(&staging, &target)
        })
    }

    fn back_up(
        &self,
        directory: PathBuf,
    ) -> BoxFuture<'_, Result<(), application::SystemPortError>> {
        Box::pin(async move {
            let key = self
                .secrets
                .load(application::SecretKey::DatabaseEncryptionKey)
                .await?
                .ok_or_else(storage_failure)?;
            self.repositories
                .back_up(directory, &key, self.clock.as_ref())
                .await
                .map(|_outcome| ())
                .map_err(store_sqlite::BackupFailure::error)
        })
    }

    fn wipe(
        &self,
        data_directory: PathBuf,
    ) -> BoxFuture<'_, Result<(), application::SystemPortError>> {
        Box::pin(async move {
            let _closed = self.repositories.shared().close().await?;
            remove_stored_files(&data_directory)?;
            for key in WIPED_SECRETS {
                let _removed = self.secrets.remove(key).await?;
            }
            let _removed_ecos = application::OptionalSecretStore::remove_optional(
                self.secrets.as_ref(),
                application::OptionalMacroSecret::BokEcosApiKey,
            )
            .await?;
            self.fundamentals.clear();
            self.fundamentals.inner().clear_corp_map().await;
            let _delivery = self.events.publish(domain::DomainEvent::StoredDataChanged);
            Ok(())
        })
    }
}

struct QueueControls(Arc<ProductQueue>);

impl AiControls for QueueControls {
    fn apply_budget(
        &self,
        percent: application::ScheduledBudgetPercent,
    ) -> BoxFuture<'_, BudgetApplied> {
        Box::pin(async move {
            let cap = match percent {
                application::ScheduledBudgetPercent::Fifty => 50,
                application::ScheduledBudgetPercent::Sixty => 60,
                application::ScheduledBudgetPercent::Seventy => 70,
                application::ScheduledBudgetPercent::Eighty => 80,
                application::ScheduledBudgetPercent::Ninety => 90,
            };
            match self.0.set_scheduled_cap_percent(cap).await {
                Ok(_transition) => BudgetApplied::Applied,
                Err(_invalid) => BudgetApplied::Refused,
            }
        })
    }

    fn usage(&self) -> BoxFuture<'_, application::AiUsage> {
        Box::pin(self.0.current_usage())
    }
}

struct QueueQuota(Arc<ProductQueue>);

impl BackgroundQuota for QueueQuota {
    fn admission(&self) -> BoxFuture<'_, application::CycleAdmission> {
        Box::pin(async move {
            if self.0.snapshot().await.active_chat.is_some() {
                return application::CycleAdmission::Paused { resumes_at: None };
            }
            match self.0.evaluate_scheduled_quota().await {
                ai_claude_code::QuotaDecision::Allowed => application::CycleAdmission::Admitted,
                ai_claude_code::QuotaDecision::WaitScheduledBudget { .. } => {
                    application::CycleAdmission::Paused { resumes_at: None }
                }
                ai_claude_code::QuotaDecision::WaitRateLimit { resumes_at, .. } => {
                    application::CycleAdmission::Paused {
                        resumes_at: Some(resumes_at),
                    }
                }
            }
        })
    }
}

const ESTIMATE_MODEL_PROVIDER: &str = "claude-code";
const ESTIMATE_MODEL_NAME: &str = "default";
const ESTIMATE_CLI_VERSION: &str = "cli";
const ESTIMATE_PROMPT_ID: &str = "estimate";
const ESTIMATE_PROMPT_VERSION: &str = "v2";

fn estimate_identity() -> Option<application::EstimateRunIdentity> {
    use application::PromptHasher as _;
    let part = |value: &str| domain::ModelIdentityPart::try_new(value).ok();
    let digest = store_sqlite::Sha256PromptHasher
        .digest(&application::estimate_prompt_source())
        .ok()?;
    Some(application::EstimateRunIdentity {
        model: domain::CalibrationModel::new(
            part(ESTIMATE_MODEL_PROVIDER)?,
            part(ESTIMATE_MODEL_NAME)?,
            part(ESTIMATE_CLI_VERSION)?,
        ),
        cli_version: part(ESTIMATE_CLI_VERSION)?,
        prompt: domain::EstimatePrompt {
            id: domain::ScorecardPromptId::try_new(ESTIMATE_PROMPT_ID).ok()?,
            version: part(ESTIMATE_PROMPT_VERSION)?,
            hash: domain::PromptHash::try_new(digest.as_str()).ok()?,
        },
    })
}

struct ToolCandleFeed(Arc<ProductBroker>);

impl src_tauri::broker_link::ToolQuoteSource for ToolCandleFeed {
    fn quotes(
        &self,
        instruments: Vec<domain::QuoteInstrument>,
    ) -> BoxFuture<'_, Result<Vec<application::QuoteObservation>, application::PortError>> {
        Box::pin(async move { application::BrokerRead::quotes(&*self.0, &instruments).await })
    }

    fn daily_candles(
        &self,
        instrument: domain::QuoteInstrument,
        window: domain::TimeInterval,
    ) -> BoxFuture<'_, Result<Vec<domain::Candle>, application::PortError>> {
        Box::pin(async move { self.0.history_daily_candles(&instrument, window).await })
    }

    fn adjusted_daily_candles(
        &self,
        instrument: domain::QuoteInstrument,
        window: domain::TimeInterval,
    ) -> BoxFuture<'_, Result<Vec<domain::Candle>, application::PortError>> {
        Box::pin(async move {
            application::BrokerRead::candles(
                &*self.0,
                &instrument,
                window,
                domain::CandlePeriod::Daily,
                domain::PriceAdjustment::Adjusted(domain::AdjustmentBasis::new(window.end())),
            )
            .await
        })
    }
}

fn market_tools(
    toss: &ProductToss,
    clock: &Arc<platform_macos::SystemClock>,
    directory: &InstrumentDirectory,
) -> BrokerMarketTools {
    BrokerMarketTools::connected(Arc::new(ToolCandleFeed(Arc::clone(&toss.broker))))
        .with_market(Arc::<ProductBroker>::clone(&toss.broker))
        .with_macro_series(Arc::<ProductMacroSeries<ProductSecrets>>::clone(
            &toss.macro_series,
        ))
        .with_names(directory.clone())
        .with_clock(Arc::<platform_macos::SystemClock>::clone(clock))
}

type ProductCalendars = ResolutionData<TossResolutionSource>;

fn product_calendars(toss: &ProductToss) -> Arc<ProductCalendars> {
    Arc::new(ResolutionData::new(TossResolutionSource(Arc::clone(
        &toss.broker,
    ))))
}

fn build_signal_pipeline(
    ports: &Ports<AppPortTypes>,
    toss: &ProductToss,
    directory: &InstrumentDirectory,
    days: Arc<dyn CalendarDays>,
    flow: &Arc<dyn EstimateFlow>,
) -> Arc<ProductPipeline> {
    let rules = Arc::new(
        src_tauri::signal_flow::StoredRuleSources::new(
            Arc::clone(&ports.settings),
            Arc::clone(&ports.clock),
        )
        .with_directory(directory.clone()),
    );
    Arc::new(ProductSignalPipeline {
        data: ProductSignalData::new(SignalDataParts {
            broker: Arc::clone(&toss.broker),
            store: Arc::clone(&ports.settings),
            portfolios: Arc::clone(&ports.portfolios),
            directory: directory.clone(),
            accounts: toss.accounts.clone(),
            days,
            rules,
            sectors: Arc::clone(&toss.sectors),
        }),
        store: Arc::clone(&ports.settings),
        clock: Arc::clone(&ports.clock),
        events: Arc::clone(&ports.events),
        reestimate: FlowReestimate(Arc::clone(flow)),
    })
}

fn product_estimate_flow(
    ports: &Ports<AppPortTypes>,
    toss: &ProductToss,
    (directory, runs): (&InstrumentDirectory, EstimateRunBook),
    (signals, completion): (&Arc<SignalPipelineSlot>, SubmissionCompletion),
    (journal, tracking): (&Arc<OrderSubmissionJournal>, &OrderTrackingSlot),
) -> (
    EstimateFlowSlot,
    Arc<ProductCalendars>,
    Option<OrderApprovalRuntime>,
    Arc<SignalPipelineSlot>,
) {
    let calendars = product_calendars(toss);
    let Some(identity) = estimate_identity() else {
        return (
            EstimateFlowSlot(Arc::new(UnavailableEstimateFlow)),
            calendars,
            None,
            Arc::clone(signals),
        );
    };
    let days: Arc<dyn CalendarDays> = Arc::<ProductCalendars>::clone(&calendars);
    let materials = ProductMaterials {
        broker: Arc::clone(&toss.broker),
        settings: Arc::clone(&ports.settings),
        directory: directory.clone(),
        accounts: toss.accounts.clone(),
        days: Arc::clone(&days),
    };
    let flow: Arc<dyn EstimateFlow> = Arc::new(ProductEstimateFlow::new(EstimateFlowParts {
        materials,
        store: Arc::clone(&ports.settings),
        portfolios: Arc::clone(&ports.portfolios),
        ai: Arc::clone(&ports.ai_provider),
        quota: Arc::new(QueueQuota(Arc::clone(&ports.chat_queue))),
        clock: Arc::clone(&ports.clock),
        runs,
        identity,
    }));
    let pipeline = build_signal_pipeline(ports, toss, directory, days, &flow);
    signals.bind(Arc::<ProductPipeline>::clone(&pipeline));
    let orders =
        order_approval_runtime(ports, toss, Some(pipeline), completion, (journal, tracking));
    (
        EstimateFlowSlot(flow),
        calendars,
        orders,
        Arc::clone(signals),
    )
}

fn deep_research_identity() -> Option<application::EstimateRunIdentity> {
    use application::PromptHasher as _;
    let part = |value: &str| domain::ModelIdentityPart::try_new(value).ok();
    let source = application::PromptSource::new(
        &src_tauri::deep_research_flow::deep_research_prompt_source(),
    );
    let digest = store_sqlite::Sha256PromptHasher.digest(&source).ok()?;
    Some(application::EstimateRunIdentity {
        model: domain::CalibrationModel::new(part("claude")?, part("opus")?, part("cli")?),
        cli_version: part("cli")?,
        prompt: domain::EstimatePrompt {
            id: domain::ScorecardPromptId::try_new("deep-research").ok()?,
            version: part("v1")?,
            hash: domain::PromptHash::try_new(digest.as_str()).ok()?,
        },
    })
}

fn product_deep_research_flow(
    ports: &Ports<AppPortTypes>,
    toss: &ProductToss,
    directory: &InstrumentDirectory,
    clock: &Arc<platform_macos::SystemClock>,
    calendars: Arc<ProductCalendars>,
) -> Option<DeepResearchFlowSlot> {
    let identity = deep_research_identity()?;
    let days: Arc<dyn CalendarDays> = calendars;
    let materials = ProductMaterials {
        broker: Arc::clone(&toss.broker),
        settings: Arc::clone(&ports.settings),
        directory: directory.clone(),
        accounts: toss.accounts.clone(),
        days,
    };
    let cycle = ProductDeepResearchCycle::new(DeepResearchFlowParts {
        materials,
        store: Arc::clone(&ports.settings),
        portfolios: Arc::clone(&ports.portfolios),
        market: Some(market_tools(toss, clock, directory)),
        sectors: Some(Arc::clone(&toss.sectors)),
        ai: Arc::clone(&ports.ai_provider),
        quota: Arc::new(QueueQuota(Arc::clone(&ports.chat_queue))),
        clock: Arc::clone(&ports.clock),
        events: Arc::clone(&ports.events),
        identity,
    });
    Some(DeepResearchFlowSlot(Arc::new(cycle)))
}

type ProductPipeline = ProductSignalPipeline<
    ProductBroker,
    SqliteRepositories,
    store_sqlite::SqlitePortfolioStore,
    platform_macos::SystemClock,
>;

struct StoredProposalInstruments(Arc<SqliteRepositories>);

impl ProposalInstruments for StoredProposalInstruments {
    fn instrument_of(
        &self,
        proposal: &domain::ProposalId,
    ) -> BoxFuture<'_, Result<Option<domain::InstrumentId>, application::SystemPortError>> {
        let owned = proposal.clone();
        Box::pin(async move { store_sqlite::proposal_instrument(self.0.as_ref(), &owned).await })
    }
}

struct StoredCurrentProposals {
    repositories: Arc<SqliteRepositories>,
    broker: Arc<ProductBroker>,
}

impl src_tauri::ipc::signals::CurrentProposals for StoredCurrentProposals {
    fn current(
        &self,
        instrument: &domain::InstrumentId,
    ) -> BoxFuture<'_, Result<Option<domain::ProposalId>, application::SystemPortError>> {
        let owned = instrument.clone();
        Box::pin(
            async move { store_sqlite::current_proposal(self.repositories.as_ref(), &owned).await },
        )
    }

    fn draft(
        &self,
        proposal: domain::ProposalId,
        master: domain::MasterInstrument,
    ) -> BoxFuture<'_, Result<Option<domain::Proposal<domain::Draft>>, application::SystemPortError>>
    {
        Box::pin(async move {
            application::ProposalRepository::draft(self.repositories.as_ref(), &proposal, &master)
                .await
        })
    }

    fn commission(
        &self,
        account: domain::AccountId,
        market: domain::KnownMarket,
    ) -> BoxFuture<'_, Option<domain::CommissionRateFact>> {
        Box::pin(async move {
            application::BrokerRead::commission_rate(self.broker.as_ref(), &account, market)
                .await
                .ok()
        })
    }
}

struct StoredProposalStanding(Arc<SqliteRepositories>);

impl CurrentProposalCheck for StoredProposalStanding {
    fn standing<'a>(
        &'a self,
        proposal: &'a domain::ProposalId,
    ) -> BoxFuture<'a, Result<application::ProposalStanding, application::SystemPortError>> {
        Box::pin(store_sqlite::proposal_standing(self.0.as_ref(), proposal))
    }
}

struct StoredSubmissionLedger {
    repositories: Arc<SqliteRepositories>,
    journal: Arc<OrderSubmissionJournal>,
    tracking: OrderTrackingSlot,
}

fn spawn_order_tracking(
    tracking: &OrderTrackingSlot,
    accepted: Option<(domain::AccountId, domain::BrokerOrderId)>,
) {
    let (Some((account, order_id)), Some(backend)) = (accepted, tracking.get()) else {
        return;
    };
    let _task = tauri::async_runtime::spawn(async move {
        backend.track_order(account, order_id).await;
    });
}

impl SubmissionLedger for StoredSubmissionLedger {
    fn commit_prepared<'a>(
        &'a self,
        proposal: &'a domain::ProposalId,
        client_order_id: &'a domain::ClientOrderId,
        prepared_at: domain::Timestamp,
    ) -> BoxFuture<'a, Result<application::ConsumptionOutcome, application::SystemPortError>> {
        Box::pin(store_sqlite::commit_prepared_submission(
            self.repositories.as_ref(),
            proposal,
            client_order_id,
            prepared_at,
        ))
    }

    fn note_prepared<'a>(
        &'a self,
        record: &'a approval_command::ports::PreparedSubmissionRecord,
    ) -> BoxFuture<'a, ()> {
        self.journal.record_prepared(record);
        Box::pin(std::future::ready(()))
    }

    fn record_outcome<'a>(
        &'a self,
        record: &'a approval_command::ports::SubmissionResponseRecord,
    ) -> BoxFuture<'a, Result<application::WriteCompleted, application::SystemPortError>> {
        let mapped = match &record.status {
            approval_command::ports::SubmissionResponseStatus::Accepted { broker_order_id } => {
                domain::LocalSubmissionResult::Accepted(broker_order_id.clone())
            }
            approval_command::ports::SubmissionResponseStatus::Rejected { .. } => {
                domain::LocalSubmissionResult::Rejected
            }
            approval_command::ports::SubmissionResponseStatus::Unknown { .. } => {
                domain::LocalSubmissionResult::Unknown
            }
        };
        Box::pin(async move {
            let written = store_sqlite::record_submission_outcome(
                self.repositories.as_ref(),
                &record.client_order_id,
                record.recorded_at,
                &mapped,
            )
            .await;
            spawn_order_tracking(&self.tracking, self.journal.record_outcome(record));
            written
        })
    }
}

#[derive(Debug, Clone)]
struct SqlitePreparedReader(Arc<SqliteRepositories>);

impl PreparedSubmissionReader for SqlitePreparedReader {
    fn load_prepared<'a>(
        &'a self,
        account: &'a domain::AccountId,
        window: domain::TimeInterval,
    ) -> BoxFuture<'a, Result<Vec<PreparedSubmission>, application::SystemPortError>> {
        Box::pin(async move {
            let rows =
                store_sqlite::load_prepared_submissions(self.0.as_ref(), account, window).await?;
            Ok(rows
                .into_iter()
                .map(|row| PreparedSubmission {
                    client_order_id: row.client_order_id,
                    account_id: row.account_id,
                    instrument: row.instrument,
                    terms: row.terms,
                    prepared_at: row.prepared_at,
                    result: row.result,
                })
                .collect())
        })
    }
}

struct ProductUnknownOrders<B> {
    completion: SubmissionCompletion,
    journal: Arc<OrderSubmissionJournal>,
    broker: Arc<B>,
    tx: LedgerTxPort,
    repositories: Arc<SqliteRepositories>,
    clock: Arc<platform_macos::SystemClock>,
    events: Arc<application::EventBus>,
}

impl<B: application::BrokerRead> src_tauri::order_tracking::ReconcileUnknownOrders
    for ProductUnknownOrders<B>
{
    fn reconcile(&self, window: domain::TimeInterval) -> BoxFuture<'_, ()> {
        Box::pin(self.reconcile_pending(window))
    }
}

impl<B: application::BrokerRead> ProductUnknownOrders<B> {
    async fn reconcile_pending(&self, window: domain::TimeInterval) {
        let _guard = self.journal.settlement().await;
        let reconciler = approval_command::unknown::UnknownOrderReconciler {
            broker: self.broker.as_ref(),
            tx_port: &self.tx,
            audit: self.repositories.as_ref(),
            clock: self.clock.as_ref(),
            events: self.events.as_ref(),
            freeze: self.journal.freeze().as_ref(),
        };
        for (account, id, facts) in self.journal.pending() {
            if let Ok(approval_command::unknown::UnknownReconcileOutcome::Resolved { .. }) =
                reconciler.reconcile(&account, &id, &facts, window).await
            {
                self.completion.submitted(domain::ProposalId::new(id)).await;
            }
        }
    }
}

fn product_order_tracking(
    ports: &Ports<AppPortTypes>,
    toss: &ProductToss,
    (repositories, board, completion): (
        &Arc<SqliteRepositories>,
        &SelfCheckBoard,
        SubmissionCompletion,
    ),
    ((journal, tracking_slot), holdings_sync_slot): (
        (&Arc<OrderSubmissionJournal>, &OrderTrackingSlot),
        &HoldingsSyncSlot,
    ),
) -> OrderTrackingState {
    let ledger = Arc::new(HybridSubmissionLedger::new(
        Arc::new(SqlitePreparedReader(Arc::clone(repositories))),
        Arc::clone(journal),
    ));
    let holdings_sync: Arc<dyn src_tauri::holdings_link::HoldingsSync> =
        Arc::new(PortsHoldingsSync::from_ports(ports));
    holdings_sync_slot.bind(Arc::clone(&holdings_sync));
    let service: Arc<dyn OrderTrackingBackend> = Arc::new(
        OrderTrackingService::new(
            Arc::clone(&toss.broker),
            ledger,
            Arc::clone(&ports.clock),
            Arc::clone(&ports.events),
            toss.accounts.clone(),
        )
        .with_unknown_orders(Arc::new(ProductUnknownOrders {
            completion,
            journal: Arc::clone(journal),
            broker: Arc::clone(&toss.broker),
            repositories: Arc::clone(repositories),
            clock: Arc::clone(&ports.clock),
            events: Arc::clone(&ports.events),
            tx: LedgerTxPort(Arc::new(StoredSubmissionLedger {
                repositories: Arc::clone(repositories),
                journal: Arc::clone(journal),
                tracking: tracking_slot.clone(),
            })),
        }))
        .with_board(board.clone())
        .with_holdings_sync(holdings_sync),
    );
    tracking_slot.bind(Arc::clone(&service));
    OrderTrackingState::new(service)
}

type ProductOrderContexts = OrderContexts<
    ProductBroker,
    SqliteRepositories,
    store_sqlite::SqlitePortfolioStore,
    platform_macos::SystemClock,
    StoredProposalInstruments,
>;

type ProductPresence = <AppPortTypes as src_tauri::ports::PortTypes>::UserPresence;

struct ProductApprovalTypes;

impl approval_command::service::ApprovalServiceTypes for ProductApprovalTypes {
    type Broker = ProductBroker;
    type Market = ProductBroker;
    type Settings = SqliteRepositories;
    type Rates = SqliteRepositories;
    type Proposals = SqliteRepositories;
    type Consumption = SqliteRepositories;
    type Reports = SqliteRepositories;
    type Audit = SqliteRepositories;
    type Contexts = ProductOrderContexts;
    type Redrafter = ProductOrderContexts;
    type Freeze = approval_command::unknown::UnconfirmedOrderFreeze;
    type Clock = platform_macos::SystemClock;
    type Presence = ProductPresence;
    type TxPort = LedgerTxPort;
    type Trade = broker_toss_trade::TossBrokerTrade<ProductBroker>;
}

fn with_estimates(
    builder: tauri::Builder<tauri::Wry>,
    (flow, calendars, runtime, signals): (
        EstimateFlowSlot,
        Arc<ProductCalendars>,
        Option<OrderApprovalRuntime>,
        Arc<SignalPipelineSlot>,
    ),
) -> tauri::Builder<tauri::Wry> {
    let managed = builder
        .manage(ResolutionDataSlot(calendars))
        .manage(flow)
        .manage(signals);
    match runtime {
        Some(approvals) => managed.manage(approvals),
        None => managed,
    }
}

struct ProductOrderPrerequisiteObserver {
    board: SelfCheckBoard,
    repositories: Arc<SqliteRepositories>,
    directory: InstrumentDirectory,
}

async fn order_prerequisite_for_rejection(
    repositories: &SqliteRepositories,
    directory: &InstrumentDirectory,
    proposal: &domain::ProposalId,
    reason: approval_command::ports::BrokerOrderRejectionReason,
) -> Option<application::OrderPrerequisiteProblem> {
    match reason {
        approval_command::ports::BrokerOrderRejectionReason::PrerequisiteRequired => {
            Some(application::OrderPrerequisiteProblem::RiskNotice)
        }
        approval_command::ports::BrokerOrderRejectionReason::InvestorExchangeNotIntegrated => {
            Some(application::OrderPrerequisiteProblem::ExchangeIntegration)
        }
        approval_command::ports::BrokerOrderRejectionReason::InsufficientBuyingPower => {
            let instrument = store_sqlite::proposal_instrument(repositories, proposal)
                .await
                .ok()
                .flatten()?;
            let master = directory.master(&instrument)?;
            (master.row().currency == domain::Currency::Usd)
                .then_some(application::OrderPrerequisiteProblem::DollarBuyingPower)
        }
        approval_command::ports::BrokerOrderRejectionReason::InvalidRequest
        | approval_command::ports::BrokerOrderRejectionReason::ConfirmHighValueRequired
        | approval_command::ports::BrokerOrderRejectionReason::AccountHeaderRequired
        | approval_command::ports::BrokerOrderRejectionReason::AuthenticationRequired
        | approval_command::ports::BrokerOrderRejectionReason::AccessForbidden
        | approval_command::ports::BrokerOrderRejectionReason::OppositePendingOrderExists
        | approval_command::ports::BrokerOrderRejectionReason::InsufficientSellableQuantity
        | approval_command::ports::BrokerOrderRejectionReason::OrderHoursClosed
        | approval_command::ports::BrokerOrderRejectionReason::StockRestricted
        | approval_command::ports::BrokerOrderRejectionReason::PriceOutOfRange
        | approval_command::ports::BrokerOrderRejectionReason::OrderTypeNotAllowed
        | approval_command::ports::BrokerOrderRejectionReason::MarketNotSupportedForStock
        | approval_command::ports::BrokerOrderRejectionReason::AmountOrderOutsideRegularHours
        | approval_command::ports::BrokerOrderRejectionReason::FractionalQuantityOutsideRegularHours
        | approval_command::ports::BrokerOrderRejectionReason::AccountRestricted
        | approval_command::ports::BrokerOrderRejectionReason::MaxOrderAmountExceeded
        | approval_command::ports::BrokerOrderRejectionReason::IdempotencyKeyConflict
        | approval_command::ports::BrokerOrderRejectionReason::RateLimited
        | approval_command::ports::BrokerOrderRejectionReason::OtherRejected => None,
    }
}

impl src_tauri::ipc::order_approval::OrderPrerequisiteObserver
    for ProductOrderPrerequisiteObserver
{
    fn on_broker_rejected(
        &self,
        proposal: domain::ProposalId,
        reason: approval_command::ports::BrokerOrderRejectionReason,
    ) -> BoxFuture<'_, ()> {
        let board = self.board.clone();
        let repositories = Arc::clone(&self.repositories);
        let directory = self.directory.clone();
        Box::pin(async move {
            if let Some(found) =
                order_prerequisite_for_rejection(&repositories, &directory, &proposal, reason).await
            {
                board.observe_order_prerequisite(found);
            }
        })
    }

    fn on_cleared(&self) -> BoxFuture<'_, ()> {
        self.board.clear_order_prerequisite();
        Box::pin(std::future::ready(()))
    }
}

fn order_approval_runtime(
    ports: &Ports<AppPortTypes>,
    toss: &ProductToss,
    built: Option<Arc<ProductPipeline>>,
    completion: SubmissionCompletion,
    (journal, tracking): (&Arc<OrderSubmissionJournal>, &OrderTrackingSlot),
) -> Option<OrderApprovalRuntime> {
    let pipeline = built?;
    let trade = broker_toss_trade::TossBrokerTrade::new(
        &broker_toss::TossEndpoint::production(),
        Arc::clone(&toss.broker),
    )
    .ok()?;
    let contexts = Arc::new(OrderContexts {
        pipeline,
        proposals: Arc::new(StoredProposalInstruments(Arc::clone(&ports.settings))),
    });
    let service = approval_command::service::ApprovalService::new(
        approval_command::service::ApprovalServiceParts::<ProductApprovalTypes> {
            broker: Arc::clone(&toss.broker),
            market: Arc::clone(&toss.broker),
            settings: Arc::clone(&ports.settings),
            rates: Arc::clone(&ports.settings),
            proposals: Arc::clone(&ports.settings),
            consumption: Arc::clone(&ports.settings),
            reports: Arc::clone(&ports.settings),
            audit: Arc::clone(&ports.settings),
            contexts: Arc::clone(&contexts),
            redrafter: contexts,
            freeze: Arc::clone(journal.freeze()),
            clock: Arc::clone(&ports.clock),
            presence: Arc::clone(&ports.presence),
            tx_port: Arc::new(LedgerTxPort(Arc::new(StoredSubmissionLedger {
                repositories: Arc::clone(&ports.settings),
                journal: Arc::clone(journal),
                tracking: tracking.clone(),
            }))),
            trade: Arc::new(trade),
            events: forwarding_bus(&ports.events),
        },
    );
    Some(
        OrderApprovalRuntime::new(Arc::new(service))
            .with_journal(Arc::clone(journal))
            .with_completion(completion),
    )
}

fn product_submission_completion(
    ports: &Ports<AppPortTypes>,
    directory: &InstrumentDirectory,
    self_check_board: &SelfCheckBoard,
) -> SubmissionCompletion {
    let recorder = src_tauri::signal_response::SignalExecutionRecorder::new(
        Arc::clone(&ports.settings),
        Arc::clone(&ports.clock),
        Arc::new(StoredProposalInstruments(Arc::clone(&ports.settings))),
    );
    let prerequisites = Arc::new(ProductOrderPrerequisiteObserver {
        board: self_check_board.clone(),
        repositories: Arc::clone(&ports.settings),
        directory: directory.clone(),
    });
    SubmissionCompletion::new(Arc::new(recorder), prerequisites)
}

struct ProductAiStatus {
    install: ClaudeInstall,
    queue: Arc<ProductQueue>,
}

impl ProductAiStatus {
    async fn resolved_usage(&self) -> application::AiUsage {
        match self.queue.current_usage().await {
            application::AiUsage::Waiting(application::ResetTime::NotProvided) => {
                self.fallback_rate_limit_usage().await
            }
            application::AiUsage::Available(utilization) => {
                application::AiUsage::Available(utilization)
            }
            application::AiUsage::Waiting(application::ResetTime::Known(resumes_at)) => {
                application::AiUsage::Waiting(application::ResetTime::Known(resumes_at))
            }
            application::AiUsage::Unknown => application::AiUsage::Unknown,
        }
    }

    async fn fallback_rate_limit_usage(&self) -> application::AiUsage {
        match self.queue.evaluate_chat_quota().await {
            ai_claude_code::QuotaDecision::WaitRateLimit { resumes_at, .. } => {
                application::AiUsage::Waiting(application::ResetTime::Known(resumes_at))
            }
            ai_claude_code::QuotaDecision::Allowed
            | ai_claude_code::QuotaDecision::WaitScheduledBudget { .. } => {
                application::AiUsage::Unknown
            }
        }
    }
}

impl AiStatusProbe for ProductAiStatus {
    fn install(&self) -> ClaudeInstall {
        self.install
    }

    fn limit(&self) -> BoxFuture<'_, AiLimit> {
        Box::pin(async move {
            match self.queue.evaluate_chat_quota().await {
                ai_claude_code::QuotaDecision::WaitRateLimit { resumes_at, .. } => {
                    AiLimit::Waiting(resumes_at)
                }
                ai_claude_code::QuotaDecision::Allowed
                | ai_claude_code::QuotaDecision::WaitScheduledBudget { .. } => AiLimit::Available,
            }
        })
    }

    fn usage(&self) -> BoxFuture<'_, application::AiUsage> {
        Box::pin(self.resolved_usage())
    }
}

fn product_self_check(
    ai: &ProductAiParts,
    repositories: &Arc<SqliteRepositories>,
    clock: &Arc<platform_macos::SystemClock>,
) -> SelfCheckIpcState {
    let shared_clock: Arc<dyn application::Clock> =
        Arc::<platform_macos::SystemClock>::clone(clock);
    SelfCheckIpcState::new(
        Arc::new(ProductAiStatus {
            install: ai.claude_installed,
            queue: Arc::clone(&ai.queue),
        }),
        Arc::clone(repositories),
    )
    .with_web_model(ai.web_model.board.clone())
    .with_board(ai.self_check_board.clone())
    .with_usage_store(Arc::clone(repositories), shared_clock)
    .with_settings(Arc::clone(repositories))
    .with_preferences(Arc::clone(repositories))
}

struct TossResolutionSource(Arc<ProductBroker>);

impl ResolutionSource for TossResolutionSource {
    fn candles<'a>(
        &'a self,
        instrument: &'a domain::QuoteInstrument,
        window: domain::TimeInterval,
        period: domain::CandlePeriod,
        adjustment: domain::PriceAdjustment,
    ) -> BoxFuture<'a, Result<Vec<domain::Candle>, application::PortError>> {
        use application::BrokerRead as _;
        Box::pin(self.0.candles(instrument, window, period, adjustment))
    }

    fn calendar_on(
        &self,
        market: domain::KnownMarket,
        date: domain::CalendarDate,
    ) -> BoxFuture<'_, Result<domain::MarketCalendar, application::PortError>> {
        Box::pin(self.0.calendar_on(market, date))
    }
}

impl MarketCalendars for TossResolutionSource {
    fn calendar_on(
        &self,
        market: domain::KnownMarket,
        date: domain::CalendarDate,
    ) -> BoxFuture<'_, Result<domain::MarketCalendar, application::PortError>> {
        Box::pin(self.0.calendar_on(market, date))
    }
}

const OPEN_COMMAND: &str = "/usr/bin/open";

struct MacUrlOpener;

fn open_url(
    url: &str,
) -> Result<application::ExternalUrlOpened, application::ExternalUrlOpenerError> {
    let status = std::process::Command::new(OPEN_COMMAND)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|_error| application::ExternalUrlOpenerError::LaunchFailed)?;
    if status.success() {
        Ok(application::ExternalUrlOpened)
    } else {
        Err(application::ExternalUrlOpenerError::LaunchFailed)
    }
}

impl application::ExternalUrlOpener for MacUrlOpener {
    async fn open(
        &self,
        url: &domain::AuthorizedExternalUrl,
    ) -> Result<application::ExternalUrlOpened, application::ExternalUrlOpenerError> {
        let target = String::from(url.canonical_url().as_str());
        tauri::async_runtime::spawn_blocking(move || open_url(&target))
            .await
            .map_err(|_error| application::ExternalUrlOpenerError::LaunchFailed)?
    }
}

const PUBLIC_IP_SERVICE: &str = "https://api.ipify.org";
const CLIPBOARD_COMMAND: &str = "/usr/bin/pbcopy";

struct ServicePublicIp(Option<sources::PublicIpClient>);

impl PublicIpLookup for ServicePublicIp {
    fn lookup(&self) -> BoxFuture<'_, Result<std::net::IpAddr, LookupFailed>> {
        Box::pin(async move {
            let client = self.0.as_ref().ok_or(LookupFailed)?;
            client
                .lookup()
                .await
                .map(|address| address.as_ip())
                .map_err(|_error| LookupFailed)
        })
    }
}

struct MacClipboard;

fn write_clipboard(text: &str) -> Result<(), LookupFailed> {
    use std::io::Write;
    let mut child = std::process::Command::new(CLIPBOARD_COMMAND)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|_error| LookupFailed)?;
    let written = child
        .stdin
        .take()
        .ok_or(LookupFailed)
        .and_then(|mut stdin| {
            stdin
                .write_all(text.as_bytes())
                .map_err(|_error| LookupFailed)
        });
    let status = child.wait().map_err(|_error| LookupFailed)?;
    written?;
    if status.success() {
        Ok(())
    } else {
        Err(LookupFailed)
    }
}

impl TextClipboard for MacClipboard {
    fn copy(&self, text: String) -> BoxFuture<'_, Result<(), LookupFailed>> {
        Box::pin(async move {
            tauri::async_runtime::spawn_blocking(move || write_clipboard(&text))
                .await
                .map_err(|_error| LookupFailed)?
        })
    }
}

fn public_ip_runtime(clock: &Arc<platform_macos::SystemClock>) -> PublicIpRuntime {
    let client = sources::PublicIpEndpoint::service(PUBLIC_IP_SERVICE)
        .and_then(sources::PublicIpClient::new)
        .ok();
    let shared_clock: Arc<dyn application::Clock> =
        Arc::<platform_macos::SystemClock>::clone(clock);
    PublicIpRuntime::new(
        Arc::new(ServicePublicIp(client)),
        Arc::new(MacClipboard),
        shared_clock,
    )
}

const TOSS_RECHECK_SECONDS: u64 = 3_600;

async fn restore_saved_holdings<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if let Some(holdings) = tauri::Manager::try_state::<HoldingsListener>(app) {
        let _restored = holdings.inner().restore_saved().await;
    }
    let (Some(ports), Some(repositories)) = (
        tauri::Manager::try_state::<Ports<AppPortTypes>>(app),
        tauri::Manager::try_state::<Arc<SqliteRepositories>>(app),
    ) else {
        return;
    };
    if !ports.saved_accounts.current().is_empty() {
        return;
    }
    let latest = {
        let guard = repositories.shared().read().await;
        match guard.as_ref() {
            Some(database) => store_sqlite::HoldingsStore::new(database)
                .latest_account()
                .await
                .ok()
                .flatten(),
            None => None,
        }
    };
    if let Some(account) = latest
        && ports.saved_accounts.current().is_empty()
        && ports.saved_accounts.replace(vec![account])
            == src_tauri::broker_link::SelectionChange::Changed
    {
        let _delivery = ports
            .events
            .publish(domain::DomainEvent::AccountSelectionChanged);
    }
}

async fn refresh_order_tracking(handle: &tauri::AppHandle<tauri::Wry>) {
    if let Some(tracking) = tauri::Manager::try_state::<OrderTrackingState>(handle) {
        let _summary = tracking.backend().refresh_tracked().await;
        let _reconciled = tracking.backend().reconcile_now().await;
    }
}

fn start_toss_check(app: &tauri::AppHandle<tauri::Wry>) {
    if let Some(state) = tauri::Manager::try_state::<TossLinkState>(app) {
        let link = state.inner().clone();
        let handle = app.clone();
        let _check = tauri::async_runtime::spawn(async move {
            let _setup = src_tauri::database::wait_for_setup(&handle).await;
            restore_saved_holdings(&handle).await;
            loop {
                let _state = link.backend().check().await;
                refresh_order_tracking(&handle).await;
                tokio::time::sleep(std::time::Duration::from_secs(TOSS_RECHECK_SECONDS)).await;
            }
        });
    }
}

struct ProductMasterFeed<S: application::SecretStore + 'static = ProductSecrets> {
    broker: Arc<ProductBrokerFor<S>>,
    store: Arc<SqliteRepositories>,
}

impl<S: application::SecretStore + 'static> InstrumentMasterFeed for ProductMasterFeed<S> {
    fn fetch(
        &self,
        market: domain::KnownMarket,
    ) -> BoxFuture<'_, Result<domain::InstrumentMaster, application::PortError>> {
        Box::pin(async move {
            self.broker
                .instrument_master(self.store.as_ref(), self.store.as_ref(), market)
                .await
        })
    }

    fn install(&self, facts: domain::MasterInstrumentFacts) {
        self.broker.replace_market_master(facts);
    }

    fn save(&self, master: SavedMaster) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            let _saved = store_sqlite::MasterSnapshots(self.store.as_ref())
                .save(master.market, master.refreshed_at, master.instruments)
                .await;
        })
    }

    fn saved(&self) -> BoxFuture<'_, Vec<SavedMaster>> {
        Box::pin(async move {
            store_sqlite::MasterSnapshots(self.store.as_ref())
                .stored()
                .await
                .map_or_else(
                    |_error| Vec::new(),
                    |stored| {
                        stored
                            .into_iter()
                            .map(|master| SavedMaster {
                                market: master.market,
                                refreshed_at: master.refreshed_at,
                                instruments: master.instruments,
                            })
                            .collect()
                    },
                )
        })
    }
}

struct StreamMasterFeed {
    inner: ProductMasterFeed,
    stream: Arc<TossStreamRuntime>,
}

impl InstrumentMasterFeed for StreamMasterFeed {
    fn fetch(
        &self,
        market: domain::KnownMarket,
    ) -> BoxFuture<'_, Result<domain::InstrumentMaster, application::PortError>> {
        self.inner.fetch(market)
    }

    fn install(&self, facts: domain::MasterInstrumentFacts) {
        self.stream.replace_market_master(facts.clone());
        self.inner.install(facts);
    }

    fn save(&self, master: SavedMaster) -> BoxFuture<'_, ()> {
        self.inner.save(master)
    }

    fn saved(&self) -> BoxFuture<'_, Vec<SavedMaster>> {
        self.inner.saved()
    }
}

fn holdings_listener(
    ports: &Ports<AppPortTypes>,
    toss: &ProductToss,
    repositories: &Arc<SqliteRepositories>,
    directory: &InstrumentDirectory,
    clock: &Arc<platform_macos::SystemClock>,
) -> HoldingsListener {
    let shared_clock: Arc<dyn application::Clock> =
        Arc::<platform_macos::SystemClock>::clone(clock);
    let refresh = MasterRefresh::new(
        Arc::new(StreamMasterFeed {
            inner: ProductMasterFeed {
                broker: Arc::clone(&toss.broker),
                store: Arc::clone(repositories),
            },
            stream: Arc::clone(&toss.stream),
        }),
        directory.clone(),
        shared_clock,
    );
    HoldingsListener::new(
        Arc::new(AccountSelector::new(
            Arc::clone(&toss.broker),
            ports.saved_accounts.clone(),
            Arc::clone(&ports.events),
        )),
        Arc::new(refresh),
        Arc::new(PortsHoldingsSync::from_ports(ports)),
    )
}

struct LoginStartInputs {
    mode: src_tauri::platform::autostart::LaunchMode,
    setup: Option<src_tauri::platform::autostart::LoginItemsSetup>,
}

fn installed_bundle_from(executable: &Path) -> Option<PathBuf> {
    let bundle = executable.parent()?.parent()?.parent()?;
    bundle
        .extension()
        .filter(|extension| *extension == "app")
        .map(|_app| bundle.to_path_buf())
}

fn installed_bundle() -> Option<PathBuf> {
    let executable = std::env::current_exe().ok()?;
    installed_bundle_from(&executable)
}

fn launch_mode_from_args<I, S>(args: I) -> src_tauri::platform::autostart::LaunchMode
where
    I: IntoIterator<Item = S>,
    S: AsRef<std::ffi::OsStr>,
{
    use src_tauri::platform::autostart::{LOGIN_ARGUMENT, LaunchMode};
    if args
        .into_iter()
        .any(|argument| argument.as_ref() == std::ffi::OsStr::new(LOGIN_ARGUMENT))
    {
        LaunchMode::LoginBackground
    } else {
        LaunchMode::Interactive
    }
}

fn login_start_inputs<I, S>(
    args: I,
    home: Option<PathBuf>,
    bundle: Option<PathBuf>,
    data_dir: Option<PathBuf>,
) -> LoginStartInputs
where
    I: IntoIterator<Item = S>,
    S: AsRef<std::ffi::OsStr>,
{
    use src_tauri::platform::autostart::{LaunchAgentAutostart, LoginItemsSetup};
    let mode = launch_mode_from_args(args);
    let setup = match (home, bundle, data_dir) {
        (Some(home_dir), Some(bundle_path), Some(dir)) => Some(LoginItemsSetup {
            port: LaunchAgentAutostart::in_home(&home_dir, bundle_path),
            data_dir: dir,
        }),
        (None, _, _) | (Some(_), None, _) | (Some(_), Some(_), None) => None,
    };
    LoginStartInputs { mode, setup }
}

fn manage_login_start<R: tauri::Runtime>(
    builder: tauri::Builder<R>,
    inputs: LoginStartInputs,
) -> tauri::Builder<R> {
    let with_mode = builder.manage(inputs.mode);
    match inputs.setup {
        Some(setup) => with_mode.manage(setup),
        None => with_mode,
    }
}

fn start_warm_chat(app: &tauri::AppHandle<tauri::Wry>) {
    let warm_chat = tauri::Manager::try_state::<WarmChatSlot>(app).map(|slot| slot.inner().clone());
    let ai_settings =
        tauri::Manager::try_state::<AiSettingsIpcState>(app).map(|state| state.inner().clone());
    if warm_chat.is_none() && ai_settings.is_none() {
        return;
    }
    let handle = app.clone();
    let _started = tauri::async_runtime::spawn(async move {
        match src_tauri::database::wait_for_setup(&handle).await {
            src_tauri::database::SetupWait::Settled(src_tauri::database::DatabaseStatus::Ready) => {
                if let Some(settings) = ai_settings {
                    let _applied = settings.sync_budget().await;
                }
                if let Some(slot) = warm_chat {
                    slot.schedule_prewarm();
                }
            }
            src_tauri::database::SetupWait::Settled(
                src_tauri::database::DatabaseStatus::NotConfigured
                | src_tauri::database::DatabaseStatus::Failed(_),
            )
            | src_tauri::database::SetupWait::TimedOut => {}
        }
    });
}

fn run_primary(
    app: tauri::App<tauri::Wry>,
    early_activation: Option<ActivationSlot<tauri::Wry>>,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(activation) = early_activation {
        activation.bind(app.handle());
    } else {
        let socket_path = SocketPath::try_new(
            tauri::Manager::path(&app)
                .app_data_dir()?
                .join("instance.sock"),
        )
        .map_err(|error| std::io::Error::other(format!("{error:?}")))?;
        let single_instance = attach_to_app(app.handle(), socket_path)
            .map_err(|error| std::io::Error::other(format!("{error:?}")))?;
        match single_instance {
            InstanceAcquisition::Primary(guard) => {
                let _managed = tauri::Manager::manage(&app, InstanceSlot::holding(guard));
            }
            InstanceAcquisition::SecondaryNotified => return Ok(()),
        }
    }
    let _reload = src_tauri::platform::app_menu::install(&app);
    let tray = src_tauri::platform::menu_bar::install(&app);
    src_tauri::platform::residency::settle_menu_bar(app.handle(), tray);
    start_updates(app.handle());
    start_toss_check(app.handle());
    start_warm_chat(app.handle());
    run_app(app, |handle, code| {
        stop_web_model(handle);
        handle.exit(code.as_i32());
    });
    Ok(())
}

struct ProductToss {
    secrets: Arc<ProductSecrets>,
    broker: Arc<ProductBroker>,
    stream: Arc<TossStreamRuntime>,
    directory: InstrumentDirectory,
    portfolios: Arc<store_sqlite::SqlitePortfolioStore>,
    accounts: src_tauri::broker_link::AccountSlot,
    sectors: Arc<src_tauri::sector_classes::SectorClasses>,
    performance: Arc<src_tauri::performance_book::PerformanceBook>,
    macro_series: Arc<ProductMacroSeries<ProductSecrets>>,
    dart_usage: Arc<DartUsageMeter>,
    dart_http: Option<Arc<sources::SourceHttpClient>>,
}

struct ProductStreamTargets {
    portfolios: Arc<store_sqlite::SqlitePortfolioStore>,
    repositories: Arc<SqliteRepositories>,
    accounts: src_tauri::broker_link::AccountSlot,
    directory: InstrumentDirectory,
}

fn append_portfolio_symbols(
    found: &mut Vec<(domain::KnownMarket, domain::Symbol)>,
    record: &domain::SyncRecord<domain::Portfolio>,
) {
    let portfolio = match record.outcome() {
        domain::SyncOutcome::Complete(value) | domain::SyncOutcome::Partial(value) => value,
        domain::SyncOutcome::Failed | domain::SyncOutcome::AccessBlocked => return,
    };
    for holding in portfolio.holdings() {
        let market = match holding.instrument().market() {
            domain::Market::Kr => domain::KnownMarket::Kr,
            domain::Market::Us => domain::KnownMarket::Us,
            domain::Market::Unknown(_) => continue,
        };
        found.push((market, holding.instrument().symbol().clone()));
    }
}

fn append_watchlist_symbols(
    found: &mut Vec<(domain::KnownMarket, domain::Symbol)>,
    directory: &InstrumentDirectory,
    watchlist: &application::Watchlist,
) {
    for instrument_id in watchlist.instruments() {
        if let Some(master) = directory.master(&instrument_id) {
            let market = match master.row().currency {
                domain::Currency::Krw => domain::KnownMarket::Kr,
                domain::Currency::Usd => domain::KnownMarket::Us,
            };
            found.push((market, master.row().symbol.clone()));
        }
    }
}

impl ProductStreamTargets {
    async fn collect_symbols(&self) -> Vec<(domain::KnownMarket, domain::Symbol)> {
        let mut found = Vec::new();
        for account in self.accounts.current() {
            if let Ok(Some(record)) =
                application::PortfolioRepository::latest(self.portfolios.as_ref(), &account).await
            {
                append_portfolio_symbols(&mut found, &record);
            }
        }
        if let Ok(watchlist) =
            application::WatchlistRepository::load(self.repositories.as_ref()).await
        {
            append_watchlist_symbols(&mut found, &self.directory, &watchlist);
        }
        found
    }
}

impl StreamSymbolTargets for ProductStreamTargets {
    fn symbols(&self) -> BoxFuture<'_, Vec<(domain::KnownMarket, domain::Symbol)>> {
        Box::pin(self.collect_symbols())
    }
}

fn catalog_portfolio(
    toss: &ProductToss,
    repositories: &Arc<SqliteRepositories>,
    directory: &InstrumentDirectory,
) -> CatalogPortfolio {
    CatalogPortfolio::connected(
        Arc::new(
            StoredPortfolioTools::new(
                Arc::clone(&toss.portfolios),
                (Arc::clone(repositories), Arc::clone(repositories)),
                toss.accounts.clone(),
                directory.clone(),
            )
            .with_sectors(Arc::clone(&toss.sectors))
            .with_performance(Arc::clone(&toss.performance)),
        ),
        directory.clone(),
    )
}

struct TossPerformanceFeed(Arc<ProductBroker>);

impl src_tauri::performance_book::PerformanceFeed for TossPerformanceFeed {
    fn transactions<'a>(
        &'a self,
        account: &'a domain::AccountId,
        window: domain::SettlementWindow,
    ) -> BoxFuture<'a, Result<application::TransactionRead, application::PortError>> {
        use application::BrokerRead as _;
        Box::pin(async move {
            self.0
                .transactions(account, window, &domain::TransactionFilter::all())
                .await
        })
    }

    fn calendar_on(
        &self,
        market: domain::KnownMarket,
        date: domain::CalendarDate,
    ) -> BoxFuture<'_, Result<domain::MarketCalendar, application::PortError>> {
        Box::pin(self.0.calendar_on(market, date))
    }

    fn fx_at(
        &self,
        at: domain::Timestamp,
    ) -> BoxFuture<'_, Result<domain::FxRate, application::PortError>> {
        use application::MarketInfo as _;
        Box::pin(
            self.0
                .fx_rate(domain::FxPair::UsdKrw, domain::FxRateKind::Mid, Some(at)),
        )
    }

    fn buying_power<'a>(
        &'a self,
        account: &'a domain::AccountId,
        currency: domain::Currency,
    ) -> BoxFuture<'a, Result<domain::BuyingPower, application::PortError>> {
        use application::BrokerRead as _;
        Box::pin(self.0.buying_power(account, currency))
    }

    fn daily_candles<'a>(
        &'a self,
        instrument: &'a domain::QuoteInstrument,
        window: domain::TimeInterval,
    ) -> BoxFuture<'a, Result<Vec<domain::Candle>, application::PortError>> {
        Box::pin(self.0.history_daily_candles(instrument, window))
    }
}

fn product_performance(
    broker: &Arc<ProductBroker>,
    clock: &Arc<platform_macos::SystemClock>,
) -> Arc<src_tauri::performance_book::PerformanceBook> {
    let shared: Arc<dyn application::Clock> = Arc::<platform_macos::SystemClock>::clone(clock);
    Arc::new(src_tauri::performance_book::PerformanceBook::new(
        Arc::new(src_tauri::performance_book::FeedHistory::new(
            Arc::new(TossPerformanceFeed(Arc::clone(broker))),
            Arc::clone(&shared),
        )),
        shared,
    ))
}

fn product_toss(
    clock: &Arc<platform_macos::SystemClock>,
    events: &Arc<application::EventBus>,
    repositories: &Arc<SqliteRepositories>,
) -> Result<ProductToss, std::io::Error> {
    let secrets = Arc::new(product_secrets());
    let portfolios = Arc::new(store_sqlite::SqlitePortfolioStore::new(
        repositories.as_ref().clone(),
    ));
    let accounts = src_tauri::broker_link::AccountSlot::default();
    let directory = InstrumentDirectory::default();
    let targets: Arc<dyn StreamSymbolTargets> = Arc::new(ProductStreamTargets {
        portfolios: Arc::clone(&portfolios),
        repositories: Arc::clone(repositories),
        accounts: accounts.clone(),
        directory: directory.clone(),
    });
    let endpoint = broker_toss::TossEndpoint::production();
    let broker = live_toss_read(
        &endpoint,
        Arc::clone(&secrets),
        Arc::clone(clock),
        Arc::clone(events),
    )
    .map_err(|error| std::io::Error::other(format!("{error:?}")))?;
    let stream = product_toss_stream(
        (&endpoint, &broker_toss::TossWsEndpoint::production()),
        clock,
        Arc::clone(events),
        (accounts.clone(), targets),
    )
    .map_err(|error| std::io::Error::other(format!("{error:?}")))?;
    broker.tokens().renewal().bind(Arc::clone(&stream));
    let shared_broker = Arc::new(broker);
    let sectors = Arc::new(src_tauri::sector_classes::SectorClasses::new(
        Arc::new(src_tauri::sector_classes::MarketSectorFeed(Arc::clone(
            &shared_broker,
        ))),
        Arc::<platform_macos::SystemClock>::clone(clock),
    ));
    let performance = product_performance(&shared_broker, clock);
    let macro_series = Arc::new(product_macro_series(clock, &secrets, repositories, events));
    let shared_clock: Arc<dyn application::Clock> =
        Arc::<platform_macos::SystemClock>::clone(clock);
    let dart_usage = Arc::new(DartUsageMeter::new(
        shared_clock,
        Arc::new(LoggedSourceCalls),
    ));
    Ok(ProductToss {
        secrets,
        stream,
        directory,
        sectors,
        performance,
        macro_series,
        dart_usage,
        dart_http: None,
        broker: shared_broker,
        portfolios,
        accounts,
    })
}

fn product_ports(
    repositories: &Arc<SqliteRepositories>,
    (notifier, toss): (Arc<ProductNotifier>, &ProductToss),
    shared_clock: &Arc<platform_macos::SystemClock>,
    events: Arc<application::EventBus>,
    ai: ProductAiParts,
) -> Ports<AppPortTypes> {
    let fundamentals_gate: Arc<dyn FundamentalsGate> = Arc::new(MultiMarketFundamentalsGate {
        dart: DartFundamentalsGate {
            switches: Arc::new(RepositorySourceSwitches(Arc::clone(repositories))),
            secrets: Arc::clone(&toss.secrets),
        },
    });
    let fundamentals = Arc::new(
        RememberedFundamentals::with_clock(
            product_fundamentals(
                shared_clock,
                &toss.secrets,
                repositories,
                &events,
                (&toss.dart_usage, toss.dart_http.clone()),
            ),
            Arc::<platform_macos::SystemClock>::clone(shared_clock),
        )
        .with_gate(fundamentals_gate)
        .with_store(Arc::clone(repositories)),
    );
    Ports::<AppPortTypes> {
        broker_read: Arc::clone(&toss.broker),
        market_info: Arc::clone(&toss.broker),
        macro_series: Arc::clone(&toss.macro_series),
        fundamentals,
        ai_provider: ai.ai,
        chat_repository: Arc::clone(repositories),
        chat_ledger: Arc::clone(repositories),
        chat_queue: ai.queue,
        warm_chat: ai.warm_chat,
        ai_jobs: ai.jobs,
        portfolios: Arc::clone(&toss.portfolios),
        transactions: Arc::clone(repositories),
        market_data: Arc::clone(repositories),
        news: Arc::clone(repositories),
        theses: Arc::clone(repositories),
        estimates: Arc::clone(repositories),
        signals: Arc::clone(repositories),
        proposals: Arc::clone(repositories),
        valuations: Arc::clone(repositories),
        settings: Arc::clone(repositories),
        audit: Arc::clone(repositories),
        secrets: Arc::clone(&toss.secrets),
        notifier,
        news_feeds: Vec::new(),
        clock: Arc::clone(shared_clock),
        presence: Arc::new(platform_macos::MacOsPresence::new(
            platform_macos::NativeRiskDialog,
            platform_macos::NativeOrderDialog,
            platform_macos::LocalDeviceOwnerAuth,
        )),
        events,
        saved_accounts: toss.accounts.clone(),
        database: Arc::new(database_factory(Arc::clone(shared_clock))),
    }
}

type ProductSecrets = secrets_keychain::KeychainSecretStore<secrets_keychain::SystemKeychain>;

type ProductBrokerFor<S> = LiveTossRead<S, platform_macos::SystemClock>;
type ProductBroker = ProductBrokerFor<ProductSecrets>;

#[derive(Debug, Clone, Default)]
struct TossStreamRenewal {
    slot: TossStreamSlot,
}

impl TossStreamRenewal {
    fn bind(&self, runtime: Arc<TossStreamRuntime>) {
        self.slot.bind(runtime);
    }
}

impl broker_toss::TokenRenewal for TossStreamRenewal {
    async fn close(&self) -> Result<(), broker_toss::TokenError> {
        if let Some(runtime) = self.slot.get() {
            runtime.handle_close().await;
        }
        Ok(())
    }

    async fn reconnect(
        &self,
        token: &application::SecretValue,
    ) -> Result<(), broker_toss::TokenError> {
        if let Some(runtime) = self.slot.get() {
            runtime.handle_reconnect(token).await;
        }
        Ok(())
    }

    async fn resubscribe(&self) -> Result<(), broker_toss::TokenError> {
        if let Some(runtime) = self.slot.get() {
            runtime.handle_resubscribe().await;
        }
        Ok(())
    }

    async fn reconcile_orders(
        &self,
        token: &application::SecretValue,
    ) -> Result<(), broker_toss::TokenError> {
        if let Some(runtime) = self.slot.get() {
            runtime.handle_reconcile_orders(token).await;
        }
        Ok(())
    }
}

fn build_ws_subscriptions(
    accounts: &[domain::AccountId],
    symbols: &[(domain::KnownMarket, domain::Symbol)],
) -> broker_toss::WsSubscriptionSet {
    let mut set = broker_toss::WsSubscriptionSet::new();
    for account in accounts {
        let _added = set.insert(broker_toss::WsTopic::personal_order(account));
    }
    let mut seen = BTreeSet::new();
    for (market, symbol) in symbols {
        if set.len() >= broker_toss::MAX_TOPICS_PER_CONNECTION {
            break;
        }
        if seen.insert((*market, symbol.clone())) {
            let _added = set.insert(broker_toss::WsTopic::trade(*market, symbol));
        }
    }
    set
}

struct TossWsBridge(Arc<broker_toss::TossWsClient>);

fn map_ws_step(
    next: &Result<broker_toss::WsDispatchedEvent, broker_toss::WsClientError>,
) -> StreamStep {
    match next {
        Ok(
            broker_toss::WsDispatchedEvent::QuoteUpdated { .. }
            | broker_toss::WsDispatchedEvent::OrderReconciled { .. }
            | broker_toss::WsDispatchedEvent::SubscriptionsAck { .. }
            | broker_toss::WsDispatchedEvent::Pong
            | broker_toss::WsDispatchedEvent::RateLimited { .. }
            | broker_toss::WsDispatchedEvent::ProtocolErrorFrame { .. }
            | broker_toss::WsDispatchedEvent::IgnoredTopic { .. },
        ) => StreamStep::Active,
        Ok(broker_toss::WsDispatchedEvent::Disconnected(
            broker_toss::WsDisconnectCause::AuthRevoked
            | broker_toss::WsDisconnectCause::ClientClosed,
        ))
        | Err(
            broker_toss::WsClientError::NotConnected
            | broker_toss::WsClientError::Unauthorized
            | broker_toss::WsClientError::Forbidden,
        ) => StreamStep::AuthLost,
        Ok(broker_toss::WsDispatchedEvent::Disconnected(
            broker_toss::WsDisconnectCause::ServerShutdown
            | broker_toss::WsDisconnectCause::ServerClosed(_)
            | broker_toss::WsDisconnectCause::AccountConnectionLimitEvicted
            | broker_toss::WsDisconnectCause::TransportError,
        ))
        | Err(
            broker_toss::WsClientError::ServiceUnavailable
            | broker_toss::WsClientError::UnexpectedUpgradeStatus(_)
            | broker_toss::WsClientError::Transport(_)
            | broker_toss::WsClientError::Frame
            | broker_toss::WsClientError::Protocol(_)
            | broker_toss::WsClientError::ReconcileFailed,
        ) => StreamStep::TransientDisconnect,
    }
}

impl StreamClient for TossWsBridge {
    fn connect<'a>(
        &'a self,
        token: &'a application::SecretValue,
    ) -> BoxFuture<'a, StreamCallOutcome> {
        Box::pin(async move {
            match self.0.connect(token).await {
                Ok(()) => StreamCallOutcome::Ok,
                Err(_) => StreamCallOutcome::Failed,
            }
        })
    }

    fn disconnect(&self) -> BoxFuture<'_, ()> {
        Box::pin(self.0.disconnect())
    }

    fn sync_subscriptions<'a>(
        &'a self,
        accounts: &'a [domain::AccountId],
        symbols: &'a [(domain::KnownMarket, domain::Symbol)],
    ) -> BoxFuture<'a, StreamCallOutcome> {
        let desired = build_ws_subscriptions(accounts, symbols);
        Box::pin(async move {
            let existing = self.0.desired_subscriptions().await;
            if desired.is_empty() && existing.is_empty() {
                return StreamCallOutcome::Ok;
            }
            let result = if desired == existing {
                self.0.redeclare_subscriptions().await
            } else {
                self.0.declare_subscriptions(desired).await
            };
            match result {
                Ok(()) => StreamCallOutcome::Ok,
                Err(_) => StreamCallOutcome::Failed,
            }
        })
    }

    fn reconcile_orders<'a>(
        &'a self,
        token: &'a application::SecretValue,
    ) -> BoxFuture<'a, StreamCallOutcome> {
        Box::pin(async move {
            match self.0.reconcile_orders_with_token(token).await {
                Ok(_) => StreamCallOutcome::Ok,
                Err(_) => StreamCallOutcome::Failed,
            }
        })
    }

    fn reconnect_attempt<'a>(
        &'a self,
        token: &'a application::SecretValue,
        attempt: u32,
    ) -> BoxFuture<'a, StreamCallOutcome> {
        Box::pin(async move {
            match self.0.reconnect_with_backoff(token, attempt).await {
                Ok(_) => StreamCallOutcome::Ok,
                Err(_) => StreamCallOutcome::Failed,
            }
        })
    }

    fn next_step<'a>(&'a self, token: &'a application::SecretValue) -> BoxFuture<'a, StreamStep> {
        Box::pin(async move { map_ws_step(&self.0.next_event(token).await) })
    }

    fn replace_market_master(&self, master: domain::MasterInstrumentFacts) {
        self.0.replace_market_master(master);
    }

    fn is_connected(&self) -> BoxFuture<'_, bool> {
        Box::pin(self.0.is_connected())
    }
}

type LiveTossRead<S, C> =
    broker_toss::TossAccountRead<SharedSecrets<S>, SharedClock<C>, TossStreamRenewal>;

fn live_toss_read<S, C>(
    endpoint: &broker_toss::TossEndpoint,
    secrets: Arc<S>,
    clock: Arc<C>,
    events: Arc<application::EventBus>,
) -> Result<LiveTossRead<S, C>, broker_toss::TossHttpError>
where
    S: application::SecretStore + 'static,
    C: application::Clock + 'static,
{
    let shared_clock: Arc<dyn application::Clock> = Arc::<C>::clone(&clock);
    let client = broker_toss::TossHttpClient::new(
        endpoint,
        shared_clock,
        Arc::new(broker_toss::TokioRequestWait),
    )?;
    let tokens = broker_toss::TokenManager::new(
        client,
        SharedSecrets(secrets),
        SharedClock(Arc::clone(&clock)),
        TossStreamRenewal::default(),
        events,
    );
    let master = domain::MasterInstrumentFacts::try_new(Vec::new())
        .map_err(|_error| broker_toss::TossHttpError::Configuration)?;
    Ok(
        broker_toss::TossAccountRead::new(tokens, SharedClock(clock), master)
            .showing_unmatched_holdings()
            .with_live_market_sessions(),
    )
}

fn product_toss_stream<C>(
    (endpoint, ws_endpoint): (&broker_toss::TossEndpoint, &broker_toss::TossWsEndpoint),
    clock: &Arc<C>,
    events: Arc<application::EventBus>,
    (accounts, targets): (
        src_tauri::broker_link::AccountSlot,
        Arc<dyn StreamSymbolTargets>,
    ),
) -> Result<Arc<TossStreamRuntime>, broker_toss::TossHttpError>
where
    C: application::Clock + 'static,
{
    let shared_clock: Arc<dyn application::Clock> = Arc::<C>::clone(clock);
    let ws_http = broker_toss::TossHttpClient::new(
        endpoint,
        Arc::clone(&shared_clock),
        Arc::new(broker_toss::TokioRequestWait),
    )?;
    let connector = broker_toss::TossWsConnector::new(ws_endpoint)?;
    let master = domain::MasterInstrumentFacts::try_new(Vec::new())
        .map_err(|_error| broker_toss::TossHttpError::Configuration)?;
    let ws = Arc::new(broker_toss::TossWsClient::new(
        broker_toss::TossWsDeps {
            connector,
            http: ws_http,
            clock: shared_clock,
            wait: Arc::new(broker_toss::TokioRequestWait),
            master: Arc::new(master),
            bus: events,
            slot_pool: Arc::new(broker_toss::WsAccountSlotPool::new(2)),
        },
        broker_toss::WsConfig::default(),
    ));
    Ok(Arc::new(TossStreamRuntime::new(
        Arc::new(TossWsBridge(ws)),
        accounts,
        targets,
    )))
}

const fn probe_failure(error: broker_toss::TokenError) -> ProbeFailure {
    use application::PortErrorKind;
    match error {
        broker_toss::TokenError::MissingCredentials => ProbeFailure::MissingKeys,
        broker_toss::TokenError::Rejected(PortErrorKind::AccessDenied(denial)) => {
            ProbeFailure::Denied(denial)
        }
        broker_toss::TokenError::Rejected(PortErrorKind::InvalidRequest(_))
        | broker_toss::TokenError::Http(broker_toss::TossHttpError::InvalidCredential) => {
            ProbeFailure::RejectedKey
        }
        broker_toss::TokenError::RevokedRepeated => ProbeFailure::KeyInUse,
        broker_toss::TokenError::Store(failure) => ProbeFailure::Store(failure),
        broker_toss::TokenError::Rejected(_)
        | broker_toss::TokenError::Http(_)
        | broker_toss::TokenError::InvalidResponse
        | broker_toss::TokenError::Renewal
        | broker_toss::TokenError::Superseded => ProbeFailure::Unavailable,
    }
}

struct LiveProbe<S, C>(Arc<LiveTossRead<S, C>>);

impl<S, C> TossProbe for LiveProbe<S, C>
where
    S: application::SecretStore + 'static,
    C: application::Clock + 'static,
{
    fn check(&self) -> BoxFuture<'_, ProbeResult> {
        Box::pin(async move { self.0.connection_status().await.map_err(probe_failure) })
    }

    fn reconnect(&self) -> BoxFuture<'_, ProbeResult> {
        Box::pin(async move { self.0.reconnect().await.map_err(probe_failure) })
    }
}

fn toss_link_state(
    toss: &ProductToss,
    holdings: HoldingsListener,
    clock: &Arc<platform_macos::SystemClock>,
) -> TossLinkState {
    let shared_clock: Arc<dyn application::Clock> =
        Arc::<platform_macos::SystemClock>::clone(clock);
    TossLinkState::new(Arc::new(TossLink::new(
        Arc::clone(&toss.secrets),
        Arc::new(LiveProbe(Arc::clone(&toss.broker))),
        Arc::new(holdings),
        shared_clock,
    )))
}

fn product_secrets() -> ProductSecrets {
    let build = if tauri::is_dev() {
        secrets_keychain::BuildKind::Development
    } else {
        secrets_keychain::BuildKind::Release
    };
    let profile = match build {
        secrets_keychain::BuildKind::Development => {
            secrets_keychain::KeychainProfile::development()
        }
        secrets_keychain::BuildKind::Release => secrets_keychain::KeychainProfile::product_login(),
    };
    secrets_keychain::KeychainSecretStore::new(profile, secrets_keychain::SystemKeychain)
}

fn database_key_provision() -> DatabaseKeyProvision {
    DatabaseKeyProvision(Box::new(secrets_keychain::generate_database_key))
}

fn start_updates(handle: &tauri::AppHandle<tauri::Wry>) {
    let mode = updates::mode_for(
        updates::current_build(),
        configured_pubkey(handle).as_deref(),
    );
    let source: Arc<dyn updates::UpdateSource> = Arc::new(TauriUpdateSource::new(handle.clone()));
    src_tauri::ipc::updates::start(handle, Arc::new(updates::UpdateCenter::new(mode, source)));
}

fn journal_state(
    repositories: &Arc<SqliteRepositories>,
    clock: &Arc<platform_macos::SystemClock>,
) -> JournalIpcState {
    JournalIpcState::from_repository(
        Arc::clone(repositories),
        Arc::<platform_macos::SystemClock>::clone(clock),
    )
}

fn product_builder(
    (scheduler_events, ui_events): (
        Arc<scheduler::SchedulerEventBridge>,
        Arc<UiEventSlot<tauri::Wry>>,
    ),
    repositories: &Arc<SqliteRepositories>,
    clock: &Arc<platform_macos::SystemClock>,
    (mut feeds, http, tracking, hints): CollectorParts,
    fundamentals: &Arc<RememberedFundamentals<ProductFundamentals<ProductSecrets>>>,
) -> tauri::Builder<tauri::Wry> {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .manage(ExternalLinkRuntime::new(
            Arc::clone(repositories),
            Arc::new(MacUrlOpener),
        ))
        .manage(scheduler_events)
        .manage(Arc::clone(repositories))
        .manage(BriefingIpcState::from_repository(Arc::clone(repositories)))
        .manage(database_key_provision())
        .manage(ui_events)
        .manage(CollectedLinker(Arc::new(AliasTitleLinker)))
        .manage(Arc::new(WakeTriggerHub::default()))
        .manage(ImportantDisclosureIpcState::new(Arc::new(
            StoredDisclosureCards {
                repositories: Arc::clone(repositories),
                clock: Arc::<platform_macos::SystemClock>::clone(clock),
            },
        )))
        .manage(ScorecardIpcState::from_repository(
            Arc::clone(repositories),
            Arc::<platform_macos::SystemClock>::clone(clock),
        ))
        .manage(RuleScorecardIpcState::from_repository(Arc::clone(
            repositories,
        )))
        .manage(journal_state(repositories, clock))
        .manage(RuleSignalExportIpcState::from_repository(
            Arc::clone(repositories),
            Arc::<platform_macos::SystemClock>::clone(clock),
        ))
        .manage(ProposalCheckState::new(Arc::new(StoredProposalStanding(
            Arc::clone(repositories),
        ))))
        .manage(public_ip_runtime(clock));
    if let Some(client) = &http.client {
        let dart_corp_map: Arc<dyn sources::DartCorpMapSource> =
            Arc::new(SharedDartCorpMapSource(Arc::clone(fundamentals)));
        attach_dart_corp_map(&mut feeds, client, &tracking, &hints, dart_corp_map);
        let dart_rss_switch: Arc<dyn sources::DartRssSwitch> =
            Arc::new(RepositorySourceSwitches(Arc::clone(repositories)));
        attach_dart_rss_switch(&mut feeds, client, &dart_rss_switch);
    }
    let sources_builder = match http.client {
        Some(client) => builder.manage(client),
        None => builder,
    };
    let with_feeds = sources_builder
        .manage(feeds)
        .manage(CollectorTelemetryBoard::default())
        .manage(tracking)
        .manage(hints)
        .manage(http.dart_usage);
    match spec_watch_inputs(clock) {
        Some(inputs) => with_feeds.manage(inputs),
        None => with_feeds,
    }
}

#[derive(Debug)]
struct LoggedSourceCalls;

impl application::DiagnosticsSink for LoggedSourceCalls {
    fn record(&self, event: &application::DiagnosticEvent) {
        src_tauri::diagnostics_log::record(event);
    }
}

const fn matches_unreachable_press(source: sources::PressMacroSource) -> bool {
    match source {
        sources::PressMacroSource::Edaily | sources::PressMacroSource::SegyeFinance => true,
        sources::PressMacroSource::Hankyung
        | sources::PressMacroSource::Maekyung
        | sources::PressMacroSource::Yonhap
        | sources::PressMacroSource::BankOfKorea
        | sources::PressMacroSource::FederalReserve => false,
    }
}

fn disclosure_feeds(
    client: &Arc<sources::SourceHttpClient>,
    clock: &Arc<platform_macos::SystemClock>,
    tracking: &src_tauri::news_tracking::NewsTracking,
    hints: &sources::NewsLinkHints,
) -> [CollectorFeed; 2] {
    [
        CollectorFeed {
            target: application::CollectionTarget::DartList,
            startup: None,
            regular: SharedFeed::new(sources::DartLatestFeed::new(
                Arc::clone(client),
                Arc::new(tracking.clone()),
                hints.clone(),
            )),
        },
        CollectorFeed {
            target: application::CollectionTarget::SecEdgar,
            startup: None,
            regular: SharedFeed::new(sources::SecTrackedFeed::new(
                sources::SecClientParts {
                    endpoint: sources::SourceEndpoint::live(),
                    clock: Arc::<platform_macos::SystemClock>::clone(clock),
                    wait: Arc::new(sources::TokioSourceWait),
                    diagnostics: Some(Arc::new(LoggedSourceCalls)),
                },
                Arc::new(tracking.clone()),
                Arc::new(tracking.clone()),
                hints.clone(),
            )),
        },
    ]
}

struct CollectorHttp {
    client: Option<Arc<sources::SourceHttpClient>>,
    dart_usage: Arc<DartUsageMeter>,
}

fn attach_dart_corp_map(
    feeds: &mut CollectorFeeds,
    client: &Arc<sources::SourceHttpClient>,
    tracking: &src_tauri::news_tracking::NewsTracking,
    hints: &sources::NewsLinkHints,
    dart_corp_map: Arc<dyn sources::DartCorpMapSource>,
) {
    if let Some(feed) = feeds
        .0
        .iter_mut()
        .find(|feed| feed.target == application::CollectionTarget::DartList)
    {
        feed.regular = SharedFeed::new(
            sources::DartLatestFeed::new(
                Arc::clone(client),
                Arc::new(tracking.clone()),
                hints.clone(),
            )
            .with_corp_map_source(dart_corp_map),
        );
    }
}

fn attach_dart_rss_switch(
    feeds: &mut CollectorFeeds,
    client: &Arc<sources::SourceHttpClient>,
    dart_rss: &Arc<dyn sources::DartRssSwitch>,
) {
    if let Some(feed) = feeds
        .0
        .iter_mut()
        .find(|feed| feed.target == application::CollectionTarget::KindDisclosure)
    {
        let make = |window| {
            SharedFeed::new(
                sources::KindDisclosureFeed::new(
                    sources::KindDisclosureClient::new(Arc::clone(client)),
                    window,
                )
                .with_dart_rss_switch(Arc::clone(dart_rss)),
            )
        };
        feed.startup = Some(make(sources::KindFetchWindow::StartupCatchUp));
        feed.regular = make(sources::KindFetchWindow::Regular);
    }
}

fn collector_sources(
    clock: &Arc<platform_macos::SystemClock>,
    tracking: &src_tauri::news_tracking::NewsTracking,
    hints: &sources::NewsLinkHints,
) -> (CollectorFeeds, CollectorHttp) {
    let shared: Arc<dyn application::Clock> = Arc::<platform_macos::SystemClock>::clone(clock);
    let dart_usage = Arc::new(DartUsageMeter::new(shared, Arc::new(LoggedSourceCalls)));
    let (feeds, client) = metered_collector_sources(clock, tracking, hints, &dart_usage);
    (feeds, CollectorHttp { client, dart_usage })
}

fn metered_collector_sources(
    clock: &Arc<platform_macos::SystemClock>,
    tracking: &src_tauri::news_tracking::NewsTracking,
    hints: &sources::NewsLinkHints,
    dart_usage: &Arc<DartUsageMeter>,
) -> (CollectorFeeds, Option<Arc<sources::SourceHttpClient>>) {
    let shared: Arc<dyn application::Clock> = Arc::<platform_macos::SystemClock>::clone(clock);
    let Ok(http) = sources::SourceHttpClient::new(
        sources::SourceEndpoint::live(),
        shared,
        Arc::new(sources::TokioSourceWait),
        None,
    ) else {
        return (CollectorFeeds::default(), None);
    };
    let sink: Arc<dyn application::DiagnosticsSink> = Arc::<DartUsageMeter>::clone(dart_usage);
    let client = Arc::new(http.with_diagnostics(sink));
    let disclosure_feeds = disclosure_feeds(&client, clock, tracking, hints);
    let mut feeds: Vec<CollectorFeed> = sources::PressMacroSource::ALL
        .into_iter()
        .filter(|source| !matches_unreachable_press(*source))
        .map(|source| CollectorFeed {
            target: press_target(source),
            startup: None,
            regular: SharedFeed::new(sources::RssNewsFeed::new(Arc::clone(&client), source)),
        })
        .collect();
    let kind = |window| {
        SharedFeed::new(sources::KindDisclosureFeed::new(
            sources::KindDisclosureClient::new(Arc::clone(&client)),
            window,
        ))
    };
    feeds.push(CollectorFeed {
        target: application::CollectionTarget::KindDisclosure,
        startup: Some(kind(sources::KindFetchWindow::StartupCatchUp)),
        regular: kind(sources::KindFetchWindow::Regular),
    });
    for (target, search) in [
        (
            application::CollectionTarget::GoogleNews,
            sources::TrackedSearch::GoogleNews,
        ),
        (
            application::CollectionTarget::YahooFinance,
            sources::TrackedSearch::YahooFinance,
        ),
    ] {
        feeds.push(CollectorFeed {
            target,
            startup: None,
            regular: SharedFeed::new(sources::TrackedNewsFeed::new(
                Arc::clone(&client),
                search,
                Arc::new(tracking.clone()),
                hints.clone(),
            )),
        });
    }
    feeds.extend(disclosure_feeds);
    (CollectorFeeds(feeds), Some(client))
}

const fn press_target(source: sources::PressMacroSource) -> application::CollectionTarget {
    match source {
        sources::PressMacroSource::Hankyung => application::CollectionTarget::HankyungRss,
        sources::PressMacroSource::Maekyung
        | sources::PressMacroSource::Yonhap
        | sources::PressMacroSource::Edaily
        | sources::PressMacroSource::SegyeFinance => application::CollectionTarget::PressRss,
        sources::PressMacroSource::BankOfKorea | sources::PressMacroSource::FederalReserve => {
            application::CollectionTarget::CentralBankRss
        }
    }
}

fn spec_watch_inputs(clock: &Arc<platform_macos::SystemClock>) -> Option<SpecWatchInputs> {
    let shared: Arc<dyn application::Clock> = Arc::<platform_macos::SystemClock>::clone(clock);
    let http = broker_toss::TossHttpClient::new(
        &broker_toss::TossEndpoint::production(),
        shared,
        Arc::new(broker_toss::TokioRequestWait),
    )
    .ok()?;
    let baseline = broker_toss::pinned_spec_baseline().ok()?;
    Some(SpecWatchInputs {
        source: Arc::new(broker_toss::TossSpecClient::new(http)),
        baseline,
    })
}

type ProductMcpHost =
    McpServerHost<platform_macos::SystemClock, PsPeerInspector, SqliteRepositories>;
type GuardedClaude = VersionGuardedAi<ProductClaude, ProductMcpHost>;
type GuardedCodex = VersionGuardedAi<ProductCodex, ProductMcpHost>;
type ProductRouter = RoutedAi<
    AiAvailability<GuardedClaude>,
    AiAvailability<GuardedCodex>,
    AiAvailability<ProductAntigravity>,
    SqliteRepositories,
>;
type ProductAi = AiAvailability<McpAttachedAi<ProductRouter, ProductMcpHost>>;
type ProductWarmPool = WarmChatPool<
    ProductWarmBackend,
    ProductMcpHost,
    SqliteRepositories,
    platform_macos::SystemClock,
>;
type ProductWarmChat = AiAvailability<ProductWarmPool>;
type ProductQueue = ai_claude_code::AiRunnerQueue<ProductAi>;
#[derive(Debug)]
struct LiveSourcePorts;

impl src_tauri::product_ports::ExternalSourcePorts for LiveSourcePorts {
    type Macro = ProductMacroSeries<ProductSecrets>;
    type Fund = RememberedFundamentals<ProductFundamentals<ProductSecrets>>;
}

type AppPortTypes = ProductPorts<
    SqliteRepositories,
    ProductSecrets,
    ProductAi,
    ProductQueue,
    ProductAiJobs,
    ProductBroker,
    store_sqlite::SqlitePortfolioStore,
    LiveSourcePorts,
    ProductWarmChat,
>;

const ALLOWED_BUILTIN_PLUGINS: [&str; 4] = [
    "cc-plugin-agents-md",
    "cc-plugin-telemetry",
    "cc-plugin-privacy",
    "cc-plugin-plugin-authoring",
];
const BRIDGE_SOCKET_FLAG: &str = "--socket";
const BRIDGE_FILE_NAME: &str = "mcp-bridge";
const CODEX_BINARY: &str = "codex";
const ANTIGRAVITY_BINARY: &str = "agy";
const DEFAULT_CODEX_MODEL: &str = "gpt-6.1-sol";
const DEFAULT_ANTIGRAVITY_MODEL: &str = "gemini-4-neon";
const CODEX_HOME_OVERRIDE_ENV: &str = "STOCK_COPILOT_CODEX_HOME";
const GEMINI_API_KEY_ENV: &str = "GEMINI_API_KEY";

#[derive(Clone)]
struct ProductClaude {
    provider: Arc<ai_claude_code::ClaudeCodeProvider>,
    bridge: BridgeLocation,
    preferences: Arc<SqliteRepositories>,
    config_dir: ai_claude_code::ConfigDirSlot,
}

impl std::fmt::Debug for ProductClaude {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ProductClaude")
    }
}

fn bridge_config(
    bridge: &Path,
    socket: &Path,
) -> Result<ai_claude_code::McpBridgeConfig, ai_claude_code::CommandBuildError> {
    ai_claude_code::McpBridgeConfig::try_new(
        String::from(ANALYSIS_MCP_SERVER),
        bridge.to_path_buf(),
        vec![
            String::from(BRIDGE_SOCKET_FLAG),
            socket.to_string_lossy().into_owned(),
        ],
    )
}

impl ProductClaude {
    async fn prepare(&self, spec: RunSpec) -> RunSpec {
        use application::AiPreferencesRepository as _;
        match self.preferences.load_ai_preferences().await {
            Ok(Some(stored)) => {
                self.config_dir
                    .set(stored.config_dir().map(|dir| Path::new(dir.as_str())));
                src_tauri::task_models::tuned(&stored, spec)
            }
            Ok(None) => {
                self.config_dir.set(None);
                spec
            }
            Err(_unreadable) => spec,
        }
    }

    fn attachment(
        &self,
        link: McpRunLink,
    ) -> Result<ai_claude_code::RunMcpAttachment, InformationError> {
        let McpRunLink {
            socket_path,
            token,
            binder,
        } = link;
        let location = self.bridge.get().ok_or(InformationError::Unavailable(
            application::ResetTime::NotProvided,
        ))?;
        let bridge = bridge_config(location, &socket_path)
            .map_err(ai_claude_code::CommandBuildError::to_information_error)?;
        Ok(
            ai_claude_code::RunMcpAttachment::new(bridge, token).with_spawned_notice(
                ai_claude_code::SpawnedPidNotice::new(move |pid| binder.bind(pid)),
            ),
        )
    }
}

impl application::CliVersionSource for ProductClaude {
    async fn observed_version(&self) -> Option<application::CliVersion> {
        application::CliVersionSource::observed_version(self.provider.as_ref()).await
    }
}

impl AiProvider for ProductClaude {
    type Stream = ai_claude_code::ClaudeEventStream;

    async fn run(&self, spec: RunSpec) -> Result<Self::Stream, InformationError> {
        let tuned = self.prepare(spec).await;
        self.provider.run(tuned).await
    }

    async fn resume(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: domain::UntrustedText,
    ) -> Result<Self::Stream, InformationError> {
        let tuned = self.prepare(spec).await;
        self.provider.resume(tuned, history, message).await
    }

    async fn usage(&self) -> Result<application::AiUsage, InformationError> {
        self.provider.usage().await
    }

    async fn interrupt(&self, run: &AiRunId) -> Result<(), InformationError> {
        self.provider.interrupt(run).await
    }

    async fn verify_isolation(
        &self,
        kind: application::RunKind,
    ) -> Result<application::IsolationCheck, InformationError> {
        self.provider.verify_isolation(kind).await
    }
}

impl AttachableAi for ProductClaude {
    async fn run_with_mcp(
        &self,
        spec: RunSpec,
        link: McpRunLink,
    ) -> Result<Self::Stream, InformationError> {
        let tuned = self.prepare(spec).await;
        self.provider
            .run_attached(tuned, self.attachment(link)?)
            .await
    }

    async fn resume_with_mcp(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: domain::UntrustedText,
        link: McpRunLink,
    ) -> Result<Self::Stream, InformationError> {
        let tuned = self.prepare(spec).await;
        self.provider
            .resume_attached(tuned, history, message, self.attachment(link)?)
            .await
    }

    async fn verify_with_mcp(
        &self,
        link: McpRunLink,
    ) -> Result<application::IsolationCheck, InformationError> {
        self.provider
            .verify_isolation_attached(self.attachment(link)?)
            .await
    }
}

#[derive(Clone)]
struct ProductCodex {
    provider: Arc<ai_codex::CodexProvider>,
    bridge: BridgeLocation,
    preferences: Arc<SqliteRepositories>,
    enabled_tools: Vec<String>,
}

impl std::fmt::Debug for ProductCodex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ProductCodex")
    }
}

impl ProductCodex {
    async fn prepare(&self, spec: RunSpec) -> RunSpec {
        use application::AiPreferencesRepository as _;
        match self.preferences.load_ai_preferences().await {
            Ok(Some(stored)) => src_tauri::task_models::tuned(&stored, spec),
            Ok(None) | Err(_) => spec,
        }
    }

    fn attachment(
        &self,
        link: McpRunLink,
    ) -> Result<ai_codex::CodexMcpAttachment, InformationError> {
        let McpRunLink {
            socket_path,
            token,
            binder,
        } = link;
        let location = self.bridge.get().ok_or(InformationError::Unavailable(
            application::ResetTime::NotProvided,
        ))?;
        let mcp_server_config = serde_json::json!({
            "command": location.to_string_lossy(),
            "args": [BRIDGE_SOCKET_FLAG, socket_path.to_string_lossy()],
            "env_vars": ["STOCK_MCP_TOKEN"],
            "enabled_tools": self.enabled_tools,
        });
        Ok(
            ai_codex::CodexMcpAttachment::new(mcp_server_config, token).with_spawned_notice(
                ai_codex::CodexSpawnedPidNotice::new(move |pid| binder.bind(pid)),
            ),
        )
    }
}

impl application::CliVersionSource for ProductCodex {
    async fn observed_version(&self) -> Option<application::CliVersion> {
        application::CliVersionSource::observed_version(self.provider.as_ref()).await
    }
}

impl AiProvider for ProductCodex {
    type Stream = ai_codex::CodexEventStream;

    async fn run(&self, spec: RunSpec) -> Result<Self::Stream, InformationError> {
        let tuned = self.prepare(spec).await;
        self.provider.run(tuned).await
    }

    async fn resume(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: domain::UntrustedText,
    ) -> Result<Self::Stream, InformationError> {
        let tuned = self.prepare(spec).await;
        self.provider.resume(tuned, history, message).await
    }

    async fn usage(&self) -> Result<application::AiUsage, InformationError> {
        self.provider.usage().await
    }

    async fn interrupt(&self, run: &AiRunId) -> Result<(), InformationError> {
        self.provider.interrupt(run).await
    }

    async fn verify_isolation(
        &self,
        kind: application::RunKind,
    ) -> Result<application::IsolationCheck, InformationError> {
        self.provider.verify_isolation(kind).await
    }
}

impl AttachableAi for ProductCodex {
    async fn run_with_mcp(
        &self,
        spec: RunSpec,
        link: McpRunLink,
    ) -> Result<Self::Stream, InformationError> {
        let tuned = self.prepare(spec).await;
        self.provider
            .run_attached(&tuned, self.attachment(link)?)
            .await
    }

    async fn resume_with_mcp(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: domain::UntrustedText,
        link: McpRunLink,
    ) -> Result<Self::Stream, InformationError> {
        let tuned = self.prepare(spec).await;
        self.provider
            .resume_attached(&tuned, &history, &message, self.attachment(link)?)
            .await
    }

    async fn verify_with_mcp(
        &self,
        link: McpRunLink,
    ) -> Result<application::IsolationCheck, InformationError> {
        self.provider
            .verify_isolation_attached(self.attachment(link)?)
            .await
    }
}

struct ProductAntigravity {
    provider: Arc<AntigravityProvider>,
    preferences: Arc<SqliteRepositories>,
}

impl std::fmt::Debug for ProductAntigravity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ProductAntigravity")
    }
}

impl ProductAntigravity {
    async fn prepare(&self, spec: RunSpec) -> RunSpec {
        use application::AiPreferencesRepository as _;
        match self.preferences.load_ai_preferences().await {
            Ok(Some(stored)) => src_tauri::task_models::tuned(&stored, spec),
            Ok(None) | Err(_) => spec,
        }
    }
}

impl application::CliVersionSource for ProductAntigravity {
    async fn observed_version(&self) -> Option<application::CliVersion> {
        application::CliVersionSource::observed_version(self.provider.as_ref()).await
    }
}

impl AiProvider for ProductAntigravity {
    type Stream = src_tauri::antigravity::AntigravityEventStream;

    async fn run(&self, spec: RunSpec) -> Result<Self::Stream, InformationError> {
        let tuned = self.prepare(spec).await;
        self.provider.run(tuned).await
    }

    async fn resume(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: domain::UntrustedText,
    ) -> Result<Self::Stream, InformationError> {
        let tuned = self.prepare(spec).await;
        self.provider.resume(tuned, history, message).await
    }

    async fn usage(&self) -> Result<application::AiUsage, InformationError> {
        self.provider.usage().await
    }

    async fn interrupt(&self, run: &AiRunId) -> Result<(), InformationError> {
        self.provider.interrupt(run).await
    }

    async fn verify_isolation(
        &self,
        kind: application::RunKind,
    ) -> Result<application::IsolationCheck, InformationError> {
        self.provider.verify_isolation(kind).await
    }
}

impl AttachableAi for ProductAntigravity {
    async fn run_with_mcp(
        &self,
        spec: RunSpec,
        link: McpRunLink,
    ) -> Result<Self::Stream, InformationError> {
        let tuned = self.prepare(spec).await;
        self.provider.run_with_mcp(tuned, link).await
    }

    async fn resume_with_mcp(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: domain::UntrustedText,
        link: McpRunLink,
    ) -> Result<Self::Stream, InformationError> {
        let tuned = self.prepare(spec).await;
        self.provider
            .resume_with_mcp(tuned, history, message, link)
            .await
    }

    async fn verify_with_mcp(
        &self,
        link: McpRunLink,
    ) -> Result<application::IsolationCheck, InformationError> {
        self.provider.verify_with_mcp(link).await
    }
}

struct ProductAiJobs {
    queue: Arc<ProductQueue>,
    grants: tokio::sync::Mutex<BTreeMap<scheduler::ScheduledJobId, AiRunId>>,
    tracker: ScheduledRunTracker,
}

impl std::fmt::Debug for ProductAiJobs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ProductAiJobs")
    }
}

impl scheduler::AiJobQueue for ProductAiJobs {
    async fn request_background_slot(
        &self,
        job: scheduler::ScheduledJobId,
        _now: domain::Timestamp,
    ) -> Result<scheduler::AiQueueAdmission, scheduler::AiQueueError> {
        use ai_claude_code::ScheduledSlotAdmission as Slot;
        let admission = self
            .queue
            .request_scheduled_slot(job.as_code())
            .await
            .map_err(|_error| scheduler::AiQueueError::Unavailable)?;
        Ok(match admission {
            Slot::Admitted(grant) => {
                let (run, _session, _token) = grant.credentials.into_parts();
                self.tracker.begin_slot(run.clone());
                let _previous = self.grants.lock().await.insert(job, run);
                scheduler::AiQueueAdmission::Admitted
            }
            Slot::PausedForChat | Slot::Busy => scheduler::AiQueueAdmission::PausedForChat,
            Slot::BudgetReached { .. } => {
                scheduler::AiQueueAdmission::BudgetReached { resumes_at: None }
            }
            Slot::RateLimited { resumes_at, .. } => scheduler::AiQueueAdmission::RateLimited {
                resumes_at: Some(resumes_at),
            },
        })
    }

    async fn release_background_slot(
        &self,
        job: scheduler::ScheduledJobId,
        _now: domain::Timestamp,
    ) -> Result<(), scheduler::AiQueueError> {
        let Some(run) = self.grants.lock().await.remove(&job) else {
            return Ok(());
        };
        let outcome = match self.tracker.end_slot(&run) {
            ScheduledSlotDisposition::Running => ai_claude_code::ScheduledReleaseOutcome::Completed,
            ScheduledSlotDisposition::Preempted => {
                ai_claude_code::ScheduledReleaseOutcome::PausedAtStepBoundary
            }
        };
        self.queue
            .release_scheduled_slot(&run, outcome)
            .await
            .map(|_written| ())
            .map_err(|_error| scheduler::AiQueueError::Unavailable)
    }
}

struct AiSetup {
    executable: Option<PathBuf>,
    host_env: ai_claude_code::HostEnvironment,
    work_root: PathBuf,
    mcp_base: PathBuf,
    bridge: BridgeLocation,
    sandbox: Option<ai_claude_code::SandboxLayer>,
    cli_projects_dir: Option<PathBuf>,
    turns: ChatTurnBook,
    market: BrokerMarketTools,
    portfolio: CatalogPortfolio,
    estimate_runs: EstimateRunBook,
    app_commands: Arc<AppCommandSlot<tauri::Wry>>,
}

impl AiSetup {
    fn with_market(self, market: BrokerMarketTools) -> Self {
        Self { market, ..self }
    }

    fn with_estimate_runs(self, estimate_runs: EstimateRunBook) -> Self {
        Self {
            estimate_runs,
            ..self
        }
    }

    fn with_portfolio(self, portfolio: CatalogPortfolio) -> Self {
        Self { portfolio, ..self }
    }
}

impl std::fmt::Debug for AiSetup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiSetup")
            .field("has_executable", &self.executable.is_some())
            .field("has_sandbox", &self.sandbox.is_some())
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Default)]
struct QueueObserverSlot(Arc<std::sync::OnceLock<std::sync::Weak<ProductQueue>>>);

impl QueueObserverSlot {
    fn new() -> Self {
        Self::default()
    }

    fn bind(&self, queue: &Arc<ProductQueue>) {
        let _bound = self.0.set(Arc::downgrade(queue));
    }

    fn upgrade(&self) -> Option<Arc<ProductQueue>> {
        self.0.get()?.upgrade()
    }
}

struct ProductAiRunObserver {
    board: SelfCheckBoard,
    repositories: Arc<SqliteRepositories>,
    events: Arc<application::EventBus>,
    queue: QueueObserverSlot,
}

async fn record_ai_job_finished(
    repositories: Arc<SqliteRepositories>,
    events: Arc<application::EventBus>,
    record: application::AiJobFinishRecord,
) {
    if let Err(error) =
        application::RecordAiJobFinished::new(repositories.as_ref(), events.as_ref())
            .execute(record)
            .await
    {
        src_tauri::diagnostics_log::record(&application::DiagnosticEvent::Job(
            application::JobDiagnosis {
                job: application::DiagnosticText::new("ai-job-record"),
                note: application::JobRunNote::Failed(application::DiagnosticText::new(&format!(
                    "{error:?}"
                ))),
            },
        ));
    }
}

impl src_tauri::ai_runtime::AiRunObserver for ProductAiRunObserver {
    fn on_isolation(
        &self,
        provider: application::AiProviderKind,
        check: application::IsolationCheck,
    ) {
        self.board.observe_isolation(provider, check);
    }

    fn on_finished(&self, record: application::AiJobFinishRecord) {
        let repositories = Arc::clone(&self.repositories);
        let events = Arc::clone(&self.events);
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let _task = handle.spawn(record_ai_job_finished(repositories, events, record));
        }
    }

    fn on_ai_event<'a>(&'a self, event: &'a application::AiEvent) -> ObserverFuture<'a> {
        Box::pin(async move {
            if let Some(queue) = self.queue.upgrade() {
                let _transition = queue.observe_ai_event(event).await;
            }
        })
    }

    fn on_usage(&self, usage: application::AiUsage) -> ObserverFuture<'_> {
        Box::pin(async move {
            if let Some(queue) = self.queue.upgrade() {
                let _transition = queue.observe_usage(usage).await;
            }
        })
    }

    fn on_rate_limited(&self, resets_at: application::ResetTime) -> ObserverFuture<'_> {
        Box::pin(async move {
            if let Some(queue) = self.queue.upgrade() {
                let _transition = queue.observe_rate_limited(resets_at).await;
            }
        })
    }
}

enum ProductWarmHandle {
    Claude(ai_claude_code::ClaudeWarmSession),
    Codex(ai_codex::CodexWarmSession),
}

impl WarmHandle for ProductWarmHandle {
    fn provider(&self) -> application::AiProviderKind {
        match self {
            Self::Claude(_) => application::AiProviderKind::Claude,
            Self::Codex(_) => application::AiProviderKind::Codex,
        }
    }

    fn max_age(&self) -> domain::TimeSpan {
        let seconds = match self {
            Self::Claude(_) => ai_claude_code::CLAUDE_WARM_MAX_AGE_SECONDS,
            Self::Codex(_) => ai_codex::CODEX_WARM_MAX_AGE_SECONDS,
        };
        match domain::TimeSpan::try_new(
            domain::SpanSeconds::new(seconds),
            domain::Nanosecond::new(0_u32),
        ) {
            Ok(span) => span,
            Err(_) => domain::TimeSpan::DAY,
        }
    }

    fn liveness(&self) -> WarmBoxFuture<'_, WarmLiveness> {
        Box::pin(async move {
            match self {
                Self::Claude(session) => match session.liveness() {
                    ai_claude_code::ClaudeWarmLiveness::Alive => WarmLiveness::Alive,
                    ai_claude_code::ClaudeWarmLiveness::Exited => WarmLiveness::Exited,
                },
                Self::Codex(session) => match session.liveness() {
                    ai_codex::CodexWarmLiveness::Alive => WarmLiveness::Alive,
                    ai_codex::CodexWarmLiveness::Exited => WarmLiveness::Exited,
                },
            }
        })
    }

    fn shutdown(self) -> WarmBoxFuture<'static, ()> {
        Box::pin(async move {
            match self {
                Self::Claude(session) => session.shutdown().await,
                Self::Codex(session) => shutdown_codex_warm(session).await,
            }
        })
    }
}

async fn shutdown_codex_warm(session: ai_codex::CodexWarmSession) {
    let _done = tauri::async_runtime::spawn_blocking(move || {
        session.shutdown();
    })
    .await;
}

#[derive(Debug)]
enum ProductWarmStream {
    Claude(VersionGuardedStream<ai_claude_code::ClaudeEventStream, ProductClaude, ProductMcpHost>),
    Codex(VersionGuardedStream<ai_codex::CodexEventStream, ProductCodex, ProductMcpHost>),
}

impl application::AiEventStream for ProductWarmStream {
    fn stream_failure(&self) -> Option<application::StreamFailure> {
        match self {
            Self::Claude(stream) => stream.stream_failure(),
            Self::Codex(stream) => stream.stream_failure(),
        }
    }

    fn search_observations(&self) -> &[application::SearchObservation] {
        match self {
            Self::Claude(stream) => stream.search_observations(),
            Self::Codex(stream) => stream.search_observations(),
        }
    }

    async fn next(&mut self) -> Result<Option<application::AiEvent>, InformationError> {
        match self {
            Self::Claude(stream) => stream.next().await,
            Self::Codex(stream) => stream.next().await,
        }
    }
}

struct ProductWarmBackend {
    claude: Option<GuardedClaude>,
    codex: Option<GuardedCodex>,
}

impl std::fmt::Debug for ProductWarmBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProductWarmBackend")
            .field("has_claude", &self.claude.is_some())
            .field("has_codex", &self.codex.is_some())
            .finish()
    }
}

impl ProductWarmBackend {
    const fn unavailable() -> InformationError {
        InformationError::Unavailable(application::ResetTime::NotProvided)
    }

    async fn prewarm_claude(
        &self,
        spec: RunSpec,
        settings: ResolvedChatSettings,
        link: McpRunLink,
        cancel: WarmPrewarmCancel,
    ) -> Result<WarmPrewarmProbe<ProductWarmHandle>, InformationError> {
        let guarded = self.claude.as_ref().ok_or_else(Self::unavailable)?;
        let claude = guarded.inner();
        claude.config_dir.set(settings.config_dir.as_deref());
        guarded.ensure_allowed_for_run().await?;
        let attachment = claude.attachment(link)?;
        let claude_cancel = ai_claude_code::ClaudePreflightCancel::new();
        let trigger = claude_cancel.clone();
        cancel.on_cancel(move || trigger.cancel());
        let outcome = claude
            .provider
            .prewarm_chat_attached_with_cancel(&spec, attachment, claude_cancel)
            .await?;
        match outcome {
            ai_claude_code::ClaudeWarmOutcome::Ready(session) => {
                if let Some(gate_outcome) = guarded.observe_after_run().await
                    && gate_outcome.ai_enabled() == application::AiGate::Disabled
                {
                    session.shutdown().await;
                    return Err(Self::unavailable());
                }
                Ok(WarmPrewarmProbe::Ready(ProductWarmHandle::Claude(session)))
            }
            ai_claude_code::ClaudeWarmOutcome::Rejected(check) => {
                Ok(WarmPrewarmProbe::Rejected(check))
            }
        }
    }

    async fn prewarm_codex(
        &self,
        spec: RunSpec,
        link: McpRunLink,
        cancel: WarmPrewarmCancel,
    ) -> Result<WarmPrewarmProbe<ProductWarmHandle>, InformationError> {
        let guarded = self.codex.as_ref().ok_or_else(Self::unavailable)?;
        guarded.ensure_allowed_for_run().await?;
        let codex = guarded.inner();
        let attachment = codex.attachment(link)?;
        let codex_cancel = ai_codex::CodexPreflightCancel::new();
        let trigger = codex_cancel.clone();
        cancel.on_cancel(move || trigger.cancel());
        let provider = Arc::clone(&codex.provider);
        let outcome = tauri::async_runtime::spawn_blocking(move || {
            provider.prewarm_chat_attached_with_cancel(&spec, attachment, &codex_cancel)
        })
        .await
        .map_err(|_join| Self::unavailable())??;
        match outcome {
            ai_codex::CodexWarmOutcome::Ready(session) => {
                if let Some(gate_outcome) = guarded.observe_after_run().await
                    && gate_outcome.ai_enabled() == application::AiGate::Disabled
                {
                    shutdown_codex_warm(session).await;
                    return Err(Self::unavailable());
                }
                Ok(WarmPrewarmProbe::Ready(ProductWarmHandle::Codex(session)))
            }
            ai_codex::CodexWarmOutcome::Rejected(check) => Ok(WarmPrewarmProbe::Rejected(check)),
        }
    }

    async fn send_claude_warm(
        &self,
        session: ai_claude_code::ClaudeWarmSession,
        spec: RunSpec,
        history: ChatHistory,
        message: domain::UntrustedText,
    ) -> Result<ProductWarmStream, InformationError> {
        let Some(guarded) = self.claude.as_ref() else {
            session.shutdown().await;
            return Err(Self::unavailable());
        };
        if let Err(error) = guarded.ensure_allowed_for_run().await {
            session.shutdown().await;
            return Err(error);
        }
        guarded
            .inner()
            .provider
            .send_on_warm(session, &spec, &history, &message)
            .await
            .map(|stream| ProductWarmStream::Claude(guarded.wrap_stream(stream)))
    }

    async fn send_codex_warm(
        &self,
        session: ai_codex::CodexWarmSession,
        spec: RunSpec,
        history: ChatHistory,
        message: domain::UntrustedText,
    ) -> Result<ProductWarmStream, InformationError> {
        let Some(guarded) = self.codex.as_ref() else {
            shutdown_codex_warm(session).await;
            return Err(Self::unavailable());
        };
        if let Err(error) = guarded.ensure_allowed_for_run().await {
            shutdown_codex_warm(session).await;
            return Err(error);
        }
        let provider = Arc::clone(&guarded.inner().provider);
        let stream = tauri::async_runtime::spawn_blocking(move || {
            provider.send_on_warm(session, &spec, &history, &message)
        })
        .await
        .map_err(|_join| Self::unavailable())??;
        Ok(ProductWarmStream::Codex(guarded.wrap_stream(stream)))
    }
}

impl WarmProviderBackend for ProductWarmBackend {
    type Handle = ProductWarmHandle;
    type Stream = ProductWarmStream;

    fn prewarm_with_mcp(
        &self,
        spec: RunSpec,
        settings: ResolvedChatSettings,
        link: McpRunLink,
        cancel: WarmPrewarmCancel,
    ) -> WarmBoxFuture<'_, Result<WarmPrewarmProbe<Self::Handle>, InformationError>> {
        Box::pin(async move {
            match settings.provider {
                application::AiProviderKind::Claude => {
                    self.prewarm_claude(spec, settings, link, cancel).await
                }
                application::AiProviderKind::Codex => self.prewarm_codex(spec, link, cancel).await,
                application::AiProviderKind::Antigravity => Err(Self::unavailable()),
            }
        })
    }

    fn send_on_warm(
        &self,
        handle: Self::Handle,
        spec: RunSpec,
        history: ChatHistory,
        message: domain::UntrustedText,
    ) -> WarmBoxFuture<'_, Result<Self::Stream, InformationError>> {
        Box::pin(async move {
            match handle {
                ProductWarmHandle::Claude(session) => {
                    self.send_claude_warm(session, spec, history, message).await
                }
                ProductWarmHandle::Codex(session) => {
                    self.send_codex_warm(session, spec, history, message).await
                }
            }
        })
    }

    fn gate_standing(&self, provider: application::AiProviderKind) -> ProviderGateStanding {
        match provider {
            application::AiProviderKind::Claude => self.claude.as_ref().map_or(
                ProviderGateStanding::Blocked,
                VersionGuardedAi::gate_standing,
            ),
            application::AiProviderKind::Codex => self.codex.as_ref().map_or(
                ProviderGateStanding::Blocked,
                VersionGuardedAi::gate_standing,
            ),
            application::AiProviderKind::Antigravity => ProviderGateStanding::Blocked,
        }
    }
}

struct ProductAiParts {
    ai: Arc<ProductAi>,
    warm_chat: Arc<ProductWarmChat>,
    warm_chat_lifecycle: Option<Arc<dyn WarmChatLifecycle>>,
    queue: Arc<ProductQueue>,
    jobs: Arc<ProductAiJobs>,
    claude_installed: ClaudeInstall,
    web_model: WebModelParts,
    self_check_board: SelfCheckBoard,
}

#[derive(Clone)]
struct WebModelParts {
    board: WebModelBoard,
    stop: Arc<dyn Fn() + Send + Sync>,
}

impl Default for WebModelParts {
    fn default() -> Self {
        Self {
            board: WebModelBoard::default(),
            stop: Arc::new(|| {}),
        }
    }
}

fn stop_web_model(handle: &tauri::AppHandle<tauri::Wry>) {
    if let Some(web_model) = tauri::Manager::try_state::<WebModelParts>(handle) {
        (web_model.stop)();
    }
}

fn assemble_ai(
    setup: AiSetup,
    clock: &Arc<platform_macos::SystemClock>,
    events: &Arc<application::EventBus>,
    repositories: &Arc<SqliteRepositories>,
) -> Result<ProductAiParts, ai_claude_code::QuotaConfigError> {
    assemble_ai_with_versions(setup, clock, events, repositories, None)
}

fn assemble_ai_with_versions(
    setup: AiSetup,
    clock: &Arc<platform_macos::SystemClock>,
    events: &Arc<application::EventBus>,
    repositories: &Arc<SqliteRepositories>,
    verified_versions: Option<&FileVerifiedCliVersions>,
) -> Result<ProductAiParts, ai_claude_code::QuotaConfigError> {
    let claude_installed = if setup.executable.is_some() {
        ClaudeInstall::Installed
    } else {
        ClaudeInstall::Missing
    };
    let shared_clock: Arc<dyn application::Clock> =
        Arc::<platform_macos::SystemClock>::clone(clock);
    let self_check_board = SelfCheckBoard::new(Arc::clone(&shared_clock), Arc::clone(events));
    let queue_slot = QueueObserverSlot::new();
    let scheduled_tracker = ScheduledRunTracker::new();
    let wiring = AiRuntimeWiring {
        board: &self_check_board,
        queue_slot: queue_slot.clone(),
        scheduled_tracker: scheduled_tracker.clone(),
        verified_versions,
    };
    let routed = routed_ai(setup, clock, events, repositories, wiring);
    let (ai, warm_chat, warm_chat_lifecycle, web_model) = match routed {
        Some((attached, warm_pool, parts)) => {
            let lifecycle: Arc<dyn WarmChatLifecycle> = Arc::new(warm_pool.clone());
            (
                Arc::new(AiAvailability::Ready(attached)),
                Arc::new(AiAvailability::Ready(warm_pool)),
                Some(lifecycle),
                parts,
            )
        }
        None => (
            Arc::new(AiAvailability::Missing),
            Arc::new(AiAvailability::Missing),
            None,
            WebModelParts::default(),
        ),
    };
    let queue = Arc::new(ai_claude_code::AiRunnerQueue::with_default_policy(
        Arc::clone(&ai),
        shared_clock,
        Arc::clone(events),
    )?);
    queue_slot.bind(&queue);
    let jobs = Arc::new(ProductAiJobs {
        queue: Arc::clone(&queue),
        grants: tokio::sync::Mutex::new(BTreeMap::new()),
        tracker: scheduled_tracker,
    });
    Ok(ProductAiParts {
        ai,
        warm_chat,
        warm_chat_lifecycle,
        queue,
        jobs,
        claude_installed,
        web_model,
        self_check_board,
    })
}

#[derive(Debug)]
struct StoredRoutes(Arc<SqliteRepositories>);

impl src_tauri::ipc::news_settings::RouteLookup for StoredRoutes {
    fn source_status(
        &self,
        source: domain::DataSource,
    ) -> std::pin::Pin<Box<dyn Future<Output = Option<application::SourceStatus>> + Send + '_>>
    {
        Box::pin(async move {
            application::SourceStatusRepository::find(self.0.as_ref(), source)
                .await
                .ok()
                .flatten()
        })
    }
}

struct SourceKeyProbe {
    client: Option<sources::SourceHttpClient>,
    clock: Arc<dyn application::Clock>,
}

impl SourceKeyProbe {
    fn new(clock: &Arc<platform_macos::SystemClock>) -> Self {
        let shared: Arc<dyn application::Clock> = Arc::<platform_macos::SystemClock>::clone(clock);
        let client = sources::SourceHttpClient::new(
            sources::SourceEndpoint::live(),
            Arc::clone(&shared),
            Arc::new(sources::TokioSourceWait),
            None,
        )
        .ok()
        .map(|http| http.with_diagnostics(Arc::new(LoggedSourceCalls)));
        Self {
            client,
            clock: shared,
        }
    }
}

impl src_tauri::ipc::news_settings::KeyProbe for SourceKeyProbe {
    fn check(
        &self,
        key: application::SecretKey,
        value: application::SecretValue,
    ) -> std::pin::Pin<Box<dyn Future<Output = application::KeyCheckOutcome> + Send + '_>> {
        Box::pin(async move {
            let Some(client) = self.client.as_ref() else {
                return application::KeyCheckOutcome::ServiceTrouble;
            };
            match key {
                application::SecretKey::DartApiKey => sources::check_dart_key(client, value).await,
                application::SecretKey::FredApiKey => sources::check_fred_key(client, value).await,
                application::SecretKey::TossClientId
                | application::SecretKey::TossClientSecret
                | application::SecretKey::TossAccessToken
                | application::SecretKey::DatabaseEncryptionKey
                | application::SecretKey::AuditHmacKey => {
                    application::KeyCheckOutcome::ServiceTrouble
                }
            }
        })
    }

    fn check_ecos(
        &self,
        value: application::SecretValue,
    ) -> std::pin::Pin<Box<dyn Future<Output = application::KeyCheckOutcome> + Send + '_>> {
        Box::pin(async move {
            sources::check_ecos_key(
                sources::SourceEndpoint::live(),
                Arc::clone(&self.clock),
                Arc::new(sources::TokioSourceWait),
                Some(Arc::new(LoggedSourceCalls)),
                value,
            )
            .await
        })
    }

    fn now(&self) -> domain::Timestamp {
        self.clock.now()
    }
}

fn named_matcher(names: &[src_tauri::news_tracking::MatchName]) -> sources::StockMatcher {
    use src_tauri::news_tracking::{MatchNameClarity, MatchNameRole};
    let entries = names
        .iter()
        .filter_map(|name| {
            sources::MatchDictionaryEntry::new(
                name.instrument.clone(),
                &name.name,
                match name.role {
                    MatchNameRole::Official => sources::MatchNameKind::Official,
                    MatchNameRole::Alias => sources::MatchNameKind::Alias,
                },
                match name.clarity {
                    MatchNameClarity::Distinct => sources::MatchNameAmbiguity::Distinct,
                    MatchNameClarity::NeedsContext => sources::MatchNameAmbiguity::CommonNoun,
                },
            )
        })
        .collect();
    sources::StockMatcher::new(entries)
}

#[derive(Debug, Clone, Copy)]
struct AliasTitleLinker;

impl TitleLinker for AliasTitleLinker {
    fn instruments_in(
        &self,
        title: &domain::UntrustedText,
        aliases: &[application::StockAlias],
    ) -> Vec<domain::InstrumentId> {
        let entries = aliases
            .iter()
            .filter_map(|alias| {
                sources::MatchDictionaryEntry::new(
                    alias.instrument.clone(),
                    alias.alias.as_str(),
                    sources::MatchNameKind::Alias,
                    sources::MatchNameAmbiguity::Distinct,
                )
            })
            .collect();
        sources::StockMatcher::new(entries)
            .match_title(title)
            .matched()
            .to_vec()
    }

    fn probe_named(
        &self,
        title: &domain::UntrustedText,
        names: &[src_tauri::news_tracking::MatchName],
    ) -> src_tauri::collected_links::NameProbe {
        let found = named_matcher(names).match_title(title);
        if !found.ambiguous().is_empty() {
            src_tauri::collected_links::NameProbe::NeedsContext
        } else if !found.group_mentions().is_empty() {
            src_tauri::collected_links::NameProbe::GroupOnly
        } else {
            src_tauri::collected_links::NameProbe::Quiet
        }
    }

    fn instruments_named(
        &self,
        title: &domain::UntrustedText,
        names: &[src_tauri::news_tracking::MatchName],
    ) -> Vec<domain::InstrumentId> {
        named_matcher(names).match_title(title).matched().to_vec()
    }
}

fn build_sources_http_client<C: application::Clock + 'static>(
    clock: &Arc<C>,
) -> Option<Arc<sources::SourceHttpClient>> {
    build_sources_http_client_at(
        sources::SourceEndpoint::live(),
        clock,
        Arc::new(sources::TokioSourceWait),
        None,
    )
}

fn build_sources_http_client_at<C: application::Clock + 'static>(
    endpoint: sources::SourceEndpoint,
    clock: &Arc<C>,
    wait: Arc<dyn sources::SourceWait>,
    diagnostics: Option<Arc<dyn application::DiagnosticsSink>>,
) -> Option<Arc<sources::SourceHttpClient>> {
    let shared: Arc<dyn application::Clock> = Arc::<C>::clone(clock);
    let client = sources::SourceHttpClient::new(endpoint, shared, wait, None).ok()?;
    let configured = match diagnostics {
        Some(sink) => client.with_diagnostics(sink),
        None => client,
    };
    Some(Arc::new(configured))
}

const fn unavailable_source() -> InformationError {
    InformationError::Unavailable(application::ResetTime::NotProvided)
}

trait SourceSwitchLookup: Send + Sync {
    fn is_enabled(
        &self,
        source: domain::DataSource,
    ) -> BoxFuture<'_, Result<bool, InformationError>>;

    fn sec_contact(&self) -> BoxFuture<'_, Result<Option<String>, InformationError>> {
        Box::pin(async { Ok(None) })
    }
}

struct RepositorySourceSwitches<R>(Arc<R>);

impl<R: application::NewsDataSettingsRepository + 'static> SourceSwitchLookup
    for RepositorySourceSwitches<R>
{
    fn is_enabled(
        &self,
        source: domain::DataSource,
    ) -> BoxFuture<'_, Result<bool, InformationError>> {
        Box::pin(async move {
            match self.0.load().await {
                Ok(Some(settings)) => {
                    Ok(settings.source_switch(source) == application::SourceSwitch::On)
                }
                Ok(None) => Ok(
                    application::NewsDataSettings::initial().source_switch(source)
                        == application::SourceSwitch::On,
                ),
                Err(_error) => Err(unavailable_source()),
            }
        })
    }

    fn sec_contact(&self) -> BoxFuture<'_, Result<Option<String>, InformationError>> {
        Box::pin(async move {
            match self.0.load().await {
                Ok(Some(settings)) => Ok(settings
                    .sec_contact()
                    .map(|contact| contact.as_str().to_owned())
                    .filter(|raw| !raw.trim().is_empty())),
                Ok(None) => Ok(None),
                Err(_error) => Err(unavailable_source()),
            }
        })
    }
}

struct DartFundamentalsGate<S> {
    switches: Arc<dyn SourceSwitchLookup>,
    secrets: Arc<S>,
}

impl<S: application::SecretStore + 'static> FundamentalsGate for DartFundamentalsGate<S> {
    fn check_allowed(&self) -> BoxFuture<'_, Result<FundamentalsAccess, InformationError>> {
        Box::pin(async move {
            if !self
                .switches
                .is_enabled(domain::DataSource::DartFundamentals)
                .await?
            {
                return Ok(FundamentalsAccess::Disabled);
            }
            let key = self
                .secrets
                .load(application::SecretKey::DartApiKey)
                .await
                .map_err(|_error| unavailable_source())?;
            Ok(match key {
                Some(_) => FundamentalsAccess::Allowed,
                None => FundamentalsAccess::Disabled,
            })
        })
    }
}

struct MultiMarketFundamentalsGate<S> {
    dart: DartFundamentalsGate<S>,
}

impl<S: application::SecretStore + 'static> MultiMarketFundamentalsGate<S> {
    async fn dart_allowed(&self) -> Result<FundamentalsAccess, InformationError> {
        self.dart.check_allowed().await
    }

    async fn sec_allowed(&self) -> Result<FundamentalsAccess, InformationError> {
        if !self
            .dart
            .switches
            .is_enabled(domain::DataSource::SecEdgar)
            .await?
        {
            return Ok(FundamentalsAccess::Disabled);
        }
        let contact = self.dart.switches.sec_contact().await?;
        Ok(
            match contact.as_deref().and_then(sources::sec_contact_header) {
                Some(_) => FundamentalsAccess::Allowed,
                None => FundamentalsAccess::Disabled,
            },
        )
    }
}

impl<S: application::SecretStore + 'static> FundamentalsGate for MultiMarketFundamentalsGate<S> {
    fn check_allowed(&self) -> BoxFuture<'_, Result<FundamentalsAccess, InformationError>> {
        Box::pin(async move {
            if self.dart_allowed().await? == FundamentalsAccess::Allowed
                || self.sec_allowed().await? == FundamentalsAccess::Allowed
            {
                Ok(FundamentalsAccess::Allowed)
            } else {
                Ok(FundamentalsAccess::Disabled)
            }
        })
    }

    fn check_symbol_allowed<'a>(
        &'a self,
        symbol: &'a domain::Symbol,
    ) -> BoxFuture<'a, Result<FundamentalsAccess, InformationError>> {
        Box::pin(async move {
            match infer_symbol_market(symbol.as_str()) {
                domain::KnownMarket::Kr => self.dart_allowed().await,
                domain::KnownMarket::Us => self.sec_allowed().await,
            }
        })
    }

    fn clear_scope_on_disable(&self) -> GateClearScope {
        GateClearScope::SameMarket
    }
}

trait SourceStatusTrack: Send + Sync {
    fn record_attempt(
        &self,
        source: domain::DataSource,
        outcome: application::SourceAttemptOutcome,
    ) -> BoxFuture<'_, ()>;
}

struct RepositorySourceStatus<R, C> {
    repository: Arc<R>,
    clock: Arc<C>,
    events: Arc<application::EventBus>,
}

impl<R: application::SourceStatusRepository + 'static, C: application::Clock + 'static>
    SourceStatusTrack for RepositorySourceStatus<R, C>
{
    fn record_attempt(
        &self,
        source: domain::DataSource,
        outcome: application::SourceAttemptOutcome,
    ) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            if let Err(error) = application::RecordSourceStatus::new(
                self.repository.as_ref(),
                self.clock.as_ref(),
                &self.events,
            )
            .record(source, outcome)
            .await
            {
                let detail = format!(
                    "status-record-failed:{:?}:{:?}",
                    error.port(),
                    error.failure()
                );
                src_tauri::diagnostics_log::record(&application::DiagnosticEvent::SourceRejected {
                    source,
                    detail: application::DiagnosticText::new(&detail),
                });
            }
        })
    }
}

trait EcosSecretLookup: Send + Sync {
    fn load_ecos_key(
        &self,
    ) -> BoxFuture<'_, Result<Option<application::SecretValue>, application::SystemPortError>>;
}

struct StoredEcosSecret<S>(Arc<S>);

impl<S: application::OptionalSecretStore + 'static> EcosSecretLookup for StoredEcosSecret<S> {
    fn load_ecos_key(
        &self,
    ) -> BoxFuture<'_, Result<Option<application::SecretValue>, application::SystemPortError>> {
        Box::pin(async move {
            self.0
                .load_optional(application::OptionalMacroSecret::BokEcosApiKey)
                .await
        })
    }
}

fn attempt_from_availability<T>(
    result: &Result<application::DataAvailability<T>, InformationError>,
) -> application::SourceAttemptOutcome {
    match result {
        Ok(application::DataAvailability::Available(_)) => {
            application::SourceAttemptOutcome::Succeeded
        }
        Ok(application::DataAvailability::NoData) => application::SourceAttemptOutcome::NoData,
        Ok(application::DataAvailability::NotConfigured) => {
            application::SourceAttemptOutcome::NotConfigured
        }
        Err(error) => application::SourceAttemptOutcome::Failed(*error),
    }
}

enum MacroRoute {
    Treasury,
    Fred,
    Ecos,
    Unknown,
}

fn macro_route(series: &application::MacroSeriesId) -> MacroRoute {
    if sources::TreasuryTenor::ALL
        .iter()
        .any(|tenor| tenor.series_id() == series.as_str())
    {
        MacroRoute::Treasury
    } else if sources::FredSeries::ALL
        .iter()
        .any(|fred| fred.series_id() == series.as_str())
    {
        MacroRoute::Fred
    } else if sources::EcosSeries::from_series(series).is_some() {
        MacroRoute::Ecos
    } else {
        MacroRoute::Unknown
    }
}

fn build_ecos_client_at<C: application::Clock + 'static>(
    endpoint: sources::SourceEndpoint,
    clock: &Arc<C>,
    wait: Arc<dyn sources::SourceWait>,
    diagnostics: Option<Arc<dyn application::DiagnosticsSink>>,
) -> Option<sources::EcosMacroClient> {
    let shared: Arc<dyn application::Clock> = Arc::<C>::clone(clock);
    let client = sources::EcosMacroClient::new(endpoint, shared, wait, None).ok()?;
    Some(match diagnostics {
        Some(sink) => client.with_diagnostics(sink),
        None => client,
    })
}

struct ProductMacroSeries<S> {
    client: Option<Arc<sources::SourceHttpClient>>,
    ecos_client: Option<sources::EcosMacroClient>,
    secrets: Arc<S>,
    ecos_secrets: Option<Arc<dyn EcosSecretLookup>>,
    switches: Option<Arc<dyn SourceSwitchLookup>>,
    status: Option<Arc<dyn SourceStatusTrack>>,
}

impl<S> std::fmt::Debug for ProductMacroSeries<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProductMacroSeries")
            .field("http_ready", &self.client.is_some())
            .field("ecos_ready", &self.ecos_client.is_some())
            .finish_non_exhaustive()
    }
}

impl<S: application::SecretStore + 'static> ProductMacroSeries<S> {
    fn new<C: application::Clock + 'static>(clock: &Arc<C>, secrets: Arc<S>) -> Self {
        let wait: Arc<dyn sources::SourceWait> = Arc::new(sources::TokioSourceWait);
        Self {
            client: build_sources_http_client(clock),
            ecos_client: build_ecos_client_at(sources::SourceEndpoint::live(), clock, wait, None),
            secrets,
            ecos_secrets: None,
            switches: None,
            status: None,
        }
    }

    fn with_endpoint<C: application::Clock + 'static>(
        mut self,
        endpoint: sources::SourceEndpoint,
        clock: &Arc<C>,
        wait: Arc<dyn sources::SourceWait>,
        diagnostics: Option<Arc<dyn application::DiagnosticsSink>>,
    ) -> Self {
        self.client =
            build_sources_http_client_at(endpoint, clock, Arc::clone(&wait), diagnostics.clone());
        self.ecos_client = build_ecos_client_at(endpoint, clock, wait, diagnostics);
        self
    }

    fn with_ecos_secrets<E: application::OptionalSecretStore + 'static>(
        mut self,
        secrets: Arc<E>,
    ) -> Self {
        self.ecos_secrets = Some(Arc::new(StoredEcosSecret(secrets)));
        self
    }

    fn with_switches<R: application::NewsDataSettingsRepository + 'static>(
        mut self,
        repository: Arc<R>,
    ) -> Self {
        self.switches = Some(Arc::new(RepositorySourceSwitches(repository)));
        self
    }

    fn with_status<
        R: application::SourceStatusRepository + 'static,
        C: application::Clock + 'static,
    >(
        mut self,
        repository: Arc<R>,
        clock: Arc<C>,
        events: Arc<application::EventBus>,
    ) -> Self {
        self.status = Some(Arc::new(RepositorySourceStatus {
            repository,
            clock,
            events,
        }));
        self
    }

    async fn source_enabled(&self, source: domain::DataSource) -> Result<bool, InformationError> {
        match self.switches.as_ref() {
            Some(lookup) => lookup.is_enabled(source).await,
            None => Ok(true),
        }
    }

    async fn note_attempt(
        &self,
        source: domain::DataSource,
        outcome: application::SourceAttemptOutcome,
    ) {
        if let Some(tracker) = self.status.as_ref() {
            tracker.record_attempt(source, outcome).await;
        }
    }

    async fn fetch_treasury(
        &self,
        series: &application::MacroSeriesId,
        from: domain::CalendarDate,
        through: domain::CalendarDate,
    ) -> Result<application::DataAvailability<Vec<application::MacroObservation>>, InformationError>
    {
        if !self.source_enabled(domain::DataSource::UsTreasury).await? {
            return Ok(application::DataAvailability::NotConfigured);
        }
        let client = self.client.as_ref().ok_or_else(unavailable_source)?;
        let us_macro = sources::UsMacroClient::new(Arc::clone(client), None);
        let result = application::MacroSeries::daily_values(&us_macro, series, from, through).await;
        self.note_attempt(
            domain::DataSource::UsTreasury,
            attempt_from_availability(&result),
        )
        .await;
        result
    }

    async fn fetch_fred(
        &self,
        series: &application::MacroSeriesId,
        from: domain::CalendarDate,
        through: domain::CalendarDate,
    ) -> Result<application::DataAvailability<Vec<application::MacroObservation>>, InformationError>
    {
        if !self.source_enabled(domain::DataSource::Fred).await? {
            return Ok(application::DataAvailability::NotConfigured);
        }
        let client = self.client.as_ref().ok_or_else(unavailable_source)?;
        let Some(fred_key) = self
            .secrets
            .load(application::SecretKey::FredApiKey)
            .await
            .map_err(|_error| unavailable_source())?
            .map(Arc::new)
        else {
            return Ok(application::DataAvailability::NotConfigured);
        };
        let us_macro = sources::UsMacroClient::new(Arc::clone(client), Some(fred_key));
        let result = application::MacroSeries::daily_values(&us_macro, series, from, through).await;
        self.note_attempt(domain::DataSource::Fred, attempt_from_availability(&result))
            .await;
        result
    }

    async fn fetch_ecos(
        &self,
        series: &application::MacroSeriesId,
        from: domain::CalendarDate,
        through: domain::CalendarDate,
    ) -> Result<application::DataAvailability<Vec<application::MacroObservation>>, InformationError>
    {
        if !self.source_enabled(domain::DataSource::BankOfKorea).await? {
            return Ok(application::DataAvailability::NotConfigured);
        }
        let Some(lookup) = self.ecos_secrets.as_ref() else {
            return Ok(application::DataAvailability::NotConfigured);
        };
        let Some(ecos_key) = lookup
            .load_ecos_key()
            .await
            .map_err(|_error| unavailable_source())?
            .map(Arc::new)
        else {
            return Ok(application::DataAvailability::NotConfigured);
        };
        let ecos_base = self.ecos_client.as_ref().ok_or_else(unavailable_source)?;
        let ecos_client = ecos_base.with_api_key(Some(ecos_key));
        let result =
            application::MacroSeries::daily_values(&ecos_client, series, from, through).await;
        self.note_attempt(
            domain::DataSource::BankOfKorea,
            attempt_from_availability(&result),
        )
        .await;
        result
    }
}

fn product_macro_series(
    clock: &Arc<platform_macos::SystemClock>,
    secrets: &Arc<ProductSecrets>,
    repositories: &Arc<SqliteRepositories>,
    events: &Arc<application::EventBus>,
) -> ProductMacroSeries<ProductSecrets> {
    ProductMacroSeries::new(clock, Arc::clone(secrets))
        .with_endpoint(
            sources::SourceEndpoint::live(),
            clock,
            Arc::new(sources::TokioSourceWait),
            Some(Arc::new(LoggedSourceCalls)),
        )
        .with_ecos_secrets(Arc::clone(secrets))
        .with_switches(Arc::clone(repositories))
        .with_status(
            Arc::clone(repositories),
            Arc::clone(clock),
            Arc::clone(events),
        )
}

impl<S: application::SecretStore + 'static> application::MacroSeries for ProductMacroSeries<S> {
    async fn daily_values(
        &self,
        series: &application::MacroSeriesId,
        from: domain::CalendarDate,
        through: domain::CalendarDate,
    ) -> Result<application::DataAvailability<Vec<application::MacroObservation>>, InformationError>
    {
        match macro_route(series) {
            MacroRoute::Unknown => Ok(application::DataAvailability::NoData),
            MacroRoute::Treasury => self.fetch_treasury(series, from, through).await,
            MacroRoute::Fred => self.fetch_fred(series, from, through).await,
            MacroRoute::Ecos => self.fetch_ecos(series, from, through).await,
        }
    }
}

enum DartReady {
    Client(sources::DartFundamentalsClient),
    NotConfigured,
    NoCorpMap,
}

struct CachedCorpMap {
    generation: u64,
    map: Arc<sources::DartCorpCodeMap>,
}

impl<R: application::NewsDataSettingsRepository + 'static> sources::DartRssSwitch
    for RepositorySourceSwitches<R>
{
    fn dart_rss_fallback(&self) -> sources::DartRssFallbackFuture<'_> {
        Box::pin(async move {
            let enabled = match self.0.load().await {
                Ok(Some(settings)) => {
                    settings.source_switch(domain::DataSource::DartDisclosureRss)
                        == application::SourceSwitch::On
                }
                Ok(None) | Err(_) => {
                    application::NewsDataSettings::initial()
                        .source_switch(domain::DataSource::DartDisclosureRss)
                        == application::SourceSwitch::On
                }
            };
            if enabled {
                sources::DartRssFallback::Allowed
            } else {
                sources::DartRssFallback::Disabled
            }
        })
    }
}

struct ProductFundamentals<S> {
    client: Option<Arc<sources::SourceHttpClient>>,
    secrets: Arc<S>,
    directory: std::sync::OnceLock<InstrumentDirectory>,
    corp_map: tokio::sync::RwLock<Option<Arc<sources::DartCorpCodeMap>>>,
    enriched_map: tokio::sync::RwLock<Option<CachedCorpMap>>,
    prior_cache: Arc<sources::DartPriorStatementsCache>,
    sec_parts: Option<sources::SecClientParts>,
    sec_cache: Arc<sources::SecFundamentalsCache>,
    sec_client: tokio::sync::Mutex<Option<(String, sources::SecFundamentalsClient)>>,
    switches: Option<Arc<dyn SourceSwitchLookup>>,
    status: Option<Arc<dyn SourceStatusTrack>>,
}

impl<S> std::fmt::Debug for ProductFundamentals<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProductFundamentals")
            .field("http_ready", &self.client.is_some())
            .finish_non_exhaustive()
    }
}

impl<S: application::SecretStore + 'static> ProductFundamentals<S> {
    fn new<C: application::Clock + 'static>(clock: &Arc<C>, secrets: Arc<S>) -> Self {
        let shared_clock: Arc<dyn application::Clock> = Arc::<C>::clone(clock);
        Self {
            client: build_sources_http_client(clock),
            secrets,
            directory: std::sync::OnceLock::new(),
            corp_map: tokio::sync::RwLock::new(None),
            enriched_map: tokio::sync::RwLock::new(None),
            prior_cache: Arc::new(sources::DartPriorStatementsCache::default()),
            sec_parts: Some(sources::SecClientParts {
                endpoint: sources::SourceEndpoint::live(),
                clock: shared_clock,
                wait: Arc::new(sources::TokioSourceWait),
                diagnostics: None,
            }),
            sec_cache: Arc::new(sources::SecFundamentalsCache::default()),
            sec_client: tokio::sync::Mutex::new(None),
            switches: None,
            status: None,
        }
    }

    fn with_shared_client(client: Option<Arc<sources::SourceHttpClient>>, secrets: Arc<S>) -> Self {
        Self {
            client,
            secrets,
            directory: std::sync::OnceLock::new(),
            corp_map: tokio::sync::RwLock::new(None),
            enriched_map: tokio::sync::RwLock::new(None),
            prior_cache: Arc::new(sources::DartPriorStatementsCache::default()),
            sec_parts: None,
            sec_cache: Arc::new(sources::SecFundamentalsCache::default()),
            sec_client: tokio::sync::Mutex::new(None),
            switches: None,
            status: None,
        }
    }

    fn with_sec_parts(mut self, parts: sources::SecClientParts) -> Self {
        self.sec_parts = Some(parts);
        self
    }

    async fn reset_sec_client_and_cache(&self) {
        let mut guard = self.sec_client.lock().await;
        *guard = None;
        self.sec_cache.clear().await;
    }

    async fn clear_corp_map(&self) {
        *self.corp_map.write().await = None;
        *self.enriched_map.write().await = None;
        self.prior_cache.clear().await;
        self.reset_sec_client_and_cache().await;
    }

    fn with_endpoint<C: application::Clock + 'static>(
        mut self,
        endpoint: sources::SourceEndpoint,
        clock: &Arc<C>,
        wait: Arc<dyn sources::SourceWait>,
        diagnostics: Option<Arc<dyn application::DiagnosticsSink>>,
    ) -> Self {
        self.client =
            build_sources_http_client_at(endpoint, clock, Arc::clone(&wait), diagnostics.clone());
        self.sec_parts = Some(sources::SecClientParts {
            endpoint,
            clock: Arc::<C>::clone(clock),
            wait,
            diagnostics,
        });
        self
    }

    fn with_switches<R: application::NewsDataSettingsRepository + 'static>(
        mut self,
        repository: Arc<R>,
    ) -> Self {
        self.switches = Some(Arc::new(RepositorySourceSwitches(repository)));
        self
    }

    fn with_status<
        R: application::SourceStatusRepository + 'static,
        C: application::Clock + 'static,
    >(
        mut self,
        repository: Arc<R>,
        clock: Arc<C>,
        events: Arc<application::EventBus>,
    ) -> Self {
        self.status = Some(Arc::new(RepositorySourceStatus {
            repository,
            clock,
            events,
        }));
        self
    }

    async fn enabled(&self) -> Result<bool, InformationError> {
        match self.switches.as_ref() {
            Some(lookup) => {
                lookup
                    .is_enabled(domain::DataSource::DartFundamentals)
                    .await
            }
            None => Ok(true),
        }
    }

    async fn note_attempt(&self, outcome: application::SourceAttemptOutcome) {
        self.note_attempt_for(domain::DataSource::DartFundamentals, outcome)
            .await;
    }

    async fn note_attempt_for(
        &self,
        source: domain::DataSource,
        outcome: application::SourceAttemptOutcome,
    ) {
        if let Some(tracker) = self.status.as_ref() {
            tracker.record_attempt(source, outcome).await;
        }
    }

    async fn sec_client(&self) -> Result<Option<sources::SecFundamentalsClient>, InformationError> {
        let Some(lookup) = self.switches.as_ref() else {
            self.reset_sec_client_and_cache().await;
            return Ok(None);
        };
        if !lookup.is_enabled(domain::DataSource::SecEdgar).await? {
            self.reset_sec_client_and_cache().await;
            return Ok(None);
        }
        let Some(contact) = lookup.sec_contact().await? else {
            self.reset_sec_client_and_cache().await;
            return Ok(None);
        };
        let Some(header) = sources::sec_contact_header(&contact) else {
            self.reset_sec_client_and_cache().await;
            return Ok(None);
        };
        let mut guard = self.sec_client.lock().await;
        if let Some((known, client)) = guard.as_ref()
            && *known == contact
        {
            return Ok(Some(client.clone()));
        }
        *guard = None;
        self.sec_cache.clear().await;
        let parts = self.sec_parts.as_ref().ok_or_else(unavailable_source)?;
        let http = sources::SourceHttpClient::new(
            parts.endpoint,
            Arc::clone(&parts.clock),
            Arc::clone(&parts.wait),
            Some(header),
        )
        .map_err(|_error| unavailable_source())?;
        let observed = match &parts.diagnostics {
            Some(sink) => http.with_diagnostics(Arc::clone(sink)),
            None => http,
        };
        let fresh = sources::SecFundamentalsClient::new(Arc::new(observed))
            .with_cache(Arc::clone(&self.sec_cache));
        *guard = Some((contact, fresh.clone()));
        Ok(Some(fresh))
    }

    fn bind_directory(&self, directory: InstrumentDirectory) {
        self.directory.get_or_init(|| directory);
    }

    async fn current_corp_map(&self) -> Option<Arc<sources::DartCorpCodeMap>> {
        let client = self.client.as_ref()?;
        let secret = self
            .secrets
            .load(application::SecretKey::DartApiKey)
            .await
            .ok()
            .flatten()?;
        let shared_secret = Arc::new(secret);
        self.ensure_corp_map(client, &shared_secret)
            .await
            .ok()
            .flatten()
    }

    async fn enrich_corp_map(
        &self,
        base: Arc<sources::DartCorpCodeMap>,
    ) -> Arc<sources::DartCorpCodeMap> {
        let Some(directory) = self.directory.get() else {
            return base;
        };
        let generation = directory.generation();
        if let Some(cached) = self.enriched_map.read().await.as_ref()
            && cached.generation == generation
        {
            return Arc::clone(&cached.map);
        }
        let enriched = match directory.master_facts() {
            Some(facts) => Arc::new((*base).clone().with_preferred_shares_from_master(&facts)),
            None => base,
        };
        *self.enriched_map.write().await = Some(CachedCorpMap {
            generation,
            map: Arc::clone(&enriched),
        });
        enriched
    }

    async fn ensure_corp_map(
        &self,
        client: &Arc<sources::SourceHttpClient>,
        dart_key: &Arc<application::SecretValue>,
    ) -> Result<Option<Arc<sources::DartCorpCodeMap>>, InformationError> {
        let cached_map = self.corp_map.read().await.clone();
        if let Some(cached) = cached_map {
            return Ok(Some(self.enrich_corp_map(cached).await));
        }
        let fetched = sources::DartCorpMapClient::new(
            Arc::clone(client),
            Some(Arc::new(application::SecretValue::new(
                dart_key.as_exposed_secret().to_vec(),
            ))),
        )
        .fetch_corp_code_map()
        .await?;
        match fetched {
            application::DataAvailability::Available(map) => {
                let shared = Arc::new(map);
                *self.corp_map.write().await = Some(Arc::clone(&shared));
                Ok(Some(self.enrich_corp_map(shared).await))
            }
            application::DataAvailability::NoData
            | application::DataAvailability::NotConfigured => Ok(None),
        }
    }

    async fn dart_client(&self) -> Result<DartReady, InformationError> {
        if !self.enabled().await? {
            return Ok(DartReady::NotConfigured);
        }
        let client = self.client.as_ref().ok_or_else(unavailable_source)?;
        let Some(secret) = self
            .secrets
            .load(application::SecretKey::DartApiKey)
            .await
            .map_err(|_error| unavailable_source())?
        else {
            return Ok(DartReady::NotConfigured);
        };
        let shared_secret = Arc::new(secret);
        let Some(map) = self.ensure_corp_map(client, &shared_secret).await? else {
            return Ok(DartReady::NoCorpMap);
        };
        Ok(DartReady::Client(
            sources::DartFundamentalsClient::new(Arc::clone(client), Some(shared_secret), map)
                .with_prior_cache(Arc::clone(&self.prior_cache)),
        ))
    }
}

fn product_fundamentals(
    clock: &Arc<platform_macos::SystemClock>,
    secrets: &Arc<ProductSecrets>,
    repositories: &Arc<SqliteRepositories>,
    events: &Arc<application::EventBus>,
    (dart_usage, shared_http): (&Arc<DartUsageMeter>, Option<Arc<sources::SourceHttpClient>>),
) -> ProductFundamentals<ProductSecrets> {
    let base = if let Some(client) = shared_http {
        ProductFundamentals::with_shared_client(Some(client), Arc::clone(secrets)).with_sec_parts(
            sources::SecClientParts {
                endpoint: sources::SourceEndpoint::live(),
                clock: Arc::<platform_macos::SystemClock>::clone(clock),
                wait: Arc::new(sources::TokioSourceWait),
                diagnostics: None,
            },
        )
    } else {
        let sink: Arc<dyn application::DiagnosticsSink> = Arc::<DartUsageMeter>::clone(dart_usage);
        ProductFundamentals::new(clock, Arc::clone(secrets)).with_endpoint(
            sources::SourceEndpoint::live(),
            clock,
            Arc::new(sources::TokioSourceWait),
            Some(sink),
        )
    };
    base.with_switches(Arc::clone(repositories)).with_status(
        Arc::clone(repositories),
        Arc::clone(clock),
        Arc::clone(events),
    )
}

impl<S: application::SecretStore + 'static> application::Fundamentals for ProductFundamentals<S> {
    async fn statements(
        &self,
        symbol: &domain::Symbol,
        period_end: domain::CalendarDate,
    ) -> Result<application::DataAvailability<Vec<application::FinancialStatement>>, InformationError>
    {
        if classify_symbol_market(symbol, self.directory.get()) == domain::KnownMarket::Us {
            let result = match self.sec_client().await {
                Ok(Some(sec)) => sec.statements(symbol, period_end).await,
                Ok(None) => Ok(application::DataAvailability::NotConfigured),
                Err(error) => Err(error),
            };
            self.note_attempt_for(
                domain::DataSource::SecEdgar,
                attempt_from_availability(&result),
            )
            .await;
            return result;
        }
        let result = match self.dart_client().await {
            Ok(DartReady::Client(dart)) => dart.statements(symbol, period_end).await,
            Ok(DartReady::NotConfigured) => {
                return Ok(application::DataAvailability::NotConfigured);
            }
            Ok(DartReady::NoCorpMap) => Ok(application::DataAvailability::NoData),
            Err(error) => Err(error),
        };
        self.note_attempt(attempt_from_availability(&result)).await;
        result
    }

    async fn share_count(
        &self,
        symbol: &domain::Symbol,
        period_end: domain::CalendarDate,
    ) -> Result<application::DataAvailability<application::FinancialFact>, InformationError> {
        if classify_symbol_market(symbol, self.directory.get()) == domain::KnownMarket::Us {
            let result = match self.sec_client().await {
                Ok(Some(sec)) => sec.share_count(symbol, period_end).await,
                Ok(None) => Ok(application::DataAvailability::NotConfigured),
                Err(error) => Err(error),
            };
            self.note_attempt_for(
                domain::DataSource::SecEdgar,
                attempt_from_availability(&result),
            )
            .await;
            return result;
        }
        let result = match self.dart_client().await {
            Ok(DartReady::Client(dart)) => dart.fetch_share_count(symbol, period_end).await,
            Ok(DartReady::NotConfigured) => {
                return Ok(application::DataAvailability::NotConfigured);
            }
            Ok(DartReady::NoCorpMap) => Ok(application::DataAvailability::NoData),
            Err(error) => Err(error),
        };
        self.note_attempt(attempt_from_availability(&result)).await;
        result
    }
}

struct SharedDartCorpMapSource<S>(Arc<RememberedFundamentals<ProductFundamentals<S>>>);

impl<S: application::SecretStore + 'static> sources::DartCorpMapSource
    for SharedDartCorpMapSource<S>
{
    fn corp_map(&self) -> sources::CorpMapFuture<'_> {
        Box::pin(async move { self.0.inner().current_corp_map().await })
    }
}

struct ProductArticleBodies {
    reader: Option<sources::ArticleReader>,
}

impl std::fmt::Debug for ProductArticleBodies {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ProductArticleBodies")
    }
}

const fn article_unavailable() -> application::ArticleFetchFailure {
    application::ArticleFetchFailure::Unavailable(application::SystemPortError::new(
        application::SystemPort::Repository,
        application::SystemFailure::Unavailable(application::RetryDelay::Unknown),
    ))
}

impl ProductArticleBodies {
    fn new(clock: &Arc<platform_macos::SystemClock>) -> Self {
        let shared: Arc<dyn application::Clock> = Arc::<platform_macos::SystemClock>::clone(clock);
        let reader = sources::SourceHttpClient::new(
            sources::SourceEndpoint::live(),
            shared,
            Arc::new(sources::TokioSourceWait),
            None,
        )
        .ok()
        .map(|client| sources::ArticleReader::new(Arc::new(client)));
        Self { reader }
    }
}

impl ArticleBodies for ProductArticleBodies {
    async fn fetch(
        &self,
        source: &domain::NewsSource,
        url: &domain::NormalizedUrl,
        settings: &application::NewsDataSettings,
    ) -> Result<domain::UntrustedText, application::ArticleFetchFailure> {
        let reader = self.reader.as_ref().ok_or_else(article_unavailable)?;
        let title =
            domain::UntrustedText::try_new("article").map_err(|_error| article_unavailable())?;
        let item = domain::NewsItem::new(source.clone(), url.clone(), title, None);
        match reader
            .read_transient(item.collected(), settings.body_read())
            .await
        {
            Ok(text) => Ok(text),
            Err(sources::ArticleReadError::FetchFailed(_)) => Err(article_unavailable()),
            Err(
                sources::ArticleReadError::WebSourceDisallowed
                | sources::ArticleReadError::DisclosureDisallowed
                | sources::ArticleReadError::SourceLockedOff(_)
                | sources::ArticleReadError::AiBodyReadDisabled(_)
                | sources::ArticleReadError::DisallowedArticleHost,
            ) => Err(application::ArticleFetchFailure::NotFound),
        }
    }
}

fn product_catalog(
    setup: &AiSetup,
    clock: &Arc<platform_macos::SystemClock>,
    events: &Arc<application::EventBus>,
    repositories: &Arc<SqliteRepositories>,
    (runs, collector): (&RunMetadataBook, &LateAi<ObservedAi<ProductRouter>>),
) -> Option<mcp_server::ToolRegistry> {
    let registry = analysis_catalog(
        clock,
        CatalogStores {
            theses: Arc::new(application::TimedThesisRepository::new(
                Arc::clone(repositories),
                Arc::clone(repositories),
                Arc::clone(clock),
            )),
            estimates: Arc::clone(repositories),
            bodies: Arc::new(ProductArticleBodies::new(clock)),
            runs: runs.clone(),
            collector: Arc::new(collector.clone()),
            turns: setup.turns.clone(),
            events: Arc::clone(events),
            market: setup.market.clone(),
            portfolio: setup.portfolio.clone(),
            estimate_runs: setup.estimate_runs.clone(),
        },
    )
    .ok()?;
    with_app_commands(registry, setup, clock, repositories)
}

fn with_app_commands(
    mut registry: mcp_server::ToolRegistry,
    setup: &AiSetup,
    clock: &Arc<platform_macos::SystemClock>,
    repositories: &Arc<SqliteRepositories>,
) -> Option<mcp_server::ToolRegistry> {
    let budget = registry.budget();
    register_app_commands(
        &mut registry,
        AppCommandDeps {
            app: Arc::clone(&setup.app_commands),
            turns: setup.turns.clone(),
            journal: Arc::new(AuditedAiJournal::new(
                Arc::clone(repositories),
                Arc::clone(clock),
            )),
            cursors: mcp_server::make_budgeted_cursor_store(Arc::clone(clock), budget),
        },
    )
    .ok()?;
    Some(registry)
}

fn find_executable_in_path(path_var: Option<&str>, binary: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt as _;
    for dir in path_var?.split(':').filter(|entry| !entry.is_empty()) {
        let candidate = Path::new(dir).join(binary);
        if let Ok(meta) = std::fs::metadata(&candidate)
            && meta.is_file()
            && meta.permissions().mode() & 0o111_u32 != 0_u32
        {
            return Some(candidate);
        }
    }
    None
}

fn with_reply_schemas(
    config: ai_claude_code::ClaudeCodeConfig,
) -> ai_claude_code::ClaudeCodeConfig {
    config
        .with_collection_json_schema(String::from(ai_claude_code::WEB_COLLECTION_JSON_SCHEMA))
        .with_briefing_json_schema(String::from(
            src_tauri::platform::briefing_reply::BRIEFING_REPLY_JSON_SCHEMA,
        ))
}

fn build_claude(
    setup: &mut AiSetup,
    clock: &Arc<platform_macos::SystemClock>,
    repositories: &Arc<SqliteRepositories>,
    registry: &mcp_server::ToolRegistry,
) -> Option<ProductClaude> {
    let executable = setup.executable.take()?;
    let config_dir = ai_claude_code::ConfigDirSlot::default();
    let base = with_reply_schemas(
        ai_claude_code::ClaudeCodeConfig::new(
            executable,
            setup.work_root.clone(),
            String::from(ANALYSIS_MCP_SERVER),
            allowed_tool_names(ANALYSIS_MCP_SERVER, registry),
            ALLOWED_BUILTIN_PLUGINS
                .into_iter()
                .map(String::from)
                .collect(),
        )?
        .with_host_environment(setup.host_env.clone())
        .with_config_dir_slot(config_dir.clone()),
    );
    let config = match (setup.sandbox.take(), setup.cli_projects_dir.take()) {
        (Some(layer), None) => base.with_sandbox(layer),
        (None, None) => base.without_sandbox(),
        (Some(layer), Some(dir)) => base.with_sandbox(layer).with_cli_projects_dir(dir),
        (None, Some(dir)) => base.without_sandbox().with_cli_projects_dir(dir),
    };
    let shared_clock: Arc<dyn application::Clock> =
        Arc::<platform_macos::SystemClock>::clone(clock);
    let provider = Arc::new(
        ai_claude_code::ClaudeCodeProvider::new(config).with_clock_and_quota(
            shared_clock,
            ai_claude_code::QuotaPolicy::default_policy().ok()?,
        ),
    );
    Some(ProductClaude {
        provider,
        bridge: setup.bridge.clone(),
        preferences: Arc::clone(repositories),
        config_dir,
    })
}

fn build_codex(
    setup: &AiSetup,
    repositories: &Arc<SqliteRepositories>,
    registry: &mcp_server::ToolRegistry,
) -> Option<ProductCodex> {
    let executable = find_executable_in_path(setup.host_env.path(), CODEX_BINARY)?;
    let home = setup.host_env.home()?;
    let path = setup.host_env.path()?;
    let user = setup.host_env.user()?;
    let api_key = if ai_codex::CODEX_FORBIDDEN_ENV_KEYS
        .iter()
        .any(|key| std::env::var_os(key).is_some())
    {
        ai_codex::CodexApiKeyEnv::Present
    } else {
        ai_codex::CodexApiKeyEnv::Absent
    };
    let codex_env = ai_codex::CodexHostEnvironment::new(
        String::from(home),
        String::from(path),
        String::from(user),
        api_key,
    );
    let enabled_tools: Vec<String> = registry
        .tool_names()
        .iter()
        .map(|name| String::from(name.as_str()))
        .collect();
    let analysis_tools: BTreeSet<String> = enabled_tools.iter().cloned().collect();
    let default_model = application::ModelName::try_new(DEFAULT_CODEX_MODEL).ok()?;
    let mut config = ai_codex::CodexProviderConfig::new(
        executable,
        setup.work_root.clone(),
        codex_env,
        ai_codex::CodexAnalysisProfile {
            expected_mcp_server: String::from(ANALYSIS_MCP_SERVER),
            analysis_tools,
            mcp_server_config: serde_json::json!({}),
        },
        default_model,
    )
    .with_activation(ai_codex::CodexActivation::S09Passed)
    .with_initialize_handshake();
    if let Some(codex_home) =
        std::env::var_os(CODEX_HOME_OVERRIDE_ENV).filter(|dir| !dir.is_empty())
    {
        config = config.with_codex_home(PathBuf::from(codex_home));
    }
    Some(ProductCodex {
        provider: Arc::new(ai_codex::CodexProvider::new(config)),
        bridge: setup.bridge.clone(),
        preferences: Arc::clone(repositories),
        enabled_tools,
    })
}

fn build_antigravity(
    setup: &AiSetup,
    repositories: &Arc<SqliteRepositories>,
    registry: &mcp_server::ToolRegistry,
) -> Option<ProductAntigravity> {
    let executable = find_executable_in_path(setup.host_env.path(), ANTIGRAVITY_BINARY)?;
    let raw_key = match std::env::var(GEMINI_API_KEY_ENV) {
        Ok(value) if !value.trim().is_empty() => value,
        Ok(_) | Err(_) => String::new(),
    };
    let home = setup.host_env.home()?;
    let path = setup.host_env.path()?;
    let user = setup.host_env.user()?;
    let default_model = application::ModelName::try_new(DEFAULT_ANTIGRAVITY_MODEL).ok()?;
    let analysis_tools: BTreeSet<String> = registry
        .tool_names()
        .iter()
        .map(|name| String::from(name.as_str()))
        .collect();
    let config = AntigravityConfig::new(
        executable,
        setup.work_root.clone(),
        AntigravityHostEnvironment::new(String::from(home), String::from(path), String::from(user)),
        application::SecretValue::new(raw_key.into_bytes()),
        default_model,
    )
    .with_bridge(setup.bridge.clone())
    .with_analysis_tools(analysis_tools)
    .with_chat_system_prompt(String::from(ai_claude_code::CHAT_SYSTEM_PROMPT));
    Some(ProductAntigravity {
        provider: Arc::new(AntigravityProvider::new(config)),
        preferences: Arc::clone(repositories),
    })
}

struct AiRuntimeWiring<'a> {
    board: &'a SelfCheckBoard,
    queue_slot: QueueObserverSlot,
    scheduled_tracker: ScheduledRunTracker,
    verified_versions: Option<&'a FileVerifiedCliVersions>,
}

struct VersionGuardContext<'a> {
    verified_versions: Option<&'a FileVerifiedCliVersions>,
    events: &'a Arc<application::EventBus>,
    board: &'a SelfCheckBoard,
    host: &'a Arc<ProductMcpHost>,
}

fn wrap_guarded_provider<P>(
    inner: P,
    kind: application::AiProviderKind,
    context: &VersionGuardContext<'_>,
) -> VersionGuardedAi<P, ProductMcpHost> {
    match context.verified_versions {
        Some(store) => VersionGuardedAi::guarded(
            Arc::new(inner),
            CliVersionGate::new(
                kind,
                store.for_provider(kind),
                Arc::clone(context.events),
                context.board.clone(),
            ),
            Some(Arc::clone(context.host)),
        ),
        None => VersionGuardedAi::unguarded(Arc::new(inner)),
    }
}

fn build_guarded_router_and_warm_backend(
    providers: (
        Option<ProductClaude>,
        Option<ProductCodex>,
        Option<ProductAntigravity>,
    ),
    repositories: &Arc<SqliteRepositories>,
    context: &VersionGuardContext<'_>,
    scheduled_tracker: ScheduledRunTracker,
) -> (Arc<ProductRouter>, Arc<ProductWarmBackend>) {
    let (claude_provider, codex_provider, antigravity_provider) = providers;
    let claude_guarded = claude_provider
        .map(|inner| wrap_guarded_provider(inner, application::AiProviderKind::Claude, context));
    let codex_guarded = codex_provider
        .map(|inner| wrap_guarded_provider(inner, application::AiProviderKind::Codex, context));
    let warm_backend = Arc::new(ProductWarmBackend {
        claude: claude_guarded.clone(),
        codex: codex_guarded.clone(),
    });
    let claude = claude_guarded.map_or(AiAvailability::Missing, AiAvailability::Ready);
    let codex = codex_guarded.map_or(AiAvailability::Missing, AiAvailability::Ready);
    let base_router = RoutedAi::new(
        Arc::new(claude),
        Arc::new(codex),
        Arc::new(antigravity_provider.map_or(AiAvailability::Missing, AiAvailability::Ready)),
        Arc::clone(repositories),
    )
    .with_events(Arc::clone(context.events))
    .with_scheduled_tracker(scheduled_tracker);
    let router = Arc::new(match context.verified_versions {
        Some(store) => base_router
            .with_verified_versions(store.for_provider(application::AiProviderKind::Antigravity)),
        None => base_router,
    });
    (router, warm_backend)
}

fn routed_ai(
    mut setup: AiSetup,
    clock: &Arc<platform_macos::SystemClock>,
    events: &Arc<application::EventBus>,
    repositories: &Arc<SqliteRepositories>,
    wiring: AiRuntimeWiring<'_>,
) -> Option<(
    McpAttachedAi<ProductRouter, ProductMcpHost>,
    ProductWarmPool,
    WebModelParts,
)> {
    let runs = RunMetadataBook::new().with_hasher(Arc::new(store_sqlite::Sha256PromptHasher));
    let collector = LateAi::<ObservedAi<ProductRouter>>::new();
    let registry = product_catalog(&setup, clock, events, repositories, (&runs, &collector))?;
    let codex_provider = build_codex(&setup, repositories, &registry);
    let antigravity_provider = build_antigravity(&setup, repositories, &registry);
    let claude_provider = build_claude(&mut setup, clock, repositories, &registry);
    if claude_provider.is_none() && codex_provider.is_none() && antigravity_provider.is_none() {
        return None;
    }
    let host = Arc::new(McpServerHost::new(McpServerHostParts {
        clock: Arc::clone(clock),
        inspector: mcp_server::PeerInspectorMode::Configured(Arc::new(PsPeerInspector::default())),
        config: mcp_server::McpServerConfig::default_config().ok()?,
        registry: Arc::new(registry),
        ledger: mcp_server::ToolLedgerMode::Configured(Arc::clone(repositories)),
        base_dir: setup.mcp_base,
        bridge: setup.bridge,
    }));
    let antigravity_cli = antigravity_provider
        .as_ref()
        .map(|antigravity| Arc::clone(&antigravity.provider));
    let guard_context = VersionGuardContext {
        verified_versions: wiring.verified_versions,
        events,
        board: wiring.board,
        host: &host,
    };
    let (router, warm_backend) = build_guarded_router_and_warm_backend(
        (claude_provider, codex_provider, antigravity_provider),
        repositories,
        &guard_context,
        wiring.scheduled_tracker,
    );
    let web_model = web_model_parts(&router, antigravity_cli);
    start_web_model_check(&router);
    let observer: Arc<dyn src_tauri::ai_runtime::AiRunObserver> = Arc::new(ProductAiRunObserver {
        board: wiring.board.clone(),
        repositories: Arc::clone(repositories),
        events: Arc::clone(events),
        queue: wiring.queue_slot,
    });
    let shared_clock: Arc<dyn application::Clock> =
        Arc::<platform_macos::SystemClock>::clone(clock);
    let _bound = collector.bind(Arc::new(ObservedAi::new(
        Arc::clone(&router),
        Arc::clone(&shared_clock),
        Arc::clone(&observer),
    )));
    let warm_pool =
        build_product_warm_pool(warm_backend, &host, repositories, clock, (&runs, &observer));
    Some((
        McpAttachedAi::new(router, host)
            .with_runs(runs)
            .with_observer(shared_clock, observer),
        warm_pool,
        web_model,
    ))
}

fn build_product_warm_pool(
    backend: Arc<ProductWarmBackend>,
    host: &Arc<ProductMcpHost>,
    repositories: &Arc<SqliteRepositories>,
    clock: &Arc<platform_macos::SystemClock>,
    telemetry: (
        &RunMetadataBook,
        &Arc<dyn src_tauri::ai_runtime::AiRunObserver>,
    ),
) -> ProductWarmPool {
    WarmChatPool::builder(
        backend,
        Arc::clone(host),
        Arc::clone(repositories),
        Arc::clone(clock),
    )
    .with_runs(telemetry.0.clone())
    .with_observer(Arc::clone(telemetry.1))
    .with_refill_mode(WarmRefillMode::Auto)
    .build()
}

fn web_model_parts(
    router: &Arc<ProductRouter>,
    cli: Option<Arc<AntigravityProvider>>,
) -> WebModelParts {
    let stopping = Arc::clone(router);
    WebModelParts {
        board: router.web_model_board(),
        stop: Arc::new(move || {
            stopping.stop_web_model_checks(|| {
                if let Some(running) = &cli {
                    running.shutdown();
                }
            });
        }),
    }
}

fn start_web_model_check(router: &Arc<ProductRouter>) {
    let checked = Arc::clone(router);
    let _started = std::thread::Builder::new()
        .name(String::from("web-model-check"))
        .spawn(move || tauri::async_runtime::block_on(checked.check_web_model_at_start()));
}

fn bundled_bridge() -> BridgeLocation {
    let location = BridgeLocation::new();
    if let Some(path) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(BRIDGE_FILE_NAME)))
    {
        let _first = location.set(path);
    }
    location
}

struct DiscoveredCli {
    executable: Option<PathBuf>,
    host_env: ai_claude_code::HostEnvironment,
}

fn child_path(login: Option<&str>, process: Option<&str>, executable: Option<&Path>) -> String {
    let mut entries: Vec<String> = Vec::new();
    let mut push = |entry: &str| {
        if !entry.is_empty() && !entries.iter().any(|known| known == entry) {
            entries.push(String::from(entry));
        }
    };
    if let Some(directory) = executable.and_then(Path::parent).and_then(Path::to_str) {
        push(directory);
    }
    for list in [login, process].into_iter().flatten() {
        for entry in list.split(':') {
            push(entry);
        }
    }
    entries.join(":")
}

fn discover_cli<V, R>(vars: V, resolver: &R, known: Option<Vec<PathBuf>>) -> DiscoveredCli
where
    V: Iterator<Item = (String, String)> + Clone,
    R: ai_claude_code::LoginShellPathResolver,
{
    let process_env = ai_claude_code::HostEnvironment::from_pairs(vars.clone());
    let base = ai_claude_code::DiscoveryConfig::new(process_env.clone());
    let config = match known {
        Some(locations) => base.with_known_locations(locations),
        None => base,
    };
    let executable = match ai_claude_code::find_claude_executable(&config, resolver) {
        ai_claude_code::DiscoveryOutcome::Found { path, .. } => Some(path),
        ai_claude_code::DiscoveryOutcome::NotInstalled => None,
    };
    let login = resolver.resolve_login_shell_path(&process_env);
    let path = child_path(login.as_deref(), process_env.path(), executable.as_deref());
    let host_env = ai_claude_code::HostEnvironment::from_pairs(
        vars.filter(|(key, _value)| key != "PATH")
            .chain([(String::from("PATH"), path)]),
    );
    DiscoveredCli {
        executable,
        host_env,
    }
}

fn discover_ai_setup(
    identifier: &str,
    bridge: BridgeLocation,
    (turns, app_commands): (ChatTurnBook, Arc<AppCommandSlot<tauri::Wry>>),
) -> AiSetup {
    let DiscoveredCli {
        executable,
        host_env,
    } = discover_cli(
        std::env::vars().collect::<Vec<_>>().into_iter(),
        &ai_claude_code::SystemLoginShellPathResolver,
        None,
    );
    let temp_root = host_env
        .tmpdir()
        .and_then(|tmp| std::fs::canonicalize(tmp).ok())
        .unwrap_or_else(|| PathBuf::from("/private/tmp"));
    let app_data = host_env.home().map(|home| {
        PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join(identifier)
    });
    let work_root = temp_root.join("stock-copilot-ai");
    AiSetup {
        executable,
        sandbox: app_data.and_then(|dir| probed_sandbox(&dir, &work_root)),
        host_env,
        mcp_base: temp_root.join("sc-mcp"),
        work_root,
        bridge,
        cli_projects_dir: None,
        turns,
        market: BrokerMarketTools::unconnected(),
        portfolio: CatalogPortfolio::default(),
        estimate_runs: EstimateRunBook::new(),
        app_commands,
    }
}

fn probed_sandbox(app_data: &Path, scratch: &Path) -> Option<ai_claude_code::SandboxLayer> {
    std::fs::create_dir_all(app_data).ok()?;
    std::fs::create_dir_all(scratch).ok()?;
    let profile = ai_claude_code::SandboxProfile::try_new(&[app_data.to_path_buf()]).ok()?;
    let layer = ai_claude_code::SandboxLayer::new(
        PathBuf::from(ai_claude_code::SYSTEM_SANDBOX_EXEC),
        profile,
    );
    match ai_claude_code::probe_sandbox_layer(&layer, scratch) {
        ai_claude_code::SandboxProbeOutcome::Applied => Some(layer),
        ai_claude_code::SandboxProbeOutcome::NotApplied
        | ai_claude_code::SandboxProbeOutcome::Unavailable => None,
    }
}

type ProductNotifier = FilteredNotifier<SystemNotificationDelivery<tauri::Wry>>;

struct ProductSubscribers<D> {
    notifier: Arc<FilteredNotifier<D>>,
    audit: Arc<SqliteRepositories>,
    clock: Arc<platform_macos::SystemClock>,
    ui_events: Arc<UiEventSlot<tauri::Wry>>,
    intraday: Arc<IntradayWatchSlot>,
    signals: Arc<SignalPipelineSlot>,
}

fn product_event_bus<D: NotificationDelivery + 'static>(
    subscribers: ProductSubscribers<D>,
) -> (
    Arc<application::EventBus>,
    Arc<scheduler::SchedulerEventBridge>,
) {
    let stream_slot = subscribers.ui_events.stream_slot();
    let tracking_slot = subscribers.ui_events.tracking_slot();
    let holdings_sync_slot = subscribers.ui_events.holdings_sync_slot();
    let warm_chat_slot = subscribers.ui_events.warm_chat_slot();
    let bridge = Arc::new(scheduler::SchedulerEventBridge::new());
    let mut builder = application::EventBusBuilder::default();
    builder.subscribe(
        scheduler::SchedulerEventBridge::subscribed_kinds(),
        scheduler::BridgedSchedulerEvents(Arc::clone(&bridge)),
    );
    builder.subscribe(ui_event_kinds(), BridgedUiEvents(subscribers.ui_events));
    builder.subscribe(
        warm_chat_event_kinds(),
        WarmChatSettingsSubscriber(warm_chat_slot),
    );
    builder.subscribe(
        IntradayWatchSlot::subscribed_kinds(),
        BridgedIntradayWatch(subscribers.intraday),
    );
    builder.subscribe(
        SignalPipelineSlot::subscribed_kinds(),
        BridgedSignalPipeline(subscribers.signals),
    );
    builder.subscribe(
        stream_subscription_event_kinds(),
        StreamSubscriptionSubscriber(stream_slot),
    );
    builder.subscribe(
        order_tracking_event_kinds(),
        OrderTrackingSubscriber::new(tracking_slot)
            .with_holdings_sync(Arc::new(holdings_sync_slot)),
    );
    builder.subscribe(
        NotificationEventSubscriber::<
            AsyncRuntimeNotificationDispatch<FilteredNotifier<D>>,
            StoredTriggerUrgency,
        >::subscribed_kinds(),
        NotificationEventSubscriber::new(
            AsyncRuntimeNotificationDispatch::new(subscribers.notifier),
            StoredTriggerUrgency::new(Arc::clone(&subscribers.audit)),
        ),
    );
    let clock: Arc<dyn application::Clock> = subscribers.clock;
    builder.subscribe(
        application::AuditEventRecorder::<FlushingAuditSink<SqliteRepositories>>::kinds(),
        application::AuditEventRecorder::new(
            clock,
            FlushingAuditSink::new(AuditEventQueue::default(), subscribers.audit),
        ),
    );
    (Arc::new(builder.build()), bridge)
}

fn database_factory<C: application::Clock + 'static>(clock: Arc<C>) -> DatabaseFactory {
    DatabaseFactory(Box::new(move |path, key| {
        src_tauri::database::prepare_directory(&path)?;
        store_sqlite::Database::open(&path, &key, clock.as_ref())
    }))
}

#[cfg(test)]
mod tests {
    #[test]
    fn product_acl_allows_only_main_window_event_subscription() {
        let mut context = super::product_context();
        let authority = context.runtime_authority_mut();
        let local = tauri::ipc::Origin::Local;
        let remote = tauri::ipc::Origin::Remote {
            url: "https://example.com".parse().expect("원격 출처"),
        };
        for command in ["plugin:event|listen", "plugin:event|unlisten"] {
            assert!(
                authority
                    .resolve_access(command, "main", "main", &local)
                    .is_some(),
                "{command}"
            );
            assert!(
                authority
                    .resolve_access(command, "other", "other", &local)
                    .is_none(),
                "{command}"
            );
            assert!(
                authority
                    .resolve_access(command, "main", "main", &remote)
                    .is_none(),
                "{command}"
            );
        }
        for command in ["plugin:event|emit", "plugin:event|emit_to"] {
            assert!(
                authority
                    .resolve_access(command, "main", "main", &local)
                    .is_none(),
                "{command}"
            );
        }
        let without_permissions = tauri::runtime_authority!(
            std::collections::BTreeMap::new(),
            tauri::utils::acl::resolved::Resolved::default()
        );
        for command in ["plugin:event|listen", "plugin:event|unlisten"] {
            assert!(
                without_permissions
                    .resolve_access(command, "main", "main", &local)
                    .is_none(),
                "{command}"
            );
        }
    }

    #[test]
    fn product_event_permissions_are_individually_required() {
        use std::collections::BTreeMap;
        use tauri::utils::acl::{capability::Capability, manifest::Manifest, resolved::Resolved};

        let manifests: BTreeMap<String, Manifest> = serde_json::from_str(
            &std::fs::read_to_string("gen/schemas/acl-manifests.json").expect("생성된 ACL"),
        )
        .expect("ACL 매니페스트");
        let capability: Capability = serde_json::from_str(
            &std::fs::read_to_string("capabilities/main.json").expect("제품 capability"),
        )
        .expect("제품 capability 형식");
        for (omitted, denied, retained) in [
            (
                "core:event:allow-listen",
                "plugin:event|listen",
                "plugin:event|unlisten",
            ),
            (
                "core:event:allow-unlisten",
                "plugin:event|unlisten",
                "plugin:event|listen",
            ),
        ] {
            let mut edited = capability.clone();
            edited
                .permissions
                .retain(|permission| permission.identifier().get() != omitted);
            assert_eq!(edited.permissions.len() + 1, capability.permissions.len());
            let capabilities = BTreeMap::from([(edited.identifier.clone(), edited)]);
            let resolved = Resolved::resolve(
                &manifests,
                capabilities,
                tauri::utils::platform::Target::MacOS,
            )
            .expect("제품 ACL 해석");
            let authority = tauri::runtime_authority!(BTreeMap::new(), resolved);
            assert!(
                authority
                    .resolve_access(denied, "main", "main", &tauri::ipc::Origin::Local)
                    .is_none(),
                "{omitted}: {denied}"
            );
            assert!(
                authority
                    .resolve_access(retained, "main", "main", &tauri::ipc::Origin::Local)
                    .is_some(),
                "{omitted}: {retained}"
            );
        }
    }

    #[test]
    fn composition_root_constructs_the_fixed_product_endpoint_without_sending_requests() {
        let endpoint = broker_toss::TossEndpoint::production();
        assert!(format!("{endpoint:?}").contains("Production"));
        let spec: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string("../../../docs/toss-openapi-1.2.28.json").expect("spec"),
        )
        .expect("JSON");
        let expected_origin = spec["servers"][0]["url"].as_str().expect("origin");
        assert_eq!(
            format!("{endpoint:?}"),
            format!("TossEndpoint {{ origin: {expected_origin:?}, mode: Production }}")
        );
        let client = broker_toss::TossHttpClient::new(
            &endpoint,
            std::sync::Arc::new(testkit_ports::SteppedClock::new(
                broker_toss::TossTimestamp::try_from("2026-11-16T00:00:00Z")
                    .expect("clock")
                    .into_domain(),
            )),
            std::sync::Arc::new(broker_toss::TokioRequestWait),
        )
        .expect("product configuration");
        assert_eq!(format!("{client:?}"), "TossHttpClient(<redacted>)");
    }

    #[test]
    fn configured_database_is_opened_and_explicitly_closed_after_refresh_cleanup() {
        use src_tauri::database::{DatabaseStatus, open_database};
        use src_tauri::lifecycle::Lifecycle;
        use std::sync::Arc;
        use testkit_ports::{memory::MemoryReply, system_fakes::MemorySecretStore};
        let directory = std::path::PathBuf::from("../../../target/U-01")
            .join(format!("database-lifecycle-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("테스트 폴더");
        let path = store_sqlite::DatabasePath::new(directory.join("nested").join("store.db"));
        let secrets = MemorySecretStore::default();
        secrets.script_load().push(MemoryReply::Return(Ok(Some(
            application::SecretValue::new(vec![83; 32]),
        ))));
        let clock = Arc::new(testkit_ports::SteppedClock::new(
            broker_toss::TossTimestamp::try_from("2026-11-16T00:00:00Z")
                .expect("clock")
                .into_domain(),
        ));
        let factory = Arc::new(super::database_factory(clock));
        tauri::async_runtime::block_on(async {
            let state = open_database(&secrets, factory, || Ok(path)).await;
            assert_eq!(state.status(), DatabaseStatus::Ready);
            let lifecycle =
                Lifecycle::new(tauri::async_runtime::spawn(std::future::pending()), state);
            lifecycle.shutdown().await;
            let guard = lifecycle.outcome().lock().await;
            match &guard.as_ref().expect("종료 결과").database {
                Ok(src_tauri::lifecycle::DatabaseClosure::Closed(_receipt)) => {}
                Ok(src_tauri::lifecycle::DatabaseClosure::NotOpened) => {
                    panic!("열린 DB의 명시적 종료 증거 필요")
                }
                Err(error) => panic!("종료 실패: {error:?}"),
            }
        });
        std::fs::remove_dir_all(directory).expect("테스트 정리");
    }

    #[test]
    fn product_acl_allows_open_external_only_from_main_local_origin() {
        let mut context = super::product_context();
        let authority = context.runtime_authority_mut();
        let local = tauri::ipc::Origin::Local;
        let remote = tauri::ipc::Origin::Remote {
            url: "https://example.com".parse().expect("원격 출처"),
        };
        assert!(
            authority
                .resolve_access("open_external", "main", "main", &local)
                .is_some(),
            "main 로컬 출처 허용"
        );
        assert!(
            authority
                .resolve_access("open_external", "other", "other", &local)
                .is_none(),
            "다른 창 거부"
        );
        assert!(
            authority
                .resolve_access("open_external", "main", "main", &remote)
                .is_none(),
            "원격 출처 거부"
        );
    }

    #[test]
    fn composition_root_registers_keyless_press_and_kind_feeds_for_the_collector() {
        use application::{CollectionTarget, FeedSource, NewsFeed};
        let clock = std::sync::Arc::new(platform_macos::SystemClock::new().expect("시계"));
        let (feeds, _client) = super::collector_sources(
            &clock,
            &src_tauri::news_tracking::NewsTracking::default(),
            &sources::NewsLinkHints::default(),
        );
        let sources: Vec<(CollectionTarget, FeedSource)> = feeds
            .0
            .iter()
            .map(|feed| (feed.target, feed.regular.source()))
            .collect();
        assert_eq!(sources.len(), 10);
        assert!(sources.contains(&(
            CollectionTarget::HankyungRss,
            FeedSource::News(domain::NewsSource::Hankyung)
        )));
        assert!(sources.contains(&(
            CollectionTarget::CentralBankRss,
            FeedSource::News(domain::NewsSource::FederalReserve)
        )));
        let kind = feeds
            .0
            .iter()
            .find(|feed| feed.target == CollectionTarget::KindDisclosure)
            .expect("KIND");
        assert_eq!(
            kind.startup.as_ref().map(NewsFeed::source),
            Some(FeedSource::Disclosure(domain::DisclosureSource::Kind))
        );
    }

    #[test]
    fn composition_root_constructs_sources_client_without_broker_credentials_or_hosts() {
        let clock = std::sync::Arc::new(testkit_ports::SteppedClock::new(
            broker_toss::TossTimestamp::try_from("2026-11-16T00:00:00Z")
                .expect("clock")
                .into_domain(),
        ));
        let client = sources::SourceHttpClient::new(
            sources::SourceEndpoint::live(),
            clock,
            std::sync::Arc::new(sources::TokioSourceWait),
            None,
        )
        .expect("live sources client");
        assert_eq!(format!("{client:?}"), "SourceHttpClient(<redacted>)");
        for spec in sources::SourceRegistry::all() {
            for host in spec.allowed_hosts() {
                assert!(!host.to_ascii_lowercase().contains("toss"), "{host}");
            }
            match spec.credential() {
                sources::CredentialRequirement::None
                | sources::CredentialRequirement::Optional(
                    application::CredentialSource::Dart | application::CredentialSource::Fred,
                ) => {}
            }
        }
    }
}

#[cfg(test)]
mod cli_discovery_tests {
    use super::{child_path, discover_cli};
    use std::path::PathBuf;

    fn fake_cli(directory: &std::path::Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(directory).expect("폴더");
        let path = directory.join("claude");
        std::fs::write(&path, "#!/usr/bin/env node\n").expect("가짜 CLI");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("권한");
        path
    }

    fn vars(path: &str) -> std::vec::IntoIter<(String, String)> {
        vec![
            (String::from("HOME"), String::from("/Users/fake")),
            (String::from("PATH"), String::from(path)),
            (String::from("USER"), String::from("fake")),
            (String::from("TMPDIR"), String::from("/tmp")),
        ]
        .into_iter()
    }

    #[test]
    fn gui_launch_finds_the_cli_through_the_login_shell_and_children_get_that_path() {
        let root =
            PathBuf::from("../../../target/fin-gaps").join(format!("cli-{}", std::process::id()));
        let shell_bin = std::fs::canonicalize({
            let directory = root.join("brew-bin");
            let _cli = fake_cli(&directory);
            directory
        })
        .expect("절대 경로");
        let login = format!("{}:/usr/bin:/bin", shell_bin.display());
        let found = discover_cli(
            vars("/usr/bin:/bin:/usr/sbin:/sbin"),
            &ai_claude_code::StaticPathResolver::new(Some(login)),
            Some(Vec::new()),
        );
        assert_eq!(found.executable, Some(shell_bin.join("claude")));
        let child = found.host_env.path().expect("자식 PATH");
        assert!(
            child.starts_with(&shell_bin.display().to_string()),
            "실행 파일 폴더(node 위치)가 맨 앞: {child}"
        );
        assert!(child.contains("/usr/sbin"), "원래 PATH도 남김: {child}");
        std::fs::remove_dir_all(root).expect("정리");
    }

    #[test]
    fn missing_cli_stays_missing_and_keeps_the_process_path() {
        let found = discover_cli(
            vars("/usr/bin:/bin"),
            &ai_claude_code::StaticPathResolver::new(None),
            Some(Vec::new()),
        );
        assert_eq!(found.executable, None);
        assert_eq!(found.host_env.path(), Some("/usr/bin:/bin"));
    }

    #[test]
    fn child_path_drops_duplicates_and_empty_entries() {
        assert_eq!(
            child_path(
                Some("/opt/homebrew/bin::/usr/bin"),
                Some("/usr/bin:/bin"),
                Some(std::path::Path::new("/opt/homebrew/bin/claude")),
            ),
            "/opt/homebrew/bin:/usr/bin:/bin"
        );
    }

    #[test]
    fn bundled_bridge_is_looked_up_next_to_the_running_executable() {
        let location = super::bundled_bridge();
        let expected = std::env::current_exe()
            .expect("실행 파일")
            .parent()
            .expect("폴더")
            .join(super::BRIDGE_FILE_NAME);
        assert_eq!(location.get(), Some(expected.as_path()));
    }
}

#[cfg(test)]
mod product_bus_tests {
    use super::{ProductSubscribers, product_event_bus};
    use application::{Notification, SystemPortError, WriteCompleted};
    use domain::{DomainEvent, InstrumentId};
    use src_tauri::platform::notifier::{
        FilteredNotifier, NotificationDelivery, NotificationMessage, NotificationPreferences,
        NotificationToggle,
    };
    use src_tauri::product_events::UiEventSlot;
    use std::sync::{Arc, mpsc};
    use std::time::Duration;
    use store_sqlite::{SharedDatabase, SqliteRepositories};

    type Sent = (Notification, NotificationMessage);

    struct ChannelDelivery(mpsc::Sender<Sent>);

    impl NotificationDelivery for ChannelDelivery {
        fn deliver(
            &self,
            notification: Notification,
            message: NotificationMessage,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            let _sent = self.0.send((notification, message));
            std::future::ready(Ok(WriteCompleted))
        }
    }

    fn instrument() -> InstrumentId {
        InstrumentId::try_new("005930").expect("종목")
    }

    #[test]
    fn product_event_bus_turns_each_new_signal_into_one_macos_notification() {
        let (sender, receiver) = mpsc::channel();
        let notifier = Arc::new(FilteredNotifier::new(
            ChannelDelivery(sender),
            NotificationPreferences::default(),
        ));
        let clock = Arc::new(platform_macos::SystemClock::new().expect("시계"));
        let (events, _bridge) = product_event_bus(ProductSubscribers {
            notifier: Arc::clone(&notifier),
            audit: Arc::new(SqliteRepositories::new(SharedDatabase::new())),
            clock,
            ui_events: Arc::new(UiEventSlot::<tauri::Wry>::default()),
            intraday: Arc::new(src_tauri::platform::intraday::IntradayWatchSlot::new()),
            signals: Arc::new(src_tauri::signal_flow::SignalPipelineSlot::default()),
        });
        let _cleared = events.publish(DomainEvent::SignalCleared(instrument()));
        let _raised = events.publish(DomainEvent::SignalRaised(instrument()));
        let (notification, message) = receiver
            .recv_timeout(Duration::from_secs(2))
            .expect("새 신호 알림");
        assert_eq!(notification, Notification::NewSignal);
        assert_eq!(message.title, "새 매매 신호");
        assert!(
            receiver.recv_timeout(Duration::from_millis(300)).is_err(),
            "신호 해제는 알리지 않는다"
        );
        notifier
            .set_toggle(Notification::NewSignal, NotificationToggle::Disabled)
            .expect("끄기");
        let _muted = events.publish(DomainEvent::SignalRaised(instrument()));
        assert!(
            receiver.recv_timeout(Duration::from_millis(300)).is_err(),
            "꺼 둔 알림은 보내지 않는다"
        );
    }
}

#[cfg(test)]
mod briefing_store_tests {
    use application::{BriefingOutcome, BriefingRecord, BriefingRepository, SecretValue};
    use domain::{
        BriefingId, BriefingKind, CalendarDate, CalendarYear, DayNumber, MonthNumber, UntrustedText,
    };
    use src_tauri::ipc::briefing::{BriefingIpcState, UiBriefingStatus, load_briefings_view};
    use std::sync::Arc;
    use store_sqlite::{SharedDatabase, SqliteRepositories};

    fn finished_at() -> domain::Timestamp {
        broker_toss::TossTimestamp::try_from("2026-11-24T23:20:00Z")
            .expect("clock")
            .into_domain()
    }

    fn clock() -> testkit_ports::SteppedClock {
        testkit_ports::SteppedClock::new(finished_at())
    }

    #[test]
    fn installed_database_serves_saved_briefings_to_the_briefing_ipc() {
        let directory = std::path::PathBuf::from("../../../target/chat2")
            .join(format!("sqlite-briefings-{}", std::process::id()));
        let shared = SharedDatabase::new();
        let repositories = Arc::new(SqliteRepositories::new(shared.clone()));
        let state = BriefingIpcState::from_repository(Arc::clone(&repositories));
        tauri::async_runtime::block_on(async {
            let missing = load_briefings_view(&state).await;
            assert!(missing.is_err(), "설치 전에는 읽지 못한다");
            let path = store_sqlite::DatabasePath::new(directory.join("store.db"));
            src_tauri::database::prepare_directory(&path).expect("폴더");
            let database =
                store_sqlite::Database::open(&path, &SecretValue::new(vec![83; 32]), &clock())
                    .expect("열기");
            assert!(shared.install(database).await.is_none());
            let date = CalendarDate::from_parts(
                CalendarYear::new(2026),
                MonthNumber::new(11),
                DayNumber::new(25),
            )
            .expect("date");
            let record = BriefingRecord {
                id: BriefingId::new(BriefingKind::Morning, date),
                finished_at: finished_at(),
                outcome: BriefingOutcome::Completed {
                    body: UntrustedText::try_new("오늘 브리핑").expect("text"),
                    sources: Vec::new(),
                },
            };
            let _saved = repositories.save(&record).await.expect("저장");
            let view = load_briefings_view(&state).await.expect("조회");
            let latest = view.latest.expect("최근 브리핑");
            assert_eq!(latest.body, "오늘 브리핑");
            assert_eq!(latest.status, UiBriefingStatus::Completed);
            assert_eq!(latest.finished_at, "2026-11-25T08:20:00+09:00");
            let _closed = shared.close().await;
        });
        std::fs::remove_dir_all(directory).expect("정리");
    }
}

#[cfg(test)]
mod ai_composition_tests {
    use super::{ANALYSIS_MCP_SERVER, AiSetup, ProductAiParts, assemble_ai, bridge_config};
    use ai_claude_code::HostEnvironment;
    use application::{
        AiEvent, AiEventStream, AiProvider, AiRunId, AnalysisPrompt, CollectionQuery,
        InformationError, IsolationCheck, ModelSelection, ReasoningEffort, ResetTime, RunInput,
        RunPurpose, RunSpec,
    };
    use serde_json::{Value, json};
    use src_tauri::ai_runtime::{BridgeLocation, ChatTurnBook};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use store_sqlite::{SharedDatabase, SqliteRepositories};
    use testkit::fake_ai_cli::{
        EnvPresence, FakeAiMode, FakeAiScenario, InvocationRecord, NonessentialTrafficFlag,
        PreparedFakeAiCli, ReplayScenario, ReplayTurn, TurnStop,
    };

    static COUNTER: AtomicU64 = AtomicU64::new(1_u64);
    const BRIDGE: &str = "/Applications/Stock Copilot.app/Contents/Resources/mcp-bridge";

    pub(super) fn without_claude(
        clock: &Arc<platform_macos::SystemClock>,
        events: &Arc<application::EventBus>,
        repositories: &Arc<SqliteRepositories>,
    ) -> ProductAiParts {
        let setup = AiSetup {
            executable: None,
            host_env: HostEnvironment::from_pairs(Vec::<(String, String)>::new()),
            work_root: PathBuf::from("/private/tmp/stock-copilot-ai"),
            mcp_base: PathBuf::from("/private/tmp/sc-mcp"),
            bridge: BridgeLocation::new(),
            sandbox: None,
            cli_projects_dir: None,
            turns: ChatTurnBook::new(),
            market: src_tauri::broker_link::BrokerMarketTools::unconnected(),
            portfolio: src_tauri::mcp_portfolio::CatalogPortfolio::default(),
            estimate_runs: src_tauri::estimate_flow::EstimateRunBook::new(),
            app_commands: Arc::default(),
        };
        assemble_ai(setup, clock, events, repositories).expect("AI 조립")
    }

    struct TempRoot(PathBuf);

    impl TempRoot {
        fn new() -> Self {
            let seq = COUNTER.fetch_add(1_u64, Ordering::Relaxed);
            let path =
                PathBuf::from("/private/tmp").join(format!("sc-fdm-{}-{seq}", std::process::id()));
            std::fs::create_dir_all(&path).expect("폴더");
            Self(path)
        }
    }

    impl Drop for TempRoot {
        fn drop(&mut self) {
            match std::fs::remove_dir_all(&self.0) {
                Ok(()) | Err(_) => {}
            }
        }
    }

    fn analysis_tools() -> Vec<String> {
        let golden: Value = serde_json::from_str(
            &std::fs::read_to_string("../../../fixtures/mcp/tools_list.json").expect("골든"),
        )
        .expect("골든 JSON");
        golden
            .as_array()
            .expect("도구 배열")
            .iter()
            .map(|tool| format!("mcp__stock__{}", tool["name"].as_str().expect("이름")))
            .chain(
                src_tauri::ai_commands::COMMAND_POLICIES
                    .iter()
                    .filter(|entry| entry.policy != src_tauri::ai_commands::AiPolicy::Never)
                    .map(|entry| {
                        format!(
                            "mcp__stock__{}",
                            src_tauri::ai_commands::tool_name_of(entry.ipc)
                        )
                    }),
            )
            .collect()
    }

    fn init_line(tools: &[String], servers: &Value) -> String {
        json!({
            "type": "system",
            "subtype": "init",
            "tools": tools,
            "mcp_servers": servers,
            "model": "claude-opus-5-5",
            "permissionMode": "dontAsk",
            "slash_commands": [],
            "skills": [],
            "plugins": ["cc-plugin-privacy"],
            "apiKeySource": "none",
            "claude_code_version": "2.1.322"
        })
        .to_string()
    }

    fn turn(lines: Vec<String>) -> ReplayTurn {
        ReplayTurn {
            stdout_lines: lines,
            stderr_lines: Vec::new(),
            stop_after: TurnStop::Continue,
        }
    }

    fn scenario(init: String) -> FakeAiScenario {
        let result = |turns: u32| {
            json!({"type": "result", "subtype": "success", "is_error": false, "num_turns": turns})
                .to_string()
        };
        FakeAiScenario {
            mode: FakeAiMode::Replay(ReplayScenario {
                immediate_lines: Vec::new(),
                turns: vec![
                    turn(vec![init, result(0)]),
                    turn(vec![
                        json!({
                            "type": "assistant",
                            "message": {"model": "claude-opus-5-5", "content": [{"type": "text", "text": "확인했습니다"}]}
                        })
                        .to_string(),
                        result(1),
                    ]),
                ],
                final_stderr_lines: Vec::new(),
                trailing_without_newline: None,
                exit_code: 0_u8,
            }),
            capture_path: None,
        }
    }

    fn setup(executable: Option<PathBuf>, root: &Path) -> AiSetup {
        let bridge = BridgeLocation::new();
        assert_eq!(bridge.set(PathBuf::from(BRIDGE)), Ok(()));
        AiSetup {
            executable,
            host_env: HostEnvironment::new_clean(
                String::from("/private/tmp/fake-home"),
                String::from("/usr/bin:/bin"),
                String::from("tester"),
                Some(String::from("tester")),
                String::from("/private/tmp"),
            ),
            work_root: root.join("w"),
            mcp_base: root.join("m"),
            bridge,
            sandbox: None,
            cli_projects_dir: Some(root.join("projects")),
            turns: ChatTurnBook::new(),
            market: src_tauri::broker_link::BrokerMarketTools::unconnected(),
            portfolio: src_tauri::mcp_portfolio::CatalogPortfolio::default(),
            estimate_runs: src_tauri::estimate_flow::EstimateRunBook::new(),
            app_commands: Arc::default(),
        }
    }

    fn parts(setup: AiSetup) -> ProductAiParts {
        let clock = Arc::new(platform_macos::SystemClock::new().expect("시계"));
        let events = Arc::new(application::EventBusBuilder::default().build());
        let repositories = Arc::new(SqliteRepositories::new(SharedDatabase::new()));
        assemble_ai(setup, &clock, &events, &repositories).expect("조립")
    }

    fn spec(id: &str, input: RunInput, purpose: RunPurpose) -> RunSpec {
        RunSpec::new(
            AiRunId::try_new(id).expect("id"),
            input,
            ModelSelection::Default,
            ReasoningEffort::Default,
            purpose,
        )
    }

    async fn drain<S: AiEventStream>(stream: &mut S) -> Vec<AiEvent> {
        let mut events = Vec::new();
        while let Ok(Some(event)) = stream.next().await {
            events.push(event);
        }
        events
    }

    fn only_invocation(prepared: &PreparedFakeAiCli) -> InvocationRecord {
        let invocations = prepared.read_invocations().expect("호출 기록");
        assert_eq!(invocations.len(), 1_usize);
        invocations.into_iter().next().expect("호출 하나")
    }

    fn value_after<'a>(argv: &'a [String], flag: &str) -> Vec<&'a str> {
        argv.iter()
            .zip(argv.iter().skip(1))
            .filter(|(left, _right)| *left == flag)
            .map(|(_left, right)| right.as_str())
            .collect()
    }

    fn assert_common_isolation(argv: &[String]) {
        for flag in [
            "-p",
            "--restricted",
            "--disable-slash-commands",
            "--strict-mcp-config",
            "--no-session-persistence",
        ] {
            assert!(argv.iter().any(|arg| arg == flag), "{flag}");
        }
        assert_eq!(value_after(argv, "--permission-mode"), vec!["dontAsk"]);
        assert_eq!(value_after(argv, "--permission-prompts"), vec!["none"]);
        assert!(argv.iter().all(|arg| arg != "--resume"));
    }

    #[test]
    fn composed_chat_run_keeps_isolation_and_connects_through_a_per_run_server() {
        let root = TempRoot::new();
        let tools = analysis_tools();
        let prepared = PreparedFakeAiCli::prepare(
            &root.0,
            "fake-claude",
            &scenario(init_line(
                &tools,
                &json!([{"name": ANALYSIS_MCP_SERVER, "status": "connected"}]),
            )),
        )
        .expect("가짜 CLI");
        let composed = parts(setup(
            Some(prepared.executable_path().to_path_buf()),
            &root.0,
        ));
        let events = tauri::async_runtime::block_on(async {
            let mut stream = composed
                .ai
                .run(spec(
                    "chat-fin-d",
                    RunInput::Analysis(AnalysisPrompt::try_new("보유 종목").expect("prompt")),
                    RunPurpose::Chat,
                ))
                .await
                .expect("분석 실행");
            drain(&mut stream).await
        });
        assert_eq!(
            events.first(),
            Some(&AiEvent::IsolationChecked(IsolationCheck::Passed))
        );
        assert!(events.iter().any(is_text));
        assert_analysis_invocation(&only_invocation(&prepared), tools, &root.0);
        let leftover = std::fs::read_dir(root.0.join("m"))
            .expect("소켓 기반 폴더")
            .count();
        assert_eq!(leftover, 0_usize, "실행이 끝나면 실행별 소켓 폴더가 없다");
    }

    const fn is_text(event: &AiEvent) -> bool {
        match event {
            AiEvent::TextDelta(_) => true,
            AiEvent::IsolationChecked(_)
            | AiEvent::ToolCall { .. }
            | AiEvent::WebSearch { .. }
            | AiEvent::TokenUsage(_)
            | AiEvent::Quota(_)
            | AiEvent::RateLimited { .. }
            | AiEvent::ModelRerouted(_)
            | AiEvent::ActualModel(_)
            | AiEvent::McpUnavailable
            | AiEvent::Unknown(_) => false,
        }
    }

    fn assert_analysis_invocation(invocation: &InvocationRecord, tools: Vec<String>, root: &Path) {
        assert_common_isolation(&invocation.argv);
        assert_eq!(value_after(&invocation.argv, "--tools"), vec![""]);
        let allowed_at = invocation
            .argv
            .iter()
            .position(|arg| arg == "--allowedTools")
            .expect("--allowedTools");
        let allowed: Vec<String> = invocation
            .argv
            .iter()
            .skip(allowed_at.saturating_add(1))
            .take(tools.len())
            .cloned()
            .collect();
        let mut expected = tools;
        expected.sort();
        assert_eq!(allowed, expected);
        let mcp_config = value_after(&invocation.argv, "--mcp-config");
        assert_eq!(mcp_config.len(), 1_usize);
        assert!(
            mcp_config
                .iter()
                .all(|path| path.starts_with(root.join("w").to_str().expect("경로")))
        );
        assert_eq!(invocation.env_observation.mcp_token, EnvPresence::Present);
        assert_eq!(
            invocation.env_observation.anthropic_api_key,
            EnvPresence::Absent
        );
        assert_eq!(
            invocation.env_observation.disable_nonessential_traffic,
            NonessentialTrafficFlag::Disabled
        );
        assert_eq!(
            invocation
                .stdin_lines
                .first()
                .map(|line| line.contains("/usage")),
            Some(true)
        );
    }

    #[test]
    fn composed_collection_run_has_web_search_only_and_no_app_mcp() {
        let root = TempRoot::new();
        let prepared = PreparedFakeAiCli::prepare(
            &root.0,
            "fake-claude",
            &scenario(init_line(&[String::from("WebSearch")], &json!([]))),
        )
        .expect("가짜 CLI");
        let composed = parts(setup(
            Some(prepared.executable_path().to_path_buf()),
            &root.0,
        ));
        let events = tauri::async_runtime::block_on(async {
            let mut stream = composed
                .ai
                .run(spec(
                    "collect-fin-d",
                    RunInput::Collection(CollectionQuery::CodeTopics {
                        instruments: Vec::new(),
                        topics: Vec::new(),
                    }),
                    RunPurpose::WebCollection,
                ))
                .await
                .expect("수집 실행");
            drain(&mut stream).await
        });
        assert_eq!(
            events.first(),
            Some(&AiEvent::IsolationChecked(IsolationCheck::Passed))
        );
        let invocation = only_invocation(&prepared);
        assert_common_isolation(&invocation.argv);
        assert_eq!(value_after(&invocation.argv, "--tools"), vec!["WebSearch"]);
        assert_eq!(
            value_after(&invocation.argv, "--allowedTools"),
            vec!["WebSearch"]
        );
        assert_eq!(
            value_after(&invocation.argv, "--json-schema").len(),
            1_usize
        );
        assert_eq!(invocation.env_observation.mcp_token, EnvPresence::Absent);
        assert!(
            !root.0.join("m").exists(),
            "수집 실행은 앱 MCP를 열지 않는다"
        );
    }

    #[test]
    fn missing_claude_leaves_ai_unavailable_but_keeps_queue_and_jobs_working() {
        let root = TempRoot::new();
        let composed = parts(setup(None, &root.0));
        tauri::async_runtime::block_on(async {
            assert_eq!(
                composed
                    .ai
                    .run(spec(
                        "chat-missing",
                        RunInput::Analysis(AnalysisPrompt::try_new("x").expect("prompt")),
                        RunPurpose::Chat,
                    ))
                    .await
                    .err(),
                Some(InformationError::Unavailable(ResetTime::NotProvided))
            );
            let at = domain::Timestamp::from_parts(
                domain::UnixSeconds::new(1_790_000_000_i64),
                domain::Nanosecond::new(0_u32),
                domain::OffsetSeconds::new(0_i32),
            )
            .expect("시각");
            assert_eq!(
                scheduler::AiJobQueue::request_background_slot(
                    composed.jobs.as_ref(),
                    scheduler::ScheduledJobId::MorningBriefing,
                    at,
                )
                .await,
                Ok(scheduler::AiQueueAdmission::Admitted)
            );
            assert_eq!(
                scheduler::AiJobQueue::request_background_slot(
                    composed.jobs.as_ref(),
                    scheduler::ScheduledJobId::ClosingReview,
                    at,
                )
                .await,
                Ok(scheduler::AiQueueAdmission::PausedForChat),
                "예약 작업은 한 번에 하나"
            );
            assert_eq!(
                scheduler::AiJobQueue::release_background_slot(
                    composed.jobs.as_ref(),
                    scheduler::ScheduledJobId::MorningBriefing,
                    at,
                )
                .await,
                Ok(())
            );
            assert_eq!(
                scheduler::AiJobQueue::request_background_slot(
                    composed.jobs.as_ref(),
                    scheduler::ScheduledJobId::ClosingReview,
                    at,
                )
                .await,
                Ok(scheduler::AiQueueAdmission::Admitted)
            );
        });
    }

    #[test]
    fn alias_linker_matches_collected_titles_with_the_shared_stock_matcher() {
        use src_tauri::collected_links::TitleLinker;
        let samsung = domain::InstrumentId::try_new("005930").expect("종목");
        let aliases = [application::StockAlias {
            instrument: samsung.clone(),
            alias: application::AliasName::try_new("삼성전자").expect("약칭"),
        }];
        let title = |raw: &str| domain::UntrustedText::try_new(raw).expect("제목");
        assert_eq!(
            super::AliasTitleLinker.instruments_in(&title("삼성전자, 4분기 실적 발표"), &aliases),
            vec![samsung]
        );
        assert_eq!(
            super::AliasTitleLinker.instruments_in(&title("환율 하락"), &aliases),
            Vec::<domain::InstrumentId>::new()
        );
        assert_eq!(
            super::AliasTitleLinker.instruments_in(&title("삼성전자"), &[]),
            Vec::<domain::InstrumentId>::new()
        );
    }

    #[test]
    fn bridge_config_points_the_cli_at_the_bundled_bridge_with_a_token_reference_only() {
        let config = bridge_config(
            Path::new(BRIDGE),
            Path::new("/private/tmp/sc-mcp/r0123/m.sock"),
        )
        .expect("브리지 설정");
        let rendered: Value =
            serde_json::from_str(&config.render_mcp_json(None).expect("렌더")).expect("JSON");
        assert_eq!(
            rendered,
            json!({"mcpServers": {"stock": {
                "type": "stdio",
                "command": BRIDGE,
                "args": ["--socket", "/private/tmp/sc-mcp/r0123/m.sock"],
                "env": {"STOCK_MCP_TOKEN": "${STOCK_MCP_TOKEN}"}
            }}})
        );
    }
}

#[cfg(test)]
mod key_provision_tests {
    use application::SecretValue;
    use src_tauri::database::{DatabaseKeyProvision, DatabaseStatus, open_provisioned_database};
    use src_tauri::lifecycle::{DatabaseClosure, Lifecycle};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use testkit_ports::memory::MemoryReply;
    use testkit_ports::system_fakes::MemorySecretStore;

    const FAKE_KEY: [u8; 32] = *b"fake-db-key-9c41e7-never-on-disk";

    fn clock() -> Arc<testkit_ports::SteppedClock> {
        Arc::new(testkit_ports::SteppedClock::new(
            broker_toss::TossTimestamp::try_from("2026-11-25T00:00:00Z")
                .expect("clock")
                .into_domain(),
        ))
    }

    fn provision(count: Arc<AtomicUsize>) -> DatabaseKeyProvision {
        DatabaseKeyProvision(Box::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
            Ok(SecretValue::new(FAKE_KEY.to_vec()))
        }))
    }

    async fn launch(
        secrets: &MemorySecretStore,
        count: &Arc<AtomicUsize>,
        path: &std::path::Path,
    ) -> DatabaseStatus {
        let state = open_provisioned_database(
            secrets,
            &provision(Arc::clone(count)),
            Arc::new(super::database_factory(clock())),
            store_sqlite::DatabasePath::new(path.to_path_buf()),
        )
        .await;
        let status = state.status();
        let lifecycle = Lifecycle::new(tauri::async_runtime::spawn(std::future::pending()), state);
        lifecycle.shutdown().await;
        let guard = lifecycle.outcome().lock().await;
        match &guard.as_ref().expect("종료 결과").database {
            Ok(DatabaseClosure::Closed(_receipt)) => {}
            Ok(DatabaseClosure::NotOpened) => panic!("열린 DB의 명시적 종료 필요"),
            Err(error) => panic!("종료 실패: {error:?}"),
        }
        status
    }

    fn contains(haystack: &[u8], needle: &[u8]) -> bool {
        (0..=haystack.len().saturating_sub(needle.len()))
            .any(|start| haystack.get(start..start.saturating_add(needle.len())) == Some(needle))
    }

    #[test]
    fn first_launch_creates_the_key_and_the_next_launch_reopens_without_key_bytes_on_disk() {
        let directory = std::path::PathBuf::from("../../../target/fin-c")
            .join(format!("product-key-{}", std::process::id()));
        let path = directory.join("data").join("stock-copilot.db");
        let secrets = MemorySecretStore::default();
        for _ in 0..4_usize {
            secrets.script_load().push(MemoryReply::Memory);
        }
        secrets.script_store().push(MemoryReply::Memory);
        let count = Arc::new(AtomicUsize::new(0));
        tauri::async_runtime::block_on(async {
            assert_eq!(launch(&secrets, &count, &path).await, DatabaseStatus::Ready);
            assert_eq!(launch(&secrets, &count, &path).await, DatabaseStatus::Ready);
        });
        assert_eq!(count.load(Ordering::SeqCst), 1, "키는 첫 실행에만 만든다");
        let hex: Vec<u8> = FAKE_KEY
            .iter()
            .flat_map(|byte| format!("{byte:02x}").into_bytes())
            .collect();
        let mut scanned = 0_usize;
        for entry in std::fs::read_dir(path.parent().expect("폴더")).expect("목록") {
            let bytes = std::fs::read(entry.expect("항목").path()).expect("파일");
            assert!(!contains(&bytes, &FAKE_KEY), "원시 키가 파일에 있음");
            assert!(!contains(&bytes, &hex), "16진 키가 파일에 있음");
            scanned = scanned.saturating_add(1);
        }
        assert!(scanned >= 1, "DB 파일을 검사함");
        std::fs::remove_dir_all(directory).expect("정리");
    }

    #[test]
    fn product_secrets_use_the_development_keychain_profile_outside_tauri_build() {
        assert_eq!(
            super::product_secrets().profile(),
            &secrets_keychain::KeychainProfile::development()
        );
    }
}

#[cfg(test)]
mod collector_store_tests {
    use application::{
        AiReadPolicy, CollectedEntry, CollectedObservation, ConditionalGet, DataAvailability,
        FeedCursor, FeedPosition, FeedSource, InformationError, NewsFeed, NewsMetadata,
        PublicationTime, Retention, RetryDelay, SecretValue, SourceState, SourceStatusRepository,
        SystemFailure, SystemPort, SystemPortError, UserAgentRequirement,
    };
    use domain::{DataSource, NewsItem, NewsSource, NormalizedUrl, UntrustedText};
    use src_tauri::platform::collector::{AppFeedRunner, FeedRunner};
    use src_tauri::platform::notifier::{FilteredNotifier, NotificationPreferences};
    use src_tauri::platform::system_notification::SystemNotificationDelivery;
    use std::sync::{Arc, RwLock};
    use store_sqlite::{SharedDatabase, SqliteRepositories};

    type Items = DataAvailability<(Vec<CollectedObservation>, FeedCursor)>;

    struct CountingFeed {
        calls: Arc<RwLock<Vec<FeedCursor>>>,
        reply: RwLock<Option<Items>>,
    }

    impl NewsFeed for CountingFeed {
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
            since: FeedCursor,
        ) -> impl Future<Output = Result<Items, InformationError>> + Send {
            self.calls.write().expect("잠금").push(since);
            let reply = self.reply.write().expect("잠금").take();
            std::future::ready(Ok(reply.unwrap_or(DataAvailability::NoData)))
        }
    }

    fn position(value: &str) -> FeedCursor {
        FeedCursor::Continue(FeedPosition::new(
            UntrustedText::try_new(value).expect("텍스트"),
        ))
    }

    fn one_article_feed(calls: &Arc<RwLock<Vec<FeedCursor>>>) -> CountingFeed {
        let collected_at = broker_toss::TossTimestamp::try_from("2026-11-25T00:00:00Z")
            .expect("clock")
            .into_domain();
        let item = NewsItem::new(
            NewsSource::Yonhap,
            NormalizedUrl::try_new("https://example.com/fin-e").expect("주소"),
            UntrustedText::try_new("수집 기사").expect("제목"),
            None,
        );
        CountingFeed {
            calls: Arc::clone(calls),
            reply: RwLock::new(Some(DataAvailability::Available((
                vec![CollectedObservation::new(
                    CollectedEntry::News(item),
                    PublicationTime::NotProvided,
                    collected_at,
                )],
                position("next"),
            )))),
        }
    }

    type Ports = src_tauri::ports::Ports<super::AppPortTypes>;

    fn mock_app(repositories: &Arc<SqliteRepositories>) -> tauri::App<tauri::test::MockRuntime> {
        let clock = Arc::new(platform_macos::SystemClock::new().expect("시계"));
        let notifier = Arc::new(FilteredNotifier::new(
            SystemNotificationDelivery::<tauri::Wry>::new(Arc::default()),
            NotificationPreferences::default(),
        ));
        let events = Arc::new(application::EventBusBuilder::default().build());
        let ai = super::ai_composition_tests::without_claude(&clock, &events, repositories);
        let toss = super::product_toss(&clock, &events, repositories).expect("토스 조립");
        let ports: Ports =
            super::product_ports(repositories, (notifier, &toss), &clock, events, ai);
        tauri::test::mock_builder()
            .manage(ports)
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("앱")
    }

    #[test]
    fn startup_restore_selects_the_last_synced_account_before_toss_answers() {
        let shared = SharedDatabase::new();
        let repositories = Arc::new(SqliteRepositories::new(shared.clone()));
        let directory = std::path::PathBuf::from("../../../target/fin-hold")
            .join(format!("restore-{}", std::process::id()));
        let system = platform_macos::SystemClock::new().expect("시계");
        let observed = broker_toss::TossTimestamp::try_from("2026-11-25T07:00:00Z")
            .expect("clock")
            .into_domain();
        tauri::async_runtime::block_on(async {
            let path = store_sqlite::DatabasePath::new(directory.join("store.db"));
            src_tauri::database::prepare_directory(&path).expect("폴더");
            let database =
                store_sqlite::Database::open(&path, &SecretValue::new(vec![61; 32]), &system)
                    .expect("열기");
            assert!(shared.install(database).await.is_none());
            let guard = shared.read().await;
            let _written = store_sqlite::HoldingsStore::new(guard.as_ref().expect("열림"))
                .record_holdings(store_sqlite::HoldingsSnapshot {
                    account: domain::AccountId::new(413),
                    observed_at: observed,
                    holdings: Vec::new(),
                })
                .await
                .expect("스냅샷");
        });
        let clock = Arc::new(system);
        let notifier = Arc::new(FilteredNotifier::new(
            SystemNotificationDelivery::<tauri::Wry>::new(Arc::default()),
            NotificationPreferences::default(),
        ));
        let events = Arc::new(application::EventBusBuilder::default().build());
        let ai = super::ai_composition_tests::without_claude(&clock, &events, &repositories);
        let toss = super::product_toss(&clock, &events, &repositories).expect("토스 조립");
        let ports: Ports =
            super::product_ports(&repositories, (notifier, &toss), &clock, events, ai);
        let accounts = ports.saved_accounts.clone();
        let app = tauri::test::mock_builder()
            .manage(ports)
            .manage(Arc::clone(&repositories))
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("앱");
        tauri::async_runtime::block_on(super::restore_saved_holdings(app.handle()));
        assert_eq!(accounts.current(), vec![domain::AccountId::new(413)]);
        let _closed = tauri::async_runtime::block_on(shared.close());
        let _cleaned = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn app_runner_stores_collected_news_and_source_status_only_once_the_database_is_open() {
        let shared = SharedDatabase::new();
        let repositories = Arc::new(SqliteRepositories::new(shared.clone()));
        let app = mock_app(&repositories);
        let calls = Arc::new(RwLock::new(Vec::new()));
        let runner =
            AppFeedRunner::<tauri::test::MockRuntime, super::AppPortTypes, CountingFeed>::new(
                app.handle().clone(),
                repositories.as_ref().clone(),
                one_article_feed(&calls),
            );
        let directory = std::path::PathBuf::from("../../../target/fin-e")
            .join(format!("collector-{}", std::process::id()));
        tauri::async_runtime::block_on(async {
            assert_eq!(
                runner.collect(FeedCursor::Start).await,
                Err(SystemPortError::new(
                    SystemPort::Repository,
                    SystemFailure::Unavailable(RetryDelay::Unknown)
                ))
            );
            assert_eq!(*calls.read().expect("잠금"), Vec::<FeedCursor>::new());
            let path = store_sqlite::DatabasePath::new(directory.join("store.db"));
            src_tauri::database::prepare_directory(&path).expect("폴더");
            let clock = platform_macos::SystemClock::new().expect("시계");
            let database =
                store_sqlite::Database::open(&path, &SecretValue::new(vec![83; 32]), &clock)
                    .expect("열기");
            assert!(shared.install(database).await.is_none());
            let collected = runner.collect(FeedCursor::Start).await.expect("수집");
            assert_eq!(collected.cursor, position("next"));
            assert_eq!(*collected.news.as_u32(), 1);
            let status = repositories
                .find(DataSource::Yonhap)
                .await
                .expect("상태")
                .expect("기록");
            assert_eq!(status.state(), SourceState::Healthy);
            let _closed = shared.close().await;
        });
        std::fs::remove_dir_all(directory).expect("정리");
    }

    #[test]
    fn app_runner_records_collection_time_so_news_tools_can_read_the_item() {
        use application::{CollectedItemReads, CollectedKind};
        let shared = SharedDatabase::new();
        let repositories = Arc::new(SqliteRepositories::new(shared.clone()));
        let app = mock_app(&repositories);
        let calls = Arc::new(RwLock::new(Vec::new()));
        let runner =
            AppFeedRunner::<tauri::test::MockRuntime, super::AppPortTypes, CountingFeed>::new(
                app.handle().clone(),
                repositories.as_ref().clone(),
                one_article_feed(&calls),
            );
        let directory = std::path::PathBuf::from("../../../target/fin-d")
            .join(format!("collector-times-{}", std::process::id()));
        tauri::async_runtime::block_on(async {
            let path = store_sqlite::DatabasePath::new(directory.join("store.db"));
            src_tauri::database::prepare_directory(&path).expect("폴더");
            let clock = platform_macos::SystemClock::new().expect("시계");
            let database =
                store_sqlite::Database::open(&path, &SecretValue::new(vec![83; 32]), &clock)
                    .expect("열기");
            assert!(shared.install(database).await.is_none());
            let _collected = runner.collect(FeedCursor::Start).await.expect("수집");
            let collected_at = broker_toss::TossTimestamp::try_from("2026-11-25T00:00:00Z")
                .expect("clock")
                .into_domain();
            let items = repositories
                .collected_since(CollectedKind::News, collected_at)
                .await
                .expect("조회");
            assert_eq!(items.len(), 1_usize);
            let item = items.first().expect("항목");
            assert_eq!(item.collected_at, collected_at);
            assert_eq!(item.published_at, PublicationTime::NotProvided);
            let _closed = shared.close().await;
        });
        std::fs::remove_dir_all(directory).expect("정리");
    }

    #[test]
    fn daily_valuation_without_market_calendar_fails_without_recording_and_skips_backfill() {
        use scheduler::{DailyValuationPort, JobError};
        use src_tauri::platform::scheduled_ports::AppStoredJobs;
        let repositories = Arc::new(SqliteRepositories::new(SharedDatabase::new()));
        let app = mock_app(&repositories);
        let jobs = AppStoredJobs::<tauri::test::MockRuntime, super::AppPortTypes>::new(
            app.handle().clone(),
            repositories.as_ref().clone(),
        );
        let now = broker_toss::TossTimestamp::try_from("2026-11-25T07:00:00Z")
            .expect("clock")
            .into_domain();
        tauri::async_runtime::block_on(async {
            assert_eq!(
                jobs.record_today(now).await,
                Err(JobError::PortUnavailable(String::from("market-calendar")))
            );
            assert_eq!(jobs.missing_days(now).await, Ok(Vec::new()));
        });
    }
}

#[cfg(test)]
mod briefing_assembly_tests {
    use application::{AiEvent, BriefingOutcome, BriefingRepository, IsolationCheck, SecretValue};
    use domain::UntrustedText;
    use scheduler::{
        AiJobQueue, AiQueueAdmission, AiQueueError, JobRegistry, JobRunOutcome, ScheduledJobId,
        Scheduler,
    };
    use src_tauri::database::DatabaseFactory;
    use src_tauri::platform::scheduling::register_stored_jobs;
    use src_tauri::ports::{PortTypes, Ports};
    use src_tauri::unavailable::{Unavailable, UnavailableFeed};
    use std::sync::Arc;
    use store_sqlite::{SharedDatabase, SqliteRepositories};
    use testkit_ports::chat_fakes::{ScriptedAiEventStream, ScriptedAiProvider};

    #[derive(Debug, Default)]
    struct AdmittingQueue;

    impl AiJobQueue for AdmittingQueue {
        fn request_background_slot(
            &self,
            _job: ScheduledJobId,
            _now: domain::Timestamp,
        ) -> impl Future<Output = Result<AiQueueAdmission, AiQueueError>> + Send {
            std::future::ready(Ok(AiQueueAdmission::Admitted))
        }
        fn release_background_slot(
            &self,
            _job: ScheduledJobId,
            _now: domain::Timestamp,
        ) -> impl Future<Output = Result<(), AiQueueError>> + Send {
            std::future::ready(Ok(()))
        }
    }

    #[derive(Debug)]
    struct AssemblyPorts;
    impl PortTypes for AssemblyPorts {
        type BrokerRead = testkit_ports::scripted::ScriptedBrokerRead;
        type MarketInfo = Unavailable;
        type MacroSeries = Unavailable;
        type NewsFeed = UnavailableFeed;
        type Fundamentals = Unavailable;
        type AiProvider = ScriptedAiProvider;
        type ChatRepository = testkit_ports::chat_fakes::MemoryChatRepository;
        type ChatRunLedger = testkit_ports::chat_fakes::MemoryChatRunLedger;
        type ChatQueuePort = testkit_ports::chat_fakes::ScriptedChatQueue;
        type WarmChatRuntime = testkit_ports::chat_fakes::ScriptedWarmChatRuntime;
        type AiJobQueue = AdmittingQueue;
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

    fn utc(text: &str) -> domain::Timestamp {
        broker_toss::TossTimestamp::try_from(text)
            .expect("clock")
            .into_domain()
    }

    fn ports(
        provider: Arc<ScriptedAiProvider>,
        clock: Arc<testkit_ports::SteppedClock>,
        events: application::EventBus,
    ) -> Ports<AssemblyPorts> {
        Ports {
            broker_read: Arc::new(testkit_ports::scripted::ScriptedBrokerRead::default()),
            market_info: Arc::new(Unavailable),
            macro_series: Arc::new(Unavailable),
            news_feeds: Vec::new(),
            fundamentals: Arc::new(Unavailable),
            ai_provider: provider,
            chat_repository: Arc::new(testkit_ports::chat_fakes::MemoryChatRepository::default()),
            chat_ledger: Arc::new(testkit_ports::chat_fakes::MemoryChatRunLedger::default()),
            chat_queue: Arc::new(testkit_ports::chat_fakes::ScriptedChatQueue::default()),
            warm_chat: Arc::new(testkit_ports::chat_fakes::ScriptedWarmChatRuntime::default()),
            ai_jobs: Arc::new(AdmittingQueue),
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
            events: Arc::new(events),
            saved_accounts: src_tauri::broker_link::AccountSlot::default(),
            database: Arc::new(DatabaseFactory(Box::new(|_path, _key| {
                Err(application::SystemPortError::new(
                    application::SystemPort::Repository,
                    application::SystemFailure::InvalidData,
                ))
            }))),
        }
    }

    fn assert_morning_executed(report: &scheduler::TickReport) {
        let morning = report
            .records
            .iter()
            .find(|record| record.id == ScheduledJobId::MorningBriefing)
            .expect("아침 브리핑 실행");
        match &morning.outcome {
            JobRunOutcome::Executed(_) => {}
            other @ (JobRunOutcome::SkippedMissedWindow
            | JobRunOutcome::DeferredByAiQueue { .. }
            | JobRunOutcome::Failed(_)) => panic!("실행되지 않음: {other:?}"),
        }
    }

    fn mock_app(
        provider: &Arc<ScriptedAiProvider>,
        clock: &Arc<testkit_ports::SteppedClock>,
        events: application::EventBus,
    ) -> tauri::App<tauri::test::MockRuntime> {
        tauri::test::mock_builder()
            .manage(ports(Arc::clone(provider), Arc::clone(clock), events))
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("앱")
    }

    fn registry(
        app: &tauri::App<tauri::test::MockRuntime>,
        repositories: &SqliteRepositories,
        inbox: Arc<scheduler::IntradayWatchInbox>,
    ) -> JobRegistry {
        let mut registry = JobRegistry::new();
        register_stored_jobs::<tauri::test::MockRuntime, AssemblyPorts>(
            &mut registry,
            app.handle(),
            repositories,
            None,
            inbox,
        )
        .expect("등록");
        registry
    }

    #[test]
    fn admitted_morning_briefing_runs_through_the_scheduler_and_is_stored() {
        let provider = Arc::new(ScriptedAiProvider::default());
        provider
            .script_run()
            .push(Ok(ScriptedAiEventStream::from_events(vec![
                AiEvent::IsolationChecked(IsolationCheck::Passed),
                AiEvent::TextDelta(UntrustedText::try_new(r#"{"instruments":[]}"#).expect("text")),
            ])));
        let clock = Arc::new(testkit_ports::SteppedClock::new(utc(
            "2026-11-24T23:19:30Z",
        )));
        let shared = SharedDatabase::new();
        let repositories = SqliteRepositories::new(shared.clone());
        let app = mock_app(
            &provider,
            &clock,
            application::EventBusBuilder::default().build(),
        );
        let registry = registry(
            &app,
            &repositories,
            Arc::new(scheduler::IntradayWatchInbox::new()),
        );
        let scheduler =
            Scheduler::new(Arc::clone(&clock), Arc::new(AdmittingQueue), registry).expect("일정");
        let directory = std::path::PathBuf::from("../../../target/fin-e")
            .join(format!("briefing-assembly-{}", std::process::id()));
        tauri::async_runtime::block_on(async {
            let path = store_sqlite::DatabasePath::new(directory.join("store.db"));
            src_tauri::database::prepare_directory(&path).expect("폴더");
            let database = store_sqlite::Database::open(
                &path,
                &SecretValue::new(vec![83; 32]),
                clock.as_ref(),
            )
            .expect("열기");
            assert!(shared.install(database).await.is_none());
            let _startup = scheduler.tick_once().await;
            clock
                .advance_to(utc("2026-11-24T23:20:05Z"))
                .expect("08:20 KST");
            let report = scheduler.tick_once().await;
            assert_morning_executed(&report);
            let saved = application::StructuredBriefingRepository::recent_structured(&repositories)
                .await
                .expect("조회");
            let latest = saved.first().expect("기록");
            assert_eq!(latest.id.kind(), domain::BriefingKind::Morning);
            assert_eq!(latest.entries, Vec::new());
            assert_eq!(repositories.recent().await.expect("실패 기록"), Vec::new());
            let _closed = shared.close().await;
        });
        std::fs::remove_dir_all(directory).expect("정리");
    }

    struct MorningRun {
        report: scheduler::TickReport,
        structured: Vec<application::StructuredBriefing>,
        written: Vec<application::BriefingRecord>,
        calls: Vec<testkit_ports::chat_fakes::AiProviderCall>,
    }

    fn morning_run(tag: &str, replies: &[&str]) -> MorningRun {
        let provider = Arc::new(ScriptedAiProvider::default());
        for reply in replies {
            provider
                .script_run()
                .push(Ok(ScriptedAiEventStream::from_events(vec![
                    AiEvent::IsolationChecked(IsolationCheck::Passed),
                    AiEvent::TextDelta(UntrustedText::try_new(reply).expect("text")),
                ])));
        }
        let clock = Arc::new(testkit_ports::SteppedClock::new(utc(
            "2026-11-24T23:19:30Z",
        )));
        let shared = SharedDatabase::new();
        let repositories = SqliteRepositories::new(shared.clone());
        let bus = application::EventBusBuilder::default().build();
        let app = mock_app(&provider, &clock, bus);
        let inbox = Arc::new(scheduler::IntradayWatchInbox::new());
        let jobs = registry(&app, &repositories, inbox);
        let scheduler =
            Scheduler::new(Arc::clone(&clock), Arc::new(AdmittingQueue), jobs).expect("일정");
        let directory = std::path::PathBuf::from("../../../target/fin-e")
            .join(format!("briefing-assembly-{tag}-{}", std::process::id()));
        let run = tauri::async_runtime::block_on(async {
            let path = store_sqlite::DatabasePath::new(directory.join("store.db"));
            src_tauri::database::prepare_directory(&path).expect("폴더");
            let key = SecretValue::new(vec![83; 32]);
            let database = store_sqlite::Database::open(&path, &key, clock.as_ref()).expect("열기");
            assert!(shared.install(database).await.is_none());
            let _startup = scheduler.tick_once().await;
            clock
                .advance_to(utc("2026-11-24T23:20:05Z"))
                .expect("08:20 KST");
            let report = scheduler.tick_once().await;
            let structured =
                application::StructuredBriefingRepository::recent_structured(&repositories)
                    .await
                    .expect("조회");
            let written = repositories.recent().await.expect("실패 기록");
            let _closed = shared.close().await;
            MorningRun {
                report,
                structured,
                written,
                calls: provider.calls(),
            }
        });
        std::fs::remove_dir_all(directory).expect("정리");
        run
    }

    fn reply_shapes(
        calls: &[testkit_ports::chat_fakes::AiProviderCall],
    ) -> Vec<application::ReplyShape> {
        use testkit_ports::chat_fakes::AiProviderCall;
        calls
            .iter()
            .filter_map(|call| match call {
                AiProviderCall::Run(spec) => Some(spec.reply_shape()),
                AiProviderCall::Resume { .. }
                | AiProviderCall::Usage
                | AiProviderCall::Interrupt(_)
                | AiProviderCall::VerifyIsolation(_) => None,
            })
            .collect()
    }

    #[test]
    fn a_reply_off_the_format_is_asked_again_then_stored_as_failed_and_fails_the_job() {
        let run = morning_run("format", &["오늘 시장은 조용했다", "# 아침 브리핑"]);
        let morning = run
            .report
            .records
            .iter()
            .find(|record| record.id == ScheduledJobId::MorningBriefing)
            .expect("아침 브리핑 실행");
        assert_eq!(
            morning.outcome,
            JobRunOutcome::Failed(scheduler::JobError::ExecutionFailed(String::from(
                "briefing_failed"
            )))
        );
        assert_eq!(run.structured, Vec::new());
        assert_eq!(run.written.len(), 1);
        assert_eq!(run.written[0].id.kind(), domain::BriefingKind::Morning);
        assert_eq!(
            run.written[0].outcome,
            BriefingOutcome::Failed(application::BriefingFailure::FormatRejected)
        );
        assert_eq!(
            reply_shapes(&run.calls),
            vec![application::ReplyShape::BriefingDigest; 2]
        );
    }

    #[test]
    fn a_reply_fixed_on_the_second_ask_is_stored_with_the_account_notice() {
        let run = morning_run("retry", &["형식이 아닌 글", r#"{"instruments":[]}"#]);
        assert_morning_executed(&run.report);
        assert_eq!(run.written, Vec::new());
        assert_eq!(run.structured.len(), 1);
        assert_eq!(
            run.structured[0].account,
            application::AccountNotice::NotConnected
        );
        assert_eq!(
            run.structured[0].market_figures,
            application::MarketFigures::Unavailable
        );
        assert_eq!(reply_shapes(&run.calls).len(), 2);
    }

    #[test]
    fn the_product_claude_config_carries_the_briefing_reply_schema() {
        let config = ai_claude_code::ClaudeCodeConfig::new(
            std::path::PathBuf::from("/nonexistent/claude"),
            std::path::PathBuf::from("/nonexistent/work"),
            String::from(crate::ANALYSIS_MCP_SERVER),
            std::collections::BTreeSet::new(),
            std::collections::BTreeSet::new(),
        )
        .expect("설정");
        assert_eq!(config.briefing_json_schema(), None);
        assert_eq!(
            crate::with_reply_schemas(config).briefing_json_schema(),
            Some(src_tauri::platform::briefing_reply::BRIEFING_REPLY_JSON_SCHEMA)
        );
    }

    #[test]
    fn price_move_event_wakes_the_intraday_watch_job_and_starts_one_monitoring_run() {
        use application::{AiEvent, RunPurpose};
        use src_tauri::platform::intraday::{BridgedIntradayWatch, IntradayWatchSlot};
        use testkit_ports::chat_fakes::AiProviderCall;
        let provider = Arc::new(ScriptedAiProvider::default());
        provider
            .script_run()
            .push(Ok(ScriptedAiEventStream::from_events(vec![
                AiEvent::IsolationChecked(IsolationCheck::Passed),
            ])));
        let clock = Arc::new(testkit_ports::SteppedClock::new(utc(
            "2026-11-25T01:00:00Z",
        )));
        let slot = Arc::new(IntradayWatchSlot::new());
        let mut bus = application::EventBusBuilder::default();
        bus.subscribe(
            IntradayWatchSlot::subscribed_kinds(),
            BridgedIntradayWatch(Arc::clone(&slot)),
        );
        let app = mock_app(&provider, &clock, bus.build());
        let inbox = Arc::new(scheduler::IntradayWatchInbox::new());
        let registry = registry(
            &app,
            &SqliteRepositories::new(SharedDatabase::new()),
            Arc::clone(&inbox),
        );
        let scheduler =
            Scheduler::new(Arc::clone(&clock), Arc::new(AdmittingQueue), registry).expect("일정");
        slot.bind(scheduler::IntradayWatchSubscriber::new(
            inbox,
            scheduler.triggers(),
        ));
        let ports = tauri::Manager::state::<Ports<AssemblyPorts>>(&app);
        let _delivery = ports.events.publish(domain::DomainEvent::PriceMoved(
            domain::InstrumentId::try_new("005930").expect("종목"),
        ));
        tauri::async_runtime::block_on(async {
            let report = scheduler.tick_once().await;
            let watch = report
                .records
                .iter()
                .find(|record| record.id == ScheduledJobId::IntradayWatch)
                .expect("장중 감시 실행");
            assert!(matches_executed(&watch.outcome), "{:?}", watch.outcome);
        });
        let purposes: Vec<RunPurpose> = provider
            .calls()
            .iter()
            .filter_map(|call| match call {
                AiProviderCall::Run(spec) => Some(spec.purpose()),
                AiProviderCall::Resume { .. }
                | AiProviderCall::Usage
                | AiProviderCall::Interrupt(_)
                | AiProviderCall::VerifyIsolation(_) => None,
            })
            .collect();
        assert_eq!(purposes, vec![RunPurpose::IntradayMonitoring]);
    }

    fn matches_executed(outcome: &JobRunOutcome) -> bool {
        match outcome {
            JobRunOutcome::Executed(_) => true,
            JobRunOutcome::SkippedMissedWindow
            | JobRunOutcome::DeferredByAiQueue { .. }
            | JobRunOutcome::Failed(_) => false,
        }
    }

    fn settings_control(
        app: &tauri::App<tauri::test::MockRuntime>,
        clock: &Arc<testkit_ports::SteppedClock>,
        store: &Arc<SqliteRepositories>,
    ) -> src_tauri::platform::job_settings::SettingsControl<
        testkit_ports::SteppedClock,
        AdmittingQueue,
        SqliteRepositories,
    > {
        use src_tauri::platform::job_settings::{AppJobSchedules, SettingsControl};
        let scheduler = Arc::new(
            Scheduler::new(
                Arc::clone(clock),
                Arc::new(AdmittingQueue),
                registry(
                    app,
                    store.as_ref(),
                    Arc::new(scheduler::IntradayWatchInbox::new()),
                ),
            )
            .expect("일정"),
        );
        SettingsControl::new(
            scheduler::ScheduleSettings::new(
                scheduler,
                Arc::new(AppJobSchedules::new(Arc::clone(store))),
                application::EventBusBuilder::default().build(),
            ),
            Arc::clone(store),
        )
    }

    async fn install_database(
        shared: &SharedDatabase,
        directory: &std::path::Path,
        clock: &testkit_ports::SteppedClock,
    ) {
        let path = store_sqlite::DatabasePath::new(directory.join("store.db"));
        src_tauri::database::prepare_directory(&path).expect("폴더");
        let database = store_sqlite::Database::open(&path, &SecretValue::new(vec![83; 32]), clock)
            .expect("열기");
        assert!(shared.install(database).await.is_none());
    }

    async fn record_one_skip(store: &Arc<SqliteRepositories>) {
        use scheduler::JobRecordSink;
        use src_tauri::platform::job_settings::job_record_queue;
        let writer = {
            let (sink, writer) = job_record_queue(Arc::clone(store));
            sink.record(&scheduler::JobExecutionRecord {
                id: ScheduledJobId::MorningBriefing,
                scheduled_for: utc("2026-11-24T22:45:00Z"),
                evaluated_at: utc("2026-11-24T22:45:01Z"),
                outcome: JobRunOutcome::SkippedMissedWindow,
            });
            writer
        };
        writer.await.expect("기록 완료");
    }

    #[test]
    fn saved_schedule_change_is_restored_after_restart_and_job_runs_are_persisted() {
        use scheduler::{JobEnablement, JobScheduleChange, KstTimeOfDay};
        use src_tauri::platform::job_settings::ScheduleControl;
        let provider = Arc::new(ScriptedAiProvider::default());
        let clock = Arc::new(testkit_ports::SteppedClock::new(utc(
            "2026-11-24T20:00:00Z",
        )));
        let shared = SharedDatabase::new();
        let store = Arc::new(SqliteRepositories::new(shared.clone()));
        let app = mock_app(
            &provider,
            &clock,
            application::EventBusBuilder::default().build(),
        );
        let directory = std::path::PathBuf::from("../../../target/fin-e")
            .join(format!("job-settings-{}", std::process::id()));
        tauri::async_runtime::block_on(async {
            install_database(&shared, &directory, clock.as_ref()).await;
            let first = settings_control(&app, &clock, &store);
            let changed = first
                .change(JobScheduleChange {
                    id: ScheduledJobId::MorningBriefing,
                    enabled: JobEnablement::Disabled,
                    time: Some(KstTimeOfDay::try_new(7, 45).expect("시각")),
                })
                .await
                .expect("변경");
            assert_eq!(changed.config.enabled, JobEnablement::Disabled);
            let restarted = settings_control(&app, &clock, &store);
            let report = restarted.restore().await.expect("복원");
            assert_eq!(report.applied, vec![ScheduledJobId::MorningBriefing]);
            let morning = restarted
                .configurable_jobs()
                .await
                .into_iter()
                .find(|job| job.id == ScheduledJobId::MorningBriefing)
                .expect("아침 브리핑");
            assert_eq!(morning.config.enabled, JobEnablement::Disabled);
            assert_eq!(
                morning.config.schedule,
                scheduler::ScheduleRule::DailyKst(KstTimeOfDay::try_new(7, 45).expect("시각"))
            );
            record_one_skip(&store).await;
            let runs = restarted
                .recent_runs(ScheduledJobId::MorningBriefing)
                .await
                .expect("기록 조회");
            assert_eq!(runs.len(), 1);
            assert_eq!(
                runs[0].result,
                application::JobRunResult::SkippedMissedWindow
            );
            let _closed = shared.close().await;
        });
        std::fs::remove_dir_all(directory).expect("정리");
    }
}

#[cfg(test)]
mod toss_assembly_tests {
    use application::SecretValue;
    use src_tauri::broker_link::{AccountSelector, AccountSlot};
    use src_tauri::toss_link::{TossConnectionState, TossKeys, TossLink, TossLinkBackend};
    use std::sync::Arc;
    use testkit::ScriptedHttpServer;
    use testkit_ports::memory::MemoryReply;
    use testkit_ports::system_fakes::MemorySecretStore;

    const ID_SENTINEL: &str = "client-id-sentinel-7f3a";
    const SECRET_SENTINEL: &str = "client-secret-sentinel-91bc";

    fn http(status: &str, body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    fn token_ok() -> Vec<u8> {
        http(
            "200 OK",
            r#"{"access_token":"fake-access-token","token_type":"Bearer","expires_in":3600}"#,
        )
    }

    fn access_denied() -> Vec<u8> {
        http("403 Forbidden", r#"{"error":"access_denied"}"#)
    }

    fn accounts() -> Vec<u8> {
        http(
            "200 OK",
            r#"{"result":[{"accountNo":"00000000419","accountSeq":27,"accountType":"PENSION_SAVINGS"},{"accountNo":"00000000731","accountSeq":413,"accountType":"BROKERAGE"}]}"#,
        )
    }

    fn keys() -> TossKeys {
        TossKeys::new(
            SecretValue::new(ID_SENTINEL.as_bytes().to_vec()),
            SecretValue::new(SECRET_SENTINEL.as_bytes().to_vec()),
        )
    }

    fn memory_secrets() -> Arc<MemorySecretStore> {
        let secrets = Arc::new(MemorySecretStore::default());
        for _ in 0_u8..24_u8 {
            secrets.script_load().push(MemoryReply::Memory);
            secrets.script_store().push(MemoryReply::Memory);
        }
        secrets
    }

    #[test]
    fn pasted_keys_reach_fake_toss_then_ip_retry_connects_and_selects_the_brokerage_account() {
        let server =
            ScriptedHttpServer::start(vec![access_denied(), token_ok(), accounts(), accounts()])
                .expect("가짜 토스");
        let secrets = memory_secrets();
        let clock = Arc::new(platform_macos::SystemClock::new().expect("시계"));
        let events = Arc::new(application::EventBus::default());
        let broker = Arc::new(
            super::live_toss_read(
                &broker_toss::TossEndpoint::local(server.port()).expect("주소"),
                Arc::clone(&secrets),
                Arc::clone(&clock),
                Arc::clone(&events),
            )
            .expect("어댑터"),
        );
        let slot = AccountSlot::default();
        let link = TossLink::new(
            Arc::clone(&secrets),
            Arc::new(super::LiveProbe(Arc::clone(&broker))),
            Arc::new(AccountSelector::new(
                Arc::clone(&broker),
                slot.clone(),
                events,
            )),
            clock,
        );
        tauri::async_runtime::block_on(async {
            assert_eq!(
                link.submit(keys()).await,
                Ok(TossConnectionState::IpNotAllowed)
            );
            assert_eq!(slot.current(), Vec::new());
            assert_eq!(
                link.submit(keys()).await,
                Ok(TossConnectionState::Connected)
            );
            assert_eq!(slot.current(), vec![domain::AccountId::new(413)]);
            assert_eq!(link.check().await, Ok(TossConnectionState::Connected));
        });
        let requests = String::from_utf8(server.finish().expect("요청")).expect("UTF-8");
        assert_eq!(requests.matches("grant_type=client_credentials").count(), 2);
        assert_eq!(requests.matches("GET /api/v1/accounts").count(), 2);
        assert!(requests.contains(ID_SENTINEL));
        assert!(requests.contains(SECRET_SENTINEL));
        assert!(!format!("{link:?}").contains(SECRET_SENTINEL));
    }

    fn ok(body: &serde_json::Value) -> Vec<u8> {
        http("200 OK", &body.to_string())
    }

    fn listing(rows: &serde_json::Value) -> Vec<u8> {
        ok(&serde_json::json!({ "result": rows }))
    }

    fn kr_listing() -> serde_json::Value {
        serde_json::json!([{"symbol":"005930","name":"삼성전자","securityType":"STOCK","isCommonShare":true,"isinCode":"KR7005930003"}])
    }

    fn kr_details() -> serde_json::Value {
        serde_json::json!([{"symbol":"005930","name":"삼성전자","englishName":"Samsung","isinCode":"KR7005930003","market":"KOSPI","securityType":"STOCK","isCommonShare":true,"status":"ACTIVE","currency":"KRW","sharesOutstanding":"91","koreanMarketDetail":{"liquidationTrading":false,"nxtSupported":false,"krxTradingSuspended":false,"nxtTradingSuspended":null}}])
    }

    fn us_listing() -> serde_json::Value {
        serde_json::json!([{"symbol":"AAPL","name":"애플","securityType":"STOCK","isCommonShare":true,"isinCode":"US0378331005"}])
    }

    fn us_details() -> serde_json::Value {
        serde_json::json!([{"symbol":"AAPL","name":"애플","englishName":"Apple","isinCode":"US0378331005","market":"NASDAQ","securityType":"STOCK","isCommonShare":true,"status":"ACTIVE","currency":"USD","sharesOutstanding":"15000","koreanMarketDetail":null}])
    }

    fn holdings() -> Vec<u8> {
        let recorded: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(
                "../../../crates/adapters/broker-toss/tests/recordings/t05-holdings.json",
            )
            .expect("녹화"),
        )
        .expect("JSON");
        ok(&recorded["body"])
    }

    fn buying_power(currency: &str, amount: &str) -> Vec<u8> {
        ok(&serde_json::json!({"result":{"currency":currency,"cashBuyingPower":amount}}))
    }

    fn brokerage_accounts() -> Vec<u8> {
        http(
            "200 OK",
            r#"{"result":[{"accountNo":"00000000731","accountSeq":413,"accountType":"BROKERAGE"}]}"#,
        )
    }

    fn master_and_holdings_script() -> Vec<Vec<u8>> {
        let empty = serde_json::json!([]);
        vec![
            token_ok(),
            brokerage_accounts(),
            listing(&kr_listing()),
            listing(&empty),
            listing(&empty),
            listing(&kr_details()),
            listing(&empty),
            listing(&us_listing()),
            listing(&empty),
            listing(&empty),
            listing(&us_details()),
            brokerage_accounts(),
            holdings(),
            buying_power("KRW", "5000000"),
            buying_power("USD", "3500.525"),
            ok(
                &serde_json::json!({"result":{"baseCurrency":"USD","quoteCurrency":"KRW","rate":"1381.7","midRate":"1374.2","basisPoint":"54.58","rateChangeType":"UP","validFrom":"2000-01-01T00:00:00+09:00","validUntil":"2100-01-01T00:00:00+09:00"}}),
            ),
        ]
    }

    async fn open_store(directory: &std::path::Path) -> Arc<store_sqlite::SqliteRepositories> {
        let shared = store_sqlite::SharedDatabase::new();
        let path = store_sqlite::DatabasePath::new(directory.join("store.db"));
        src_tauri::database::prepare_directory(&path).expect("폴더");
        let clock = platform_macos::SystemClock::new().expect("시계");
        let database = store_sqlite::Database::open(&path, &SecretValue::new(vec![71; 32]), &clock)
            .expect("열기");
        assert!(shared.install(database).await.is_none());
        Arc::new(store_sqlite::SqliteRepositories::new(shared))
    }

    async fn store_keys(secrets: &MemorySecretStore) {
        for (key, value) in [
            (application::SecretKey::TossClientId, ID_SENTINEL),
            (application::SecretKey::TossClientSecret, SECRET_SENTINEL),
        ] {
            let _stored = application::SecretStore::store(
                secrets,
                key,
                SecretValue::new(value.as_bytes().to_vec()),
            )
            .await
            .expect("키");
        }
    }

    type TestBroker = super::ProductBrokerFor<MemorySecretStore>;

    struct HoldingsParts {
        listener: src_tauri::holdings_link::HoldingsListener,
        names: src_tauri::holdings_link::InstrumentDirectory,
        portfolios: Arc<store_sqlite::SqlitePortfolioStore>,
        slot: AccountSlot,
    }

    fn holdings_parts(
        broker: &Arc<TestBroker>,
        repositories: &Arc<store_sqlite::SqliteRepositories>,
        events: &Arc<application::EventBus>,
    ) -> HoldingsParts {
        let clock = Arc::new(platform_macos::SystemClock::new().expect("시계"));
        let portfolios = Arc::new(store_sqlite::SqlitePortfolioStore::new(
            repositories.as_ref().clone(),
        ));
        let slot = AccountSlot::default();
        let names = src_tauri::holdings_link::InstrumentDirectory::default();
        let shared_clock: Arc<dyn application::Clock> =
            Arc::<platform_macos::SystemClock>::clone(&clock);
        let refresh = src_tauri::holdings_link::MasterRefresh::new(
            Arc::new(super::ProductMasterFeed {
                broker: Arc::clone(broker),
                store: Arc::clone(repositories),
            }),
            names.clone(),
            shared_clock,
        );
        let sync = HoldingsSyncFor {
            store: Arc::clone(repositories),
            broker: Arc::clone(broker),
            portfolios: Arc::clone(&portfolios),
            clock,
            events: Arc::clone(events),
            slot: slot.clone(),
        };
        HoldingsParts {
            listener: src_tauri::holdings_link::HoldingsListener::new(
                Arc::new(src_tauri::toss_link::NoListener),
                Arc::new(refresh),
                Arc::new(sync),
            ),
            names,
            portfolios,
            slot,
        }
    }

    async fn assert_stored_holdings(
        parts: &HoldingsParts,
        repositories: &store_sqlite::SqliteRepositories,
    ) {
        use application::PortfolioRepository;
        let record = parts
            .portfolios
            .latest(&domain::AccountId::new(413))
            .await
            .expect("조회")
            .expect("기록");
        let domain::SyncOutcome::Complete(portfolio) = record.outcome() else {
            panic!("완료여야 함: {:?}", record.outcome());
        };
        assert_eq!(portfolio.holdings().len(), 2);
        let stored = application::GetPortfolioView::new(parts.portfolios.as_ref(), repositories)
            .execute(&domain::AccountId::new(413))
            .await
            .expect("현황");
        let application::StoredView::Recorded(view) = stored else {
            panic!("기록된 현황");
        };
        let domain::SyncOutcome::Complete(valuation) = view.outcome() else {
            panic!("완료된 평가");
        };
        assert_eq!(
            valuation.assets().completeness(),
            domain::TotalCompleteness::Complete,
            "환율이 있어 달러 자산까지 총평가에 들어감"
        );
        let name = |symbol: &str| {
            parts
                .names
                .name(&domain::Symbol::try_new(symbol).expect("심볼"))
                .map(|name| name.as_str().to_owned())
        };
        assert_eq!(name("005930"), Some(String::from("삼성전자")));
        assert_eq!(name("AAPL"), Some(String::from("애플")));
        let history = {
            let guard = repositories.shared().read().await;
            store_sqlite::HoldingsStore::new(guard.as_ref().expect("열림"))
                .holdings_history(domain::AccountId::new(413))
                .await
                .expect("이력")
        };
        assert_eq!(history.len(), 1);
        let saved = store_sqlite::MasterSnapshots(repositories)
            .stored()
            .await
            .expect("저장된 마스터");
        assert_eq!(saved.len(), 2, "국내·미국 마스터가 SQLite에 남음");
        let restarted = store_sqlite::SqlitePortfolioStore::new(repositories.clone());
        let restored = restarted
            .latest(&domain::AccountId::new(413))
            .await
            .expect("복원")
            .expect("재시작 직후 보유");
        let domain::SyncOutcome::Partial(value) = restored.outcome() else {
            panic!("복원 기록: {:?}", restored.outcome());
        };
        assert_eq!(value.holdings().len(), 2);
    }

    #[test]
    fn connected_toss_loads_both_masters_then_stores_converted_holdings_and_names() {
        let server = ScriptedHttpServer::start(master_and_holdings_script()).expect("가짜 토스");
        let secrets = memory_secrets();
        tauri::async_runtime::block_on(store_keys(&secrets));
        let events = Arc::new(application::EventBus::default());
        let broker = Arc::new(
            super::live_toss_read(
                &broker_toss::TossEndpoint::local(server.port()).expect("주소"),
                Arc::clone(&secrets),
                Arc::new(platform_macos::SystemClock::new().expect("시계")),
                Arc::clone(&events),
            )
            .expect("어댑터"),
        );
        let directory = std::path::PathBuf::from("../../../target/fin-hold")
            .join(format!("holdings-{}", std::process::id()));
        tauri::async_runtime::block_on(async {
            let repositories = open_store(&directory).await;
            let parts = holdings_parts(&broker, &repositories, &events);
            let _selected =
                AccountSelector::new(Arc::clone(&broker), parts.slot.clone(), Arc::clone(&events))
                    .select()
                    .await;
            assert_eq!(parts.slot.current(), vec![domain::AccountId::new(413)]);
            assert_eq!(
                parts.listener.refresh_holdings().await,
                src_tauri::holdings_link::RefreshOutcome::Refreshed
            );
            assert_stored_holdings(&parts, &repositories).await;
            let _closed = repositories.shared().close().await;
        });
        let requests = String::from_utf8(server.finish().expect("요청")).expect("UTF-8");
        assert_eq!(requests.matches("GET /api/v1/stocks/all").count(), 7);
        assert_eq!(requests.matches("GET /api/v1/stocks?").count(), 2);
        assert_eq!(requests.matches("GET /api/v1/holdings").count(), 1);
        assert_eq!(requests.matches(" HTTP/1.1\r\n").count(), 16);
        assert_eq!(requests.matches("GET /api/v1/exchange-rate").count(), 1);
        let _cleaned = std::fs::remove_dir_all(&directory);
    }

    struct HoldingsSyncFor {
        store: Arc<store_sqlite::SqliteRepositories>,
        broker: Arc<TestBroker>,
        portfolios: Arc<store_sqlite::SqlitePortfolioStore>,
        clock: Arc<platform_macos::SystemClock>,
        events: Arc<application::EventBus>,
        slot: AccountSlot,
    }

    impl HoldingsSyncFor {
        async fn sync_accounts(&self) {
            let parts = src_tauri::holdings_link::SyncParts {
                broker: self.broker.as_ref(),
                portfolios: self.portfolios.as_ref(),
                clock: self.clock.as_ref(),
                events: &self.events,
                market: self.broker.as_ref(),
                market_data: self.store.as_ref(),
            };
            for account in &self.slot.current() {
                let _report = src_tauri::holdings_link::sync_with_rate(&parts, account)
                    .await
                    .expect("동기화");
            }
        }
    }

    impl src_tauri::holdings_link::HoldingsSync for HoldingsSyncFor {
        fn sync(&self) -> src_tauri::ipc::state::BoxFuture<'_, ()> {
            Box::pin(self.sync_accounts())
        }
    }

    #[test]
    fn without_stored_keys_the_check_needs_keys_and_sends_nothing_to_toss() {
        let server = ScriptedHttpServer::start(Vec::new()).expect("가짜 토스");
        let secrets = memory_secrets();
        let clock = Arc::new(platform_macos::SystemClock::new().expect("시계"));
        let broker = Arc::new(
            super::live_toss_read(
                &broker_toss::TossEndpoint::local(server.port()).expect("주소"),
                Arc::clone(&secrets),
                Arc::clone(&clock),
                Arc::new(application::EventBus::default()),
            )
            .expect("어댑터"),
        );
        let link = TossLink::new(
            secrets,
            Arc::new(super::LiveProbe(broker)),
            Arc::new(src_tauri::toss_link::NoListener),
            clock,
        );
        assert_eq!(
            tauri::async_runtime::block_on(link.check()),
            Ok(TossConnectionState::NeedsKeys)
        );
        assert_eq!(server.finish().expect("요청"), Vec::<u8>::new());
    }

    fn odd_master_and_unmatched_holdings_script() -> Vec<Vec<u8>> {
        let empty = serde_json::json!([]);
        let kr_listing = serde_json::json!([
            {"symbol":"005930","name":"삼성전자","securityType":"STOCK","isCommonShare":true,"isinCode":"KR7005930003"},
            {"symbol":"000660","name":"합성 빈 ISIN","securityType":"STOCK","isCommonShare":true,"isinCode":""},
            {"symbol":"Q500001","name":"합성 ETN","securityType":"ETN","isCommonShare":true,"isinCode":"KRQ500001001"},
            {"symbol":"005930","name":"삼성전자 중복","securityType":"STOCK","isCommonShare":true,"isinCode":"KR7005930003"}
        ]);
        let kr_details = serde_json::json!([
            {"symbol":"005930","name":"삼성전자보통주","englishName":"Samsung","isinCode":"KR7005930003","market":"KOSPI","securityType":"STOCK","isCommonShare":true,"status":"ACTIVE","currency":"KRW","listDate":null,"delistDate":null,"sharesOutstanding":"91","leverageFactor":null,"koreanMarketDetail":{"liquidationTrading":false,"nxtSupported":false,"krxTradingSuspended":false,"nxtTradingSuspended":false}},
            {"symbol":"Q500001","name":"합성 ETN","englishName":"Synthetic ETN","isinCode":"KRQ500001001","market":"KOSPI","securityType":"ETN","isCommonShare":true,"status":"ACTIVE","currency":"KRW","sharesOutstanding":"1","leverageFactor":"2.0","koreanMarketDetail":{"liquidationTrading":false,"nxtSupported":false,"krxTradingSuspended":false,"nxtTradingSuspended":null}}
        ]);
        let us_listing = serde_json::json!([
            {"symbol":"AAPL","name":"애플","securityType":"STOCK","isCommonShare":true,"isinCode":"US0378331005"},
            {"symbol":"BRK/B","name":"합성 버크셔","securityType":"STOCK","isCommonShare":false,"isinCode":"US0846707026"}
        ]);
        let us_details = serde_json::json!([
            {"symbol":"AAPL","name":"애플","englishName":"Apple","isinCode":"US0378331005","market":"NASDAQ","securityType":"STOCK","isCommonShare":true,"status":"ACTIVE","currency":"USD","sharesOutstanding":"15000","koreanMarketDetail":{"liquidationTrading":false,"nxtSupported":false,"krxTradingSuspended":false,"nxtTradingSuspended":null}},
            {"symbol":"MSFT","name":"합성 요청 외","englishName":"Unrequested","isinCode":"US5949181045","market":"NASDAQ","securityType":"STOCK","isCommonShare":true,"status":"ACTIVE","currency":"USD","sharesOutstanding":"1","koreanMarketDetail":null}
        ]);
        let recorded: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(
                "../../../crates/adapters/broker-toss/tests/recordings/t05-holdings.json",
            )
            .expect("녹화"),
        )
        .expect("JSON");
        let mut holdings = recorded["body"].clone();
        holdings["result"]["items"][1]["symbol"] = serde_json::json!("TSLA");
        vec![
            token_ok(),
            brokerage_accounts(),
            listing(&kr_listing),
            listing(&empty),
            listing(&empty),
            listing(&kr_details),
            listing(&empty),
            listing(&us_listing),
            listing(&empty),
            listing(&empty),
            listing(&us_details),
            brokerage_accounts(),
            ok(&holdings),
            buying_power("KRW", "5000000"),
            buying_power("USD", "3500.525"),
            ok(
                &serde_json::json!({"result":{"baseCurrency":"USD","quoteCurrency":"KRW","rate":"1381.7","midRate":"1374.2","basisPoint":"54.58","rateChangeType":"UP","validFrom":"2000-01-01T00:00:00+09:00","validUntil":"2100-01-01T00:00:00+09:00"}}),
            ),
        ]
    }

    async fn assert_odd_master_holdings(parts: &HoldingsParts) {
        use application::PortfolioRepository;
        let name = |symbol: &str| {
            parts
                .names
                .name(&domain::Symbol::try_new(symbol).expect("심볼"))
                .map(|found| found.as_str().to_owned())
        };
        assert_eq!(name("005930"), Some(String::from("삼성전자보통주")));
        assert_eq!(name("AAPL"), Some(String::from("애플")));
        assert_eq!(name("Q500001"), None);
        assert_eq!(name("MSFT"), None);
        let record = parts
            .portfolios
            .latest(&domain::AccountId::new(413))
            .await
            .expect("조회")
            .expect("기록");
        let domain::SyncOutcome::Complete(portfolio) = record.outcome() else {
            panic!("완료여야 함: {:?}", record.outcome());
        };
        let shown = portfolio
            .holdings()
            .iter()
            .map(|holding| {
                (
                    holding.instrument().symbol().as_str().to_owned(),
                    holding
                        .reported_name()
                        .map(|reported| reported.as_str().to_owned()),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            shown,
            vec![
                (String::from("005930"), None),
                (String::from("TSLA"), Some(String::from("Apple Inc."))),
            ]
        );
    }

    #[test]
    fn first_run_with_odd_master_rows_still_shows_every_holding() {
        let server = ScriptedHttpServer::start(odd_master_and_unmatched_holdings_script())
            .expect("가짜 토스");
        let secrets = memory_secrets();
        tauri::async_runtime::block_on(store_keys(&secrets));
        let events = Arc::new(application::EventBus::default());
        let broker = Arc::new(
            super::live_toss_read(
                &broker_toss::TossEndpoint::local(server.port()).expect("주소"),
                Arc::clone(&secrets),
                Arc::new(platform_macos::SystemClock::new().expect("시계")),
                Arc::clone(&events),
            )
            .expect("어댑터"),
        );
        let directory = std::path::PathBuf::from("../../../target/fin-hold")
            .join(format!("odd-master-{}", std::process::id()));
        let _stale = std::fs::remove_dir_all(&directory);
        tauri::async_runtime::block_on(async {
            let repositories = open_store(&directory).await;
            let parts = holdings_parts(&broker, &repositories, &events);
            assert_eq!(
                parts.listener.restore_saved().await,
                src_tauri::holdings_link::RefreshOutcome::Fresh,
                "빈 저장소는 오류가 아니다"
            );
            let _selected =
                AccountSelector::new(Arc::clone(&broker), parts.slot.clone(), Arc::clone(&events))
                    .select()
                    .await;
            assert_eq!(
                parts.listener.refresh_holdings().await,
                src_tauri::holdings_link::RefreshOutcome::Refreshed
            );
            assert_odd_master_holdings(&parts).await;
            let _closed = repositories.shared().close().await;
        });
        let requests = String::from_utf8(server.finish().expect("요청")).expect("UTF-8");
        assert_eq!(requests.matches("GET /api/v1/stocks?").count(), 2);
        assert!(requests.contains("Q500001"));
        assert!(!requests.contains("000660"));
        assert!(!requests.contains("BRK"));
        let _cleaned = std::fs::remove_dir_all(&directory);
    }

    async fn wait_for(
        app: tauri::AppHandle<tauri::test::MockRuntime>,
    ) -> src_tauri::database::SetupWait {
        src_tauri::database::wait_for_setup(&app).await
    }

    #[test]
    fn toss_check_waits_until_setup_has_settled_the_database() {
        let app = tauri::test::mock_builder()
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("앱");
        let handle = app.handle().clone();
        let waited = tauri::async_runtime::block_on(async {
            let waiter = handle.clone();
            let waiting = tauri::async_runtime::spawn(wait_for(waiter));
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            assert!(!waiting.inner().is_finished(), "설정 전에는 기다린다");
            let _managed =
                tauri::Manager::manage(&handle, src_tauri::database::DatabaseStatus::Ready);
            waiting.await.expect("대기")
        });
        assert_eq!(
            waited,
            src_tauri::database::SetupWait::Settled(src_tauri::database::DatabaseStatus::Ready)
        );
    }
}

#[cfg(test)]
mod chart_candle_assembly_tests {
    use application::SecretValue;
    use src_tauri::ipc::instruments::InstrumentMarket;
    use std::sync::Arc;
    use testkit::ScriptedHttpServer;
    use testkit_ports::memory::MemoryReply;
    use testkit_ports::system_fakes::MemorySecretStore;

    fn http(body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    fn at(text: &str) -> domain::Timestamp {
        broker_toss::TossTimestamp::try_from(text)
            .expect("시각")
            .into_domain()
    }

    fn candle(stamp: &str, close: &str) -> String {
        format!(
            r#"{{"timestamp":"{stamp}","openPrice":"{close}","highPrice":"{close}","lowPrice":"{close}","closePrice":"{close}","volume":"1200","currency":"KRW"}}"#
        )
    }

    fn kr_day(date: &str) -> String {
        format!(
            r#"{{"date":"{date}","integrated":{{"preMarket":null,"regularMarket":{{"startTime":"{date}T09:00:00+09:00","endTime":"{date}T15:30:00+09:00"}},"afterMarket":null}}}}"#
        )
    }

    fn script() -> Vec<Vec<u8>> {
        vec![
            http(r#"{"access_token":"fake-access-token","token_type":"Bearer","expires_in":3600}"#),
            http(&format!(
                r#"{{"result":{{"candles":[{},{},{}],"nextBefore":null}}}}"#,
                candle("2026-03-23T14:00:00+09:00", "201000"),
                candle("2026-03-20T14:00:00+09:00", "199500"),
                candle("2026-03-19T14:00:00+09:00", "198000"),
            )),
            http(&format!(
                r#"{{"result":{{"previousBusinessDay":{},"today":{},"nextBusinessDay":{}}}}}"#,
                kr_day("2026-03-20"),
                kr_day("2026-03-23"),
                kr_day("2026-03-24"),
            )),
        ]
    }

    async fn secrets() -> Arc<MemorySecretStore> {
        let secrets = Arc::new(MemorySecretStore::default());
        for _ in 0_u8..8_u8 {
            secrets.script_load().push(MemoryReply::Memory);
            secrets.script_store().push(MemoryReply::Memory);
        }
        for (key, value) in [
            (application::SecretKey::TossClientId, "client-id-chart-5c1"),
            (
                application::SecretKey::TossClientSecret,
                "client-secret-chart-8d2",
            ),
        ] {
            let _stored = application::SecretStore::store(
                &*secrets,
                key,
                SecretValue::new(value.as_bytes().to_vec()),
            )
            .await
            .expect("키");
        }
        secrets
    }

    #[test]
    fn production_reader_serves_chart_candles_with_todays_open_candle() {
        let server = ScriptedHttpServer::start(script()).expect("가짜 토스");
        let now = at("2026-03-23T10:00:00+09:00");
        let candles = tauri::async_runtime::block_on(async {
            let broker = super::live_toss_read(
                &broker_toss::TossEndpoint::local(server.port()).expect("주소"),
                secrets().await,
                Arc::new(testkit_ports::SteppedClock::new(now)),
                Arc::new(application::EventBus::default()),
            )
            .expect("어댑터");
            let instrument =
                domain::QuoteInstrument::restore_from_saved_state(domain::SavedQuoteInstrument {
                    market: domain::KnownMarket::Kr,
                    currency: domain::Currency::Krw,
                    symbol: domain::Symbol::try_new("000660").expect("종목"),
                    instrument_id: domain::InstrumentId::try_new("chart-000660").expect("ID"),
                })
                .expect("시세 종목");
            let window =
                domain::TimeInterval::try_new(at("2026-03-18T00:00:00+09:00"), now).expect("창");
            broker.daily(instrument, window).await.expect("차트 일봉")
        });
        let days: Vec<_> = candles
            .iter()
            .map(|candle| (candle.time().timestamp(), candle.status()))
            .collect();
        assert_eq!(
            days,
            vec![
                (
                    at("2026-03-19T00:00:00+09:00"),
                    domain::CandleStatus::Finalized
                ),
                (
                    at("2026-03-20T00:00:00+09:00"),
                    domain::CandleStatus::Finalized
                ),
                (
                    at("2026-03-23T00:00:00+09:00"),
                    domain::CandleStatus::InProgress
                ),
            ]
        );
        let requests = String::from_utf8(server.finish().expect("요청")).expect("UTF-8");
        assert_eq!(
            requests
                .matches("GET /api/v1/market-calendar/KR?date=2026-03-23")
                .count(),
            1
        );
    }
}

#[cfg(test)]
mod holdings_job_assembly_tests {
    use application::{
        AiEvent, BriefingOutcome, BriefingRepository, IsolationCheck, PortfolioRepository,
        SecretValue, ValuationRepository,
    };
    use domain::{
        AccountId, AcquisitionPrice, BuyingPower, CommonShare, Currency, DisplayInstrumentName,
        Holding, HoldingObservation, InstrumentId, KoreanMasterDetail, LiquidationTrading,
        ListingStatus, Market, MarketCalendar, MarketSession, MasterCode, MasterInstrument,
        MasterInstrumentRow, MasterSecurityType, Money, Nanosecond, NumericInput, NxtTrading,
        OffsetSeconds, Portfolio, Price, Quantity, SessionData, SessionInformation, Symbol,
        SyncOutcome, SyncRecord, TimeInterval, Timestamp, TradingSuspension, UnixSeconds,
        UntrustedText,
    };
    use scheduler::{AiJobQueue, AiQueueAdmission, AiQueueError, BriefingPort, DailyValuationPort};
    use src_tauri::database::DatabaseFactory;
    use src_tauri::platform::scheduled_ports::AppStoredJobs;
    use src_tauri::ports::{PortTypes, Ports};
    use src_tauri::unavailable::{Unavailable, UnavailableFeed};
    use std::sync::Arc;
    use store_sqlite::{SharedDatabase, SqlitePortfolioStore, SqliteRepositories};
    use testkit_ports::chat_fakes::{AiProviderCall, ScriptedAiEventStream, ScriptedAiProvider};

    #[derive(Debug, Default)]
    struct AdmittingQueue;

    impl AiJobQueue for AdmittingQueue {
        fn request_background_slot(
            &self,
            _job: scheduler::ScheduledJobId,
            _now: Timestamp,
        ) -> impl Future<Output = Result<AiQueueAdmission, AiQueueError>> + Send {
            std::future::ready(Ok(AiQueueAdmission::Admitted))
        }
        fn release_background_slot(
            &self,
            _job: scheduler::ScheduledJobId,
            _now: Timestamp,
        ) -> impl Future<Output = Result<(), AiQueueError>> + Send {
            std::future::ready(Ok(()))
        }
    }

    #[derive(Debug)]
    struct GenericJobPorts<Holdings, Store>(std::marker::PhantomData<fn() -> (Holdings, Store)>);
    type HoldingJobPorts = GenericJobPorts<SqlitePortfolioStore, SqliteRepositories>;
    impl<Holdings, Store> PortTypes for GenericJobPorts<Holdings, Store>
    where
        Holdings: PortfolioRepository + 'static,
        Store: application::MarketDataRepository
            + application::NewsRepository
            + ValuationRepository
            + 'static,
    {
        type BrokerRead = testkit_ports::scripted::ScriptedBrokerRead;
        type MarketInfo = testkit_ports::scripted::ScriptedMarketInfo;
        type MacroSeries = Unavailable;
        type NewsFeed = UnavailableFeed;
        type Fundamentals = Unavailable;
        type AiProvider = ScriptedAiProvider;
        type ChatRepository = testkit_ports::chat_fakes::MemoryChatRepository;
        type ChatRunLedger = testkit_ports::chat_fakes::MemoryChatRunLedger;
        type ChatQueuePort = testkit_ports::chat_fakes::ScriptedChatQueue;
        type WarmChatRuntime = testkit_ports::chat_fakes::ScriptedWarmChatRuntime;
        type AiJobQueue = AdmittingQueue;
        type PortfolioRepository = Holdings;
        type TransactionRepository = Unavailable;
        type MarketDataRepository = Store;
        type NewsRepository = Store;
        type ThesisRepository = Unavailable;
        type EstimateRepository = Unavailable;
        type SignalRepository = Unavailable;
        type ProposalRepository = Unavailable;
        type ValuationRepository = Store;
        type SettingsRepository = testkit_ports::memory::MemorySettingsRepository;
        type AuditLog = Unavailable;
        type SecretStore = testkit_ports::system_fakes::MemorySecretStore;
        type Clock = testkit_ports::SteppedClock;
        type Notifier = Unavailable;
        type UserPresence = testkit_ports::ScriptedPresence;
    }

    const BASE_DAY: i64 = 1_794_960_000;

    fn at(day: i64, hour: i64) -> Timestamp {
        let days = day.checked_mul(86_400).expect("일");
        let hours = hour.checked_mul(3_600).expect("시");
        let seconds = days
            .checked_add(hours)
            .and_then(|offset| BASE_DAY.checked_add(offset))
            .and_then(|local| local.checked_sub(32_400))
            .expect("시각");
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(32_400),
        )
        .expect("시각")
    }

    fn segment(day: i64, start: i64, end: i64) -> SessionData {
        SessionData::try_new(
            TimeInterval::try_new(at(day, start), at(day, end)).expect("구간"),
            None,
        )
        .expect("세션")
    }

    fn session(day: i64, market: &Market) -> MarketSession {
        let information = match market {
            Market::Kr => SessionInformation::Kr {
                pre_market: None,
                regular_market: Some(segment(day, 9, 15)),
                after_market: None,
            },
            Market::Us | Market::Unknown(_) => SessionInformation::Us {
                day_market: None,
                pre_market: None,
                regular_market: Some(segment(day, 9, 15)),
                after_market: None,
            },
        };
        MarketSession::try_new(at(day, 0).offset_calendar_date(), information).expect("장")
    }

    fn calendar(market: &Market) -> MarketCalendar {
        MarketCalendar::try_new(session(0, market), session(1, market), session(2, market))
            .expect("달력")
    }

    fn money(text: &str, currency: Currency) -> Money {
        Money::parse(&NumericInput::try_new(text).expect("숫자"), currency).expect("금액")
    }

    fn portfolio(now: Timestamp) -> Portfolio {
        let master = MasterInstrument::try_new(MasterInstrumentRow {
            listing_market: MasterCode::try_new("KOSPI").expect("시장"),
            symbol: Symbol::try_new("005930").expect("심볼"),
            instrument_id: InstrumentId::try_new("inst-1").expect("ID"),
            name: DisplayInstrumentName::try_new("삼성전자").expect("이름"),
            security_type: MasterSecurityType::from_code(
                MasterCode::try_new("STOCK").expect("유형"),
            ),
            currency: Currency::Krw,
            listing_status: ListingStatus::Active,
            common_share: CommonShare::Common,
            korean_detail: Some(KoreanMasterDetail {
                liquidation: LiquidationTrading::Regular,
                krx: TradingSuspension::Clear,
                nxt: NxtTrading::Unsupported,
            }),
            observed_at: now,
        })
        .expect("마스터");
        let holding = Holding::new(
            master.order_instrument().expect("종목"),
            Quantity::parse(&NumericInput::try_new("3").expect("숫자")).expect("수량"),
            AcquisitionPrice::try_new(money("70000", Currency::Krw)).expect("평단"),
            HoldingObservation::new(
                Some(Price::try_new(money("72000", Currency::Krw)).expect("가격")),
                None,
                now,
            ),
        )
        .expect("보유");
        Portfolio::new(
            vec![holding],
            BuyingPower::new(money("1000", Currency::Krw), now),
            BuyingPower::new(money("0", Currency::Usd), now),
        )
        .expect("포트폴리오")
    }

    struct Assembly {
        app: tauri::App<tauri::test::MockRuntime>,
        provider: Arc<ScriptedAiProvider>,
        repositories: SqliteRepositories,
        shared: SharedDatabase,
        directory: std::path::PathBuf,
    }

    fn assemble(now: Timestamp) -> Assembly {
        let shared = SharedDatabase::new();
        let repositories = SqliteRepositories::new(shared.clone());
        let directory = std::path::PathBuf::from("../../../target/fin-hold")
            .join(format!("jobs-{}", std::process::id()));
        let clock = Arc::new(testkit_ports::SteppedClock::new(now));
        tauri::async_runtime::block_on(async {
            let path = store_sqlite::DatabasePath::new(directory.join("store.db"));
            src_tauri::database::prepare_directory(&path).expect("폴더");
            let database = store_sqlite::Database::open(
                &path,
                &SecretValue::new(vec![55; 32]),
                clock.as_ref(),
            )
            .expect("열기");
            assert!(shared.install(database).await.is_none());
        });
        let portfolios = Arc::new(SqlitePortfolioStore::new(repositories.clone()));
        let account = AccountId::new(413);
        tauri::async_runtime::block_on(portfolios.record(
            &account,
            &SyncRecord::new(now, SyncOutcome::Complete(portfolio(now))),
        ))
        .expect("동기화 기록");
        let provider = Arc::new(ScriptedAiProvider::default());
        let ports = job_ports(portfolios, &repositories, &provider, clock, account);
        let app = tauri::test::mock_builder()
            .manage(ports)
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("앱");
        Assembly {
            app,
            provider,
            repositories,
            shared,
            directory,
        }
    }

    fn job_ports(
        portfolios: Arc<SqlitePortfolioStore>,
        repositories: &SqliteRepositories,
        provider: &Arc<ScriptedAiProvider>,
        clock: Arc<testkit_ports::SteppedClock>,
        account: AccountId,
    ) -> Ports<HoldingJobPorts> {
        let market_info = Arc::new(testkit_ports::scripted::ScriptedMarketInfo::default());
        market_info
            .script_calendar()
            .push(Ok(calendar(&Market::Kr)));
        market_info
            .script_calendar()
            .push(Ok(calendar(&Market::Us)));
        let shared_repositories = Arc::new(repositories.clone());
        Ports {
            broker_read: Arc::new(testkit_ports::scripted::ScriptedBrokerRead::default()),
            market_info,
            macro_series: Arc::new(Unavailable),
            news_feeds: Vec::new(),
            fundamentals: Arc::new(Unavailable),
            ai_provider: Arc::clone(provider),
            chat_repository: Arc::new(testkit_ports::chat_fakes::MemoryChatRepository::default()),
            chat_ledger: Arc::new(testkit_ports::chat_fakes::MemoryChatRunLedger::default()),
            chat_queue: Arc::new(testkit_ports::chat_fakes::ScriptedChatQueue::default()),
            warm_chat: Arc::new(testkit_ports::chat_fakes::ScriptedWarmChatRuntime::default()),
            ai_jobs: Arc::new(AdmittingQueue),
            portfolios,
            transactions: Arc::new(Unavailable),
            market_data: Arc::clone(&shared_repositories),
            news: Arc::clone(&shared_repositories),
            theses: Arc::new(Unavailable),
            estimates: Arc::new(Unavailable),
            signals: Arc::new(Unavailable),
            proposals: Arc::new(Unavailable),
            valuations: shared_repositories,
            settings: Arc::new(testkit_ports::memory::MemorySettingsRepository::default()),
            audit: Arc::new(Unavailable),
            secrets: Arc::new(testkit_ports::system_fakes::MemorySecretStore::default()),
            clock,
            notifier: Arc::new(Unavailable),
            presence: Arc::new(testkit_ports::ScriptedPresence::new([], [])),
            events: Arc::new(application::EventBusBuilder::default().build()),
            saved_accounts: src_tauri::broker_link::AccountSlot::with(vec![account]),
            database: Arc::new(DatabaseFactory(Box::new(|_path, _key| {
                Err(application::SystemPortError::new(
                    application::SystemPort::Repository,
                    application::SystemFailure::InvalidData,
                ))
            }))),
        }
    }

    impl Drop for Assembly {
        fn drop(&mut self) {
            let _closed = tauri::async_runtime::block_on(self.shared.close());
            let _cleaned = std::fs::remove_dir_all(&self.directory);
        }
    }

    fn digest_reply() -> ScriptedAiEventStream {
        ScriptedAiEventStream::from_events(vec![
            AiEvent::IsolationChecked(IsolationCheck::Passed),
            AiEvent::TextDelta(
                UntrustedText::try_new(r#"{"instruments":[{"symbol":"005930","summary":"요약"}]}"#)
                    .expect("요약"),
            ),
        ])
    }

    fn script_replies_and_second_calendar_read(assembly: &Assembly) {
        use tauri::Manager;
        for _ in 0_u8..2_u8 {
            assembly.provider.script_run().push(Ok(digest_reply()));
        }
        let ports = assembly.app.state::<Ports<HoldingJobPorts>>();
        ports
            .market_info
            .script_calendar()
            .push(Ok(calendar(&Market::Kr)));
        ports
            .market_info
            .script_calendar()
            .push(Ok(calendar(&Market::Us)));
    }

    #[test]
    fn briefing_and_daily_valuation_read_the_holdings_the_portfolio_sync_stored() {
        let now = at(1, 16);
        let assembly = assemble(now);
        script_replies_and_second_calendar_read(&assembly);
        let jobs = AppStoredJobs::<tauri::test::MockRuntime, HoldingJobPorts>::new(
            assembly.app.handle().clone(),
            assembly.repositories.clone(),
        );
        tauri::async_runtime::block_on(async {
            let _briefing = BriefingPort::run(&jobs, domain::BriefingKind::Morning, now)
                .await
                .expect("브리핑");
            let inputs: Vec<String> = assembly
                .provider
                .calls()
                .iter()
                .filter_map(|call| match call {
                    AiProviderCall::Run(spec) => Some(format!("{:?}", spec.input())),
                    AiProviderCall::Resume { .. }
                    | AiProviderCall::Usage
                    | AiProviderCall::Interrupt(_)
                    | AiProviderCall::VerifyIsolation(_) => None,
                })
                .collect();
            assert!(
                inputs.iter().any(|input| input.contains("005930")),
                "브리핑 맥락에 실제 보유 종목: {inputs:?}"
            );
            let saved = application::StructuredBriefingRepository::recent_structured(
                &assembly.repositories,
            )
            .await
            .expect("브리핑 기록");
            let listed: Vec<&str> = saved
                .first()
                .expect("완료된 브리핑")
                .entries
                .iter()
                .map(|entry| entry.symbol.as_str())
                .collect();
            assert_eq!(listed, vec!["005930"]);
            let failed: Vec<BriefingOutcome> = assembly
                .repositories
                .recent()
                .await
                .expect("실패 기록")
                .into_iter()
                .map(|record| record.outcome)
                .collect();
            assert_eq!(failed, Vec::new());
            jobs.record_today(now).await.expect("일별 평가");
            let window = TimeInterval::try_new(at(0, 0), at(2, 0)).expect("구간");
            let history = assembly
                .repositories
                .history(&AccountId::new(413), window)
                .await
                .expect("평가 이력");
            assert_eq!(history.len(), 1, "보유 저장소의 계좌가 평가됨");
        });
    }

    fn closed_session(day: i64, market: &Market) -> MarketSession {
        let information = match market {
            Market::Kr => SessionInformation::Kr {
                pre_market: None,
                regular_market: None,
                after_market: None,
            },
            Market::Us | Market::Unknown(_) => SessionInformation::Us {
                day_market: None,
                pre_market: None,
                regular_market: None,
                after_market: None,
            },
        };
        MarketSession::try_new(at(day, 0).offset_calendar_date(), information).expect("휴장")
    }

    fn saturday_calendar(market: &Market, today: MarketSession) -> MarketCalendar {
        MarketCalendar::try_new(session(2, market), today, session(5, market)).expect("달력")
    }

    fn today_valuation_with(
        now: Timestamp,
        kr: MarketCalendar,
        us: MarketCalendar,
    ) -> (
        Assembly,
        Result<scheduler::TodayValuation, scheduler::JobError>,
    ) {
        use tauri::Manager;
        let assembly = assemble(now);
        let ports = assembly.app.state::<Ports<HoldingJobPorts>>();
        let script = ports.market_info.script_calendar();
        tauri::async_runtime::block_on(async {
            let _opened_kr = script.run((domain::KnownMarket::Kr,)).await;
            let _opened_us = script.run((domain::KnownMarket::Us,)).await;
        });
        script.push(Ok(kr));
        script.push(Ok(us));
        let jobs = AppStoredJobs::<tauri::test::MockRuntime, HoldingJobPorts>::new(
            assembly.app.handle().clone(),
            assembly.repositories.clone(),
        );
        let result = tauri::async_runtime::block_on(jobs.record_today(now));
        (assembly, result)
    }

    fn recorded_valuations(assembly: &Assembly) -> usize {
        let window = TimeInterval::try_new(at(0, 0), at(6, 0)).expect("구간");
        tauri::async_runtime::block_on(assembly.repositories.history(&AccountId::new(413), window))
            .expect("평가 이력")
            .len()
    }

    #[test]
    fn daily_valuation_on_a_saturday_with_both_markets_closed_skips_without_recording() {
        let (assembly, result) = today_valuation_with(
            at(3, 16),
            saturday_calendar(&Market::Kr, closed_session(3, &Market::Kr)),
            saturday_calendar(&Market::Us, closed_session(3, &Market::Us)),
        );
        assert_eq!(result, Ok(scheduler::TodayValuation::MarketClosed));
        assert_eq!(
            recorded_valuations(&assembly),
            0,
            "휴장일에는 평가를 남기지 않는다"
        );
    }

    #[test]
    fn daily_valuation_with_only_the_korean_market_closed_is_not_market_closed() {
        let (assembly, result) = today_valuation_with(
            at(3, 16),
            saturday_calendar(&Market::Kr, closed_session(3, &Market::Kr)),
            saturday_calendar(&Market::Us, session(3, &Market::Us)),
        );
        assert_eq!(
            result,
            Err(scheduler::JobError::PortUnavailable(String::from(
                "valuation-closes"
            ))),
            "한쪽 시장만 쉬면 계좌 평가로 들어가 종가 경로까지 간다"
        );
        assert_eq!(recorded_valuations(&assembly), 0);
    }

    #[test]
    fn daily_valuation_with_a_mismatched_calendar_still_fails_without_recording() {
        let (assembly, result) = today_valuation_with(
            at(3, 16),
            saturday_calendar(&Market::Us, closed_session(3, &Market::Us)),
            saturday_calendar(&Market::Us, closed_session(3, &Market::Us)),
        );
        assert_eq!(
            result,
            Err(scheduler::JobError::ExecutionFailed(String::from(
                "CalendarMismatch"
            )))
        );
        assert_eq!(recorded_valuations(&assembly), 0);
    }

    #[test]
    fn a_failed_briefing_fails_the_job_and_writes_its_diagnosis_line() {
        use tauri::Manager;
        struct Kept(std::sync::RwLock<Vec<application::DiagnosticEvent>>);
        impl application::DiagnosticsSink for Kept {
            fn record(&self, event: &application::DiagnosticEvent) {
                self.0.write().expect("잠금").push(event.clone());
            }
        }
        let now = at(1, 16);
        let assembly = assemble(now);
        let kept = Arc::new(Kept(std::sync::RwLock::new(Vec::new())));
        let sink: Arc<dyn application::DiagnosticsSink> = Arc::<Kept>::clone(&kept);
        assembly
            .app
            .manage(src_tauri::platform::briefing_failure::BriefingFailureSink::new(sink));
        assembly
            .provider
            .script_run()
            .push(Ok(ScriptedAiEventStream::from_events(vec![
                AiEvent::IsolationChecked(IsolationCheck::Rejected(
                    application::IsolationFailure::NotInstalled,
                )),
            ])));
        let ports = assembly.app.state::<Ports<HoldingJobPorts>>();
        ports
            .market_info
            .script_calendar()
            .push(Ok(calendar(&Market::Kr)));
        ports
            .market_info
            .script_calendar()
            .push(Ok(calendar(&Market::Us)));
        let jobs = AppStoredJobs::<tauri::test::MockRuntime, HoldingJobPorts>::new(
            assembly.app.handle().clone(),
            assembly.repositories.clone(),
        );
        let result = tauri::async_runtime::block_on(BriefingPort::run(
            &jobs,
            domain::BriefingKind::ClosingReview,
            now,
        ))
        .expect("브리핑");
        assert_eq!(result, scheduler::BriefingRunResult::Failed);
        let lines: Vec<String> = kept
            .0
            .read()
            .expect("잠금")
            .iter()
            .map(|event| {
                let line = src_tauri::diagnostics_log::format_line(now, event);
                line.split_once(' ')
                    .map_or_else(|| line.clone(), |(_stamp, rest)| rest.to_owned())
            })
            .collect();
        assert_eq!(
            lines,
            vec![String::from(
                "job id=briefing-failure result=failed reason=closing_review:isolation_rejected:not_installed"
            )]
        );
    }
}

#[cfg(test)]
mod estimate_flow_assembly_tests {
    use application::{
        AiEvent, AiProvider, AiRunId, AiUsage, ChatHistory, EstimateRunRegistry,
        EstimateSubmissionRepository, EstimateTaskMaterialSource, EstimateTaskMaterials,
        EstimateTrigger, EventBus, EventBusBuilder, EventSubscriber, InformationError,
        IsolationCheck, RunInput, RunKind, RunSingleEstimate, RunSpec, SecretValue,
        SingleEstimateOutcome, SubscriberFailure, SystemPortError, ToolName, TrackingTarget,
    };
    use domain::{DomainEvent, DomainEventKind, EstimateTask, MarketCalendar, Timestamp};
    use mcp_server::{ToolInvocation, ToolRegistry};
    use serde_json::{Value, json};
    use src_tauri::estimate_flow::EstimateRunBook;
    use std::collections::BTreeSet;
    use std::future::Future;
    use std::sync::{Arc, OnceLock, RwLock};
    use store_sqlite::{SharedDatabase, SqliteRepositories};
    use testkit_ports::SteppedClock;
    use testkit_ports::chat_fakes::ScriptedAiEventStream;
    use testkit_ports::estimate_fixtures::{
        sample_day, sample_estimate_materials, sample_kr_calendars,
    };

    struct Materials;

    impl EstimateTaskMaterialSource for Materials {
        fn materials(
            &self,
            _target: &TrackingTarget,
            _now: Timestamp,
        ) -> impl Future<Output = Result<Option<EstimateTaskMaterials>, SystemPortError>> + Send
        {
            std::future::ready(Ok(sample_estimate_materials()))
        }

        fn calendars(
            &self,
            _task: &EstimateTask,
        ) -> impl Future<Output = Result<Vec<MarketCalendar>, SystemPortError>> + Send {
            std::future::ready(Ok(sample_kr_calendars(60, 70).expect("달력")))
        }
    }

    #[derive(Default)]
    struct Submitted(RwLock<Vec<DomainEvent>>);

    struct Recorder(Arc<Submitted>);

    impl EventSubscriber for Recorder {
        fn on_event(&self, event: &DomainEvent) -> Result<(), SubscriberFailure> {
            if let Ok(mut guard) = self.0.0.write() {
                guard.push(event.clone());
            }
            Ok(())
        }
    }

    struct McpSubmittingAi {
        registry: OnceLock<ToolRegistry>,
        results: RwLock<Vec<Value>>,
    }

    fn task_id_in(prompt: &str) -> String {
        prompt
            .split_once("task_id=\"")
            .and_then(|(_, rest)| rest.split_once('"'))
            .map(|(id, _)| id.to_owned())
            .expect("과제 ID")
    }

    impl McpSubmittingAi {
        async fn call(&self, run: &AiRunId, name: &str, arguments: &Value) -> Value {
            let registry = self.registry.get().expect("카탈로그");
            let tool = Arc::clone(
                registry
                    .get(&ToolName::try_new(name).expect("이름"))
                    .expect("도구")
                    .1,
            );
            let map = arguments.as_object().cloned().expect("객체");
            tool.invoke(ToolInvocation {
                run_id: run,
                arguments: &map,
            })
            .await
            .expect("도구 결과")
        }

        async fn submit(&self, spec: &RunSpec) {
            let RunInput::Analysis(prompt) = spec.input() else {
                panic!("분석 실행");
            };
            let task = task_id_in(prompt.as_str());
            let read = self
                .call(spec.id(), "get_estimate_task", &json!({ "task_id": task }))
                .await;
            let submitted = self
                .call(
                    spec.id(),
                    "submit_estimate",
                    &json!({
                        "task_id": task,
                        "p": 41_u64,
                        "rationale": "근거 없음",
                        "counterargument": "반대 논거",
                        "sources": []
                    }),
                )
                .await;
            self.results
                .write()
                .expect("기록")
                .extend([read, submitted]);
        }
    }

    impl AiProvider for McpSubmittingAi {
        type Stream = ScriptedAiEventStream;

        async fn run(&self, spec: RunSpec) -> Result<Self::Stream, InformationError> {
            self.submit(&spec).await;
            Ok(ScriptedAiEventStream::from_events(vec![
                AiEvent::IsolationChecked(IsolationCheck::Passed),
            ]))
        }

        fn resume(
            &self,
            _spec: RunSpec,
            _history: ChatHistory,
            _message: domain::UntrustedText,
        ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
            std::future::ready(Err(InformationError::Unavailable(
                application::ResetTime::NotProvided,
            )))
        }

        fn usage(&self) -> impl Future<Output = Result<AiUsage, InformationError>> + Send {
            std::future::ready(Err(InformationError::Unavailable(
                application::ResetTime::NotProvided,
            )))
        }

        fn interrupt(
            &self,
            _run: &AiRunId,
        ) -> impl Future<Output = Result<(), InformationError>> + Send {
            std::future::ready(Ok(()))
        }

        fn verify_isolation(
            &self,
            _kind: RunKind,
        ) -> impl Future<Output = Result<IsolationCheck, InformationError>> + Send {
            std::future::ready(Ok(IsolationCheck::Passed))
        }
    }

    fn catalog(
        clock: &Arc<SteppedClock>,
        repositories: &Arc<SqliteRepositories>,
        events: &Arc<EventBus>,
        book: &EstimateRunBook,
    ) -> ToolRegistry {
        src_tauri::mcp_catalog::analysis_catalog(
            clock,
            src_tauri::mcp_catalog::CatalogStores {
                theses: Arc::clone(repositories),
                estimates: Arc::clone(repositories),
                bodies: Arc::new(super::ProductArticleBodies { reader: None }),
                runs: src_tauri::ai_runtime::RunMetadataBook::new(),
                collector: Arc::new(
                    src_tauri::ai_runtime::AiAvailability::<
                        testkit_ports::chat_fakes::ScriptedAiProvider,
                    >::Missing,
                ),
                turns: src_tauri::ai_runtime::ChatTurnBook::new(),
                events: Arc::clone(events),
                market: src_tauri::broker_link::BrokerMarketTools::unconnected(),
                portfolio: src_tauri::mcp_portfolio::CatalogPortfolio::default(),
                estimate_runs: book.clone(),
            },
        )
        .expect("카탈로그")
    }

    fn recording_bus() -> (Arc<EventBus>, Arc<Submitted>) {
        let recorder = Arc::new(Submitted::default());
        let mut builder = EventBusBuilder::default();
        builder.subscribe(
            BTreeSet::from([DomainEventKind::EstimateSubmitted]),
            Recorder(Arc::clone(&recorder)),
        );
        (Arc::new(builder.build()), recorder)
    }

    async fn open(shared: &SharedDatabase, directory: &std::path::Path, clock: &SteppedClock) {
        let path = store_sqlite::DatabasePath::new(directory.join("store.db"));
        src_tauri::database::prepare_directory(&path).expect("폴더");
        let database = store_sqlite::Database::open(&path, &SecretValue::new(vec![71; 32]), clock)
            .expect("열기");
        assert!(shared.install(database).await.is_none());
    }

    struct NoDays;

    impl src_tauri::estimate_flow::CalendarDays for NoDays {
        fn calendar_on(
            &self,
            _market: domain::KnownMarket,
            _date: domain::CalendarDate,
        ) -> super::BoxFuture<'_, Result<MarketCalendar, application::PortError>> {
            Box::pin(std::future::ready(Err(application::PortError::new(
                application::ReadEndpoint::Calendar,
                application::HttpStatus::NotReceived,
                application::PortErrorKind::Unavailable {
                    cause: application::UnavailableCause::Network,
                    retry: application::RetryDelay::Unknown,
                },
            ))))
        }
    }

    struct OpenQuota;

    impl src_tauri::estimate_flow::BackgroundQuota for OpenQuota {
        fn admission(&self) -> super::BoxFuture<'_, application::CycleAdmission> {
            Box::pin(std::future::ready(application::CycleAdmission::Admitted))
        }
    }

    #[test]
    fn a_selected_run_reaches_an_instrument_outside_holdings_and_the_watchlist() {
        use src_tauri::estimate_flow::{
            EstimateFlow as _, EstimateFlowParts, ProductEstimateFlow, ProductMaterials,
        };
        let directory = std::path::PathBuf::from("../../../target/fin-flow")
            .join(format!("selected-{}", std::process::id()));
        let shared = SharedDatabase::new();
        let repositories = Arc::new(SqliteRepositories::new(shared.clone()));
        let clock = Arc::new(SteppedClock::new(sample_day(60).expect("시각")));
        let master = testkit_ports::estimate_fixtures::sample_master().expect("마스터");
        let outside = master.row().instrument_id.clone();
        let listed = src_tauri::holdings_link::InstrumentDirectory::default();
        listed.replace(&[master]);
        let flow = ProductEstimateFlow::new(EstimateFlowParts {
            materials: ProductMaterials {
                broker: Arc::new(testkit_ports::scripted::ScriptedBrokerRead::default()),
                settings: Arc::clone(&repositories),
                directory: listed,
                accounts: src_tauri::broker_link::AccountSlot::with(Vec::new()),
                days: Arc::new(NoDays),
            },
            store: Arc::clone(&repositories),
            portfolios: Arc::new(testkit_ports::memory::MemoryPortfolioRepository::default()),
            ai: Arc::new(McpSubmittingAi {
                registry: OnceLock::new(),
                results: RwLock::new(Vec::new()),
            }),
            quota: Arc::new(OpenQuota),
            clock: Arc::clone(&clock),
            runs: EstimateRunBook::new(),
            identity: super::estimate_identity().expect("식별"),
        });
        tauri::async_runtime::block_on(async {
            open(&shared, &directory, &clock).await;
            let tally = flow
                .selected(std::slice::from_ref(&outside))
                .await
                .expect("선택 실행");
            assert_eq!(tally.attempted, 1);
            let stages = flow.runs().expect("진행판").board().snapshot().stages;
            assert_eq!(stages.len(), 1);
            let (reached, stage) = stages.first().expect("단계");
            assert_eq!(reached, &outside);
            assert!(!stage.is_in_flight());
            let _closed = shared.close().await;
        });
        std::fs::remove_dir_all(directory).expect("정리");
    }

    #[test]
    fn a_code_issued_task_is_estimated_through_the_product_catalog_and_stored() {
        let directory = std::path::PathBuf::from("../../../target/fin-flow")
            .join(format!("estimate-{}", std::process::id()));
        let shared = SharedDatabase::new();
        let repositories = Arc::new(SqliteRepositories::new(shared.clone()));
        let clock = Arc::new(SteppedClock::new(sample_day(60).expect("시각")));
        let (events, recorder) = recording_bus();
        let book = EstimateRunBook::new();
        let ai = McpSubmittingAi {
            registry: OnceLock::new(),
            results: RwLock::new(Vec::new()),
        };
        if ai
            .registry
            .set(catalog(&clock, &repositories, &events, &book))
            .is_err()
        {
            panic!("카탈로그는 한 번만");
        }
        let identity = super::estimate_identity().expect("식별");
        let target =
            TrackingTarget::for_holding(domain::InstrumentId::try_new("sample-a").expect("ID"));
        tauri::async_runtime::block_on(async {
            open(&shared, &directory, &clock).await;
            let outcome = RunSingleEstimate {
                materials: &Materials,
                tasks: repositories.as_ref(),
                ai: &ai,
                runs: &book,
                clock: clock.as_ref(),
                identity: &identity,
            }
            .run(&target, &EstimateTrigger::Cycle)
            .await
            .expect("실행");
            assert_eq!(outcome, SingleEstimateOutcome::Submitted);
            let records = repositories
                .submission_records(target.instrument())
                .await
                .expect("제출 기록");
            assert_eq!(records.len(), 1);
            let record = records.first().expect("기록");
            assert_eq!(record.metadata().prompt.hash, identity.prompt.hash);
            assert_eq!(
                *recorder.0.read().expect("이벤트"),
                vec![DomainEvent::EstimateSubmitted(target.instrument().clone())]
            );
            let results = ai.results.read().expect("결과").clone();
            assert_eq!(
                results.last().expect("제출 결과")["recorded"],
                json!("estimate_only_no_order")
            );
            book.release(record.run());
            let _closed = shared.close().await;
        });
        std::fs::remove_dir_all(directory).expect("정리");
    }
}

#[cfg(test)]
mod news_linking_tests {
    use application::TrackedInstrument;
    use domain::{DisplayInstrumentName, InstrumentId, KnownMarket, Symbol, UntrustedText};
    use src_tauri::collected_links::TitleLinker;
    use src_tauri::holdings_link::InstrumentDirectory;
    use src_tauri::news_tracking::{MatchName, match_names};

    fn tracked(symbol: &str, market: KnownMarket, name: &str) -> TrackedInstrument {
        TrackedInstrument {
            symbol: Symbol::try_new(symbol).expect("종목"),
            market,
            name: DisplayInstrumentName::try_new(name).expect("이름"),
            aliases: Vec::new(),
        }
    }

    fn names() -> Vec<MatchName> {
        match_names(
            &[
                tracked("005930", KnownMarket::Kr, "삼성전자"),
                tracked("000660", KnownMarket::Kr, "SK하이닉스"),
                tracked("AAPL", KnownMarket::Us, "애플"),
            ],
            &[],
            &InstrumentDirectory::default(),
        )
    }

    fn linked(title: &str) -> Vec<String> {
        super::AliasTitleLinker
            .instruments_named(&UntrustedText::try_new(title).expect("제목"), &names())
            .iter()
            .map(|instrument| instrument.as_str().to_owned())
            .collect()
    }

    fn ids(symbols: &[&str]) -> Vec<String> {
        symbols
            .iter()
            .map(|symbol| {
                InstrumentId::try_new(symbol)
                    .expect("종목")
                    .as_str()
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn holding_names_and_codes_link_articles_without_any_alias_setup() {
        assert_eq!(linked("삼성전자, 3분기 영업익 10조"), ids(&["005930"]));
        assert_eq!(linked("SK하이닉스 HBM 공급 확대"), ids(&["000660"]));
        assert_eq!(linked("[특징주] 005930 외국인 순매수"), ids(&["005930"]));
        assert_eq!(linked("AAPL shares rise after event"), ids(&["AAPL"]));
        assert_eq!(linked("애플 주가 급등"), ids(&["AAPL"]));
        assert_eq!(linked("[특징주]삼성전자 급등"), ids(&["005930"]));
        assert_eq!(linked("[유]삼성전자 주요사항보고서"), ids(&["005930"]));
    }

    #[test]
    fn group_prefixes_and_short_common_names_do_not_link_unrelated_articles() {
        assert_eq!(
            linked("삼성바이오로직스 신공장 착공"),
            ids(&[]),
            "삼성 계열사"
        );
        assert_eq!(linked("삼성 그룹 인사 발표"), ids(&[]), "그룹명만");
        assert_eq!(linked("애플망고 수입 늘어"), ids(&[]), "다른 단어의 일부");
        assert_eq!(
            linked("올해 애플 신제품 공개 행사"),
            ids(&[]),
            "증권 문맥 없음"
        );
    }
}

#[cfg(test)]
mod research_source_tests {
    use application::{DataAvailability, Fundamentals, MacroSeries, SecretKey};
    use std::sync::Arc;
    use testkit_ports::memory::MemoryReply;
    use testkit_ports::system_fakes::{MemorySecretStore, SecretCall};

    fn clock() -> Arc<testkit_ports::SteppedClock> {
        Arc::new(testkit_ports::SteppedClock::new(
            broker_toss::TossTimestamp::try_from("2026-12-06T00:00:00Z")
                .expect("clock")
                .into_domain(),
        ))
    }

    fn keyless() -> Arc<MemorySecretStore> {
        let secrets = MemorySecretStore::default();
        for _ in 0..3_usize {
            secrets.script_load().push(MemoryReply::Memory);
        }
        Arc::new(secrets)
    }

    fn matches_load(call: &SecretCall, expected: SecretKey) -> bool {
        match call {
            SecretCall::Load(key) => *key == expected,
            SecretCall::Store(..) | SecretCall::Remove(..) => false,
        }
    }

    fn year_end() -> domain::CalendarDate {
        domain::CalendarDate::from_parts(
            domain::CalendarYear::new(2025_i32),
            domain::MonthNumber::new(12),
            domain::DayNumber::new(31),
        )
        .expect("날짜")
    }

    #[test]
    fn missing_dart_and_fred_keys_report_not_configured_without_any_request() {
        let symbol = domain::Symbol::try_new("005930").expect("종목");
        let dart_secrets = keyless();
        let dart = super::ProductFundamentals::new(&clock(), Arc::clone(&dart_secrets));
        let fred_secrets = keyless();
        let fred = super::ProductMacroSeries::new(&clock(), Arc::clone(&fred_secrets));
        let series = application::MacroSeriesId::try_new("DCOILWTICO").expect("계열");
        tauri::async_runtime::block_on(async {
            assert_eq!(
                dart.statements(&symbol, year_end()).await.expect("재무"),
                DataAvailability::NotConfigured
            );
            assert_eq!(
                dart.share_count(&symbol, year_end())
                    .await
                    .expect("주식 수"),
                DataAvailability::NotConfigured
            );
            assert_eq!(
                fred.daily_values(&series, year_end(), year_end())
                    .await
                    .expect("거시"),
                DataAvailability::NotConfigured
            );
        });
        assert!(dart.corp_map.try_read().expect("고유번호 맵").is_none());
        assert!(
            dart_secrets
                .calls()
                .iter()
                .all(|call| matches_load(call, SecretKey::DartApiKey))
        );
        assert!(
            fred_secrets
                .calls()
                .iter()
                .all(|call| matches_load(call, SecretKey::FredApiKey))
        );
    }
}

#[cfg(test)]
mod wake_collector_tests {
    use application::{
        AiReadPolicy, AliasName, Clock, CollectedEntry, CollectedObservation, ConditionalGet,
        DataAvailability, EventSubscriber, FeedCursor, FeedSource, InformationError,
        NewsDataSettings, NewsDataSettingsChange, NewsDataSettingsRepository, NewsFeed,
        NewsMetadata, PublicationTime, Retention, SecretValue, StockAlias, SubscriberFailure,
        UserAgentRequirement,
    };
    use domain::{
        DomainEvent, DomainEventKind, InstrumentId, MovePercent, NewsBurstCount, NewsItem,
        NewsSource, NormalizedUrl, UntrustedText, WakeThresholds,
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
            let database = store_sqlite::Database::open(
                &path,
                &SecretValue::new(vec![83; 32]),
                clock.as_ref(),
            )
            .expect("열기");
            assert!(shared.install(database).await.is_none());
            let _saved =
                NewsDataSettingsRepository::store(repositories.as_ref(), &saved_settings())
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
}

#[cfg(test)]
mod wake_trigger_store_tests {
    use application::{
        Clock, CollectedEntry, DailyMove, EventBusBuilder, EventSubscriber, LinkedArrival,
        NewsDataSettings, NewsDataSettingsChange, NewsDataSettingsRepository, Notification,
        PublicationTime, SecretValue, SubscriberFailure, WakeTriggerOutcome,
    };
    use domain::{
        Currency, Disclosure, DisclosureKey, DomainEvent, DomainEventKind, InstrumentId,
        KindReceiptNo, MovePercent, Nanosecond, NewsBurstCount, NewsItem, NewsSource,
        NormalizedUrl, NumericInput, OffsetSeconds, Price, ReceiptNo, Timestamp, UnixSeconds,
        UntrustedText, WakeThresholds,
    };
    use src_tauri::platform::notifier::{
        DisclosureUrgency, DisclosureUrgencyLookup, NotificationDispatch,
        NotificationEventSubscriber,
    };
    use src_tauri::wake_triggers::{
        ArrivalLog, PriceMoveInput, StoredTriggerUrgency, TriggerInputs, WakeTriggerHub,
        record_price_moves,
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
        src_tauri::database::prepare_directory(&path).expect("폴더");
        let database = store_sqlite::Database::open(
            &path,
            &SecretValue::new(vec![83; 32]),
            &FixedClock(now()),
        )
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
                StoredTriggerUrgency::new(Arc::clone(repositories)),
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
            StoredTriggerUrgency::new(repositories).urgency(&key("20261207000009")),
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
    fn one_urgent_disclosure_for_several_holdings_notifies_once() {
        tauri::async_runtime::block_on(async {
            let opened = opened("shared-disclosure").await;
            let dispatched = Arc::new(Dispatched::default());
            let published = Arc::new(Published::default());
            let events = bus(&opened.repositories, &dispatched, &published);
            let clock = FixedClock(now());
            let inputs = TriggerInputs {
                repositories: opened.repositories.as_ref(),
                clock: &clock,
                events: &events,
            };
            let mut shared = disclosure("20261207000005", "매매거래정지");
            shared.instruments = vec![id("005930"), id("005935")];
            let held = BTreeSet::from([id("005930"), id("005935")]);
            let outcomes = WakeTriggerHub::default()
                .record_arrivals(&inputs, &[shared], &held)
                .await
                .expect("기록");
            assert_eq!(seen(&outcomes), vec![Seen::Recorded, Seen::Recorded]);
            assert_eq!(published.0.read().expect("잠금").len(), 2);
            assert_eq!(
                dispatched.0.read().expect("잠금").as_slice(),
                &[Notification::UrgentDisclosure]
            );
        });
    }

    #[test]
    fn a_failed_round_is_retried_with_the_next_round() {
        tauri::async_runtime::block_on(async {
            let directory = std::path::PathBuf::from("../../../target/wake-triggers")
                .join(format!("retry-{}", std::process::id()));
            let _stale = std::fs::remove_dir_all(&directory);
            let shared = SharedDatabase::new();
            let cleanup = Opened {
                repositories: Arc::new(SqliteRepositories::new(shared.clone())),
                directory: directory.clone(),
            };
            let dispatched = Arc::new(Dispatched::default());
            let published = Arc::new(Published::default());
            let events = bus(&cleanup.repositories, &dispatched, &published);
            let clock = FixedClock(now());
            let inputs = TriggerInputs {
                repositories: cleanup.repositories.as_ref(),
                clock: &clock,
                events: &events,
            };
            let hub = WakeTriggerHub::default();
            let held = BTreeSet::from([id("005930")]);
            let first = [disclosure("20261207000001", "매매거래정지")];
            let Err(_unavailable) = hub.record_arrivals(&inputs, &first, &held).await else {
                panic!("저장소가 열리기 전에는 실패한다");
            };
            assert_eq!(published.0.read().expect("잠금").len(), 0);
            let path = store_sqlite::DatabasePath::new(directory.join("store.db"));
            src_tauri::database::prepare_directory(&path).expect("폴더");
            let database =
                store_sqlite::Database::open(&path, &SecretValue::new(vec![83; 32]), &clock)
                    .expect("열기");
            assert!(shared.install(database).await.is_none());
            let retried = hub
                .record_arrivals(&inputs, &[], &held)
                .await
                .expect("재시도");
            assert_eq!(seen(&retried), vec![Seen::Recorded]);
            assert_eq!(
                dispatched.0.read().expect("잠금").as_slice(),
                &[Notification::UrgentDisclosure]
            );
            let settled = hub
                .record_arrivals(&inputs, &[], &held)
                .await
                .expect("빈 회차");
            assert_eq!(seen(&settled), Vec::new());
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
}

#[cfg(test)]
mod price_move_assembly_tests {
    use application::{
        Clock, EventSubscriber, PortError, PortfolioRepository, QuoteObservation, SecretValue,
        SubscriberFailure,
    };
    use domain::{
        AccountId, AcquisitionPrice, BuyingPower, Candle, CandleObservation, CandlePeriod,
        CandleStatus, CandleTime, CommonShare, Currency, DisplayInstrumentName, DomainEvent,
        DomainEventKind, Holding, HoldingObservation, InstrumentId, KoreanMasterDetail,
        LiquidationTrading, ListingStatus, MasterCode, MasterInstrument, MasterInstrumentRow,
        MasterSecurityType, Money, Nanosecond, NumericInput, NxtTrading, OffsetSeconds, Ohlcv,
        Portfolio, Price, PriceAdjustment, Quantity, QuoteInstrument, Symbol, SyncOutcome,
        SyncRecord, TimeInterval, Timestamp, TradingSuspension, UnixSeconds,
    };
    use src_tauri::holdings_link::InstrumentDirectory;
    use src_tauri::ipc::instruments::{InstrumentMarket, InstrumentsIpcState};
    use src_tauri::ipc::state::{BoxFuture, ScreenState};
    use src_tauri::platform::notifier::{FilteredNotifier, NotificationPreferences};
    use src_tauri::platform::system_notification::SystemNotificationDelivery;
    use src_tauri::wake_triggers::record_app_price_moves;
    use std::collections::BTreeSet;
    use std::sync::{Arc, RwLock};
    use store_sqlite::{SharedDatabase, SqliteRepositories};

    const KST: i32 = 32_400;
    const DAY: i64 = 86_400;

    fn number(text: &str) -> NumericInput {
        NumericInput::try_new(text).expect("숫자")
    }

    fn price(text: &str) -> Price {
        Price::parse(&number(text), Currency::Krw).expect("가격")
    }

    fn money(text: &str, currency: Currency) -> Money {
        Money::parse(&number(text), currency).expect("금액")
    }

    fn local(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(KST),
        )
        .expect("시각")
    }

    fn samsung() -> MasterInstrument {
        MasterInstrument::try_new(MasterInstrumentRow {
            listing_market: MasterCode::try_new("KOSPI").expect("시장"),
            symbol: Symbol::try_new("005930").expect("심볼"),
            instrument_id: InstrumentId::try_new("inst-1").expect("ID"),
            name: DisplayInstrumentName::try_new("삼성전자").expect("이름"),
            security_type: MasterSecurityType::from_code(
                MasterCode::try_new("STOCK").expect("유형"),
            ),
            currency: Currency::Krw,
            listing_status: ListingStatus::Active,
            common_share: CommonShare::Common,
            korean_detail: Some(KoreanMasterDetail {
                liquidation: LiquidationTrading::Regular,
                krx: TradingSuspension::Clear,
                nxt: NxtTrading::Unsupported,
            }),
            observed_at: local(1_795_564_800),
        })
        .expect("마스터")
    }

    fn portfolio(now: Timestamp, current: &str) -> Portfolio {
        let holding = Holding::new(
            samsung().order_instrument().expect("종목"),
            Quantity::parse(&number("10")).expect("수량"),
            AcquisitionPrice::try_new(money("60000", Currency::Krw)).expect("평단"),
            HoldingObservation::new(Some(price(current)), None, now),
        )
        .expect("보유");
        Portfolio::new(
            vec![holding],
            BuyingPower::new(money("1000000", Currency::Krw), now),
            BuyingPower::new(money("0", Currency::Usd), now),
        )
        .expect("포트폴리오")
    }

    struct YesterdayClose(Timestamp);

    impl InstrumentMarket for YesterdayClose {
        fn quotes(
            &self,
            _instruments: Vec<QuoteInstrument>,
        ) -> BoxFuture<'_, Result<Vec<QuoteObservation>, PortError>> {
            Box::pin(std::future::ready(Ok(Vec::new())))
        }

        fn daily(
            &self,
            instrument: QuoteInstrument,
            _window: TimeInterval,
        ) -> BoxFuture<'_, Result<Vec<Candle>, PortError>> {
            let seconds = *self.0.utc_seconds().as_i64();
            let midnight = seconds
                .checked_add(i64::from(KST))
                .and_then(|shifted| shifted.checked_rem_euclid(DAY))
                .and_then(|into_day| seconds.checked_sub(into_day))
                .expect("자정");
            let close = price("65000");
            let candle = Candle::try_new(
                instrument.instrument_id().clone(),
                CandleTime::try_new(
                    local(midnight.checked_sub(DAY).expect("어제")),
                    CandlePeriod::Daily,
                )
                .expect("일봉"),
                PriceAdjustment::Raw,
                Ohlcv::try_new(
                    close,
                    close,
                    close,
                    close,
                    Quantity::parse(&number("0")).expect("거래량"),
                )
                .expect("OHLCV"),
                CandleObservation::new(self.0, CandleStatus::Finalized),
            )
            .expect("봉");
            Box::pin(std::future::ready(Ok(vec![candle])))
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

    fn moved(published: &Published) -> Vec<DomainEvent> {
        published.0.read().expect("잠금").clone()
    }

    struct Assembled {
        app: tauri::App<tauri::test::MockRuntime>,
        shared: SharedDatabase,
        portfolios: Arc<store_sqlite::SqlitePortfolioStore>,
        clock: Arc<platform_macos::SystemClock>,
        published: Arc<Published>,
    }

    fn assemble() -> Assembled {
        let shared = SharedDatabase::new();
        let repositories = Arc::new(SqliteRepositories::new(shared.clone()));
        let published = Arc::new(Published::default());
        let mut builder = application::EventBusBuilder::default();
        let _watch = builder.subscribe(
            BTreeSet::from([DomainEventKind::PriceMoved]),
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
        let _selected = toss.accounts.replace(vec![AccountId::new(413)]);
        let portfolios = Arc::clone(&toss.portfolios);
        let ports: src_tauri::ports::Ports<super::AppPortTypes> = super::product_ports(
            &repositories,
            (notifier, &toss),
            &clock,
            Arc::clone(&events),
            ai,
        );
        let screen = ScreenState::from_ports(&ports);
        let directory = InstrumentDirectory::default();
        directory.replace(&[samsung()]);
        let market: Arc<dyn InstrumentMarket> = Arc::new(YesterdayClose(clock.now()));
        let app = tauri::test::mock_builder()
            .manage(ports)
            .manage(screen)
            .manage(directory)
            .manage(Arc::clone(&repositories))
            .manage(InstrumentsIpcState::new(
                market,
                Arc::clone(&repositories),
                Arc::clone(&clock),
                events,
            ))
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("앱");
        Assembled {
            app,
            shared,
            portfolios,
            clock,
            published,
        }
    }

    async fn synced(
        app: &tauri::AppHandle<tauri::test::MockRuntime>,
        portfolios: &store_sqlite::SqlitePortfolioStore,
        at: Timestamp,
        current: &str,
    ) {
        let _recorded = portfolios
            .record(
                &AccountId::new(413),
                &SyncRecord::new(at, SyncOutcome::Complete(portfolio(at, current))),
            )
            .await
            .expect("동기화 기록");
        record_app_price_moves::<tauri::test::MockRuntime, super::AppPortTypes>(app).await;
    }

    #[test]
    fn a_synced_holding_that_moved_past_the_daily_percent_records_a_price_trigger() {
        let assembled = assemble();
        let folder = std::path::PathBuf::from("../../../target/wake-price-assembly")
            .join(format!("moves-{}", std::process::id()));
        let _stale = std::fs::remove_dir_all(&folder);
        tauri::async_runtime::block_on(async {
            let path = store_sqlite::DatabasePath::new(folder.join("store.db"));
            src_tauri::database::prepare_directory(&path).expect("폴더");
            let database = store_sqlite::Database::open(
                &path,
                &SecretValue::new(vec![61; 32]),
                assembled.clock.as_ref(),
            )
            .expect("열기");
            assert!(assembled.shared.install(database).await.is_none());
            let (app, portfolios) = (assembled.app.handle(), assembled.portfolios.as_ref());
            synced(app, portfolios, assembled.clock.now(), "66000").await;
            assert_eq!(moved(&assembled.published), Vec::new());
            synced(app, portfolios, assembled.clock.now(), "71400").await;
            let _closed = assembled.shared.close().await;
        });
        assert_eq!(
            moved(&assembled.published),
            vec![DomainEvent::PriceMoved(
                InstrumentId::try_new("inst-1").expect("ID")
            )]
        );
        let _cleaned = std::fs::remove_dir_all(&folder);
    }
}

#[cfg(test)]
mod wake_trigger_retry_tests {
    use application::{
        Clock, CollectedEntry, EventBusBuilder, EventSubscriber, LinkedArrival, Notification,
        PublicationTime, SecretValue, SubscriberFailure, WakeTriggerOutcome,
    };
    use domain::{
        Disclosure, DomainEvent, DomainEventKind, InstrumentId, KindReceiptNo, Nanosecond,
        NormalizedUrl, OffsetSeconds, ReceiptNo, Timestamp, UnixSeconds, UntrustedText,
    };
    use src_tauri::platform::notifier::{NotificationDispatch, NotificationEventSubscriber};
    use src_tauri::wake_triggers::{StoredTriggerUrgency, TriggerInputs, WakeTriggerHub};
    use std::collections::BTreeSet;
    use std::sync::{Arc, RwLock};
    use store_sqlite::{SharedDatabase, SqliteRepositories};

    struct FixedClock;

    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            Timestamp::from_parts(
                UnixSeconds::new(1_796_817_600),
                Nanosecond::new(0),
                OffsetSeconds::new(32_400),
            )
            .expect("시각")
        }
    }

    fn samsung() -> InstrumentId {
        InstrumentId::try_new("005930").expect("종목")
    }

    fn disclosure(raw: &str, title: &str) -> LinkedArrival {
        LinkedArrival {
            entry: CollectedEntry::Disclosure(Disclosure::new(
                ReceiptNo::Kind(KindReceiptNo::try_new(raw).expect("접수")),
                NormalizedUrl::try_new(&format!("https://kind.krx.co.kr/r/{raw}")).expect("주소"),
                UntrustedText::try_new(title).expect("제목"),
                None,
            )),
            published_at: PublicationTime::NotProvided,
            collected_at: FixedClock.now(),
            instruments: vec![samsung()],
        }
    }

    #[derive(Default)]
    struct Seen {
        notices: RwLock<Vec<Notification>>,
        events: RwLock<Vec<DomainEvent>>,
    }

    struct Notices(Arc<Seen>);

    impl NotificationDispatch for Notices {
        fn dispatch(&self, notification: Notification) -> Result<(), SubscriberFailure> {
            self.0
                .notices
                .write()
                .map_err(|_poison| SubscriberFailure::Unavailable)?
                .push(notification);
            Ok(())
        }
    }

    struct Events(Arc<Seen>);

    impl EventSubscriber for Events {
        fn on_event(&self, event: &DomainEvent) -> Result<(), SubscriberFailure> {
            self.0
                .events
                .write()
                .map_err(|_poison| SubscriberFailure::Unavailable)?
                .push(event.clone());
            Ok(())
        }
    }

    struct Store {
        shared: SharedDatabase,
        repositories: Arc<SqliteRepositories>,
        events: application::EventBus,
        seen: Arc<Seen>,
        directory: std::path::PathBuf,
    }

    impl Store {
        fn new(name: &str) -> Self {
            let directory = std::path::PathBuf::from("../../../target/wake-retry")
                .join(format!("{name}-{}", std::process::id()));
            let _stale = std::fs::remove_dir_all(&directory);
            let shared = SharedDatabase::new();
            let repositories = Arc::new(SqliteRepositories::new(shared.clone()));
            let seen = Arc::new(Seen::default());
            let mut builder = EventBusBuilder::default();
            let _notifier = builder.subscribe(
                NotificationEventSubscriber::<Notices, StoredTriggerUrgency>::subscribed_kinds(),
                NotificationEventSubscriber::new(
                    Notices(Arc::clone(&seen)),
                    StoredTriggerUrgency::new(Arc::clone(&repositories)),
                ),
            );
            let _watch = builder.subscribe(
                BTreeSet::from([DomainEventKind::DisclosureTriggerRecorded]),
                Events(Arc::clone(&seen)),
            );
            Self {
                shared,
                repositories,
                events: builder.build(),
                seen,
                directory,
            }
        }

        async fn open(&self) {
            let path = store_sqlite::DatabasePath::new(self.directory.join("store.db"));
            src_tauri::database::prepare_directory(&path).expect("폴더");
            let database =
                store_sqlite::Database::open(&path, &SecretValue::new(vec![83; 32]), &FixedClock)
                    .expect("열기");
            assert!(self.shared.install(database).await.is_none());
        }

        async fn settle(
            &self,
            hub: &WakeTriggerHub,
            arrivals: &[LinkedArrival],
        ) -> Option<Vec<WakeTriggerOutcome>> {
            let inputs = TriggerInputs {
                repositories: self.repositories.as_ref(),
                clock: &FixedClock,
                events: &self.events,
            };
            hub.record_arrivals(&inputs, arrivals, &BTreeSet::from([samsung()]))
                .await
                .ok()
        }

        fn counts(&self) -> (usize, usize) {
            (
                self.seen.notices.read().expect("잠금").len(),
                self.seen.events.read().expect("잠금").len(),
            )
        }
    }

    impl Drop for Store {
        fn drop(&mut self) {
            let _removed = std::fs::remove_dir_all(&self.directory);
        }
    }

    fn recorded(outcomes: &[WakeTriggerOutcome]) -> usize {
        outcomes
            .iter()
            .filter(|outcome| match outcome {
                WakeTriggerOutcome::Recorded(..) => true,
                WakeTriggerOutcome::AlreadyRecorded
                | WakeTriggerOutcome::DisclosureNotWaking(_)
                | WakeTriggerOutcome::NotTriggered(_) => false,
            })
            .count()
    }

    #[test]
    fn a_held_back_round_keeps_only_the_newest_five_hundred_arrivals() {
        tauri::async_runtime::block_on(async {
            let store = Store::new("cap");
            let hub = WakeTriggerHub::default();
            let mut arrivals = vec![disclosure("20261207100000", "매매거래정지")];
            arrivals.extend(
                (1_u16..=500_u16)
                    .map(|index| disclosure(&format!("2026120720{index:04}"), "분기보고서")),
            );
            assert_eq!(store.settle(&hub, &arrivals).await, None);
            store.open().await;
            let retried = store.settle(&hub, &[]).await.expect("재시도");
            assert_eq!(retried.len(), 500);
            assert_eq!(recorded(&retried), 0);
            assert_eq!(store.counts(), (0, 0));
            let _closed = store.shared.close().await;
        });
    }

    #[test]
    fn a_partly_recorded_round_is_retried_without_repeating_triggers_or_notices() {
        tauri::async_runtime::block_on(async {
            let store = Store::new("partial");
            let hub = WakeTriggerHub::default();
            let first = disclosure("20261207300001", "매매거래정지");
            let second = disclosure("20261207300002", "매매거래정지");
            store.open().await;
            let opening = store
                .settle(&hub, std::slice::from_ref(&first))
                .await
                .expect("기록");
            assert_eq!(recorded(&opening), 1);
            let _interrupted = store.shared.close().await;
            assert_eq!(store.settle(&hub, &[first, second]).await, None);
            store.open().await;
            let retried = store.settle(&hub, &[]).await.expect("재시도");
            assert_eq!(retried.len(), 2);
            assert_eq!(recorded(&retried), 1);
            assert_eq!(store.counts(), (2, 2));
            assert_eq!(store.settle(&hub, &[]).await, Some(Vec::new()));
            let _closed = store.shared.close().await;
        });
    }
}

#[cfg(test)]
mod t17_o11_o25_tests {
    mod unknown_orders;

    use std::collections::BTreeSet;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, RwLock};
    use std::time::Duration;

    use application::{
        EventBus, EventBusBuilder, EventSubscriber, SecretKey, SecretStore, SecretValue,
        SubscriberFailure, SystemPortError, WriteCompleted,
    };
    use approval_command::ports::{
        PreparedSubmissionRecord, SubmissionResponseRecord, SubmissionResponseStatus,
    };
    use domain::{
        AccountId, BrokerOrderId, ClientOrderId, CommonShare, Currency, DisplayInstrumentName,
        DomainEvent, DomainEventKind, InstrumentId, KnownMarket, KoreanMasterDetail,
        LargeOrderConfirmation, LiquidationTrading, ListingStatus, MasterCode, MasterInstrument,
        MasterInstrumentFacts, MasterInstrumentRow, MasterSecurityType, Nanosecond, NumericInput,
        NxtTrading, OffsetSeconds, OrderSide, OrderTerms, Price, ProposalId, Quantity,
        ReconciliationIssue, ReconciliationStatus, SpanSeconds, Symbol, TimeSpan, Timestamp,
        TradingSuspension, UnixSeconds, WholeOrderQuantity,
    };
    use src_tauri::broker_link::AccountSlot;
    use src_tauri::holdings_link::HoldingsSync;
    use src_tauri::ipc::self_check::{SelfCheckBoard, UiCheckDetail, UiCheckKind};
    use src_tauri::ipc::state::BoxFuture;
    use src_tauri::order_tracking::{
        EmptyPreparedReader, HybridSubmissionLedger, ObservedReconciliation,
        OrderSubmissionJournal, OrderTrackingBackend, OrderTrackingService, RefreshHealth,
    };
    use src_tauri::toss_link::SharedClock;
    use src_tauri::toss_stream::{
        NoSymbolTargets, StreamRuntimeState, StreamSymbolTargets, TossStreamRuntime,
    };
    use testkit::{FakeWsServer, FakeWsSessionPlan, FakeWsStep, WsUpgradeReply, serve_sequence};
    use testkit_ports::SteppedClock;
    use tokio::sync::mpsc;

    use super::{TossStreamRenewal, TossWsBridge};

    async fn unknown_test_broker(port: u16) -> Arc<impl application::BrokerRead> {
        let clock = Arc::new(SteppedClock::new(at(1_795_570_000)));
        let bus = Arc::new(EventBusBuilder::default().build());
        let http = broker_toss::TossHttpClient::new(
            &broker_toss::TossEndpoint::local(port).expect("ep"),
            Arc::<SteppedClock>::clone(&clock),
            Arc::new(ClockAdvancingWait(Arc::clone(&clock))),
        )
        .expect("http");
        let tokens = broker_toss::TokenManager::new(
            http,
            seeded_secrets().await,
            SharedClock(Arc::clone(&clock)),
            TossStreamRenewal::default(),
            Arc::clone(&bus),
        );
        let master = MasterInstrumentFacts::try_new(vec![samsung_master()]).expect("master");
        Arc::new(broker_toss::TossAccountRead::new(
            tokens,
            SharedClock(Arc::clone(&clock)),
            master,
        ))
    }

    async fn unknown_test_store() -> (
        Arc<store_sqlite::SqliteRepositories>,
        Arc<platform_macos::SystemClock>,
    ) {
        let shared = store_sqlite::SharedDatabase::new();
        let path = store_sqlite::DatabasePath::new(
            std::path::PathBuf::from("../../../target/pr7b-unknown")
                .join(std::process::id().to_string())
                .join("test.db"),
        );
        src_tauri::database::prepare_directory(&path).expect("테스트 폴더");
        let clock = platform_macos::SystemClock::new().expect("시계");
        let db = store_sqlite::Database::open(&path, &SecretValue::new(vec![87_u8; 32]), &clock)
            .expect("테스트 DB");
        assert!(shared.install(db).await.is_none());
        (
            Arc::new(store_sqlite::SqliteRepositories::new(shared)),
            Arc::new(clock),
        )
    }

    #[derive(Debug, Default)]
    struct InMemorySecrets(tokio::sync::Mutex<Vec<(SecretKey, Vec<u8>)>>);

    impl SecretStore for InMemorySecrets {
        async fn load(&self, key: SecretKey) -> Result<Option<SecretValue>, SystemPortError> {
            let value = self
                .0
                .lock()
                .await
                .iter()
                .find(|(stored, _)| *stored == key)
                .map(|(_, bytes)| SecretValue::new(bytes.clone()));
            Ok(value)
        }

        async fn store(
            &self,
            key: SecretKey,
            value: SecretValue,
        ) -> Result<WriteCompleted, SystemPortError> {
            let mut guard = self.0.lock().await;
            guard.retain(|(stored, _)| *stored != key);
            guard.push((key, value.as_exposed_secret().to_vec()));
            Ok(WriteCompleted)
        }

        async fn remove(&self, key: SecretKey) -> Result<WriteCompleted, SystemPortError> {
            self.0.lock().await.retain(|(stored, _)| *stored != key);
            Ok(WriteCompleted)
        }
    }

    #[derive(Debug)]
    struct ClockAdvancingWait(Arc<SteppedClock>);

    impl broker_toss::RequestWait for ClockAdvancingWait {
        fn wait(&self, duration: Duration) -> BoxFuture<'_, ()> {
            let secs = duration.as_secs().max(1);
            if let Ok(span) = TimeSpan::try_new(SpanSeconds::new(secs), Nanosecond::new(0)) {
                let _advanced = self.0.advance_by(span);
            }
            Box::pin(std::future::ready(()))
        }
    }

    struct EventCollector(mpsc::UnboundedSender<DomainEvent>);

    impl EventSubscriber for EventCollector {
        fn on_event(&self, event: &DomainEvent) -> Result<(), SubscriberFailure> {
            let _sent = self.0.send(event.clone());
            Ok(())
        }
    }

    struct EventLog(Arc<RwLock<Vec<DomainEvent>>>);

    impl EventSubscriber for EventLog {
        fn on_event(&self, event: &DomainEvent) -> Result<(), SubscriberFailure> {
            match self.0.write() {
                Ok(mut guard) => {
                    guard.push(event.clone());
                    Ok(())
                }
                Err(_) => Err(SubscriberFailure::Unavailable),
            }
        }
    }

    struct CountingHoldingsSync(AtomicUsize);

    impl HoldingsSync for CountingHoldingsSync {
        fn sync(&self) -> BoxFuture<'_, ()> {
            let _prev = self.0.fetch_add(1, Ordering::SeqCst);
            Box::pin(std::future::ready(()))
        }
    }

    struct FixedTargets(Vec<(KnownMarket, Symbol)>);

    impl StreamSymbolTargets for FixedTargets {
        fn symbols(&self) -> BoxFuture<'_, Vec<(KnownMarket, Symbol)>> {
            let list = self.0.clone();
            Box::pin(std::future::ready(list))
        }
    }

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각")
    }

    fn samsung_master() -> MasterInstrument {
        MasterInstrument::try_new(MasterInstrumentRow {
            listing_market: MasterCode::try_new("KOSPI").expect("시장"),
            symbol: Symbol::try_new("005930").expect("종목"),
            instrument_id: InstrumentId::try_new("kr-005930").expect("내부ID"),
            name: DisplayInstrumentName::try_new("예시전자").expect("종목명"),
            security_type: MasterSecurityType::from_code(
                MasterCode::try_new("STOCK").expect("유형"),
            ),
            currency: Currency::Krw,
            listing_status: ListingStatus::Active,
            common_share: CommonShare::Common,
            korean_detail: Some(KoreanMasterDetail {
                liquidation: LiquidationTrading::Regular,
                krx: TradingSuspension::Clear,
                nxt: NxtTrading::Supported(TradingSuspension::Clear),
            }),
            observed_at: at(1_795_566_000),
        })
        .expect("마스터")
    }

    fn http_json(status: u16, reason: &str, body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    fn token_ok(value: &str) -> Vec<u8> {
        http_json(
            200,
            "OK",
            &format!(r#"{{"access_token":"{value}","token_type":"Bearer","expires_in":3600}}"#),
        )
    }

    fn fixture_response(name: &str) -> Vec<u8> {
        let path = std::path::Path::new("src/order_tracking/fixtures").join(name);
        let body = std::fs::read_to_string(path).expect("fixture json");
        http_json(200, "OK", &body)
    }

    fn order_detail(row: &serde_json::Value) -> Vec<u8> {
        http_json(
            200,
            "OK",
            &serde_json::json!({ "result": row, "error": null }).to_string(),
        )
    }

    fn kr_order(order_id: &str, status: &str, qty: &str, filled_qty: &str) -> serde_json::Value {
        let filled = filled_qty != "0";
        serde_json::json!({
            "orderId": order_id,
            "symbol": "005930",
            "side": "BUY",
            "orderType": "LIMIT",
            "timeInForce": "DAY",
            "status": status,
            "price": "71200",
            "quantity": qty,
            "orderAmount": null,
            "currency": "KRW",
            "orderedAt": "2026-11-25T09:30:00+09:00",
            "canceledAt": null,
            "execution": {
                "filledQuantity": filled_qty,
                "averageFilledPrice": if filled { serde_json::json!("71200") } else { serde_json::Value::Null },
                "filledAmount": if filled { serde_json::json!("213600") } else { serde_json::Value::Null },
                "commission": null,
                "tax": null,
                "filledAt": if filled { serde_json::json!("2026-11-25T09:31:00+09:00") } else { serde_json::Value::Null },
                "settlementDate": null
            }
        })
    }

    async fn seeded_secrets() -> InMemorySecrets {
        let store = InMemorySecrets::default();
        store
            .store(SecretKey::TossClientId, SecretValue::new(b"cid".to_vec()))
            .await
            .expect("id");
        store
            .store(
                SecretKey::TossClientSecret,
                SecretValue::new(b"csec".to_vec()),
            )
            .await
            .expect("sec");
        store
    }

    fn fast_ws_config() -> broker_toss::WsConfig {
        broker_toss::WsConfig {
            keepalive_interval: Duration::from_secs(3600),
            idle_timeout: Duration::from_secs(7200),
            max_connections_per_account: 2,
            initial_backoff: Duration::from_millis(5),
            max_backoff: Duration::from_millis(10),
            reader_queue_capacity: 64,
        }
    }

    fn ws_bus() -> (Arc<EventBus>, mpsc::UnboundedReceiver<DomainEvent>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut builder = EventBusBuilder::default();
        builder.subscribe(
            BTreeSet::from([
                DomainEventKind::PriceUpdated,
                DomainEventKind::OrderFilled,
                DomainEventKind::OrderCancelled,
                DomainEventKind::OrderModified,
                DomainEventKind::BrokerConnectionChanged,
            ]),
            EventCollector(tx),
        );
        (Arc::new(builder.build()), rx)
    }

    async fn recv_matching(
        rx: &mut mpsc::UnboundedReceiver<DomainEvent>,
        expected: &DomainEvent,
    ) -> bool {
        while let Some(seen) = rx.recv().await {
            if &seen == expected {
                return true;
            }
        }
        false
    }

    async fn wait_for_event(
        rx: &mut mpsc::UnboundedReceiver<DomainEvent>,
        expected: &DomainEvent,
    ) -> bool {
        tokio::time::timeout(Duration::from_secs(3), recv_matching(rx, expected)).await == Ok(true)
    }

    fn build_stream_runtime(
        (http_port, ws_port): (u16, u16),
        clock: &Arc<SteppedClock>,
        bus: &Arc<EventBus>,
        accounts: AccountSlot,
        targets: Arc<dyn StreamSymbolTargets>,
    ) -> (Arc<TossStreamRuntime>, broker_toss::TossHttpClient) {
        let http_ep = broker_toss::TossEndpoint::local(http_port).expect("http ep");
        let ws_ep = broker_toss::TossWsEndpoint::local(ws_port).expect("ws ep");
        let empty_master = Arc::new(MasterInstrumentFacts::try_new(Vec::new()).expect("empty"));
        let ws_http = broker_toss::TossHttpClient::new(
            &http_ep,
            Arc::<SteppedClock>::clone(clock),
            Arc::new(ClockAdvancingWait(Arc::clone(clock))),
        )
        .expect("ws http");
        let ws_client = Arc::new(broker_toss::TossWsClient::new(
            broker_toss::TossWsDeps {
                connector: broker_toss::TossWsConnector::new(&ws_ep).expect("connector"),
                http: ws_http,
                clock: Arc::<SteppedClock>::clone(clock),
                wait: Arc::new(broker_toss::TokioRequestWait),
                master: empty_master,
                bus: Arc::clone(bus),
                slot_pool: Arc::new(broker_toss::WsAccountSlotPool::new(2)),
            },
            fast_ws_config(),
        ));
        let token_http = broker_toss::TossHttpClient::new(
            &http_ep,
            Arc::<SteppedClock>::clone(clock),
            Arc::new(ClockAdvancingWait(Arc::clone(clock))),
        )
        .expect("token http");
        (
            Arc::new(TossStreamRuntime::new(
                Arc::new(TossWsBridge(ws_client)),
                accounts,
                targets,
            )),
            token_http,
        )
    }

    fn live_ws_server() -> FakeWsServer {
        let trade_frame = serde_json::json!({
            "type": "message",
            "topic": "trade:kr:005930",
            "data": {"price": "72600", "volume": "5"}
        })
        .to_string();
        let order_notice = serde_json::json!({
            "type": "message",
            "topic": "personal:order:21",
            "data": {"eventType": "FILL", "order": {"id": "ord-ws-1"}}
        })
        .to_string();
        FakeWsServer::start(vec![FakeWsSessionPlan {
            upgrade: WsUpgradeReply::Accept,
            steps: vec![
                FakeWsStep::ExpectText,
                FakeWsStep::SendText(trade_frame),
                FakeWsStep::SendText(order_notice),
                FakeWsStep::WaitClientClose,
            ],
        }])
        .expect("ws")
    }

    fn live_renewal(runtime: Arc<TossStreamRuntime>) -> TossStreamRenewal {
        let renewal = TossStreamRenewal::default();
        renewal.bind(runtime);
        renewal
    }

    #[test]
    fn t17_live_stream_delivers_quotes_and_fills_and_shuts_down_cleanly() {
        tauri::async_runtime::block_on(async {
            let empty_page = fixture_response("empty_page.json");
            let filled_page = fixture_response("ws_filled_page.json");
            let http_server = serve_sequence(vec![
                token_ok("tok-live-ws"),
                empty_page.clone(),
                empty_page.clone(),
                empty_page,
                filled_page,
            ])
            .expect("http");
            let ws_server = live_ws_server();
            let clock = Arc::new(SteppedClock::new(at(1_800_000_000)));
            let (bus, mut events) = ws_bus();
            let account = AccountId::new(21);
            let targets = Arc::new(FixedTargets(vec![(
                KnownMarket::Kr,
                Symbol::try_new("005930").expect("sym"),
            )]));
            let (runtime, token_http) = build_stream_runtime(
                (http_server.port(), ws_server.port()),
                &clock,
                &bus,
                AccountSlot::with(vec![account.clone()]),
                targets,
            );
            runtime.replace_market_master(
                MasterInstrumentFacts::try_new(vec![samsung_master()]).expect("facts"),
            );
            let manager = broker_toss::TokenManager::new(
                token_http,
                seeded_secrets().await,
                SharedClock(Arc::clone(&clock)),
                live_renewal(Arc::clone(&runtime)),
                bus,
            );
            let lease = manager.token().await.expect("token");
            assert_eq!(lease.secret().as_exposed_secret(), b"tok-live-ws");
            assert_eq!(runtime.state(), StreamRuntimeState::Connected);
            assert!(runtime.is_connected().await);
            let expected_price =
                DomainEvent::PriceUpdated(InstrumentId::try_new("kr-005930").expect("id"));
            assert!(wait_for_event(&mut events, &expected_price).await);
            assert!(wait_for_event(&mut events, &DomainEvent::OrderFilled(account)).await);
            runtime.shutdown().await;
            assert_eq!(runtime.state(), StreamRuntimeState::Shutdown);
            assert!(!runtime.is_connected().await);
            assert_eq!(ws_server.finish().expect("ws").len(), 1);
            assert_eq!(http_server.finish().expect("http").len(), 5);
        });
    }

    #[test]
    fn t17_upgrade_failure_and_missing_keys_fall_back_safely() {
        tauri::async_runtime::block_on(async {
            let http_server = serve_sequence(vec![token_ok("tok-rest-fallback")]).expect("http");
            let ws_server = FakeWsServer::start(vec![FakeWsSessionPlan {
                upgrade: WsUpgradeReply::Reject {
                    status: 503,
                    reason: "Service Unavailable",
                    body: String::new(),
                },
                steps: Vec::new(),
            }])
            .expect("ws");
            let clock = Arc::new(SteppedClock::new(at(1_800_000_000)));
            let (bus, _events) = ws_bus();
            let (runtime, token_http) = build_stream_runtime(
                (http_server.port(), ws_server.port()),
                &clock,
                &bus,
                AccountSlot::default(),
                Arc::new(NoSymbolTargets),
            );
            let manager = broker_toss::TokenManager::new(
                token_http,
                seeded_secrets().await,
                SharedClock(Arc::clone(&clock)),
                live_renewal(Arc::clone(&runtime)),
                Arc::clone(&bus),
            );
            let lease = manager.token().await.expect("rest token succeeds");
            assert_eq!(lease.secret().as_exposed_secret(), b"tok-rest-fallback");
            assert_eq!(runtime.state(), StreamRuntimeState::FallbackRest);
            assert!(!runtime.is_connected().await);
            runtime.shutdown().await;
            assert_eq!(ws_server.finish().expect("ws").len(), 1);
            assert_eq!(http_server.finish().expect("http").len(), 1);

            let idle_http = serve_sequence(Vec::new()).expect("idle http");
            let idle_ws = FakeWsServer::start(Vec::new()).expect("idle ws");
            let (idle_rt, idle_token_http) = build_stream_runtime(
                (idle_http.port(), idle_ws.port()),
                &clock,
                &bus,
                AccountSlot::default(),
                Arc::new(NoSymbolTargets),
            );
            let idle_mgr = broker_toss::TokenManager::new(
                idle_token_http,
                InMemorySecrets::default(),
                SharedClock(clock),
                live_renewal(Arc::clone(&idle_rt)),
                bus,
            );
            assert_eq!(
                idle_mgr.token().await.err(),
                Some(broker_toss::TokenError::MissingCredentials)
            );
            assert_eq!(idle_rt.state(), StreamRuntimeState::Idle);
            idle_rt.shutdown().await;
        });
    }

    type TestService = OrderTrackingService<
        broker_toss::TossAccountRead<InMemorySecrets, SharedClock<SteppedClock>, TossStreamRenewal>,
        HybridSubmissionLedger,
        SteppedClock,
    >;

    struct OrderTrackingHarness {
        service: TestService,
        journal: Arc<OrderSubmissionJournal>,
        board: SelfCheckBoard,
        sync: Arc<CountingHoldingsSync>,
        seen: Arc<RwLock<Vec<DomainEvent>>>,
    }

    fn prepared_record(
        client_id: &str,
        qty: &str,
        prepared_at: Timestamp,
    ) -> PreparedSubmissionRecord {
        let client_order_id = ClientOrderId::try_new(client_id).expect("cid");
        let quantity = WholeOrderQuantity::try_new(
            Quantity::parse(&NumericInput::try_new(qty).expect("q")).expect("qty"),
        )
        .expect("whole");
        let price = domain::KrOrderPrice::try_new(
            Price::parse(&NumericInput::try_new("71200").expect("p"), Currency::Krw)
                .expect("price"),
        )
        .expect("kr price");
        PreparedSubmissionRecord {
            proposal_id: ProposalId::new(client_order_id.clone()),
            client_order_id,
            account_id: AccountId::new(7),
            instrument: samsung_master().order_instrument().expect("inst"),
            terms: OrderTerms::KrLimit {
                side: OrderSide::Buy,
                quantity,
                price,
            },
            large_order: LargeOrderConfirmation::NotRequired,
            prepared_at,
        }
    }

    fn record_accepted(
        journal: &OrderSubmissionJournal,
        client_id: &str,
        broker_id: &str,
        qty: &str,
        prepared_at: Timestamp,
    ) -> Option<(AccountId, BrokerOrderId)> {
        journal.record_prepared(&prepared_record(client_id, qty, prepared_at));
        journal.record_outcome(&SubmissionResponseRecord {
            client_order_id: ClientOrderId::try_new(client_id).expect("cid"),
            recorded_at: at(prepared_at.utc_seconds().as_i64().saturating_add(10)),
            status: SubmissionResponseStatus::Accepted {
                broker_order_id: BrokerOrderId::try_new(broker_id).expect("bid"),
            },
        })
    }

    async fn setup_tracking(port: u16) -> OrderTrackingHarness {
        let clock = Arc::new(SteppedClock::new(at(1_795_570_000)));
        let seen = Arc::new(RwLock::new(Vec::new()));
        let mut builder = EventBusBuilder::default();
        builder.subscribe(
            BTreeSet::from([
                DomainEventKind::OrderFilled,
                DomainEventKind::OrderCancelled,
                DomainEventKind::SelfCheckChanged,
            ]),
            EventLog(Arc::clone(&seen)),
        );
        let bus = Arc::new(builder.build());
        let http = broker_toss::TossHttpClient::new(
            &broker_toss::TossEndpoint::local(port).expect("ep"),
            Arc::<SteppedClock>::clone(&clock),
            Arc::new(ClockAdvancingWait(Arc::clone(&clock))),
        )
        .expect("http");
        let tokens = broker_toss::TokenManager::new(
            http,
            seeded_secrets().await,
            SharedClock(Arc::clone(&clock)),
            TossStreamRenewal::default(),
            Arc::clone(&bus),
        );
        let master = MasterInstrumentFacts::try_new(vec![samsung_master()]).expect("master");
        let broker = Arc::new(broker_toss::TossAccountRead::new(
            tokens,
            SharedClock(Arc::clone(&clock)),
            master,
        ));
        let journal = Arc::new(OrderSubmissionJournal::new());
        let ledger = Arc::new(HybridSubmissionLedger::new(
            Arc::new(EmptyPreparedReader),
            Arc::clone(&journal),
        ));
        let board = SelfCheckBoard::new(Arc::<SteppedClock>::clone(&clock), Arc::clone(&bus));
        let sync = Arc::new(CountingHoldingsSync(AtomicUsize::new(0)));
        let service = OrderTrackingService::new(
            broker,
            ledger,
            clock,
            Arc::clone(&bus),
            AccountSlot::with(vec![AccountId::new(7)]),
        )
        .with_board(board.clone())
        .with_holdings_sync(Arc::<CountingHoldingsSync>::clone(&sync));
        OrderTrackingHarness {
            service,
            journal,
            board,
            sync,
            seen,
        }
    }

    async fn assert_mismatch_detected(harness: &OrderTrackingHarness) {
        let _missing = record_accepted(
            &harness.journal,
            "cli-missing",
            "ord-missing",
            "5",
            at(1_795_566_600),
        );
        let ObservedReconciliation::Checked(mismatch) =
            harness.service.reconcile_now().await.expect("mismatch")
        else {
            panic!("expected mismatch report");
        };
        assert_eq!(mismatch.status(), ReconciliationStatus::Mismatched);
        assert_eq!(
            mismatch.issues(),
            &[ReconciliationIssue::AcceptedButMissing {
                client_order_id: ClientOrderId::try_new("cli-missing").expect("cid"),
                broker_order_id: BrokerOrderId::try_new("ord-missing").expect("bid"),
            }]
        );
        assert!(harness.board.records().iter().any(|rec| {
            rec.check == UiCheckKind::OrderReconciliation
                && rec.detail == UiCheckDetail::OrderReconciliationMismatched
        }));
    }

    #[test]
    fn o11_o25_track_orders_and_reconcile_mismatches_end_to_end() {
        tauri::async_runtime::block_on(async {
            let filled = kr_order("ord-100", "FILLED", "3", "3");
            let empty_page = fixture_response("empty_page.json");
            let filled_page = fixture_response("filled_kr_page.json");
            let server = serve_sequence(vec![
                token_ok("tok-track"),
                order_detail(&filled),
                empty_page.clone(),
                filled_page.clone(),
                empty_page,
                filled_page,
            ])
            .expect("server");
            let harness = setup_tracking(server.port()).await;
            let tracked = record_accepted(
                &harness.journal,
                "cli-100",
                "ord-100",
                "3",
                at(1_795_566_500),
            );
            assert_eq!(
                tracked,
                Some((
                    AccountId::new(7),
                    BrokerOrderId::try_new("ord-100").expect("bid")
                ))
            );
            harness
                .service
                .track_order(
                    AccountId::new(7),
                    BrokerOrderId::try_new("ord-100").expect("bid"),
                )
                .await;
            assert!(harness.sync.0.load(Ordering::SeqCst) >= 1);
            assert!(
                harness
                    .seen
                    .read()
                    .expect("lock")
                    .contains(&DomainEvent::OrderFilled(AccountId::new(7)))
            );
            let ObservedReconciliation::Checked(consistent) = harness
                .service
                .latest_reconciliation()
                .await
                .expect("reconciled")
            else {
                panic!("expected checked report");
            };
            assert_eq!(consistent.status(), ReconciliationStatus::Consistent);
            assert_eq!(consistent.issues(), []);
            assert_mismatch_detected(&harness).await;
            assert_eq!(server.finish().expect("server").len(), 6);
        });
    }

    #[test]
    fn o11_load_order_history_surfaces_partial_refresh_failure() {
        tauri::async_runtime::block_on(async {
            let server = serve_sequence(vec![
                token_ok("tok-history"),
                fixture_response("pending_kr_page.json"),
                fixture_response("empty_page.json"),
                http_json(
                    400,
                    "Bad Request",
                    r#"{"error":{"code":"invalid-request"}}"#,
                ),
            ])
            .expect("server");
            let harness = setup_tracking(server.port()).await;
            let history = harness.service.load_order_history().await.expect("history");
            assert_eq!(history.rows.len(), 1);
            assert_eq!(history.refresh, RefreshHealth::PartialFailure);
            assert_eq!(server.finish().expect("server").len(), 4);
        });
    }

    #[test]
    fn o25_latest_reconciliation_retries_immediately_after_failed_cache() {
        tauri::async_runtime::block_on(async {
            let empty_page = fixture_response("empty_page.json");
            let server = serve_sequence(vec![
                token_ok("tok-retry"),
                http_json(
                    400,
                    "Bad Request",
                    r#"{"error":{"code":"invalid-request"}}"#,
                ),
                empty_page.clone(),
                empty_page,
            ])
            .expect("server");
            let harness = setup_tracking(server.port()).await;
            let first = harness
                .service
                .latest_reconciliation()
                .await
                .expect("failed");
            match first {
                ObservedReconciliation::Failed { .. } => {}
                ObservedReconciliation::Checked(_) => panic!("expected failed reconciliation"),
            }
            let ObservedReconciliation::Checked(recovered) = harness
                .service
                .latest_reconciliation()
                .await
                .expect("recovered")
            else {
                panic!("expected recovered reconciliation");
            };
            assert_eq!(recovered.status(), ReconciliationStatus::Consistent);
            assert_eq!(server.finish().expect("server").len(), 4);
        });
    }
}

#[cfg(test)]
mod pr5_live_sources_tests {
    use application::{
        DART_DAILY_CALL_LIMIT, DartCallCount, DartDailyUsage, DataAvailability, DiagnosticsSink,
        EventBus, Fundamentals, FundamentalsReading, MacroSeries, MacroSeriesId, MacroSource,
        MarketToolReads, NewsDataSettings, NewsDataSettingsChange, NewsDataSettingsRepository,
        OptionalMacroSecret, OptionalSecretStore, OverviewItem, OverviewUnit, PortError,
        PortErrorKind, ReadEndpoint, RetryDelay, SecretKey, SecretStore, SecretValue, SourceState,
        SourceStatus, SourceStatusRepository, SourceSwitch, SystemPortError, UnavailableCause,
        ValueProvenance, WriteCompleted, read_annual_fundamentals,
    };
    use domain::{
        CalendarDate, CalendarYear, DataSource, DayNumber, KnownMarket, MarketIndicatorQuote,
        MasterCode, MonthNumber, NumericInput, Ratio, Symbol, Timestamp,
    };
    use src_tauri::broker_link::BrokerMarketTools;
    use src_tauri::platform::dart_usage::DartUsageMeter;
    use src_tauri::remembered_fundamentals::{FundamentalsGate, RememberedFundamentals};
    use std::collections::BTreeMap;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, RwLock};
    use std::time::Duration;
    use testkit::serve_sequence;
    use testkit_ports::scripted::{ScriptedBrokerRead, ScriptedMarketInfo};

    struct AutoClock {
        base_unix: i64,
        elapsed_nanos: AtomicU64,
    }

    impl AutoClock {
        fn new(start: Timestamp) -> Self {
            Self {
                base_unix: *start.utc_seconds().as_i64(),
                elapsed_nanos: AtomicU64::new(0),
            }
        }
    }

    impl application::Clock for AutoClock {
        fn now(&self) -> Timestamp {
            let added = self
                .elapsed_nanos
                .load(Ordering::SeqCst)
                .checked_div(1_000_000_000)
                .and_then(|secs| i64::try_from(secs).ok())
                .unwrap_or(0);
            Timestamp::from_parts(
                domain::UnixSeconds::new(self.base_unix.saturating_add(added)),
                domain::Nanosecond::new(0),
                domain::OffsetSeconds::new(0),
            )
            .expect("ts")
        }
    }

    impl sources::SourceWait for AutoClock {
        fn wait(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            let delta = u64::try_from(duration.as_nanos()).expect("nanos");
            self.elapsed_nanos
                .fetch_add(delta.max(1_000_000_000), Ordering::SeqCst);
            Box::pin(std::future::ready(()))
        }
    }

    struct SinkNoop;

    impl DiagnosticsSink for SinkNoop {
        fn record(&self, _event: &application::DiagnosticEvent) {}
    }

    struct MemoryNewsRepo(RwLock<NewsDataSettings>);

    impl Default for MemoryNewsRepo {
        fn default() -> Self {
            Self(RwLock::new(NewsDataSettings::initial()))
        }
    }

    impl MemoryNewsRepo {
        fn disable(&self, source: DataSource) {
            self.0
                .write()
                .expect("lock")
                .apply(NewsDataSettingsChange::Source(source, SourceSwitch::Off))
                .expect("apply");
        }
    }

    impl NewsDataSettingsRepository for MemoryNewsRepo {
        fn load(
            &self,
        ) -> impl Future<Output = Result<Option<NewsDataSettings>, SystemPortError>> + Send
        {
            std::future::ready(Ok(Some(self.0.read().expect("lock").clone())))
        }

        fn store(
            &self,
            settings: &NewsDataSettings,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            *self.0.write().expect("lock") = settings.clone();
            std::future::ready(Ok(WriteCompleted))
        }
    }

    #[derive(Default)]
    struct MemoryStatusRepo(RwLock<BTreeMap<DataSource, SourceStatus>>);

    impl SourceStatusRepository for MemoryStatusRepo {
        fn find(
            &self,
            source: DataSource,
        ) -> impl Future<Output = Result<Option<SourceStatus>, SystemPortError>> + Send {
            std::future::ready(Ok(self.0.read().expect("lock").get(&source).copied()))
        }

        fn list_all(
            &self,
        ) -> impl Future<Output = Result<Vec<SourceStatus>, SystemPortError>> + Send {
            std::future::ready(Ok(self.0.read().expect("lock").values().copied().collect()))
        }

        fn save(
            &self,
            status: &SourceStatus,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            let _prev = self
                .0
                .write()
                .expect("lock")
                .insert(status.source(), *status);
            std::future::ready(Ok(WriteCompleted))
        }
    }

    #[derive(Default)]
    struct MemorySecrets {
        keys: RwLock<Vec<(SecretKey, Vec<u8>)>>,
        ecos: RwLock<Option<Vec<u8>>>,
    }

    impl MemorySecrets {
        fn put(&self, key: SecretKey, val: &str) {
            self.keys
                .write()
                .expect("lock")
                .push((key, val.as_bytes().to_vec()));
        }

        fn put_ecos(&self, val: &str) {
            *self.ecos.write().expect("lock") = Some(val.as_bytes().to_vec());
        }
    }

    impl SecretStore for MemorySecrets {
        fn load(
            &self,
            key: SecretKey,
        ) -> impl Future<Output = Result<Option<SecretValue>, SystemPortError>> + Send {
            let found = self
                .keys
                .read()
                .expect("lock")
                .iter()
                .find(|(stored, _)| *stored == key)
                .map(|(_, bytes)| SecretValue::new(bytes.clone()));
            std::future::ready(Ok(found))
        }

        fn store(
            &self,
            key: SecretKey,
            value: SecretValue,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            let mut guard = self.keys.write().expect("lock");
            guard.retain(|(existing, _)| *existing != key);
            guard.push((key, value.as_exposed_secret().to_vec()));
            std::future::ready(Ok(WriteCompleted))
        }

        fn remove(
            &self,
            key: SecretKey,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            self.keys
                .write()
                .expect("lock")
                .retain(|(existing, _)| *existing != key);
            std::future::ready(Ok(WriteCompleted))
        }
    }

    impl OptionalSecretStore for MemorySecrets {
        fn load_optional(
            &self,
            key: OptionalMacroSecret,
        ) -> impl Future<Output = Result<Option<SecretValue>, SystemPortError>> + Send {
            let OptionalMacroSecret::BokEcosApiKey = key;
            std::future::ready(Ok(self
                .ecos
                .read()
                .expect("lock")
                .clone()
                .map(SecretValue::new)))
        }

        fn store_optional(
            &self,
            key: OptionalMacroSecret,
            value: SecretValue,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            let OptionalMacroSecret::BokEcosApiKey = key;
            *self.ecos.write().expect("lock") = Some(value.as_exposed_secret().to_vec());
            std::future::ready(Ok(WriteCompleted))
        }

        fn remove_optional(
            &self,
            key: OptionalMacroSecret,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            let OptionalMacroSecret::BokEcosApiKey = key;
            *self.ecos.write().expect("lock") = None;
            std::future::ready(Ok(WriteCompleted))
        }
    }

    #[test]
    fn wipe_removes_rule_signal_exports_directory() {
        use super::DataCare as _;

        let data = std::path::PathBuf::from("../../../target/wipe-exports")
            .join(std::process::id().to_string());
        let exports = data.join("exports");
        let signals = exports.join("rule-signals");
        std::fs::create_dir_all(&signals).expect("내보내기 폴더");
        for name in ["rule-signals-2026-12-09.json", "rule-signals-latest.json"] {
            std::fs::write(signals.join(name), b"{}").expect("내보내기 파일");
        }

        let secrets = Arc::new(MemorySecrets::default());
        let clock = Arc::new(platform_macos::SystemClock::new().expect("시계"));
        let fundamentals = super::ProductFundamentals::new(&clock, Arc::clone(&secrets));
        let care = super::ProductDataCare {
            repositories: Arc::new(store_sqlite::SqliteRepositories::new(
                store_sqlite::SharedDatabase::new(),
            )),
            secrets,
            fundamentals: Arc::new(RememberedFundamentals::new(fundamentals)),
            clock,
            events: Arc::new(EventBus::default()),
        };
        tauri::async_runtime::block_on(care.wipe(data.clone())).expect("전체 삭제");
        assert_eq!(
            std::fs::symlink_metadata(&exports)
                .expect_err("내보내기 폴더 삭제")
                .kind(),
            std::io::ErrorKind::NotFound
        );
        std::fs::remove_dir(data).expect("빈 데이터 폴더 정리");
    }

    #[test]
    fn wipe_removes_the_journal_copy_folder() {
        use super::DataCare as _;

        let data = std::path::PathBuf::from("../../../target/wipe-journal")
            .join(std::process::id().to_string());
        let journal = src_tauri::journal_mirror::journal_folder(&data);
        std::fs::create_dir_all(&journal).expect("일지 사본 폴더");
        for name in ["2026-12-10.md", ".metadata_never_index"] {
            std::fs::write(journal.join(name), b"# 2026-12-10").expect("일지 사본 파일");
        }

        let secrets = Arc::new(MemorySecrets::default());
        let clock = Arc::new(platform_macos::SystemClock::new().expect("시계"));
        let fundamentals = super::ProductFundamentals::new(&clock, Arc::clone(&secrets));
        let care = super::ProductDataCare {
            repositories: Arc::new(store_sqlite::SqliteRepositories::new(
                store_sqlite::SharedDatabase::new(),
            )),
            secrets,
            fundamentals: Arc::new(RememberedFundamentals::new(fundamentals)),
            clock,
            events: Arc::new(EventBus::default()),
        };
        tauri::async_runtime::block_on(care.wipe(data.clone())).expect("전체 삭제");
        assert_eq!(
            std::fs::symlink_metadata(&journal)
                .expect_err("일지 사본 폴더 삭제")
                .kind(),
            std::io::ErrorKind::NotFound
        );
        std::fs::remove_dir(data).expect("빈 데이터 폴더 정리");
    }

    fn now() -> Timestamp {
        broker_toss::TossTimestamp::try_from("2026-12-06T00:00:00Z")
            .expect("clock")
            .into_domain()
    }

    fn date(year: i32, month: u8, day: u8) -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(year),
            MonthNumber::new(month),
            DayNumber::new(day),
        )
        .expect("date")
    }

    fn ok_body(content_type: &str, body: &[u8]) -> Vec<u8> {
        let mut out = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        out.extend_from_slice(body);
        out
    }

    fn store_zip(file_name: &str, data: &[u8]) -> Vec<u8> {
        let name_bytes = file_name.as_bytes();
        let name_len = u16::try_from(name_bytes.len()).expect("name len");
        let size = u32::try_from(data.len()).expect("size");
        let mut out = Vec::new();
        out.extend_from_slice(&[0x50, 0x4B, 0x03, 0x04]);
        out.extend_from_slice(&20_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u32.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);
        let cd_offset = u32::try_from(out.len()).expect("cd offset");
        out.extend_from_slice(&[0x50, 0x4B, 0x01, 0x02]);
        out.extend_from_slice(&20_u16.to_le_bytes());
        out.extend_from_slice(&20_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u32.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u32.to_le_bytes());
        out.extend_from_slice(&0_u32.to_le_bytes());
        out.extend_from_slice(name_bytes);
        let cd_size = u32::try_from(out.len())
            .expect("cd end")
            .saturating_sub(cd_offset);
        out.extend_from_slice(&[0x50, 0x4B, 0x05, 0x06]);
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&1_u16.to_le_bytes());
        out.extend_from_slice(&1_u16.to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out
    }

    fn treasury_fixture() -> Vec<u8> {
        let xml = br#"<?xml version="1.0" encoding="utf-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:m="http://schemas.microsoft.com/ado/2007/08/dataservices/metadata" xmlns:d="http://schemas.microsoft.com/ado/2007/08/dataservices">
  <entry><content type="application/xml"><m:properties><d:NEW_DATE>2026-12-04T00:00:00</d:NEW_DATE><d:BC_10YEAR>4.35</d:BC_10YEAR></m:properties></content></entry>
</feed>"#;
        ok_body("application/xml", xml)
    }

    async fn assert_healthy(statuses: &MemoryStatusRepo, source: DataSource) {
        assert_eq!(
            statuses
                .find(source)
                .await
                .expect("status")
                .expect("present")
                .state(),
            SourceState::Healthy
        );
    }

    struct MacroFixture {
        port: super::ProductMacroSeries<MemorySecrets>,
        switches: Arc<MemoryNewsRepo>,
        statuses: Arc<MemoryStatusRepo>,
    }

    fn build_macro_fixture(port: u16) -> MacroFixture {
        let secrets = Arc::new(MemorySecrets::default());
        secrets.put(SecretKey::FredApiKey, "FREDLIVEKEY");
        secrets.put_ecos("ECOSLIVEKEY");
        let switches = Arc::new(MemoryNewsRepo::default());
        let statuses = Arc::new(MemoryStatusRepo::default());
        let clk = Arc::new(AutoClock::new(now()));
        let wait: Arc<dyn sources::SourceWait> = Arc::<AutoClock>::clone(&clk);
        let macro_port = super::ProductMacroSeries::new(&clk, Arc::clone(&secrets))
            .with_endpoint(
                sources::SourceEndpoint::local(port).expect("local"),
                &clk,
                wait,
                None,
            )
            .with_ecos_secrets(Arc::clone(&secrets))
            .with_switches(Arc::clone(&switches))
            .with_status(
                Arc::clone(&statuses),
                Arc::clone(&clk),
                Arc::new(EventBus::default()),
            );
        MacroFixture {
            port: macro_port,
            switches,
            statuses,
        }
    }

    fn expect_available<T>(value: DataAvailability<T>) -> T {
        match value {
            DataAvailability::Available(inner) => inner,
            DataAvailability::NotConfigured | DataAvailability::NoData => {
                panic!("expected available");
            }
        }
    }

    #[test]
    fn product_macro_series_wires_treasury_fred_and_ecos_and_honors_source_switches() {
        let fred_json = br#"{"observations":[{"date":"2026-12-04","value":"71.25"}]}"#;
        let ecos_json = br#"{"StatisticSearch":{"list_total_count":1,"row":[{"TIME":"20261204","DATA_VALUE":"3.00"}]}}"#;
        let server = serve_sequence(vec![
            treasury_fixture(),
            ok_body("application/json", fred_json),
            ok_body("application/json", ecos_json),
        ])
        .expect("server");
        let fx = build_macro_fixture(server.port());
        let from = date(2026_i32, 12, 1);
        let through = date(2026_i32, 12, 6);
        let pairs = [
            (
                MacroSeriesId::try_new("UST_10Y").expect("ust"),
                MacroSource::UsTreasury,
                DataSource::UsTreasury,
            ),
            (
                MacroSeriesId::try_new("DCOILWTICO").expect("oil"),
                MacroSource::Fred,
                DataSource::Fred,
            ),
            (
                MacroSeriesId::try_new("ECOS_722Y001_0101000").expect("bok"),
                MacroSource::BokEcos,
                DataSource::BankOfKorea,
            ),
        ];
        tauri::async_runtime::block_on(async {
            for (id, expected_macro, data_source) in &pairs {
                let rows =
                    expect_available(fx.port.daily_values(id, from, through).await.expect("ok"));
                assert_eq!(rows[0].fact().source(), expected_macro);
                assert_healthy(&fx.statuses, *data_source).await;
                fx.switches.disable(*data_source);
                assert_eq!(
                    fx.port.daily_values(id, from, through).await.expect("off"),
                    DataAvailability::NotConfigured
                );
            }
        });
        assert_eq!(server.finish().expect("finish").len(), 3);
    }

    struct DartFixture {
        remembered: RememberedFundamentals<super::ProductFundamentals<MemorySecrets>>,
        switches: Arc<MemoryNewsRepo>,
        statuses: Arc<MemoryStatusRepo>,
        meter: Arc<DartUsageMeter>,
    }

    fn build_dart_fixture(port: u16) -> DartFixture {
        let secrets = Arc::new(MemorySecrets::default());
        secrets.put(SecretKey::DartApiKey, "DARTLIVEKEY");
        let switches = Arc::new(MemoryNewsRepo::default());
        let statuses = Arc::new(MemoryStatusRepo::default());
        let clk = Arc::new(AutoClock::new(now()));
        let shared_clock: Arc<dyn application::Clock> = Arc::<AutoClock>::clone(&clk);
        let wait: Arc<dyn sources::SourceWait> = Arc::<AutoClock>::clone(&clk);
        let meter = Arc::new(DartUsageMeter::new(shared_clock, Arc::new(SinkNoop)));
        let sink: Arc<dyn DiagnosticsSink> = Arc::<DartUsageMeter>::clone(&meter);
        let dart = super::ProductFundamentals::new(&clk, Arc::clone(&secrets))
            .with_endpoint(
                sources::SourceEndpoint::local(port).expect("local"),
                &clk,
                wait,
                Some(sink),
            )
            .with_switches(Arc::clone(&switches))
            .with_status(
                Arc::clone(&statuses),
                Arc::clone(&clk),
                Arc::new(EventBus::default()),
            );
        let gate: Arc<dyn FundamentalsGate> = Arc::new(super::DartFundamentalsGate {
            switches: Arc::new(super::RepositorySourceSwitches(Arc::clone(&switches))),
            secrets: Arc::clone(&secrets),
        });
        DartFixture {
            remembered: RememberedFundamentals::with_clock(dart, Arc::<AutoClock>::clone(&clk))
                .with_gate(gate),
            switches,
            statuses,
            meter,
        }
    }

    fn dart_statement_fixture(rev: &str) -> Vec<u8> {
        let body = format!(
            r#"{{"status":"000","list":[
                {{"sj_div":"BS","account_nm":"자산총계","thstrm_amount":"900","currency":"KRW"}},
                {{"sj_div":"BS","account_nm":"자본총계","thstrm_amount":"500","currency":"KRW"}},
                {{"sj_div":"BS","account_nm":"현금및현금성자산","thstrm_amount":"100","currency":"KRW"}},
                {{"sj_div":"BS","account_nm":"장기차입금","thstrm_amount":"50","currency":"KRW"}},
                {{"sj_div":"IS","account_nm":"매출액","thstrm_amount":"{rev}","currency":"KRW"}},
                {{"sj_div":"IS","account_nm":"영업이익","thstrm_amount":"120","currency":"KRW"}},
                {{"sj_div":"IS","account_nm":"당기순이익","thstrm_amount":"90","currency":"KRW"}},
                {{"sj_div":"CF","account_nm":"영업활동현금흐름","thstrm_amount":"150","currency":"KRW"}},
                {{"sj_div":"CF","account_nm":"유형자산의취득","thstrm_amount":"-40","currency":"KRW"}}
            ]}}"#
        );
        ok_body("application/json", body.as_bytes())
    }

    #[test]
    fn product_fundamentals_wires_dart_end_to_end_meters_usage_and_honors_switch() {
        let corp_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<result><list><corp_code>00126380</corp_code><corp_name>Samsung</corp_name><stock_code>005930</stock_code><modify_date>20260101</modify_date></list></result>"#;
        let zip = store_zip("CORPCODE.xml", corp_xml);
        let shares = r#"{"status":"000","list":[{"se":"보통주","istc_totqy":"5000","distb_stock_co":"4500"}]}"#;
        let server = serve_sequence(vec![
            ok_body("application/zip", &zip),
            dart_statement_fixture("2500"),
            dart_statement_fixture("2200"),
            ok_body("application/json", shares.as_bytes()),
        ])
        .expect("server");
        let fx = build_dart_fixture(server.port());
        let symbol = Symbol::try_new("005930").expect("symbol");
        tauri::async_runtime::block_on(async {
            let FundamentalsReading::Ready(annual) =
                read_annual_fundamentals(&fx.remembered, &symbol, now()).await
            else {
                panic!("expected ready fundamentals");
            };
            assert_eq!(*annual.fiscal_year.as_i32(), 2025_i32);
            assert_eq!(annual.shares_outstanding.as_decimal().to_string(), "4500");
            assert_eq!(
                fx.meter.usage(),
                DartDailyUsage::new(DartCallCount::new(4_u32), DART_DAILY_CALL_LIMIT)
            );
            assert_healthy(&fx.statuses, DataSource::DartFundamentals).await;
            let cached = expect_available(
                fx.remembered
                    .statements(&symbol, date(2025_i32, 12, 31))
                    .await
                    .expect("cached hit"),
            );
            assert_ne!(cached.len(), 0);
            fx.switches.disable(DataSource::DartFundamentals);
            assert_eq!(
                fx.remembered
                    .statements(&symbol, date(2025_i32, 12, 31))
                    .await
                    .expect("cached symbol disabled"),
                DataAvailability::NotConfigured
            );
            assert_eq!(
                fx.remembered
                    .share_count(&symbol, date(2025_i32, 12, 31))
                    .await
                    .expect("cached shares disabled"),
                DataAvailability::NotConfigured
            );
        });
        assert_eq!(server.finish().expect("finish").len(), 4);
    }

    fn dart_statement_fixture_with_prior(current_rev: &str, prior_rev: &str) -> Vec<u8> {
        let body = format!(
            r#"{{"status":"000","list":[
                {{"sj_div":"BS","account_nm":"자산총계","thstrm_amount":"900","frmtrm_amount":"850","currency":"KRW"}},
                {{"sj_div":"BS","account_nm":"자본총계","thstrm_amount":"500","frmtrm_amount":"470","currency":"KRW"}},
                {{"sj_div":"BS","account_nm":"현금및현금성자산","thstrm_amount":"100","frmtrm_amount":"90","currency":"KRW"}},
                {{"sj_div":"BS","account_nm":"장기차입금","thstrm_amount":"50","frmtrm_amount":"45","currency":"KRW"}},
                {{"sj_div":"IS","account_nm":"매출액","thstrm_amount":"{current_rev}","frmtrm_amount":"{prior_rev}","currency":"KRW"}},
                {{"sj_div":"IS","account_nm":"영업이익","thstrm_amount":"120","frmtrm_amount":"105","currency":"KRW"}},
                {{"sj_div":"IS","account_nm":"당기순이익","thstrm_amount":"90","frmtrm_amount":"80","currency":"KRW"}},
                {{"sj_div":"CF","account_nm":"영업활동현금흐름","thstrm_amount":"150","frmtrm_amount":"130","currency":"KRW"}},
                {{"sj_div":"CF","account_nm":"유형자산의취득","thstrm_amount":"-40","frmtrm_amount":"-35","currency":"KRW"}}
            ]}}"#
        );
        ok_body("application/json", body.as_bytes())
    }

    #[test]
    fn product_fundamentals_shares_prior_cache_across_remembered_annual_read() {
        let corp_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<result><list><corp_code>00126380</corp_code><corp_name>Samsung</corp_name><stock_code>005930</stock_code><modify_date>20260101</modify_date></list></result>"#;
        let zip = store_zip("CORPCODE.xml", corp_xml);
        let shares = r#"{"status":"000","list":[{"se":"보통주","istc_totqy":"5000","distb_stock_co":"4500"}]}"#;
        let server = serve_sequence(vec![
            ok_body("application/zip", &zip),
            dart_statement_fixture_with_prior("2500", "2200"),
            ok_body("application/json", shares.as_bytes()),
        ])
        .expect("server");
        let fx = build_dart_fixture(server.port());
        let symbol = Symbol::try_new("005930").expect("symbol");
        tauri::async_runtime::block_on(async {
            let FundamentalsReading::Ready(annual) =
                read_annual_fundamentals(&fx.remembered, &symbol, now()).await
            else {
                panic!("expected ready fundamentals");
            };
            assert_eq!(*annual.fiscal_year.as_i32(), 2025_i32);
            assert_eq!(annual.latest.revenue.as_decimal().to_string(), "2500");
            assert_eq!(annual.previous.revenue.as_decimal().to_string(), "2200");
            assert_eq!(annual.shares_outstanding.as_decimal().to_string(), "4500");
            assert_eq!(
                fx.meter.usage(),
                DartDailyUsage::new(DartCallCount::new(3_u32), DART_DAILY_CALL_LIMIT)
            );
        });
        let calls = server.finish().expect("finish");
        assert_eq!(calls.len(), 3_usize);
        let statement_calls = calls
            .iter()
            .filter(|call| String::from_utf8_lossy(call).contains("fnlttSinglAcntAll.json"))
            .count();
        assert_eq!(statement_calls, 1_usize);
    }

    #[test]
    fn product_fundamentals_clear_corp_map_also_clears_prior_cache() {
        let corp_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<result><list><corp_code>00126380</corp_code><corp_name>Samsung</corp_name><stock_code>005930</stock_code><modify_date>20260101</modify_date></list></result>"#;
        let zip = store_zip("CORPCODE.xml", corp_xml);
        let server = serve_sequence(vec![
            ok_body("application/zip", &zip),
            dart_statement_fixture_with_prior("2500", "2200"),
            ok_body("application/zip", &zip),
            dart_statement_fixture("2200"),
        ])
        .expect("server");
        let fx = build_dart_fixture(server.port());
        let symbol = Symbol::try_new("005930").expect("symbol");
        tauri::async_runtime::block_on(async {
            let _current = expect_available(
                fx.remembered
                    .statements(&symbol, date(2025_i32, 12, 31))
                    .await
                    .expect("current"),
            );
            fx.remembered.clear();
            fx.remembered.inner().clear_corp_map().await;
            let _prior = expect_available(
                fx.remembered
                    .statements(&symbol, date(2024_i32, 12, 31))
                    .await
                    .expect("prior after clear"),
            );
        });
        let calls = server.finish().expect("finish");
        assert_eq!(calls.len(), 4_usize);
        let statement_calls = calls
            .iter()
            .filter(|call| String::from_utf8_lossy(call).contains("fnlttSinglAcntAll.json"))
            .count();
        assert_eq!(statement_calls, 2_usize);
    }

    fn ecos_row_json(val: &str) -> Vec<u8> {
        let body = format!(
            r#"{{"StatisticSearch":{{"list_total_count":1,"row":[{{"TIME":"20261204","DATA_VALUE":"{val}"}}]}}}}"#
        );
        ok_body("application/json", body.as_bytes())
    }

    struct FailingNewsRepo;

    impl NewsDataSettingsRepository for FailingNewsRepo {
        fn load(
            &self,
        ) -> impl Future<Output = Result<Option<NewsDataSettings>, SystemPortError>> + Send
        {
            std::future::ready(Err(super::storage_failure()))
        }

        fn store(
            &self,
            _settings: &NewsDataSettings,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            std::future::ready(Err(super::storage_failure()))
        }
    }

    struct FailingSecrets;

    impl SecretStore for FailingSecrets {
        fn load(
            &self,
            _key: SecretKey,
        ) -> impl Future<Output = Result<Option<SecretValue>, SystemPortError>> + Send {
            std::future::ready(Err(super::storage_failure()))
        }

        fn store(
            &self,
            _key: SecretKey,
            _value: SecretValue,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            std::future::ready(Err(super::storage_failure()))
        }

        fn remove(
            &self,
            _key: SecretKey,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            std::future::ready(Err(super::storage_failure()))
        }
    }

    impl OptionalSecretStore for FailingSecrets {
        fn load_optional(
            &self,
            _key: OptionalMacroSecret,
        ) -> impl Future<Output = Result<Option<SecretValue>, SystemPortError>> + Send {
            std::future::ready(Err(super::storage_failure()))
        }

        fn store_optional(
            &self,
            _key: OptionalMacroSecret,
            _value: SecretValue,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            std::future::ready(Err(super::storage_failure()))
        }

        fn remove_optional(
            &self,
            _key: OptionalMacroSecret,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            std::future::ready(Err(super::storage_failure()))
        }
    }

    #[test]
    fn settings_and_keychain_errors_fail_closed_and_propagate() {
        let clk = Arc::new(AutoClock::new(now()));
        let secrets = Arc::new(MemorySecrets::default());
        secrets.put(SecretKey::FredApiKey, "KEY");
        secrets.put_ecos("KEY");
        let db_broken = super::ProductMacroSeries::new(&clk, Arc::clone(&secrets))
            .with_ecos_secrets(Arc::clone(&secrets))
            .with_switches(Arc::new(FailingNewsRepo));
        let key_broken = super::ProductMacroSeries::new(&clk, Arc::new(FailingSecrets))
            .with_ecos_secrets(Arc::new(FailingSecrets))
            .with_switches(Arc::new(MemoryNewsRepo::default()));
        let dart_db_broken = super::ProductFundamentals::new(&clk, Arc::clone(&secrets))
            .with_switches(Arc::new(FailingNewsRepo));
        let dart_key_broken = super::ProductFundamentals::new(&clk, Arc::new(FailingSecrets))
            .with_switches(Arc::new(MemoryNewsRepo::default()));
        let (from, through) = (date(2026_i32, 12, 1), date(2026_i32, 12, 6));
        let expected_err =
            application::InformationError::Unavailable(application::ResetTime::NotProvided);
        tauri::async_runtime::block_on(async {
            for code in ["UST_10Y", "DCOILWTICO", "ECOS_722Y001_0101000"] {
                let id = MacroSeriesId::try_new(code).expect("id");
                assert_eq!(
                    db_broken.daily_values(&id, from, through).await,
                    Err(expected_err)
                );
            }
            for code in ["DCOILWTICO", "ECOS_722Y001_0101000"] {
                let id = MacroSeriesId::try_new(code).expect("id");
                assert_eq!(
                    key_broken.daily_values(&id, from, through).await,
                    Err(expected_err)
                );
            }
            let sym = Symbol::try_new("005930").expect("sym");
            assert_eq!(
                dart_db_broken.statements(&sym, through).await,
                Err(expected_err)
            );
            assert_eq!(
                dart_key_broken.statements(&sym, through).await,
                Err(expected_err)
            );
        });
    }

    #[test]
    fn prepare_collector_shares_single_source_http_client_with_product_toss() {
        let clock = Arc::new(platform_macos::SystemClock::new().expect("clock"));
        let repos = Arc::new(store_sqlite::SqliteRepositories::new(
            store_sqlite::SharedDatabase::new(),
        ));
        let events = Arc::new(EventBus::default());
        let mut toss = super::product_toss(&clock, &events, &repos).expect("toss");
        assert!(toss.dart_http.is_none());
        let (_feeds, http, _tracking, _hints) = super::prepare_collector(&clock, &mut toss);
        let shared = toss.dart_http.as_ref().expect("shared dart http");
        let collector_client = http.client.as_ref().expect("collector http");
        assert!(Arc::ptr_eq(shared, collector_client));
        assert!(Arc::ptr_eq(&toss.dart_usage, &http.dart_usage));
    }

    fn overview_treasury_xml() -> Vec<u8> {
        let xml = br#"<?xml version="1.0" encoding="utf-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:m="http://schemas.microsoft.com/ado/2007/08/dataservices/metadata" xmlns:d="http://schemas.microsoft.com/ado/2007/08/dataservices">
  <entry><content type="application/xml"><m:properties><d:NEW_DATE>2026-12-03T00:00:00</d:NEW_DATE><d:BC_2YEAR>4.00</d:BC_2YEAR><d:BC_10YEAR>4.50</d:BC_10YEAR></m:properties></content></entry>
  <entry><content type="application/xml"><m:properties><d:NEW_DATE>2026-12-04T00:00:00</d:NEW_DATE><d:BC_2YEAR>4.20</d:BC_2YEAR><d:BC_10YEAR>4.41</d:BC_10YEAR></m:properties></content></entry>
</feed>"#;
        ok_body("application/xml", xml)
    }

    fn script_overview_broker(broker: &ScriptedBrokerRead, market: &ScriptedMarketInfo) {
        let num = NumericInput::try_new("2500.0").expect("num");
        let code = MasterCode::try_new("KOSPI").expect("kospi");
        market.script_indicator_quotes().push(Ok(vec![
            MarketIndicatorQuote::from_response(code, &num, None, now()).expect("quote"),
        ]));
        market.script_indicator_candles().push(Ok(Vec::new()));
        let unavailable = |ep: ReadEndpoint| {
            PortError::new(
                ep,
                application::HttpStatus::ServerError,
                PortErrorKind::Unavailable {
                    cause: UnavailableCause::ServerError,
                    retry: RetryDelay::Unknown,
                },
            )
        };
        market
            .script_fx_rate()
            .push(Err(unavailable(ReadEndpoint::FxRate)));
        broker.script_quotes().push(Ok(Vec::new()));
        for _ in [KnownMarket::Kr, KnownMarket::Us] {
            market
                .script_calendar()
                .push(Err(unavailable(ReadEndpoint::Calendar)));
        }
    }

    #[test]
    fn market_overview_reads_live_us_treasury_2y_and_10y_over_product_macro_series() {
        let server = serve_sequence(vec![
            overview_treasury_xml(),
            overview_treasury_xml(),
            ecos_row_json("2.94"),
            ecos_row_json("3.15"),
            ecos_row_json("1395.5"),
        ])
        .expect("server");
        let fx = build_macro_fixture(server.port());
        let broker = Arc::new(ScriptedBrokerRead::default());
        let market = Arc::new(ScriptedMarketInfo::default());
        script_overview_broker(&broker, &market);
        let tools = BrokerMarketTools::connected(Arc::<ScriptedBrokerRead>::clone(&broker))
            .with_market(Arc::<ScriptedMarketInfo>::clone(&market))
            .with_macro_series(Arc::new(fx.port))
            .with_clock(Arc::new(testkit_ports::SteppedClock::new(now())));
        let view = tauri::async_runtime::block_on(tools.market_overview())
            .expect("overview")
            .expect("view");
        let expect_val = |item: OverviewItem, unit: OverviewUnit, raw: &str| {
            let line = view
                .lines
                .iter()
                .find(|entry| entry.item == item)
                .expect("item");
            assert_eq!(line.unit, unit);
            assert_eq!(line.provenance, ValueProvenance::Official);
            assert_eq!(
                line.value,
                Ratio::parse(&NumericInput::try_new(raw).expect("r")).expect("r")
            );
        };
        expect_val(
            OverviewItem::UsTreasury2Y,
            OverviewUnit::YieldPercent,
            "4.20",
        );
        expect_val(
            OverviewItem::UsTreasury10Y,
            OverviewUnit::YieldPercent,
            "4.41",
        );
        expect_val(OverviewItem::KrBond3Y, OverviewUnit::YieldPercent, "2.94");
        expect_val(OverviewItem::KrBond10Y, OverviewUnit::YieldPercent, "3.15");
        expect_val(OverviewItem::UsdKrw, OverviewUnit::KrwPerUsd, "1395.5");
        assert_eq!(server.finish().expect("finish").len(), 5);
    }
}

#[cfg(test)]
mod scheduled_research_wiring_tests {
    use std::future::{Future, ready};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use application::{
        AiEvent, Clock, CollectionQuery, CreateEstimateTask, CreateEstimateTaskInput,
        CycleAdmission, DashboardCache, DashboardCacheDocument, DashboardCacheKey,
        EstimateRunIdentity, IsolationCheck, ModelName, PortError, PortfolioRepository, RunInput,
        RunPurpose, SearchObservation, SecretValue, Watchlist, WatchlistRepository,
    };
    use domain::{
        AccountId, BuyingPower, CalendarDate, CalendarYear, Currency, DayNumber,
        DisplayInstrumentName, Holding, HoldingObservation, KnownMarket, MarketCalendar, Money,
        MonthNumber, Nanosecond, NormalizedUrl, NumericInput, OffsetSeconds, Portfolio, Quantity,
        ReportedHolding, ResolvedOrderInstrument, SectorCatalog, SectorComposition, SectorDepth,
        SectorId, SectorMetadataRow, SpanSeconds, Symbol, SyncOutcome, TimeSpan, Timestamp,
        UntrustedText,
    };
    use scheduler::{
        AiJobQueue, AiQueueAdmission, AiQueueError, CandidateDiscoveryOutcome, EstimateCycleTally,
        IntradayWatchInbox, JobEnablement, JobError, JobKind, JobRegistry, KstTimeOfDay,
        KstWeekday, ScheduleRule, ScheduledJobId, Scheduler, WeeklyReviewJobOutcome,
    };
    use src_tauri::broker_link::AccountSlot;
    use src_tauri::database::DatabaseFactory;
    use src_tauri::deep_research_flow::{
        DeepResearchCycleOutcome, DeepResearchFlowParts, ProductDeepResearchCycle,
    };
    use src_tauri::estimate_flow::{BackgroundQuota, CalendarDays, ProductMaterials};
    use src_tauri::holdings_link::InstrumentDirectory;
    use src_tauri::ipc::briefing::{BriefingsScope, GetBriefingsRequest, get_briefings};
    use src_tauri::ipc::dashboard_research::DashboardReader;
    use src_tauri::ipc::state::BoxFuture;
    use src_tauri::ipc::weekly_review::{
        UiWeeklyFindingKind, UiWeeklyFindingsStatus, UiWeeklyNarrativeStatus, UiWeeklyReviewStatus,
        UiWeeklyReviewView, UiWeeklyScorecardStatus, to_weekly_review_view,
    };
    use src_tauri::platform::scheduling::register_stored_jobs;
    use src_tauri::ports::{PortTypes, Ports};
    use src_tauri::sector_classes::{SectorClasses, SectorFeed};
    use src_tauri::unavailable::{Unavailable, UnavailableFeed};
    use src_tauri::weekly_review_flow::run_weekly_review;
    use store_sqlite::{Database, DatabasePath, SharedDatabase, SqliteRepositories};
    use tauri::test::{mock_builder, mock_context, noop_assets};
    use testkit_ports::SteppedClock;
    use testkit_ports::chat_fakes::{
        AiProviderCall, ScriptedAiEventStream, ScriptedAiProvider, ScriptedStreamStep,
    };
    use testkit_ports::estimate_fixtures::{sample_estimate_materials, sample_master};
    use testkit_ports::memory::MemoryReply;
    use testkit_ports::scripted::ScriptedBrokerRead;

    static DIR_SEQ: AtomicUsize = AtomicUsize::new(1);

    struct TempDbDir(PathBuf);

    impl TempDbDir {
        fn new(label: &str) -> Self {
            let seq = DIR_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = PathBuf::from("../../../target/pr4b-tests")
                .join(format!("{label}-{}-{seq}", std::process::id()));
            std::fs::create_dir_all(&path).expect("임시 폴더 생성");
            Self(path)
        }
    }

    impl Drop for TempDbDir {
        fn drop(&mut self) {
            let _removed = std::fs::remove_dir_all(&self.0);
        }
    }

    #[derive(Debug)]
    struct WiringPorts;

    impl PortTypes for WiringPorts {
        type BrokerRead = ScriptedBrokerRead;
        type MarketInfo = Unavailable;
        type MacroSeries = Unavailable;
        type NewsFeed = UnavailableFeed;
        type Fundamentals = Unavailable;
        type AiProvider = ScriptedAiProvider;
        type ChatRepository = testkit_ports::chat_fakes::MemoryChatRepository;
        type ChatRunLedger = testkit_ports::chat_fakes::MemoryChatRunLedger;
        type ChatQueuePort = testkit_ports::chat_fakes::ScriptedChatQueue;
        type WarmChatRuntime = testkit_ports::chat_fakes::ScriptedWarmChatRuntime;
        type AiJobQueue = AlwaysAdmitQueue;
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
        type Clock = SteppedClock;
        type Notifier = Unavailable;
        type UserPresence = testkit_ports::ScriptedPresence;
    }

    fn wiring_ports(now: Timestamp) -> Ports<WiringPorts> {
        Ports {
            broker_read: Arc::new(ScriptedBrokerRead::default()),
            market_info: Arc::new(Unavailable),
            macro_series: Arc::new(Unavailable),
            news_feeds: Vec::new(),
            fundamentals: Arc::new(Unavailable),
            ai_provider: Arc::new(ScriptedAiProvider::default()),
            chat_repository: Arc::new(testkit_ports::chat_fakes::MemoryChatRepository::default()),
            chat_ledger: Arc::new(testkit_ports::chat_fakes::MemoryChatRunLedger::default()),
            chat_queue: Arc::new(testkit_ports::chat_fakes::ScriptedChatQueue::default()),
            warm_chat: Arc::new(testkit_ports::chat_fakes::ScriptedWarmChatRuntime::default()),
            ai_jobs: Arc::new(AlwaysAdmitQueue),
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
            clock: Arc::new(SteppedClock::new(now)),
            notifier: Arc::new(Unavailable),
            presence: Arc::new(testkit_ports::ScriptedPresence::new([], [])),
            events: Arc::new(application::EventBusBuilder::default().build()),
            saved_accounts: AccountSlot::default(),
            database: Arc::new(DatabaseFactory(Box::new(|_path, _key| {
                Err(application::SystemPortError::new(
                    application::SystemPort::Repository,
                    application::SystemFailure::InvalidData,
                ))
            }))),
        }
    }

    fn kst(year: i32, month: u8, day: u8, hour: i64, minute: i64) -> Timestamp {
        let day_value = CalendarDate::from_parts(
            CalendarYear::new(year),
            MonthNumber::new(month),
            DayNumber::new(day),
        )
        .expect("날짜");
        let midnight_kst = day_value
            .start_at_offset(OffsetSeconds::new(32_400))
            .expect("자정");
        let offset = hour
            .checked_mul(3_600)
            .and_then(|seconds| seconds.checked_add(minute.checked_mul(60)?))
            .expect("오프셋");
        let span = TimeSpan::try_new(
            SpanSeconds::new(u64::try_from(offset).expect("양수")),
            Nanosecond::new(0),
        )
        .expect("간격");
        midnight_kst.checked_add(span).expect("시각")
    }

    fn money(raw: &str, currency: Currency) -> Money {
        Money::parse(&NumericInput::try_new(raw).expect("숫자"), currency).expect("금액")
    }

    fn qty(raw: &str) -> Quantity {
        Quantity::parse(&NumericInput::try_new(raw).expect("수량")).expect("수량")
    }

    fn db_key() -> SecretValue {
        SecretValue::new(b"0123456789abcdef0123456789abcdef".to_vec())
    }

    fn call_purpose(call: &AiProviderCall) -> Option<RunPurpose> {
        match call {
            AiProviderCall::Run(spec) | AiProviderCall::Resume { spec, .. } => Some(spec.purpose()),
            AiProviderCall::VerifyIsolation(_)
            | AiProviderCall::Usage
            | AiProviderCall::Interrupt(_) => None,
        }
    }

    async fn open_store(label: &str, clock: &dyn Clock) -> (TempDbDir, SqliteRepositories) {
        let dir = TempDbDir::new(label);
        let path = DatabasePath::new(dir.0.join("test.db"));
        let shared = SharedDatabase::new();
        let db = Database::open(&path, &db_key(), clock).expect("열기");
        shared.install(db).await;
        (dir, SqliteRepositories::new(shared))
    }

    fn single_holding_portfolio(symbol_raw: &str, at: Timestamp) -> Portfolio {
        let symbol = Symbol::try_new(symbol_raw).expect("종목");
        let instrument =
            ResolvedOrderInstrument::reported_by_broker(symbol, KnownMarket::Kr).expect("주문종목");
        let reported = ReportedHolding::new(
            money("10000000", Currency::Krw),
            money("500000", Currency::Krw),
            domain::Ratio::parse(&NumericInput::try_new("0.05").expect("비율")).expect("수익률"),
        )
        .expect("평가");
        let holding = Holding::new(
            instrument,
            qty("100"),
            domain::AcquisitionPrice::try_new(money("95000", Currency::Krw)).expect("매입가"),
            HoldingObservation::new(None, Some(reported), at),
        )
        .expect("보유");
        Portfolio::new(
            vec![holding],
            BuyingPower::new(money("100000", Currency::Krw), at),
            BuyingPower::new(money("0", Currency::Usd), at),
        )
        .expect("포트폴리오")
    }

    fn ok_ai_stream(text: &str) -> ScriptedAiEventStream {
        ScriptedAiEventStream::new(vec![
            ScriptedStreamStep::Event(AiEvent::IsolationChecked(IsolationCheck::Passed)),
            ScriptedStreamStep::Event(AiEvent::TextDelta(
                UntrustedText::try_new(text).expect("문구"),
            )),
        ])
    }

    fn rate_limited_stream() -> ScriptedAiEventStream {
        ScriptedAiEventStream::new(vec![
            ScriptedStreamStep::Event(AiEvent::IsolationChecked(IsolationCheck::Passed)),
            ScriptedStreamStep::Event(AiEvent::RateLimited {
                resets_at: application::ResetTime::NotProvided,
            }),
        ])
    }

    fn failed_stream() -> ScriptedAiEventStream {
        ScriptedAiEventStream::new(vec![ScriptedStreamStep::Event(AiEvent::McpUnavailable)])
    }

    struct AlwaysAdmitQueue;

    impl AiJobQueue for AlwaysAdmitQueue {
        fn request_background_slot(
            &self,
            _job: ScheduledJobId,
            _now: Timestamp,
        ) -> impl Future<Output = Result<AiQueueAdmission, AiQueueError>> + Send {
            ready(Ok(AiQueueAdmission::Admitted))
        }

        fn release_background_slot(
            &self,
            _job: ScheduledJobId,
            _now: Timestamp,
        ) -> impl Future<Output = Result<(), AiQueueError>> + Send {
            ready(Ok(()))
        }
    }

    struct AlwaysAdmitQuota;

    impl BackgroundQuota for AlwaysAdmitQuota {
        fn admission(&self) -> BoxFuture<'_, CycleAdmission> {
            Box::pin(ready(CycleAdmission::Admitted))
        }
    }

    struct EmptyCalendars;

    impl CalendarDays for EmptyCalendars {
        fn calendar_on(
            &self,
            _market: KnownMarket,
            _date: CalendarDate,
        ) -> BoxFuture<'_, Result<MarketCalendar, PortError>> {
            Box::pin(ready(Err(PortError::new(
                application::ReadEndpoint::Calendar,
                application::HttpStatus::NotReceived,
                application::PortErrorKind::Unavailable {
                    cause: application::UnavailableCause::Network,
                    retry: application::RetryDelay::Unknown,
                },
            ))))
        }
    }

    fn test_identity() -> EstimateRunIdentity {
        let part = |raw: &str| domain::ModelIdentityPart::try_new(raw).expect("식별");
        EstimateRunIdentity {
            model: domain::CalibrationModel::new(part("claude"), part("opus"), part("1")),
            cli_version: part("1"),
            prompt: domain::EstimatePrompt {
                id: domain::ScorecardPromptId::try_new("deep-research").expect("프롬프트"),
                version: part("v1"),
                hash: domain::PromptHash::try_new(
                    "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                )
                .expect("해시"),
            },
        }
    }

    #[test]
    fn register_stored_jobs_registers_candidate_discovery_and_weekly_review_and_waits_for_schedule()
    {
        let weekday = kst(2026, 11, 25, 10, 0);
        let ports = wiring_ports(weekday);
        let ai = Arc::clone(&ports.ai_provider);
        let clock = Arc::clone(&ports.clock);

        tauri::async_runtime::block_on(async move {
            let (_dir, store) = open_store("register", clock.as_ref()).await;
            let app = mock_builder()
                .manage(ports)
                .manage(Arc::new(store.clone()))
                .build(mock_context(noop_assets()))
                .expect("앱");
            let mut registry = JobRegistry::new();
            register_stored_jobs::<tauri::test::MockRuntime, WiringPorts>(
                &mut registry,
                app.handle(),
                &store,
                None,
                Arc::new(IntradayWatchInbox::new()),
            )
            .expect("등록");
            let scheduler =
                Scheduler::new(clock, Arc::new(AlwaysAdmitQueue), registry).expect("스케줄러");
            let snapshots = scheduler.status_snapshots().await;

            let discovery = snapshots
                .iter()
                .find(|row| row.id == ScheduledJobId::CandidateDiscovery)
                .expect("후보 발굴 작업");
            assert_eq!(discovery.config.kind, JobKind::AiBackground);
            assert_eq!(discovery.config.enabled, JobEnablement::Enabled);
            assert_eq!(
                discovery.config.schedule,
                ScheduleRule::DailyKst(KstTimeOfDay::try_new(16, 15).expect("시각"))
            );

            let weekly = snapshots
                .iter()
                .find(|row| row.id == ScheduledJobId::WeeklyReview)
                .expect("주간 점검 작업");
            assert_eq!(weekly.config.kind, JobKind::AiBackground);
            assert_eq!(weekly.config.enabled, JobEnablement::Enabled);
            assert_eq!(
                weekly.config.schedule,
                ScheduleRule::WeeklyKst {
                    weekday: KstWeekday::Saturday,
                    time: KstTimeOfDay::try_new(9, 0).expect("시각"),
                }
            );

            let initial = scheduler.tick_once().await;
            assert!(!initial.records.iter().any(|record| {
                record.id == ScheduledJobId::CandidateDiscovery
                    || record.id == ScheduledJobId::WeeklyReview
            }));
            assert_eq!(ai.calls().len(), 0);
        });
    }

    fn assert_weekly_review_card(view: UiWeeklyReviewView) {
        assert_eq!(view.status, UiWeeklyReviewStatus::Ready);
        let card = view.card.expect("카드");
        assert_eq!(card.week, "2026-11-28");
        assert_eq!(card.findings_status, UiWeeklyFindingsStatus::Checked);
        assert!(
            card.findings
                .iter()
                .any(|row| row.kind == UiWeeklyFindingKind::InstrumentCap)
        );
        assert_eq!(card.scorecard, UiWeeklyScorecardStatus::Refreshed);
        assert_eq!(card.narrative_status, UiWeeklyNarrativeStatus::Written);
        assert_eq!(
            card.narrative.as_deref(),
            Some("한 종목 비중이 높아 분산을 점검하세요.")
        );
    }

    async fn setup_weekly_app(
        friday: Timestamp,
        account: &AccountId,
    ) -> (
        TempDbDir,
        tauri::App<tauri::test::MockRuntime>,
        SqliteRepositories,
        Arc<SteppedClock>,
        Arc<ScriptedAiProvider>,
        Arc<testkit_ports::memory::MemoryPortfolioRepository>,
        String,
    ) {
        let mut ports = wiring_ports(friday);
        ports.saved_accounts = AccountSlot::with(vec![account.clone()]);
        let ai = Arc::clone(&ports.ai_provider);
        let clock = Arc::clone(&ports.clock);
        let portfolio_repo = Arc::clone(&ports.portfolios);
        let (dir, store) = open_store("weekly", clock.as_ref()).await;
        let master = sample_master().expect("마스터");
        let symbol_str = master.row().symbol.as_str().to_owned();
        let directory = InstrumentDirectory::default();
        directory.replace(std::slice::from_ref(&master));
        let app = mock_builder()
            .manage(ports)
            .manage(directory)
            .manage(Arc::new(store.clone()))
            .build(mock_context(noop_assets()))
            .expect("앱");
        (dir, app, store, clock, ai, portfolio_repo, symbol_str)
    }

    async fn record_single_holding(
        portfolio_repo: &testkit_ports::memory::MemoryPortfolioRepository,
        account: &AccountId,
        symbol: &str,
        at: Timestamp,
    ) {
        portfolio_repo.script_record().push(MemoryReply::Memory);
        portfolio_repo
            .record(
                account,
                &domain::SyncRecord::new(
                    at,
                    SyncOutcome::Complete(single_holding_portfolio(symbol, at)),
                ),
            )
            .await
            .expect("포트폴리오 기록");
    }

    async fn run_weekly(
        handle: &tauri::AppHandle<tauri::test::MockRuntime>,
        store: &SqliteRepositories,
        now: Timestamp,
    ) -> Result<WeeklyReviewJobOutcome, JobError> {
        run_weekly_review::<tauri::test::MockRuntime, WiringPorts>(handle, store, now).await
    }

    async fn load_weekly_via_ipc(
        handle: &tauri::AppHandle<tauri::test::MockRuntime>,
    ) -> UiWeeklyReviewView {
        let view = get_briefings(
            handle.clone(),
            GetBriefingsRequest {
                scope: BriefingsScope::WeeklyReview,
            },
        )
        .await
        .expect("주간 점검 조회");
        view.weekly_review.expect("주간 점검 필드")
    }

    #[test]
    fn weekly_review_persists_blocks_duplicate_propagates_failure_and_serves_ipc() {
        let saturday_afternoon = kst(2026, 11, 28, 15, 0);
        let sunday_morning = kst(2026, 11, 29, 10, 0);
        let account = AccountId::new(7);

        tauri::async_runtime::block_on(async move {
            let (_dir, app, store, clock, ai, portfolio_repo, symbol_str) =
                setup_weekly_app(saturday_afternoon, &account).await;
            let handle = app.handle();

            let empty_view = load_weekly_via_ipc(handle).await;
            assert_eq!(empty_view.status, UiWeeklyReviewStatus::Empty);
            assert_eq!(empty_view.card, None);

            portfolio_repo.script_latest().push(MemoryReply::Memory);
            let Err(JobError::ExecutionFailed(_)) =
                run_weekly(handle, &store, saturday_afternoon).await
            else {
                panic!("실패 전파 필요");
            };

            record_single_holding(&portfolio_repo, &account, &symbol_str, saturday_afternoon).await;
            portfolio_repo.script_latest().push(MemoryReply::Memory);
            ai.script_run()
                .push(Ok(ok_ai_stream("한 종목 비중이 높아 분산을 점검하세요.")));

            let saved = run_weekly(handle, &store, saturday_afternoon)
                .await
                .expect("토요일 오후 만회 저장");
            let WeeklyReviewJobOutcome::Saved { findings } = saved else {
                panic!("저장 결과 필요");
            };
            assert!(findings >= 1);
            assert_eq!(ai.calls().len(), 1);
            assert_eq!(call_purpose(&ai.calls()[0]), Some(RunPurpose::WeeklyReview));

            clock.advance_to(sunday_morning).expect("일요일 이동");
            let duplicate = run_weekly(handle, &store, sunday_morning)
                .await
                .expect("일요일 같은 주 중복 차단");
            assert_eq!(duplicate, WeeklyReviewJobOutcome::AlreadyDone);
            assert_eq!(ai.calls().len(), 1);

            let view = load_weekly_via_ipc(handle).await;
            assert_weekly_review_card(view);
        });
    }

    struct StubSectorFeed(Timestamp);

    impl SectorFeed for StubSectorFeed {
        fn catalog(&self) -> BoxFuture<'_, Result<SectorCatalog, PortError>> {
            let row = SectorMetadataRow {
                id: SectorId::try_new("10").expect("업종"),
                name: DisplayInstrumentName::try_new("반도체").expect("업종명"),
                depth: SectorDepth::Major,
                parent: None,
            };
            let catalog = SectorCatalog::from_response(vec![row], self.0).expect("카탈로그");
            Box::pin(ready(Ok(catalog)))
        }

        fn composition<'a>(
            &'a self,
            sector: &'a SectorId,
            market: KnownMarket,
        ) -> BoxFuture<'a, Result<SectorComposition, PortError>> {
            let comp =
                SectorComposition::from_stocks_response(sector.clone(), market, Vec::new(), self.0)
                    .expect("구성");
            Box::pin(ready(Ok(comp)))
        }
    }

    #[test]
    fn weekly_review_ipc_maps_sector_codes_to_korean_names_and_catches_up_on_sunday() {
        let sunday = kst(2026, 11, 29, 10, 0);
        let account = AccountId::new(8);

        tauri::async_runtime::block_on(async move {
            let (_dir, app, store, clock, ai, portfolio_repo, symbol_str) =
                setup_weekly_app(sunday, &account).await;
            record_single_holding(&portfolio_repo, &account, &symbol_str, sunday).await;
            portfolio_repo.script_latest().push(MemoryReply::Memory);
            ai.script_run()
                .push(Ok(ok_ai_stream("일요일 만회 점검 완료.")));

            let saved = run_weekly(app.handle(), &store, sunday)
                .await
                .expect("일요일 만회 실행");
            let WeeklyReviewJobOutcome::Saved { .. } = saved else {
                panic!("저장 결과 필요");
            };
            let stored = application::WeeklyReviewReader::latest_weekly_review(&store)
                .await
                .expect("조회")
                .expect("저장됨");
            assert_eq!(
                stored.week,
                CalendarDate::from_parts(
                    CalendarYear::new(2026),
                    MonthNumber::new(11),
                    DayNumber::new(28),
                )
                .expect("토요일 기준일")
            );

            let sectors = SectorClasses::new(Arc::new(StubSectorFeed(sunday)), clock);
            let names = sectors.sector_names().await;
            let sample = application::StoredWeeklyReview {
                week: stored.week,
                findings: application::StoredWeeklyFindings::Checked(vec![
                    application::StoredWeeklyFinding::SectorCap(
                        SectorId::try_new("10").expect("업종"),
                    ),
                ]),
                scorecard: application::StoredScorecardUpdate::Refreshed,
                narrative: application::StoredWeeklyNarrative::Written(
                    UntrustedText::try_new("요약").expect("요약"),
                ),
            };
            let view = to_weekly_review_view(Some(&sample), None, &names);
            let card = view.card.expect("카드");
            assert_eq!(card.findings[0].target.as_deref(), Some("반도체"));
        });
    }

    fn cached_candidate_doc(afternoon: Timestamp) -> DashboardCacheDocument {
        let scope = serde_json::to_string(&(vec![11_i64], vec!["005930"])).expect("범위");
        let cached = serde_json::json!({
            "scope": scope,
            "at": afternoon.utc_seconds().as_i64().saturating_sub(60),
            "section": {
                "status": "ready",
                "asOf": "2026-11-27T16:14:00+09:00",
                "entries": [{ "symbol": "012345", "body": "요약 [1]", "displayName": null, "detail": "unavailable" }],
                "sources": [],
                "notices": []
            }
        });
        DashboardCacheDocument::new(cached.to_string())
    }

    #[test]
    fn candidate_discovery_propagates_failure_and_skips_same_day_duplicate() {
        let afternoon = kst(2026, 11, 27, 16, 15);
        let account = AccountId::new(11);
        let mut ports = wiring_ports(afternoon);
        ports.saved_accounts = AccountSlot::with(vec![account.clone()]);
        let ai = Arc::clone(&ports.ai_provider);
        let clock = Arc::clone(&ports.clock);
        let portfolio_repo = Arc::clone(&ports.portfolios);

        tauri::async_runtime::block_on(async move {
            let (_dir, store) = open_store("discovery", clock.as_ref()).await;
            let app = mock_builder()
                .manage(ports)
                .manage(Arc::new(store.clone()))
                .build(mock_context(noop_assets()))
                .expect("앱");
            let reader =
                DashboardReader::new::<tauri::test::MockRuntime, WiringPorts>(app.handle().clone());

            portfolio_repo.script_latest().push(MemoryReply::Memory);
            let missing = reader.discover_candidates(afternoon).await;
            let Err(JobError::ExecutionFailed(_)) = missing else {
                panic!("실패 전파 필요");
            };

            record_single_holding(&portfolio_repo, &account, "005930", afternoon).await;
            store
                .save_dashboard_section(
                    DashboardCacheKey::Candidates,
                    cached_candidate_doc(afternoon),
                )
                .await
                .expect("캐시 저장");
            portfolio_repo.script_latest().push(MemoryReply::Memory);
            let fresh = reader
                .discover_candidates(afternoon)
                .await
                .expect("이미 완료");
            assert_eq!(fresh, CandidateDiscoveryOutcome::AlreadyFresh);
            assert_eq!(ai.calls().len(), 0);
        });
    }

    async fn setup_deep_research_cycle(
        daytime: Timestamp,
        clock: Arc<SteppedClock>,
        ai: Arc<ScriptedAiProvider>,
    ) -> (
        TempDbDir,
        ProductDeepResearchCycle<
            ScriptedBrokerRead,
            testkit_ports::memory::MemoryPortfolioRepository,
            ScriptedAiProvider,
            SteppedClock,
        >,
    ) {
        let portfolios = Arc::new(testkit_ports::memory::MemoryPortfolioRepository::default());
        let broker = Arc::new(ScriptedBrokerRead::default());
        let (dir, raw_store) = open_store("deep", clock.as_ref()).await;
        let store = Arc::new(raw_store);
        let master = sample_master().expect("마스터");
        let instrument = master.row().instrument_id.clone();
        let directory = InstrumentDirectory::default();
        directory.replace(std::slice::from_ref(&master));
        let previous_watchlist = Watchlist::empty();
        let next_watchlist = Watchlist::try_from_entries(vec![application::WatchlistEntry::new(
            instrument, daytime,
        )])
        .expect("관심 추가");
        WatchlistRepository::store(store.as_ref(), &previous_watchlist, &next_watchlist)
            .await
            .expect("관심 저장");
        let cycle = ProductDeepResearchCycle::new(DeepResearchFlowParts {
            materials: ProductMaterials {
                broker,
                settings: Arc::clone(&store),
                directory,
                accounts: AccountSlot::default(),
                days: Arc::new(EmptyCalendars),
            },
            store,
            portfolios,
            market: None,
            sectors: None,
            ai,
            quota: Arc::new(AlwaysAdmitQuota),
            clock,
            events: Arc::new(application::EventBusBuilder::default().build()),
            identity: test_identity(),
        });
        (dir, cycle)
    }

    fn script_deep_research_success(ai: &ScriptedAiProvider) {
        let bull = r#"{"claims":[{"text":"이익 체력이 유지된다","cites":["profile-1"]}]}"#;
        let bear = r#"{"claims":[{"text":"비용 부담이 커질 수 있다","cites":["profile-1"]}]}"#;
        let support = r#"{"support":"supported"}"#;
        let conclusion = r#"{"probability":null,"rationale":null,"counterargument":null}"#;
        ai.script_run().push(Ok(ok_ai_stream(bull)));
        ai.script_run().push(Ok(ok_ai_stream(bear)));
        ai.script_run().push(Ok(ok_ai_stream(support)));
        ai.script_run().push(Ok(ok_ai_stream(support)));
        ai.script_run().push(Ok(ok_ai_stream(conclusion)));
    }

    fn first_event_rate_limited_stream() -> ScriptedAiEventStream {
        ScriptedAiEventStream::new(vec![ScriptedStreamStep::Event(AiEvent::RateLimited {
            resets_at: application::ResetTime::NotProvided,
        })])
    }

    fn ok_model_stream(text: &str, model: &str) -> ScriptedAiEventStream {
        ScriptedAiEventStream::new(vec![
            ScriptedStreamStep::Event(AiEvent::IsolationChecked(IsolationCheck::Passed)),
            ScriptedStreamStep::Event(AiEvent::ActualModel(
                ModelName::try_new(model).expect("모델명"),
            )),
            ScriptedStreamStep::Event(AiEvent::TextDelta(
                UntrustedText::try_new(text).expect("문구"),
            )),
        ])
    }

    fn web_search_stream(url: &str, title: &str) -> ScriptedAiEventStream {
        let obs = SearchObservation {
            query: UntrustedText::try_new(title).expect("질의"),
            source_date: None,
            url: NormalizedUrl::try_new(url).expect("주소"),
            title: UntrustedText::try_new(title).expect("제목"),
        };
        ScriptedAiEventStream::new(vec![ScriptedStreamStep::Event(AiEvent::IsolationChecked(
            IsolationCheck::Passed,
        ))])
        .with_observations(vec![obs])
    }

    #[test]
    fn deep_research_cycle_waits_for_night_resumes_after_interrupt_and_propagates_total_failure() {
        let daytime = kst(2026, 11, 27, 14, 0);
        let night = kst(2026, 11, 28, 1, 0);
        let clock = Arc::new(SteppedClock::new(daytime));
        let ai = Arc::new(ScriptedAiProvider::default());

        tauri::async_runtime::block_on(async move {
            let (_dir, cycle) =
                setup_deep_research_cycle(daytime, Arc::clone(&clock), Arc::clone(&ai)).await;

            let day_result = cycle.execute_cycle().await.expect("주간 실행");
            assert_eq!(day_result, DeepResearchCycleOutcome::OutsideNight);
            assert_eq!(ai.calls().len(), 0);

            clock.advance_to(night).expect("야간 이동");
            ai.script_run().push(Ok(failed_stream()));
            ai.script_run().push(Ok(first_event_rate_limited_stream()));
            let paused = cycle.execute_cycle().await.expect("중단 시 일시정지");
            assert_eq!(
                paused,
                DeepResearchCycleOutcome::Paused {
                    tally: EstimateCycleTally {
                        attempted: 0,
                        submitted: 0,
                    },
                    resumes_at: None,
                }
            );

            script_deep_research_success(ai.as_ref());
            let resumed = cycle.execute_cycle().await.expect("체크포인트 재개");
            assert_eq!(
                resumed,
                DeepResearchCycleOutcome::Ran(EstimateCycleTally {
                    attempted: 1,
                    submitted: 0,
                })
            );
            assert!(
                ai.calls()
                    .iter()
                    .any(|call| call_purpose(call) == Some(RunPurpose::DeepResearch))
            );
            assert!(
                ai.calls()
                    .iter()
                    .any(|call| call_purpose(call) == Some(RunPurpose::ClaimVerification))
            );

            clock
                .advance_to(kst(2026, 11, 29, 1, 0))
                .expect("다음 날 야간");
            ai.script_run().push(Ok(failed_stream()));
            ai.script_run().push(Ok(failed_stream()));
            let all_failed = cycle.execute_cycle().await;
            assert_eq!(
                all_failed,
                Err(JobError::ExecutionFailed(String::from(
                    "deep_research_all_targets_failed"
                )))
            );
        });
    }

    async fn setup_midnight_cycle(
        before_midnight: Timestamp,
        clock: Arc<SteppedClock>,
        ai: Arc<ScriptedAiProvider>,
    ) -> (
        TempDbDir,
        ProductDeepResearchCycle<
            ScriptedBrokerRead,
            testkit_ports::memory::MemoryPortfolioRepository,
            ScriptedAiProvider,
            SteppedClock,
        >,
    ) {
        let (dir, raw_store) = open_store("midnight", clock.as_ref()).await;
        let store = Arc::new(raw_store);
        let master = sample_master().expect("마스터");
        let instrument = master.row().instrument_id.clone();
        let directory = InstrumentDirectory::default();
        directory.replace(std::slice::from_ref(&master));
        let next_wl = Watchlist::try_from_entries(vec![application::WatchlistEntry::new(
            instrument.clone(),
            before_midnight,
        )])
        .expect("관심");
        WatchlistRepository::store(store.as_ref(), &Watchlist::empty(), &next_wl)
            .await
            .expect("관심 저장");
        let materials = sample_estimate_materials().expect("재료");
        let run_id = application::AiRunId::try_new("dr-sample-a-20261127").expect("실행ID");
        let task_id = domain::CalibrationEstimateId::try_new(run_id.as_str()).expect("과제ID");
        let _created = CreateEstimateTask::new(store.as_ref())
            .execute(CreateEstimateTaskInput {
                task_id,
                run: run_id,
                target: application::TrackingTarget::for_watchlist(instrument),
                context: materials.context,
                volatility: materials.volatility,
                profile: materials.profile,
                commission: materials.commission,
                tax: materials.tax,
                maturity: kst(2026, 12, 4, 15, 30),
            })
            .await
            .expect("과제 사전 발행");
        let cycle = ProductDeepResearchCycle::new(DeepResearchFlowParts {
            materials: ProductMaterials {
                broker: Arc::new(ScriptedBrokerRead::default()),
                settings: Arc::clone(&store),
                directory,
                accounts: AccountSlot::default(),
                days: Arc::new(EmptyCalendars),
            },
            store,
            portfolios: Arc::new(testkit_ports::memory::MemoryPortfolioRepository::default()),
            market: None,
            sectors: None,
            ai,
            quota: Arc::new(AlwaysAdmitQuota),
            clock,
            events: Arc::new(application::EventBusBuilder::default().build()),
            identity: test_identity(),
        });
        (dir, cycle)
    }

    #[test]
    fn deep_research_resumes_across_midnight_reuses_issued_task_and_submits_estimate() {
        let before_midnight = kst(2026, 11, 27, 23, 55);
        let after_midnight = kst(2026, 11, 28, 0, 5);
        let clock = Arc::new(SteppedClock::new(before_midnight));
        let ai = Arc::new(ScriptedAiProvider::default());

        tauri::async_runtime::block_on(async move {
            let (_dir, cycle) =
                setup_midnight_cycle(before_midnight, Arc::clone(&clock), Arc::clone(&ai)).await;

            ai.script_run()
                .push(Ok(web_search_stream("https://example.com/a", "실적 발표")));
            ai.script_run()
                .push(Ok(web_search_stream("https://example.com/b", "가이던스")));
            ai.script_run()
                .push(Ok(web_search_stream("https://example.com/c", "경쟁 현황")));
            ai.script_run().push(Ok(rate_limited_stream()));
            let paused = cycle.execute_cycle().await.expect("자정 전 일시정지");
            assert_eq!(
                paused,
                DeepResearchCycleOutcome::Paused {
                    tally: EstimateCycleTally {
                        attempted: 0,
                        submitted: 0,
                    },
                    resumes_at: None,
                }
            );
            let has_approved_query = ai.calls().iter().any(|call| match call {
                AiProviderCall::Run(spec) => match spec.input() {
                    RunInput::Collection(CollectionQuery::MarketOutlook(_)) => true,
                    RunInput::Collection(_) | RunInput::Analysis(_) => false,
                },
                AiProviderCall::Resume { .. }
                | AiProviderCall::VerifyIsolation(_)
                | AiProviderCall::Usage
                | AiProviderCall::Interrupt(_) => false,
            });
            assert!(has_approved_query);

            clock.advance_to(after_midnight).expect("자정 이후 재개");
            let bull = r#"{"claims":[{"text":"이익 체력이 유지된다","cites":["profile-1"]}]}"#;
            let bear = r#"{"claims":[{"text":"비용 부담이 커질 수 있다","cites":["profile-1"]}]}"#;
            let support = r#"{"support":"supported"}"#;
            let conclusion =
                r#"{"probability":72,"rationale":"실적 개선","counterargument":"비용 부담"}"#;
            ai.script_run().push(Ok(ok_ai_stream(bull)));
            ai.script_run().push(Ok(ok_ai_stream(bear)));
            ai.script_run().push(Ok(ok_ai_stream(support)));
            ai.script_run().push(Ok(ok_ai_stream(support)));
            ai.script_run()
                .push(Ok(ok_model_stream(conclusion, "claude-opus-4-6")));
            let resumed = cycle.execute_cycle().await.expect("자정 넘어 추정 제출");
            assert_eq!(
                resumed,
                DeepResearchCycleOutcome::Ran(EstimateCycleTally {
                    attempted: 1,
                    submitted: 1,
                })
            );
        });
    }
}

#[cfg(test)]
mod preferred_share_composition_tests {
    use super::AliasTitleLinker;
    use application::{
        AliasName, CollectedEntry, CollectedTimes, InformationKey, InformationLinks,
        NewsDataSettings, NewsDataSettingsRepository, PublicationTime, SystemPortError,
        TrackedInstrument, WriteCompleted,
    };
    use domain::{
        CommonShare, Currency, DartReceiptNo, Disclosure, DisplayInstrumentName, InstrumentId,
        KnownMarket, KoreanMasterDetail, LiquidationTrading, ListingStatus, MasterCode,
        MasterInstrument, MasterInstrumentRow, MasterSecurityType, Nanosecond, NewsItem,
        NewsSource, NormalizedUrl, NxtTrading, OffsetSeconds, ReceiptNo, Symbol, Timestamp,
        TradingSuspension, UnixSeconds, UntrustedText,
    };
    use src_tauri::collected_links::LinkingTimes;
    use src_tauri::holdings_link::InstrumentDirectory;
    use src_tauri::news_tracking::{match_names, preferred_parent_links};
    use std::collections::BTreeMap;
    use std::future::{Future, ready};
    use std::sync::RwLock;

    const NOW: i64 = 1_795_000_000;

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각")
    }

    fn id(code: &str) -> InstrumentId {
        InstrumentId::try_new(code).expect("종목")
    }

    fn kr_master(
        instrument_id: &str,
        symbol: &str,
        name: &str,
        common_share: CommonShare,
    ) -> MasterInstrument {
        MasterInstrument::try_new(MasterInstrumentRow {
            listing_market: MasterCode::try_new("KOSPI").expect("시장"),
            symbol: Symbol::try_new(symbol).expect("종목코드"),
            instrument_id: id(instrument_id),
            name: DisplayInstrumentName::try_new(name).expect("이름"),
            security_type: MasterSecurityType::from_code(
                MasterCode::try_new("STOCK").expect("유형"),
            ),
            currency: Currency::Krw,
            listing_status: ListingStatus::Active,
            common_share,
            korean_detail: Some(KoreanMasterDetail {
                liquidation: LiquidationTrading::Regular,
                krx: TradingSuspension::Clear,
                nxt: NxtTrading::Unsupported,
            }),
            observed_at: at(NOW),
        })
        .expect("마스터")
    }

    #[derive(Default)]
    struct MemoryLinks {
        links: RwLock<BTreeMap<String, Vec<String>>>,
    }

    impl MemoryLinks {
        fn linked(&self, key: &str) -> Vec<String> {
            self.links
                .read()
                .expect("잠금")
                .get(key)
                .map_or_else(Vec::new, Clone::clone)
        }
    }

    impl CollectedTimes for MemoryLinks {
        fn record_times(
            &self,
            _entry: &CollectedEntry,
            _published_at: PublicationTime,
            _collected_at: Timestamp,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            ready(Ok(WriteCompleted))
        }
    }

    impl InformationLinks for MemoryLinks {
        fn set_instruments(
            &self,
            item: &InformationKey,
            instruments: &[InstrumentId],
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            let key = match item {
                InformationKey::News(_, url) => url.as_str().to_owned(),
                InformationKey::Disclosure(disclosure) => match disclosure.receipt_no() {
                    ReceiptNo::Dart(no) => no.as_str().to_owned(),
                    ReceiptNo::Kind(no) => no.as_str().to_owned(),
                    ReceiptNo::SecEdgar(no) => no.as_str().to_owned(),
                },
            };
            let _previous = self.links.write().expect("잠금").insert(
                key,
                instruments
                    .iter()
                    .map(|instrument| instrument.as_str().to_owned())
                    .collect(),
            );
            ready(Ok(WriteCompleted))
        }
    }

    impl NewsDataSettingsRepository for MemoryLinks {
        fn load(
            &self,
        ) -> impl Future<Output = Result<Option<NewsDataSettings>, SystemPortError>> + Send
        {
            ready(Ok(None))
        }

        fn store(
            &self,
            _settings: &NewsDataSettings,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            ready(Ok(WriteCompleted))
        }
    }

    fn preferred_fixture() -> (InstrumentDirectory, Vec<TrackedInstrument>) {
        let directory = InstrumentDirectory::default();
        directory.replace(&[
            kr_master("KR7005380001", "005380", "현대차", CommonShare::Common),
            kr_master("KR7005382007", "005387", "현대차2우B", CommonShare::Other),
            kr_master("KR7001680005", "001680", "대상", CommonShare::Common),
            kr_master("KR7001681003", "001685", "대상우", CommonShare::Other),
        ]);
        let tracked = vec![
            TrackedInstrument {
                symbol: Symbol::try_new("005380").expect("종목코드"),
                market: KnownMarket::Kr,
                name: DisplayInstrumentName::try_new("현대차").expect("이름"),
                aliases: Vec::new(),
            },
            TrackedInstrument {
                symbol: Symbol::try_new("005387").expect("종목코드"),
                market: KnownMarket::Kr,
                name: DisplayInstrumentName::try_new("현대차2우B").expect("이름"),
                aliases: vec![AliasName::try_new("현대차").expect("별칭")],
            },
            TrackedInstrument {
                symbol: Symbol::try_new("001685").expect("종목코드"),
                market: KnownMarket::Kr,
                name: DisplayInstrumentName::try_new("대상우").expect("이름"),
                aliases: vec![AliasName::try_new("대상").expect("별칭")],
            },
        ];
        (directory, tracked)
    }

    #[test]
    fn composition_root_links_preferred_and_common_news_and_dart_hints_together() {
        let (directory, tracked) = preferred_fixture();
        let searches = sources::with_alias_searches(tracked.clone());
        let search_names: Vec<&str> = searches.iter().map(|item| item.name.as_str()).collect();
        assert!(search_names.contains(&"현대차"));
        assert!(search_names.contains(&"대상"));

        let names = match_names(&tracked, &[], &directory);
        let parent_links = preferred_parent_links(&tracked, &directory);
        let store = MemoryLinks::default();
        let hints = sources::NewsLinkHints::default();
        let dart_url =
            NormalizedUrl::try_new("https://dart.fss.or.kr/dsaf001/main.do?rcpNo=20261112000021")
                .expect("주소");
        hints.remember(&dart_url, id("005380"));
        let news_url =
            NormalizedUrl::try_new("https://www.hankyung.com/article/hmc-1").expect("주소");
        let news = CollectedEntry::News(NewsItem::new(
            NewsSource::Hankyung,
            news_url.clone(),
            UntrustedText::try_new("현대차, 북미 하이브리드 판매 사상 최대").expect("제목"),
            None,
        ));
        let filing = CollectedEntry::Disclosure(Disclosure::new(
            ReceiptNo::Dart(DartReceiptNo::try_new("20261112000021").expect("접수")),
            dart_url,
            UntrustedText::try_new("현대자동차 - 주요사항보고서").expect("제목"),
            None,
        ));
        let times = LinkingTimes::new(&store, Some(&AliasTitleLinker))
            .with_names(&names, Some(&hints))
            .with_parent_links(&parent_links);
        tauri::async_runtime::block_on(async {
            let WriteCompleted = times
                .record_times(&news, PublicationTime::Known(at(NOW - 10)), at(NOW))
                .await
                .expect("뉴스");
            let WriteCompleted = times
                .record_times(&filing, PublicationTime::NotProvided, at(NOW))
                .await
                .expect("공시");
        });
        assert_eq!(
            store.linked(news_url.as_str()),
            vec![String::from("005380"), String::from("005387")]
        );
        assert_eq!(
            store.linked("20261112000021"),
            vec![String::from("005380"), String::from("005387")]
        );
    }

    #[test]
    fn shared_dart_corp_map_source_reuses_fundamentals_enriched_map_for_preferred_shares() {
        use std::sync::Arc;
        use testkit_ports::memory::MemoryReply;
        use testkit_ports::system_fakes::MemorySecretStore;

        let (directory, _tracked) = preferred_fixture();
        let secrets = Arc::new(MemorySecretStore::default());
        secrets.script_store().push(MemoryReply::Memory);
        secrets.script_load().push(MemoryReply::Memory);
        let clock = Arc::new(platform_macos::SystemClock::new().expect("시계"));
        let fundamentals = super::ProductFundamentals::new(&clock, Arc::clone(&secrets));
        fundamentals.bind_directory(directory);
        let modify_date = domain::CalendarDate::from_parts(
            domain::CalendarYear::new(2026_i32),
            domain::MonthNumber::new(11_u8),
            domain::DayNumber::new(12_u8),
        )
        .expect("날짜");
        let base_map = Arc::new(sources::DartCorpCodeMap::from_records(
            vec![sources::DartCorpRecord {
                corp_code: sources::DartCorpCode::try_new("00164742").expect("고유번호"),
                corp_name: UntrustedText::try_new("현대자동차").expect("법인명"),
                corp_eng_name: Some(UntrustedText::try_new("Hyundai Motor").expect("영문명")),
                stock_code: Some(Symbol::try_new("005380").expect("종목코드")),
                modify_date,
            }],
            0_usize,
        ));
        tauri::async_runtime::block_on(async {
            let WriteCompleted = application::SecretStore::store(
                secrets.as_ref(),
                application::SecretKey::DartApiKey,
                application::SecretValue::new(b"test-dart-key".to_vec()),
            )
            .await
            .expect("키 저장");
            *fundamentals.corp_map.write().await = Some(base_map);
        });
        let remembered =
            Arc::new(src_tauri::remembered_fundamentals::RememberedFundamentals::new(fundamentals));
        let source = super::SharedDartCorpMapSource(Arc::clone(&remembered));
        let resolved =
            tauri::async_runtime::block_on(sources::DartCorpMapSource::corp_map(&source))
                .expect("공유 고유번호 맵");
        let corp_code = sources::DartCorpCode::try_new("00164742").expect("고유번호");
        assert_eq!(
            resolved.preferred_symbols_for_corp_code(&corp_code),
            vec![Symbol::try_new("005387").expect("우선주")],
            "공유 DartCorpMapSource는 마스터로 보강된 우선주 매핑을 반환해야 한다",
        );
    }
}

#[cfg(test)]
mod persistence_tests {
    use application::{
        DataAvailability, FinancialFact, FinancialLine, FinancialSource, FinancialStatement,
        FinancialUnit, Fundamentals, InformationError, MetricValue,
    };
    use domain::{
        Amount, AmountInput, CalendarDate, CalendarYear, Currency, DayNumber, MonthNumber,
        Nanosecond, OffsetSeconds, SpanSeconds, Symbol, TimeSpan, Timestamp, UnixSeconds,
        UntrustedText,
    };
    use src_tauri::{
        database::{DatabaseFactory, DatabaseStatus},
        ipc::{dashboard_research::DashboardReader, state::ScreenState},
        lifecycle::Lifecycle,
        ports::{PortTypes, Ports},
        product_events::UiEventSlot,
        remembered_fundamentals::{
            FundamentalsAccess, FundamentalsGate, GateClearScope, RememberedFundamentals,
        },
        unavailable::{Unavailable, UnavailableFeed},
    };
    use std::future::{Future, ready};
    use std::pin::Pin;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };
    use store_sqlite::{Database, DatabasePath, SharedDatabase, SqliteRepositories};
    use tauri::Manager;
    use tauri::test::{mock_builder, mock_context, noop_assets};
    use testkit_ports::memory::MemoryReply;

    #[derive(Debug)]
    struct StartupPersistencePorts;

    impl PortTypes for StartupPersistencePorts {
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

    fn stamp(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각")
    }

    fn year_end() -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(2025_i32),
            MonthNumber::new(12),
            DayNumber::new(31),
        )
        .expect("날짜")
    }

    fn startup_ports(db_path: std::path::PathBuf) -> Ports<StartupPersistencePorts> {
        let clock = Arc::new(testkit_ports::SteppedClock::new(stamp(1_700_000_000)));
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

    fn script_ready_startup(test_ports: &Ports<StartupPersistencePorts>) {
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

    fn verify_ready_startup(
        handle: &tauri::AppHandle<tauri::test::MockRuntime>,
        shared: &SharedDatabase,
    ) {
        assert_eq!(*handle.state::<DatabaseStatus>(), DatabaseStatus::Ready);
        assert!(handle.try_state::<ScreenState>().is_some());
        assert!(handle.try_state::<DashboardReader>().is_some());
        tauri::async_runtime::block_on(async {
            assert!(shared.read().await.is_some());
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
                verify_ready_startup(handle, &shared);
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

    fn kr_statements(sym: &Symbol) -> Vec<FinancialStatement> {
        vec![FinancialStatement::new(
            sym.clone(),
            year_end(),
            vec![FinancialLine::new(
                UntrustedText::try_new("매출액").expect("항목"),
                FinancialFact::new(
                    MetricValue::new(Amount::parse(&AmountInput::new("1000000000")).expect("수")),
                    FinancialUnit::Currency(Currency::Krw),
                    year_end(),
                    FinancialSource::Dart,
                ),
            )],
        )]
    }

    fn us_share_fact() -> FinancialFact {
        FinancialFact::new(
            MetricValue::new(Amount::parse(&AmountInput::new("15400000000")).expect("수")),
            FinancialUnit::Count,
            year_end(),
            FinancialSource::SecEdgar,
        )
    }

    #[derive(Default)]
    struct CountingUpstream {
        statements_calls: AtomicUsize,
        share_calls: AtomicUsize,
    }

    impl Fundamentals for CountingUpstream {
        fn statements(
            &self,
            symbol: &Symbol,
            _period_end: CalendarDate,
        ) -> impl Future<
            Output = Result<DataAvailability<Vec<FinancialStatement>>, InformationError>,
        > + Send {
            let _count = self.statements_calls.fetch_add(1, Ordering::SeqCst);
            let reply = match symbol.as_str() {
                "005930" => Ok(DataAvailability::Available(kr_statements(symbol))),
                "000660" => Ok(DataAvailability::NoData),
                _ => Ok(DataAvailability::NotConfigured),
            };
            ready(reply)
        }

        fn share_count(
            &self,
            symbol: &Symbol,
            _period_end: CalendarDate,
        ) -> impl Future<Output = Result<DataAvailability<FinancialFact>, InformationError>> + Send
        {
            let _count = self.share_calls.fetch_add(1, Ordering::SeqCst);
            let reply = match symbol.as_str() {
                "AAPL" => Ok(DataAvailability::Available(us_share_fact())),
                _ => Ok(DataAvailability::NoData),
            };
            ready(reply)
        }
    }

    struct ToggleGate {
        allowed: Arc<AtomicBool>,
    }

    impl FundamentalsGate for ToggleGate {
        fn check_allowed(
            &self,
        ) -> Pin<Box<dyn Future<Output = Result<FundamentalsAccess, InformationError>> + Send + '_>>
        {
            let access = if self.allowed.load(Ordering::SeqCst) {
                FundamentalsAccess::Allowed
            } else {
                FundamentalsAccess::Disabled
            };
            Box::pin(ready(Ok(access)))
        }

        fn clear_scope_on_disable(&self) -> GateClearScope {
            GateClearScope::All
        }
    }

    async fn seed_l2_sqlite(
        repo: &Arc<SqliteRepositories>,
        clock: &Arc<testkit_ports::SteppedClock>,
        ttl: TimeSpan,
    ) {
        let kr = Symbol::try_new("005930").expect("종목");
        let missing = Symbol::try_new("000660").expect("종목");
        let us = Symbol::try_new("AAPL").expect("종목");
        let first = RememberedFundamentals::with_clock(
            CountingUpstream::default(),
            Arc::<testkit_ports::SteppedClock>::clone(clock),
        )
        .with_no_data_ttl(ttl)
        .with_store(Arc::clone(repo));
        assert_eq!(
            first.statements(&kr, year_end()).await,
            Ok(DataAvailability::Available(kr_statements(&kr)))
        );
        assert_eq!(
            first.statements(&missing, year_end()).await,
            Ok(DataAvailability::NoData)
        );
        assert_eq!(
            first.share_count(&us, year_end()).await,
            Ok(DataAvailability::Available(us_share_fact()))
        );
    }

    async fn verify_l2_sqlite_after_reopen(
        repo: &Arc<SqliteRepositories>,
        clock: &Arc<testkit_ports::SteppedClock>,
        ttl: TimeSpan,
    ) {
        let kr = Symbol::try_new("005930").expect("종목");
        let missing = Symbol::try_new("000660").expect("종목");
        let us = Symbol::try_new("AAPL").expect("종목");
        let gate_allowed = Arc::new(AtomicBool::new(true));
        let restarted = RememberedFundamentals::with_clock(
            CountingUpstream::default(),
            Arc::<testkit_ports::SteppedClock>::clone(clock),
        )
        .with_no_data_ttl(ttl)
        .with_gate(Arc::new(ToggleGate {
            allowed: Arc::clone(&gate_allowed),
        }))
        .with_store(Arc::clone(repo));
        assert_eq!(
            restarted.statements(&kr, year_end()).await,
            Ok(DataAvailability::Available(kr_statements(&kr)))
        );
        assert_eq!(
            restarted.statements(&missing, year_end()).await,
            Ok(DataAvailability::NoData)
        );
        assert_eq!(
            restarted.share_count(&us, year_end()).await,
            Ok(DataAvailability::Available(us_share_fact()))
        );
        assert_eq!(restarted.inner().statements_calls.load(Ordering::SeqCst), 0);
        assert_eq!(restarted.inner().share_calls.load(Ordering::SeqCst), 0);

        gate_allowed.store(false, Ordering::SeqCst);
        assert_eq!(
            restarted.statements(&kr, year_end()).await,
            Ok(DataAvailability::NotConfigured)
        );
        gate_allowed.store(true, Ordering::SeqCst);
        assert_eq!(
            restarted.statements(&kr, year_end()).await,
            Ok(DataAvailability::Available(kr_statements(&kr)))
        );
        assert_eq!(restarted.inner().statements_calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn l2_sqlite_cache_survives_restart_with_zero_network_calls_and_clears_on_disable() {
        let dir = std::path::PathBuf::from("../../../target/test-fundamentals-l2")
            .join(format!("run-{}", std::process::id()));
        let _created = std::fs::create_dir_all(&dir);
        let db_path = dir.join("fundamentals.db");
        let _removed = std::fs::remove_file(&db_path);
        let path = DatabasePath::new(db_path);
        let key = application::SecretValue::new(vec![0x5a_u8; 32]);
        let clock = Arc::new(testkit_ports::SteppedClock::new(stamp(1_700_000_000)));
        let ttl = TimeSpan::try_new(SpanSeconds::new(3_600), Nanosecond::new(0)).expect("ttl");

        tauri::async_runtime::block_on(async {
            let shared = SharedDatabase::new();
            let repo = Arc::new(SqliteRepositories::new(shared.clone()));
            shared
                .install(Database::open(&path, &key, clock.as_ref()).expect("DB 열기"))
                .await;
            seed_l2_sqlite(&repo, &clock, ttl).await;
            shared.close().await.expect("닫기");

            shared
                .install(Database::open(&path, &key, clock.as_ref()).expect("재오픈"))
                .await;
            verify_l2_sqlite_after_reopen(&repo, &clock, ttl).await;
            shared.close().await.expect("종료 닫기");
        });
        let _cleaned = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod pr7a_runtime_wiring_tests {
    use super::{
        ANALYSIS_MCP_SERVER, AiSetup, EarlyInstance, ProductAiParts, ProductAiStatus, ProductQueue,
        QueueControls, RepositorySourceSwitches, acquire_early_instance, assemble_ai,
        assemble_ai_with_versions, installed_bundle_from, login_start_inputs, manage_login_start,
    };
    use ai_claude_code::{HostEnvironment, QuotaDecision};
    use application::{
        AiEvent, AiEventStream, AiPreferences, AiPreferencesRepository, AiProvider, AiRunId,
        AiUsage, AnalysisPrompt, ChatQueueAcquisition, ChatQueuePort, Clock, EventBusBuilder,
        ModelSelection, NewsDataSettings, NewsDataSettingsChange, NewsDataSettingsRepository,
        ReasoningEffort, ResetTime, RunInput, RunPurpose, RunSpec, ScheduledBudgetPercent,
        SecretValue, SourceSwitch, UpdateNewsDataSettings, Utilization,
    };
    use domain::{
        Amount, AmountInput, DataSource, Nanosecond, OffsetSeconds, Probability, Timestamp,
        UnixSeconds,
    };
    use scheduler::{AiJobQueue, AiQueueAdmission, ScheduledJobId};
    use serde_json::{Value, json};
    use sources::{DartRssFallback, DartRssSwitch};
    use src_tauri::ai_runtime::{BridgeLocation, ChatTurnBook, FileVerifiedCliVersions};
    use src_tauri::database::DatabaseFactory;
    use src_tauri::ipc::ai_settings::{AiControls, AiSettingsIpcState};
    use src_tauri::ipc::autostart::{SetAutoStartRequest, UiAutoStartChoice, set_auto_start};
    use src_tauri::ipc::self_check::{AiLimit, AiStatusProbe, ClaudeInstall};
    use src_tauri::ipc::settings::UiToggleState;
    use src_tauri::platform::autostart::{AGENT_LABEL, LOGIN_ARGUMENT, LaunchMode};
    use src_tauri::platform::residency::{MainWindowVisibility, ResidencyState};
    use src_tauri::ports::{PortTypes, Ports};
    use src_tauri::unavailable::{Unavailable, UnavailableFeed};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use store_sqlite::{Database, DatabasePath, SharedDatabase, SqliteRepositories};
    use tauri::Manager as _;
    use tauri::test::{mock_builder, mock_context, noop_assets};
    use testkit::fake_ai_cli::{
        FakeAiMode, FakeAiScenario, PreparedFakeAiCli, ReplayScenario, ReplayTurn, TurnStop,
    };
    use testkit_ports::memory::MemoryReply;

    static SEQ: AtomicU64 = AtomicU64::new(1_u64);
    const BRIDGE: &str = "/Applications/Stock Copilot.app/Contents/Resources/mcp-bridge";

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let seq = SEQ.fetch_add(1_u64, Ordering::Relaxed);
            let path = PathBuf::from("/private/tmp")
                .join(format!("sc-pr7a-{}-{seq}-{label}", std::process::id()));
            std::fs::create_dir_all(&path).expect("임시 폴더");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _cleaned = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn wipe_unlinks_exports_without_removing_external_files() {
        let data = TempDir::new("wipe-data");
        let external = TempDir::new("wipe-external");
        let record = external.path().join("rule-signals-latest.json");
        std::fs::write(&record, b"{}").expect("외부 파일");
        let exports = data.path().join("exports");
        std::os::unix::fs::symlink(external.path(), &exports).expect("외부 폴더 링크");

        super::remove_stored_files(data.path()).expect("파일 삭제");
        assert_eq!(
            std::fs::symlink_metadata(exports)
                .expect_err("링크 삭제")
                .kind(),
            std::io::ErrorKind::NotFound
        );
        assert_eq!(std::fs::read(record).expect("외부 파일 보존"), b"{}");
    }

    #[test]
    fn wipe_removes_a_regular_exports_file_and_allows_repeated_cleanup() {
        let data = TempDir::new("wipe-file");
        let exports = data.path().join("exports");
        std::fs::write(&exports, b"{}").expect("내보내기 파일");

        super::remove_stored_files(data.path()).expect("파일 삭제");
        assert_eq!(
            std::fs::symlink_metadata(exports)
                .expect_err("파일 삭제")
                .kind(),
            std::io::ErrorKind::NotFound
        );
        super::remove_stored_files(data.path()).expect("빈 폴더 재삭제");
    }

    #[test]
    fn wipe_unlinks_a_journal_link_without_removing_external_files() {
        let data = TempDir::new("wipe-journal-link");
        let external = TempDir::new("wipe-journal-external");
        let record = external.path().join("2026-12-10.md");
        std::fs::write(&record, b"# 2026-12-10").expect("외부 파일");
        let journal = src_tauri::journal_mirror::journal_folder(data.path());
        std::os::unix::fs::symlink(external.path(), &journal).expect("외부 폴더 링크");

        super::remove_stored_files(data.path()).expect("파일 삭제");
        assert_eq!(
            std::fs::symlink_metadata(journal)
                .expect_err("링크 삭제")
                .kind(),
            std::io::ErrorKind::NotFound
        );
        assert_eq!(
            std::fs::read(record).expect("외부 파일 보존"),
            b"# 2026-12-10"
        );
    }

    #[test]
    fn wipe_reports_exports_metadata_failure() {
        let data = TempDir::new("wipe-metadata");
        let file = data.path().join("file");
        std::fs::write(&file, b"{}").expect("일반 파일");

        assert_eq!(
            super::remove_stored_files(&file),
            Err(super::storage_failure())
        );
    }

    struct WiringTestPorts;

    impl PortTypes for WiringTestPorts {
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

    fn fixed_timestamp(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0_u32),
            OffsetSeconds::new(0_i32),
        )
        .expect("시각")
    }

    fn startup_ports(db_path: PathBuf) -> Ports<WiringTestPorts> {
        let clock = Arc::new(testkit_ports::SteppedClock::new(fixed_timestamp(
            1_800_000_000_i64,
        )));
        let factory_clock = Arc::clone(&clock);
        let ports: Ports<WiringTestPorts> = Ports {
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
            events: Arc::new(EventBusBuilder::default().build()),
            saved_accounts: src_tauri::broker_link::AccountSlot::default(),
            database: Arc::new(DatabaseFactory(Box::new(move |_requested, key| {
                Database::open(
                    &DatabasePath::new(db_path.clone()),
                    &key,
                    factory_clock.as_ref(),
                )
            }))),
        };
        ports
            .secrets
            .script_load()
            .push(MemoryReply::Return(Ok(Some(SecretValue::new(vec![
                0x3c_u8;
                32
            ])))));
        ports
            .settings
            .script_profile()
            .push(MemoryReply::Return(Ok(None)));
        ports
            .settings
            .script_risk_settings()
            .push(MemoryReply::Return(Ok(None)));
        ports
    }

    fn analysis_tools() -> Vec<String> {
        let golden: Value = serde_json::from_str(
            &std::fs::read_to_string("../../../fixtures/mcp/tools_list.json").expect("골든"),
        )
        .expect("골든 JSON");
        golden
            .as_array()
            .expect("도구 배열")
            .iter()
            .map(|tool| format!("mcp__stock__{}", tool["name"].as_str().expect("이름")))
            .chain(
                src_tauri::ai_commands::COMMAND_POLICIES
                    .iter()
                    .filter(|entry| entry.policy != src_tauri::ai_commands::AiPolicy::Never)
                    .map(|entry| {
                        format!(
                            "mcp__stock__{}",
                            src_tauri::ai_commands::tool_name_of(entry.ipc)
                        )
                    }),
            )
            .collect()
    }

    fn init_line_version(version: &str, tools: &[String], servers: &Value) -> String {
        json!({
            "type": "system",
            "subtype": "init",
            "tools": tools,
            "mcp_servers": servers,
            "model": "claude-opus-5-5",
            "permissionMode": "dontAsk",
            "slash_commands": [],
            "skills": [],
            "plugins": ["cc-plugin-privacy"],
            "apiKeySource": "none",
            "claude_code_version": version
        })
        .to_string()
    }

    fn make_setup(executable: Option<PathBuf>, root: &Path) -> AiSetup {
        let bridge = BridgeLocation::new();
        assert_eq!(bridge.set(PathBuf::from(BRIDGE)), Ok(()));
        AiSetup {
            executable,
            host_env: HostEnvironment::new_clean(
                String::from("/private/tmp/fake-home"),
                String::from("/usr/bin:/bin"),
                String::from("tester"),
                Some(String::from("tester")),
                String::from("/private/tmp"),
            ),
            work_root: root.join("w"),
            mcp_base: root.join("m"),
            bridge,
            sandbox: None,
            cli_projects_dir: Some(root.join("projects")),
            turns: ChatTurnBook::new(),
            market: src_tauri::broker_link::BrokerMarketTools::unconnected(),
            portfolio: src_tauri::mcp_portfolio::CatalogPortfolio::default(),
            estimate_runs: src_tauri::estimate_flow::EstimateRunBook::new(),
            app_commands: Arc::default(),
        }
    }

    fn run_spec(id: &str, purpose: RunPurpose) -> RunSpec {
        RunSpec::new(
            AiRunId::try_new(id).expect("id"),
            RunInput::Analysis(AnalysisPrompt::try_new("요약").expect("prompt")),
            ModelSelection::Default,
            ReasoningEffort::Default,
            purpose,
        )
    }

    fn utilization(raw: &str) -> Utilization {
        let amount = Amount::parse(&AmountInput::new(raw)).expect("amount");
        Utilization::new(Probability::try_new(amount.as_decimal()).expect("prob"))
    }

    fn write_executable_script(path: &Path, body: &str) {
        use std::os::unix::fs::PermissionsExt as _;

        std::fs::write(path, body).expect("write script");
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755_u32)).expect("chmod");
    }

    fn mock_window_context() -> tauri::Context<tauri::test::MockRuntime> {
        let mut context = mock_context(noop_assets());
        context
            .config_mut()
            .app
            .windows
            .push(tauri::utils::config::WindowConfig::default());
        context
    }

    fn assert_rel7_ready_state(handle: &tauri::AppHandle<tauri::test::MockRuntime>, plist: &Path) {
        assert_eq!(
            src_tauri::platform::autostart::launch_mode(handle),
            LaunchMode::LoginBackground
        );
        assert_eq!(
            handle.state::<ResidencyState>().main_visibility(),
            MainWindowVisibility::Hidden
        );
        assert!(plist.exists());

        let disabled = tauri::async_runtime::block_on(set_auto_start(
            handle.clone(),
            SetAutoStartRequest {
                state: UiAutoStartChoice::Off,
            },
        ))
        .expect("set_auto_start off");
        assert_eq!(disabled.auto_start_at_login, UiToggleState::Off);
        assert!(!plist.exists());

        let enabled = tauri::async_runtime::block_on(set_auto_start(
            handle.clone(),
            SetAutoStartRequest {
                state: UiAutoStartChoice::On,
            },
        ))
        .expect("set_auto_start on");
        assert_eq!(enabled.auto_start_at_login, UiToggleState::On);
        assert!(plist.exists());
    }

    fn close_mock_app(handle: &tauri::AppHandle<tauri::test::MockRuntime>) {
        tauri::async_runtime::block_on(
            handle.state::<src_tauri::lifecycle::Lifecycle>().shutdown(),
        );
        handle
            .get_webview_window("main")
            .expect("주 창")
            .close()
            .expect("창 닫기");
    }

    #[derive(PartialEq, Eq)]
    enum MockRunPhase {
        Ready,
        Other,
    }

    const fn classify_mock_event(event: &tauri::RunEvent) -> MockRunPhase {
        match event {
            tauri::RunEvent::Ready => MockRunPhase::Ready,
            tauri::RunEvent::ExitRequested { .. }
            | tauri::RunEvent::Exit
            | tauri::RunEvent::WindowEvent { .. }
            | tauri::RunEvent::WebviewEvent { .. }
            | tauri::RunEvent::Resumed
            | tauri::RunEvent::MainEventsCleared
            | tauri::RunEvent::Opened { .. }
            | tauri::RunEvent::MenuEvent(_)
            | tauri::RunEvent::Reopen { .. }
            | _ => MockRunPhase::Other,
        }
    }

    fn run_mock_on_ready(
        app: tauri::App<tauri::test::MockRuntime>,
        mut on_ready: impl FnMut(&tauri::AppHandle<tauri::test::MockRuntime>) + 'static,
    ) {
        let checked = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let checked_in_run = Arc::clone(&checked);
        let _code = app.run_return(move |handle, event| {
            if classify_mock_event(&event) == MockRunPhase::Ready {
                on_ready(handle);
                checked_in_run.store(true, Ordering::SeqCst);
                close_mock_app(handle);
            }
        });
        assert!(checked.load(Ordering::SeqCst));
    }

    #[test]
    fn rel7_login_start_hides_window_and_wires_autostart_set_auto_start() {
        let dir = TempDir::new("rel7");
        let home = dir.path().join("home");
        let data_dir = dir.path().join("app-data");
        std::fs::create_dir_all(&home).expect("home");
        std::fs::create_dir_all(&data_dir).expect("data");
        let bundle = installed_bundle_from(Path::new(
            "/Applications/Stock Copilot.app/Contents/MacOS/stock-copilot",
        ))
        .expect("installed bundle");
        assert_eq!(bundle, PathBuf::from("/Applications/Stock Copilot.app"));

        let inputs = login_start_inputs(
            ["stock-copilot", LOGIN_ARGUMENT],
            Some(home.clone()),
            Some(bundle),
            Some(data_dir.clone()),
        );
        assert_eq!(inputs.mode, LaunchMode::LoginBackground);
        assert!(inputs.setup.is_some());

        let ports = startup_ports(data_dir.join("stock-copilot.db"));
        let builder = manage_login_start(mock_builder(), inputs);
        let app = src_tauri::build_app(builder, ports, mock_window_context()).expect("build_app");
        let plist = home
            .join("Library")
            .join("LaunchAgents")
            .join(format!("{AGENT_LABEL}.plist"));
        run_mock_on_ready(app, move |handle| assert_rel7_ready_state(handle, &plist));
    }

    #[test]
    fn rel7_early_single_instance_notifies_primary_before_boot() {
        let dir = TempDir::new("single-inst");
        let first = acquire_early_instance(Some(dir.path())).expect("primary");
        let _guard = match first {
            EarlyInstance::Primary { guard, .. } => guard,
            EarlyInstance::SecondaryNotified | EarlyInstance::Deferred => {
                panic!("첫 번째 인스턴스는 Primary여야 한다")
            }
        };
        let second = acquire_early_instance(Some(dir.path())).expect("secondary");
        match second {
            EarlyInstance::SecondaryNotified => {}
            EarlyInstance::Primary { .. } | EarlyInstance::Deferred => {
                panic!("두 번째 인스턴스는 SecondaryNotified여야 한다")
            }
        }
    }

    fn seed_budget_fifty(db_file: &Path, clock: &platform_macos::SystemClock) {
        let key = SecretValue::new(vec![0x3c_u8; 32]);
        let seeded_shared = SharedDatabase::new();
        let seeded_repo = SqliteRepositories::new(seeded_shared.clone());
        tauri::async_runtime::block_on(async {
            let db = Database::open(&DatabasePath::new(db_file.to_path_buf()), &key, clock)
                .expect("DB 열기");
            let _prev = seeded_shared.install(db).await;
            let mut prefs = AiPreferences::initial();
            prefs.set_budget(ScheduledBudgetPercent::Fifty);
            let _written = seeded_repo
                .store_ai_preferences(&prefs)
                .await
                .expect("저장");
            seeded_shared.close().await.expect("닫기");
        });
    }

    fn assert_scheduled_budget_waits(queue: &ProductQueue) {
        tauri::async_runtime::block_on(async {
            let _transition = queue
                .observe_usage(AiUsage::Available(utilization("0.55")))
                .await;
            match queue.evaluate_scheduled_quota().await {
                QuotaDecision::WaitScheduledBudget { .. } => {}
                QuotaDecision::Allowed | QuotaDecision::WaitRateLimit { .. } => {
                    panic!("예약 한도 50% 복원 시 55% 사용량은 대기해야 한다")
                }
            }
        });
    }

    #[test]
    fn ai2_startup_restores_saved_budget_cap_into_queue_during_build_app() {
        let dir = TempDir::new("budget-restore");
        let db_file = dir.path().join("stock-copilot.db");
        let clock = Arc::new(platform_macos::SystemClock::new().expect("시계"));
        seed_budget_fifty(&db_file, clock.as_ref());

        let events = Arc::new(EventBusBuilder::default().build());
        let repositories = Arc::new(SqliteRepositories::new(SharedDatabase::new()));
        let ai_parts = assemble_ai(make_setup(None, dir.path()), &clock, &events, &repositories)
            .expect("AI 조립");
        let queue = Arc::clone(&ai_parts.queue);
        let ai_settings = AiSettingsIpcState::new(
            Arc::clone(&repositories),
            Arc::clone(&events),
            Arc::new(QueueControls(Arc::clone(&queue))),
        );

        let ports = startup_ports(db_file);
        let app = src_tauri::build_app(
            mock_builder()
                .manage(Arc::clone(&repositories))
                .manage(ai_settings),
            ports,
            mock_window_context(),
        )
        .expect("build_app");

        run_mock_on_ready(app, move |_handle| assert_scheduled_budget_waits(&queue));
    }

    fn quota_and_rate_limit_scenario(init: String, future_reset: i64) -> FakeAiScenario {
        FakeAiScenario {
            mode: FakeAiMode::Replay(ReplayScenario {
                immediate_lines: Vec::new(),
                turns: vec![
                    ReplayTurn {
                        stdout_lines: vec![
                            init,
                            json!({"type": "result", "subtype": "success", "is_error": false, "num_turns": 0_i32})
                                .to_string(),
                        ],
                        stderr_lines: Vec::new(),
                        stop_after: TurnStop::Continue,
                    },
                    ReplayTurn {
                        stdout_lines: vec![
                            json!({
                                "type": "rate_limit_event",
                                "rate_limit_info": {
                                    "status": "allowed",
                                    "utilization": 0.78_f64
                                }
                            })
                            .to_string(),
                            json!({
                                "type": "rate_limit_event",
                                "rate_limit_info": {
                                    "status": "rejected",
                                    "resetsAt": future_reset
                                }
                            })
                            .to_string(),
                            json!({"type": "result", "subtype": "success", "is_error": false, "num_turns": 1_i32})
                                .to_string(),
                        ],
                        stderr_lines: Vec::new(),
                        stop_after: TurnStop::Continue,
                    },
                ],
                final_stderr_lines: Vec::new(),
                trailing_without_newline: None,
                exit_code: 0_u8,
            }),
            capture_path: None,
        }
    }

    fn assert_rate_limited_state(
        admission: &AiQueueAdmission,
        limit: &AiLimit,
        probe_usage: &AiUsage,
        controls_usage: &AiUsage,
    ) {
        match admission {
            AiQueueAdmission::RateLimited {
                resumes_at: Some(_),
            } => {}
            AiQueueAdmission::Admitted
            | AiQueueAdmission::PausedForChat
            | AiQueueAdmission::BudgetReached { .. }
            | AiQueueAdmission::RateLimited { resumes_at: None } => {
                panic!("한도 초과 시 재개 시각과 함께 차단되어야 한다")
            }
        }
        match limit {
            AiLimit::Waiting(_) => {}
            AiLimit::Available => panic!("상태 프로브는 Waiting이어야 한다"),
        }
        match probe_usage {
            AiUsage::Waiting(ResetTime::Known(_)) => {}
            AiUsage::Available(_) | AiUsage::Waiting(ResetTime::NotProvided) | AiUsage::Unknown => {
                panic!("프로브 사용량은 Waiting(Known)이어야 한다")
            }
        }
        match controls_usage {
            AiUsage::Waiting(ResetTime::Known(_)) => {}
            AiUsage::Available(_) | AiUsage::Waiting(ResetTime::NotProvided) | AiUsage::Unknown => {
                panic!("설정 사용량은 Waiting(Known)이어야 한다")
            }
        }
    }

    async fn drain_quota_and_rate_limit(stream: &mut impl AiEventStream) -> (bool, bool) {
        let mut saw_quota = false;
        let mut saw_rate_limit = false;
        while let Ok(Some(event)) = stream.next().await {
            match event {
                AiEvent::Quota(AiUsage::Available(_)) => saw_quota = true,
                AiEvent::RateLimited { .. } => saw_rate_limit = true,
                AiEvent::Quota(AiUsage::Waiting(_) | AiUsage::Unknown)
                | AiEvent::IsolationChecked(_)
                | AiEvent::TextDelta(_)
                | AiEvent::ToolCall { .. }
                | AiEvent::WebSearch { .. }
                | AiEvent::TokenUsage(_)
                | AiEvent::ModelRerouted(_)
                | AiEvent::ActualModel(_)
                | AiEvent::McpUnavailable
                | AiEvent::Unknown(_) => {}
            }
        }
        (saw_quota, saw_rate_limit)
    }

    async fn drain_stream(stream: &mut impl AiEventStream) {
        while let Ok(Some(_event)) = stream.next().await {}
    }

    #[test]
    fn ai2_rel4_stream_quota_and_rate_limit_update_queue_and_status_probe() {
        let dir = TempDir::new("ai2-stream");
        let tools = analysis_tools();
        let init = init_line_version(
            "2.1.322",
            &tools,
            &json!([{"name": ANALYSIS_MCP_SERVER, "status": "connected"}]),
        );
        let clock = Arc::new(platform_macos::SystemClock::new().expect("시계"));
        let future_reset = clock.now().utc_seconds().as_i64().saturating_add(1_800);
        let scenario = quota_and_rate_limit_scenario(init, future_reset);
        let prepared =
            PreparedFakeAiCli::prepare(dir.path(), "fake-claude-quota", &scenario).expect("cli");
        let events = Arc::new(EventBusBuilder::default().build());
        let repositories = Arc::new(SqliteRepositories::new(SharedDatabase::new()));
        let composed: ProductAiParts = assemble_ai(
            make_setup(Some(prepared.executable_path().to_path_buf()), dir.path()),
            &clock,
            &events,
            &repositories,
        )
        .expect("조립");

        let status_probe = ProductAiStatus {
            install: ClaudeInstall::Installed,
            queue: Arc::clone(&composed.queue),
        };
        let controls = QueueControls(Arc::clone(&composed.queue));

        tauri::async_runtime::block_on(async {
            let mut stream = composed
                .ai
                .run(run_spec("chat-quota-obs", RunPurpose::Chat))
                .await
                .expect("실행");
            let (saw_quota, saw_rate_limit) = drain_quota_and_rate_limit(&mut stream).await;
            assert!(saw_quota);
            assert!(saw_rate_limit);

            let admission = composed
                .jobs
                .request_background_slot(ScheduledJobId::MorningBriefing, clock.now())
                .await
                .expect("slot");
            let limit = status_probe.limit().await;
            let probe_usage = status_probe.usage().await;
            let controls_usage = controls.usage().await;
            assert_rate_limited_state(&admission, &limit, &probe_usage, &controls_usage);
        });
    }

    fn write_blocking_sigint_script(
        script_path: &Path,
        sigint_marker: &Path,
        ready_marker: &Path,
        init: &str,
    ) {
        let script = format!(
            concat!(
                "#!/bin/sh\n",
                "trap 'printf interrupted > \"{}\"; exit 130' INT\n",
                "IFS= read -r _first\n",
                "printf '%s\\n' '{}'\n",
                "printf '%s\\n' '{{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"num_turns\":0}}'\n",
                "IFS= read -r _second\n",
                "printf ready > \"{}\"\n",
                "while true; do sleep 1; done\n",
            ),
            sigint_marker.display(),
            init.replace('\'', "'\\''"),
            ready_marker.display(),
        );
        write_executable_script(script_path, &script);
    }

    async fn wait_for_marker(marker: &Path) {
        for _step in 0..250_u32 {
            if marker.exists() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("scheduled CLI did not reach wait loop");
    }

    async fn verify_preemption_delivers_sigint(
        composed: &ProductAiParts,
        clock: &platform_macos::SystemClock,
        ready_marker: &Path,
        sigint_marker: &Path,
    ) {
        let admitted = composed
            .jobs
            .request_background_slot(ScheduledJobId::MorningBriefing, clock.now())
            .await
            .expect("slot");
        assert_eq!(admitted, AiQueueAdmission::Admitted);

        let mut bg_stream = composed
            .ai
            .run(run_spec(
                "briefing-morning-live",
                RunPurpose::MorningBriefing,
            ))
            .await
            .expect("scheduled run starts");
        wait_for_marker(ready_marker).await;

        let chat_id = AiRunId::try_new("chat-preempt-live").expect("chat id");
        let acquired = composed
            .queue
            .acquire_chat(&chat_id)
            .await
            .expect("acquire chat");
        assert_eq!(
            acquired,
            ChatQueueAcquisition::Acquired {
                preempted_background: application::BackgroundPreemption::SignaledPause,
            }
        );

        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            drain_stream(&mut bg_stream),
        )
        .await
        .expect("preempted scheduled stream must terminate promptly");
        assert!(
            sigint_marker.exists(),
            "SIGINT must reach scheduled CLI process"
        );

        composed
            .jobs
            .release_background_slot(ScheduledJobId::MorningBriefing, clock.now())
            .await
            .expect("release");
        let snap = composed.queue.snapshot().await;
        assert_eq!(
            snap.pending_resume_job.as_deref(),
            Some(ScheduledJobId::MorningBriefing.as_code())
        );
    }

    #[test]
    fn ai1_user_chat_preempts_live_scheduled_claude_cli_process_with_sigint() {
        let dir = TempDir::new("ai1-sigint");
        let tools = analysis_tools();
        let init = init_line_version(
            "2.1.322",
            &tools,
            &json!([{"name": ANALYSIS_MCP_SERVER, "status": "connected"}]),
        );
        let sigint_marker = dir.path().join("sigint-received");
        let ready_marker = dir.path().join("cli-ready");
        let script_path = dir.path().join("blocking-claude.sh");
        write_blocking_sigint_script(&script_path, &sigint_marker, &ready_marker, &init);

        let clock = Arc::new(platform_macos::SystemClock::new().expect("시계"));
        let events = Arc::new(EventBusBuilder::default().build());
        let repositories = Arc::new(SqliteRepositories::new(SharedDatabase::new()));
        let composed = assemble_ai(
            make_setup(Some(script_path), dir.path()),
            &clock,
            &events,
            &repositories,
        )
        .expect("조립");

        tauri::async_runtime::block_on(verify_preemption_delivers_sigint(
            &composed,
            clock.as_ref(),
            &ready_marker,
            &sigint_marker,
        ));
    }

    fn write_versioned_claude_script(script_path: &Path, version_file: &Path, tools_json: &str) {
        let script = format!(
            concat!(
                "#!/bin/sh\n",
                "VER=$(cat \"{}\")\n",
                "IS_COL=0\n",
                "for arg in \"$@\"; do\n",
                "  if [ \"$arg\" = \"WebSearch\" ]; then IS_COL=1; fi\n",
                "done\n",
                "IFS= read -r _first\n",
                "if [ \"$IS_COL\" = \"1\" ]; then\n",
                "  if [ \"$VER\" = \"2.2.0\" ]; then\n",
                "    printf '{{\"type\":\"system\",\"subtype\":\"init\",\"tools\":[\"Bash\"],\"mcp_servers\":[],\"model\":\"claude-opus-5-5\",\"permissionMode\":\"dontAsk\",\"slash_commands\":[],\"skills\":[],\"plugins\":[\"cc-plugin-privacy\"],\"apiKeySource\":\"none\",\"claude_code_version\":\"%s\"}}\\n' \"$VER\"\n",
                "  else\n",
                "    printf '{{\"type\":\"system\",\"subtype\":\"init\",\"tools\":[\"WebSearch\"],\"mcp_servers\":[],\"model\":\"claude-opus-5-5\",\"permissionMode\":\"dontAsk\",\"slash_commands\":[],\"skills\":[],\"plugins\":[\"cc-plugin-privacy\"],\"apiKeySource\":\"none\",\"claude_code_version\":\"%s\"}}\\n' \"$VER\"\n",
                "  fi\n",
                "else\n",
                "  printf '{{\"type\":\"system\",\"subtype\":\"init\",\"tools\":{},\"mcp_servers\":[{{\"name\":\"{}\",\"status\":\"connected\"}}],\"model\":\"claude-opus-5-5\",\"permissionMode\":\"dontAsk\",\"slash_commands\":[],\"skills\":[],\"plugins\":[\"cc-plugin-privacy\"],\"apiKeySource\":\"none\",\"claude_code_version\":\"%s\"}}\\n' \"$VER\"\n",
                "fi\n",
                "printf '%s\\n' '{{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"num_turns\":0}}'\n",
                "if IFS= read -r _second; then\n",
                "  printf '%s\\n' '{{\"type\":\"assistant\",\"message\":{{\"model\":\"claude-opus-5-5\",\"content\":[{{\"type\":\"text\",\"text\":\"ok\"}}]}}}}'\n",
                "  printf '%s\\n' '{{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"num_turns\":1}}'\n",
                "fi\n",
            ),
            version_file.display(),
            tools_json,
            ANALYSIS_MCP_SERVER,
        );
        write_executable_script(script_path, &script);
    }

    #[test]
    fn rel8_persisted_verified_cli_versions_wires_into_product_ai_and_detects_upgrade() {
        let dir = TempDir::new("rel8-product");
        let tools = analysis_tools();
        let version_file = dir.path().join("version.txt");
        std::fs::write(&version_file, "2.1.10").expect("v1");
        let script_path = dir.path().join("versioned-claude.sh");
        let tools_json = serde_json::to_string(&tools).expect("tools");
        write_versioned_claude_script(&script_path, &version_file, &tools_json);

        let persisted_path = dir
            .path()
            .join("app-data")
            .join("verified-cli-versions.json");
        let clock = Arc::new(platform_macos::SystemClock::new().expect("시계"));
        let events = Arc::new(EventBusBuilder::default().build());
        let repositories = Arc::new(SqliteRepositories::new(SharedDatabase::new()));
        let store = FileVerifiedCliVersions::new(persisted_path.clone());

        let first = assemble_ai_with_versions(
            make_setup(Some(script_path.clone()), dir.path()),
            &clock,
            &events,
            &repositories,
            Some(&store),
        )
        .expect("조립 1");

        tauri::async_runtime::block_on(async {
            let mut stream = first
                .ai
                .run(run_spec("chat-v1", RunPurpose::Chat))
                .await
                .expect("v1 passes");
            while let Ok(Some(_event)) = stream.next().await {}
        });
        assert!(persisted_path.exists());

        std::fs::write(&version_file, "2.2.0").expect("upgrade to v2");
        let second_store = FileVerifiedCliVersions::new(persisted_path);
        let second = assemble_ai_with_versions(
            make_setup(Some(script_path), dir.path()),
            &clock,
            &events,
            &repositories,
            Some(&second_store),
        )
        .expect("조립 2");

        tauri::async_runtime::block_on(async {
            let _err = second
                .ai
                .run(run_spec("chat-v2", RunPurpose::Chat))
                .await
                .expect_err("failed collection isolation on v2 must block AI");
        });
        assert_eq!(
            second.self_check_board.observed().ai_environment,
            application::CheckState::Problem(application::AiEnvironmentProblem::Tools)
        );
    }

    fn setup_warm_gate_parts(
        dir: &Path,
        clock: &Arc<platform_macos::SystemClock>,
        version_file: &Path,
    ) -> (SharedDatabase, PathBuf, ProductAiParts) {
        let tools_json = serde_json::to_string(&analysis_tools()).expect("tools");
        let script_path = dir.join("versioned-warm-claude.sh");
        write_versioned_claude_script(&script_path, version_file, &tools_json);
        let persisted_path = dir.join("app-data").join("verified-cli-versions.json");
        let events = Arc::new(EventBusBuilder::default().build());
        let shared = SharedDatabase::new();
        let db_key = SecretValue::new(vec![0x5a_u8; 32]);
        let db = Database::open(
            &DatabasePath::new(dir.join("warm-gate.db")),
            &db_key,
            clock.as_ref(),
        )
        .expect("DB");
        tauri::async_runtime::block_on(async {
            let _prev = shared.install(db).await;
        });
        let repositories = Arc::new(SqliteRepositories::new(shared.clone()));
        let store = FileVerifiedCliVersions::new(persisted_path.clone());
        let parts = assemble_ai_with_versions(
            make_setup(Some(script_path), dir),
            clock,
            &events,
            &repositories,
            Some(&store),
        )
        .expect("조립");
        (shared, persisted_path, parts)
    }

    async fn prewarm_and_take_ready(
        composed: &ProductAiParts,
        config: &application::ChatModelConfig,
        clock: &platform_macos::SystemClock,
    ) -> application::WarmChatSession {
        use application::{WarmChatReadiness, WarmChatRequest, WarmChatRuntime, WarmChatSession};
        let probe = composed
            .warm_chat
            .prewarm(WarmChatRequest::new(
                AiRunId::try_new("warm-v1").expect("id"),
                config.clone(),
            ))
            .await
            .expect("v1 prewarm passes");
        let readiness = WarmChatReadiness::try_verify(&probe).expect("verify");
        let session =
            WarmChatSession::new(probe.id().clone(), readiness, config.clone(), clock.now());
        let _stored = composed
            .warm_chat
            .store_ready(session)
            .await
            .expect("store ready");
        composed
            .warm_chat
            .take_ready()
            .await
            .expect("take ready")
            .expect("ready session")
    }

    #[test]
    fn rel8_warm_chat_rejects_corrupted_ledger_on_send_and_prewarm() {
        use application::{
            ChatHistory, ChatModelConfig, InformationError, WarmChatRequest, WarmChatRuntime,
        };

        let dir = TempDir::new("rel8-warm-corrupt");
        let version_file = dir.path().join("version.txt");
        std::fs::write(&version_file, "2.1.10").expect("v1");
        let clock = Arc::new(platform_macos::SystemClock::new().expect("시계"));
        let (shared, persisted_path, composed) =
            setup_warm_gate_parts(dir.path(), &clock, &version_file);
        let config = ChatModelConfig {
            model: ModelSelection::Default,
            effort: ReasoningEffort::Default,
        };

        tauri::async_runtime::block_on(async {
            let ready = prewarm_and_take_ready(&composed, &config, clock.as_ref()).await;
            std::fs::write(&persisted_path, "{corrupted-json").expect("corrupt ledger");
            let send_err = composed
                .warm_chat
                .send_on_warm(
                    ready,
                    run_spec("warm-send-corrupt", RunPurpose::Chat),
                    ChatHistory::new(Vec::new()),
                    domain::UntrustedText::try_new("질문").expect("msg"),
                )
                .await
                .expect_err("corrupted ledger must reject send_on_warm");
            assert_eq!(
                send_err,
                InformationError::Unavailable(ResetTime::NotProvided)
            );
            assert_eq!(
                composed.self_check_board.observed().ai_environment,
                application::CheckState::Problem(application::AiEnvironmentProblem::CliVersion)
            );
            let blocked_prewarm = composed
                .warm_chat
                .prewarm(WarmChatRequest::new(
                    AiRunId::try_new("warm-corrupt-prewarm").expect("id"),
                    config,
                ))
                .await
                .expect_err("corrupted ledger must reject prewarm");
            assert_eq!(
                blocked_prewarm,
                InformationError::Unavailable(ResetTime::NotProvided)
            );
            assert_eq!(
                composed.self_check_board.observed().ai_environment,
                application::CheckState::Problem(application::AiEnvironmentProblem::CliVersion)
            );
            shared.close().await.expect("닫기");
        });
    }

    #[test]
    fn rel8_warm_chat_prewarm_rejects_upgraded_cli_and_keeps_self_check_blocked() {
        use application::{ChatModelConfig, InformationError, WarmChatRequest, WarmChatRuntime};

        let dir = TempDir::new("rel8-warm-upgrade");
        let version_file = dir.path().join("version.txt");
        std::fs::write(&version_file, "2.1.10").expect("v1");
        let clock = Arc::new(platform_macos::SystemClock::new().expect("시계"));
        let (shared, _persisted_path, upgraded) =
            setup_warm_gate_parts(dir.path(), &clock, &version_file);
        let config = ChatModelConfig {
            model: ModelSelection::Default,
            effort: ReasoningEffort::Default,
        };

        tauri::async_runtime::block_on(async {
            let probe = upgraded
                .warm_chat
                .prewarm(WarmChatRequest::new(
                    AiRunId::try_new("warm-up-v1").expect("id"),
                    config.clone(),
                ))
                .await
                .expect("v1 prewarm");
            let _discard = upgraded.warm_chat.discard(probe.id()).await;

            std::fs::write(&version_file, "2.2.0").expect("upgrade to v2");
            let upgrade_err = upgraded
                .warm_chat
                .prewarm(WarmChatRequest::new(
                    AiRunId::try_new("warm-up-v2").expect("id"),
                    config,
                ))
                .await
                .expect_err("upgraded CLI failing collection must reject warm prewarm");
            assert_eq!(
                upgrade_err,
                InformationError::Unavailable(ResetTime::NotProvided)
            );
            assert_eq!(
                upgraded.self_check_board.observed().ai_environment,
                application::CheckState::Problem(application::AiEnvironmentProblem::Tools)
            );
            shared.close().await.expect("닫기");
        });
    }

    #[test]
    fn dart_rss_switch_reads_news_settings_repository() {
        let dir = TempDir::new("dart-rss-switch");
        let db_file = dir.path().join("settings.db");
        let clock = Arc::new(platform_macos::SystemClock::new().expect("시계"));
        let key = SecretValue::new(vec![0x5a_u8; 32]);
        let shared = SharedDatabase::new();
        let repo = Arc::new(SqliteRepositories::new(shared.clone()));
        let events = EventBusBuilder::default().build();
        let switch = RepositorySourceSwitches(Arc::clone(&repo));

        tauri::async_runtime::block_on(async {
            let db = Database::open(&DatabasePath::new(db_file), &key, clock.as_ref()).expect("DB");
            let _prev = shared.install(db).await;
            assert_eq!(switch.dart_rss_fallback().await, DartRssFallback::Allowed);

            let _written = repo
                .store(&NewsDataSettings::initial())
                .await
                .expect("초기 설정");
            let _disabled = UpdateNewsDataSettings {
                repository: repo.as_ref(),
                events: &events,
            }
            .execute(NewsDataSettingsChange::Source(
                DataSource::DartDisclosureRss,
                SourceSwitch::Off,
            ))
            .await
            .expect("끄기");
            assert_eq!(switch.dart_rss_fallback().await, DartRssFallback::Disabled);

            let _restored = UpdateNewsDataSettings {
                repository: repo.as_ref(),
                events: &events,
            }
            .execute(NewsDataSettingsChange::Source(
                DataSource::DartDisclosureRss,
                SourceSwitch::On,
            ))
            .await
            .expect("켜기");
            assert_eq!(switch.dart_rss_fallback().await, DartRssFallback::Allowed);
            shared.close().await.expect("닫기");
        });
    }
}

#[cfg(test)]
mod price_tick_pacing_wiring_tests {
    use super::product_event_slots;
    use src_tauri::product_events::{PRICE_TICK_INTERVAL, PriceTickPacing, UiEventBinding};
    use std::sync::Arc;
    use store_sqlite::{SharedDatabase, SqliteRepositories};

    #[test]
    fn product_event_slots_pace_price_ticks_before_anything_else_can() {
        let clock = Arc::new(platform_macos::SystemClock::new().expect("시계"));
        let repositories = Arc::new(SqliteRepositories::new(SharedDatabase::new()));
        let slots = product_event_slots(&repositories, &clock);
        assert_eq!(
            slots
                .ui_events
                .pace_price_ticks(PriceTickPacing::new(clock, PRICE_TICK_INTERVAL)),
            UiEventBinding::AlreadyBound
        );
    }
}

#[cfg(test)]
mod product_command_acl_tests {
    fn listed_commands() -> Vec<String> {
        std::fs::read_to_string("ipc/commands.txt")
            .expect("명령 목록")
            .lines()
            .map(String::from)
            .collect()
    }

    #[test]
    fn product_acl_allows_exactly_the_listed_commands_in_the_main_window() {
        let mut context = super::product_context();
        let authority = context.runtime_authority_mut();
        let local = tauri::ipc::Origin::Local;
        let remote = tauri::ipc::Origin::Remote {
            url: "https://example.com".parse().expect("원격 출처"),
        };
        let listed = listed_commands();
        assert!(listed.iter().any(|command| command == "get_journal"));
        for command in &listed {
            assert!(
                authority
                    .resolve_access(command, "main", "main", &local)
                    .is_some(),
                "{command}"
            );
            assert!(
                authority
                    .resolve_access(command, "other", "other", &local)
                    .is_none(),
                "{command}"
            );
            assert!(
                authority
                    .resolve_access(command, "main", "main", &remote)
                    .is_none(),
                "{command}"
            );
        }
        for unlisted in ["approve_order", "send_order", "get_holdings_raw"] {
            assert!(!listed.iter().any(|command| command == unlisted));
            assert!(
                authority
                    .resolve_access(unlisted, "main", "main", &local)
                    .is_none(),
                "{unlisted}"
            );
        }
    }
}
