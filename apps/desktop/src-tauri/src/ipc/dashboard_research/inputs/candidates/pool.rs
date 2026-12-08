use crate::{
    holdings_link::InstrumentDirectory, mcp_market::ToolMarketSource, sector_classes::SectorClasses,
};
use application::{
    CollectedEntry, DiscoveryLists, HttpStatus, ObservedCollectedItem, PortError, PortErrorKind,
    RankingQuery, ReadEndpoint, RetryDelay, SectorRankingQuery, TrackedInstrument,
    UnavailableCause,
};
use domain::{
    DisclosureGrade, DisclosureRevision, DiscoveryCandidate, DiscoverySeed, DiscoverySource,
    DiversifiedDiscoveryInput, InstrumentId, KnownMarket, Money, RankingCautionFilter,
    RankingDuration, RankingKind, RankingLimit, SectorAmount, SectorComposition, SectorId,
    StockRanking, Symbol, Timestamp, UntrustedText, discovery_exclusion, grade_disclosure,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

const LIST_DEPTH: usize = 30;
const LEADING_SECTORS: usize = 3;
const SECTOR_REPRESENTATIVES: usize = 3;
const DAY_SECONDS: i64 = 86_400;
pub(super) const MARKETS: [KnownMarket; 2] = [KnownMarket::Kr, KnownMarket::Us];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) enum Route {
    #[serde(rename = "tradingAmount")]
    TradingAmount,
    #[serde(rename = "gainers")]
    Gainers,
    #[serde(rename = "supply")]
    Supply,
    #[serde(rename = "sector")]
    Sector,
    #[serde(rename = "disclosure")]
    Disclosure,
    #[serde(rename = "news")]
    News,
}

impl Route {
    const fn of(source: &DiscoverySource) -> Option<Self> {
        match source {
            DiscoverySource::Ranking(RankingKind::MarketTradingAmount) => Some(Self::TradingAmount),
            DiscoverySource::Ranking(RankingKind::TopGainers) => Some(Self::Gainers),
            DiscoverySource::Ranking(
                RankingKind::MarketTradingVolume
                | RankingKind::TossTradingAmount
                | RankingKind::TossTradingVolume
                | RankingKind::TopLosers
                | RankingKind::Unknown,
            ) => None,
            DiscoverySource::Sector(_) => Some(Self::Sector),
            DiscoverySource::Supply => Some(Self::Supply),
            DiscoverySource::Disclosure => Some(Self::Disclosure),
            DiscoverySource::News => Some(Self::News),
        }
    }
}

pub(super) struct Lists<'a> {
    pub(super) source: Option<Arc<dyn ToolMarketSource>>,
    pub(super) sectors: Option<&'a SectorClasses>,
}

const fn offline(endpoint: ReadEndpoint) -> PortError {
    PortError::new(
        endpoint,
        HttpStatus::NotReceived,
        PortErrorKind::Unavailable {
            cause: UnavailableCause::Network,
            retry: RetryDelay::Unknown,
        },
    )
}

fn settled<T>(found: Vec<T>, failure: Option<PortError>) -> Result<Vec<T>, PortError> {
    match failure {
        Some(error) if found.is_empty() => Err(error),
        Some(_) | None => Ok(found),
    }
}

pub(super) fn members_of_leading(
    ranked: &[SectorId],
    compositions: &[SectorComposition],
) -> Vec<SectorComposition> {
    ranked
        .iter()
        .filter_map(|sector| {
            compositions
                .iter()
                .find(|composition| composition.sector() == sector)
        })
        .take(LEADING_SECTORS)
        .cloned()
        .collect()
}

