use crate::{
    AccountNotice, BriefingEvidence, BriefingFiling, BriefingHolding, BriefingMaterial,
    BriefingMaterialSource, BriefingSource, CollectedEntry, CollectedItemHandle,
    CollectedItemReads, CollectedKind, EvidenceCoverage, FxRateQuery, MarketDataRepository,
    MarketFigures, MarketInfo, MarketToolReads, ObservedCollectedItem, PortfolioRepository,
    PublicationTime, ReceivedPortfolios, SystemPortError, market_briefing_facts,
};
use domain::{
    AccountId, BriefingFigures, BriefingKind, BriefingPosition, BriefingWindow, CollectedItem,
    DailyBasis, DisplayInstrumentName, FxPair, FxRateKind, Holding, InstrumentId, KnownMarket,
    Market, MarketCalendar, Symbol, SyncOutcome, Timestamp, WindowCover, briefing_figures,
    daily_basis,
};
use std::cmp::{Ordering, Reverse};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Debug, Formatter};

pub struct HoldingsBriefingMaterial<'a, Portfolios, Received, Collected, Rates, Overview, Calendars>
{
    pub portfolios: &'a Portfolios,
    pub received: &'a Received,
    pub collected: &'a Collected,
    pub rates: &'a Rates,
    pub overview: &'a Overview,
    pub calendars: &'a Calendars,
    pub accounts: &'a [AccountId],
}

