use crate::collected_links::{CollectedLinker, LinkingTimes};
use crate::holdings_link::InstrumentDirectory;
use crate::news_tracking::{MatchName, NewsTracking, match_names, preferred_parent_links};
use crate::platform::background::{CollectorFuture, CollectorWorker};
use crate::platform::dart_usage::DartUsageMeter;
use crate::platform::feed_watch::{SharedHeadlines, WatchedFeed, record_feed};
use crate::ports::{PortTypes, Ports};
use application::{
    Clock, CollectFeed, CollectedObservation, CollectionCadence, CollectionConditions,
    CollectionDue, CollectionInputs, CollectionMinutes, CollectionPhase, CollectionPlan,
    CollectionScheduler, CollectionTarget, DartCallCount, DartDailyUsage, DartKeyState,
    DartQuotaLevel, DataAvailability, FeedCursor, FeedRound, FeedRoundOutcome, FeedSource, FomcDay,
    InformationError, NewsDataSettings, NewsDataSettingsRepository, NewsFeed, NewsMetadata,
    PlanCollectionSchedule, SourceSwitch, SystemPortError, WriteCompleted, collection_due,
};
use application::{DART_DAILY_CALL_LIMIT, fomc_day};
use application::{SecretStore, SourceState, SourceStatusRepository};
use domain::{DataSource, Nanosecond, SpanSeconds, TimeSpan, Timestamp};
use scheduler::LoopControl;
use sources::{NewsLinkHints, TrackedTargets};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{Debug, Formatter};
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use store_sqlite::SqliteRepositories;
use tauri::{AppHandle, Manager, Runtime};
use tokio::sync::{Mutex, watch};

#[cfg(test)]
mod kind_route_tests;
#[cfg(test)]
mod tests;

pub const COLLECTOR_TICK_SECONDS: u64 = 30;

pub type FeedRoundFuture<'a> =
    Pin<Box<dyn Future<Output = Result<FeedRound, SystemPortError>> + Send + 'a>>;
pub type PlanFuture<'a> = Pin<Box<dyn Future<Output = CollectionPlan> + Send + 'a>>;
pub type ReadyFuture<'a> = Pin<Box<dyn Future<Output = RunnerReadiness> + Send + 'a>>;
pub type SwitchFuture<'a> = Pin<Box<dyn Future<Output = BTreeSet<DataSource>> + Send + 'a>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunnerReadiness {
    Ready,
    Waiting,
}

pub type FeedItemsFuture<'a> = Pin<
    Box<
        dyn Future<
                Output = Result<
                    DataAvailability<(Vec<CollectedObservation>, FeedCursor)>,
                    InformationError,
                >,
            > + Send
            + 'a,
    >,
>;

pub trait ErasedNewsFeed: Send + Sync {
    fn erased_source(&self) -> FeedSource;
    fn erased_metadata(&self) -> NewsMetadata;
    fn erased_new_items(&self, since: FeedCursor) -> FeedItemsFuture<'_>;
}

impl<F: NewsFeed> ErasedNewsFeed for F {
    fn erased_source(&self) -> FeedSource {
        self.source()
    }
    fn erased_metadata(&self) -> NewsMetadata {
        self.metadata()
    }
    fn erased_new_items(&self, since: FeedCursor) -> FeedItemsFuture<'_> {
        Box::pin(self.new_items(since))
    }
}

#[derive(Clone)]
pub struct SharedFeed(Arc<dyn ErasedNewsFeed>);

impl Debug for SharedFeed {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("SharedFeed")
            .field(&self.0.erased_source())
            .finish()
    }
}

impl SharedFeed {
    #[must_use]
    pub fn new<F: NewsFeed + 'static>(feed: F) -> Self {
        Self(Arc::new(feed))
    }
}

impl NewsFeed for SharedFeed {
    fn source(&self) -> FeedSource {
        self.0.erased_source()
    }
    fn metadata(&self) -> NewsMetadata {
        self.0.erased_metadata()
    }
    fn new_items(
        &self,
        since: FeedCursor,
    ) -> impl Future<
        Output = Result<
            DataAvailability<(Vec<CollectedObservation>, FeedCursor)>,
            InformationError,
        >,
    > + Send {
        self.0.erased_new_items(since)
    }
}

#[derive(Debug, Clone)]
pub struct CollectorFeed {
    pub target: CollectionTarget,
    pub startup: Option<SharedFeed>,
    pub regular: SharedFeed,
}

