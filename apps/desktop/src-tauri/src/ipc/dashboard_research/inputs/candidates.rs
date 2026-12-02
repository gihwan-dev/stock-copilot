mod evidence;
mod headlines;
#[cfg(test)]
mod pass_tests;
mod pool;
#[cfg(test)]
mod pool_tests;
#[cfg(test)]
mod tests;

use super::fact;
use crate::collected_links::TitleLinker;
use crate::{
    broker_link::BrokerMarketTools,
    holdings_link::InstrumentDirectory,
    ports::{PortTypes, Ports},
    sector_classes::SectorClasses,
};
use application::{
    BriefingSource, BrokerRead, CandidateEvidence, CandidateNewsRepository, CandleWindow, Clock,
    DashboardSubject, DiscoverCandidates, DiscoveryExtras, MarketToolReads, TrackedInstrument,
    candidate_grounds,
};
use domain::{
    DiscoveryQuota, EvidenceGrounds, EvidenceKind, InformationSource, KnownMarket,
    ResolvedOrderInstrument, Symbol, Timestamp, warning_exclusion,
};
pub(in crate::ipc::dashboard_research) use pool::Route;
use sources::TargetedHeadlines;
use std::{collections::BTreeSet, sync::Arc};
use store_sqlite::SqliteRepositories;
use tauri::{AppHandle, Manager, Runtime};

#[derive(Debug, PartialEq, Eq)]
pub(in crate::ipc::dashboard_research) struct Gathered {
    pub(in crate::ipc::dashboard_research) subject: DashboardSubject,
    pub(in crate::ipc::dashboard_research) evidence: Vec<BriefingSource>,
    pub(in crate::ipc::dashboard_research) routes: Vec<Route>,
}

pub(super) async fn collect<R: Runtime, P: PortTypes>(
    app: &AppHandle<R>,
    ports: &Ports<P>,
    market: &BrokerMarketTools,
    held: &BTreeSet<Symbol>,
    now: Timestamp,
) -> Result<Option<Gathered>, ()> {
    let store = app.try_state::<Arc<SqliteRepositories>>();
    let client = app.try_state::<Arc<sources::SourceHttpClient>>();
    let directory = app
        .try_state::<InstrumentDirectory>()
        .as_deref()
        .map_or_else(InstrumentDirectory::default, Clone::clone);
    let linker = app.try_state::<crate::collected_links::CollectedLinker>();
    let database = store.as_deref().map(Arc::as_ref);
    let records = headlines::Archive::load(database, now).await;
    if records.failed {
        return Err(());
    }
    let shown = crate::ipc::dashboard_research::shown_recently(database, now).await?;
    let mut skip = pool::skipped(held, shown, &directory);
    skip.extend(pool::cautioned(records.items(), &directory));
    let classes = app.try_state::<Arc<SectorClasses>>();
    let lists = pool::Lists {
        source: market.market_source(),
        sectors: classes.as_deref().map(Arc::as_ref),
    };
    let entrants = drawn(&lists, &records, &directory, &skip, now).await?;
    let cautions = BrokerCautions(ports.broker_read.as_ref());
    let desk = Desk {
        market,
        cautions: &cautions,
        records: &records,
        database,
        reader: client.as_deref(),
        clock: ports.clock.as_ref(),
    };
    let naming = Naming {
        directory: &directory,
        linker: linker.as_deref().map(|value| value.0.as_ref()),
    };
    Ok(first_grounded(entrants, &desk, &naming).await)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Standing {
    Clear,
    Flagged,
}

trait Cautions: Sync {
    fn standing(&self, target: &TrackedInstrument) -> impl Future<Output = Standing> + Send;
}

struct BrokerCautions<'a, Broker>(&'a Broker);

impl<Broker: BrokerRead> Cautions for BrokerCautions<'_, Broker> {
    async fn standing(&self, target: &TrackedInstrument) -> Standing {
        let Ok(instrument) =
            ResolvedOrderInstrument::reported_by_broker(target.symbol.clone(), target.market)
        else {
            return Standing::Flagged;
        };
        match self.0.stock_warnings(&instrument).await {
            Ok(warnings) if warning_exclusion(&warnings).is_none() => Standing::Clear,
            Ok(_) | Err(_) => Standing::Flagged,
        }
    }
}

struct Desk<'a, Market, Store, Reader, Time, Watch> {
    market: &'a Market,
    cautions: &'a Watch,
    records: &'a headlines::Archive,
    database: Option<&'a Store>,
    reader: Option<&'a Reader>,
    clock: &'a Time,
}