impl Lists<'_> {
    async fn leading(
        &self,
        source: &dyn ToolMarketSource,
        market: KnownMarket,
    ) -> Result<Vec<SectorId>, PortError> {
        let query =
            SectorRankingQuery::try_new(RankingKind::TopGainers, market, RankingDuration::Day)?;
        let ranking = source.sector_rankings(query).await?;
        Ok(ranking
            .items()
            .iter()
            .map(|item| item.sector().clone())
            .collect())
    }

    pub(super) async fn cap_references(&self) -> Vec<SectorComposition> {
        let Some(classes) = self.sectors else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for market in MARKETS {
            found.extend(classes.compositions(market).await.into_iter().flatten());
        }
        found
    }

    async fn fetch_medium_ranking(
        source: &dyn ToolMarketSource,
        kind: RankingKind,
        market: KnownMarket,
        duration: RankingDuration,
        limit: RankingLimit,
    ) -> Option<StockRanking> {
        let query = RankingQuery::try_new(
            kind,
            market,
            duration,
            limit,
            RankingCautionFilter::Excluded,
        )
        .ok()?;
        source.rankings(query).await.ok()
    }

    pub(super) async fn medium_term_rankings(&self) -> Vec<StockRanking> {
        const QUERIES: [(RankingDuration, RankingKind, KnownMarket); 8] = [
            (
                RankingDuration::Week,
                RankingKind::MarketTradingAmount,
                KnownMarket::Kr,
            ),
            (
                RankingDuration::Week,
                RankingKind::MarketTradingAmount,
                KnownMarket::Us,
            ),
            (
                RankingDuration::Week,
                RankingKind::TopGainers,
                KnownMarket::Kr,
            ),
            (
                RankingDuration::Week,
                RankingKind::TopGainers,
                KnownMarket::Us,
            ),
            (
                RankingDuration::Month,
                RankingKind::MarketTradingAmount,
                KnownMarket::Kr,
            ),
            (
                RankingDuration::Month,
                RankingKind::MarketTradingAmount,
                KnownMarket::Us,
            ),
            (
                RankingDuration::Month,
                RankingKind::TopGainers,
                KnownMarket::Kr,
            ),
            (
                RankingDuration::Month,
                RankingKind::TopGainers,
                KnownMarket::Us,
            ),
        ];
        let Some(source) = self.source.as_ref() else {
            return Vec::new();
        };
        let Ok(limit) = RankingLimit::try_new(LIST_DEPTH) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for (duration, kind, market) in QUERIES {
            if let Some(ranking) =
                Self::fetch_medium_ranking(source.as_ref(), kind, market, duration, limit).await
            {
                found.push(ranking);
            }
        }
        found
    }
}

pub(super) fn sector_bluechips(
    compositions: &[SectorComposition],
) -> Vec<(Symbol, DiscoverySource)> {
    let mut out = Vec::new();
    for composition in compositions {
        let mut members: Vec<_> = composition.stocks().iter().collect();
        members.sort_by(|left, right| {
            let left_cap = match left.market_capitalization() {
                SectorAmount::Available(money) => Some(money.amount().as_decimal()),
                SectorAmount::Unavailable => None,
            };
            let right_cap = match right.market_capitalization() {
                SectorAmount::Available(money) => Some(money.amount().as_decimal()),
                SectorAmount::Unavailable => None,
            };
            right_cap
                .cmp(&left_cap)
                .then_with(|| left.symbol().cmp(right.symbol()))
        });
        for member in members.into_iter().take(SECTOR_REPRESENTATIVES) {
            out.push((
                member.symbol().clone(),
                DiscoverySource::Sector(composition.sector().clone()),
            ));
        }
    }
    out
}

pub(super) struct DiversifiedPoolInputs<'a> {
    pub(super) rankings: &'a [StockRanking],
    pub(super) sectors: &'a [SectorComposition],
    pub(super) supply: &'a [Symbol],
    pub(super) linked: &'a [(Symbol, DiscoverySource)],
    pub(super) cap_references: &'a [SectorComposition],
    pub(super) directory: &'a InstrumentDirectory,
}

