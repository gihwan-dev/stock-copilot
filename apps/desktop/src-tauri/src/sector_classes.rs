use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};
use tokio::sync::watch;

use application::{BatchFlow, Clock, MarketInfo, OutageStreak, PortError, PortErrorKind};
use domain::{
    DisplayInstrumentName, InstrumentClassification, KnownMarket, MasterInstrument,
    SectorAssignment, SectorAssignmentReason, SectorAssignments, SectorCatalog, SectorComposition,
    SectorDepth, SectorId, Timestamp, sector_assignment_from_compositions,
    sector_assignment_reason,
};

use crate::ipc::state::BoxFuture;

const REFRESH_SECONDS: i64 = 86_400;
const RETRY_DELAY: std::time::Duration = std::time::Duration::from_secs(60);
const PARTIAL_REFRESH_SECONDS: i64 = 900;

pub trait SectorFeed: Send + Sync {
    fn catalog(&self) -> BoxFuture<'_, Result<SectorCatalog, PortError>>;
    fn composition<'a>(
        &'a self,
        sector: &'a SectorId,
        market: KnownMarket,
    ) -> BoxFuture<'a, Result<SectorComposition, PortError>>;
}

pub struct MarketSectorFeed<M>(pub Arc<M>);

impl<M> std::fmt::Debug for MarketSectorFeed<M> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MarketSectorFeed")
    }
}

impl<M: MarketInfo + 'static> SectorFeed for MarketSectorFeed<M> {
    fn catalog(&self) -> BoxFuture<'_, Result<SectorCatalog, PortError>> {
        Box::pin(self.0.sectors())
    }

    fn composition<'a>(
        &'a self,
        sector: &'a SectorId,
        market: KnownMarket,
    ) -> BoxFuture<'a, Result<SectorComposition, PortError>> {
        Box::pin(self.0.sector_composition(sector, market))
    }
}

pub(crate) struct Snapshot {
    coverage: CatalogCoverage,
    catalog: SectorCatalog,
    compositions: Vec<SectorComposition>,
    unread: Vec<SectorId>,
    origin: Timestamp,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Refresh {
    Missing,
    Full,
}

enum Reuse {
    Keep,
    Fresh,
    Refetch(Arc<Snapshot>, Refresh),
}

fn since(earlier: Timestamp, now: Timestamp) -> i64 {
    now.utc_seconds()
        .as_i64()
        .saturating_sub(*earlier.utc_seconds().as_i64())
}

impl Snapshot {
    pub(crate) const fn catalog(&self) -> &SectorCatalog {
        &self.catalog
    }

    pub(crate) fn compositions(&self) -> &[SectorComposition] {
        &self.compositions
    }

    fn reuse(self: &Arc<Self>, started: Timestamp, now: Timestamp) -> Reuse {
        if since(self.origin, now) >= REFRESH_SECONDS {
            return Reuse::Refetch(Arc::clone(self), Refresh::Full);
        }
        match self.coverage {
            CatalogCoverage::Complete => Reuse::Keep,
            CatalogCoverage::Partial if since(started, now) < PARTIAL_REFRESH_SECONDS => {
                Reuse::Keep
            }
            CatalogCoverage::Partial => Reuse::Refetch(Arc::clone(self), Refresh::Missing),
        }
    }

    fn after_failure(self: &Arc<Self>, now: Timestamp) -> Reuse {
        if since(self.origin, now) >= REFRESH_SECONDS {
            return Reuse::Refetch(Arc::clone(self), Refresh::Full);
        }
        Reuse::Refetch(Arc::clone(self), Refresh::Missing)
    }

    fn held(&self, sector: &SectorId) -> Option<&SectorComposition> {
        self.compositions
            .iter()
            .find(|kept| kept.sector() == sector)
    }

