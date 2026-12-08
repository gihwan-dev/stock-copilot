use std::future::ready;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use application::{PerformanceHistorySource, PortError};
use domain::{
    AccountId, AssetClass, BuyingPower, CalendarDate, CalendarYear, Cancellation, Candle,
    CandleObservation, CandlePeriod, CandleStatus, CandleTime, Currency, DayNumber, KnownMarket,
    Market, MarketCalendar, Money, MonthNumber, Nanosecond, NumericInput, OffsetSeconds, Ohlcv,
    Price, PriceAdjustment, Quantity, QuoteInstrument, SettledRowSet, Settlement, SettlementWindow,
    SpanSeconds, StoredTransaction, Symbol, TimeInterval, TimeSpan, Timestamp, Transaction,
    TransactionBatch, TransactionData, TransactionKind, TransactionPrice,
};
use testkit_ports::SteppedClock;

use crate::ipc::state::BoxFuture;
use crate::performance_book::{FeedHistory, PerformanceFeed};

fn kst(year: i32, month: u8, day: u8, hour: i64, minute: i64) -> Timestamp {
    let day_value = CalendarDate::from_parts(
        CalendarYear::new(year),
        MonthNumber::new(month),
        DayNumber::new(day),
    )
    .expect("날짜");
    let midnight_kst = day_value
        .start_at_offset(OffsetSeconds::new(32_400))
        .expect("자정");
    let offset = hour
        .checked_mul(3_600)
        .and_then(|seconds| seconds.checked_add(minute.checked_mul(60)?))
        .expect("오프셋");
    let span = TimeSpan::try_new(
        SpanSeconds::new(u64::try_from(offset).expect("양수")),
        Nanosecond::new(0),
    )
    .expect("간격");
    midnight_kst.checked_add(span).expect("시각")
}

fn date(year: i32, month: u8, day: u8) -> CalendarDate {
    CalendarDate::from_parts(
        CalendarYear::new(year),
        MonthNumber::new(month),
        DayNumber::new(day),
    )
    .expect("날짜")
}

fn money(raw: &str, currency: Currency) -> Money {
    Money::parse(&NumericInput::try_new(raw).expect("숫자"), currency).expect("금액")
}

fn price(raw: &str, currency: Currency) -> Price {
    Price::try_new(money(raw, currency)).expect("가격")
}

fn qty(raw: &str) -> Quantity {
    Quantity::parse(&NumericInput::try_new(raw).expect("수량")).expect("수량")
}

struct CountingCandleFeed {
    calls: AtomicUsize,
}

impl PerformanceFeed for CountingCandleFeed {
    fn transactions<'a>(
        &'a self,
        _account: &'a AccountId,
        _window: SettlementWindow,
    ) -> BoxFuture<'a, Result<application::TransactionRead, PortError>> {
        Box::pin(ready(Err(PortError::new(
            application::ReadEndpoint::Transactions,
            application::HttpStatus::NotReceived,
            application::PortErrorKind::Unavailable {
                cause: application::UnavailableCause::Network,
                retry: application::RetryDelay::Unknown,
            },
        ))))
    }

    fn calendar_on(
        &self,
        market: KnownMarket,
        date: CalendarDate,
    ) -> BoxFuture<'_, Result<MarketCalendar, PortError>> {
        let probe = kst(
            *date.year().as_i32(),
            *date.month().as_u8(),
            *date.day().as_u8(),
            12,
            0,
        );
        Box::pin(ready(Ok(
            scheduler::market_calendar_at(market, probe).expect("달력")
        )))
    }

    fn fx_at(&self, _at: Timestamp) -> BoxFuture<'_, Result<domain::FxRate, PortError>> {
        Box::pin(ready(Err(PortError::new(
            application::ReadEndpoint::FxRate,
            application::HttpStatus::NotReceived,
            application::PortErrorKind::Unavailable {
                cause: application::UnavailableCause::Network,
                retry: application::RetryDelay::Unknown,
            },
        ))))
    }

    fn buying_power<'a>(
        &'a self,
        _account: &'a AccountId,
        _currency: Currency,
    ) -> BoxFuture<'a, Result<BuyingPower, PortError>> {
        Box::pin(ready(Err(PortError::new(
            application::ReadEndpoint::BuyingPower,
            application::HttpStatus::NotReceived,
            application::PortErrorKind::Unavailable {
                cause: application::UnavailableCause::Network,
                retry: application::RetryDelay::Unknown,
            },
        ))))
    }

    fn daily_candles<'a>(
        &'a self,
        instrument: &'a QuoteInstrument,
        window: TimeInterval,
    ) -> BoxFuture<'a, Result<Vec<Candle>, PortError>> {
        let _previous = self.calls.fetch_add(1, Ordering::SeqCst);
        let day = window
            .end()
            .date_at_offset(OffsetSeconds::new(32_400))
            .expect("날짜");
        let day_start = day
            .start_at_offset(OffsetSeconds::new(0))
            .expect("UTC 자정");
        let close = price("70000", Currency::Krw);
        let candle = Candle::try_new(
            instrument.instrument_id().clone(),
            CandleTime::try_new(day_start, CandlePeriod::Daily).expect("일봉 시각"),
            PriceAdjustment::Raw,
            Ohlcv::try_new(close, close, close, close, qty("100")).expect("OHLCV"),
            CandleObservation::new(window.end(), CandleStatus::Finalized),
        )
        .expect("봉");
        Box::pin(ready(Ok(vec![candle])))
    }
}

