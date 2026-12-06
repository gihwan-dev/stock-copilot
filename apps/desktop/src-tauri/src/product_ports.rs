use crate::platform::notifier::FilteredNotifier;
use crate::platform::system_notification::SystemNotificationDelivery;
use crate::ports::PortTypes;
use crate::unavailable::{Unavailable, UnavailableFeed};
use application::{
    AiProvider, AuditLog, ChatNumberEvidence, ChatQueuePort, ChatRepository, ChatRunLedger,
    EstimateRepository, Fundamentals, MacroSeries, MarketDataRepository, NewsRepository,
    ProposalRepository, SettingsRepository, SignalRepository, ThesisRepository,
    TransactionRepository, ValuationRepository,
};
use std::marker::PhantomData;

pub trait ExternalSourcePorts {
    type Macro: MacroSeries + 'static;
    type Fund: Fundamentals + 'static;
}

impl ExternalSourcePorts for Unavailable {
    type Macro = Self;
    type Fund = Self;
}

type CoreMarker<Store, Secrets, Ai, Queue> = fn() -> (Store, Secrets, Ai, Queue);
type MarketMarker<Jobs, Broker, Holdings, Sources> = fn() -> (Jobs, Broker, Holdings, Sources);

#[derive(Debug)]
pub struct ProductPorts<Store, Secrets, Ai, Queue, Jobs, Broker, Holdings, Sources = Unavailable>(
    PhantomData<CoreMarker<Store, Secrets, Ai, Queue>>,
    PhantomData<MarketMarker<Jobs, Broker, Holdings, Sources>>,
);

impl<Store, Secrets, Ai, Queue, Jobs, Broker, Holdings, Sources> PortTypes
    for ProductPorts<Store, Secrets, Ai, Queue, Jobs, Broker, Holdings, Sources>
where
    Holdings: application::PortfolioRepository + 'static,
    Broker: application::BrokerRead + application::MarketInfo + 'static,
    Sources: ExternalSourcePorts + 'static,
    Ai: AiProvider + 'static,
    Queue: ChatQueuePort + 'static,
    Jobs: scheduler::AiJobQueue + 'static,
    Store: ChatRepository
        + ChatRunLedger
        + ChatNumberEvidence
        + TransactionRepository
        + MarketDataRepository
        + NewsRepository
        + ThesisRepository
        + EstimateRepository
        + SignalRepository
        + ProposalRepository
        + ValuationRepository
        + SettingsRepository
        + AuditLog
        + 'static,
    Secrets: application::SecretStore + 'static,
{
    type BrokerRead = Broker;
    type MarketInfo = Broker;
    type MacroSeries = Sources::Macro;
    type NewsFeed = UnavailableFeed;
    type Fundamentals = Sources::Fund;
    type AiProvider = Ai;
    type ChatRepository = Store;
    type ChatRunLedger = Store;
    type ChatQueuePort = Queue;
    type WarmChatRuntime = Unavailable;
    type AiJobQueue = Jobs;
    type PortfolioRepository = Holdings;
    type TransactionRepository = Store;
    type MarketDataRepository = Store;
    type NewsRepository = Store;
    type ThesisRepository = Store;
    type EstimateRepository = Store;
    type SignalRepository = Store;
    type ProposalRepository = Store;
    type ValuationRepository = Store;
    type SettingsRepository = Store;
    type AuditLog = Store;
    type SecretStore = Secrets;
    type Clock = platform_macos::SystemClock;
    type Notifier = FilteredNotifier<SystemNotificationDelivery<tauri::Wry>>;
    type UserPresence = platform_macos::MacOsPresence<
        platform_macos::NativeRiskDialog,
        platform_macos::NativeOrderDialog,
        platform_macos::LocalDeviceOwnerAuth,
    >;
}
