use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use application::{
    Clock, EventBus, PortError, QuoteObservation, StoredView, SystemFailure, SystemPort,
    SystemPortError, Watchlist, WatchlistRepository, WatchlistStoreOutcome,
};
use domain::{
    AccountId, AcquisitionPrice, AdjustmentBasis, BuyingPower, Candle, CandleObservation,
    CandlePeriod, CandleStatus, CandleTime, CommonShare, Currency, DisplayInstrumentName, Holding,
    HoldingObservation, InstrumentId, KoreanMasterDetail, LiquidationTrading, ListingStatus,
    MasterCode, MasterInstrument, MasterInstrumentRow, MasterSecurityType, Money, Nanosecond,
    NumericInput, NxtTrading, OffsetSeconds, Ohlcv, Portfolio, Price, PriceAdjustment, Quantity,
    Quote, QuoteInstrument, Symbol, SyncOutcome, SyncRecord, TimeInterval, Timestamp,
    TradingSuspension, UnixSeconds,
};
use testkit_ports::memory::{MemoryMarketDataRepository, MemoryPortfolioRepository, MemoryReply};

use super::{
    GetHoldingStopsRequest, HoldingStopsScope, UiHoldingStopStatus, UiHoldingStops,
    get_holding_stops, load_holding_stops, remember_bars, reused_bars,
};
use crate::holdings_link::InstrumentDirectory;
use crate::ipc::briefing::kst_iso;
use crate::ipc::error::IpcErrorKind;
use crate::ipc::instruments::{InstrumentMarket, InstrumentsIpcState, UiStopStanding};
use crate::ipc::state::{BoxFuture, LoadedSettings, ScreenBackend, ScreenState, SecretPresence};

const RECORDED_AT: i64 = 1_795_564_800;
const DAY: i64 = 86_400;
const KST_MIDNIGHT_TODAY: i64 = 1_795_532_400;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

fn now() -> Timestamp {
    at(RECORDED_AT.checked_add(3_600).expect("시각"))
}

fn number(text: &str) -> NumericInput {
    NumericInput::try_new(text).expect("숫자")
}

fn money(text: &str) -> Money {
    Money::parse(&number(text), Currency::Krw).expect("금액")
}

fn price(text: &str) -> Price {
    Price::parse(&number(text), Currency::Krw).expect("가격")
}

fn master(symbol: &str, id: &str, name: &str) -> MasterInstrument {
    MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new("KOSPI").expect("시장"),
        symbol: Symbol::try_new(symbol).expect("심볼"),
        instrument_id: InstrumentId::try_new(id).expect("ID"),
        name: DisplayInstrumentName::try_new(name).expect("이름"),
        security_type: MasterSecurityType::from_code(MasterCode::try_new("STOCK").expect("유형")),
        currency: Currency::Krw,
        listing_status: ListingStatus::Active,
        common_share: CommonShare::Common,
        korean_detail: Some(KoreanMasterDetail {
            liquidation: LiquidationTrading::Regular,
            krx: TradingSuspension::Clear,
            nxt: NxtTrading::Unsupported,
        }),
        observed_at: at(RECORDED_AT),
    })
    .expect("마스터")
}

fn samsung() -> MasterInstrument {
    master("005930", "inst-1", "삼성전자")
}

fn hynix() -> MasterInstrument {
    master("000660", "inst-2", "SK하이닉스")
}

fn directory() -> InstrumentDirectory {
    let names = InstrumentDirectory::default();
    names.replace(&[samsung(), hynix()]);
    names
}

fn adjusted(instrument: &QuoteInstrument, day: i64, last: Option<&str>) -> Candle {
    let start = KST_MIDNIGHT_TODAY
        .checked_sub(DAY.checked_mul(day).expect("일"))
        .expect("시각");
    Candle::try_new(
        instrument.instrument_id().clone(),
        CandleTime::try_new(at(start), CandlePeriod::Daily).expect("일봉"),
        PriceAdjustment::Adjusted(AdjustmentBasis::new(now())),
        Ohlcv::try_new(
            price(last.unwrap_or("70000")),
            price(last.unwrap_or("71000")),
            price(last.unwrap_or("69000")),
            price(last.unwrap_or("70000")),
            Quantity::parse(&number("100")).expect("거래량"),
        )
        .expect("OHLCV"),
        CandleObservation::new(now(), CandleStatus::Finalized),
    )
    .expect("봉")
}

#[derive(Clone, Copy)]
enum Bars {
    Days(i64),
    Refused,
}

struct StopMarket {
    bars: Bars,
    quoted: QuoteReply,
    fetched: AtomicUsize,
}

#[derive(Clone, Copy)]
enum QuoteReply {
    Priced,
    Refused,
}

fn port_refused() -> PortError {
    PortError::new(
        application::ReadEndpoint::Candles,
        application::HttpStatus::NotReceived,
        application::PortErrorKind::Unavailable {
            cause: application::UnavailableCause::ServerError,
            retry: application::RetryDelay::Unknown,
        },
    )
}

impl InstrumentMarket for StopMarket {
    fn quotes(
        &self,
        instruments: Vec<QuoteInstrument>,
    ) -> BoxFuture<'_, Result<Vec<QuoteObservation>, PortError>> {
        let replied = match self.quoted {
            QuoteReply::Refused => Err(port_refused()),
            QuoteReply::Priced => Ok(instruments
                .into_iter()
                .map(|instrument| QuoteObservation {
                    result: Ok(Quote::try_new(
                        instrument.symbol().clone(),
                        Currency::Krw,
                        Some(price("71400")),
                        None,
                        now(),
                    )
                    .expect("시세")),
                    instrument,
                })
                .collect()),
        };
        Box::pin(std::future::ready(replied))
    }

    fn daily(
        &self,
        _instrument: QuoteInstrument,
        _window: TimeInterval,
    ) -> BoxFuture<'_, Result<Vec<Candle>, PortError>> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }

    fn adjusted_daily(
        &self,
        instrument: QuoteInstrument,
        _window: TimeInterval,
    ) -> BoxFuture<'_, Result<Vec<Candle>, PortError>> {
        let _before = self.fetched.fetch_add(1, Ordering::SeqCst);
        let replied = match self.bars {
            Bars::Refused => Err(port_refused()),
            Bars::Days(days) => Ok((1..=days)
                .rev()
                .map(|day| adjusted(&instrument, day, None))
                .collect()),
        };
        Box::pin(std::future::ready(replied))
    }
}

struct EmptyWatchlist;

impl WatchlistRepository for EmptyWatchlist {
    fn load(&self) -> impl Future<Output = Result<Watchlist, SystemPortError>> + Send {
        std::future::ready(Ok(Watchlist::empty()))
    }

