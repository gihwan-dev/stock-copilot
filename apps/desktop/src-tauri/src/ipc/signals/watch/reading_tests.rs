use std::future::Future;

use super::{
    HeldInputArgs, Purchase, UnheldInputArgs, check_held_watch, check_unheld_watch,
    check_unheld_with, entry_of,
};
use crate::ipc::signals::watch::UiWatchState;
use crate::ipc::signals::{UiBuyCondition, UiMarketState};
use domain::{
    AdjustmentBasis, AssetClass, Cancellation, Candle, CandleObservation, CandlePeriod,
    CandleStatus, CandleTime, Currency, DisclosureReading, InstrumentId, Market, Money, Nanosecond,
    NumericInput, OffsetSeconds, Ohlcv, Price, PriceAdjustment, Quantity, Settlement, Symbol,
    Timestamp, Transaction, TransactionData, TransactionKind, UnixSeconds,
};

fn at_day(day: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(day.saturating_mul(86_400).saturating_sub(32_400)),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

fn won(text: &str) -> Price {
    Price::parse(&NumericInput::try_new(text).expect("숫자"), Currency::Krw).expect("가격")
}

fn bars(id: &str, closes: impl Iterator<Item = i64>) -> Vec<Candle> {
    closes
        .zip(0_i64..)
        .map(|(close, day)| {
            let price = won(&close.to_string());
            Candle::try_new(
                InstrumentId::try_new(id).expect("종목"),
                CandleTime::try_new(at_day(day), CandlePeriod::Daily).expect("봉 시각"),
                PriceAdjustment::Adjusted(AdjustmentBasis::new(at_day(400))),
                Ohlcv::try_new(
                    price,
                    price,
                    price,
                    price,
                    Quantity::parse(&NumericInput::try_new("13").expect("숫자")).expect("수량"),
                )
                .expect("봉"),
                CandleObservation::new(at_day(400), CandleStatus::Finalized),
            )
            .expect("일봉")
        })
        .collect()
}

fn unheld(
    instrument: &str,
    own: &[Candle],
    index: &[Candle],
    disclosures: Option<DisclosureReading<'_>>,
) -> super::UnheldWatchCheck {
    let id = InstrumentId::try_new(instrument).expect("종목");
    let args = UnheldInputArgs {
        instrument_id: &id,
        market: UiMarketState::Open,
        candles: own,
        benchmark: index,
        now: at_day(400),
    };
    match disclosures {
        Some(reading) => check_unheld_with(&args, reading),
        None => check_unheld_watch(&args),
    }
}

#[test]
fn watchlist_card_does_not_treat_unread_disclosures_as_clear() {
    let rising = bars("watch-read", 100_i64..360);
    let flat = bars("index-read", std::iter::repeat_n(100_i64, 260));
    let read = unheld(
        "watch-read",
        &rising,
        &flat,
        Some(DisclosureReading::Read(&[])),
    );
    assert_eq!(read.met_count, 6);
    assert_eq!(read.watch_state, UiWatchState::SignalActive);
    for (instrument, reading) in [
        ("watch-unread", Some(DisclosureReading::Unreadable)),
        ("watch-unasked", None),
    ] {
        let unread = unheld(instrument, &rising, &flat, reading);
        assert_eq!(unread.met_count, 5);
        assert!(
            !unread
                .met_conditions
                .contains(&UiBuyCondition::NoRiskDisclosure)
        );
        assert_eq!(unread.watch_state, UiWatchState::WatchNeutral);
    }
}

fn buy_on(day: i64) -> Transaction {
    let krw = |text: &str| {
        Money::parse(&NumericInput::try_new(text).expect("입력"), Currency::Krw).expect("금액")
    };
    Transaction::try_new(TransactionData {
        kind: TransactionKind::Buy,
        market: Market::Kr,
        currency: Currency::Krw,
        symbol: Some(Symbol::try_new("005930").expect("심볼")),
        asset_class: Some(AssetClass::Stock),
        isin: None,
        quantity: Some(Quantity::parse(&NumericInput::try_new("1").expect("입력")).expect("수량")),
        filled_price: None,
        amount: Some(krw("150")),
        commission: krw("0"),
        tax: krw("0"),
        net_amount: Some(krw("150")),
        exchange_rate: None,
        settlement_date: at_day(day.saturating_add(2)).offset_calendar_date(),
        settlement: Settlement::Settled,
        transaction_time: Some(at_day(day)),
        cancellation: Cancellation::Regular,
    })
    .expect("거래")
}

#[test]
fn held_card_starts_the_stop_from_the_recorded_purchase_date() {
    let symbol = Symbol::try_new("005930").expect("심볼");
    let rising = bars("held-entry", 100_i64..360);
    let purchase = || {
        Some(Purchase {
            market: Market::Kr,
            symbol: &symbol,
            paid: won("150"),
        })
    };
    let recorded = entry_of(purchase(), &[buy_on(10)], &rising).expect("거래내역 진입");
    assert_eq!(recorded.date, at_day(10).offset_calendar_date());
    let guessed = entry_of(purchase(), &[], &rising).expect("일봉 추정 진입");
    assert_eq!(guessed.date, at_day(50).offset_calendar_date());
    assert_eq!(entry_of(None, &[buy_on(10)], &rising), None);
}

#[test]
fn held_card_without_a_purchase_price_shows_no_stop_line() {
    let rising = bars("held-none", 100_i64..360);
    let symbol = Symbol::try_new("005930").expect("심볼");
    let instrument = InstrumentId::try_new("held-none").expect("종목");
    let args = |entry| HeldInputArgs {
        instrument_id: &instrument,
        market: UiMarketState::Closed,
        price: Some(won("359")),
        candles: &rising,
        entry,
    };
    let none = check_held_watch(&args(None));
    assert_eq!(none.stop_line, None);
    assert_eq!(none.margin_pct, None);
    assert_eq!(none.watch_state, UiWatchState::MarketClosedStandby);
    let bought = entry_of(
        Some(Purchase {
            market: Market::Kr,
            symbol: &symbol,
            paid: won("150"),
        }),
        &[buy_on(10)],
        &rising,
    );
    assert!(check_held_watch(&args(bought)).stop_line.is_some());
}

struct SplitMarket;

impl crate::ipc::instruments::InstrumentMarket for SplitMarket {
    fn quotes(
        &self,
        _instruments: Vec<domain::QuoteInstrument>,
    ) -> crate::ipc::state::BoxFuture<
        '_,
        Result<Vec<application::QuoteObservation>, application::PortError>,
    > {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }

    fn daily(
        &self,
        _instrument: domain::QuoteInstrument,
        _window: domain::TimeInterval,
    ) -> crate::ipc::state::BoxFuture<'_, Result<Vec<Candle>, application::PortError>> {
        Box::pin(std::future::ready(Ok(bars("split", [200_i64].into_iter()))))
    }

    fn adjusted_daily(
        &self,
        _instrument: domain::QuoteInstrument,
        _window: domain::TimeInterval,
    ) -> crate::ipc::state::BoxFuture<'_, Result<Vec<Candle>, application::PortError>> {
        Box::pin(std::future::ready(Ok(bars(
            "split",
            [50_i64, 100].into_iter(),
        ))))
    }
}

