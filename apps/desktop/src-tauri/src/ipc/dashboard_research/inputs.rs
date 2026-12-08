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
use std::{collections::BTreeSet, sync::Arc};
use tauri::{AppHandle, Manager, Runtime};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AccountSyncCoverage {
    Complete,
    Partial,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum InventoryFailure {
    SyncPending,
    SyncFailed,
    StorageFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CollectFailure {
    MarketDataUnavailable,
    StorageUnavailable,
}

pub(super) struct Book {
    pub(super) holdings_scope: String,
    pub(super) candidates_scope: String,
    pub(super) coverage: AccountSyncCoverage,
    held: BTreeSet<Symbol>,
    evidence: Vec<BriefingSource>,
}

impl Book {
    pub(super) fn held_symbols(&self) -> Vec<Symbol> {
        self.held.iter().cloned().collect()
    }

    pub(super) fn has_holdings(&self) -> bool {
        !self.held.is_empty()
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

#[derive(Default)]
struct AccountScan {
    held: BTreeSet<Symbol>,
    evidence: Vec<BriefingSource>,
    account_ids: Vec<i64>,
    readable_complete: usize,
    readable_partial: usize,
    incomplete_accounts: usize,
    sync_failed_accounts: usize,
    storage_failed_accounts: usize,
}

impl AccountScan {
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
                    self.readable_complete = self.readable_complete.saturating_add(1);
                    self.account_ids.push(account.as_i64());
                    append_holdings(
                        portfolio,
                        snapshot.recorded_at(),
                        &mut self.held,
                        &mut self.evidence,
                    )
                    .map_err(|()| InventoryFailure::StorageFailed)
                }
                SyncOutcome::Partial(portfolio) => {
                    self.incomplete_accounts = self.incomplete_accounts.saturating_add(1);
                    if portfolio.holdings().is_empty() {
                        self.sync_failed_accounts = self.sync_failed_accounts.saturating_add(1);
                        Ok(())
                    } else {
                        self.readable_partial = self.readable_partial.saturating_add(1);
                        self.account_ids.push(account.as_i64());
                        append_holdings(
                            portfolio,
                            snapshot.recorded_at(),
                            &mut self.held,
                            &mut self.evidence,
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
            Err(_error) => {
                self.incomplete_accounts = self.incomplete_accounts.saturating_add(1);
                self.storage_failed_accounts = self.storage_failed_accounts.saturating_add(1);
                Ok(())
            }
        }
    }

    fn finish(self) -> Result<Arc<Book>, InventoryFailure> {
        if self.readable_complete == 0 && self.readable_partial == 0 {
            return Err(if self.sync_failed_accounts > 0 {
                InventoryFailure::SyncFailed
            } else if self.storage_failed_accounts > 0 {
                InventoryFailure::StorageFailed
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
            AccountSyncCoverage::Complete => serde_json::to_string(&(self.account_ids, symbols)),
            AccountSyncCoverage::Partial => {
                serde_json::to_string(&(self.account_ids, symbols, "partial"))
            }
        }
        .map_err(|_error| InventoryFailure::StorageFailed)?;
        let holdings_scope = valuation_scope(&candidates_scope, &self.evidence)
            .map_err(|()| InventoryFailure::StorageFailed)?;
        Ok(Arc::new(Book {
            holdings_scope,
            candidates_scope,
            coverage,
            held: self.held,
            evidence: self.evidence,
        }))
    }
}

pub(super) async fn holdings<P: PortTypes>(
    ports: &Ports<P>,
) -> Result<Option<Arc<Book>>, InventoryFailure> {
    let mut accounts = ports.saved_accounts.current();
    if accounts.is_empty() {
        return Ok(None);
    }
    accounts.sort();
    let mut scan = AccountScan::default();
    for account in accounts {
        let view = application::GetPortfolioView::new(
            ports.portfolios.as_ref(),
            ports.market_data.as_ref(),
        )
        .execute(&account)
        .await;
        scan.record(&account, view)?;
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

fn append_holdings(
    portfolio: &domain::PortfolioValuation,
    recorded_at: Timestamp,
    held: &mut BTreeSet<Symbol>,
    evidence: &mut Vec<BriefingSource>,
) -> Result<(), ()> {
    let allocation = domain::Allocation::new(portfolio, &domain::SectorAssignments::default());
    if let Ok(weights) = allocation.holdings().instruments() {
        for entry in weights.entries() {
            let weight = super::super::portfolio::weight_text(entry.display());
            let qualifier = match entry.display().range() {
                domain::AllocationDisplayRange::BelowUnit => " 미만",
                domain::AllocationDisplayRange::AtLeastUnit
                | domain::AllocationDisplayRange::Zero => "",
            };
            if let Some(source) = fact(
                format!(
                    "토스증권 계좌 내 보유 평가액 비중 · {} {}%{}",
                    entry.key().symbol().as_str(),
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
            .filter_map(|symbol| {
                directory
                    .entry(symbol)
                    .map(|entry| entry.master.row().instrument_id.clone())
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
