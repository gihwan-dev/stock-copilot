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
    DashboardSubject, DiscoveryLists, MarketToolReads, TrackedInstrument, candidate_grounds,
};
use domain::{
    DiversifiedDiscoveryConfig, EvidenceGrounds, EvidenceKind, InformationSource, KnownMarket,
    ResolvedOrderInstrument, Symbol, Timestamp, select_diversified_candidates, warning_exclusion,
};
pub(in crate::ipc::dashboard_research) use pool::Route;
use sources::TargetedHeadlines;
use std::{collections::BTreeSet, sync::Arc};
use tauri::{AppHandle, Manager, Runtime};

const COMPARISON_POOL: usize = 14;

#[derive(Debug, PartialEq, Eq)]
pub(in crate::ipc::dashboard_research) struct Gathered {
    pub(in crate::ipc::dashboard_research) subject: DashboardSubject,
    pub(in crate::ipc::dashboard_research) evidence: Vec<BriefingSource>,
    pub(in crate::ipc::dashboard_research) routes: Vec<Route>,
}

#[derive(Debug, PartialEq, Eq)]
pub(in crate::ipc::dashboard_research) struct Collected {
    pub(in crate::ipc::dashboard_research) gathered: Option<Gathered>,
    pub(in crate::ipc::dashboard_research) unread: Vec<KnownMarket>,
}

impl Collected {
    pub(in crate::ipc::dashboard_research) const fn plain(gathered: Option<Gathered>) -> Self {
        Self {
            gathered,
            unread: Vec::new(),
        }
    }
}

pub(super) struct CollectContext<'a, R: Runtime, P: PortTypes, Store> {
    pub(super) app: &'a AppHandle<R>,
    pub(super) ports: &'a Ports<P>,
    pub(super) market: &'a BrokerMarketTools,
    pub(super) database: Option<&'a Store>,
}

pub(super) async fn collect<R: Runtime, P: PortTypes, Store>(
    context: &CollectContext<'_, R, P, Store>,
    held: &BTreeSet<Symbol>,
    now: Timestamp,
) -> Result<(Collected, Vec<Symbol>), super::CollectFailure>
where
    Store: application::CollectedItemReads
        + application::NewsDataSettingsRepository
        + application::DashboardCache
        + CandidateNewsRepository
        + Sync,
{
    let app = context.app;
    let ports = context.ports;
    let market = context.market;
    let database = context.database;
    let client = app.try_state::<Arc<sources::SourceHttpClient>>();
    let directory = app
        .try_state::<InstrumentDirectory>()
        .as_deref()
        .map_or_else(InstrumentDirectory::default, Clone::clone);
    let linker = app.try_state::<crate::collected_links::CollectedLinker>();
    let records = headlines::Archive::load(database, now).await;
    if records.failed {
        return Err(super::CollectFailure::StorageUnavailable);
    }
    let shown = crate::ipc::dashboard_research::shown_recently(database, now)
        .await
        .map_err(|()| super::CollectFailure::StorageUnavailable)?;
    let mut skip = pool::skipped(held, shown, &directory);
    skip.extend(pool::cautioned(records.items(), &directory));
    let classes = app.try_state::<Arc<SectorClasses>>();
    let lists = pool::Lists {
        source: market.market_source(),
        sectors: classes.as_deref().map(Arc::as_ref),
    };
    let entrants = ranked(&lists, &records, &directory, &skip, now)
        .await
        .map_err(|()| super::CollectFailure::MarketDataUnavailable)?;
    let pool_symbols: Vec<Symbol> = entrants
        .iter()
        .take(COMPARISON_POOL)
        .map(|entrant| entrant.target.symbol.clone())
        .collect();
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
    let collected = first_grounded(entrants, &desk, &naming).await;
    note_unread(&collected.unread);
    Ok((collected, pool_symbols))
}

