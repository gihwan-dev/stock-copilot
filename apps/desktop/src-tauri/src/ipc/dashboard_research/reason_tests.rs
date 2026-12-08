use super::{
    Cached, DashboardCacheKey, ResearchNotice, ResearchReason, ResearchSection, ResearchStatus,
    SectionResolution, fallback_on_inventory_failure, fallback_with_cache, generate, inputs,
    resolve_section_with_store, section,
};
use crate::broker_link::BrokerMarketTools;
use crate::holdings_link::InstrumentDirectory;
use crate::ipc::state::BoxFuture;
use crate::mcp_market::ToolMarketSource;
use crate::tests::support::{TestPorts, ports};
use application::{
    AiEvent, BriefingSource, CandidateNewsRepository, Clock, CollectedEntry, CollectedItemHandle,
    CollectedItemReads, CollectedKind, DashboardCache, DashboardCacheDocument, DashboardSubject,
    InformationError, IsolationCheck, NewsDataSettings, NewsDataSettingsRepository,
    ObservedCollectedItem, PortError, PortErrorKind, PublicationTime, RankingQuery, ReadEndpoint,
    ResetTime, RetryDelay, SectorRankingQuery, SystemFailure, SystemPort, SystemPortError,
    UnavailableCause, WriteCompleted,
};
use domain::{
    AccountId, AcquisitionPrice, BuyingPower, CalendarDate, Currency, DisplayInstrumentName,
    Holding, HoldingObservation, InformationSource, InstrumentId, KnownMarket, Money, Nanosecond,
    NewsItem, NewsSource, NormalizedUrl, NumericInput, OffsetSeconds, Portfolio, Quantity,
    QuoteInstrument, RankingCautionFilter, RankingLimit, RankingOrdinal, RankingRow,
    ReportedHolding, ResolvedOrderInstrument, StockRanking, StockWarnings, Symbol, SyncOutcome,
    SyncRecord, Timestamp, UnixSeconds, UntrustedText,
};
use std::sync::Arc;
use tauri::test::{mock_builder, mock_context, noop_assets};
use testkit_ports::chat_fakes::ScriptedAiEventStream;
use testkit_ports::memory::MemoryReply;
use tokio::sync::Mutex;

#[derive(Default)]
struct MemoryDashboardStore {
    sections: Mutex<Vec<(DashboardCacheKey, DashboardCacheDocument)>>,
    news: Mutex<Vec<ObservedCollectedItem>>,
}

impl DashboardCache for MemoryDashboardStore {
    async fn dashboard_section(
        &self,
        key: DashboardCacheKey,
    ) -> Result<Option<DashboardCacheDocument>, SystemPortError> {
        Ok(self
            .sections
            .lock()
            .await
            .iter()
            .find(|(stored_key, _)| *stored_key == key)
            .map(|(_, payload)| payload.clone()))
    }

    async fn save_dashboard_section(
        &self,
        key: DashboardCacheKey,
        payload: DashboardCacheDocument,
    ) -> Result<WriteCompleted, SystemPortError> {
        let mut sections = self.sections.lock().await;
        if let Some((_, existing)) = sections
            .iter_mut()
            .find(|(stored_key, _)| *stored_key == key)
        {
            *existing = payload;
        } else {
            sections.push((key, payload));
        }
        Ok(WriteCompleted)
    }
}

impl CollectedItemReads for MemoryDashboardStore {
    async fn collected_since(
        &self,
        kind: CollectedKind,
        since: Timestamp,
    ) -> Result<Vec<ObservedCollectedItem>, SystemPortError> {
        if kind != CollectedKind::News {
            return Ok(Vec::new());
        }
        Ok(self
            .news
            .lock()
            .await
            .iter()
            .filter(|item| item.collected_at >= since)
            .cloned()
            .collect())
    }

    async fn collected_item(
        &self,
        handle: &CollectedItemHandle,
    ) -> Result<Option<ObservedCollectedItem>, SystemPortError> {
        Ok(self
            .news
            .lock()
            .await
            .iter()
            .find(|item| &item.handle == handle)
            .cloned())
    }
}

impl NewsDataSettingsRepository for MemoryDashboardStore {
    fn load(
        &self,
    ) -> impl Future<Output = Result<Option<NewsDataSettings>, SystemPortError>> + Send {
        std::future::ready(Ok(None))
    }

    fn store(
        &self,
        _settings: &NewsDataSettings,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        std::future::ready(Ok(WriteCompleted))
    }
}

impl CandidateNewsRepository for MemoryDashboardStore {
    async fn retain_candidate_news(
        &self,
        item: &NewsItem,
        instrument: &InstrumentId,
        published_at: Timestamp,
        collected_at: Timestamp,
    ) -> Result<ObservedCollectedItem, SystemPortError> {
        let mut items = self.news.lock().await;
        let record = ObservedCollectedItem {
            handle: CollectedItemHandle::try_new(&format!(
                "candidate-news-{}",
                items.len().saturating_add(1)
            ))
            .expect("핸들"),
            entry: CollectedEntry::News(item.clone()),
            published_at: PublicationTime::Known(published_at),
            collected_at,
            instruments: vec![instrument.clone()],
        };
        items.push(record.clone());
        Ok(record)
    }
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("합성 시각")
}

