mod evidence;
mod headlines;
mod pool;
#[cfg(test)]
mod pool_tests;
#[cfg(test)]
mod tests;

use super::fact;
use crate::{
    broker_link::BrokerMarketTools,
    holdings_link::InstrumentDirectory,
    ports::{PortTypes, Ports},
    sector_classes::SectorClasses,
};
use application::{
    BriefingSource, CandidateEvidence, CandleWindow, Clock, DashboardSubject, DiscoverCandidates,
    DiscoveryExtras, MarketToolReads, TrackedInstrument, candidate_grounds,
};
use domain::{
    DiscoveryQuota, EvidenceGrounds, EvidenceKind, InformationSource, KnownMarket, Symbol,
    Timestamp,
};
pub(in crate::ipc::dashboard_research) use pool::Route;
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
    let clock = ports.clock.as_ref();
    let store = app.try_state::<Arc<SqliteRepositories>>();
    let client = app.try_state::<Arc<sources::SourceHttpClient>>();
    let directory = app
        .try_state::<InstrumentDirectory>()
        .as_deref()
        .map_or_else(InstrumentDirectory::default, Clone::clone);
    let linker = app.try_state::<crate::collected_links::CollectedLinker>();
    let database = store.as_deref().map(Arc::as_ref);
    let records = headlines::Archive::load(database, now).await;
    let shown = crate::ipc::dashboard_research::shown_recently(database, now).await;
    let skip = pool::skipped(held, shown, &directory);
    let classes = app.try_state::<Arc<SectorClasses>>();
    let lists = pool::Lists {
        source: market.market_source(),
        sectors: classes.as_deref().map(Arc::as_ref),
    };
    let (entrants, mut failed) = drawn(&lists, &records, &directory, &skip, now).await?;
    for entrant in entrants {
        let target = &entrant.target;
        let id = directory.instrument_of(target.market, &target.symbol);
        let names =
            crate::news_tracking::match_names(std::slice::from_ref(target), &[], &directory);
        let company = headlines::Company {
            target,
            canonical: id.as_ref(),
            linker: linker.as_deref().map(|value| value.0.as_ref()),
            names: &names,
        };
        let (mut rows, bad_market) = market_evidence(market, target, clock).await;
        let (articles, bad_news) = records
            .for_candidate(&company, database, client.as_deref(), clock)
            .await;
        failed |= bad_market || bad_news;
        rows.extend(articles.into_iter().map(published));
        if let Some(evidence) = grounded(&rows) {
            return Ok(Some(Gathered {
                subject: DashboardSubject::Candidate(target.symbol.clone(), target.name.clone()),
                evidence,
                routes: entrant.routes,
            }));
        }
    }
    if failed { Err(()) } else { Ok(None) }
}

async fn drawn(
    lists: &pool::Lists<'_>,
    records: &headlines::Archive,
    directory: &InstrumentDirectory,
    skip: &BTreeSet<Symbol>,
    now: Timestamp,
) -> Result<(Vec<pool::Entrant>, bool), ()> {
    let extras = DiscoveryExtras {
        linked: pool::linked(records.items(), directory),
        cap_references: lists.cap_references().await,
    };
    let report = DiscoverCandidates {
        lists,
        quota: DiscoveryQuota::DEFAULT,
    }
    .execute_with(skip, pool::seed(now), extras)
    .await
    .map_err(|_error| ())?;
    let entrants = pool::entrants(&report.candidates, directory);
    let failed =
        !report.unavailable.is_empty() || (entrants.is_empty() && !report.candidates.is_empty());
    Ok((entrants, failed))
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
