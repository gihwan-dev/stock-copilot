use crate::{
    BriefingEvidence, BriefingHolding, BriefingMaterial, BriefingMaterialSource, BriefingSource,
    DisclosureRepository, FxRateQuery, MarketDataRepository, MarketToolReads, NewsRepository,
    PortfolioRepository, SystemPortError, market_briefing_facts,
};
use domain::{
    AccountId, BriefingKind, CollectedItem, FxPair, FxRateKind, Holding, InstrumentId, Market,
    Symbol, SyncOutcome, Timestamp, briefing_figures,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Debug, Formatter};

pub struct HoldingsBriefingMaterial<'a, Portfolios, News, Filings, Rates, Overview> {
    pub portfolios: &'a Portfolios,
    pub news: &'a News,
    pub disclosures: &'a Filings,
    pub rates: &'a Rates,
    pub overview: &'a Overview,
    pub accounts: &'a [AccountId],
}

impl<Portfolios, News, Filings, Rates, Overview> Debug
    for HoldingsBriefingMaterial<'_, Portfolios, News, Filings, Rates, Overview>
{
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("HoldingsBriefingMaterial")
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Listing {
    Listed,
    Left,
}

fn listing(kind: BriefingKind, market: &Market) -> Listing {
    match (kind, market) {
        (BriefingKind::Morning | BriefingKind::ClosingReview, _)
        | (BriefingKind::PreUsMarket, Market::Us) => Listing::Listed,
        (BriefingKind::PreUsMarket, Market::Kr | Market::Unknown(_)) => Listing::Left,
    }
}

fn source(item: &CollectedItem, now: Timestamp) -> BriefingSource {
    BriefingSource {
        title: item.title().clone(),
        url: Some(item.url().clone()),
        origin: item.source().clone(),
        observed_at: now,
    }
}

impl<Portfolios, News, Filings, Rates, Overview>
    HoldingsBriefingMaterial<'_, Portfolios, News, Filings, Rates, Overview>
where
    Portfolios: PortfolioRepository,
    News: NewsRepository,
    Filings: DisclosureRepository,
    Rates: MarketDataRepository,
    Overview: MarketToolReads,
{
    async fn held(&self) -> Result<Vec<Holding>, SystemPortError> {
        let mut held = Vec::new();
        for account in self.accounts {
            let Some(record) = self.portfolios.latest(account).await? else {
                continue;
            };
            match record.outcome() {
                SyncOutcome::Complete(value) | SyncOutcome::Partial(value) => {
                    held.extend(value.holdings().iter().cloned());
                }
                SyncOutcome::Failed | SyncOutcome::AccessBlocked => {}
            }
        }
        Ok(held)
    }

    async fn evidence_for(
        &self,
        symbol: &Symbol,
        now: Timestamp,
        receipts: &mut BTreeSet<domain::DisclosureKey>,
    ) -> Result<Vec<BriefingEvidence>, SystemPortError> {
        let Ok(instrument) = InstrumentId::try_new(symbol.as_str()) else {
            return Ok(Vec::new());
        };
        let news = self.news.for_instrument(&instrument).await?;
        let filings = self
            .disclosures
            .disclosures_for_instrument(&instrument)
            .await?;
        let filed = filings
            .iter()
            .rev()
            .take(5)
            .filter(|item| receipts.insert(item.key().clone()))
            .map(domain::Disclosure::collected);
        Ok(news
            .iter()
            .take(5)
            .map(domain::NewsItem::collected)
            .chain(filed)
            .map(|item| BriefingEvidence {
                source: source(item, now),
                owner: Some(symbol.clone()),
            })
            .collect())
    }
}

impl<Portfolios, News, Filings, Rates, Overview> BriefingMaterialSource
    for HoldingsBriefingMaterial<'_, Portfolios, News, Filings, Rates, Overview>
where
    Portfolios: PortfolioRepository,
    News: NewsRepository,
    Filings: DisclosureRepository,
    Rates: MarketDataRepository,
    Overview: MarketToolReads,
{
    async fn material(
        &self,
        kind: BriefingKind,
        now: Timestamp,
    ) -> Result<BriefingMaterial, SystemPortError> {
        let held = self.held().await?;
        let rate = self
            .rates
            .fx_rate(FxPair::UsdKrw, FxRateKind::Mid, FxRateQuery::At(now))
            .await?;
        let figures = briefing_figures(&held.iter().collect::<Vec<_>>(), rate);
        let mut listed = BTreeMap::new();
        for holding in &held {
            if listing(kind, &holding.instrument().market()) == Listing::Listed {
                let name = listed
                    .remove(holding.instrument().symbol())
                    .flatten()
                    .or_else(|| holding.reported_name().cloned());
                let _previous = listed.insert(holding.instrument().symbol().clone(), name);
            }
        }
        let mut evidence = Vec::new();
        let mut receipts = BTreeSet::new();
        for symbol in listed.keys().take(20) {
            evidence.extend(self.evidence_for(symbol, now, &mut receipts).await?);
        }
        let market_facts = match (kind, self.overview.market_overview().await) {
            (BriefingKind::Morning | BriefingKind::PreUsMarket, Ok(Some(view))) => {
                market_briefing_facts(kind, &view)
            }
            (BriefingKind::Morning | BriefingKind::PreUsMarket, Ok(None) | Err(_))
            | (BriefingKind::ClosingReview, _) => Vec::new(),
        };
        Ok(BriefingMaterial {
            holdings: listed
                .into_iter()
                .map(|(symbol, name)| BriefingHolding { symbol, name })
                .collect(),
            evidence,
            figures,
            market_facts,
        })
    }
}