fn money(raw: &str, currency: Currency) -> Money {
    Money::parse(&NumericInput::try_new(raw).expect("숫자"), currency).expect("금액")
}

fn empty_portfolio(now: Timestamp) -> Portfolio {
    let cash = |currency| BuyingPower::new(money("0", currency), now);
    Portfolio::new(Vec::new(), cash(Currency::Krw), cash(Currency::Usd)).expect("빈 보유")
}

fn holding_portfolio(symbol_raw: &str, now: Timestamp) -> Portfolio {
    let symbol = Symbol::try_new(symbol_raw).expect("종목");
    let instrument =
        ResolvedOrderInstrument::reported_by_broker(symbol, KnownMarket::Kr).expect("주문종목");
    let reported = ReportedHolding::new(
        money("10000000", Currency::Krw),
        money("500000", Currency::Krw),
        domain::Ratio::parse(&NumericInput::try_new("0.05").expect("비율")).expect("수익률"),
    )
    .expect("평가");
    let holding = Holding::new(
        instrument,
        Quantity::parse(&NumericInput::try_new("10").expect("수량")).expect("수량"),
        AcquisitionPrice::try_new(money("95000", Currency::Krw)).expect("매입가"),
        HoldingObservation::new(None, Some(reported), now),
    )
    .expect("보유");
    let cash = |currency| BuyingPower::new(money("0", currency), now);
    Portfolio::new(vec![holding], cash(Currency::Krw), cash(Currency::Usd)).expect("보유")
}

fn offline_port_error() -> PortError {
    PortError::new(
        ReadEndpoint::Rankings,
        application::HttpStatus::NotReceived,
        PortErrorKind::Unavailable {
            cause: UnavailableCause::ServerError,
            retry: RetryDelay::Unknown,
        },
    )
}

struct FixedCandidateBoard {
    kr_symbols: Vec<Symbol>,
    now: Timestamp,
}

impl ToolMarketSource for FixedCandidateBoard {
    fn indicator_quotes(
        &self,
        _codes: Vec<domain::IndicatorCode>,
    ) -> BoxFuture<'_, Result<Vec<domain::MarketIndicatorQuote>, PortError>> {
        Box::pin(async { Err(offline_port_error()) })
    }
    fn usd_krw(&self) -> BoxFuture<'_, Result<domain::FxRate, PortError>> {
        Box::pin(async { Err(offline_port_error()) })
    }
    fn calendar(
        &self,
        _market: KnownMarket,
    ) -> BoxFuture<'_, Result<domain::MarketCalendar, PortError>> {
        Box::pin(async { Err(offline_port_error()) })
    }
    fn rankings(&self, query: RankingQuery) -> BoxFuture<'_, Result<StockRanking, PortError>> {
        Box::pin(async move {
            let symbols = match query.market() {
                KnownMarket::Kr => self.kr_symbols.as_slice(),
                KnownMarket::Us => &[],
            };
            let rows = symbols
                .iter()
                .enumerate()
                .map(|(index, symbol)| RankingRow {
                    rank: RankingOrdinal::new(index.saturating_add(1)),
                    symbol: symbol.clone(),
                    currency: Currency::Krw,
                    volume: NumericInput::try_new("100").expect("수량"),
                    amount: NumericInput::try_new("100000").expect("금액"),
                    change_rate: Some(NumericInput::try_new("0.04").expect("등락률")),
                })
                .collect();
            StockRanking::from_response(domain::RankingResponseInput {
                kind: domain::MasterCode::try_new("MARKET_TRADING_AMOUNT").expect("종류"),
                market: query.market(),
                duration: domain::MasterCode::try_new("1d").expect("기간"),
                limit: RankingLimit::try_new(30).expect("개수"),
                rows,
                ranked_at: None,
                collected: self.now,
                caution_filter: RankingCautionFilter::Excluded,
            })
            .map_err(|_error| offline_port_error())
        })
    }
    fn investor_rankings(
        &self,
        _limit: RankingLimit,
    ) -> BoxFuture<'_, Result<domain::InvestorTradingRankings, PortError>> {
        Box::pin(async { Err(offline_port_error()) })
    }
    fn sector_rankings(
        &self,
        _query: SectorRankingQuery,
    ) -> BoxFuture<'_, Result<domain::SectorRanking, PortError>> {
        Box::pin(async { Err(offline_port_error()) })
    }
    fn stock_investor_flow(
        &self,
        _instrument: QuoteInstrument,
        _from: CalendarDate,
        _through: CalendarDate,
    ) -> BoxFuture<'_, Result<Vec<domain::InvestorFlow>, PortError>> {
        Box::pin(async { Err(offline_port_error()) })
    }
}

