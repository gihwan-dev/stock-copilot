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
