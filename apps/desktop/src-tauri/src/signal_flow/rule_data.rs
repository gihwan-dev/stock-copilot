use std::collections::BTreeSet;
use std::future::Future;
use std::sync::Arc;

use application::resolve_estimates::EstimateResolutionRepository;
use application::{
    BrokerRead, Clock, CollectedItemQuery, CollectedItemReads, DiscoverCandidates, DiscoveryLists,
    EstimateRepository, LookbackDays, MarketDataRepository, MarketInfo, NewsToolReads, PortError,
    PortfolioRepository, RankingQuery, SettingsRepository, SignalJudgmentData, SignalRuleFacts,
    SystemPortError, TrackedUniverse, TransactionRepository, Watchlist, WatchlistRepository,
};
use domain::{
    AdjustmentBasis, BenchmarkFreshness, CalendarDate, Candle, CandlePeriod, DiscoveryQuota,
    DiscoverySeed, HoldingEntry, InstrumentId, KnownMarket, Price, PriceAdjustment,
    QuoteInstrument, RankingCautionFilter, RankingDuration, RankingKind, RankingLimit,
    RiskDisclosureFact, SectorComposition, SpanSeconds, StockRanking, Symbol, SyncOutcome,
    TimeInterval, TimeSpan, Timestamp, Transaction, benchmark_freshness, estimated_entry,
    holding_entry, latest_settled_date,
};

use super::{DAY_SECONDS, ProductSignalData, SubmissionLookup, port_unavailable, unavailable};
use crate::ipc::state::BoxFuture;

const RULE_LOOKBACK_DAYS: u64 = 400;
const DISCLOSURE_DAYS: u16 = 30;
const RANKING_LIMIT: usize = 100;
const KR_BENCHMARK: &str = "069500";
const US_BENCHMARK: &str = "SPY";

pub trait RuleSources: Send + Sync {
    fn disclosures(
        &self,
        symbol: Symbol,
    ) -> BoxFuture<'_, Result<Vec<RiskDisclosureFact>, SystemPortError>>;
    fn transactions(
        &self,
        account: domain::AccountId,
    ) -> BoxFuture<'_, Result<Vec<Transaction>, SystemPortError>>;
    fn watchlist(&self) -> BoxFuture<'_, Result<Watchlist, SystemPortError>>;
}

pub struct StoredRuleSources<S, C> {
    store: Arc<S>,
    news: crate::mcp_sources::StoredNews<S, C>,
}

impl<S, C> std::fmt::Debug for StoredRuleSources<S, C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("StoredRuleSources")
    }
}

impl<S, C> StoredRuleSources<S, C> {
    #[must_use]
    pub fn new(store: Arc<S>, clock: Arc<C>) -> Self {
        Self {
            news: crate::mcp_sources::StoredNews::new(Arc::clone(&store), clock),
            store,
        }
    }

    #[must_use]
    pub fn with_directory(mut self, directory: crate::holdings_link::InstrumentDirectory) -> Self {
        self.news = self.news.with_directory(directory);
        self
    }
}

impl<S, C> RuleSources for StoredRuleSources<S, C>
where
    S: CollectedItemReads + TransactionRepository + WatchlistRepository + 'static,
    C: Clock + 'static,
{
    fn disclosures(
        &self,
        symbol: Symbol,
    ) -> BoxFuture<'_, Result<Vec<RiskDisclosureFact>, SystemPortError>> {
        Box::pin(async move {
            let lookback = LookbackDays::try_new(DISCLOSURE_DAYS).map_err(port_unavailable)?;
            let lines = self
                .news
                .disclosures(&CollectedItemQuery {
                    symbol: Some(symbol),
                    keyword: None,
                    lookback,
                })
                .await?;
            Ok(lines
                .into_iter()
                .map(|line| RiskDisclosureFact {
                    title: line.title,
                    filed_at: line.filed_at,
                })
                .collect())
        })
    }

    fn transactions(
        &self,
        account: domain::AccountId,
    ) -> BoxFuture<'_, Result<Vec<Transaction>, SystemPortError>> {
        Box::pin(async move {
            let Some(record) = TransactionRepository::latest(self.store.as_ref(), &account).await?
            else {
                return Ok(Vec::new());
            };
            Ok(match record.outcome() {
                SyncOutcome::Complete(rows) | SyncOutcome::Partial(rows) => {
                    rows.active_settled_for_calculation().cloned().collect()
                }
                SyncOutcome::Failed | SyncOutcome::AccessBlocked => Vec::new(),
            })
        })
    }

    fn watchlist(&self) -> BoxFuture<'_, Result<Watchlist, SystemPortError>> {
        Box::pin(async move { self.store.load().await })
    }
}

#[derive(Debug, Clone)]
pub(super) struct BenchmarkSeries {
    fetched_for: CalendarDate,
    candles: Arc<[Candle]>,
}

fn lookback_window(now: Timestamp) -> Result<TimeInterval, SystemPortError> {
    let span = TimeSpan::try_new(
        SpanSeconds::new(RULE_LOOKBACK_DAYS.saturating_mul(DAY_SECONDS)),
        domain::Nanosecond::new(0),
    )
    .map_err(port_unavailable)?;
    TimeInterval::try_new(now.checked_sub(span).map_err(port_unavailable)?, now)
        .map_err(port_unavailable)
}