fn master_for(code: &str, name: &str, now: Timestamp) -> domain::MasterInstrument {
    domain::MasterInstrument::try_new(domain::MasterInstrumentRow {
        listing_market: domain::MasterCode::try_new("KOSPI").expect("시장"),
        symbol: Symbol::try_new(code).expect("종목"),
        instrument_id: InstrumentId::try_new(&format!("inst-{code}")).expect("식별자"),
        name: DisplayInstrumentName::try_new(name).expect("이름"),
        security_type: domain::MasterSecurityType::from_code(
            domain::MasterCode::try_new("STOCK").expect("유형"),
        ),
        currency: Currency::Krw,
        listing_status: domain::ListingStatus::Active,
        common_share: domain::CommonShare::Common,
        korean_detail: Some(domain::KoreanMasterDetail {
            liquidation: domain::LiquidationTrading::Regular,
            krx: domain::TradingSuspension::Clear,
            nxt: domain::NxtTrading::Unsupported,
        }),
        observed_at: now,
    })
    .expect("마스터")
}

async fn make_partial_book(
    test_ports: &crate::ports::Ports<TestPorts>,
    now: Timestamp,
) -> Arc<inputs::Book> {
    let _accounts = test_ports
        .saved_accounts
        .replace(vec![AccountId::new(1), AccountId::new(2)]);
    test_ports
        .portfolios
        .script_latest()
        .push(MemoryReply::Return(Ok(Some(SyncRecord::new(
            now,
            SyncOutcome::Complete(holding_portfolio("005930", now)),
        )))));
    test_ports
        .portfolios
        .script_latest()
        .push(MemoryReply::Return(Ok(None)));
    inputs::holdings(test_ports)
        .await
        .expect("부분 계좌")
        .expect("책")
}

async fn seed_candidate_news(
    store: &impl CandidateNewsRepository,
    instrument_id: &InstrumentId,
    now: Timestamp,
) {
    let news = NewsItem::new(
        NewsSource::Yonhap,
        NormalizedUrl::try_new("https://www.yna.co.kr/view/000660").expect("주소"),
        UntrustedText::try_new("SK하이닉스 신규 수주 확대").expect("제목"),
        None,
    );
    let _saved = store
        .retain_candidate_news(
            &news,
            instrument_id,
            at(now.utc_seconds().as_i64().saturating_sub(3_600)),
            at(now.utc_seconds().as_i64().saturating_sub(60)),
        )
        .await
        .expect("기사 저장");
}

#[test]
fn partial_and_multi_account_sync_collects_available_holdings_with_distinct_scope() {
    let ports = ports();
    let now = ports.clock.now();
    let held_portfolio = holding_portfolio("005930", now);
    let expected = vec![Symbol::try_new("005930").expect("종목")];
    tauri::async_runtime::block_on(async {
        let _selected = ports.saved_accounts.replace(vec![AccountId::new(1)]);
        ports
            .portfolios
            .script_latest()
            .push(MemoryReply::Return(Ok(Some(SyncRecord::new(
                now,
                SyncOutcome::Partial(held_portfolio.clone()),
            )))));
        let partial_single = inputs::holdings(&ports).await.expect("부분").expect("책");
        assert_eq!(
            partial_single.coverage,
            inputs::AccountSyncCoverage::Partial
        );
        assert_eq!(partial_single.held_symbols(), expected);

        ports
            .portfolios
            .script_latest()
            .push(MemoryReply::Return(Ok(Some(SyncRecord::new(
                now,
                SyncOutcome::Complete(held_portfolio.clone()),
            )))));
        let complete_single = inputs::holdings(&ports).await.expect("완료").expect("책");
        assert_eq!(
            complete_single.coverage,
            inputs::AccountSyncCoverage::Complete
        );
        assert_ne!(
            partial_single.candidates_scope,
            complete_single.candidates_scope
        );

        let _two = ports
            .saved_accounts
            .replace(vec![AccountId::new(1), AccountId::new(2)]);
        for second in [
            MemoryReply::Return(Ok(None)),
            MemoryReply::Return(Ok(Some(SyncRecord::new(now, SyncOutcome::Failed)))),
            MemoryReply::Return(Ok(Some(SyncRecord::new(now, SyncOutcome::AccessBlocked)))),
        ] {
            ports
                .portfolios
                .script_latest()
                .push(MemoryReply::Return(Ok(Some(SyncRecord::new(
                    now,
                    SyncOutcome::Complete(held_portfolio.clone()),
                )))));
            ports.portfolios.script_latest().push(second);
            let multi = inputs::holdings(&ports).await.expect("다계좌").expect("책");
            assert_eq!(multi.coverage, inputs::AccountSyncCoverage::Partial);
            assert_eq!(multi.held_symbols(), expected);
        }
    });
}