    fn store(
        &self,
        _previous: &Watchlist,
        _next: &Watchlist,
    ) -> impl Future<Output = Result<WatchlistStoreOutcome, SystemPortError>> + Send {
        std::future::ready(Ok(WatchlistStoreOutcome::Conflict))
    }
}

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        now()
    }
}

fn holding(found: &MasterInstrument, paid: &str) -> Holding {
    Holding::new(
        found.order_instrument().expect("종목"),
        Quantity::parse(&number("10")).expect("수량"),
        AcquisitionPrice::try_new(money(paid)).expect("평단"),
        HoldingObservation::new(Some(price("71400")), None, at(RECORDED_AT)),
    )
    .expect("보유")
}

fn portfolio(held: Vec<Holding>) -> Portfolio {
    Portfolio::new(
        held,
        BuyingPower::new(money("5000000"), at(RECORDED_AT)),
        BuyingPower::new(
            Money::parse(&number("0"), Currency::Usd).expect("달러"),
            at(RECORDED_AT),
        ),
    )
    .expect("포트폴리오")
}

struct HeldBackend {
    portfolios: MemoryPortfolioRepository,
    market: MemoryMarketDataRepository,
}

fn held_backend(stored: Option<Portfolio>) -> HeldBackend {
    let portfolios = MemoryPortfolioRepository::default();
    let market = MemoryMarketDataRepository::default();
    portfolios.script_latest().push(MemoryReply::Return(Ok(
        stored.map(|found| SyncRecord::new(at(RECORDED_AT), SyncOutcome::Complete(found)))
    )));
    market.script_fx_rate().push(MemoryReply::Return(Ok(None)));
    HeldBackend { portfolios, market }
}

fn refused<T: Send + 'static>() -> BoxFuture<'static, Result<T, SystemPortError>> {
    Box::pin(std::future::ready(Err(SystemPortError::new(
        SystemPort::Repository,
        SystemFailure::InvalidData,
    ))))
}

impl ScreenBackend for HeldBackend {
    fn load_settings(&self) -> BoxFuture<'_, Result<LoadedSettings, SystemPortError>> {
        Box::pin(std::future::ready(Ok(LoadedSettings {
            profile: None,
            risk_settings: None,
            toss_connected: SecretPresence::Configured,
            dart_key: SecretPresence::NotConfigured,
            fred_key: SecretPresence::NotConfigured,
            account_count: 1,
        })))
    }

    fn change_risk_settings(
        &self,
        _requested: domain::RiskSettings,
    ) -> BoxFuture<'_, Result<application::RiskSettingsChangeOutcome, SystemPortError>> {
        refused()
    }

    fn load_portfolio_view(
        &self,
    ) -> BoxFuture<'_, Result<StoredView<domain::PortfolioValuation>, SystemPortError>> {
        Box::pin(async move {
            application::GetPortfolioView::new(&self.portfolios, &self.market)
                .execute(&AccountId::new(413))
                .await
        })
    }

    fn load_allocation_view(
        &self,
    ) -> BoxFuture<'_, Result<StoredView<domain::Allocation>, SystemPortError>> {
        refused()
    }

    fn load_transactions(
        &self,
    ) -> BoxFuture<'_, Result<Option<SyncRecord<domain::SettledRowSet>>, SystemPortError>> {
        Box::pin(std::future::ready(Ok(None)))
    }

    fn update_profile(
        &self,
        _requested: application::InvestorProfileRequest,
    ) -> BoxFuture<'_, Result<application::RiskSettingsChangeOutcome, SystemPortError>> {
        refused()
    }
}

fn state_of(bars: Bars, quoted: QuoteReply) -> InstrumentsIpcState {
    counted_state(bars, quoted).1
}

fn counted_state(bars: Bars, quoted: QuoteReply) -> (Arc<StopMarket>, InstrumentsIpcState) {
    let market = Arc::new(StopMarket {
        bars,
        quoted,
        fetched: AtomicUsize::new(0),
    });
    let state = InstrumentsIpcState::new(
        Arc::<StopMarket>::clone(&market),
        Arc::new(EmptyWatchlist),
        Arc::new(FixedClock),
        Arc::new(EventBus::default()),
    );
    (market, state)
}

fn row_of<'a>(stops: &'a UiHoldingStops, symbol: &str) -> &'a super::UiHoldingStopRow {
    stops
        .rows
        .iter()
        .find(|row| row.symbol == symbol)
        .expect("행")
}

fn stops_of(bars: Bars, quoted: QuoteReply, held: Vec<Holding>) -> UiHoldingStops {
    let screen = ScreenState::new(Arc::new(held_backend(Some(portfolio(held)))));
    tauri::async_runtime::block_on(load_holding_stops(
        &state_of(bars, quoted),
        Some(&screen),
        &directory(),
    ))
    .expect("손절선 목록")
}

#[test]
fn every_held_row_carries_the_same_stop_line_the_detail_screen_shows() {
    let stops = stops_of(
        Bars::Days(20),
        QuoteReply::Priced,
        vec![holding(&samsung(), "65000"), holding(&hynix(), "65000")],
    );
    assert_eq!(stops.rows.len(), 2);
    for row in &stops.rows {
        assert_eq!(row.status, UiHoldingStopStatus::Ready);
        let stop = row.stop.as_ref().expect("손절선");
        assert_eq!(stop.line.amount, "64000");
        assert_eq!(stop.gap_rate, "10.36");
        assert_eq!(stop.standing, UiStopStanding::Holding);
    }
    let _samsung = row_of(&stops, "005930");
    let _hynix = row_of(&stops, "000660");
}

#[test]
fn a_holding_without_a_purchase_price_gets_no_stop_line() {
    let stops = stops_of(
        Bars::Days(20),
        QuoteReply::Priced,
        vec![holding(&samsung(), "0"), holding(&hynix(), "65000")],
    );
    assert_eq!(
        row_of(&stops, "005930").status,
        UiHoldingStopStatus::NoEntry
    );
    assert_eq!(row_of(&stops, "005930").stop, None);
    assert_eq!(row_of(&stops, "000660").status, UiHoldingStopStatus::Ready);
}

#[test]
fn unreadable_or_too_short_history_is_unavailable_instead_of_guessed() {
    for bars in [Bars::Days(14), Bars::Refused] {
        let stops = stops_of(bars, QuoteReply::Priced, vec![holding(&samsung(), "65000")]);
        assert_eq!(stops.rows[0].status, UiHoldingStopStatus::Unavailable);
        assert_eq!(stops.rows[0].stop, None);
    }
}

