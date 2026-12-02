use std::future::Future;
use std::sync::{Arc, RwLock};

use application::{
    Clock, EventBus, PortError, QuoteObservation, SystemPortError, Watchlist, WatchlistRepository,
    WatchlistStoreOutcome,
};
use domain::{
    Candle, CandleObservation, CandlePeriod, CandleStatus, CandleTime, CommonShare, Currency,
    DisplayInstrumentName, InstrumentId, KoreanMasterDetail, LiquidationTrading, ListingStatus,
    MasterCode, MasterInstrument, MasterInstrumentRow, MasterSecurityType, Nanosecond,
    NumericInput, NxtTrading, OffsetSeconds, Ohlcv, Price, PriceAdjustment, Quantity, Quote,
    QuoteInstrument, Symbol, TimeInterval, Timestamp, TradingSuspension, UnixSeconds,
};

use super::{
    InstrumentMarket, InstrumentsIpcState, UiInstrumentOrigin, UiWatchlistOutcome,
    UiWatchlistRejection, add_to_watchlist, load_instrument_detail, load_instruments, parse_symbol,
    remove_from_watchlist,
};
use crate::holdings_link::InstrumentDirectory;
use crate::ipc::error::IpcErrorKind;
use crate::ipc::portfolio::{UiCurrency, UiDirection};
use crate::ipc::state::BoxFuture;

const NOW: i64 = 1_795_564_800;
const NEW_YORK: i32 = -18_000;
const NEW_YORK_MIDNIGHT_TODAY: i64 = 1_795_496_400;
const DAY: i64 = 86_400;

fn at(seconds: i64, offset: i32) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(offset),
    )
    .expect("시각")
}

fn now() -> Timestamp {
    at(NOW, 0)
}

fn dollars(text: &str) -> Price {
    Price::parse(&NumericInput::try_new(text).expect("숫자"), Currency::Usd).expect("가격")
}

fn row(
    symbol: &str,
    id: &str,
    name: &str,
    market: &str,
    currency: Currency,
) -> MasterInstrumentRow {
    MasterInstrumentRow {
        listing_market: MasterCode::try_new(market).expect("시장"),
        symbol: Symbol::try_new(symbol).expect("심볼"),
        instrument_id: InstrumentId::try_new(id).expect("ID"),
        name: DisplayInstrumentName::try_new(name).expect("이름"),
        security_type: MasterSecurityType::from_code(MasterCode::try_new("STOCK").expect("유형")),
        currency,
        listing_status: ListingStatus::Active,
        common_share: CommonShare::Common,
        korean_detail: None,
        observed_at: now(),
    }
}

fn overseas(symbol: &str, id: &str, name: &str, market: &str) -> MasterInstrument {
    MasterInstrument::try_new(row(symbol, id, name, market, Currency::Usd)).expect("마스터")
}

fn domestic() -> MasterInstrument {
    MasterInstrument::try_new(MasterInstrumentRow {
        korean_detail: Some(KoreanMasterDetail {
            liquidation: LiquidationTrading::Regular,
            krx: TradingSuspension::Clear,
            nxt: NxtTrading::Unsupported,
        }),
        ..row("005930", "inst-kr", "삼성전자", "KOSPI", Currency::Krw)
    })
    .expect("마스터")
}

fn directory() -> InstrumentDirectory {
    let names = InstrumentDirectory::default();
    names.replace(&[
        domestic(),
        overseas("AAPL", "inst-aapl", "애플", "NASDAQ"),
        overseas("BRK.B", "inst-brk", "버크셔 해서웨이 B", "NYSE"),
        overseas("BF-B", "inst-bf", "브라운포맨 B", "NYSE"),
    ]);
    names
}

fn candle(instrument: &QuoteInstrument, day_start: i64, close: &str) -> Candle {
    let value = dollars(close);
    Candle::try_new(
        instrument.instrument_id().clone(),
        CandleTime::try_new(at(day_start, NEW_YORK), CandlePeriod::Daily).expect("일봉"),
        PriceAdjustment::Raw,
        Ohlcv::try_new(
            value,
            value,
            value,
            value,
            Quantity::parse(&NumericInput::try_new("0").expect("숫자")).expect("거래량"),
        )
        .expect("OHLCV"),
        CandleObservation::new(now(), CandleStatus::Finalized),
    )
    .expect("봉")
}