#[test]
fn all_unreadable_accounts_separate_pending_failed_and_storage_reasons() {
    let ports = ports();
    let now = ports.clock.now();
    tauri::async_runtime::block_on(async {
        let _two = ports
            .saved_accounts
            .replace(vec![AccountId::new(1), AccountId::new(2)]);
        ports
            .portfolios
            .script_latest()
            .push(MemoryReply::Return(Ok(None)));
        ports
            .portfolios
            .script_latest()
            .push(MemoryReply::Return(Ok(None)));
        assert_eq!(
            inputs::holdings(&ports).await.err(),
            Some(inputs::InventoryFailure::SyncPending)
        );

        ports
            .portfolios
            .script_latest()
            .push(MemoryReply::Return(Ok(Some(SyncRecord::new(
                now,
                SyncOutcome::Failed,
            )))));
        ports
            .portfolios
            .script_latest()
            .push(MemoryReply::Return(Ok(None)));
        assert_eq!(
            inputs::holdings(&ports).await.err(),
            Some(inputs::InventoryFailure::SyncFailed)
        );

        let _one = ports.saved_accounts.replace(vec![AccountId::new(1)]);
        ports
            .portfolios
            .script_latest()
            .push(MemoryReply::Return(Err(SystemPortError::new(
                SystemPort::Repository,
                SystemFailure::InvalidData,
            ))));
        assert_eq!(
            inputs::holdings(&ports).await.err(),
            Some(inputs::InventoryFailure::StorageFailed)
        );
    });
}

#[test]
fn empty_accounts_and_zero_holdings_report_distinct_empty_reasons() {
    let ports = ports();
    let now = ports.clock.now();
    let empty = empty_portfolio(now);
    tauri::async_runtime::block_on(async {
        let app = mock_builder()
            .manage(ports)
            .build(mock_context(noop_assets()))
            .expect("시험 앱");
        let handle = app.handle();
        let no_account = section::<_, TestPorts>(
            handle,
            DashboardCacheKey::Holdings,
            None,
            Arc::new(Mutex::new(None)),
        )
        .await;
        assert_eq!(no_account.status, ResearchStatus::Empty);
        assert_eq!(
            no_account.reason,
            Some(ResearchReason::NoConnectorOrAccount)
        );

        let managed = tauri::Manager::state::<crate::ports::Ports<TestPorts>>(handle);
        let _one = managed.saved_accounts.replace(vec![AccountId::new(1)]);
        managed
            .portfolios
            .script_latest()
            .push(MemoryReply::Return(Ok(Some(SyncRecord::new(
                now,
                SyncOutcome::Complete(empty),
            )))));
        let zero_book = inputs::holdings(&managed)
            .await
            .expect("빈 보유")
            .expect("책");
        let no_holdings = section::<_, TestPorts>(
            handle,
            DashboardCacheKey::Holdings,
            Some(zero_book),
            Arc::new(Mutex::new(None)),
        )
        .await;
        assert_eq!(no_holdings.status, ResearchStatus::Empty);
        assert_eq!(no_holdings.reason, Some(ResearchReason::NoHoldings));
        assert_eq!(no_holdings.notices, Vec::new());
    });
}

#[test]
fn partial_zero_holdings_and_storage_errors_do_not_produce_misleading_partial_book() {
    let ports = ports();
    let now = ports.clock.now();
    let empty = empty_portfolio(now);
    let held = holding_portfolio("005930", now);
    tauri::async_runtime::block_on(async {
        let _two = ports
            .saved_accounts
            .replace(vec![AccountId::new(1), AccountId::new(2)]);
        ports
            .portfolios
            .script_latest()
            .push(MemoryReply::Return(Ok(Some(SyncRecord::new(
                now,
                SyncOutcome::Complete(empty.clone()),
            )))));
        ports
            .portfolios
            .script_latest()
            .push(MemoryReply::Return(Ok(None)));
        assert_eq!(
            inputs::holdings(&ports).await.err(),
            Some(inputs::InventoryFailure::SyncPending)
        );

        ports
            .portfolios
            .script_latest()
            .push(MemoryReply::Return(Ok(Some(SyncRecord::new(
                now,
                SyncOutcome::Complete(empty),
            )))));
        ports
            .portfolios
            .script_latest()
            .push(MemoryReply::Return(Ok(Some(SyncRecord::new(
                now,
                SyncOutcome::Failed,
            )))));
        assert_eq!(
            inputs::holdings(&ports).await.err(),
            Some(inputs::InventoryFailure::SyncFailed)
        );

        ports
            .portfolios
            .script_latest()
            .push(MemoryReply::Return(Ok(Some(SyncRecord::new(
                now,
                SyncOutcome::Complete(held),
            )))));
        ports
            .portfolios
            .script_latest()
            .push(MemoryReply::Return(Err(SystemPortError::new(
                SystemPort::Repository,
                SystemFailure::InvalidData,
            ))));
        assert_eq!(
            inputs::holdings(&ports).await.err(),
            Some(inputs::InventoryFailure::StorageFailed)
        );
    });
}

