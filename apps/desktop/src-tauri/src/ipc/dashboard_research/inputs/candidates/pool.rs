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
    InstrumentId, KnownMarket, RankingCautionFilter, RankingDuration, RankingKind, RankingLimit,
    SectorComposition, SectorId, StockRanking, Symbol, Timestamp, UntrustedText,
    discovery_exclusion, grade_disclosure,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, sync::Arc};

const LIST_DEPTH: usize = 30;
const LEADING_SECTORS: usize = 3;
const DAY_SECONDS: i64 = 86_400;
const MARKETS: [KnownMarket; 2] = [KnownMarket::Kr, KnownMarket::Us];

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
            if discovery_exclusion(&entry.master).is_some() {
                return None;
            }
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