#[derive(Debug, Clone, Default)]
pub struct CollectorFeeds(pub Vec<CollectorFeed>);

pub trait FeedRunner: Send + Sync {
    fn collect(&self, cursor: FeedCursor) -> FeedRoundFuture<'_>;

    fn readiness(&self) -> ReadyFuture<'_> {
        Box::pin(std::future::ready(RunnerReadiness::Ready))
    }
}

pub trait CollectionPlanner: Send + Sync {
    fn plan(&self) -> PlanFuture<'_>;

    fn disabled(&self) -> SwitchFuture<'_> {
        Box::pin(std::future::ready(BTreeSet::new()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DartReadiness {
    Ready,
    NotReady,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindRoute {
    YieldToDart,
    Collect,
}

#[must_use]
pub const fn kind_route(dart: DartReadiness, quota: DartQuotaLevel) -> KindRoute {
    match (dart, quota) {
        (DartReadiness::Ready, DartQuotaLevel::BelowHalf | DartQuotaLevel::HalfOrMore) => {
            KindRoute::YieldToDart
        }
        (DartReadiness::Ready, DartQuotaLevel::Exhausted) | (DartReadiness::NotReady, _) => {
            KindRoute::Collect
        }
    }
}

pub const PLAN_REUSE_SECONDS: i64 = 300;

pub struct ReusedPlan {
    inner: Arc<dyn CollectionPlanner>,
    clock: Arc<dyn Clock>,
    last: Mutex<Option<(Timestamp, CollectionPlan)>>,
}

impl Debug for ReusedPlan {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReusedPlan").finish_non_exhaustive()
    }
}

impl ReusedPlan {
    #[must_use]
    pub fn new(inner: Arc<dyn CollectionPlanner>, clock: Arc<dyn Clock>) -> Self {
        Self {
            inner,
            clock,
            last: Mutex::new(None),
        }
    }
}

fn reusable(at: Timestamp, now: Timestamp, plan: &CollectionPlan) -> Option<CollectionPlan> {
    let age = now
        .utc_seconds()
        .as_i64()
        .saturating_sub(*at.utc_seconds().as_i64());
    (0..PLAN_REUSE_SECONDS).contains(&age).then(|| plan.clone())
}

impl CollectionPlanner for ReusedPlan {
    fn disabled(&self) -> SwitchFuture<'_> {
        self.inner.disabled()
    }

    fn plan(&self) -> PlanFuture<'_> {
        Box::pin(async move {
            let now = self.clock.now();
            let mut last = self.last.lock().await;
            if let Some(plan) = last
                .as_ref()
                .and_then(|(at, plan)| reusable(*at, now, plan))
            {
                return plan;
            }
            let fresh = self.inner.plan().await;
            *last = Some((now, fresh.clone()));
            fresh
        })
    }
}

pub const AFTER_CLOSE_KIND_MINUTES: u16 = 10;
const KST_OFFSET_SECONDS: i64 = 9 * 3_600;
const AFTER_CLOSE_START: i64 = 15 * 3_600 + 30 * 60;
const AFTER_CLOSE_END: i64 = 19 * 3_600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterClose {
    Inside,
    Outside,
}

#[must_use]
pub fn after_close_window(now: Timestamp) -> AfterClose {
    let local = now
        .utc_seconds()
        .as_i64()
        .saturating_add(KST_OFFSET_SECONDS);
    let (Some(second_of_day), Some(day)) = (
        local.checked_rem_euclid(86_400),
        local.checked_div_euclid(86_400),
    ) else {
        return AfterClose::Outside;
    };
    let weekday = day.saturating_add(3).checked_rem_euclid(7);
    let weekday_ok = weekday.is_some_and(|value| value < 5);
    if weekday_ok && (AFTER_CLOSE_START..AFTER_CLOSE_END).contains(&second_of_day) {
        AfterClose::Inside
    } else {
        AfterClose::Outside
    }
}

#[must_use]
pub fn after_close_boost(plan: &CollectionPlan, now: Timestamp) -> CollectionPlan {
    let off_hours = plan.phase() == CollectionPhase::OffHours;
    let inside = after_close_window(now) == AfterClose::Inside;
    if let (true, true, Ok(minutes), CollectionCadence::Every(current)) = (
        off_hours,
        inside,
        CollectionMinutes::try_new(AFTER_CLOSE_KIND_MINUTES),
        plan.cadence(CollectionTarget::KindDisclosure),
    ) && current > minutes
    {
        return plan.with_cadence(
            CollectionTarget::KindDisclosure,
            CollectionCadence::Every(minutes),
        );
    }
    plan.clone()
}

#[must_use]
pub fn off_hours_plan() -> CollectionPlan {
    CollectionPlan::build(&CollectionConditions {
        phase: CollectionPhase::OffHours,
        fomc: FomcDay::Regular,
        dart_key: DartKeyState::Missing,
        dart_usage: DartDailyUsage::new(DartCallCount::new(0), DART_DAILY_CALL_LIMIT),
    })
}

#[derive(Debug, Default, Clone, Copy)]
pub struct OffHoursPlanner;

impl CollectionPlanner for OffHoursPlanner {
    fn plan(&self) -> PlanFuture<'_> {
        Box::pin(std::future::ready(off_hours_plan()))
    }
}

