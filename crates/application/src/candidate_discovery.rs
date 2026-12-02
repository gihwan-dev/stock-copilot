use crate::{BriefingSource, PortError};
use domain::{
    DiscoveryCandidate, DiscoveryInput, DiscoveryQuota, DiscoverySeed, DiscoverySource,
    EvidenceGrounds, EvidenceKind, Money, SectorAmount, SectorComposition, StockRanking, Symbol,
    UntrustedText, select_discovery_candidates,
};
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;

pub trait DiscoveryLists: Send + Sync {
    fn rankings(&self) -> impl Future<Output = Result<Vec<StockRanking>, PortError>> + Send;
    fn sectors(&self) -> impl Future<Output = Result<Vec<SectorComposition>, PortError>> + Send;
    fn supply_leaders(&self) -> impl Future<Output = Result<Vec<Symbol>, PortError>> + Send;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscoveryList {
    Rankings,
    Sectors,
    Supply,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryReport {
    pub candidates: Vec<DiscoveryCandidate>,
    pub unavailable: Vec<(DiscoveryList, PortError)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoveryError {
    NoList(Vec<(DiscoveryList, PortError)>),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscoveryExtras {
    pub linked: Vec<(Symbol, DiscoverySource)>,
    pub cap_references: Vec<SectorComposition>,
    pub listed: Option<BTreeSet<Symbol>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateEvidence {
    pub kind: EvidenceKind,
    pub source: BriefingSource,
}

impl CandidateEvidence {
    #[must_use]
    pub fn labeled(&self) -> BriefingSource {
        let named = match self.kind {
            EvidenceKind::Disclosure => Some("공시"),
            EvidenceKind::Financials => Some("재무"),
            EvidenceKind::Quote => Some("시세"),
            EvidenceKind::Supply => Some("수급"),
            EvidenceKind::News => Some("기사"),
            EvidenceKind::Thesis | EvidenceKind::InvestorProfile | EvidenceKind::Web => None,
        };
        let title = named.and_then(|label| {
            UntrustedText::try_new(&format!(
                "{label} · {}",
                self.source.title.as_untrusted_str()
            ))
            .ok()
        });
        BriefingSource {
            title: title.unwrap_or_else(|| self.source.title.clone()),
            ..self.source.clone()
        }
    }
}

#[must_use]
pub fn candidate_grounds(evidence: &[CandidateEvidence]) -> EvidenceGrounds {
    let kinds = evidence.iter().map(|item| item.kind).collect::<Vec<_>>();
    EvidenceGrounds::of(&kinds)
}

#[derive(Debug)]
pub struct DiscoverCandidates<'a, Lists> {
    pub lists: &'a Lists,
    pub quota: DiscoveryQuota,
}

impl<Lists: DiscoveryLists> DiscoverCandidates<'_, Lists> {
    pub async fn execute(
        &self,
        known: &BTreeSet<Symbol>,
        seed: DiscoverySeed,
    ) -> Result<DiscoveryReport, DiscoveryError> {
        self.execute_with(known, seed, DiscoveryExtras::default())
            .await
    }

    pub async fn execute_with(
        &self,
        known: &BTreeSet<Symbol>,
        seed: DiscoverySeed,
        extras: DiscoveryExtras,
    ) -> Result<DiscoveryReport, DiscoveryError> {
        let mut unavailable = Vec::new();
        let sectors = match self.lists.sectors().await {
            Ok(value) => value,
            Err(error) => {
                unavailable.push((DiscoveryList::Sectors, error));
                Vec::new()
            }
        };
        let rankings = match self.lists.rankings().await {
            Ok(value) => value,
            Err(error) => {
                unavailable.push((DiscoveryList::Rankings, error));
                Vec::new()
            }
        };
        let supply = match self.lists.supply_leaders().await {
            Ok(value) => value,
            Err(error) => {
                unavailable.push((DiscoveryList::Supply, error));
                Vec::new()
            }
        };
        if unavailable.len() == 3 {
            return Err(DiscoveryError::NoList(unavailable));
        }
        let inputs = discovery_inputs(&rankings, &sectors, supply, extras);
        Ok(DiscoveryReport {
            candidates: select_discovery_candidates(&inputs, known, self.quota, seed),
            unavailable,
        })
    }
}

fn market_caps<'a, Sectors: Iterator<Item = &'a SectorComposition>>(
    sectors: Sectors,
) -> BTreeMap<Symbol, Money> {
    let mut caps = BTreeMap::new();
    for (symbol, money) in sectors
        .flat_map(SectorComposition::stocks)
        .filter_map(|member| match member.market_capitalization() {
            SectorAmount::Available(money) => Some((member.symbol().clone(), money)),
            SectorAmount::Unavailable => None,
        })
    {
        caps.entry(symbol).or_insert(money);
    }
    caps
}

fn discovery_inputs(
    rankings: &[StockRanking],
    sectors: &[SectorComposition],
    supply: Vec<Symbol>,
    extras: DiscoveryExtras,
) -> Vec<DiscoveryInput> {
    let caps = market_caps(sectors.iter().chain(&extras.cap_references));
    let input = |symbol: Symbol, source| {
        let market_cap = caps.get(&symbol).copied();
        DiscoveryInput {
            symbol,
            source,
            market_cap,
        }
    };
    let ranked = rankings.iter().flat_map(|ranking| {
        ranking.items().iter().map(move |item| {
            (
                item.symbol().clone(),
                DiscoverySource::Ranking(ranking.kind()),
            )
        })
    });
    let grouped = sectors.iter().flat_map(|composition| {
        composition.stocks().iter().map(move |member| {
            (
                member.symbol().clone(),
                DiscoverySource::Sector(composition.sector().clone()),
            )
        })
    });
    let flows = supply
        .into_iter()
        .map(|symbol| (symbol, DiscoverySource::Supply));
    let listed = extras.listed;
    ranked
        .chain(grouped)
        .chain(flows)
        .chain(extras.linked)
        .filter(|(symbol, _)| listed.as_ref().is_none_or(|known| known.contains(symbol)))
        .map(|(symbol, source)| input(symbol, source))
        .collect()
}