struct EmptyWatchlist;

impl application::WatchlistRepository for EmptyWatchlist {
    fn load(
        &self,
    ) -> impl Future<Output = Result<application::Watchlist, application::SystemPortError>> + Send
    {
        std::future::ready(Ok(application::Watchlist::default()))
    }

    fn store(
        &self,
        _previous: &application::Watchlist,
        _next: &application::Watchlist,
    ) -> impl Future<
        Output = Result<application::WatchlistStoreOutcome, application::SystemPortError>,
    > + Send {
        std::future::ready(Ok(application::WatchlistStoreOutcome::Stored))
    }
}

struct FixedClock;

impl application::Clock for FixedClock {
    fn now(&self) -> Timestamp {
        at_day(400)
    }
}

#[test]
fn watch_cards_read_split_adjusted_daily_bars() {
    let state = crate::ipc::instruments::InstrumentsIpcState::new(
        std::sync::Arc::new(SplitMarket),
        std::sync::Arc::new(EmptyWatchlist),
        std::sync::Arc::new(FixedClock),
        std::sync::Arc::new(application::EventBus::default()),
    );
    let quote = domain::QuoteInstrument::restore_from_saved_state(domain::SavedQuoteInstrument {
        market: domain::KnownMarket::Kr,
        currency: Currency::Krw,
        symbol: Symbol::try_new("005930").expect("심볼"),
        instrument_id: InstrumentId::try_new("split").expect("종목"),
    })
    .expect("시세 종목");
    let read = tauri::async_runtime::block_on(crate::ipc::instruments::recent_adjusted_candles(
        &state, quote, 400,
    ));
    let closes: Vec<Price> = read.iter().map(|bar| bar.values().close()).collect();
    assert_eq!(closes, vec![won("50"), won("100")]);
}
