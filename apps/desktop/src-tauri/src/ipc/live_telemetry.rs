use std::fmt;
use std::sync::Arc;

use application::{Clock, SourceState, SourceStatus, StoredView};
use domain::{
    DataSource, FxPair, FxRateKind, KnownMarket, PortfolioValuation, SyncOutcome, Timestamp, Total,
};
use scheduler::{
    JobActivity, JobEnablement, JobRunOutcome, JobStatusSnapshot, JobTriggers, ScheduledJobId,
};
use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Manager, Runtime};

use super::briefing::kst_iso;
use super::dashboard_research::{ActiveResearchWork, DashboardReader};
use super::error::{IpcError, IpcErrorKind};
use super::estimate_activity::{
    EstimateRunParts, UiEstimateActivity, estimate_runs, load_estimate_activity,
};
use super::self_check::{SelfCheckIpcState, UiCheckDetail};
use super::signals::SignalsIpcState;
use super::state::{ScreenState, SecretPresence};
use crate::holdings_link::InstrumentDirectory;
use crate::platform::collector::{
    CollectorActivityState, CollectorTelemetryBoard, CollectorTelemetrySnapshot,
};
use crate::platform::job_settings::ScheduleIpcState;
use crate::toss_link::{TossConnectionState, TossLinkState};
use crate::toss_stream::{StreamRuntimeState, TossStreamRuntime};

#[cfg(test)]
mod collector_tests;
#[cfg(test)]
mod journal_task_tests;
#[cfg(test)]
mod tests;

const SECONDS_PER_DAY: i64 = 86_400;
const KR_OPEN_MINUTE: i64 = 9 * 60;
const KR_CLOSE_MINUTE: i64 = 15 * 60 + 30;
const US_OPEN_MINUTE: i64 = 9 * 60 + 30;
const US_CLOSE_MINUTE: i64 = 16 * 60;

#[derive(Clone)]
pub struct LiveTelemetryClock(Arc<dyn Clock>);

impl fmt::Debug for LiveTelemetryClock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LiveTelemetryClock")
    }
}

impl LiveTelemetryClock {
    #[must_use]
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self(clock)
    }

    #[must_use]
    pub fn now(&self) -> Timestamp {
        self.0.now()
    }

    #[must_use]
    pub fn now_kst(&self) -> Option<String> {
        kst_iso(self.0.now())
    }
}