pub struct ScheduledFeed {
    target: CollectionTarget,
    source: Option<DataSource>,
    startup: Option<Arc<dyn FeedRunner>>,
    regular: Arc<dyn FeedRunner>,
}

impl Debug for ScheduledFeed {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScheduledFeed")
            .field("target", &self.target)
            .finish_non_exhaustive()
    }
}

impl ScheduledFeed {
    #[must_use]
    pub fn new(target: CollectionTarget, regular: Arc<dyn FeedRunner>) -> Self {
        Self {
            target,
            source: None,
            startup: None,
            regular,
        }
    }

    #[must_use]
    pub const fn with_source(mut self, source: DataSource) -> Self {
        self.source = Some(source);
        self
    }

    #[must_use]
    pub fn with_startup(mut self, startup: Arc<dyn FeedRunner>) -> Self {
        self.startup = Some(startup);
        self
    }

    fn due(
        &self,
        plan: &CollectionPlan,
        disabled: &BTreeSet<DataSource>,
        state: &FeedState,
        now: Timestamp,
    ) -> CollectionDue {
        if self.source.is_some_and(|source| disabled.contains(&source)) {
            return CollectionDue::Off;
        }
        let cadence = effective_cadence(plan.cadence(self.target), state.failures);
        collection_due(cadence, state.last_attempt, now)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FeedState {
    cursor: FeedCursor,
    last_attempt: Option<Timestamp>,
    failures: u8,
}

pub const FAILURES_BEFORE_BACKOFF: u8 = 3;
pub const BACKOFF_MINUTES: u16 = 360;

fn effective_cadence(planned: CollectionCadence, failures: u8) -> CollectionCadence {
    match (planned, failures >= FAILURES_BEFORE_BACKOFF) {
        (CollectionCadence::Every(minutes), true) => {
            match CollectionMinutes::try_new(BACKOFF_MINUTES) {
                Ok(backoff) if backoff > minutes => CollectionCadence::Every(backoff),
                Ok(_) | Err(_) => planned,
            }
        }
        (cadence, _) => cadence,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CollectorRoundReport {
    pub attempted: u32,
    pub failed: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum CollectorActivityState {
    #[default]
    Idle,
    Running {
        started_at: Timestamp,
    },
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct CollectorTelemetrySnapshot {
    activity: CollectorActivityState,
    next_check_at: Option<Timestamp>,
}

impl CollectorTelemetrySnapshot {
    pub(crate) const fn activity(self) -> CollectorActivityState {
        self.activity
    }

    pub(crate) const fn next_check_at(self) -> Option<Timestamp> {
        self.next_check_at
    }
}

#[derive(Debug, Clone, Default)]
pub struct CollectorTelemetryBoard(watch::Sender<CollectorTelemetrySnapshot>);

impl CollectorTelemetryBoard {
    pub(crate) fn snapshot(&self) -> CollectorTelemetrySnapshot {
        *self.0.borrow()
    }

    fn set_activity(&self, activity: CollectorActivityState) {
        self.0.send_modify(|snapshot| snapshot.activity = activity);
    }

    fn set_next_check(&self, next: Option<Timestamp>) {
        self.0.send_modify(|snapshot| snapshot.next_check_at = next);
    }

    fn start(&self, started_at: Timestamp) -> CollectorActivityGuard<'_> {
        self.set_activity(CollectorActivityState::Running { started_at });
        CollectorActivityGuard(self)
    }
}

struct CollectorActivityGuard<'a>(&'a CollectorTelemetryBoard);

impl Drop for CollectorActivityGuard<'_> {
    fn drop(&mut self) {
        self.0.set_activity(CollectorActivityState::Idle);
    }
}

struct CollectorInner {
    feeds: Vec<ScheduledFeed>,
    planner: Arc<dyn CollectionPlanner>,
    clock: Arc<dyn Clock>,
    tick: Duration,
    states: Mutex<Vec<FeedState>>,
}

#[derive(Clone)]
pub struct FeedCollectorWorker {
    inner: Arc<CollectorInner>,
    telemetry: Option<CollectorTelemetryBoard>,
}

impl Debug for FeedCollectorWorker {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FeedCollectorWorker")
            .field("feeds", &self.inner.feeds)
            .finish_non_exhaustive()
    }
}

impl FeedCollectorWorker {
    #[must_use]
    pub fn new(
        feeds: Vec<ScheduledFeed>,
        planner: Arc<dyn CollectionPlanner>,
        clock: Arc<dyn Clock>,
        tick: Duration,
    ) -> Self {
        let states = feeds
            .iter()
            .map(|_feed| FeedState {
                cursor: FeedCursor::Start,
                last_attempt: None,
                failures: 0,
            })
            .collect();
        Self {
            telemetry: None,
            inner: Arc::new(CollectorInner {
                feeds,
                planner,
                clock,
                tick,
                states: Mutex::new(states),
            }),
        }
    }

    #[must_use]
    pub fn with_telemetry(mut self, board: CollectorTelemetryBoard) -> Self {
        self.telemetry = Some(board);
        self
    }

    fn next_check_at(
        &self,
        plan: &CollectionPlan,
        disabled: &BTreeSet<DataSource>,
        states: &[FeedState],
    ) -> Option<Timestamp> {
        let now = self.inner.clock.now();
        let mut earliest = None;
        for (feed, state) in self.inner.feeds.iter().zip(states) {
            match feed.due(plan, disabled, state, now) {
                CollectionDue::Off => {}
                CollectionDue::At(at) => {
                    earliest = Some(earliest.map_or(at, |current: Timestamp| current.min(at)));
                }
                CollectionDue::Now => {
                    let tick = self.inner.tick;
                    let span = TimeSpan::try_new(
                        SpanSeconds::new(tick.as_secs()),
                        Nanosecond::new(tick.subsec_nanos()),
                    )
                    .ok()?;
                    return now.checked_add(span).ok();
                }
            }
        }
        earliest
    }

    pub async fn collect_due(&self) -> CollectorRoundReport {
        let plan = self.inner.planner.plan().await;
        let disabled = self.inner.planner.disabled().await;
        let mut states = self.inner.states.lock().await;
        let mut report = CollectorRoundReport::default();
        for (feed, state) in self.inner.feeds.iter().zip(states.iter_mut()) {
            let now = self.inner.clock.now();
            match feed.due(&plan, &disabled, state, now) {
                CollectionDue::Now => {}
                CollectionDue::At(_) | CollectionDue::Off => continue,
            }
            let runner = match (&feed.startup, state.last_attempt) {
                (Some(startup), None) => startup,
                (Some(_) | None, Some(_)) | (None, None) => &feed.regular,
            };
            if runner.readiness().await == RunnerReadiness::Waiting {
                continue;
            }
            report.attempted = report.attempted.saturating_add(1);
            state.last_attempt = Some(now);
            let result = {
                let _activity = self.telemetry.as_ref().map(|board| board.start(now));
                runner.collect(state.cursor.clone()).await
            };
            match result {
                Ok(round) => {
                    state.failures = match round.outcome {
                        FeedRoundOutcome::SourceFailed => state.failures.saturating_add(1),
                        FeedRoundOutcome::Collected
                        | FeedRoundOutcome::NoData
                        | FeedRoundOutcome::NotConfigured => 0,
                    };
                    state.cursor = round.cursor;
                }
                Err(_error) => {
                    state.failures = state.failures.saturating_add(1);
                    report.failed = report.failed.saturating_add(1);
                }
            }
        }
        if let Some(board) = &self.telemetry {
            let next = self.next_check_at(&plan, &disabled, &states);
            board.set_next_check(next);
        }
        report
    }
}

async fn wait_for_stop(shutdown: &mut watch::Receiver<LoopControl>) {
    while *shutdown.borrow() != LoopControl::Stop && shutdown.changed().await.is_ok() {}
}

async fn run_collector(worker: FeedCollectorWorker, mut shutdown: watch::Receiver<LoopControl>) {
    while *shutdown.borrow() != LoopControl::Stop {
        let _report = worker.collect_due().await;
        let tick = worker.inner.tick;
        if tokio::time::timeout(tick, wait_for_stop(&mut shutdown))
            .await
            .is_ok()
        {
            return;
        }
    }
}

impl CollectorWorker for FeedCollectorWorker {
    fn run(&self, shutdown: watch::Receiver<LoopControl>) -> CollectorFuture {
        Box::pin(run_collector(self.clone(), shutdown))
    }
}

pub struct AppFeedRunner<R: Runtime, P: PortTypes, F> {
    app: AppHandle<R>,
    repositories: SqliteRepositories,
    feed: F,
    headlines: SharedHeadlines,
    relinked: RelinkMemory,
    ports: PhantomData<fn() -> P>,
}

pub const RELINK_DAYS: u64 = 14;

fn application_window(now: Timestamp) -> Option<Timestamp> {
    let span = TimeSpan::try_new(
        SpanSeconds::new(RELINK_DAYS.saturating_mul(86_400)),
        Nanosecond::new(0),
    )
    .ok()?;
    now.checked_sub(span).ok()
}

#[derive(Debug, Clone, Default)]
pub struct RelinkMemory(Arc<Mutex<BTreeSet<(domain::InstrumentId, String)>>>);

impl RelinkMemory {
    pub async fn newly_tracked(&self, names: &[MatchName]) -> Vec<MatchName> {
        let mut known = self.0.lock().await;
        let fresh: Vec<MatchName> = names
            .iter()
            .filter(|name| !known.contains(&(name.instrument.clone(), name.name.clone())))
            .cloned()
            .collect();
        known.extend(
            names
                .iter()
                .map(|name| (name.instrument.clone(), name.name.clone())),
        );
        fresh
    }
}

impl<R: Runtime, P: PortTypes, F> Debug for AppFeedRunner<R, P, F> {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppFeedRunner").finish_non_exhaustive()
    }
}

struct TrackedLinkInputs {
    names: Vec<MatchName>,
    parent_links: BTreeMap<domain::InstrumentId, Vec<domain::InstrumentId>>,
}

impl<R: Runtime, P: PortTypes, F: NewsFeed> AppFeedRunner<R, P, F> {
    #[must_use]
    pub fn new(app: AppHandle<R>, repositories: SqliteRepositories, feed: F) -> Self {
        Self {
            app,
            repositories,
            feed,
            headlines: SharedHeadlines::default(),
            relinked: RelinkMemory::default(),
            ports: PhantomData,
        }
    }

