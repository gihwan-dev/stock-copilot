use crate::holdings_link::InstrumentDirectory;
use crate::news_tracking::MatchName;
use application::{
    CollectedCount, CollectedEntry, CollectedItemReads, CollectedKind, CollectedTimes,
    InformationKey, InformationLinks, LinkProbe, NewsDataSettings, NewsDataSettingsRepository,
    PublicationTime, StockAlias, SystemPortError, WriteCompleted,
};
use domain::{InformationSource, InstrumentId, NormalizedUrl, Timestamp, UntrustedText};
use sources::NewsLinkHints;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

#[cfg(test)]
mod tests;

#[cfg(test)]
mod relink_tests;

#[cfg(test)]
mod arrival_tests;

pub trait TitleLinker: Send + Sync {
    fn instruments_in(&self, title: &UntrustedText, aliases: &[StockAlias]) -> Vec<InstrumentId>;

    fn instruments_named(&self, _title: &UntrustedText, _names: &[MatchName]) -> Vec<InstrumentId> {
        Vec::new()
    }

    fn probe_named(&self, _title: &UntrustedText, _names: &[MatchName]) -> NameProbe {
        NameProbe::Quiet
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameProbe {
    Quiet,
    NeedsContext,
    GroupOnly,
}

#[derive(Debug, Default)]
struct ProbeCounts {
    name_seen: AtomicU32,
    matched: AtomicU32,
    needs_context: AtomicU32,
    group_only: AtomicU32,
    boundary: AtomicU32,
}

fn bump(counter: &AtomicU32) {
    let _previous = counter.fetch_add(1, Ordering::Relaxed);
}

#[derive(Clone)]
pub struct CollectedLinker(pub Arc<dyn TitleLinker>);

impl fmt::Debug for CollectedLinker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CollectedLinker")
    }
}

pub struct LinkingTimes<'a, S> {
    store: &'a S,
    linker: Option<&'a dyn TitleLinker>,
    names: Option<&'a [MatchName]>,
    hints: Option<&'a NewsLinkHints>,
    parent_links: Option<&'a BTreeMap<InstrumentId, Vec<InstrumentId>>>,
    arrivals: Option<&'a crate::wake_triggers::ArrivalLog>,
    linked: AtomicU32,
    probe: ProbeCounts,
}

impl<S> fmt::Debug for LinkingTimes<'_, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LinkingTimes")
            .field("linking", &self.linker.is_some())
            .finish_non_exhaustive()
    }
}

impl<'a, S> LinkingTimes<'a, S> {
    #[must_use]
    pub const fn new(store: &'a S, linker: Option<&'a dyn TitleLinker>) -> Self {
        Self {
            store,
            linker,
            names: None,
            hints: None,
            parent_links: None,
            arrivals: None,
            linked: AtomicU32::new(0),
            probe: ProbeCounts {
                name_seen: AtomicU32::new(0),
                matched: AtomicU32::new(0),
                needs_context: AtomicU32::new(0),
                group_only: AtomicU32::new(0),
                boundary: AtomicU32::new(0),
            },
        }
    }

    #[must_use]
    pub const fn with_names(
        mut self,
        names: &'a [MatchName],
        hints: Option<&'a NewsLinkHints>,
    ) -> Self {
        self.names = Some(names);
        self.hints = hints;
        self
    }

    #[must_use]
    pub const fn with_parent_links(
        mut self,
        parent_links: &'a BTreeMap<InstrumentId, Vec<InstrumentId>>,
    ) -> Self {
        self.parent_links = Some(parent_links);
        self
    }

    #[must_use]
    pub const fn recording(mut self, arrivals: &'a crate::wake_triggers::ArrivalLog) -> Self {
        self.arrivals = Some(arrivals);
        self
    }

    #[must_use]
    pub fn linked(&self) -> u32 {
        self.linked.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn probe(&self) -> LinkProbe {
        let read = |counter: &AtomicU32| CollectedCount::new(counter.load(Ordering::Relaxed));
        LinkProbe {
            name_seen: read(&self.probe.name_seen),
            matched: read(&self.probe.matched),
            needs_context: read(&self.probe.needs_context),
            group_only: read(&self.probe.group_only),
            boundary: read(&self.probe.boundary),
        }
    }
}

pub trait TitleProbe: Send + Sync {
    fn inspect(&self, entry: &CollectedEntry);
}

impl<S: Sync> TitleProbe for LinkingTimes<'_, S> {
    fn inspect(&self, entry: &CollectedEntry) {
        let (Some(linker), Some(names)) = (self.linker, self.names) else {
            return;
        };
        let title = title_of(entry);
        let text = title.as_untrusted_str();
        if !names.iter().any(|name| text.contains(name.name.as_str())) {
            return;
        }
        bump(&self.probe.name_seen);
        if !linker.instruments_named(title, names).is_empty() {
            bump(&self.probe.matched);
            return;
        }
        match linker.probe_named(title, names) {
            NameProbe::Quiet => bump(&self.probe.boundary),
            NameProbe::NeedsContext => bump(&self.probe.needs_context),
            NameProbe::GroupOnly => bump(&self.probe.group_only),
        }
    }
}

const fn url_of(entry: &CollectedEntry) -> &NormalizedUrl {
    match entry {
        CollectedEntry::News(item) => item.collected().url(),
        CollectedEntry::Disclosure(item) => item.collected().url(),
    }
}