async fn complete_book_for(
    test_ports: &crate::ports::Ports<TestPorts>,
    account: i64,
    portfolio: Portfolio,
    now: Timestamp,
) -> Arc<inputs::Book> {
    let _selected = test_ports
        .saved_accounts
        .replace(vec![AccountId::new(account)]);
    test_ports
        .portfolios
        .script_latest()
        .push(MemoryReply::Return(Ok(Some(SyncRecord::new(
            now,
            SyncOutcome::Complete(portfolio),
        )))));
    inputs::holdings(test_ports)
        .await
        .expect("완료 계좌")
        .expect("책")
}

async fn save_ready_cache(
    store: &MemoryDashboardStore,
    key: DashboardCacheKey,
    scope: String,
    at_seconds: i64,
) {
    let cached = Cached {
        scope,
        at: at_seconds,
        section: ResearchSection::status(ResearchStatus::Ready),
    };
    store
        .save_dashboard_section(
            key,
            DashboardCacheDocument::new(serde_json::to_string(&cached).expect("직렬화")),
        )
        .await
        .expect("저장");
}

struct FallbackExpectation<'a> {
    key: DashboardCacheKey,
    accounts: &'a [i64],
    failure: inputs::InventoryFailure,
    expected: ResearchReason,
}

impl<'a> FallbackExpectation<'a> {
    const fn new(
        key: DashboardCacheKey,
        accounts: &'a [i64],
        failure: inputs::InventoryFailure,
        expected: ResearchReason,
    ) -> Self {
        Self {
            key,
            accounts,
            failure,
            expected,
        }
    }
}