    #[must_use]
    pub fn sharing(mut self, headlines: &SharedHeadlines) -> Self {
        self.headlines = headlines.clone();
        self
    }

    #[must_use]
    pub fn remembering(mut self, relinked: &RelinkMemory) -> Self {
        self.relinked = relinked.clone();
        self
    }

    async fn relink_new_names(
        &self,
        inputs: &TrackedLinkInputs,
        title_linker: Option<&dyn crate::collected_links::TitleLinker>,
        now: Timestamp,
    ) {
        let fresh = self.relinked.newly_tracked(&inputs.names).await;
        let Some(linker) = title_linker else {
            return;
        };
        if fresh.is_empty() {
            return;
        }
        let Some(since) = application_window(now) else {
            return;
        };
        let Ok(items) = crate::collected_links::relink_recent_with_parents(
            &self.repositories,
            linker,
            &fresh,
            Some(&inputs.parent_links),
            since,
        )
        .await
        else {
            return;
        };
        let instruments: BTreeSet<&domain::InstrumentId> =
            fresh.iter().map(|name| &name.instrument).collect();
        crate::diagnostics_log::record(&application::DiagnosticEvent::Relinked {
            instruments: application::CollectedCount::new(
                instruments
                    .iter()
                    .fold(0_u32, |total, _id| total.saturating_add(1)),
            ),
            items: application::CollectedCount::new(items),
        });
    }