#[test]
fn feed_history_morning_cache_does_not_hit_afternoon_close_while_backfill_reuses_cache() {
    let morning = kst(2026, 3, 6, 9, 0);
    let afternoon = kst(2026, 3, 6, 16, 5);
    let clock = Arc::new(SteppedClock::new(morning));
    let feed = Arc::new(CountingCandleFeed {
        calls: AtomicUsize::new(0),
    });
    let history = FeedHistory::new(
        Arc::<CountingCandleFeed>::clone(&feed),
        Arc::<SteppedClock>::clone(&clock),
    );
    let tx = Transaction::try_new(TransactionData {
        kind: TransactionKind::Buy,
        market: Market::Kr,
        currency: Currency::Krw,
        symbol: Some(Symbol::try_new("005930").expect("종목")),
        asset_class: Some(AssetClass::Stock),
        isin: None,
        quantity: Some(qty("1")),
        filled_price: Some(
            TransactionPrice::try_new(money("70000", Currency::Krw)).expect("체결가"),
        ),
        amount: Some(money("70000", Currency::Krw)),
        commission: money("0", Currency::Krw),
        tax: money("0", Currency::Krw),
        net_amount: Some(money("70000", Currency::Krw)),
        exchange_rate: None,
        settlement_date: date(2026, 3, 4),
        settlement: Settlement::Settled,
        transaction_time: Some(kst(2026, 3, 4, 10, 0)),
        cancellation: Cancellation::Regular,
    })
    .expect("거래");
    let rows = SettledRowSet::try_restore(
        AccountId::new(1),
        vec![StoredTransaction::try_restore(tx, morning, None).expect("저장 행")],
        TransactionBatch::try_new(Vec::new()).expect("목록"),
        Some(morning),
    )
    .expect("행");

    tauri::async_runtime::block_on(async move {
        let d1 = SettlementWindow::try_new(date(2026, 3, 4), date(2026, 3, 4)).expect("창1");
        let _first = history.histories(&rows, d1).await.expect("첫 조회");
        assert_eq!(feed.calls.load(Ordering::SeqCst), 1);

        let d2 = SettlementWindow::try_new(date(2026, 3, 5), date(2026, 3, 5)).expect("창2");
        let _second = history
            .histories(&rows, d2)
            .await
            .expect("과거 백필 재사용");
        assert_eq!(feed.calls.load(Ordering::SeqCst), 1);

        clock.advance_to(afternoon).expect("오후 마감");
        let today = SettlementWindow::try_new(date(2026, 3, 6), date(2026, 3, 6)).expect("당일 창");
        let _third = history.histories(&rows, today).await.expect("당일 재조회");
        assert_eq!(feed.calls.load(Ordering::SeqCst), 2);
    });
}
