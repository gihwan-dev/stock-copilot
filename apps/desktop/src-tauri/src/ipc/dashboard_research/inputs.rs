mod candidates;
mod holdings_news;
use crate::{
    broker_link::BrokerMarketTools,
    ports::{PortTypes, Ports},
};
use application::DashboardCacheKey;
use application::{BriefingSource, DashboardSubject, MarketToolReads, market_overview_line_fact};
pub(super) use candidates::{Collected, Gathered, Route};
use domain::{
    DisplayPrecision, InformationSource, KnownMarket, Symbol, SyncOutcome, Timestamp,
    UntrustedText, display_percent,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use tauri::{AppHandle, Manager, Runtime};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AccountSyncCoverage {
    Complete,
    Partial,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InventoryFailure {
    SyncPending,
    SyncFailed,
    StorageFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CollectFailure {
    MarketDataUnavailable,
    StorageUnavailable,
}

pub(crate) struct Book {
    pub(super) holdings_scope: String,
    pub(super) candidates_scope: String,
    pub(crate) coverage: AccountSyncCoverage,
    selected_accounts: Vec<i64>,
    held: BTreeSet<Symbol>,
    evidence: Vec<BriefingSource>,
}

impl Book {
    pub(crate) fn held_symbols(&self) -> Vec<Symbol> {
        self.held.iter().cloned().collect()
    }

    pub(super) fn has_holdings(&self) -> bool {
        !self.held.is_empty()
    }

    pub(super) fn account_ids(&self) -> &[i64] {
        &self.selected_accounts
    }
}

fn fact(title: impl AsRef<str>, observed_at: Timestamp) -> Option<BriefingSource> {
    Some(BriefingSource {
        title: UntrustedText::try_new(title.as_ref()).ok()?,
        url: None,
        origin: InformationSource::Web,
        observed_at,
    })
}

struct AccountScan {
    held: BTreeSet<Symbol>,
    evidence: Vec<BriefingSource>,
    stable_items: Vec<(String, String, Option<u32>)>,
    selected_accounts: Vec<i64>,
    readable_accounts: Vec<i64>,
    incomplete_accounts: usize,
    sync_failed_accounts: usize,
}

impl AccountScan {
    fn for_accounts(accounts: &[domain::AccountId]) -> Self {
        Self {
            held: BTreeSet::new(),
            evidence: Vec::new(),
            stable_items: Vec::new(),
            selected_accounts: account_ids(accounts),
            readable_accounts: Vec::new(),
            incomplete_accounts: 0,
            sync_failed_accounts: 0,
        }
    }

    fn record(
        &mut self,
        account: &domain::AccountId,
        outcome: Result<
            application::StoredView<domain::PortfolioValuation>,
            application::SystemPortError,
        >,
    ) -> Result<(), InventoryFailure> {
        match outcome {
            Ok(application::StoredView::Recorded(snapshot)) => match snapshot.outcome() {
                SyncOutcome::Complete(portfolio) => {
                    self.readable_accounts.push(account.as_i64());
                    append_holdings(
                        portfolio,
                        snapshot.recorded_at(),
                        &mut self.held,
                        &mut self.evidence,
                        &mut self.stable_items,
                    )
                    .map_err(|()| InventoryFailure::StorageFailed)
                }
                SyncOutcome::Partial(portfolio) => {
                    self.incomplete_accounts = self.incomplete_accounts.saturating_add(1);
                    if portfolio.holdings().is_empty() {
                        self.sync_failed_accounts = self.sync_failed_accounts.saturating_add(1);
                        Ok(())
                    } else {
                        self.readable_accounts.push(account.as_i64());
                        append_holdings(
                            portfolio,
                            snapshot.recorded_at(),
                            &mut self.held,
                            &mut self.evidence,
                            &mut self.stable_items,
                        )
                        .map_err(|()| InventoryFailure::StorageFailed)
                    }
                }
                SyncOutcome::Failed | SyncOutcome::AccessBlocked => {
                    self.incomplete_accounts = self.incomplete_accounts.saturating_add(1);
                    self.sync_failed_accounts = self.sync_failed_accounts.saturating_add(1);
                    Ok(())
                }
            },
            Ok(application::StoredView::Missing) => {
                self.incomplete_accounts = self.incomplete_accounts.saturating_add(1);
                Ok(())
            }
            Err(_error) => Err(InventoryFailure::StorageFailed),
        }
    }

    fn finish(self) -> Result<Arc<Book>, InventoryFailure> {
        if self.incomplete_accounts > 0 && self.held.is_empty() {
            return Err(if self.sync_failed_accounts > 0 {
                InventoryFailure::SyncFailed
            } else {
                InventoryFailure::SyncPending
            });
        }
        let coverage = if self.incomplete_accounts == 0 {
            AccountSyncCoverage::Complete
        } else {
            AccountSyncCoverage::Partial
        };
        let symbols = self.held.iter().map(Symbol::as_str).collect::<Vec<_>>();
        let candidates_scope = match coverage {
            AccountSyncCoverage::Complete => {
                serde_json::to_string(&(&self.selected_accounts, &symbols))
            }
            AccountSyncCoverage::Partial => serde_json::to_string(&(
                &self.selected_accounts,
                &symbols,
                "partial",
                &self.readable_accounts,
            )),
        }
        .map_err(|_error| InventoryFailure::StorageFailed)?;
        let mut stable_items = self.stable_items;
        stable_items.sort();
        let holdings_scope = stable_holdings_scope(&candidates_scope, &stable_items)
            .map_err(|()| InventoryFailure::StorageFailed)?;
        Ok(Arc::new(Book {
            holdings_scope,
            candidates_scope,
            coverage,
            selected_accounts: self.selected_accounts,
            held: self.held,
            evidence: self.evidence,
        }))
    }
}

pub(super) fn selected_accounts<P: PortTypes>(ports: &Ports<P>) -> Vec<domain::AccountId> {
    let mut accounts = ports.saved_accounts.current();
    accounts.sort();
    accounts.dedup();
    accounts
}

pub(super) fn account_ids(accounts: &[domain::AccountId]) -> Vec<i64> {
    accounts.iter().map(domain::AccountId::as_i64).collect()
}

pub(super) fn scope_accounts(key: DashboardCacheKey, scope: &str) -> Option<Vec<i64>> {
    let inner = match key {
        DashboardCacheKey::Candidates => scope.to_owned(),
        DashboardCacheKey::Holdings => {
            let outer: serde_json::Value = serde_json::from_str(scope).ok()?;
            outer.as_array()?.first()?.as_str()?.to_owned()
        }
        DashboardCacheKey::Economy => return None,
    };
    let parsed: serde_json::Value = serde_json::from_str(&inner).ok()?;
    let items = parsed.as_array()?.first()?.as_array()?;
    let accounts: Option<Vec<i64>> = items.iter().map(serde_json::Value::as_i64).collect();
    accounts.filter(|ids| !ids.is_empty())
}

pub(super) async fn holdings<P: PortTypes>(
    ports: &Ports<P>,
) -> Result<Option<Arc<Book>>, InventoryFailure> {
    let accounts = selected_accounts(ports);
    holdings_for(ports, &accounts).await
}

pub(crate) async fn holdings_for<P: PortTypes>(
    ports: &Ports<P>,
    accounts: &[domain::AccountId],
) -> Result<Option<Arc<Book>>, InventoryFailure> {
    if accounts.is_empty() {
        return Ok(None);
    }
    let mut scan = AccountScan::for_accounts(accounts);
    for account in accounts {
        let view = application::GetPortfolioView::new(
            ports.portfolios.as_ref(),
            ports.market_data.as_ref(),
        )
        .allowing_last_known_fx()
        .execute(account)
        .await;
        scan.record(account, view)?;
    }
    scan.finish().map(Some)
}

pub(super) fn valuation_scope(inventory: &str, evidence: &[BriefingSource]) -> Result<String, ()> {
    serde_json::to_string(&(
        inventory,
        evidence
            .iter()
            .map(|source| {
                (
                    source.title.as_untrusted_str(),
                    *source.observed_at.utc_seconds().as_i64(),
                )
            })
            .collect::<Vec<_>>(),
    ))
    .map_err(|_error| ())
}

pub(super) fn stable_holdings_scope(
    inventory: &str,
    items: &[(String, String, Option<u32>)],
) -> Result<String, ()> {
    let fixed_at = Timestamp::from_parts(
        domain::UnixSeconds::new(0_i64),
        domain::Nanosecond::new(0_u32),
        domain::OffsetSeconds::new(0_i32),
    )
    .map_err(|_error| ())?;
    let mut entries = Vec::with_capacity(items.len());
    for (symbol, quantity, bucket) in items {
        let bucket_label = bucket.map_or_else(|| String::from("none"), |value| value.to_string());
        let label = format!("{symbol}|{quantity}|{bucket_label}");
        let title = UntrustedText::try_new(&label).map_err(|_error| ())?;
        entries.push(BriefingSource {
            title,
            url: None,
            origin: InformationSource::Web,
            observed_at: fixed_at,
        });
    }
    valuation_scope(inventory, &entries)
}

fn append_holdings(
    portfolio: &domain::PortfolioValuation,
    recorded_at: Timestamp,
    held: &mut BTreeSet<Symbol>,
    evidence: &mut Vec<BriefingSource>,
    stable_items: &mut Vec<(String, String, Option<u32>)>,
) -> Result<(), ()> {
    let allocation = domain::Allocation::new(portfolio, &domain::SectorAssignments::default());
    let mut weight_buckets = BTreeMap::<Symbol, u32>::new();
    if let Ok(weights) = allocation.holdings().instruments() {
        for entry in weights.entries() {
            let symbol = entry.key().symbol();
            let bucket = entry
                .display()
                .units()
                .as_u32()
                .saturating_add(250_u32)
                .div_euclid(500_u32);
            let _prev = weight_buckets.insert(symbol.clone(), bucket);
            let weight = super::super::portfolio::weight_text(entry.display());
            let qualifier = match entry.display().range() {
                domain::AllocationDisplayRange::BelowUnit => " 미만",
                domain::AllocationDisplayRange::AtLeastUnit
                | domain::AllocationDisplayRange::Zero => "",
            };
            if let Some(source) = fact(
                format!(
                    "토스증권 계좌 내 보유 평가액 비중 · {} {}%{}",
                    symbol.as_str(),
                    weight,
                    qualifier
                ),
                recorded_at,
            ) {
                evidence.push(source);
            }
        }
    }
    for valued in portfolio.holdings() {
        let holding = valued.holding();
        let symbol = holding.instrument().symbol();
        held.insert(symbol.clone());
        stable_items.push((
            symbol.as_str().to_owned(),
            holding.quantity().as_decimal().normalize().to_string(),
            weight_buckets.get(symbol).copied(),
        ));
        let mut title = format!("토스증권 보유 내역 {}", symbol.as_str());
        if let Some(report) = holding.reported() {
            let precision = DisplayPrecision::try_new(2).map_err(|_error| ())?;
            let value = report.valuation();
            let _written = std::fmt::Write::write_fmt(
                &mut title,
                format_args!(
                    " 평가액 {} {:?}, 수익률 {}%",
                    value.amount().as_decimal(),
                    value.currency(),
                    display_percent(&report.return_rate(), precision).as_str()
                ),
            );
        }
        if let Some(source) = fact(title, holding.observed_at()) {
            evidence.push(source);
        }
    }
    Ok(())
}

type Input = Option<(DashboardSubject, Vec<BriefingSource>)>;

pub(super) async fn collect<R: Runtime, P: PortTypes>(
    app: &AppHandle<R>,
    ports: &Ports<P>,
    key: DashboardCacheKey,
    book: Option<&Book>,
    now: Timestamp,
) -> Result<Option<Gathered>, CollectFailure> {
    match key {
        DashboardCacheKey::Holdings => Ok(holdings_report(app, book, now).await),
        DashboardCacheKey::Economy => {
            let Some(market) = app.try_state::<BrokerMarketTools>() else {
                return Ok(None);
            };
            Ok(economy(market.inner())
                .await
                .map_err(|()| CollectFailure::MarketDataUnavailable)?
                .map(|(subject, evidence)| Gathered {
                    subject,
                    evidence,
                    routes: Vec::new(),
                }))
        }
        DashboardCacheKey::Candidates => Ok(candidates(app, ports, book, now).await?.0.gathered),
    }
}

pub(super) async fn candidates<R: Runtime, P: PortTypes>(
    app: &AppHandle<R>,
    ports: &Ports<P>,
    book: Option<&Book>,
    now: Timestamp,
) -> Result<(Collected, Vec<Symbol>), CollectFailure> {
    let store = app.try_state::<Arc<store_sqlite::SqliteRepositories>>();
    candidates_with_store(app, ports, store.as_deref().map(Arc::as_ref), book, now).await
}

pub(super) async fn candidates_with_store<R: Runtime, P: PortTypes, Store>(
    app: &AppHandle<R>,
    ports: &Ports<P>,
    database: Option<&Store>,
    book: Option<&Book>,
    now: Timestamp,
) -> Result<(Collected, Vec<Symbol>), CollectFailure>
where
    Store: application::CollectedItemReads
        + application::NewsDataSettingsRepository
        + application::DashboardCache
        + application::CandidateNewsRepository
        + Sync,
{
    let (Some(market), Some(value)) = (
        app.try_state::<BrokerMarketTools>()
            .map(|market| market.inner().clone()),
        book,
    ) else {
        return Ok((Collected::plain(None), Vec::new()));
    };
    let context = candidates::CollectContext {
        app,
        ports,
        market: &market,
        database,
    };
    candidates::collect(&context, &value.held, now).await
}

async fn holdings_report<R: Runtime>(
    app: &AppHandle<R>,
    book: Option<&Book>,
    now: Timestamp,
) -> Option<Gathered> {
    let value = book.filter(|current| !current.evidence.is_empty())?;
    let mut evidence = value.evidence.clone();
    if let (Some(store), Some(directory)) = (
        app.try_state::<Arc<store_sqlite::SqliteRepositories>>(),
        app.try_state::<crate::holdings_link::InstrumentDirectory>(),
    ) {
        let ids = value
            .held
            .iter()
            .filter_map(|symbol| directory.entry(symbol))
            .flat_map(|entry| {
                crate::collected_links::linked_instrument_ids(
                    directory.inner(),
                    &entry.master.row().instrument_id,
                )
            })
            .collect::<BTreeSet<_>>();
        if !ids.is_empty() {
            evidence.extend(holdings_news::recent(store.inner().as_ref(), &ids, now).await);
        }
    }
    let filtered = super::deterministic::deduplicate_holdings_evidence(evidence);
    Some(Gathered {
        subject: DashboardSubject::Holdings,
        evidence: filtered,
        routes: Vec::new(),
    })
}

fn collect_sector_lines(
    region: KnownMarket,
    sectors: &application::SectorsToolView,
    precision: DisplayPrecision,
) -> Vec<BriefingSource> {
    let label = match region {
        KnownMarket::Kr => "국내",
        KnownMarket::Us => "미국",
    };
    sectors
        .lines
        .iter()
        .filter(|row| {
            !super::deterministic::is_noisy_micro_sector(
                row.label.as_str(),
                region,
                row.trading_amount.as_ref(),
            )
        })
        .filter_map(|row| {
            let rate = row.change_rate.as_ref()?;
            fact(
                format!(
                    "토스증권 {label} 업종별 등락 · {} {}%",
                    row.label.as_str(),
                    display_percent(rate, precision).as_str()
                ),
                sectors.collected_at,
            )
        })
        .take(8)
        .collect()
}

pub(super) async fn economy(market: &impl MarketToolReads) -> Result<Input, ()> {
    let (overview, domestic, us) = tokio::join!(
        market.market_overview(),
        market.sectors(KnownMarket::Kr),
        market.sectors(KnownMarket::Us)
    );
    let incomplete = overview.is_err() || domestic.is_err() || us.is_err();
    let mut evidence: Vec<_> = overview
        .ok()
        .flatten()
        .into_iter()
        .flat_map(|view| view.lines)
        .filter_map(|line| {
            fact(
                format!(
                    "시장 지표 · {}",
                    market_overview_line_fact(&line)?.as_untrusted_str()
                ),
                line.collected_at,
            )
        })
        .collect();
    let precision = DisplayPrecision::try_new(2).map_err(|_error| ())?;
    for (region, read) in [(KnownMarket::Kr, domestic), (KnownMarket::Us, us)] {
        if let Ok(Some(sectors)) = read
            && sectors.market == region
        {
            evidence.extend(collect_sector_lines(region, &sectors, precision));
        }
    }
    if evidence.is_empty() && incomplete {
        return Err(());
    }
    Ok((!evidence.is_empty()).then_some((DashboardSubject::Economy, evidence)))
}