pub(crate) const fn benchmark_symbol(market: KnownMarket) -> &'static str {
    match market {
        KnownMarket::Kr => KR_BENCHMARK,
        KnownMarket::Us => US_BENCHMARK,
    }
}

impl<B, S, F> MarketJudgment<'_, B, S, F>
where
    B: BrokerRead + MarketInfo,
    S: EstimateResolutionRepository
        + EstimateRepository
        + MarketDataRepository
        + SettingsRepository
        + SubmissionLookup,
    F: PortfolioRepository,
{
    async fn rule_candles(
        &self,
        quote: &QuoteInstrument,
        now: Timestamp,
    ) -> Result<Vec<Candle>, SystemPortError> {
        self.data
            .parts
            .broker
            .candles(
                quote,
                lookback_window(now)?,
                CandlePeriod::Daily,
                PriceAdjustment::Adjusted(AdjustmentBasis::new(now)),
            )
            .await
            .map_err(port_unavailable)
    }

    async fn benchmark(
        &self,
        market: KnownMarket,
        bars: &[Candle],
        now: Timestamp,
    ) -> Result<Arc<[Candle]>, SystemPortError> {
        let mut cache = self.data.benchmarks.lock().await;
        if let Some(found) = cache.get(&market).filter(|found| {
            benchmark_freshness(found.fetched_for, bars) == BenchmarkFreshness::Current
        }) {
            return Ok(Arc::clone(&found.candles));
        }
        let symbol = Symbol::try_new(benchmark_symbol(market)).map_err(port_unavailable)?;
        let quote = self
            .data
            .parts
            .directory
            .instrument_of(market, &symbol)
            .and_then(|id| self.data.parts.directory.master(&id))
            .ok_or_else(unavailable)?
            .quote_instrument()
            .map_err(port_unavailable)?;
        let candles: Arc<[Candle]> = Arc::from(self.rule_candles(&quote, now).await?);
        let latest = [latest_settled_date(bars), latest_settled_date(&candles)]
            .into_iter()
            .flatten()
            .max();
        let fetched_for = match latest {
            Some(day) => day,
            None => now.offset_calendar_date(),
        };
        let _previous = cache.insert(
            market,
            BenchmarkSeries {
                fetched_for,
                candles: Arc::clone(&candles),
            },
        );
        Ok(candles)
    }

    async fn holding_entry_of(
        &self,
        quote: &QuoteInstrument,
        bars: &[Candle],
    ) -> Result<Option<HoldingEntry>, SystemPortError> {
        let account = self.data.account()?;
        let holdings = self.data.holdings(&account).await?;
        let Some(held) = holdings
            .portfolio
            .iter()
            .flat_map(domain::Portfolio::holdings)
            .find(|holding| {
                KnownMarket::try_from_market(&holding.instrument().market()).ok()
                    == Some(*quote.market())
                    && holding.instrument().symbol() == quote.symbol()
                    && !holding.quantity().as_decimal().is_zero()
            })
        else {
            return Ok(None);
        };
        let price = Price::try_new(held.acquisition_price().money()).map_err(port_unavailable)?;
        let rows = self.data.parts.rules.transactions(account).await?;
        let market = held.instrument().market();
        let found = holding_entry(rows.iter(), (&market, quote.symbol()), price);
        if found.is_some() {
            return Ok(found);
        }
        crate::estimate_flow::record_estimate_note("signal_rule_entry", "estimated", 1);
        Ok(estimated_entry(bars, price))
    }

    pub(super) async fn rule_facts(
        &self,
        instrument: &InstrumentId,
        now: Timestamp,
    ) -> Result<SignalRuleFacts, SystemPortError> {
        let master = self
            .data
            .parts
            .directory
            .master(instrument)
            .ok_or_else(unavailable)?;
        let quote = master.quote_instrument().map_err(port_unavailable)?;
        let bars = self.rule_candles(&quote, now).await?;
        let benchmark = match self.benchmark(*quote.market(), &bars, now).await {
            Ok(found) => found.to_vec(),
            Err(_error) => Vec::new(),
        };
        let disclosures = self
            .data
            .parts
            .rules
            .disclosures(quote.symbol().clone())
            .await?;
        let entry = self.holding_entry_of(&quote, &bars).await?;
        Ok(SignalRuleFacts {
            bars,
            benchmark,
            disclosures,
            entry,
        })
    }

    async fn held_instruments(&self) -> Result<Vec<InstrumentId>, SystemPortError> {
        let account = self.data.account()?;
        let holdings = self.data.holdings(&account).await?;
        Ok(holdings
            .portfolio
            .iter()
            .flat_map(domain::Portfolio::holdings)
            .filter_map(|holding| {
                let market = KnownMarket::try_from_market(&holding.instrument().market()).ok()?;
                self.data
                    .parts
                    .directory
                    .instrument_of(market, holding.instrument().symbol())
            })
            .collect())
    }

    fn market_of_instrument(&self, instrument: &InstrumentId) -> Option<KnownMarket> {
        let master = self.data.parts.directory.master(instrument)?;
        master.quote_instrument().ok().map(|quote| *quote.market())
    }

    async fn candidates(
        &self,
        market: KnownMarket,
        known: &[InstrumentId],
        now: Timestamp,
    ) -> Vec<InstrumentId> {
        let known_symbols: BTreeSet<Symbol> = known
            .iter()
            .filter_map(|id| self.data.parts.directory.master(id))
            .filter_map(|master| master.quote_instrument().ok())
            .map(|quote| quote.symbol().clone())
            .collect();
        let lists = MarketLists {
            data: self.data,
            market,
            now,
        };
        let seed = DiscoverySeed::new(
            u64::try_from(*now.utc_seconds().as_i64())
                .ok()
                .and_then(|seconds| seconds.checked_div(DAY_SECONDS))
                .unwrap_or(0),
        );
        let Ok(report) = (DiscoverCandidates {
            lists: &lists,
            quota: DiscoveryQuota::DEFAULT,
        })
        .execute(&known_symbols, seed)
        .await
        else {
            return Vec::new();
        };
        report
            .candidates
            .iter()
            .filter_map(|candidate| {
                self.data
                    .parts
                    .directory
                    .instrument_of(market, candidate.symbol())
            })
            .collect()
    }

    pub(super) async fn judgment_targets(
        &self,
        market: KnownMarket,
        now: Timestamp,
    ) -> Result<Vec<InstrumentId>, SystemPortError> {
        let holdings = self.held_instruments().await?;
        let watchlist = self.data.parts.rules.watchlist().await?;
        let tracked = TrackedUniverse::compose(&holdings, &watchlist, &[]);
        let known: Vec<InstrumentId> = tracked
            .estimate_targets()
            .iter()
            .map(|target| target.instrument().clone())
            .collect();
        let candidates = self.candidates(market, &known, now).await;
        let universe = TrackedUniverse::compose(&holdings, &watchlist, &candidates);
        Ok(universe
            .estimate_targets()
            .iter()
            .map(|target| target.instrument().clone())
            .filter(|instrument| self.market_of_instrument(instrument) == Some(market))
            .collect())
    }
}