async fn assert_fallbacks_failed(
    store: &MemoryDashboardStore,
    now: Timestamp,
    cases: &[FallbackExpectation<'_>],
) {
    for case in cases {
        let section =
            fallback_with_cache(Some(store), now, case.key, case.accounts, case.failure).await;
        assert_eq!(section.status, ResearchStatus::Failed);
        assert_eq!(section.reason, Some(case.expected));
        assert_eq!(section.notices, Vec::new());
    }
}

async fn resolve_done_holdings(
    handle: &tauri::AppHandle<tauri::test::MockRuntime>,
    store: &MemoryDashboardStore,
    book: &inputs::Book,
) -> ResearchSection {
    let SectionResolution::Done(resolved) = resolve_section_with_store::<_, TestPorts, _>(
        handle,
        Some(store),
        DashboardCacheKey::Holdings,
        Some(book),
        Arc::new(Mutex::new(None)),
    )
    .await
    else {
        panic!("즉시 결과를 반환해야 합니다");
    };
    resolved
}

async fn script_partial_empty_failure(
    test_ports: &crate::ports::Ports<TestPorts>,
    now: Timestamp,
) -> inputs::InventoryFailure {
    test_ports
        .portfolios
        .script_latest()
        .push(MemoryReply::Return(Ok(Some(SyncRecord::new(
            now,
            SyncOutcome::Partial(empty_portfolio(now)),
        )))));
    inputs::holdings(test_ports)
        .await
        .err()
        .expect("재시작 복원 Partial(empty)는 실패 분류")
}

#[test]
fn transient_inventory_failure_preserves_matching_ready_cache_and_falls_back_to_reason() {
    let test_ports = ports();
    let now = test_ports.clock.now();
    tauri::async_runtime::block_on(async {
        let store = MemoryDashboardStore::default();
        let held_book =
            complete_book_for(&test_ports, 1, holding_portfolio("005930", now), now).await;
        let app = mock_builder()
            .manage(test_ports)
            .build(mock_context(noop_assets()))
            .expect("시험 앱");
        let without_store = fallback_on_inventory_failure::<_, TestPorts>(
            app.handle(),
            DashboardCacheKey::Holdings,
            &[1],
            inputs::InventoryFailure::SyncPending,
        )
        .await;
        assert_eq!(
            without_store.reason,
            Some(ResearchReason::AccountSyncPending)
        );
        assert_fallbacks_failed(
            &store,
            now,
            &[
                FallbackExpectation::new(
                    DashboardCacheKey::Holdings,
                    &[1],
                    inputs::InventoryFailure::SyncPending,
                    ResearchReason::AccountSyncPending,
                ),
                FallbackExpectation::new(
                    DashboardCacheKey::Candidates,
                    &[1],
                    inputs::InventoryFailure::SyncFailed,
                    ResearchReason::AccountSyncFailed,
                ),
            ],
        )
        .await;
        let cached_at = now.utc_seconds().as_i64().saturating_sub(120);
        save_ready_cache(
            &store,
            DashboardCacheKey::Holdings,
            held_book.holdings_scope.clone(),
            cached_at,
        )
        .await;
        let preserved = fallback_with_cache(
            Some(&store),
            now,
            DashboardCacheKey::Holdings,
            &[1],
            inputs::InventoryFailure::SyncFailed,
        )
        .await;
        assert_eq!(preserved.status, ResearchStatus::Ready);
        assert_eq!(preserved.notices, vec![ResearchNotice::PartialAccountSync]);
    });
}

#[test]
fn storage_failure_never_falls_back_to_stale_ready_cache() {
    let test_ports = ports();
    let now = test_ports.clock.now();
    tauri::async_runtime::block_on(async {
        let store = MemoryDashboardStore::default();
        let held_book =
            complete_book_for(&test_ports, 1, holding_portfolio("005930", now), now).await;
        save_ready_cache(
            &store,
            DashboardCacheKey::Holdings,
            held_book.holdings_scope.clone(),
            now.utc_seconds().as_i64().saturating_sub(60),
        )
        .await;
        assert_fallbacks_failed(
            &store,
            now,
            &[FallbackExpectation::new(
                DashboardCacheKey::Holdings,
                &[1],
                inputs::InventoryFailure::StorageFailed,
                ResearchReason::StorageUnavailable,
            )],
        )
        .await;
    });
}

#[test]
fn full_sell_invalidates_ready_holdings_cache_against_partial_empty_and_sync_failure() {
    let test_ports = ports();
    let now = test_ports.clock.now();
    tauri::async_runtime::block_on(async {
        let store = MemoryDashboardStore::default();
        let held_book =
            complete_book_for(&test_ports, 1, holding_portfolio("005930", now), now).await;
        save_ready_cache(
            &store,
            DashboardCacheKey::Holdings,
            held_book.holdings_scope.clone(),
            now.utc_seconds().as_i64().saturating_sub(60),
        )
        .await;
        let before = fallback_with_cache(
            Some(&store),
            now,
            DashboardCacheKey::Holdings,
            &[1],
            inputs::InventoryFailure::SyncFailed,
        )
        .await;
        assert_eq!(before.status, ResearchStatus::Ready);
        let empty_book = complete_book_for(&test_ports, 1, empty_portfolio(now), now).await;
        let app = mock_builder()
            .manage(test_ports)
            .build(mock_context(noop_assets()))
            .expect("시험 앱");
        let after_sell = resolve_done_holdings(app.handle(), &store, &empty_book).await;
        assert_eq!(after_sell.status, ResearchStatus::Empty);
        assert_eq!(after_sell.reason, Some(ResearchReason::NoHoldings));
        assert_eq!(after_sell.notices, Vec::new());
        let managed = tauri::Manager::state::<crate::ports::Ports<TestPorts>>(app.handle());
        let restart_err = script_partial_empty_failure(&managed, now).await;
        let later = at(now.utc_seconds().as_i64().saturating_add(60));
        assert_fallbacks_failed(
            &store,
            later,
            &[
                FallbackExpectation::new(
                    DashboardCacheKey::Holdings,
                    &[1],
                    restart_err,
                    ResearchReason::AccountSyncFailed,
                ),
                FallbackExpectation::new(
                    DashboardCacheKey::Holdings,
                    &[1],
                    inputs::InventoryFailure::SyncPending,
                    ResearchReason::AccountSyncPending,
                ),
            ],
        )
        .await;
    });
}

#[test]
fn switching_accounts_never_leaks_ready_cache_across_accounts() {
    let test_ports = ports();
    let now = test_ports.clock.now();
    tauri::async_runtime::block_on(async {
        let store = MemoryDashboardStore::default();
        let book_a = complete_book_for(&test_ports, 1, holding_portfolio("005930", now), now).await;
        let cached_at = now.utc_seconds().as_i64().saturating_sub(60);
        save_ready_cache(
            &store,
            DashboardCacheKey::Holdings,
            book_a.holdings_scope.clone(),
            cached_at,
        )
        .await;
        save_ready_cache(
            &store,
            DashboardCacheKey::Candidates,
            book_a.candidates_scope.clone(),
            cached_at,
        )
        .await;
        assert_fallbacks_failed(
            &store,
            now,
            &[
                FallbackExpectation::new(
                    DashboardCacheKey::Holdings,
                    &[2],
                    inputs::InventoryFailure::SyncPending,
                    ResearchReason::AccountSyncPending,
                ),
                FallbackExpectation::new(
                    DashboardCacheKey::Candidates,
                    &[2],
                    inputs::InventoryFailure::SyncFailed,
                    ResearchReason::AccountSyncFailed,
                ),
                FallbackExpectation::new(
                    DashboardCacheKey::Holdings,
                    &[1, 2],
                    inputs::InventoryFailure::SyncPending,
                    ResearchReason::AccountSyncPending,
                ),
            ],
        )
        .await;
        let book_b = complete_book_for(&test_ports, 2, empty_portfolio(now), now).await;
        let app = mock_builder()
            .manage(test_ports)
            .build(mock_context(noop_assets()))
            .expect("시험 앱");
        let section_b = resolve_done_holdings(app.handle(), &store, &book_b).await;
        assert_eq!(section_b.status, ResearchStatus::Empty);
        assert_eq!(section_b.reason, Some(ResearchReason::NoHoldings));
    });
}

#[test]
fn candidates_preserve_comparison_rows_when_ai_fails() {
    let test_ports = ports();
    let now = test_ports.clock.now();
    let candidate_master = master_for("000660", "SK하이닉스", now);
    let candidate_symbol = candidate_master.row().symbol.clone();
    tauri::async_runtime::block_on(async {
        let store = MemoryDashboardStore::default();
        seed_candidate_news(&store, &candidate_master.row().instrument_id, now).await;
        let directory = InstrumentDirectory::default();
        directory.replace(std::slice::from_ref(&candidate_master));
        let board = FixedCandidateBoard {
            kr_symbols: vec![candidate_symbol.clone()],
            now,
        };
        let market = BrokerMarketTools::unconnected().with_market(Arc::new(board));
        let partial_book = make_partial_book(&test_ports, now).await;
        let order_inst =
            ResolvedOrderInstrument::reported_by_broker(candidate_symbol, KnownMarket::Kr)
                .expect("주문종목");
        test_ports
            .broker_read
            .script_stock_warnings()
            .push(Ok(StockWarnings::from_lookup_result(
                order_inst,
                Vec::new(),
                now,
            )));
        test_ports
            .ai_provider
            .script_run()
            .push(Err(InformationError::Unavailable(ResetTime::NotProvided)));
        let app = mock_builder()
            .manage(directory)
            .manage(market)
            .build(mock_context(noop_assets()))
            .expect("시험 앱");
        let (result, routes) = generate::generate_with_store(
            app.handle(),
            &test_ports,
            generate::GenerateRequest {
                database: Some(&store),
                key: DashboardCacheKey::Candidates,
                book: Some(&partial_book),
                now,
            },
        )
        .await;
        assert_eq!(result.status, ResearchStatus::Ready);
        assert_eq!(result.reason, None);
        assert!(result.as_of.is_some());
        assert!(!result.comparison_rows.is_empty());
        assert!(
            result
                .notices
                .contains(&ResearchNotice::AiSummaryUnavailable)
        );
        assert!(!result.notices.contains(&ResearchNotice::AiSummaryWithheld));
        assert!(result.notices.contains(&ResearchNotice::PartialAccountSync));
        assert_eq!(routes, Vec::new());
    });
}

#[test]
fn candidate_compose_without_comparison_rows_reports_ai_unavailable() {
    let test_ports = ports();
    let now = test_ports.clock.now();
    tauri::async_runtime::block_on(async {
        test_ports
            .ai_provider
            .script_run()
            .push(Err(InformationError::Unavailable(ResetTime::NotProvided)));
        let ai_only_failed = generate::compose(
            &test_ports,
            &DashboardSubject::Candidate(
                Symbol::try_new("000660").expect("종목"),
                DisplayInstrumentName::try_new("SK하이닉스").expect("이름"),
            ),
            &[BriefingSource {
                title: UntrustedText::try_new("기사 · SK하이닉스 수주").expect("근거"),
                url: None,
                origin: InformationSource::Web,
                observed_at: now,
            }],
            generate::DeterministicSupport::Plain,
            now,
        )
        .await;
        assert_eq!(ai_only_failed.status, ResearchStatus::Failed);
        assert_eq!(ai_only_failed.reason, Some(ResearchReason::AiUnavailable));
    });
}

#[test]
fn holdings_distinguishes_ai_unavailable_from_post_audit_withheld() {
    let test_ports = ports();
    let now = test_ports.clock.now();
    tauri::async_runtime::block_on(async {
        let partial_book = make_partial_book(&test_ports, now).await;
        let app = mock_builder()
            .build(mock_context(noop_assets()))
            .expect("시험 앱");
        test_ports
            .ai_provider
            .script_run()
            .push(Err(InformationError::Unavailable(ResetTime::NotProvided)));
        let (holdings_ai_fail, _) = generate::generate(
            app.handle(),
            &test_ports,
            DashboardCacheKey::Holdings,
            Some(&partial_book),
            now,
        )
        .await;
        assert_eq!(holdings_ai_fail.status, ResearchStatus::Ready);
        assert!(
            holdings_ai_fail
                .notices
                .contains(&ResearchNotice::AiSummaryUnavailable)
        );
        assert!(
            holdings_ai_fail
                .notices
                .contains(&ResearchNotice::PartialAccountSync)
        );
        test_ports
            .ai_provider
            .script_run()
            .push(Ok(ScriptedAiEventStream::from_events(vec![
                AiEvent::IsolationChecked(IsolationCheck::Passed),
                AiEvent::TextDelta(
                    UntrustedText::try_new("### 핵심\n\n확인되지 않은 수익률 999.9%입니다 [1].")
                        .expect("본문"),
                ),
            ])));
        let (holdings_withheld, _) = generate::generate(
            app.handle(),
            &test_ports,
            DashboardCacheKey::Holdings,
            Some(&partial_book),
            now,
        )
        .await;
        assert!(
            holdings_withheld
                .notices
                .contains(&ResearchNotice::AiSummaryWithheld)
        );
        assert!(
            !holdings_withheld
                .notices
                .contains(&ResearchNotice::AiSummaryUnavailable)
        );
    });
}

#[test]
fn economy_and_candidates_map_market_and_no_qualified_reasons() {
    let test_ports = ports();
    let now = test_ports.clock.now();
    let candidate_master = master_for("000660", "SK하이닉스", now);
    tauri::async_runtime::block_on(async {
        let store = MemoryDashboardStore::default();
        let partial_book = make_partial_book(&test_ports, now).await;
        let directory = InstrumentDirectory::default();
        directory.replace(std::slice::from_ref(&candidate_master));
        let empty_board = FixedCandidateBoard {
            kr_symbols: Vec::new(),
            now,
        };
        let app = mock_builder()
            .manage(directory)
            .manage(BrokerMarketTools::unconnected().with_market(Arc::new(empty_board)))
            .build(mock_context(noop_assets()))
            .expect("시험 앱");
        let (economy_failed, _) = generate::generate_with_store(
            app.handle(),
            &test_ports,
            generate::GenerateRequest {
                database: Some(&store),
                key: DashboardCacheKey::Economy,
                book: None,
                now,
            },
        )
        .await;
        assert_eq!(economy_failed.status, ResearchStatus::Failed);
        assert_eq!(
            economy_failed.reason,
            Some(ResearchReason::MarketDataUnavailable)
        );
        let (no_qualified, _) = generate::generate_with_store(
            app.handle(),
            &test_ports,
            generate::GenerateRequest {
                database: Some(&store),
                key: DashboardCacheKey::Candidates,
                book: Some(&partial_book),
                now,
            },
        )
        .await;
        assert_eq!(no_qualified.status, ResearchStatus::Empty);
        assert_eq!(
            no_qualified.reason,
            Some(ResearchReason::NoQualifiedCandidates)
        );
        assert!(
            no_qualified
                .notices
                .contains(&ResearchNotice::PartialAccountSync)
        );
    });
}

#[test]
fn zero_new_candidates_with_held_stock_in_directory_returns_no_qualified_candidates_empty() {
    let test_ports = ports();
    let now = test_ports.clock.now();
    let held_master = master_for("005930", "삼성전자", now);
    let candidate_master = master_for("000660", "SK하이닉스", now);
    tauri::async_runtime::block_on(async {
        let store = MemoryDashboardStore::default();
        let partial_book = make_partial_book(&test_ports, now).await;
        let directory = InstrumentDirectory::default();
        directory.replace(&[held_master, candidate_master]);
        let empty_board = FixedCandidateBoard {
            kr_symbols: Vec::new(),
            now,
        };
        let app = mock_builder()
            .manage(directory)
            .manage(BrokerMarketTools::unconnected().with_market(Arc::new(empty_board)))
            .build(mock_context(noop_assets()))
            .expect("시험 앱");
        let (no_qualified, routes) = generate::generate_with_store(
            app.handle(),
            &test_ports,
            generate::GenerateRequest {
                database: Some(&store),
                key: DashboardCacheKey::Candidates,
                book: Some(&partial_book),
                now,
            },
        )
        .await;
        assert_eq!(no_qualified.status, ResearchStatus::Empty);
        assert_eq!(
            no_qualified.reason,
            Some(ResearchReason::NoQualifiedCandidates)
        );
        assert!(no_qualified.comparison_rows.is_empty());
        assert_eq!(routes, Vec::new());
    });
}

#[test]
fn candidates_without_store_reports_storage_unavailable() {
    let test_ports = ports();
    let now = test_ports.clock.now();
    tauri::async_runtime::block_on(async {
        let partial_book = make_partial_book(&test_ports, now).await;
        let no_store_app = mock_builder()
            .manage(BrokerMarketTools::unconnected())
            .build(mock_context(noop_assets()))
            .expect("저장소 없음 앱");
        let (storage_failed, _) = generate::generate(
            no_store_app.handle(),
            &test_ports,
            DashboardCacheKey::Candidates,
            Some(&partial_book),
            now,
        )
        .await;
        assert_eq!(storage_failed.status, ResearchStatus::Failed);
        assert_eq!(
            storage_failed.reason,
            Some(ResearchReason::StorageUnavailable)
        );
    });
}