#[test]
fn a_failed_quote_falls_back_to_the_stored_holding_price() {
    let stops = stops_of(
        Bars::Days(20),
        QuoteReply::Refused,
        vec![holding(&samsung(), "65000")],
    );
    assert_eq!(stops.rows[0].status, UiHoldingStopStatus::Ready);
    assert_eq!(
        stops.rows[0]
            .stop
            .as_ref()
            .map(|stop| stop.gap_rate.as_str()),
        Some("10.36")
    );
    assert_eq!(
        stops.rows[0].stored_price_at,
        kst_iso(at(RECORDED_AT)),
        "저장가로 판정했으면 그 시점을 함께 보낸다"
    );
    assert!(stops.rows[0].stored_price_at.is_some());
    let live = stops_of(
        Bars::Days(20),
        QuoteReply::Priced,
        vec![holding(&samsung(), "65000")],
    );
    assert_eq!(live.rows[0].stored_price_at, None);
}

fn load_twice(state: &InstrumentsIpcState) {
    for _ in [0_i32, 1_i32] {
        let screen = ScreenState::new(Arc::new(held_backend(Some(portfolio(vec![
            holding(&samsung(), "65000"),
            holding(&hynix(), "65000"),
        ])))));
        let _stops =
            tauri::async_runtime::block_on(load_holding_stops(state, Some(&screen), &directory()))
                .expect("손절선 목록");
    }
}

#[test]
fn repeated_loads_reuse_recent_daily_bars_instead_of_fetching_every_holding_again() {
    let (market, state) = counted_state(Bars::Days(20), QuoteReply::Priced);
    load_twice(&state);
    assert_eq!(market.fetched.load(Ordering::SeqCst), 2);
    let (refused, failing) = counted_state(Bars::Refused, QuoteReply::Priced);
    load_twice(&failing);
    assert_eq!(
        refused.fetched.load(Ordering::SeqCst),
        4,
        "실패한 조회는 남기지 않고 다음에 다시 받는다"
    );
}

#[test]
fn reused_bars_expire_after_thirty_minutes() {
    let state = state_of(Bars::Days(20), QuoteReply::Priced);
    let symbol = Symbol::try_new("005930").expect("심볼");
    let fetched_at = at(RECORDED_AT);
    let reused_at = |offset: i64| {
        let now = at(RECORDED_AT.checked_add(offset).expect("시각"));
        tauri::async_runtime::block_on(reused_bars(&state, &symbol, now))
    };
    let _kept =
        tauri::async_runtime::block_on(remember_bars(&state, &symbol, fetched_at, Vec::new()));
    assert!(reused_at(1_800).is_some());
    assert!(reused_at(1_801).is_none());
    let other = Symbol::try_new("000660").expect("심볼");
    assert!(tauri::async_runtime::block_on(reused_bars(&state, &other, fetched_at)).is_none());
}

#[test]
fn no_stored_portfolio_is_reported_as_no_data() {
    let screen = ScreenState::new(Arc::new(held_backend(None)));
    let failed = tauri::async_runtime::block_on(load_holding_stops(
        &state_of(Bars::Days(20), QuoteReply::Priced),
        Some(&screen),
        &directory(),
    ))
    .expect_err("보유 없음");
    assert_eq!(failed.kind, IpcErrorKind::NoData);
}