#[must_use]
pub fn linked_instrument_ids(
    directory: &InstrumentDirectory,
    instrument: &InstrumentId,
) -> BTreeSet<InstrumentId> {
    let mut ids = BTreeSet::new();
    let _inserted_self = ids.insert(instrument.clone());
    let own_symbol = directory
        .by_instrument(instrument)
        .map(|entry| entry.master.row().symbol.clone())
        .or_else(|| domain::Symbol::try_new(instrument.as_str()).ok());
    if let Some(symbol) = own_symbol {
        if let Ok(own_id) = InstrumentId::try_new(symbol.as_str()) {
            let _inserted_own = ids.insert(own_id);
        }
        if let Some(parent) = directory.parent_common_symbol(&symbol) {
            if let Ok(parent_id) = InstrumentId::try_new(parent.as_str()) {
                let _inserted_parent = ids.insert(parent_id);
            }
            if let Some(parent_instrument) =
                directory.instrument_of(domain::KnownMarket::Kr, &parent)
            {
                let _inserted_parent_opaque = ids.insert(parent_instrument);
            }
        }
    }
    ids
}

fn expand_preferred_parents(
    found: &mut BTreeSet<InstrumentId>,
    parent_links: Option<&BTreeMap<InstrumentId, Vec<InstrumentId>>>,
) {
    let Some(links) = parent_links else {
        return;
    };
    let extra: Vec<InstrumentId> = found
        .iter()
        .filter_map(|instrument| links.get(instrument))
        .flatten()
        .cloned()
        .collect();
    found.extend(extra);
}

pub async fn relink_recent<S: CollectedItemReads + InformationLinks>(
    store: &S,
    linker: &dyn TitleLinker,
    names: &[MatchName],
    since: Timestamp,
) -> Result<u32, SystemPortError> {
    relink_recent_with_parents(store, linker, names, None, since).await
}

pub async fn relink_recent_with_parents<S: CollectedItemReads + InformationLinks>(
    store: &S,
    linker: &dyn TitleLinker,
    names: &[MatchName],
    parent_links: Option<&BTreeMap<InstrumentId, Vec<InstrumentId>>>,
    since: Timestamp,
) -> Result<u32, SystemPortError> {
    let has_parents = parent_links.is_some_and(|links| !links.is_empty());
    if names.is_empty() && !has_parents {
        return Ok(0);
    }
    let mut changed = 0_u32;
    for kind in [CollectedKind::News, CollectedKind::Disclosure] {
        for item in store.collected_since(kind, since).await? {
            let found = linker.instruments_named(title_of(&item.entry), names);
            let mut merged: BTreeSet<InstrumentId> = item.instruments.iter().cloned().collect();
            let before = merged.len();
            merged.extend(found);
            expand_preferred_parents(&mut merged, parent_links);
            let Some(key) = key_of(&item.entry) else {
                continue;
            };
            if merged.len() == before {
                continue;
            }
            let all: Vec<InstrumentId> = merged.into_iter().collect();
            let WriteCompleted = store.set_instruments(&key, &all).await?;
            changed = changed.saturating_add(1);
        }
    }
    Ok(changed)
}

fn key_of(entry: &CollectedEntry) -> Option<InformationKey> {
    match entry {
        CollectedEntry::News(item) => match item.collected().source() {
            InformationSource::News(source) => Some(InformationKey::News(
                source.clone(),
                item.collected().url().clone(),
            )),
            InformationSource::Web | InformationSource::Disclosure(_) => None,
        },
        CollectedEntry::Disclosure(item) => Some(InformationKey::Disclosure(item.key().clone())),
    }
}

const fn title_of(entry: &CollectedEntry) -> &UntrustedText {
    match entry {
        CollectedEntry::News(item) => item.collected().title(),
        CollectedEntry::Disclosure(item) => item.collected().title(),
    }
}

fn named(
    linker: &dyn TitleLinker,
    entry: &CollectedEntry,
    names: &[MatchName],
    hints: Option<&NewsLinkHints>,
    parent_links: Option<&BTreeMap<InstrumentId, Vec<InstrumentId>>>,
) -> Vec<InstrumentId> {
    let mut found: BTreeSet<InstrumentId> = linker
        .instruments_named(title_of(entry), names)
        .into_iter()
        .collect();
    if let Some(known) = hints {
        found.extend(known.take(url_of(entry)));
    }
    expand_preferred_parents(&mut found, parent_links);
    found.into_iter().collect()
}

impl<S> LinkingTimes<'_, S>
where
    S: InformationLinks + NewsDataSettingsRepository,
{
    async fn link(
        &self,
        entry: &CollectedEntry,
        published_at: PublicationTime,
        collected_at: Timestamp,
    ) -> Result<(), SystemPortError> {
        let (Some(linker), Some(key)) = (self.linker, key_of(entry)) else {
            return Ok(());
        };
        let instruments = if let Some(names) = self.names {
            named(linker, entry, names, self.hints, self.parent_links)
        } else {
            let settings = self
                .store
                .load()
                .await?
                .unwrap_or_else(NewsDataSettings::initial);
            linker.instruments_in(title_of(entry), settings.aliases())
        };
        if instruments.is_empty() {
            return Ok(());
        }
        let WriteCompleted = self.store.set_instruments(&key, &instruments).await?;
        let _previous = self.linked.fetch_add(1, Ordering::Relaxed);
        if let Some(log) = self.arrivals {
            log.record(application::LinkedArrival {
                entry: entry.clone(),
                published_at,
                collected_at,
                instruments,
            });
        }
        Ok(())
    }
}

impl<S> CollectedTimes for LinkingTimes<'_, S>
where
    S: CollectedTimes + InformationLinks + NewsDataSettingsRepository,
{
    async fn record_times(
        &self,
        entry: &CollectedEntry,
        published_at: PublicationTime,
        collected_at: Timestamp,
    ) -> Result<WriteCompleted, SystemPortError> {
        let recorded = self
            .store
            .record_times(entry, published_at, collected_at)
            .await?;
        self.link(entry, published_at, collected_at).await?;
        Ok(recorded)
    }
}