    async fn settings(&self) -> NewsDataSettings {
        match NewsDataSettingsRepository::load(&self.repositories).await {
            Ok(Some(settings)) => settings,
            Ok(None) | Err(_) => NewsDataSettings::initial(),
        }
    }

    async fn tracked_links(&self) -> Option<TrackedLinkInputs> {
        let tracking = self.app.try_state::<NewsTracking>()?;
        let directory = self
            .app
            .try_state::<InstrumentDirectory>()
            .map_or_else(InstrumentDirectory::default, |names| names.inner().clone());
        let tracked = tracking.tracked().await;
        let settings = self.settings().await;
        Some(TrackedLinkInputs {
            names: match_names(&tracked, settings.aliases(), &directory),
            parent_links: preferred_parent_links(&tracked, &directory),
        })
    }
}

impl<R: Runtime, P: PortTypes, F: NewsFeed + 'static> FeedRunner for AppFeedRunner<R, P, F> {
    fn collect(&self, cursor: FeedCursor) -> FeedRoundFuture<'_> {
        Box::pin(async move {
            let unopened = || {
                SystemPortError::new(
                    application::SystemPort::Repository,
                    application::SystemFailure::Unavailable(application::RetryDelay::Unknown),
                )
            };
            if self.repositories.shared().read().await.is_none() {
                return Err(unopened());
            }
            let ports = self.app.try_state::<Ports<P>>().ok_or_else(unopened)?;
            let links = self.tracked_links().await;
            let hints = self.app.try_state::<NewsLinkHints>();
            let linker = self
                .app
                .try_state::<CollectedLinker>()
                .map(|state| Arc::clone(&state.0));
            if let Some(found) = links.as_ref() {
                self.relink_new_names(found, linker.as_deref(), ports.clock.now())
                    .await;
            }
            let arrivals = crate::wake_triggers::ArrivalLog::default();
            let plain =
                LinkingTimes::new(&self.repositories, linker.as_deref()).recording(&arrivals);
            let times = match links.as_ref() {
                Some(found) => plain
                    .with_names(&found.names, hints.as_ref().map(tauri::State::inner))
                    .with_parent_links(&found.parent_links),
                None => plain,
            };
            let watched =
                WatchedFeed::new(&self.feed, &self.headlines, &self.repositories).probing(&times);
            let round = CollectFeed::new(
                &self.repositories,
                &self.repositories,
                ports.clock.as_ref(),
                &ports.events,
            )
            .with_times(&times)
            .collect(&watched, cursor)
            .await;
            record_feed(
                watched
                    .diagnosis(&round, times.linked(), times.probe())
                    .await,
            );
            crate::wake_triggers::record_app_arrivals::<R, P>(
                &self.app,
                &self.repositories,
                &arrivals.arrivals(),
            )
            .await;
            round
        })
    }

    fn readiness(&self) -> ReadyFuture<'_> {
        Box::pin(async move {
            let opened = self.repositories.shared().read().await.is_some();
            match (opened, self.app.try_state::<Ports<P>>()) {
                (true, Some(_)) => RunnerReadiness::Ready,
                (true, None) | (false, _) => RunnerReadiness::Waiting,
            }
        })
    }
}

