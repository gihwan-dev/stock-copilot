use crate::{
    BriefingEvidence, BriefingHolding, BriefingMaterial, BriefingMaterialSource, BriefingSource,
    DisclosureRepository, EvidenceCoverage, FxRateQuery, MarketDataRepository, MarketInfo,
    MarketToolReads, NewsRepository, PortfolioRepository, SystemPortError, market_briefing_facts,
};
use domain::{
    AccountId, BriefingFigures, BriefingKind, BriefingPosition, CalendarDate, CollectedItem,
    DailyBasis, DisplayInstrumentName, FxPair, FxRateKind, Holding, InstrumentId, KnownMarket,
    Market, MarketCalendar, OffsetSeconds, Symbol, SyncOutcome, Timestamp, briefing_figures,
    daily_basis,
};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Debug, Formatter};

pub struct HoldingsBriefingMaterial<'a, Portfolios, News, Filings, Rates, Overview, Calendars> {
    pub portfolios: &'a Portfolios,
    pub news: &'a News,
    pub disclosures: &'a Filings,
    pub rates: &'a Rates,
    pub overview: &'a Overview,
    pub calendars: &'a Calendars,
    pub accounts: &'a [AccountId],
}

struct Held {
    holding: Holding,
    received: Option<CalendarDate>,
}

struct Sessions {
    kr: Option<MarketCalendar>,
    us: Option<MarketCalendar>,
}

fn known(market: &Market) -> Option<KnownMarket> {
    match market {
        Market::Kr => Some(KnownMarket::Kr),
        Market::Us => Some(KnownMarket::Us),
        Market::Unknown(_) => None,
    }
}

fn basis(
    held: &Held,
    today: Option<CalendarDate>,
    calendars: &Sessions,
    now: Timestamp,
) -> DailyBasis {
    let calendar = match known(&held.holding.instrument().market()) {
        Some(KnownMarket::Kr) => calendars.kr.as_ref(),
        Some(KnownMarket::Us) => calendars.us.as_ref(),
        None => None,
    };
    match (held.received, today) {
        (Some(received), Some(day)) => daily_basis(received, day, calendar, now),
        (None, _) | (_, None) => DailyBasis::SessionUnknown,
    }
}

fn by_contribution(figures: &BriefingFigures, left: &Symbol, right: &Symbol) -> Ordering {
    let size = |symbol: &Symbol| figures.of(symbol)?.contribution().ok();
    match (size(left), size(right)) {
        (Some(first), Some(second)) => second.cmp_magnitude(&first),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
    .then_with(|| left.cmp(right))
}

struct Listed {
    name: Option<DisplayInstrumentName>,
    market: Option<KnownMarket>,
}

fn listed_holdings(kind: BriefingKind, held: &[Held]) -> BTreeMap<Symbol, Listed> {
    let mut listed = BTreeMap::new();
    for entry in held {
        let instrument = entry.holding.instrument();
        if listing(kind, &instrument.market()) == Listing::Listed {
            let name = listed
                .remove(instrument.symbol())
                .and_then(|found: Listed| found.name)
                .or_else(|| entry.holding.reported_name().cloned());
            let _previous = listed.insert(
                instrument.symbol().clone(),
                Listed {
                    name,
                    market: known(&instrument.market()),
                },
            );
        }
    }
    listed
}

fn figures_at(
    held: &[Held],
    sessions: &Sessions,
    rate: Option<domain::FxRate>,
    now: Timestamp,
) -> BriefingFigures {
    let today = now.date_at_offset(OffsetSeconds::new(32_400)).ok();
    let positions: Vec<BriefingPosition<'_>> = held
        .iter()
        .map(|entry| BriefingPosition {
            holding: &entry.holding,
            basis: basis(entry, today, sessions, now),
        })
        .collect();
    briefing_figures(&positions, rate)
}

impl<Portfolios, News, Filings, Rates, Overview, Calendars> Debug
    for HoldingsBriefingMaterial<'_, Portfolios, News, Filings, Rates, Overview, Calendars>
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

impl<Portfolios, News, Filings, Rates, Overview, Calendars>
    HoldingsBriefingMaterial<'_, Portfolios, News, Filings, Rates, Overview, Calendars>
where
    Portfolios: PortfolioRepository,
    News: NewsRepository,
    Filings: DisclosureRepository,
    Rates: MarketDataRepository,
    Overview: MarketToolReads,
    Calendars: MarketInfo,
{
    async fn held(&self) -> Result<Vec<Held>, SystemPortError> {
        let mut held = Vec::new();
        for account in self.accounts {
            let Some(record) = self.portfolios.latest(account).await? else {
                continue;
            };
            let received = record
                .recorded_at()
                .date_at_offset(OffsetSeconds::new(32_400))
                .ok();
            match record.outcome() {
                SyncOutcome::Complete(value) | SyncOutcome::Partial(value) => {
                    held.extend(
                        value
                            .holdings()
                            .iter()
                            .cloned()
                            .map(|holding| Held { holding, received }),
                    );
                }
                SyncOutcome::Failed | SyncOutcome::AccessBlocked => {}
            }
        }
        Ok(held)
    }

    async fn sessions(&self) -> Sessions {
        Sessions {
            kr: self.calendars.calendar(KnownMarket::Kr).await.ok(),
            us: self.calendars.calendar(KnownMarket::Us).await.ok(),
        }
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

impl<Portfolios, News, Filings, Rates, Overview, Calendars> BriefingMaterialSource
    for HoldingsBriefingMaterial<'_, Portfolios, News, Filings, Rates, Overview, Calendars>
where
    Portfolios: PortfolioRepository,
    News: NewsRepository,
    Filings: DisclosureRepository,
    Rates: MarketDataRepository,
    Overview: MarketToolReads,
    Calendars: MarketInfo,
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
        let figures = figures_at(&held, &self.sessions().await, rate, now);
        let listed = listed_holdings(kind, &held);
        let mut ranked: Vec<&Symbol> = listed.keys().collect();
        ranked.sort_by(|left, right| by_contribution(&figures, left, right));
        let covered: BTreeSet<Symbol> = ranked.into_iter().take(20).cloned().collect();
        let mut evidence = Vec::new();
        let mut receipts = BTreeSet::new();
        for symbol in &covered {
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
                .map(|(symbol, found)| BriefingHolding {
                    coverage: if covered.contains(&symbol) {
                        EvidenceCoverage::Collected
                    } else {
                        EvidenceCoverage::Skipped
                    },
                    symbol,
                    name: found.name,
                    market: found.market,
                })
                .collect(),
            evidence,
            figures,
            market_facts,
        })
    }
}