#[derive(Default)]
struct DollarMarket {
    quoted: RwLock<Vec<QuoteInstrument>>,
}

impl InstrumentMarket for DollarMarket {
    fn quotes(
        &self,
        instruments: Vec<QuoteInstrument>,
    ) -> BoxFuture<'_, Result<Vec<QuoteObservation>, PortError>> {
        self.quoted
            .write()
            .expect("잠금")
            .extend(instruments.iter().cloned());
        Box::pin(std::future::ready(Ok(instruments
            .into_iter()
            .filter(|instrument| instrument.currency() == Currency::Usd)
            .map(|instrument| QuoteObservation {
                result: Ok(Quote::try_new(
                    instrument.symbol().clone(),
                    Currency::Usd,
                    Some(dollars("204.50")),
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
        instrument: QuoteInstrument,
        _window: TimeInterval,
    ) -> BoxFuture<'_, Result<Vec<Candle>, PortError>> {
        let yesterday = NEW_YORK_MIDNIGHT_TODAY.checked_sub(DAY).expect("어제");
        Box::pin(std::future::ready(Ok(vec![
            candle(&instrument, NEW_YORK_MIDNIGHT_TODAY, "204.50"),
            candle(&instrument, yesterday, "200"),
        ])))
    }
}

#[derive(Default)]
struct MemoryWatchlist(RwLock<Watchlist>);

impl WatchlistRepository for MemoryWatchlist {
    fn load(&self) -> impl Future<Output = Result<Watchlist, SystemPortError>> + Send {
        std::future::ready(Ok(self.0.read().expect("잠금").clone()))
    }

    fn store(
        &self,
        previous: &Watchlist,
        next: &Watchlist,
    ) -> impl Future<Output = Result<WatchlistStoreOutcome, SystemPortError>> + Send {
        let mut current = self.0.write().expect("잠금");
        let outcome = if *current == *previous {
            *current = next.clone();
            WatchlistStoreOutcome::Stored
        } else {
            WatchlistStoreOutcome::Conflict
        };
        std::future::ready(Ok(outcome))
    }
}

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        now()
    }
}

struct Setup {
    state: InstrumentsIpcState,
    market: Arc<DollarMarket>,
    watchlist: Arc<MemoryWatchlist>,
    directory: InstrumentDirectory,
}

fn setup() -> Setup {
    let market = Arc::new(DollarMarket::default());
    let watchlist = Arc::new(MemoryWatchlist::default());
    Setup {
        state: InstrumentsIpcState::new(
            Arc::<DollarMarket>::clone(&market),
            Arc::clone(&watchlist),
            Arc::new(FixedClock),
            Arc::new(EventBus::default()),
        ),
        market,
        watchlist,
        directory: directory(),
    }
}

fn symbol(text: &str) -> Symbol {
    parse_symbol(text).expect("심볼")
}

fn stored(setup: &Setup) -> Vec<String> {
    setup
        .watchlist
        .0
        .read()
        .expect("잠금")
        .entries()
        .iter()
        .map(|entry| entry.instrument().as_str().to_owned())
        .collect()
}

#[test]
fn us_tickers_are_added_to_the_watchlist_and_stored_by_their_instrument() {
    let setup = setup();
    for ticker in ["AAPL", "BRK.B", "BF-B"] {
        let added = tauri::async_runtime::block_on(add_to_watchlist(
            &setup.state,
            &setup.directory,
            &symbol(ticker),
        ))
        .expect("추가");
        assert_eq!(added.outcome, UiWatchlistOutcome::Applied, "{ticker}");
        assert_eq!(added.reason, None, "{ticker}");
    }
    assert_eq!(stored(&setup), ["inst-aapl", "inst-brk", "inst-bf"]);
    let again = tauri::async_runtime::block_on(add_to_watchlist(
        &setup.state,
        &setup.directory,
        &symbol("AAPL"),
    ))
    .expect("다시 추가");
    assert_eq!(again.outcome, UiWatchlistOutcome::Applied);
    assert_eq!(stored(&setup).len(), 3);
}

#[test]
fn us_tickers_outside_the_master_are_refused_without_storing() {
    let setup = setup();
    for ticker in ["MSFT", "aapl", "BRK-B", "BRK"] {
        let refused = tauri::async_runtime::block_on(add_to_watchlist(
            &setup.state,
            &setup.directory,
            &symbol(ticker),
        ))
        .expect("거절");
        assert_eq!(refused.outcome, UiWatchlistOutcome::Rejected, "{ticker}");
        assert_eq!(
            refused.reason,
            Some(UiWatchlistRejection::UnknownInstrument),
            "{ticker}"
        );
    }
    assert_eq!(stored(&setup).len(), 0);
    for invalid in ["", "BRK/B", "AAPL MSFT", ".B"] {
        assert_eq!(
            parse_symbol(invalid).expect_err("형식").kind,
            IpcErrorKind::UserFixable,
            "{invalid}"
        );
    }
}

#[test]
fn a_us_watchlist_row_is_listed_with_todays_move_from_the_dollar_quote() {
    let setup = setup();
    for ticker in ["BRK.B", "005930"] {
        let _added = tauri::async_runtime::block_on(add_to_watchlist(
            &setup.state,
            &setup.directory,
            &symbol(ticker),
        ))
        .expect("추가");
    }
    let view =
        tauri::async_runtime::block_on(load_instruments(&setup.state, None, &setup.directory))
            .expect("목록");
    assert_eq!(view.rows.len(), 2);
    assert_eq!(view.rows[0].symbol, "BRK.B");
    assert_eq!(view.rows[0].name, "버크셔 해서웨이 B");
    assert_eq!(view.rows[0].origin, UiInstrumentOrigin::Watchlist);
    let today = view.rows[0].today.as_ref().expect("당일 등락");
    assert_eq!(today.rate, "2.25");
    assert_eq!(today.direction, UiDirection::Up);
    assert_eq!(view.rows[1].symbol, "005930");
    assert_eq!(view.rows[1].today, None);
    let quoted = setup.market.quoted.read().expect("잠금");
    let asked = quoted
        .iter()
        .find(|instrument| instrument.symbol().as_str() == "BRK.B")
        .expect("미국 종목 시세 요청");
    assert_eq!(*asked.market(), domain::KnownMarket::Us);
    assert_eq!(asked.currency(), Currency::Usd);
}

#[test]
fn a_us_instrument_detail_carries_a_dollar_price_and_its_chart() {
    let setup = setup();
    let detail = tauri::async_runtime::block_on(load_instrument_detail(
        &setup.state,
        None,
        &setup.directory,
        &symbol("AAPL"),
    ))
    .expect("상세");
    assert_eq!(detail.symbol, "AAPL");
    assert_eq!(detail.name, "애플");
    assert_eq!(detail.price.amount, "204.50");
    assert_eq!(detail.price.currency, UiCurrency::Usd);
    assert_eq!(
        detail.today.as_ref().map(|today| today.rate.as_str()),
        Some("2.25")
    );
    assert_eq!(detail.candles.len(), 2);
    assert_eq!(detail.candles[0].close, "200");
    assert_eq!(detail.candles[1].close, "204.5");
    assert_eq!(detail.holding, None);
}

#[test]
fn a_us_ticker_is_removed_from_the_watchlist_by_its_symbol() {
    let setup = setup();
    let _added = tauri::async_runtime::block_on(add_to_watchlist(
        &setup.state,
        &setup.directory,
        &symbol("AAPL"),
    ))
    .expect("추가");
    let removed = tauri::async_runtime::block_on(remove_from_watchlist(
        &setup.state,
        &setup.directory,
        &symbol("AAPL"),
    ))
    .expect("삭제");
    assert_eq!(removed.outcome, UiWatchlistOutcome::Applied);
    assert_eq!(stored(&setup).len(), 0);
    let again = tauri::async_runtime::block_on(remove_from_watchlist(
        &setup.state,
        &setup.directory,
        &symbol("AAPL"),
    ))
    .expect("이미 없음");
    assert_eq!(again.reason, Some(UiWatchlistRejection::NotInWatchlist));
}