#[derive(Debug, Default, Clone, Copy)]
struct PlanOnly;

impl CollectionScheduler for PlanOnly {
    fn apply(
        &self,
        _plan: &CollectionPlan,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        std::future::ready(Ok(WriteCompleted))
    }
}

pub struct AppCollectionPlanner<R: Runtime, P: PortTypes> {
    app: AppHandle<R>,
    ports: PhantomData<fn() -> P>,
}

impl<R: Runtime, P: PortTypes> Debug for AppCollectionPlanner<R, P> {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppCollectionPlanner")
            .finish_non_exhaustive()
    }
}

impl<R: Runtime, P: PortTypes> AppCollectionPlanner<R, P> {
    #[must_use]
    pub const fn new(app: AppHandle<R>) -> Self {
        Self {
            app,
            ports: PhantomData,
        }
    }

    async fn dart_working(&self) -> bool {
        let Some(repositories) = self.app.try_state::<Arc<SqliteRepositories>>() else {
            return false;
        };
        match SourceStatusRepository::find(repositories.as_ref(), DataSource::DartDisclosureApi)
            .await
        {
            Ok(Some(status)) => match status.state() {
                SourceState::Healthy | SourceState::NoData => true,
                SourceState::NeverRun | SourceState::NotConfigured | SourceState::Failed(_) => {
                    false
                }
            },
            Ok(None) | Err(_) => false,
        }
    }