    fn settled(&self, sector: &SectorId) -> Option<&SectorComposition> {
        if self.unread.contains(sector) {
            return None;
        }
        self.held(sector)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CatalogCoverage {
    Complete,
    Partial,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FailureWait {
    NextRead,
    Outage,
}

impl FailureWait {
    const fn of(error: &PortError) -> Self {
        match error.kind() {
            PortErrorKind::Unavailable { .. } => Self::Outage,
            PortErrorKind::MasterNotReady(_)
            | PortErrorKind::AccessDenied(_)
            | PortErrorKind::NotFound(_)
            | PortErrorKind::InvalidResponse(_)
            | PortErrorKind::Unsupported(_)
            | PortErrorKind::InvalidRequest(_) => Self::NextRead,
        }
    }

    fn at_least(self, requested: std::time::Duration) -> std::time::Duration {
        match self {
            Self::NextRead => requested,
            Self::Outage => requested.max(RETRY_DELAY),
        }
    }
}

#[derive(Clone)]
enum Lookup {
    Pending,
    Ready(Arc<Snapshot>),
    Stale(Arc<Snapshot>, Timestamp, FailureWait),
    Failed(Timestamp, FailureWait),
}

impl Lookup {
    fn failed(previous: Option<Arc<Snapshot>>, at: Timestamp, wait: FailureWait) -> Self {
        match previous {
            Some(snapshot) => Self::Stale(snapshot, at, wait),
            None => Self::Failed(at, wait),
        }
    }

    fn served(&self) -> Option<Arc<Snapshot>> {
        match self {
            Self::Ready(snapshot) | Self::Stale(snapshot, ..) => Some(Arc::clone(snapshot)),
            Self::Pending | Self::Failed(..) => None,
        }
    }
}

struct CachedLookup {
    started: Timestamp,
    result: watch::Receiver<Lookup>,
}

#[derive(Debug, Clone, Copy, Default, Eq, PartialEq, serde::Serialize, specta::Type)]
pub enum SectorRefresh {
    #[serde(rename = "pending")]
    Pending,
    #[default]
    #[serde(rename = "settled")]
    Settled,
}

#[derive(Default)]
pub(crate) struct HoldingSectors {
    pub(crate) assignments: SectorAssignments,
    pub(crate) names: BTreeMap<SectorId, DisplayInstrumentName>,
    pub(crate) refresh: SectorRefresh,
}

pub struct SectorClasses {
    feed: Arc<dyn SectorFeed>,
    clock: Arc<dyn Clock>,
    cache: RwLock<BTreeMap<KnownMarket, CachedLookup>>,
}

impl std::fmt::Debug for SectorClasses {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SectorClasses")
    }
}

async fn read_member(
    feed: &dyn SectorFeed,
    sector: &SectorId,
    market: KnownMarket,
    streak: &mut OutageStreak,
) -> Option<SectorComposition> {
    if streak.flow() == BatchFlow::Halt {
        return None;
    }
    match feed.composition(sector, market).await {
        Ok(composition) => {
            streak.after_success();
            Some(composition)
        }
        Err(error) => {
            let _flow = streak.after_read(&error);
            None
        }
    }
}

async fn fetch(
    feed: &dyn SectorFeed,
    market: KnownMarket,
    now: Timestamp,
    carry: Option<(Arc<Snapshot>, Refresh)>,
) -> Result<Snapshot, FailureWait> {
    let catalog = feed
        .catalog()
        .await
        .map_err(|error| FailureWait::of(&error))?;
    let previous = carry.as_ref().map(|(kept, _refresh)| kept.as_ref());
    let refresh = carry
        .as_ref()
        .map_or(Refresh::Full, |(_kept, refresh)| *refresh);
    let mut compositions = Vec::new();
    let mut unread = Vec::new();
    let mut streak = OutageStreak::new();
    for sector in catalog
        .sectors()
        .iter()
        .filter(|row| row.depth() == SectorDepth::Major)
    {
        let settled = previous.and_then(|kept| kept.settled(sector.id()));
        if refresh == Refresh::Missing
            && let Some(kept) = settled
        {
            compositions.push(kept.clone());
            continue;
        }
        if let Some(composition) = read_member(feed, sector.id(), market, &mut streak).await {
            compositions.push(composition);
            continue;
        }
        unread.push(sector.id().clone());
        if let Some(kept) = previous.and_then(|kept| kept.held(sector.id())) {
            compositions.push(kept.clone());
        }
    }
    Ok(Snapshot {
        coverage: if unread.is_empty() {
            CatalogCoverage::Complete
        } else {
            CatalogCoverage::Partial
        },
        origin: match (previous, refresh) {
            (Some(kept), Refresh::Missing) => kept.origin,
            (None, _) | (_, Refresh::Full) => now,
        },
        catalog,
        compositions,
        unread,
    })
}

fn reuse(
    state: &Lookup,
    started: Timestamp,
    now: Timestamp,
    retry_after_failure: std::time::Duration,
) -> Reuse {
    match state {
        Lookup::Pending => Reuse::Keep,
        Lookup::Ready(snapshot) => snapshot.reuse(started, now),
        Lookup::Stale(_, at, wait) | Lookup::Failed(at, wait)
            if since(*at, now) < wait.at_least(retry_after_failure).as_secs().cast_signed() =>
        {
            Reuse::Keep
        }
        Lookup::Stale(snapshot, ..) => snapshot.after_failure(now),
        Lookup::Failed(..) => Reuse::Fresh,
    }
}

impl SectorClasses {
    #[must_use]
    pub fn new(feed: Arc<dyn SectorFeed>, clock: Arc<dyn Clock>) -> Self {
        Self {
            feed,
            clock,
            cache: RwLock::new(BTreeMap::new()),
        }
    }

    fn lookup(
        &self,
        market: KnownMarket,
        now: Timestamp,
        retry_after_failure: std::time::Duration,
    ) -> watch::Receiver<Lookup> {
        let mut cache = match self.cache.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let carry = match cache.get(&market) {
            Some(cached) => {
                let state = cached.result.borrow().clone();
                match reuse(&state, cached.started, now, retry_after_failure) {
                    Reuse::Keep => return cached.result.clone(),
                    Reuse::Fresh => None,
                    Reuse::Refetch(kept, refresh) => Some((kept, refresh)),
                }
            }
            None => None,
        };
        let previous = carry.as_ref().map(|(kept, _refresh)| Arc::clone(kept));
        let (sender, result) = watch::channel(Lookup::Pending);
        let feed = Arc::clone(&self.feed);
        let clock = Arc::clone(&self.clock);
        tauri::async_runtime::spawn(async move {
            let response = fetch(feed.as_ref(), market, now, carry).await.map_or_else(
                |wait| Lookup::failed(previous, clock.now(), wait),
                |value| Lookup::Ready(Arc::new(value)),
            );
            sender.send_replace(response);
        });
        let _previous = cache.insert(
            market,
            CachedLookup {
                started: now,
                result: result.clone(),
            },
        );
        result
    }

    fn current(&self, market: KnownMarket) -> Lookup {
        self.lookup(market, self.clock.now(), RETRY_DELAY)
            .borrow()
            .clone()
    }

    pub(crate) async fn snapshot(
        &self,
        market: KnownMarket,
        now: Timestamp,
    ) -> Option<Arc<Snapshot>> {
        let mut response = self.lookup(market, now, std::time::Duration::ZERO);
        response
            .wait_for(|current| match current {
                Lookup::Pending => false,
                Lookup::Ready(_) | Lookup::Stale(..) | Lookup::Failed(..) => true,
            })
            .await
            .ok()
            .and_then(|state| state.served())
    }

    pub(crate) async fn compositions(&self, market: KnownMarket) -> Option<Vec<SectorComposition>> {
        self.snapshot(market, self.clock.now())
            .await
            .map(|snapshot| snapshot.compositions.clone())
    }

    pub async fn sector_names(&self) -> BTreeMap<SectorId, DisplayInstrumentName> {
        let now = self.clock.now();
        let mut names = BTreeMap::new();
        for market in [KnownMarket::Kr, KnownMarket::Us] {
            let Some(snapshot) = self.snapshot(market, now).await else {
                continue;
            };
            for row in snapshot.catalog.sectors() {
                let _prev = names
                    .entry(row.id().clone())
                    .or_insert_with(|| row.name().clone());
            }
        }
        names
    }

    pub async fn assignments(&self, masters: &[MasterInstrument]) -> Option<SectorAssignments> {
        let now = self.clock.now();
        let mut found: Vec<SectorAssignment> = Vec::new();
        for master in masters {
            let Ok(quote) = master.quote_instrument() else {
                continue;
            };
            let assignment = match self.snapshot(*quote.market(), now).await {
                Some(snapshot) => sector_assignment_from_compositions(
                    master,
                    &snapshot.catalog,
                    &snapshot.compositions,
                ),
                None => SectorCatalog::from_response(Vec::new(), now).map_or_else(
                    |_error| Err(domain::SectorSelectionError::InvalidCatalog),
                    |empty| sector_assignment_from_compositions(master, &empty, &[]),
                ),
            };
            if let Ok(value) = assignment
                && !found
                    .iter()
                    .any(|known| known.instrument() == value.instrument())
            {
                found.push(value);
            }
        }
        SectorAssignments::try_new(found).ok()
    }
}

impl HoldingSectors {
    fn select(
        &mut self,
        master: &MasterInstrument,
        state: &Lookup,
        fallback: SectorAssignment,
    ) -> SectorAssignment {
        let snapshot = match state {
            Lookup::Failed(..) => return fallback,
            Lookup::Pending => {
                self.refresh = SectorRefresh::Pending;
                return fallback;
            }
            Lookup::Ready(snapshot) | Lookup::Stale(snapshot, ..) => snapshot,
        };
        let Ok(classified) =
            sector_assignment_from_compositions(master, &snapshot.catalog, &snapshot.compositions)
        else {
            return fallback;
        };
        if let InstrumentClassification::Sector(id) = classified.classification()
            && let Some(row) = snapshot.catalog.sectors().iter().find(|row| row.id() == id)
        {
            self.names.insert(id.clone(), row.name().clone());
        }
        classified
    }

    pub(crate) fn read(
        masters: &[MasterInstrument],
        source: Option<&SectorClasses>,
        now: Timestamp,
    ) -> Option<Self> {
        let mut result = Self::default();
        let empty = SectorCatalog::from_response(Vec::new(), now).ok()?;
        let mut assignments = Vec::new();
        let mut lookups = BTreeMap::new();
        for master in masters {
            let Ok(fallback) = sector_assignment_from_compositions(master, &empty, &[]) else {
                continue;
            };
            let value = if sector_assignment_reason(&fallback)
                == Some(SectorAssignmentReason::NoMajorMembership)
                && let Some(service) = source
                && let Ok(quote) = master.quote_instrument()
            {
                let market = *quote.market();
                let state = lookups
                    .entry(market)
                    .or_insert_with(|| service.current(market));
                result.select(master, state, fallback)
            } else {
                fallback
            };
            assignments.push(value);
        }
        result.assignments = SectorAssignments::try_new(assignments).ok()?;
        Some(result)
    }
}

#[cfg(test)]
mod tests;