struct Held {
    holding: Holding,
    received: Timestamp,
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

fn basis(held: &Held, calendars: &Sessions, now: Timestamp) -> DailyBasis {
    let calendar = match known(&held.holding.instrument().market()) {
        Some(KnownMarket::Kr) => calendars.kr.as_ref(),
        Some(KnownMarket::Us) => calendars.us.as_ref(),
        None => None,
    };
    daily_basis(calendar, held.received, now)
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

fn listed_holdings(held: &[Held]) -> BTreeMap<Symbol, Listed> {
    let mut listed = BTreeMap::new();
    for entry in held {
        let instrument = entry.holding.instrument();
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
    listed
}

fn figures_at(
    held: &[Held],
    sessions: &Sessions,
    rate: Option<domain::FxRate>,
    now: Timestamp,
) -> BriefingFigures {
    let positions: Vec<BriefingPosition<'_>> = held
        .iter()
        .map(|entry| BriefingPosition {
            holding: &entry.holding,
            basis: basis(entry, sessions, now),
        })
        .collect();
    briefing_figures(&positions, rate)
}

impl<Portfolios, Received, Collected, Rates, Overview, Calendars> Debug
    for HoldingsBriefingMaterial<'_, Portfolios, Received, Collected, Rates, Overview, Calendars>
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

fn shown(kind: BriefingKind, holding: &Holding) -> Listing {
    listing(kind, &holding.instrument().market())
}

fn dated(item: &ObservedCollectedItem) -> Timestamp {
    match item.published_at {
        PublicationTime::Known(published) => published,
        PublicationTime::NotProvided => item.collected_at,
    }
}

fn recent(
    mut items: Vec<ObservedCollectedItem>,
    window: BriefingWindow,
) -> Vec<ObservedCollectedItem> {
    items.retain(|item| window.cover(dated(item)) == WindowCover::Inside);
    items.sort_by_key(|item| Reverse(dated(item)));
    items
}

fn collected(entry: &CollectedEntry) -> &CollectedItem {
    match entry {
        CollectedEntry::News(item) => item.collected(),
        CollectedEntry::Disclosure(item) => item.collected(),
    }
}

fn linked<'a>(
    items: &'a [ObservedCollectedItem],
    symbol: &Symbol,
) -> impl Iterator<Item = &'a ObservedCollectedItem> {
    let instrument = InstrumentId::try_new(symbol.as_str()).ok();
    items.iter().filter(move |item| {
        instrument
            .as_ref()
            .is_some_and(|wanted| item.instruments.contains(wanted))
    })
}

fn filings_of(
    listed: &BTreeMap<Symbol, Listed>,
    filed: &[ObservedCollectedItem],
) -> Vec<BriefingFiling> {
    listed
        .keys()
        .flat_map(|symbol| {
            linked(filed, symbol).map(|item| BriefingFiling {
                owner: symbol.clone(),
                title: collected(&item.entry).title().clone(),
            })
        })
        .collect()
}

#[derive(Default)]
struct Used {
    receipts: BTreeSet<domain::DisclosureKey>,
    articles: BTreeSet<CollectedItemHandle>,
}

fn evidence_for(
    symbol: &Symbol,
    news: &[ObservedCollectedItem],
    filings: &[ObservedCollectedItem],
    used: &mut Used,
) -> Vec<BriefingEvidence> {
    let fresh = linked(filings, symbol)
        .filter(|item| match &item.entry {
            CollectedEntry::Disclosure(filing) => used.receipts.insert(filing.key().clone()),
            CollectedEntry::News(_) => false,
        })
        .take(5)
        .collect::<Vec<_>>();
    let articles = linked(news, symbol)
        .filter(|item| used.articles.insert(item.handle.clone()))
        .take(5)
        .collect::<Vec<_>>();
    articles
        .into_iter()
        .chain(fresh)
        .map(|item| {
            let entry = collected(&item.entry);
            BriefingEvidence {
                source: BriefingSource {
                    title: entry.title().clone(),
                    url: Some(entry.url().clone()),
                    origin: entry.source().clone(),
                    observed_at: dated(item),
                },
                owner: Some(symbol.clone()),
            }
        })
        .collect()
}

impl<Portfolios, Received, Collected, Rates, Overview, Calendars>
    HoldingsBriefingMaterial<'_, Portfolios, Received, Collected, Rates, Overview, Calendars>
where
    Portfolios: PortfolioRepository,
    Received: ReceivedPortfolios,
    Collected: CollectedItemReads,
    Rates: MarketDataRepository,
    Overview: MarketToolReads,
    Calendars: MarketInfo,
{
    async fn held(
        &self,
        kind: BriefingKind,
    ) -> Result<(Vec<Held>, AccountNotice), SystemPortError> {
        let mut held = Vec::new();
        let mut notice = if self.accounts.is_empty() {
            AccountNotice::NotConnected
        } else {
            AccountNotice::Ready
        };
        for account in self.accounts {
            let Some(latest) = self.portfolios.latest(account).await? else {
                notice = notice.max(AccountNotice::NotReceived);
                continue;
            };
            let record = match latest.outcome() {
                SyncOutcome::Complete(_) | SyncOutcome::Partial(_) => Some(latest),
                SyncOutcome::Failed => {
                    notice = notice.max(AccountNotice::SyncFailed);
                    self.received.latest_received(account).await?
                }
                SyncOutcome::AccessBlocked => {
                    notice = notice.max(AccountNotice::AccessBlocked);
                    self.received.latest_received(account).await?
                }
            };
            let Some(kept) = record else {
                continue;
            };
            let received = kept.recorded_at();
            match kept.outcome() {
                SyncOutcome::Complete(value) | SyncOutcome::Partial(value) => {
                    held.extend(
                        value
                            .holdings()
                            .iter()
                            .filter(|holding| shown(kind, holding) == Listing::Listed)
                            .cloned()
                            .map(|holding| Held { holding, received }),
                    );
                }
                SyncOutcome::Failed | SyncOutcome::AccessBlocked => {}
            }
        }
        Ok((held, notice))
    }

    async fn sessions(&self) -> Sessions {
        Sessions {
            kr: self.calendars.calendar(KnownMarket::Kr).await.ok(),
            us: self.calendars.calendar(KnownMarket::Us).await.ok(),
        }
    }

    async fn market(&self, kind: BriefingKind) -> MarketFigures {
        match kind {
            BriefingKind::ClosingReview => MarketFigures::NotIncluded,
            BriefingKind::Morning | BriefingKind::PreUsMarket => {
                let facts = match self.overview.market_overview().await {
                    Ok(Some(view)) => market_briefing_facts(kind, &view),
                    Ok(None) | Err(_) => Vec::new(),
                };
                if facts.is_empty() {
                    MarketFigures::Unavailable
                } else {
                    MarketFigures::Listed(facts)
                }
            }
        }
    }
}

impl<Portfolios, Received, Collected, Rates, Overview, Calendars> BriefingMaterialSource
    for HoldingsBriefingMaterial<'_, Portfolios, Received, Collected, Rates, Overview, Calendars>
where
    Portfolios: PortfolioRepository,
    Received: ReceivedPortfolios,
    Collected: CollectedItemReads,
    Rates: MarketDataRepository,
    Overview: MarketToolReads,
    Calendars: MarketInfo,
{
    async fn material(
        &self,
        kind: BriefingKind,
        window: BriefingWindow,
    ) -> Result<BriefingMaterial, SystemPortError> {
        let now = window.until();
        let (held, account) = self.held(kind).await?;
        let rate = self
            .rates
            .fx_rate(FxPair::UsdKrw, FxRateKind::Mid, FxRateQuery::At(now))
            .await?;
        let figures = figures_at(&held, &self.sessions().await, rate, now);
        let listed = listed_holdings(&held);
        let mut ranked: Vec<&Symbol> = listed.keys().collect();
        ranked.sort_by(|left, right| by_contribution(&figures, left, right));
        let chosen: Vec<Symbol> = ranked.into_iter().take(20).cloned().collect();
        let covered: BTreeSet<Symbol> = chosen.iter().cloned().collect();
        let since = window.since();
        let news = recent(
            self.collected
                .collected_since(CollectedKind::News, since)
                .await?,
            window,
        );
        let filed = recent(
            self.collected
                .collected_since(CollectedKind::Disclosure, since)
                .await?,
            window,
        );
        let mut used = Used::default();
        let evidence = chosen
            .iter()
            .flat_map(|symbol| evidence_for(symbol, &news, &filed, &mut used))
            .collect();
        let filings = filings_of(&listed, &filed);
        Ok(BriefingMaterial {
            account,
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
            filings,
            figures,
            market: self.market(kind).await,
        })
    }
}