#[must_use]
pub(crate) fn managed_now_kst<R: Runtime>(app: &AppHandle<R>) -> Option<String> {
    app.try_state::<LiveTelemetryClock>()?.now_kst()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiMarketLinkState {
    #[serde(rename = "stream-connected")]
    StreamConnected,
    #[serde(rename = "stream-reconnecting")]
    StreamReconnecting,
    #[serde(rename = "polling")]
    Polling,
    #[serde(rename = "market-closed")]
    MarketClosed,
    #[serde(rename = "disconnected")]
    Disconnected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiMarketOpenState {
    #[serde(rename = "open")]
    Open,
    #[serde(rename = "closed")]
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiTelemetryTaskKind {
    #[serde(rename = "holdings-sync")]
    HoldingsSync,
    #[serde(rename = "transactions-sync")]
    TransactionsSync,
    #[serde(rename = "briefing")]
    Briefing,
    #[serde(rename = "journal-review")]
    JournalReview,
    #[serde(rename = "research")]
    Research,
    #[serde(rename = "estimate")]
    Estimate,
    #[serde(rename = "backfill")]
    Backfill,
    #[serde(rename = "scoring")]
    Scoring,
    #[serde(rename = "backup")]
    Backup,
    #[serde(rename = "other-job")]
    OtherJob,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiTelemetryTask {
    pub kind: UiTelemetryTaskKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Type)]
pub enum UiTelemetryChannelId {
    #[serde(rename = "toss-quote")]
    TossQuote,
    #[serde(rename = "account-sync")]
    AccountSync,
    #[serde(rename = "exchange-rate")]
    ExchangeRate,
    #[serde(rename = "disclosures-news")]
    DisclosuresNews,
    #[serde(rename = "fundamentals-macro")]
    FundamentalsMacro,
    #[serde(rename = "ai-jobs")]
    AiJobs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiTelemetryTransport {
    #[serde(rename = "socket")]
    Socket,
    #[serde(rename = "polling")]
    Polling,
    #[serde(rename = "scheduled")]
    Scheduled,
    #[serde(rename = "on-demand")]
    OnDemand,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiTelemetryHealth {
    #[serde(rename = "live")]
    Live,
    #[serde(rename = "active")]
    Active,
    #[serde(rename = "idle")]
    Idle,
    #[serde(rename = "closed")]
    Closed,
    #[serde(rename = "error")]
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiTelemetryChannel {
    pub id: UiTelemetryChannelId,
    pub transport: UiTelemetryTransport,
    pub health: UiTelemetryHealth,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub last_received_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub next_check_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiLiveTelemetry {
    pub server_now: String,
    pub market_link: UiMarketLinkState,
    pub kr_market: UiMarketOpenState,
    pub us_market: UiMarketOpenState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub last_checked_at: Option<String>,
    pub active_tasks: Vec<UiTelemetryTask>,
    pub channels: Vec<UiTelemetryChannel>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BrokerLinkHealth {
    Connected,
    Disconnected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamLinkObservation {
    Connected,
    Reconnecting,
    FallbackRest,
    Idle,
    Shutdown,
}

#[derive(Debug, Clone, Default)]
pub struct PortfolioTimestamps {
    pub portfolio_recorded: Option<Timestamp>,
    pub latest_holding_observed: Option<Timestamp>,
    pub exchange_rate_as_of: Option<Timestamp>,
}

#[derive(Debug, Clone)]
pub struct TelemetryInputs {
    pub now: Timestamp,
    pub stream: Option<StreamLinkObservation>,
    pub toss_detail: Option<UiCheckDetail>,
    pub toss_keys: Option<SecretPresence>,
    pub cached_kr_open: Option<bool>,
    pub cached_us_open: Option<bool>,
    pub jobs: Vec<JobStatusSnapshot>,
    pub job_activity: Vec<(ScheduledJobId, JobActivity)>,
    pub source_statuses: Vec<SourceStatus>,
    pub portfolio: PortfolioTimestamps,
    pub active_research: Vec<ActiveResearchWork>,
    pub active_estimates: Vec<String>,
}

fn schedule_market_open(now: Timestamp, market: KnownMarket) -> UiMarketOpenState {
    let Ok(zoned) = now.in_exchange_zone(market) else {
        return UiMarketOpenState::Closed;
    };
    let Some(local_seconds) = zoned
        .utc_seconds()
        .as_i64()
        .checked_add(i64::from(*zoned.offset_seconds().as_i32()))
    else {
        return UiMarketOpenState::Closed;
    };
    let day = local_seconds.div_euclid(SECONDS_PER_DAY);
    let weekday = (day.saturating_add(3)).rem_euclid(7);
    if weekday >= 5 {
        return UiMarketOpenState::Closed;
    }
    let minute = local_seconds.rem_euclid(SECONDS_PER_DAY).div_euclid(60);
    let (open_minute, close_minute) = match market {
        KnownMarket::Kr => (KR_OPEN_MINUTE, KR_CLOSE_MINUTE),
        KnownMarket::Us => (US_OPEN_MINUTE, US_CLOSE_MINUTE),
    };
    if (open_minute..close_minute).contains(&minute) {
        UiMarketOpenState::Open
    } else {
        UiMarketOpenState::Closed
    }
}

fn resolve_market_open(
    now: Timestamp,
    market: KnownMarket,
    cached: Option<bool>,
) -> UiMarketOpenState {
    match cached {
        Some(true) => UiMarketOpenState::Open,
        Some(false) => UiMarketOpenState::Closed,
        None => schedule_market_open(now, market),
    }
}

const fn broker_link_health(
    toss_detail: Option<UiCheckDetail>,
    toss_keys: Option<SecretPresence>,
) -> BrokerLinkHealth {
    match toss_keys {
        Some(SecretPresence::NotConfigured) => return BrokerLinkHealth::Disconnected,
        Some(SecretPresence::Configured) | None => {}
    }
    match toss_detail {
        Some(
            UiCheckDetail::TossNeedsKeys
            | UiCheckDetail::TossKeyInvalid
            | UiCheckDetail::TossKeyPermission
            | UiCheckDetail::TossAccountMissing
            | UiCheckDetail::IpNotAllowed
            | UiCheckDetail::TossKeyShared,
        ) => BrokerLinkHealth::Disconnected,
        Some(
            UiCheckDetail::Healthy
            | UiCheckDetail::ClaudeMissing
            | UiCheckDetail::ClaudeSignedOut
            | UiCheckDetail::AiEnvTools
            | UiCheckDetail::AiEnvMcpServers
            | UiCheckDetail::AiEnvPlugins
            | UiCheckDetail::AiEnvSkills
            | UiCheckDetail::AiEnvSlashCommands
            | UiCheckDetail::AiEnvPermissionMode
            | UiCheckDetail::AiEnvApiKeySource
            | UiCheckDetail::AiEnvCliVersion
            | UiCheckDetail::AiLimitWaiting
            | UiCheckDetail::WebModelBlocked
            | UiCheckDetail::WebModelRetrying
            | UiCheckDetail::OrderRiskNotice
            | UiCheckDetail::OrderExchangeSetting
            | UiCheckDetail::OrderDollarShortage
            | UiCheckDetail::OrderReconciliationMismatched
            | UiCheckDetail::OrderReconciliationIncomplete
            | UiCheckDetail::OrderReconciliationFailed,
        )
        | None => BrokerLinkHealth::Connected,
    }
}

const fn resolve_market_link(
    stream: Option<StreamLinkObservation>,
    broker_health: BrokerLinkHealth,
    kr_market: UiMarketOpenState,
    us_market: UiMarketOpenState,
) -> UiMarketLinkState {
    match broker_health {
        BrokerLinkHealth::Disconnected => return UiMarketLinkState::Disconnected,
        BrokerLinkHealth::Connected => {}
    }
    match stream {
        Some(StreamLinkObservation::Connected) => UiMarketLinkState::StreamConnected,
        Some(StreamLinkObservation::Reconnecting) => UiMarketLinkState::StreamReconnecting,
        Some(
            StreamLinkObservation::FallbackRest
            | StreamLinkObservation::Idle
            | StreamLinkObservation::Shutdown,
        )
        | None => match (kr_market, us_market) {
            (UiMarketOpenState::Open, _) | (_, UiMarketOpenState::Open) => {
                UiMarketLinkState::Polling
            }
            (UiMarketOpenState::Closed, UiMarketOpenState::Closed) => {
                UiMarketLinkState::MarketClosed
            }
        },
    }
}

const fn is_active_job(activity: JobActivity) -> bool {
    match activity {
        JobActivity::Queued | JobActivity::Running => true,
        JobActivity::Idle | JobActivity::Waiting(_) => false,
    }
}

const fn task_kind_for_job(id: ScheduledJobId) -> UiTelemetryTaskKind {
    match id {
        ScheduledJobId::PortfolioSync | ScheduledJobId::DailyValuationSnapshot => {
            UiTelemetryTaskKind::HoldingsSync
        }
        ScheduledJobId::TransactionsSync => UiTelemetryTaskKind::TransactionsSync,
        ScheduledJobId::MorningBriefing
        | ScheduledJobId::ClosingReview
        | ScheduledJobId::PreUsMarketCheck
        | ScheduledJobId::WeeklyReview => UiTelemetryTaskKind::Briefing,
        ScheduledJobId::JournalReview => UiTelemetryTaskKind::JournalReview,
        ScheduledJobId::CandidateDiscovery => UiTelemetryTaskKind::Research,
        ScheduledJobId::EstimateCycle | ScheduledJobId::InstrumentEstimate => {
            UiTelemetryTaskKind::Estimate
        }
        ScheduledJobId::EstimateResolution
        | ScheduledJobId::UsEstimateResolution
        | ScheduledJobId::RuleSignalResolution
        | ScheduledJobId::UsRuleSignalResolution => UiTelemetryTaskKind::Scoring,
        ScheduledJobId::DailyBackup => UiTelemetryTaskKind::Backup,
        ScheduledJobId::NewsCollection
        | ScheduledJobId::IntradayCompaction
        | ScheduledJobId::NewsRetention
        | ScheduledJobId::TossSpecWatch
        | ScheduledJobId::IntradayWatch
        | ScheduledJobId::SignalJudgment
        | ScheduledJobId::UsSignalJudgment
        | ScheduledJobId::WeeklyRuleSignalExport => UiTelemetryTaskKind::OtherJob,
    }
}

fn job_snapshot(jobs: &[JobStatusSnapshot], id: ScheduledJobId) -> Option<&JobStatusSnapshot> {
    jobs.iter().find(|job| job.id == id)
}

fn job_next_due(snapshot: &JobStatusSnapshot) -> Option<Timestamp> {
    match snapshot.config.enabled {
        JobEnablement::Enabled => snapshot.next_due,
        JobEnablement::Disabled => None,
    }
}

const fn job_failed(snapshot: &JobStatusSnapshot) -> bool {
    match snapshot.last_outcome {
        Some(JobRunOutcome::Failed(_)) => true,
        Some(
            JobRunOutcome::Executed(_)
            | JobRunOutcome::SkippedMissedWindow
            | JobRunOutcome::DeferredByAiQueue { .. },
        )
        | None => false,
    }
}

fn any_job_active(activity: &[(ScheduledJobId, JobActivity)], ids: &[ScheduledJobId]) -> bool {
    activity
        .iter()
        .any(|(id, state)| ids.contains(id) && is_active_job(*state))
}

fn max_job_succeeded(jobs: &[JobStatusSnapshot], ids: &[ScheduledJobId]) -> Option<Timestamp> {
    ids.iter()
        .filter_map(|id| job_snapshot(jobs, *id)?.last_succeeded_at)
        .max()
}

fn min_job_next_due(jobs: &[JobStatusSnapshot], ids: &[ScheduledJobId]) -> Option<Timestamp> {
    ids.iter()
        .filter_map(|id| job_next_due(job_snapshot(jobs, *id)?))
        .min()
}

fn any_job_failed(jobs: &[JobStatusSnapshot], ids: &[ScheduledJobId]) -> bool {
    ids.iter()
        .filter_map(|id| job_snapshot(jobs, *id))
        .any(job_failed)
}

fn max_source_success(
    source_statuses: &[SourceStatus],
    matcher: fn(DataSource) -> bool,
) -> Option<Timestamp> {
    source_statuses
        .iter()
        .filter(|status| matcher(status.source()))
        .filter_map(SourceStatus::last_success_at)
        .max()
}

const fn is_disclosure_or_news_source(source: DataSource) -> bool {
    match source {
        DataSource::KindDisclosure
        | DataSource::DartDisclosureApi
        | DataSource::DartDisclosureRss
        | DataSource::Hankyung
        | DataSource::Maekyung
        | DataSource::Yonhap
        | DataSource::Edaily
        | DataSource::SegyeFinance
        | DataSource::GoogleNews
        | DataSource::YahooFinance => true,
        DataSource::DartFundamentals
        | DataSource::KindCorpList
        | DataSource::WebSearch
        | DataSource::SecEdgar
        | DataSource::BankOfKorea
        | DataSource::FederalReserve
        | DataSource::UsTreasury
        | DataSource::Fred => false,
    }
}

const fn is_fundamentals_or_macro_source(source: DataSource) -> bool {
    match source {
        DataSource::DartFundamentals
        | DataSource::KindCorpList
        | DataSource::SecEdgar
        | DataSource::BankOfKorea
        | DataSource::FederalReserve
        | DataSource::UsTreasury
        | DataSource::Fred => true,
        DataSource::KindDisclosure
        | DataSource::DartDisclosureApi
        | DataSource::DartDisclosureRss
        | DataSource::Hankyung
        | DataSource::Maekyung
        | DataSource::Yonhap
        | DataSource::Edaily
        | DataSource::SegyeFinance
        | DataSource::GoogleNews
        | DataSource::WebSearch
        | DataSource::YahooFinance => false,
    }
}

const fn is_fx_source(source: DataSource) -> bool {
    match source {
        DataSource::BankOfKorea => true,
        DataSource::KindDisclosure
        | DataSource::DartDisclosureApi
        | DataSource::DartDisclosureRss
        | DataSource::DartFundamentals
        | DataSource::KindCorpList
        | DataSource::Hankyung
        | DataSource::Maekyung
        | DataSource::Yonhap
        | DataSource::Edaily
        | DataSource::SegyeFinance
        | DataSource::GoogleNews
        | DataSource::WebSearch
        | DataSource::YahooFinance
        | DataSource::SecEdgar
        | DataSource::FederalReserve
        | DataSource::UsTreasury
        | DataSource::Fred => false,
    }
}

const ACCOUNT_JOBS: [ScheduledJobId; 2] = [
    ScheduledJobId::PortfolioSync,
    ScheduledJobId::TransactionsSync,
];

const AI_JOBS: [ScheduledJobId; 10] = [
    ScheduledJobId::EstimateCycle,
    ScheduledJobId::InstrumentEstimate,
    ScheduledJobId::MorningBriefing,
    ScheduledJobId::ClosingReview,
    ScheduledJobId::PreUsMarketCheck,
    ScheduledJobId::WeeklyReview,
    ScheduledJobId::CandidateDiscovery,
    ScheduledJobId::SignalJudgment,
    ScheduledJobId::UsSignalJudgment,
    ScheduledJobId::JournalReview,
];

const fn task_detail_for_job(id: ScheduledJobId) -> Option<&'static str> {
    match id {
        ScheduledJobId::PortfolioSync
        | ScheduledJobId::TransactionsSync
        | ScheduledJobId::InstrumentEstimate
        | ScheduledJobId::DailyBackup
        | ScheduledJobId::IntradayCompaction
        | ScheduledJobId::NewsRetention
        | ScheduledJobId::TossSpecWatch
        | ScheduledJobId::WeeklyRuleSignalExport
        | ScheduledJobId::JournalReview => None,
        ScheduledJobId::DailyValuationSnapshot => Some("일일 평가 기록"),
        ScheduledJobId::MorningBriefing => Some("아침 브리핑"),
        ScheduledJobId::ClosingReview => Some("장 마감 브리핑"),
        ScheduledJobId::PreUsMarketCheck => Some("미국장 전 브리핑"),
        ScheduledJobId::WeeklyReview => Some("주간 점검"),
        ScheduledJobId::CandidateDiscovery => Some("새 종목 후보"),
        ScheduledJobId::EstimateCycle => Some("전체 종목"),
        ScheduledJobId::EstimateResolution | ScheduledJobId::RuleSignalResolution => Some("한국장"),
        ScheduledJobId::UsEstimateResolution | ScheduledJobId::UsRuleSignalResolution => {
            Some("미국장")
        }
        ScheduledJobId::NewsCollection => Some("공시·뉴스 수집"),
        ScheduledJobId::IntradayWatch => Some("장중 시세 확인"),
        ScheduledJobId::SignalJudgment => Some("한국장 신호 점검"),
        ScheduledJobId::UsSignalJudgment => Some("미국장 신호 점검"),
    }
}

fn push_unique_task(tasks: &mut Vec<UiTelemetryTask>, candidate: UiTelemetryTask) {
    if !tasks.contains(&candidate) {
        tasks.push(candidate);
    }
}

const fn collector_running(collector: CollectorTelemetrySnapshot) -> bool {
    match collector.activity() {
        CollectorActivityState::Idle => false,
        CollectorActivityState::Running {
            started_at: _started_at,
        } => true,
    }
}

fn collect_active_tasks(
    inputs: &TelemetryInputs,
    collector: CollectorTelemetrySnapshot,
) -> Vec<UiTelemetryTask> {
    let mut tasks = Vec::new();
    let collector_job = collector_running(collector)
        .then_some((ScheduledJobId::NewsCollection, JobActivity::Running));
    for (id, activity) in inputs.job_activity.iter().copied().chain(collector_job) {
        if is_active_job(activity) {
            push_unique_task(
                &mut tasks,
                UiTelemetryTask {
                    kind: task_kind_for_job(id),
                    detail: task_detail_for_job(id).map(String::from),
                },
            );
        }
    }
    for work in &inputs.active_research {
        let (kind, detail) = match work {
            ActiveResearchWork::Holdings => (UiTelemetryTaskKind::Research, Some("보유 자산 평가")),
            ActiveResearchWork::Candidates => (UiTelemetryTaskKind::Research, Some("새 종목 후보")),
            ActiveResearchWork::Economy => {
                (UiTelemetryTaskKind::Research, Some("경제와 산업 동향"))
            }
            ActiveResearchWork::Backfill => (UiTelemetryTaskKind::Backfill, None),
        };
        push_unique_task(
            &mut tasks,
            UiTelemetryTask {
                kind,
                detail: detail.map(String::from),
            },
        );
    }
    for symbol in &inputs.active_estimates {
        push_unique_task(
            &mut tasks,
            UiTelemetryTask {
                kind: UiTelemetryTaskKind::Estimate,
                detail: Some(symbol.clone()),
            },
        );
    }
    tasks
}

fn channel(
    id: UiTelemetryChannelId,
    transport: UiTelemetryTransport,
    health: UiTelemetryHealth,
    last_received: Option<Timestamp>,
    next_check: Option<Timestamp>,
) -> (UiTelemetryChannel, Option<Timestamp>) {
    (
        UiTelemetryChannel {
            id,
            transport,
            health,
            last_received_at: last_received.and_then(kst_iso),
            next_check_at: next_check.and_then(kst_iso),
        },
        last_received,
    )
}

fn build_toss_quote_channel(
    inputs: &TelemetryInputs,
    market_link: UiMarketLinkState,
) -> (UiTelemetryChannel, Option<Timestamp>) {
    let transport = match market_link {
        UiMarketLinkState::StreamConnected | UiMarketLinkState::StreamReconnecting => {
            UiTelemetryTransport::Socket
        }
        UiMarketLinkState::Polling
        | UiMarketLinkState::MarketClosed
        | UiMarketLinkState::Disconnected => UiTelemetryTransport::Polling,
    };
    let health = match market_link {
        UiMarketLinkState::StreamConnected => UiTelemetryHealth::Live,
        UiMarketLinkState::StreamReconnecting | UiMarketLinkState::Polling => {
            UiTelemetryHealth::Active
        }
        UiMarketLinkState::MarketClosed => UiTelemetryHealth::Closed,
        UiMarketLinkState::Disconnected => UiTelemetryHealth::Error,
    };
    let last_received = inputs
        .portfolio
        .latest_holding_observed
        .into_iter()
        .chain(max_job_succeeded(
            &inputs.jobs,
            &[ScheduledJobId::IntradayWatch],
        ))
        .max();
    let next_check = match market_link {
        UiMarketLinkState::StreamConnected => None,
        UiMarketLinkState::StreamReconnecting
        | UiMarketLinkState::Polling
        | UiMarketLinkState::MarketClosed
        | UiMarketLinkState::Disconnected => {
            min_job_next_due(&inputs.jobs, &[ScheduledJobId::IntradayWatch])
        }
    };
    channel(
        UiTelemetryChannelId::TossQuote,
        transport,
        health,
        last_received,
        next_check,
    )
}

fn build_account_sync_channel(
    inputs: &TelemetryInputs,
    broker_health: BrokerLinkHealth,
) -> (UiTelemetryChannel, Option<Timestamp>) {
    let active = any_job_active(&inputs.job_activity, &ACCOUNT_JOBS);
    let health = match broker_health {
        BrokerLinkHealth::Disconnected => UiTelemetryHealth::Error,
        BrokerLinkHealth::Connected if active => UiTelemetryHealth::Active,
        BrokerLinkHealth::Connected if any_job_failed(&inputs.jobs, &ACCOUNT_JOBS) => {
            UiTelemetryHealth::Error
        }
        BrokerLinkHealth::Connected => UiTelemetryHealth::Idle,
    };
    let last_received = inputs
        .portfolio
        .portfolio_recorded
        .into_iter()
        .chain(max_job_succeeded(&inputs.jobs, &ACCOUNT_JOBS))
        .max();
    let next_check = min_job_next_due(&inputs.jobs, &ACCOUNT_JOBS);
    channel(
        UiTelemetryChannelId::AccountSync,
        UiTelemetryTransport::Scheduled,
        health,
        last_received,
        next_check,
    )
}

fn build_exchange_rate_channel(
    inputs: &TelemetryInputs,
) -> (UiTelemetryChannel, Option<Timestamp>) {
    let account_active = any_job_active(&inputs.job_activity, &ACCOUNT_JOBS);
    let last_received = inputs
        .portfolio
        .exchange_rate_as_of
        .into_iter()
        .chain(max_source_success(&inputs.source_statuses, is_fx_source))
        .max();
    let health = if account_active {
        UiTelemetryHealth::Active
    } else if last_received.is_none()
        && any_job_failed(&inputs.jobs, &[ScheduledJobId::PortfolioSync])
    {
        UiTelemetryHealth::Error
    } else {
        UiTelemetryHealth::Idle
    };
    let next_check = min_job_next_due(&inputs.jobs, &[ScheduledJobId::PortfolioSync]);
    channel(
        UiTelemetryChannelId::ExchangeRate,
        UiTelemetryTransport::Scheduled,
        health,
        last_received,
        next_check,
    )
}

fn build_disclosures_news_channel(
    inputs: &TelemetryInputs,
    collector: CollectorTelemetrySnapshot,
) -> (UiTelemetryChannel, Option<Timestamp>) {
    let active = collector_running(collector)
        || any_job_active(&inputs.job_activity, &[ScheduledJobId::NewsCollection]);
    let mut observed = inputs
        .source_statuses
        .iter()
        .filter(|status| {
            is_disclosure_or_news_source(status.source()) && status.last_attempt_at().is_some()
        })
        .peekable();
    let all_failed = observed.peek().is_some()
        && observed.all(|status| match status.state() {
            SourceState::Failed(_error) => true,
            SourceState::Healthy
            | SourceState::NoData
            | SourceState::NeverRun
            | SourceState::NotConfigured => false,
        });
    let health = if active {
        UiTelemetryHealth::Active
    } else if all_failed || any_job_failed(&inputs.jobs, &[ScheduledJobId::NewsCollection]) {
        UiTelemetryHealth::Error
    } else {
        UiTelemetryHealth::Idle
    };
    let last_received = max_source_success(&inputs.source_statuses, is_disclosure_or_news_source)
        .into_iter()
        .chain(max_job_succeeded(
            &inputs.jobs,
            &[ScheduledJobId::NewsCollection],
        ))
        .max();
    let next_check = min_job_next_due(&inputs.jobs, &[ScheduledJobId::NewsCollection])
        .into_iter()
        .chain(collector.next_check_at())
        .min();
    channel(
        UiTelemetryChannelId::DisclosuresNews,
        UiTelemetryTransport::Scheduled,
        health,
        last_received,
        next_check,
    )
}

fn build_fundamentals_macro_channel(
    inputs: &TelemetryInputs,
) -> (UiTelemetryChannel, Option<Timestamp>) {
    let active = !inputs.active_research.is_empty()
        || any_job_active(&inputs.job_activity, &[ScheduledJobId::CandidateDiscovery]);
    let health = if active {
        UiTelemetryHealth::Active
    } else {
        UiTelemetryHealth::Idle
    };
    let last_received =
        max_source_success(&inputs.source_statuses, is_fundamentals_or_macro_source);
    let next_check = min_job_next_due(&inputs.jobs, &[ScheduledJobId::CandidateDiscovery]);
    channel(
        UiTelemetryChannelId::FundamentalsMacro,
        UiTelemetryTransport::OnDemand,
        health,
        last_received,
        next_check,
    )
}

fn build_ai_jobs_channel(inputs: &TelemetryInputs) -> (UiTelemetryChannel, Option<Timestamp>) {
    let active =
        !inputs.active_estimates.is_empty() || any_job_active(&inputs.job_activity, &AI_JOBS);
    let health = if active {
        UiTelemetryHealth::Active
    } else if any_job_failed(&inputs.jobs, &AI_JOBS) {
        UiTelemetryHealth::Error
    } else {
        UiTelemetryHealth::Idle
    };
    let last_received = max_job_succeeded(&inputs.jobs, &AI_JOBS);
    let next_check = min_job_next_due(&inputs.jobs, &AI_JOBS);
    channel(
        UiTelemetryChannelId::AiJobs,
        UiTelemetryTransport::Scheduled,
        health,
        last_received,
        next_check,
    )
}

fn build_channels(
    inputs: &TelemetryInputs,
    collector: CollectorTelemetrySnapshot,
    market_link: UiMarketLinkState,
    broker_health: BrokerLinkHealth,
) -> (Vec<UiTelemetryChannel>, Option<Timestamp>) {
    let built = [
        build_toss_quote_channel(inputs, market_link),
        build_account_sync_channel(inputs, broker_health),
        build_exchange_rate_channel(inputs),
        build_disclosures_news_channel(inputs, collector),
        build_fundamentals_macro_channel(inputs),
        build_ai_jobs_channel(inputs),
    ];
    let latest_received = built.iter().filter_map(|(_, ts)| *ts).max();
    let channels = built.into_iter().map(|(row, _)| row).collect();
    (channels, latest_received)
}

#[must_use]
pub fn assemble_live_telemetry(inputs: &TelemetryInputs) -> Option<UiLiveTelemetry> {
    assemble_with_collector(inputs, CollectorTelemetrySnapshot::default())
}

fn assemble_with_collector(
    inputs: &TelemetryInputs,
    collector: CollectorTelemetrySnapshot,
) -> Option<UiLiveTelemetry> {
    let server_now = kst_iso(inputs.now)?;
    let kr_market = resolve_market_open(inputs.now, KnownMarket::Kr, inputs.cached_kr_open);
    let us_market = resolve_market_open(inputs.now, KnownMarket::Us, inputs.cached_us_open);
    let broker_health = broker_link_health(inputs.toss_detail, inputs.toss_keys);
    let market_link = resolve_market_link(inputs.stream, broker_health, kr_market, us_market);
    let active_tasks = collect_active_tasks(inputs, collector);
    let (channels, latest_received) = build_channels(inputs, collector, market_link, broker_health);
    let last_checked_at = latest_received
        .and_then(kst_iso)
        .or_else(|| Some(server_now.clone()));
    Some(UiLiveTelemetry {
        server_now,
        market_link,
        kr_market,
        us_market,
        last_checked_at,
        active_tasks,
        channels,
    })
}

fn stream_observation(runtime: &TossStreamRuntime) -> StreamLinkObservation {
    if runtime.is_reconnecting() {
        return StreamLinkObservation::Reconnecting;
    }
    match runtime.state() {
        StreamRuntimeState::Connected => StreamLinkObservation::Connected,
        StreamRuntimeState::FallbackRest => StreamLinkObservation::FallbackRest,
        StreamRuntimeState::Idle => StreamLinkObservation::Idle,
        StreamRuntimeState::Shutdown => StreamLinkObservation::Shutdown,
    }
}

fn extract_exchange_rate_at(valuation: &PortfolioValuation) -> Option<Timestamp> {
    let Total::Complete(total) = valuation.assets() else {
        return None;
    };
    let (_, rates, _) = total.value().clone().into_parts();
    rates
        .iter()
        .find(|rate| rate.pair() == FxPair::UsdKrw && rate.kind() == FxRateKind::Mid)
        .map(|rate| rate.as_of())
}

async fn read_portfolio_timestamps(screen: Option<&ScreenState>) -> PortfolioTimestamps {
    let Some(backend) = screen.map(ScreenState::backend) else {
        return PortfolioTimestamps::default();
    };
    let Ok(StoredView::Recorded(recorded)) = backend.load_portfolio_view().await else {
        return PortfolioTimestamps::default();
    };
    let portfolio_recorded = Some(recorded.recorded_at());
    match recorded.outcome() {
        SyncOutcome::Complete(valuation) | SyncOutcome::Partial(valuation) => {
            let latest_holding_observed = valuation
                .holdings()
                .iter()
                .map(|holding| holding.holding().observed_at())
                .max();
            let exchange_rate_as_of = extract_exchange_rate_at(valuation);
            PortfolioTimestamps {
                portfolio_recorded,
                latest_holding_observed,
                exchange_rate_as_of,
            }
        }
        SyncOutcome::Failed | SyncOutcome::AccessBlocked => PortfolioTimestamps {
            portfolio_recorded,
            latest_holding_observed: None,
            exchange_rate_as_of: None,
        },
    }
}

fn collect_active_estimates<R: Runtime>(app: &AppHandle<R>) -> Vec<String> {
    let Some(runs) = estimate_runs(app) else {
        return Vec::new();
    };
    let Some(triggers) = app
        .try_state::<Arc<JobTriggers>>()
        .map(|state| Arc::clone(state.inner()))
    else {
        return Vec::new();
    };
    let Some(directory) = app
        .try_state::<InstrumentDirectory>()
        .map(|state| state.inner().clone())
    else {
        return Vec::new();
    };
    let view = load_estimate_activity(&EstimateRunParts {
        runs: &runs,
        triggers: &triggers,
        directory: &directory,
    });
    view.instruments
        .into_iter()
        .filter(|row| match row.activity {
            UiEstimateActivity::Running | UiEstimateActivity::Queued => true,
            UiEstimateActivity::WaitingBusy
            | UiEstimateActivity::WaitingLimit
            | UiEstimateActivity::WaitingUnavailable
            | UiEstimateActivity::Updated
            | UiEstimateActivity::Skipped
            | UiEstimateActivity::Failed => false,
        })
        .map(|row| row.symbol)
        .collect()
}

async fn read_self_check_inputs<R: Runtime>(
    app: &AppHandle<R>,
) -> (Option<UiCheckDetail>, Vec<SourceStatus>) {
    let self_check = app
        .try_state::<SelfCheckIpcState>()
        .map(|state| state.inner().clone());
    let toss_detail = self_check
        .as_ref()
        .and_then(|state| state.board().last_toss_detail());
    if let Some(state) = self_check.as_ref()
        && let Ok(listed) = state.source_statuses().await
    {
        return (toss_detail, listed);
    }
    (toss_detail, Vec::new())
}

fn infer_toss_keys(
    stream: Option<StreamLinkObservation>,
    toss_link: Option<TossConnectionState>,
    account_count: usize,
    portfolio: &PortfolioTimestamps,
) -> Option<SecretPresence> {
    if let Some(cached) = toss_link {
        return Some(match cached {
            TossConnectionState::Connected => SecretPresence::Configured,
            TossConnectionState::NeedsKeys
            | TossConnectionState::IpNotAllowed
            | TossConnectionState::InvalidKey
            | TossConnectionState::Forbidden
            | TossConnectionState::AccountNotFound
            | TossConnectionState::KeyInUse => SecretPresence::NotConfigured,
        });
    }
    match stream {
        Some(StreamLinkObservation::Connected | StreamLinkObservation::Reconnecting) => {
            Some(SecretPresence::Configured)
        }
        Some(
            StreamLinkObservation::FallbackRest
            | StreamLinkObservation::Idle
            | StreamLinkObservation::Shutdown,
        )
        | None => (account_count > 0 || portfolio.portfolio_recorded.is_some())
            .then_some(SecretPresence::Configured),
    }
}

async fn read_inputs<R: Runtime>(app: &AppHandle<R>) -> Result<TelemetryInputs, IpcError> {
    let now = app
        .try_state::<LiveTelemetryClock>()
        .map(|clock| clock.now())
        .ok_or(IpcError {
            kind: IpcErrorKind::NoData,
        })?;
    let stream_runtime = app
        .try_state::<Arc<TossStreamRuntime>>()
        .map(|runtime| Arc::clone(runtime.inner()));
    let stream = stream_runtime.as_deref().map(stream_observation);
    let account_count = stream_runtime
        .as_deref()
        .map_or(0, TossStreamRuntime::account_count);
    let toss_link = app
        .try_state::<TossLinkState>()
        .and_then(|link| link.cached_state());
    let (toss_detail, source_statuses) = read_self_check_inputs(app).await;
    let screen = app.try_state::<ScreenState>();
    let portfolio = read_portfolio_timestamps(screen.as_deref()).await;
    let toss_keys = infer_toss_keys(stream, toss_link, account_count, &portfolio);
    let signals = app.try_state::<SignalsIpcState>();
    let cached_kr_open = signals
        .as_ref()
        .and_then(|state| state.cached_market_open(KnownMarket::Kr, now));
    let cached_us_open = signals
        .as_ref()
        .and_then(|state| state.cached_market_open(KnownMarket::Us, now));
    let (jobs, job_activity) = match app
        .try_state::<ScheduleIpcState>()
        .map(|state| state.inner().clone())
    {
        Some(control) => (control.0.all_jobs().await, control.0.job_activity()),
        None => (Vec::new(), Vec::new()),
    };
    let active_research = app
        .try_state::<DashboardReader>()
        .map_or_else(Vec::new, |reader| reader.active_work());
    let active_estimates = collect_active_estimates(app);
    Ok(TelemetryInputs {
        now,
        stream,
        toss_detail,
        toss_keys,
        cached_kr_open,
        cached_us_open,
        jobs,
        job_activity,
        source_statuses,
        portfolio,
        active_research,
        active_estimates,
    })
}

pub async fn load_live_telemetry<R: Runtime>(
    app: &AppHandle<R>,
) -> Result<UiLiveTelemetry, IpcError> {
    let inputs = read_inputs(app).await?;
    let collector = app
        .try_state::<CollectorTelemetryBoard>()
        .map_or_else(CollectorTelemetrySnapshot::default, |board| {
            board.snapshot()
        });
    assemble_with_collector(&inputs, collector).ok_or(IpcError {
        kind: IpcErrorKind::Bug,
    })
}