pub(super) fn build_diversified_inputs(
    bundle: &DiversifiedPoolInputs<'_>,
) -> Vec<DiversifiedDiscoveryInput> {
    let mut caps: BTreeMap<Symbol, Money> = BTreeMap::new();
    let mut primary_sector: BTreeMap<Symbol, SectorId> = BTreeMap::new();
    for composition in bundle.sectors.iter().chain(bundle.cap_references.iter()) {
        for member in composition.stocks() {
            if let SectorAmount::Available(money) = member.market_capitalization() {
                let _prev = caps.entry(member.symbol().clone()).or_insert(money);
            }
            let _prev = primary_sector
                .entry(member.symbol().clone())
                .or_insert_with(|| composition.sector().clone());
        }
    }
    let ranked = bundle.rankings.iter().flat_map(|ranking| {
        ranking.items().iter().map(move |item| {
            (
                item.symbol().clone(),
                DiscoverySource::Ranking(ranking.kind()),
            )
        })
    });
    let leading_members = bundle.sectors.iter().flat_map(|composition| {
        composition.stocks().iter().map(move |member| {
            (
                member.symbol().clone(),
                DiscoverySource::Sector(composition.sector().clone()),
            )
        })
    });
    let flows = bundle
        .supply
        .iter()
        .map(|symbol| (symbol.clone(), DiscoverySource::Supply));
    let linked = bundle.linked.iter().cloned();
    let representatives = sector_bluechips(bundle.cap_references);
    ranked
        .chain(flows)
        .chain(linked)
        .chain(representatives)
        .chain(leading_members)
        .filter_map(|(symbol, source)| {
            let entry = bundle.directory.entry(&symbol)?;
            let market_cap = caps.get(&symbol).copied();
            let sector = match &source {
                DiscoverySource::Sector(id) => Some(id.clone()),
                DiscoverySource::Ranking(_)
                | DiscoverySource::Supply
                | DiscoverySource::Disclosure
                | DiscoverySource::News => primary_sector.get(&symbol).cloned(),
            };
            Some(DiversifiedDiscoveryInput {
                symbol,
                market: entry.market,
                source,
                market_cap,
                sector,
            })
        })
        .collect()
}

impl DiscoveryLists for Lists<'_> {
    async fn rankings(&self) -> Result<Vec<StockRanking>, PortError> {
        let endpoint = ReadEndpoint::Rankings;
        let source = self.source.as_ref().ok_or_else(|| offline(endpoint))?;
        let limit = RankingLimit::try_new(LIST_DEPTH).map_err(|_error| offline(endpoint))?;
        let mut found = Vec::new();
        let mut failure = None;
        for kind in [RankingKind::MarketTradingAmount, RankingKind::TopGainers] {
            for market in MARKETS {
                let read = match RankingQuery::try_new(
                    kind,
                    market,
                    RankingDuration::Day,
                    limit,
                    RankingCautionFilter::Excluded,
                ) {
                    Ok(query) => source.rankings(query).await,
                    Err(error) => Err(error),
                };
                match read {
                    Ok(ranking) => found.push(ranking),
                    Err(error) => failure = Some(error),
                }
            }
        }
        settled(found, failure)
    }

    async fn sectors(&self) -> Result<Vec<SectorComposition>, PortError> {
        let endpoint = ReadEndpoint::SectorComposition;
        let (Some(source), Some(classes)) = (self.source.as_ref(), self.sectors) else {
            return Err(offline(endpoint));
        };
        let mut found = Vec::new();
        let mut failure = None;
        for market in MARKETS {
            let leading = match self.leading(source.as_ref(), market).await {
                Ok(leading) => leading,
                Err(error) => {
                    failure = Some(error);
                    continue;
                }
            };
            match classes.compositions(market).await {
                Some(compositions) => found.extend(members_of_leading(&leading, &compositions)),
                None => failure = Some(offline(endpoint)),
            }
        }
        settled(found, failure)
    }

    async fn supply_leaders(&self) -> Result<Vec<Symbol>, PortError> {
        let endpoint = ReadEndpoint::InvestorTradingRankings;
        let source = self.source.as_ref().ok_or_else(|| offline(endpoint))?;
        let limit = RankingLimit::try_new(LIST_DEPTH).map_err(|_error| offline(endpoint))?;
        let rankings = source.investor_rankings(limit).await?;
        Ok([rankings.foreigner(), rankings.institution()]
            .into_iter()
            .flat_map(|group| group.buy().items())
            .map(|item| item.symbol().clone())
            .collect())
    }
}