const fn ranking_unavailable() -> PortError {
    PortError::new(
        application::ReadEndpoint::Rankings,
        application::HttpStatus::NotReceived,
        application::PortErrorKind::Unavailable {
            cause: application::UnavailableCause::ServerError,
            retry: application::RetryDelay::Unknown,
        },
    )
}

struct MarketLists<'a, B, S, F> {
    data: &'a ProductSignalData<B, S, F>,
    market: KnownMarket,
    now: Timestamp,
}

impl<B, S, F> DiscoveryLists for MarketLists<'_, B, S, F>
where
    B: BrokerRead + MarketInfo,
    S: EstimateResolutionRepository
        + EstimateRepository
        + MarketDataRepository
        + SettingsRepository
        + SubmissionLookup,
    F: PortfolioRepository,
{
    async fn rankings(&self) -> Result<Vec<StockRanking>, PortError> {
        let limit = RankingLimit::try_new(RANKING_LIMIT).map_err(|_error| ranking_unavailable())?;
        let mut found = Vec::new();
        for kind in [RankingKind::MarketTradingAmount, RankingKind::TopGainers] {
            let query = RankingQuery::try_new(
                kind,
                self.market,
                RankingDuration::Day,
                limit,
                RankingCautionFilter::Excluded,
            )
            .map_err(|_error| ranking_unavailable())?;
            found.push(self.data.parts.broker.rankings(&query).await?);
        }
        Ok(found)
    }

    async fn sectors(&self) -> Result<Vec<SectorComposition>, PortError> {
        Ok(
            match self.data.sector_snapshot(self.market, self.now).await {
                Ok(snapshot) => snapshot.compositions().to_vec(),
                Err(_unavailable) => Vec::new(),
            },
        )
    }

    fn supply_leaders(&self) -> impl Future<Output = Result<Vec<Symbol>, PortError>> + Send {
        std::future::ready(Ok(Vec::new()))
    }
}

pub(super) struct MarketJudgment<'a, B, S, F> {
    pub(super) data: &'a ProductSignalData<B, S, F>,
}

impl<B, S, F> SignalJudgmentData for MarketJudgment<'_, B, S, F>
where
    B: BrokerRead + MarketInfo,
    S: EstimateResolutionRepository
        + EstimateRepository
        + MarketDataRepository
        + SettingsRepository
        + SubmissionLookup,
    F: PortfolioRepository,
{
    async fn targets(
        &self,
        market: KnownMarket,
        now: Timestamp,
    ) -> Result<Vec<InstrumentId>, SystemPortError> {
        self.judgment_targets(market, now).await
    }

    async fn facts(
        &self,
        instrument: &InstrumentId,
        now: Timestamp,
    ) -> Result<SignalRuleFacts, SystemPortError> {
        self.rule_facts(instrument, now).await
    }
}