    async fn dart_key(&self) -> DartKeyState {
        let Some(ports) = self.app.try_state::<Ports<P>>() else {
            return DartKeyState::Missing;
        };
        match ports.secrets.load(application::SecretKey::DartApiKey).await {
            Ok(Some(_present)) => DartKeyState::Configured,
            Ok(None) | Err(_) => DartKeyState::Missing,
        }
    }

    fn dart_usage(&self) -> DartDailyUsage {
        self.app.try_state::<Arc<DartUsageMeter>>().map_or_else(
            || DartDailyUsage::new(DartCallCount::new(0), DART_DAILY_CALL_LIMIT),
            |meter| meter.usage(),
        )
    }

    async fn settings(&self) -> Option<NewsDataSettings> {
        let repositories = self.app.try_state::<Arc<SqliteRepositories>>()?;
        NewsDataSettingsRepository::load(repositories.as_ref())
            .await
            .ok()
            .flatten()
    }
}

impl<R: Runtime, P: PortTypes> CollectionPlanner for AppCollectionPlanner<R, P> {
    fn plan(&self) -> PlanFuture<'_> {
        Box::pin(async move {
            let Some(ports) = self.app.try_state::<Ports<P>>() else {
                return off_hours_plan();
            };
            let planned = PlanCollectionSchedule {
                market_info: ports.market_info.as_ref(),
                scheduler: &PlanOnly,
                clock: ports.clock.as_ref(),
            }
            .run(CollectionInputs {
                fomc: fomc_day(ports.clock.now()),
                dart_key: self.dart_key().await,
                dart_usage: self.dart_usage(),
            })
            .await;
            let base = match planned {
                Ok(plan) => plan,
                Err(_error) => off_hours_plan(),
            };
            let plan = after_close_boost(&base, ports.clock.now());
            match self.settings().await {
                Some(settings) => settings.adjusted_plan(&plan),
                None => plan,
            }
        })
    }

    fn disabled(&self) -> SwitchFuture<'_> {
        Box::pin(async move {
            let mut off: BTreeSet<DataSource> = match self.settings().await {
                Some(settings) => DataSource::all()
                    .into_iter()
                    .filter(|source| settings.source_switch(*source) == SourceSwitch::Off)
                    .collect(),
                None => BTreeSet::new(),
            };
            let readiness = if self.dart_key().await == DartKeyState::Configured
                && !off.contains(&DataSource::DartDisclosureApi)
                && self.dart_working().await
            {
                DartReadiness::Ready
            } else {
                DartReadiness::NotReady
            };
            match kind_route(readiness, self.dart_usage().level()) {
                KindRoute::YieldToDart => {
                    off.insert(DataSource::KindDisclosure);
                }
                KindRoute::Collect => {}
            }
            off
        })
    }
}

#[must_use]
pub fn app_collector<R: Runtime, P: PortTypes>(
    app: &AppHandle<R>,
    repositories: &SqliteRepositories,
    feeds: &CollectorFeeds,
    clock: Arc<dyn Clock>,
) -> FeedCollectorWorker {
    let headlines = SharedHeadlines::default();
    let relinked = RelinkMemory::default();
    let runner = |feed: &SharedFeed| -> Arc<dyn FeedRunner> {
        Arc::new(
            AppFeedRunner::<R, P, SharedFeed>::new(app.clone(), repositories.clone(), feed.clone())
                .sharing(&headlines)
                .remembering(&relinked),
        )
    };
    let scheduled = feeds
        .0
        .iter()
        .map(|feed| {
            let regular = ScheduledFeed::new(feed.target, runner(&feed.regular))
                .with_source(application::feed_data_source(&feed.regular.source()));
            match &feed.startup {
                Some(startup) => regular.with_startup(runner(startup)),
                None => regular,
            }
        })
        .collect();
    let worker = FeedCollectorWorker::new(
        scheduled,
        Arc::new(ReusedPlan::new(
            Arc::new(AppCollectionPlanner::<R, P>::new(app.clone())),
            Arc::clone(&clock),
        )),
        clock,
        Duration::from_secs(COLLECTOR_TICK_SECONDS),
    );
    match app.try_state::<CollectorTelemetryBoard>() {
        Some(board) => worker.with_telemetry(board.inner().clone()),
        None => worker,
    }
}