pub(super) fn seed(now: Timestamp) -> DiscoverySeed {
    let day = now
        .utc_seconds()
        .as_i64()
        .checked_div(DAY_SECONDS)
        .and_then(|value| u64::try_from(value).ok());
    DiscoverySeed::new(day.unwrap_or(0))
}

pub(super) fn skipped(
    held: &BTreeSet<Symbol>,
    shown: BTreeSet<Symbol>,
    directory: &InstrumentDirectory,
) -> BTreeSet<Symbol> {
    let mut skip = shown;
    skip.extend(held.iter().cloned());
    skip.extend(
        directory
            .entries()
            .into_iter()
            .filter(|entry| discovery_exclusion(&entry.master).is_some())
            .map(|entry| entry.master.row().symbol.clone()),
    );
    skip
}

pub(super) fn listed(directory: &InstrumentDirectory) -> BTreeSet<Symbol> {
    directory
        .entries()
        .into_iter()
        .map(|entry| entry.master.row().symbol.clone())
        .collect()
}

pub(super) fn alarming(title: &UntrustedText) -> Option<DisclosureGrade> {
    let grade = grade_disclosure(title, DisclosureRevision::Original);
    (grade == DisclosureGrade::Urgent).then_some(grade)
}

pub(super) fn cautioned(
    items: &[ObservedCollectedItem],
    directory: &InstrumentDirectory,
) -> BTreeSet<Symbol> {
    items
        .iter()
        .filter(|item| match &item.entry {
            CollectedEntry::Disclosure(filing) => alarming(filing.collected().title()).is_some(),
            CollectedEntry::News(_) => false,
        })
        .flat_map(|item| item.instruments.iter())
        .filter_map(|id| symbol_of(id, directory))
        .collect()
}

fn symbol_of(id: &InstrumentId, directory: &InstrumentDirectory) -> Option<Symbol> {
    directory
        .master(id)
        .map(|master| master.row().symbol.clone())
        .or_else(|| {
            let symbol = Symbol::try_new(id.as_str()).ok()?;
            directory.entry(&symbol).map(|_entry| symbol)
        })
}

pub(super) fn linked(
    items: &[ObservedCollectedItem],
    directory: &InstrumentDirectory,
) -> Vec<(Symbol, DiscoverySource)> {
    items
        .iter()
        .flat_map(|item| {
            let source = match &item.entry {
                CollectedEntry::Disclosure(_) => DiscoverySource::Disclosure,
                CollectedEntry::News(_) => DiscoverySource::News,
            };
            item.instruments
                .iter()
                .filter_map(|id| symbol_of(id, directory))
                .map(move |symbol| (symbol, source.clone()))
        })
        .collect()
}

pub(super) struct Entrant {
    pub(super) target: TrackedInstrument,
    pub(super) routes: Vec<Route>,
}

pub(super) fn entrants(
    candidates: &[DiscoveryCandidate],
    directory: &InstrumentDirectory,
) -> Vec<Entrant> {
    candidates
        .iter()
        .filter_map(|candidate| {
            let entry = directory.entry(candidate.symbol())?;
            let routes = candidate
                .sources()
                .iter()
                .filter_map(Route::of)
                .collect::<BTreeSet<_>>();
            Some(Entrant {
                target: TrackedInstrument {
                    symbol: candidate.symbol().clone(),
                    name: entry.name,
                    market: entry.market,
                    aliases: Vec::new(),
                },
                routes: routes.into_iter().collect(),
            })
        })
        .collect()
}