#[test]
fn the_command_serializes_the_rows_for_the_screen() {
    let app = tauri::test::mock_builder()
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("mock app");
    let _state = tauri::Manager::manage(&app, state_of(Bars::Days(20), QuoteReply::Priced));
    let _screen = tauri::Manager::manage(
        &app,
        ScreenState::new(Arc::new(held_backend(Some(portfolio(vec![
            holding(&samsung(), "65000"),
            holding(&hynix(), "0"),
        ]))))),
    );
    let _names = tauri::Manager::manage(&app, directory());
    let stops = tauri::async_runtime::block_on(get_holding_stops(
        app.handle().clone(),
        GetHoldingStopsRequest {
            scope: HoldingStopsScope::Current,
        },
    ))
    .expect("손절선 목록");
    crate::ipc::tests::assert_response_snapshot("get_holding_stops", &stops);
    let _refused =
        serde_json::from_str::<GetHoldingStopsRequest>(r#"{"scope":"current","symbol":"005930"}"#)
            .expect_err("알 수 없는 필드");
}

mod resilience {
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
    use std::time::Duration;

    use application::{
        Clock, EventBus, HttpStatus, MissingData, PortError, PortErrorKind, QuoteObservation,
        ReadEndpoint, RetryDelay, UnavailableCause,
    };
    use domain::{Candle, Currency, Quote, QuoteInstrument, TimeInterval, Timestamp};

    use super::{
        EmptyWatchlist, RECORDED_AT, adjusted, at, directory, held_backend, holding, hynix, master,
        portfolio, price, row_of, samsung,
    };
    use crate::holdings_link::InstrumentDirectory;
    use crate::ipc::briefing::kst_iso;
    use crate::ipc::instruments::holding_stops::{
        STOP_BARS_MAX_CONCURRENCY, StopBudgets, UiHoldingStopStatus,
        UiHoldingStopUnavailableReason, load_holding_stops_with_budgets,
    };
    use crate::ipc::instruments::{InstrumentMarket, InstrumentsIpcState};
    use crate::ipc::state::{BoxFuture, ScreenState};

    struct SteppableClock {
        seconds: AtomicI64,
    }

    impl SteppableClock {
        fn new(start: i64) -> Self {
            Self {
                seconds: AtomicI64::new(start),
            }
        }

        fn advance_by(&self, delta: i64) {
            let _previous = self.seconds.fetch_add(delta, Ordering::SeqCst);
        }
    }

    impl Clock for SteppableClock {
        fn now(&self) -> Timestamp {
            at(self.seconds.load(Ordering::SeqCst))
        }
    }

    #[derive(Clone, Copy)]
    enum SymbolBehavior {
        ReadyAfter(Duration),
        Hang,
        Fail(PortError),
    }

    struct ScriptedMarket {
        quotes_delay: Option<Duration>,
        behaviors: std::sync::RwLock<BTreeMap<String, SymbolBehavior>>,
        calls: AtomicUsize,
        active: AtomicUsize,
        peak: AtomicUsize,
    }

    impl ScriptedMarket {
        fn new(quotes_delay: Option<Duration>, entries: Vec<(&str, SymbolBehavior)>) -> Self {
            let behaviors = entries
                .into_iter()
                .map(|(symbol, behavior)| (symbol.to_owned(), behavior))
                .collect();
            Self {
                quotes_delay,
                behaviors: std::sync::RwLock::new(behaviors),
                calls: AtomicUsize::new(0),
                active: AtomicUsize::new(0),
                peak: AtomicUsize::new(0),
            }
        }

        fn set_behavior(&self, symbol: &str, behavior: SymbolBehavior) {
            let mut guard = self.behaviors.write().expect("락");
            let _previous = guard.insert(symbol.to_owned(), behavior);
        }

        fn behavior(&self, symbol: &str) -> SymbolBehavior {
            let guard = self.behaviors.read().expect("락");
            guard
                .get(symbol)
                .copied()
                .unwrap_or(SymbolBehavior::ReadyAfter(Duration::ZERO))
        }
    }

    async fn reply_quotes(
        delay: Option<Duration>,
        instruments: Vec<QuoteInstrument>,
    ) -> Result<Vec<QuoteObservation>, PortError> {
        if let Some(wait) = delay {
            tokio::time::sleep(wait).await;
        }
        Ok(instruments
            .into_iter()
            .map(|instrument| QuoteObservation {
                result: Ok(Quote::try_new(
                    instrument.symbol().clone(),
                    Currency::Krw,
                    Some(price("71400")),
                    None,
                    at(RECORDED_AT.saturating_add(3_600)),
                )
                .expect("시세")),
                instrument,
            })
            .collect())
    }

    async fn run_behavior(
        instrument: QuoteInstrument,
        behavior: SymbolBehavior,
    ) -> Result<Vec<Candle>, PortError> {
        match behavior {
            SymbolBehavior::ReadyAfter(wait) => {
                if !wait.is_zero() {
                    tokio::time::sleep(wait).await;
                }
                Ok((1..=20)
                    .rev()
                    .map(|day| adjusted(&instrument, day, None))
                    .collect())
            }
            SymbolBehavior::Hang => {
                tokio::time::sleep(Duration::from_secs(30)).await;
                Ok(Vec::new())
            }
            SymbolBehavior::Fail(failure) => Err(failure),
        }
    }

    impl InstrumentMarket for ScriptedMarket {
        fn quotes(
            &self,
            instruments: Vec<QuoteInstrument>,
        ) -> BoxFuture<'_, Result<Vec<QuoteObservation>, PortError>> {
            Box::pin(reply_quotes(self.quotes_delay, instruments))
        }

        fn daily(
            &self,
            _instrument: QuoteInstrument,
            _window: TimeInterval,
        ) -> BoxFuture<'_, Result<Vec<Candle>, PortError>> {
            Box::pin(std::future::ready(Ok(Vec::new())))
        }

        fn adjusted_daily(
            &self,
            instrument: QuoteInstrument,
            _window: TimeInterval,
        ) -> BoxFuture<'_, Result<Vec<Candle>, PortError>> {
            let _previous = self.calls.fetch_add(1, Ordering::SeqCst);
            let behavior = self.behavior(instrument.symbol().as_str());
            Box::pin(async move {
                let current = self.active.fetch_add(1, Ordering::SeqCst).saturating_add(1);
                let _peak = self.peak.fetch_max(current, Ordering::SeqCst);
                let reply = run_behavior(instrument, behavior).await;
                let _after = self.active.fetch_sub(1, Ordering::SeqCst);
                reply
            })
        }
    }

    fn rate_limited() -> PortError {
        PortError::new(
            ReadEndpoint::Candles,
            HttpStatus::RateLimited,
            PortErrorKind::Unavailable {
                cause: UnavailableCause::RateLimited,
                retry: RetryDelay::Unknown,
            },
        )
    }

    fn unsupported_stock() -> PortError {
        PortError::new(
            ReadEndpoint::Candles,
            HttpStatus::NotFound,
            PortErrorKind::NotFound(MissingData::Stock),
        )
    }

    fn state_with(market: Arc<ScriptedMarket>, clock: Arc<SteppableClock>) -> InstrumentsIpcState {
        InstrumentsIpcState::new(
            market,
            Arc::new(EmptyWatchlist),
            clock,
            Arc::new(EventBus::default()),
        )
    }

    #[test]
    fn slow_or_timed_out_holding_leaves_completed_holdings_ready() {
        let market = Arc::new(ScriptedMarket::new(
            None,
            vec![
                (
                    "005930",
                    SymbolBehavior::ReadyAfter(Duration::from_millis(5)),
                ),
                ("000660", SymbolBehavior::Hang),
            ],
        ));
        let clock = Arc::new(SteppableClock::new(RECORDED_AT.saturating_add(3_600)));
        let state = state_with(Arc::clone(&market), clock);
        let screen = ScreenState::new(Arc::new(held_backend(Some(portfolio(vec![
            holding(&samsung(), "65000"),
            holding(&hynix(), "65000"),
        ])))));
        let budgets = StopBudgets {
            quotes: Duration::from_millis(200),
            bars: Duration::from_millis(120),
            per_symbol: Duration::from_millis(80),
        };
        let stops = tauri::async_runtime::block_on(load_holding_stops_with_budgets(
            &state,
            Some(&screen),
            &directory(),
            budgets,
        ))
        .expect("부분 손절선");
        assert_eq!(row_of(&stops, "005930").status, UiHoldingStopStatus::Ready);
        assert_eq!(row_of(&stops, "005930").unavailable_reason, None);
        assert_eq!(
            row_of(&stops, "000660").status,
            UiHoldingStopStatus::Unavailable
        );
        assert_eq!(
            row_of(&stops, "000660").unavailable_reason,
            Some(UiHoldingStopUnavailableReason::Delayed)
        );
    }

    #[test]
    fn slow_quotes_fall_back_to_stored_price_within_budget() {
        let market = Arc::new(ScriptedMarket::new(
            Some(Duration::from_secs(30)),
            vec![("005930", SymbolBehavior::ReadyAfter(Duration::ZERO))],
        ));
        let clock = Arc::new(SteppableClock::new(RECORDED_AT.saturating_add(3_600)));
        let state = state_with(market, clock);
        let screen = ScreenState::new(Arc::new(held_backend(Some(portfolio(vec![holding(
            &samsung(),
            "65000",
        )])))));
        let budgets = StopBudgets {
            quotes: Duration::from_millis(40),
            bars: Duration::from_millis(200),
            per_symbol: Duration::from_millis(150),
        };
        let stops = tauri::async_runtime::block_on(load_holding_stops_with_budgets(
            &state,
            Some(&screen),
            &directory(),
            budgets,
        ))
        .expect("저장가 폴백");
        let row = row_of(&stops, "005930");
        assert_eq!(row.status, UiHoldingStopStatus::Ready);
        assert_eq!(row.stored_price_at, kst_iso(at(RECORDED_AT)));
    }

    #[test]
    fn bar_fetches_run_with_bounded_concurrency() {
        let masters = [
            master("005930", "inst-1", "종목1"),
            master("000660", "inst-2", "종목2"),
            master("035420", "inst-3", "종목3"),
            master("051910", "inst-4", "종목4"),
            master("005380", "inst-5", "종목5"),
            master("000270", "inst-6", "종목6"),
        ];
        let names = InstrumentDirectory::default();
        names.replace(&masters);
        let market = Arc::new(ScriptedMarket::new(
            None,
            masters
                .iter()
                .map(|item| {
                    (
                        item.row().symbol.as_str(),
                        SymbolBehavior::ReadyAfter(Duration::from_millis(40)),
                    )
                })
                .collect(),
        ));
        let clock = Arc::new(SteppableClock::new(RECORDED_AT.saturating_add(3_600)));
        let state = state_with(Arc::clone(&market), clock);
        let held = masters.iter().map(|item| holding(item, "65000")).collect();
        let screen = ScreenState::new(Arc::new(held_backend(Some(portfolio(held)))));
        let budgets = StopBudgets {
            quotes: Duration::from_millis(200),
            bars: Duration::from_secs(2),
            per_symbol: Duration::from_secs(1),
        };
        let stops = tauri::async_runtime::block_on(load_holding_stops_with_budgets(
            &state,
            Some(&screen),
            &names,
            budgets,
        ))
        .expect("병렬 조회");
        assert_eq!(stops.rows.len(), 6);
        for row in &stops.rows {
            assert_eq!(row.status, UiHoldingStopStatus::Ready);
        }
        let peak = market.peak.load(Ordering::SeqCst);
        assert!(peak > 1, "병렬 실행되어야 한다: peak={peak}");
        assert!(
            peak <= STOP_BARS_MAX_CONCURRENCY,
            "동시성 상한을 넘지 않아야 한다: peak={peak}"
        );
    }

    fn assert_unavailable(
        stops: &crate::ipc::instruments::UiHoldingStops,
        symbol: &str,
        reason: UiHoldingStopUnavailableReason,
    ) {
        let entry = row_of(stops, symbol);
        assert_eq!(entry.status, UiHoldingStopStatus::Unavailable);
        assert_eq!(entry.unavailable_reason, Some(reason));
    }

    #[test]
    fn rate_limited_and_unsupported_failures_cool_down_for_sixty_seconds_then_retry() {
        let market = Arc::new(ScriptedMarket::new(
            None,
            vec![
                ("005930", SymbolBehavior::Fail(rate_limited())),
                ("000660", SymbolBehavior::Fail(unsupported_stock())),
            ],
        ));
        let clock = Arc::new(SteppableClock::new(RECORDED_AT.saturating_add(3_600)));
        let state = state_with(Arc::clone(&market), Arc::clone(&clock));
        let load = || {
            let screen = ScreenState::new(Arc::new(held_backend(Some(portfolio(vec![
                holding(&samsung(), "65000"),
                holding(&hynix(), "65000"),
            ])))));
            tauri::async_runtime::block_on(load_holding_stops_with_budgets(
                &state,
                Some(&screen),
                &directory(),
                StopBudgets::DEFAULT,
            ))
            .expect("조회")
        };
        let first = load();
        assert_unavailable(&first, "005930", UiHoldingStopUnavailableReason::Delayed);
        assert_unavailable(
            &first,
            "000660",
            UiHoldingStopUnavailableReason::Uncomputable,
        );
        assert_eq!(market.calls.load(Ordering::SeqCst), 2);

        clock.advance_by(60);
        let cooled = load();
        assert_unavailable(&cooled, "005930", UiHoldingStopUnavailableReason::Delayed);
        assert_unavailable(
            &cooled,
            "000660",
            UiHoldingStopUnavailableReason::Uncomputable,
        );
        assert_eq!(market.calls.load(Ordering::SeqCst), 2);

        market.set_behavior("005930", SymbolBehavior::ReadyAfter(Duration::ZERO));
        clock.advance_by(1);
        let recovered = load();
        assert_eq!(market.calls.load(Ordering::SeqCst), 4);
        assert_eq!(
            row_of(&recovered, "005930").status,
            UiHoldingStopStatus::Ready
        );
        assert_eq!(row_of(&recovered, "005930").unavailable_reason, None);
        assert_unavailable(
            &recovered,
            "000660",
            UiHoldingStopUnavailableReason::Uncomputable,
        );
    }

    #[test]
    fn a_timed_out_bar_fetch_cools_down_instead_of_refetching_on_every_tick() {
        let market = Arc::new(ScriptedMarket::new(
            None,
            vec![("000660", SymbolBehavior::Hang)],
        ));
        let clock = Arc::new(SteppableClock::new(RECORDED_AT.saturating_add(3_600)));
        let state = state_with(Arc::clone(&market), Arc::clone(&clock));
        let budgets = StopBudgets {
            quotes: Duration::from_millis(200),
            bars: Duration::from_millis(400),
            per_symbol: Duration::from_millis(40),
        };
        let load = || {
            let screen = ScreenState::new(Arc::new(held_backend(Some(portfolio(vec![
                holding(&samsung(), "65000"),
                holding(&hynix(), "65000"),
            ])))));
            tauri::async_runtime::block_on(load_holding_stops_with_budgets(
                &state,
                Some(&screen),
                &directory(),
                budgets,
            ))
            .expect("조회")
        };
        let first = load();
        assert_unavailable(&first, "000660", UiHoldingStopUnavailableReason::Delayed);
        assert_eq!(market.calls.load(Ordering::SeqCst), 2);

        for _tick in 0_u8..10_u8 {
            let repeated = load();
            assert_unavailable(&repeated, "000660", UiHoldingStopUnavailableReason::Delayed);
        }
        assert_eq!(market.calls.load(Ordering::SeqCst), 2);

        market.set_behavior("000660", SymbolBehavior::ReadyAfter(Duration::ZERO));
        clock.advance_by(61);
        let recovered = load();
        assert_eq!(market.calls.load(Ordering::SeqCst), 3);
        assert_eq!(
            row_of(&recovered, "000660").status,
            UiHoldingStopStatus::Ready
        );
    }

    #[test]
    fn a_total_budget_timeout_cools_down_the_abandoned_symbols() {
        let market = Arc::new(ScriptedMarket::new(
            None,
            vec![("000660", SymbolBehavior::Hang)],
        ));
        let clock = Arc::new(SteppableClock::new(RECORDED_AT.saturating_add(3_600)));
        let state = state_with(Arc::clone(&market), Arc::clone(&clock));
        let budgets = StopBudgets {
            quotes: Duration::from_millis(200),
            bars: Duration::from_millis(40),
            per_symbol: Duration::from_secs(2),
        };
        let load = || {
            let screen = ScreenState::new(Arc::new(held_backend(Some(portfolio(vec![holding(
                &hynix(),
                "65000",
            )])))));
            tauri::async_runtime::block_on(load_holding_stops_with_budgets(
                &state,
                Some(&screen),
                &directory(),
                budgets,
            ))
            .expect("조회")
        };
        let first = load();
        assert_unavailable(&first, "000660", UiHoldingStopUnavailableReason::Delayed);
        let _second = load();
        assert_eq!(market.calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn unlisted_and_short_history_are_uncomputable_while_missing_quote_or_bar_error_is_delayed() {
        let unlisted = master("009990", "inst-unlisted", "비상장종목");
        let no_price_stock = master("051910", "inst-noprice", "시세지연주");
        let names = InstrumentDirectory::default();
        names.replace(&[samsung(), no_price_stock.clone()]);

        let market = Arc::new(ScriptedMarket::new(
            Some(Duration::from_secs(30)),
            vec![
                ("005930", SymbolBehavior::Fail(rate_limited())),
                ("051910", SymbolBehavior::ReadyAfter(Duration::ZERO)),
            ],
        ));
        let clock = Arc::new(SteppableClock::new(RECORDED_AT.saturating_add(3_600)));
        let state = state_with(Arc::clone(&market), clock);

        let no_price_holding = domain::Holding::new(
            no_price_stock.order_instrument().expect("종목"),
            domain::Quantity::parse(&super::number("10")).expect("수량"),
            domain::AcquisitionPrice::try_new(super::money("65000")).expect("평단"),
            domain::HoldingObservation::new(None, None, at(RECORDED_AT)),
        )
        .expect("보유");

        let screen = ScreenState::new(Arc::new(held_backend(Some(portfolio(vec![
            holding(&unlisted, "65000"),
            holding(&samsung(), "65000"),
            no_price_holding,
        ])))));
        let budgets = StopBudgets {
            quotes: Duration::from_millis(20),
            bars: Duration::from_millis(200),
            per_symbol: Duration::from_millis(150),
        };
        let stops = tauri::async_runtime::block_on(load_holding_stops_with_budgets(
            &state,
            Some(&screen),
            &names,
            budgets,
        ))
        .expect("조회");

        assert_unavailable(
            &stops,
            "009990",
            UiHoldingStopUnavailableReason::Uncomputable,
        );
        assert_unavailable(&stops, "005930", UiHoldingStopUnavailableReason::Delayed);
        assert_unavailable(&stops, "051910", UiHoldingStopUnavailableReason::Delayed);
    }

    #[test]
    fn short_history_is_uncomputable_while_refused_bars_are_delayed() {
        let short_stops = super::stops_of(
            super::Bars::Days(14),
            super::QuoteReply::Priced,
            vec![holding(&samsung(), "65000")],
        );
        assert_unavailable(
            &short_stops,
            "005930",
            UiHoldingStopUnavailableReason::Uncomputable,
        );
        let refused_stops = super::stops_of(
            super::Bars::Refused,
            super::QuoteReply::Priced,
            vec![holding(&samsung(), "65000")],
        );
        assert_unavailable(
            &refused_stops,
            "005930",
            UiHoldingStopUnavailableReason::Delayed,
        );
    }
}

mod cache_and_budget {
    use std::collections::{BTreeMap, VecDeque};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
    use std::time::Duration;

    use application::{
        Clock, EventBus, HttpStatus, PortError, PortErrorKind, QuoteObservation, ReadEndpoint,
        RetryDelay, UnavailableCause,
    };
    use domain::{
        Candle, Currency, MasterInstrument, Quote, QuoteInstrument, Symbol, TimeInterval, Timestamp,
    };
    use tokio::sync::{Barrier, Notify};

    use super::{
        EmptyWatchlist, RECORDED_AT, adjusted, at, directory, held_backend, holding, master,
        portfolio, price, row_of, samsung,
    };
    use crate::holdings_link::InstrumentDirectory;
    use crate::ipc::instruments::holding_stops::{
        CachedBarLookup, StopBudgets, UiHoldingStopStatus, UiHoldingStopUnavailableReason,
        load_holding_stops_with_budgets, lookup_bars, remember_bars, remember_cooldown,
        reused_bars,
    };
    use crate::ipc::instruments::{BarFailure, InstrumentMarket, InstrumentsIpcState};
    use crate::ipc::state::{BoxFuture, ScreenState};

    struct BudgetClock {
        seconds: AtomicI64,
    }

    impl BudgetClock {
        fn new(start: i64) -> Self {
            Self {
                seconds: AtomicI64::new(start),
            }
        }

        fn advance_by(&self, delta: i64) {
            let _previous = self.seconds.fetch_add(delta, Ordering::SeqCst);
        }
    }

    impl Clock for BudgetClock {
        fn now(&self) -> Timestamp {
            at(self.seconds.load(Ordering::SeqCst))
        }
    }

    #[derive(Clone)]
    enum FetchReply {
        ReadyImmediately,
        ReadyAfterBarrier(Arc<Barrier>),
        ReadyAfterNotify(Arc<Notify>),
        Hang,
        FailAfterBarrierAndWait(Arc<Barrier>, Duration, PortError),
    }

    enum FetchCompletion {
        Pending,
        Finished,
    }

    struct ActiveGuard<'a> {
        active: &'a AtomicUsize,
        aborted: &'a AtomicUsize,
        completion: FetchCompletion,
    }

    impl Drop for ActiveGuard<'_> {
        fn drop(&mut self) {
            let _after = self.active.fetch_sub(1, Ordering::SeqCst);
            match self.completion {
                FetchCompletion::Pending => {
                    let _aborted = self.aborted.fetch_add(1, Ordering::SeqCst);
                }
                FetchCompletion::Finished => {}
            }
        }
    }

    struct BudgetMarket {
        replies: std::sync::RwLock<BTreeMap<String, FetchReply>>,
        queued: std::sync::RwLock<BTreeMap<String, VecDeque<FetchReply>>>,
        saturated_at: Option<(usize, Arc<Notify>)>,
        calls: AtomicUsize,
        active: AtomicUsize,
        aborted: AtomicUsize,
    }

    impl BudgetMarket {
        fn new(entries: Vec<(&str, FetchReply)>) -> Self {
            let replies = entries
                .into_iter()
                .map(|(symbol, reply)| (symbol.to_owned(), reply))
                .collect();
            Self {
                replies: std::sync::RwLock::new(replies),
                queued: std::sync::RwLock::new(BTreeMap::new()),
                saturated_at: None,
                calls: AtomicUsize::new(0),
                active: AtomicUsize::new(0),
                aborted: AtomicUsize::new(0),
            }
        }

        fn with_saturation_signal(mut self, target: usize, notify: Arc<Notify>) -> Self {
            self.saturated_at = Some((target, notify));
            self
        }

        fn enqueue(&self, symbol: &str, sequence: Vec<FetchReply>) {
            let mut guard = self.queued.write().expect("락");
            let _previous = guard.insert(symbol.to_owned(), VecDeque::from(sequence));
        }

        fn notify_if_saturated(&self, current: usize) {
            if let Some((target, signal)) = &self.saturated_at
                && current == *target
            {
                signal.notify_one();
            }
        }

        fn next_reply(&self, symbol: &str) -> FetchReply {
            let popped = self
                .queued
                .write()
                .expect("락")
                .get_mut(symbol)
                .and_then(VecDeque::pop_front);
            if let Some(next) = popped {
                return next;
            }
            let guard = self.replies.read().expect("락");
            guard
                .get(symbol)
                .cloned()
                .unwrap_or(FetchReply::ReadyImmediately)
        }
    }

    fn twenty_bars(instrument: &QuoteInstrument) -> Vec<Candle> {
        (1..=20)
            .rev()
            .map(|day| adjusted(instrument, day, None))
            .collect()
    }

    async fn execute_reply(
        instrument: QuoteInstrument,
        reply: FetchReply,
    ) -> Result<Vec<Candle>, PortError> {
        match reply {
            FetchReply::ReadyImmediately => Ok(twenty_bars(&instrument)),
            FetchReply::ReadyAfterBarrier(barrier) => {
                let _wait = barrier.wait().await;
                Ok(twenty_bars(&instrument))
            }
            FetchReply::ReadyAfterNotify(release) => {
                release.notified().await;
                Ok(twenty_bars(&instrument))
            }
            FetchReply::Hang => {
                tokio::time::sleep(Duration::from_secs(30)).await;
                Ok(Vec::new())
            }
            FetchReply::FailAfterBarrierAndWait(barrier, wait, failure) => {
                let _wait = barrier.wait().await;
                tokio::time::sleep(wait).await;
                Err(failure)
            }
        }
    }

    impl InstrumentMarket for BudgetMarket {
        fn quotes(
            &self,
            instruments: Vec<QuoteInstrument>,
        ) -> BoxFuture<'_, Result<Vec<QuoteObservation>, PortError>> {
            let observations = instruments
                .into_iter()
                .map(|instrument| QuoteObservation {
                    result: Ok(Quote::try_new(
                        instrument.symbol().clone(),
                        Currency::Krw,
                        Some(price("71400")),
                        None,
                        at(RECORDED_AT.saturating_add(3_600)),
                    )
                    .expect("시세")),
                    instrument,
                })
                .collect();
            Box::pin(std::future::ready(Ok(observations)))
        }

        fn daily(
            &self,
            _instrument: QuoteInstrument,
            _window: TimeInterval,
        ) -> BoxFuture<'_, Result<Vec<Candle>, PortError>> {
            Box::pin(std::future::ready(Ok(Vec::new())))
        }

        fn adjusted_daily(
            &self,
            instrument: QuoteInstrument,
            _window: TimeInterval,
        ) -> BoxFuture<'_, Result<Vec<Candle>, PortError>> {
            let _previous = self.calls.fetch_add(1, Ordering::SeqCst);
            let reply = self.next_reply(instrument.symbol().as_str());
            Box::pin(async move {
                let current = self.active.fetch_add(1, Ordering::SeqCst).saturating_add(1);
                self.notify_if_saturated(current);
                let mut guard = ActiveGuard {
                    active: &self.active,
                    aborted: &self.aborted,
                    completion: FetchCompletion::Pending,
                };
                let outcome = execute_reply(instrument, reply).await;
                guard.completion = FetchCompletion::Finished;
                outcome
            })
        }
    }

    fn rate_limited() -> PortError {
        PortError::new(
            ReadEndpoint::Candles,
            HttpStatus::RateLimited,
            PortErrorKind::Unavailable {
                cause: UnavailableCause::RateLimited,
                retry: RetryDelay::Unknown,
            },
        )
    }

    fn state_with(market: Arc<BudgetMarket>, clock: Arc<BudgetClock>) -> InstrumentsIpcState {
        InstrumentsIpcState::new(
            market,
            Arc::new(EmptyWatchlist),
            clock,
            Arc::new(EventBus::default()),
        )
    }

    fn six_masters() -> [MasterInstrument; 6] {
        [
            master("005930", "inst-1", "종목1"),
            master("000660", "inst-2", "종목2"),
            master("035420", "inst-3", "종목3"),
            master("051910", "inst-4", "종목4"),
            master("005380", "inst-5", "종목5"),
            master("000270", "inst-6", "종목6"),
        ]
    }

    async fn preload_on_saturation(
        state: &InstrumentsIpcState,
        clock: &BudgetClock,
        masters: &[MasterInstrument],
        saturated: &Notify,
        release: &Notify,
    ) {
        saturated.notified().await;
        clock.advance_by(100);
        for item in masters {
            let quote = item.quote_instrument().expect("시세 종목");
            let _kept =
                remember_bars(state, quote.symbol(), clock.now(), twenty_bars(&quote)).await;
        }
        release.notify_waiters();
    }

    #[test]
    fn remember_cooldown_preserves_unexpired_ready_cache_and_replaces_expired_ready() {
        let market = Arc::new(BudgetMarket::new(Vec::new()));
        let clock = Arc::new(BudgetClock::new(RECORDED_AT.saturating_add(3_600)));
        let state = state_with(market, clock);
        let symbol = Symbol::try_new("005930").expect("심볼");
        let fetched_at = at(RECORDED_AT);
        let quote = samsung().quote_instrument().expect("시세 종목");
        let bars = vec![adjusted(&quote, 1, None)];

        tauri::async_runtime::block_on(async {
            let _kept = remember_bars(&state, &symbol, fetched_at, bars).await;
            let within_ttl = at(RECORDED_AT.saturating_add(10));
            remember_cooldown(&state, &symbol, within_ttl, BarFailure::Delayed).await;
            assert!(reused_bars(&state, &symbol, within_ttl).await.is_some());

            let at_ttl_boundary = at(RECORDED_AT.saturating_add(1_800));
            remember_cooldown(&state, &symbol, at_ttl_boundary, BarFailure::Delayed).await;
            assert!(
                reused_bars(&state, &symbol, at_ttl_boundary)
                    .await
                    .is_some()
            );

            let expired_at = at(RECORDED_AT.saturating_add(1_801));
            remember_cooldown(&state, &symbol, expired_at, BarFailure::Delayed).await;
            assert!(reused_bars(&state, &symbol, expired_at).await.is_none());
            match lookup_bars(&state, &symbol, expired_at).await {
                CachedBarLookup::CoolingDown(BarFailure::Delayed) => {}
                CachedBarLookup::CoolingDown(BarFailure::Uncomputable)
                | CachedBarLookup::Ready(_)
                | CachedBarLookup::Miss => {
                    panic!("만료된 Ready 이후에는 Cooldown이 저장되어야 한다");
                }
            }
        });
    }

    #[test]
    fn concurrent_late_failure_does_not_overwrite_ready_cache() {
        let both_fetching = Arc::new(Notify::new());
        let ready = Arc::new(Barrier::new(2));
        let fail = Arc::new(Barrier::new(2));
        let market = Arc::new(
            BudgetMarket::new(Vec::new()).with_saturation_signal(2, Arc::clone(&both_fetching)),
        );
        market.enqueue(
            "005930",
            vec![
                FetchReply::ReadyAfterBarrier(Arc::clone(&ready)),
                FetchReply::FailAfterBarrierAndWait(
                    Arc::clone(&fail),
                    Duration::ZERO,
                    rate_limited(),
                ),
            ],
        );
        let clock = Arc::new(BudgetClock::new(RECORDED_AT.saturating_add(3_600)));
        let state = state_with(Arc::clone(&market), clock);
        let make_screen = || {
            ScreenState::new(Arc::new(held_backend(Some(portfolio(vec![holding(
                &samsung(),
                "65000",
            )])))))
        };
        let names = directory();
        let load = async || {
            let screen = make_screen();
            let result = load_holding_stops_with_budgets(
                &state,
                Some(&screen),
                &names,
                StopBudgets::DEFAULT,
            )
            .await
            .expect("조회");
            if row_of(&result, "005930").status == UiHoldingStopStatus::Ready {
                let _release = fail.wait().await;
            }
            result
        };
        let (first, second, third) = tauri::async_runtime::block_on(async {
            let (one, two, ()) = tokio::join!(load(), load(), async {
                both_fetching.notified().await;
                let _release = ready.wait().await;
            });
            let screen = make_screen();
            let budgets = StopBudgets::DEFAULT;
            let three =
                load_holding_stops_with_budgets(&state, Some(&screen), &names, budgets).await;
            (one, two, three.expect("캐시 재사용"))
        });
        let statuses = [
            row_of(&first, "005930").status,
            row_of(&second, "005930").status,
        ];
        assert!(statuses.contains(&UiHoldingStopStatus::Ready));
        assert!(statuses.contains(&UiHoldingStopStatus::Unavailable));
        assert_eq!(row_of(&third, "005930").status, UiHoldingStopStatus::Ready);
        assert_eq!(market.calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn queued_fetch_reuses_bars_cached_while_waiting_and_timestamps_on_completion() {
        let masters = six_masters();
        let names = InstrumentDirectory::default();
        names.replace(&masters);
        let first_five = &masters[..5];
        let saturated = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let entries = first_five
            .iter()
            .map(|item| {
                (
                    item.row().symbol.as_str(),
                    FetchReply::ReadyAfterNotify(Arc::clone(&release)),
                )
            })
            .collect();
        let market =
            Arc::new(BudgetMarket::new(entries).with_saturation_signal(4, Arc::clone(&saturated)));
        let start = RECORDED_AT.saturating_add(3_600);
        let clock = Arc::new(BudgetClock::new(start));
        let state = state_with(Arc::clone(&market), Arc::clone(&clock));
        let held = first_five
            .iter()
            .map(|item| holding(item, "65000"))
            .collect();
        let screen = ScreenState::new(Arc::new(held_backend(Some(portfolio(held)))));
        let stops = tauri::async_runtime::block_on(async {
            let (loaded, ()) = tokio::join!(
                load_holding_stops_with_budgets(
                    &state,
                    Some(&screen),
                    &names,
                    StopBudgets::DEFAULT,
                ),
                preload_on_saturation(&state, &clock, first_five, &saturated, &release),
            );
            loaded.expect("대기 재사용")
        });
        for item in first_five {
            assert_eq!(
                row_of(&stops, item.row().symbol.as_str()).status,
                UiHoldingStopStatus::Ready
            );
        }
        assert_eq!(market.calls.load(Ordering::SeqCst), 4);
        let after_start_ttl = at(start.saturating_add(1_850));
        for item in first_five {
            let cached = tauri::async_runtime::block_on(reused_bars(
                &state,
                &item.row().symbol,
                after_start_ttl,
            ));
            assert!(
                cached.is_some(),
                "완료 시점 시각으로 캐시되어 시작 기준 TTL 이후에도 유효해야 한다"
            );
        }
    }

    async fn wait_until_inactive(market: &BudgetMarket) {
        for _ in 0_u8..50_u8 {
            if market.active.load(Ordering::SeqCst) == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    #[test]
    fn total_bars_budget_timeout_aborts_remaining_fetches_and_keeps_completed_ready() {
        let masters = six_masters();
        let names = InstrumentDirectory::default();
        names.replace(&masters);
        let market = Arc::new(BudgetMarket::new(vec![
            ("005930", FetchReply::ReadyImmediately),
            ("000660", FetchReply::ReadyImmediately),
            ("035420", FetchReply::ReadyImmediately),
            ("051910", FetchReply::ReadyImmediately),
            ("005380", FetchReply::Hang),
            ("000270", FetchReply::Hang),
        ]));
        let clock = Arc::new(BudgetClock::new(RECORDED_AT.saturating_add(3_600)));
        let state = state_with(Arc::clone(&market), clock);
        let held = masters.iter().map(|item| holding(item, "65000")).collect();
        let screen = ScreenState::new(Arc::new(held_backend(Some(portfolio(held)))));
        let budgets = StopBudgets {
            quotes: Duration::from_millis(300),
            bars: Duration::from_millis(80),
            per_symbol: Duration::from_secs(2),
        };
        let stops = tauri::async_runtime::block_on(async {
            let loaded = load_holding_stops_with_budgets(&state, Some(&screen), &names, budgets)
                .await
                .expect("전체 예산 타임아웃");
            wait_until_inactive(&market).await;
            loaded
        });
        for symbol in ["005930", "000660", "035420", "051910"] {
            assert_eq!(row_of(&stops, symbol).status, UiHoldingStopStatus::Ready);
        }
        for symbol in ["005380", "000270"] {
            assert_eq!(
                row_of(&stops, symbol).status,
                UiHoldingStopStatus::Unavailable
            );
            assert_eq!(
                row_of(&stops, symbol).unavailable_reason,
                Some(UiHoldingStopUnavailableReason::Delayed)
            );
        }
        assert_eq!(market.aborted.load(Ordering::SeqCst), 2);
        assert_eq!(market.active.load(Ordering::SeqCst), 0);
    }
}