struct Naming<'a> {
    directory: &'a InstrumentDirectory,
    linker: Option<&'a dyn TitleLinker>,
}

async fn first_grounded<Market, Store, Reader, Time, Watch>(
    entrants: Vec<pool::Entrant>,
    desk: &Desk<'_, Market, Store, Reader, Time, Watch>,
    naming: &Naming<'_>,
) -> Option<Gathered>
where
    Watch: Cautions,
    Market: MarketToolReads,
    Store: CandidateNewsRepository,
    Reader: TargetedHeadlines,
    Time: Clock,
{
    for entrant in entrants {
        let target = &entrant.target;
        let id = naming
            .directory
            .instrument_of(target.market, &target.symbol);
        let names =
            crate::news_tracking::match_names(std::slice::from_ref(target), &[], naming.directory);
        let company = headlines::Company {
            target,
            canonical: id.as_ref(),
            linker: naming.linker,
            names: &names,
        };
        let (articles, _incomplete) = desk
            .records
            .for_candidate(&company, desk.database, desk.reader, desk.clock)
            .await;
        let reported = articles.into_iter().map(published).collect::<Vec<_>>();
        if candidate_grounds(&reported) != EvidenceGrounds::Substantive
            || reported.iter().any(|row| filed(row) == Standing::Flagged)
            || desk.cautions.standing(target).await == Standing::Flagged
        {
            continue;
        }
        let (mut rows, _unread) = market_evidence(desk.market, target, desk.clock).await;
        rows.extend(reported);
        if let Some(evidence) = grounded(&rows) {
            return Some(Gathered {
                subject: DashboardSubject::Candidate(target.symbol.clone(), target.name.clone()),
                evidence,
                routes: entrant.routes,
            });
        }
    }
    None
}

fn filed(row: &CandidateEvidence) -> Standing {
    match (row.kind, pool::alarming(&row.source.title)) {
        (EvidenceKind::Disclosure, Some(_)) => Standing::Flagged,
        (_, _) => Standing::Clear,
    }
}

async fn drawn(
    lists: &pool::Lists<'_>,
    records: &headlines::Archive,
    directory: &InstrumentDirectory,
    skip: &BTreeSet<Symbol>,
    now: Timestamp,
) -> Result<Vec<pool::Entrant>, ()> {
    let listed = pool::listed(directory);
    if listed.is_empty() {
        return Err(());
    }
    let extras = DiscoveryExtras {
        linked: pool::linked(records.items(), directory),
        cap_references: lists.cap_references().await,
        listed: Some(listed),
    };
    let report = DiscoverCandidates {
        lists,
        quota: DiscoveryQuota::DEFAULT,
    }
    .execute_with(skip, pool::seed(now), extras)
    .await
    .map_err(|_error| ())?;
    Ok(pool::entrants(&report.candidates, directory))
}

fn grounded(rows: &[CandidateEvidence]) -> Option<Vec<BriefingSource>> {
    match candidate_grounds(rows) {
        EvidenceGrounds::Substantive => Some(rows.iter().map(CandidateEvidence::labeled).collect()),
        EvidenceGrounds::MarketOnly | EvidenceGrounds::Absent => None,
    }
}

fn published(source: BriefingSource) -> CandidateEvidence {
    let kind = match &source.origin {
        InformationSource::Disclosure(_) => EvidenceKind::Disclosure,
        InformationSource::News(_) => EvidenceKind::News,
        InformationSource::Web => EvidenceKind::Web,
    };
    CandidateEvidence { kind, source }
}

async fn market_evidence(
    market: &impl MarketToolReads,
    target: &TrackedInstrument,
    clock: &impl Clock,
) -> (Vec<CandidateEvidence>, bool) {
    let Ok(window) = CandleWindow::try_new(5) else {
        return (Vec::new(), true);
    };
    let bars = market
        .priced_candles(&target.symbol, target.market, window)
        .await;
    let flow = if target.market == KnownMarket::Kr {
        market.investor_flow(&target.symbol, target.market).await
    } else {
        Ok(None)
    };
    let failed = bars.is_err() || flow.is_err();
    let now = clock.now();
    let evidence_rows = [
        bars.ok()
            .flatten()
            .and_then(|view| evidence::candles(&view, target, now))
            .map(|source| CandidateEvidence {
                kind: EvidenceKind::Quote,
                source,
            }),
        flow.ok()
            .flatten()
            .and_then(|view| evidence::flows(&view, target, now))
            .map(|source| CandidateEvidence {
                kind: EvidenceKind::Supply,
                source,
            }),
    ]
    .into_iter()
    .flatten()
    .collect();
    (evidence_rows, failed)
}
