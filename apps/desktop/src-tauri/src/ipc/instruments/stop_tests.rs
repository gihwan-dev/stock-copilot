use std::future::Future;
use std::sync::{Arc, RwLock};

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
    InstrumentMarket, InstrumentRequest, InstrumentsIpcState, UiStopStanding,
    get_instrument_detail, load_instrument_detail,
};
use crate::holdings_link::InstrumentDirectory;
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

fn samsung() -> MasterInstrument {
    MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new("KOSPI").expect("시장"),
        symbol: Symbol::try_new("005930").expect("심볼"),
        instrument_id: InstrumentId::try_new("inst-1").expect("ID"),
        name: DisplayInstrumentName::try_new("삼성전자").expect("이름"),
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

fn directory() -> InstrumentDirectory {
    let names = InstrumentDirectory::default();
    names.replace(&[samsung()]);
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

struct StopMarket {
    days: i64,
    last: Option<&'static str>,
    windows: RwLock<Vec<TimeInterval>>,
}

impl InstrumentMarket for StopMarket {
    fn quotes(
        &self,
        instruments: Vec<QuoteInstrument>,
    ) -> BoxFuture<'_, Result<Vec<QuoteObservation>, PortError>> {
        Box::pin(std::future::ready(Ok(instruments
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
            .collect())))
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
        window: TimeInterval,
    ) -> BoxFuture<'_, Result<Vec<Candle>, PortError>> {
        self.windows.write().expect("잠금").push(window);
        let candles = (1..=self.days)
            .rev()
            .map(|day| adjusted(&instrument, day, if day == 1 { self.last } else { None }))
            .collect();
        Box::pin(std::future::ready(Ok(candles)))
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

fn portfolio() -> Portfolio {
    Portfolio::new(
        vec![
            Holding::new(
                samsung().order_instrument().expect("종목"),
                Quantity::parse(&number("10")).expect("수량"),
                AcquisitionPrice::try_new(money("65000")).expect("평단"),
                HoldingObservation::new(Some(price("71400")), None, at(RECORDED_AT)),
            )
            .expect("보유"),
        ],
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

fn held_backend() -> HeldBackend {
    let portfolios = MemoryPortfolioRepository::default();
    let market = MemoryMarketDataRepository::default();
    portfolios
        .script_latest()
        .push(MemoryReply::Return(Ok(Some(SyncRecord::new(
            at(RECORDED_AT),
            SyncOutcome::Complete(portfolio()),
        )))));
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

fn market_with(days: i64, last: Option<&'static str>) -> Arc<StopMarket> {
    Arc::new(StopMarket {
        days,
        last,
        windows: RwLock::new(Vec::new()),
    })
}

fn state_of(market: &Arc<StopMarket>) -> InstrumentsIpcState {
    InstrumentsIpcState::new(
        Arc::<StopMarket>::clone(market),
        Arc::new(EmptyWatchlist),
        Arc::new(FixedClock),
        Arc::new(EventBus::default()),
    )
}

fn detail_of(
    days: i64,
    last: Option<&'static str>,
) -> (super::UiInstrumentDetail, Arc<StopMarket>) {
    let market = market_with(days, last);
    let state = state_of(&market);
    let screen = ScreenState::new(Arc::new(held_backend()));
    let detail = tauri::async_runtime::block_on(load_instrument_detail(
        &state,
        Some(&screen),
        &directory(),
        &Symbol::try_new("005930").expect("심볼"),
    ))
    .expect("상세");
    (detail, market)
}

#[test]
fn held_detail_shows_the_three_atr_stop_line_and_its_distance_below_the_price() {
    let (detail, market) = detail_of(20, None);
    let stop = detail
        .holding
        .as_ref()
        .and_then(|held| held.stop.as_ref())
        .expect("손절선");
    assert_eq!(stop.line.amount, "64000");
    assert_eq!(stop.gap_rate, "10.36");
    assert_eq!(stop.standing, UiStopStanding::Holding);
    let windows = market.windows.read().expect("잠금");
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].end(), now());
}

#[test]
fn too_few_adjusted_bars_leave_the_stop_line_out_instead_of_guessing() {
    let (detail, _market) = detail_of(14, None);
    let held = detail.holding.as_ref().expect("보유");
    assert_eq!(held.stop, None);
}

#[test]
fn a_close_under_the_line_stays_breached_even_when_the_live_price_rebounds() {
    let (detail, _market) = detail_of(20, Some("60000"));
    let stop = detail
        .holding
        .as_ref()
        .and_then(|held| held.stop.as_ref())
        .expect("손절선");
    assert_eq!(stop.line.amount, "62286");
    assert_eq!(stop.standing, UiStopStanding::Breached);
}

#[test]
fn the_detail_command_serializes_the_stop_preview_for_the_screen() {
    let market = market_with(20, None);
    let app = tauri::test::mock_builder()
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("mock app");
    let _state = tauri::Manager::manage(&app, state_of(&market));
    let _screen = tauri::Manager::manage(&app, ScreenState::new(Arc::new(held_backend())));
    let _names = tauri::Manager::manage(&app, directory());
    let detail = tauri::async_runtime::block_on(get_instrument_detail(
        app.handle().clone(),
        InstrumentRequest {
            symbol: String::from("005930"),
        },
    ))
    .expect("상세");
    let wire = serde_json::to_value(&detail).expect("직렬화");
    assert_eq!(
        wire.get("holding").and_then(|held| held.get("stop")),
        Some(&serde_json::json!({
            "line": { "amount": "64000", "currency": "KRW" },
            "gap_rate": "10.36",
            "standing": "holding",
        }))
    );
}