fn note_unread(unread: &[KnownMarket]) {
    if unread.is_empty() {
        return;
    }
    let summary = unread
        .iter()
        .map(|listing| match listing {
            KnownMarket::Kr => "stock warnings unread for every KR candidate",
            KnownMarket::Us => "stock warnings unread for every US candidate",
        })
        .collect::<Vec<_>>()
        .join("; ");
    crate::diagnostics_log::record(&application::DiagnosticEvent::Job(
        application::JobDiagnosis {
            job: application::DiagnosticText::new("candidate_pool"),
            note: application::JobRunNote::Failed(application::DiagnosticText::new(&summary)),
        },
    ));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Standing {
    Clear,
    Flagged,
    Unread,
}

const fn both_markets() -> [KnownMarket; 2] {
    pool::MARKETS
}

fn unread_markets(checks: &[(KnownMarket, Standing)]) -> Vec<KnownMarket> {
    both_markets()
        .into_iter()
        .filter(|market| {
            let mut seen = checks
                .iter()
                .filter(|(checked, _)| checked == market)
                .map(|(_, standing)| *standing)
                .peekable();
            seen.peek().is_some() && seen.all(|standing| standing == Standing::Unread)
        })
        .collect()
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
        match self.0.candidate_stock_warnings(&instrument).await {
            Ok(warnings) if warning_exclusion(&warnings).is_none() => Standing::Clear,
            Ok(_) => Standing::Flagged,
            Err(_) => Standing::Unread,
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
) -> Collected
where
    Watch: Cautions,
    Market: MarketToolReads,
    Store: CandidateNewsRepository,
    Reader: TargetedHeadlines,
    Time: Clock,
{
    let mut checks = Vec::new();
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
        {
            continue;
        }
        let standing = desk.cautions.standing(target).await;
        checks.push((target.market, standing));
        if standing != Standing::Clear {
            continue;
        }
        let (mut rows, _unread) = readings(desk.market, target, desk.clock).await;
        rows.extend(reported);
        if let Some(evidence) = choice(&rows) {
            return Collected {
                gathered: Some(Gathered {
                    subject: DashboardSubject::Candidate(
                        target.symbol.clone(),
                        target.name.clone(),
                    ),
                    evidence,
                    routes: entrant.routes,
                }),
                unread: unread_markets(&checks),
            };
        }
    }
    Collected {
        gathered: None,
        unread: unread_markets(&checks),
    }
}

fn filed(row: &CandidateEvidence) -> Standing {
    match (row.kind, pool::alarming(&row.source.title)) {
        (EvidenceKind::Disclosure, Some(_)) => Standing::Flagged,
        (_, _) => Standing::Clear,
    }
}

async fn ranked(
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
    let mut unavailable = 0_u8;
    let sectors = if let Ok(value) = lists.sectors().await {
        value
    } else {
        unavailable = unavailable.saturating_add(1);
        Vec::new()
    };
    let mut rankings = if let Ok(value) = lists.rankings().await {
        value
    } else {
        unavailable = unavailable.saturating_add(1);
        Vec::new()
    };
    let supply = if let Ok(value) = lists.supply_leaders().await {
        value
    } else {
        unavailable = unavailable.saturating_add(1);
        Vec::new()
    };
    let cap_references = lists.cap_references().await;
    if unavailable == 3_u8 && cap_references.is_empty() {
        return Err(());
    }
    rankings.extend(lists.medium_term_rankings().await);
    let linked = pool::linked(records.items(), directory);
    let inputs = pool::build_diversified_inputs(&pool::DiversifiedPoolInputs {
        rankings: &rankings,
        sectors: &sectors,
        supply: &supply,
        linked: &linked,
        cap_references: &cap_references,
        directory,
    });
    let chosen = select_diversified_candidates(
        &inputs,
        skip,
        DiversifiedDiscoveryConfig::DEFAULT,
        pool::seed(now),
    );
    Ok(pool::entrants(&chosen, directory))
}

fn choice(rows: &[CandidateEvidence]) -> Option<Vec<BriefingSource>> {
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

async fn readings(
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
