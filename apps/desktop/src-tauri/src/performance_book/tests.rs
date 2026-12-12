use std::future::ready;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use application::{
    AccessDenial, Clock, HttpStatus, PortError, PortErrorKind, ReadEndpoint, SettledRowsSource,
    SystemPortError, TransactionRead,
};
use domain::{
    AccountId, AssetClass, CalendarDate, Cancellation, Candle, Currency, FxRate, KnownMarket,
    MarketCalendar, Money, Nanosecond, NumericInput, OffsetSeconds, PerformanceSpan, Quantity,
    QuoteInstrument, SettledRowSet, Settlement, SettlementWindow, StoredTransaction, Symbol,
    TimeInterval, Timestamp, Transaction, TransactionBatch, TransactionData, TransactionKind,
    UnixSeconds,
};

use super::{FeedHistory, PerformanceBook, PerformanceFeed, SPANS, traded_stocks};
use crate::ipc::state::BoxFuture;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn money(text: &str, currency: Currency) -> Money {
    Money::parse(&NumericInput::try_new(text).expect("입력"), currency).expect("금액")
}

fn row(kind: TransactionKind, currency: Currency, symbol: Option<&str>) -> Transaction {
    Transaction::try_new(TransactionData {
        kind,
        market: match currency {
            Currency::Krw => domain::Market::Kr,
            Currency::Usd => domain::Market::Us,
        },
        currency,
        symbol: symbol.map(|text| Symbol::try_new(text).expect("심볼")),
        asset_class: symbol.map(|_text| AssetClass::Stock),
        isin: None,
        quantity: symbol.map(|_text| {
            Quantity::parse(&NumericInput::try_new("1").expect("입력")).expect("수량")
        }),
        filled_price: None,
        amount: Some(money("10", currency)),
        commission: money("0", currency),
        tax: money("0", currency),
        net_amount: Some(money("10", currency)),
        exchange_rate: None,
        settlement_date: at(86_400).offset_calendar_date(),
        settlement: Settlement::Settled,
        transaction_time: Some(at(86_400)),
        cancellation: Cancellation::Regular,
    })
    .expect("행")
}

fn rows() -> SettledRowSet {
    let history = [
        row(TransactionKind::Deposit, Currency::Krw, None),
        row(TransactionKind::Buy, Currency::Krw, Some("005930")),
        row(TransactionKind::Sell, Currency::Krw, Some("005930")),
        row(TransactionKind::Buy, Currency::Usd, Some("AAPL")),
    ]
    .into_iter()
    .map(|item| StoredTransaction::try_restore(item, at(86_400), None).expect("저장 행"))
    .collect();
    SettledRowSet::try_restore(
        AccountId::new(7),
        history,
        TransactionBatch::try_new(Vec::new()).expect("목록"),
        Some(at(172_800)),
    )
    .expect("행 집합")
}

#[test]
fn every_traded_stock_gets_one_history_and_cash_rows_none() {
    let stocks = traded_stocks(&rows());
    assert_eq!(
        stocks,
        vec![
            (KnownMarket::Kr, Symbol::try_new("005930").expect("심볼")),
            (KnownMarket::Us, Symbol::try_new("AAPL").expect("심볼")),
        ]
    );
}

fn denied(endpoint: ReadEndpoint) -> PortError {
    PortError::new(
        endpoint,
        HttpStatus::NotReceived,
        PortErrorKind::AccessDenied(AccessDenial::InvalidCredentials),
    )
}

#[derive(Default)]
struct DownFeed {
    calendars: AtomicUsize,
}

impl PerformanceFeed for DownFeed {
    fn transactions<'a>(
        &'a self,
        _account: &'a AccountId,
        _window: SettlementWindow,
    ) -> BoxFuture<'a, Result<TransactionRead, PortError>> {
        Box::pin(ready(Err(denied(ReadEndpoint::Transactions))))
    }

    fn calendar_on(
        &self,
        _market: KnownMarket,
        _date: CalendarDate,
    ) -> BoxFuture<'_, Result<MarketCalendar, PortError>> {
        let _seen = self.calendars.fetch_add(1, Ordering::SeqCst);
        Box::pin(ready(Err(denied(ReadEndpoint::Calendar))))
    }

    fn fx_at(&self, _at: Timestamp) -> BoxFuture<'_, Result<FxRate, PortError>> {
        Box::pin(ready(Err(denied(ReadEndpoint::FxRate))))
    }

    fn buying_power<'a>(
        &'a self,
        _account: &'a AccountId,
        _currency: Currency,
    ) -> BoxFuture<'a, Result<domain::BuyingPower, PortError>> {
        Box::pin(ready(Err(denied(ReadEndpoint::BuyingPower))))
    }

    fn daily_candles<'a>(
        &'a self,
        _instrument: &'a QuoteInstrument,
        _window: TimeInterval,
    ) -> BoxFuture<'a, Result<Vec<Candle>, PortError>> {
        Box::pin(ready(Err(denied(ReadEndpoint::Candles))))
    }
}

struct Fixed;
impl Clock for Fixed {
    fn now(&self) -> Timestamp {
        at(1_790_000_000)
    }
}

struct Rows;
impl SettledRowsSource for Rows {
    fn settled_rows(
        &self,
        _account: &AccountId,
    ) -> impl Future<Output = Result<SettledRowSet, SystemPortError>> + Send {
        ready(Ok(rows()))
    }
}

#[test]
fn an_unreachable_feed_leaves_every_period_without_a_number() {
    let feed = Arc::new(DownFeed::default());
    let shared: Arc<dyn PerformanceFeed> = Arc::<DownFeed>::clone(&feed);
    let clock: Arc<dyn Clock> = Arc::new(Fixed);
    let book = PerformanceBook::new(
        Arc::new(FeedHistory::new(shared, Arc::clone(&clock))),
        clock,
    );
    tauri::async_runtime::block_on(book.refresh(&Rows, &AccountId::new(7)));
    for span in SPANS {
        assert_eq!(book.summary(span), None, "{span:?}");
    }
    assert_eq!(
        feed.calendars.load(Ordering::SeqCst),
        SPANS.len(),
        "기간마다 첫 날짜에서 멈추고 반복 호출하지 않는다"
    );
    assert_eq!(book.summary(PerformanceSpan::OneYear), None);
}

fn feb(day: u8) -> CalendarDate {
    CalendarDate::from_parts(
        domain::CalendarYear::new(1970),
        domain::MonthNumber::new(2),
        domain::DayNumber::new(day),
    )
    .expect("날짜")
}

fn trading_session(day: u8, market: KnownMarket) -> domain::MarketSession {
    let start = i64::from(day)
        .checked_add(30)
        .and_then(|days| days.checked_mul(86_400))
        .expect("초");
    let regular = Some(
        domain::SessionData::try_new(
            TimeInterval::try_new(at(start), at(start.checked_add(3_600).expect("끝")))
                .expect("구간"),
            None,
        )
        .expect("세션"),
    );
    domain::MarketSession::try_new(
        feb(day),
        match market {
            KnownMarket::Kr => domain::SessionInformation::Kr {
                pre_market: None,
                regular_market: regular,
                after_market: None,
            },
            KnownMarket::Us => domain::SessionInformation::Us {
                day_market: None,
                pre_market: None,
                regular_market: regular,
                after_market: None,
            },
        },
    )
    .expect("세션")
}

#[derive(Default)]
struct WeekFeed {
    calendars: AtomicUsize,
}

impl PerformanceFeed for WeekFeed {
    fn transactions<'a>(
        &'a self,
        _account: &'a AccountId,
        _window: SettlementWindow,
    ) -> BoxFuture<'a, Result<TransactionRead, PortError>> {
        Box::pin(ready(Err(denied(ReadEndpoint::Transactions))))
    }

    fn calendar_on(
        &self,
        market: KnownMarket,
        _date: CalendarDate,
    ) -> BoxFuture<'_, Result<MarketCalendar, PortError>> {
        let _seen = self.calendars.fetch_add(1, Ordering::SeqCst);
        Box::pin(ready(Ok(MarketCalendar::try_new(
            trading_session(5, market),
            trading_session(6, market),
            trading_session(9, market),
        )
        .expect("달력"))))
    }

    fn fx_at(&self, _at: Timestamp) -> BoxFuture<'_, Result<FxRate, PortError>> {
        Box::pin(ready(Err(denied(ReadEndpoint::FxRate))))
    }

    fn buying_power<'a>(
        &'a self,
        _account: &'a AccountId,
        _currency: Currency,
    ) -> BoxFuture<'a, Result<domain::BuyingPower, PortError>> {
        Box::pin(ready(Err(denied(ReadEndpoint::BuyingPower))))
    }

    fn daily_candles<'a>(
        &'a self,
        _instrument: &'a QuoteInstrument,
        _window: TimeInterval,
    ) -> BoxFuture<'a, Result<Vec<Candle>, PortError>> {
        Box::pin(ready(Err(denied(ReadEndpoint::Candles))))
    }
}

#[test]
fn the_weekend_after_a_fetched_friday_is_known_without_more_calendar_calls() {
    use application::PerformanceHistorySource as _;
    let feed = Arc::new(WeekFeed::default());
    let shared: Arc<dyn PerformanceFeed> = Arc::<WeekFeed>::clone(&feed);
    let history = FeedHistory::new(shared, Arc::new(Fixed));
    let friday = tauri::async_runtime::block_on(history.window_day(feb(6))).expect("금요일");
    assert!(friday.is_some(), "영업일은 평가일이다");
    for weekend in [7, 8] {
        let day = tauri::async_runtime::block_on(history.window_day(feb(weekend))).expect("주말");
        assert_eq!(day, None, "두 시장이 모두 쉬면 평가하지 않는다");
    }
    assert_eq!(
        feed.calendars.load(Ordering::SeqCst),
        2,
        "시장마다 한 번만 묻는다"
    );
}

struct GappedFx {
    fetched: AtomicUsize,
}

impl PerformanceFeed for GappedFx {
    fn transactions<'a>(
        &'a self,
        _account: &'a AccountId,
        _window: SettlementWindow,
    ) -> BoxFuture<'a, Result<TransactionRead, PortError>> {
        Box::pin(ready(Err(denied(ReadEndpoint::Transactions))))
    }

    fn calendar_on(
        &self,
        market: KnownMarket,
        _date: CalendarDate,
    ) -> BoxFuture<'_, Result<MarketCalendar, PortError>> {
        Box::pin(ready(Ok(MarketCalendar::try_new(
            trading_session(5, market),
            trading_session(6, market),
            trading_session(9, market),
        )
        .expect("달력"))))
    }

    fn fx_at(&self, at: Timestamp) -> BoxFuture<'_, Result<FxRate, PortError>> {
        let first = self.fetched.fetch_add(1, Ordering::SeqCst) == 0;
        let rate = first.then(|| {
            FxRate::parse(
                &NumericInput::try_new("1300").expect("입력"),
                domain::FxPair::UsdKrw,
                domain::FxRateKind::Mid,
                TimeInterval::try_new(at, at.checked_add(domain::TimeSpan::DAY).expect("끝"))
                    .expect("구간"),
                domain::FxSource::TossOpenApi,
            )
            .expect("환율")
        });
        Box::pin(ready(rate.ok_or_else(|| denied(ReadEndpoint::FxRate))))
    }

    fn buying_power<'a>(
        &'a self,
        _account: &'a AccountId,
        _currency: Currency,
    ) -> BoxFuture<'a, Result<domain::BuyingPower, PortError>> {
        Box::pin(ready(Err(denied(ReadEndpoint::BuyingPower))))
    }

    fn daily_candles<'a>(
        &'a self,
        _instrument: &'a QuoteInstrument,
        _window: TimeInterval,
    ) -> BoxFuture<'a, Result<Vec<Candle>, PortError>> {
        Box::pin(ready(Err(denied(ReadEndpoint::Candles))))
    }
}

#[test]
fn a_fetched_rate_is_cached_and_not_counted_as_a_gap() {
    use application::PerformanceHistorySource as _;
    let feed: Arc<dyn PerformanceFeed> = Arc::new(GappedFx {
        fetched: AtomicUsize::new(0),
    });
    let history = FeedHistory::new(feed, Arc::new(Fixed));
    let friday = tauri::async_runtime::block_on(history.window_day(feb(6)))
        .expect("금요일")
        .expect("평가일");
    let friday_rate = friday.fx.expect("받은 환율");
    let later = tauri::async_runtime::block_on(history.window_day(feb(6)));
    assert_eq!(
        later.expect("다시").map(|day| day.fx),
        Some(Some(friday_rate))
    );
    let (carried, missing) = tauri::async_runtime::block_on(history.take_rate_gaps());
    assert_eq!((carried, missing), (0, 0), "받은 날은 캐시에서 다시 쓴다");
}

#[test]
fn a_finished_period_failure_stays_distinct_from_a_live_or_unstarted_calculation() {
    let clock: Arc<dyn Clock> = Arc::new(Fixed);
    let book = PerformanceBook::new(
        Arc::new(FeedHistory::new(
            Arc::new(DownFeed::default()),
            Arc::clone(&clock),
        )),
        clock,
    );
    let span = PerformanceSpan::SixMonths;
    assert_eq!(book.reading(span), super::PeriodReading::Waiting);
    let while_running = {
        let _permit = book.running.try_acquire().expect("실행");
        book.reading(span)
    };
    assert_eq!(while_running, super::PeriodReading::Calculating);
    tauri::async_runtime::block_on(book.refresh(&Rows, &AccountId::new(7)));
    assert_eq!(
        book.reading(span),
        super::PeriodReading::Finished(Err(application::PerformanceRunError::Source(denied(
            ReadEndpoint::Calendar
        ))))
    );
}

fn calendar_date(year: i32, month: u8, day: u8) -> CalendarDate {
    CalendarDate::from_parts(
        domain::CalendarYear::new(year),
        domain::MonthNumber::new(month),
        domain::DayNumber::new(day),
    )
    .expect("날짜")
}

fn kst_at(date: CalendarDate, hours: u64) -> Timestamp {
    let start = date
        .start_at_offset(OffsetSeconds::new(32_400))
        .expect("자정");
    let span = domain::TimeSpan::try_new(
        domain::SpanSeconds::new(hours.checked_mul(3_600).expect("초")),
        Nanosecond::new(0),
    )
    .expect("기간");
    start.checked_add(span).expect("시각")
}

struct EmptyPortfolios;

impl application::PortfolioRepository for EmptyPortfolios {
    fn record(
        &self,
        _account: &AccountId,
        _record: &domain::SyncRecord<domain::Portfolio>,
    ) -> impl Future<Output = Result<application::WriteCompleted, SystemPortError>> + Send {
        ready(Ok(application::WriteCompleted))
    }

    fn latest(
        &self,
        _account: &AccountId,
    ) -> impl Future<Output = Result<Option<domain::SyncRecord<domain::Portfolio>>, SystemPortError>>
    + Send {
        ready(Ok(None))
    }
}

struct MemoryBackfillStore {
    rows: SettledRowSet,
}

impl SettledRowsSource for MemoryBackfillStore {
    fn settled_rows(
        &self,
        _account: &AccountId,
    ) -> impl Future<Output = Result<SettledRowSet, SystemPortError>> + Send {
        ready(Ok(self.rows.clone()))
    }
}

impl application::ValuationRepository for MemoryBackfillStore {
    fn append(
        &self,
        _account: &AccountId,
        _snapshot: &domain::ValuationSnapshot,
    ) -> impl Future<Output = Result<application::RecordOutcome, SystemPortError>> + Send {
        ready(Ok(application::RecordOutcome::Recorded))
    }

    fn history(
        &self,
        _account: &AccountId,
        _window: TimeInterval,
    ) -> impl Future<Output = Result<Vec<domain::ValuationSnapshot>, SystemPortError>> + Send {
        ready(Ok(Vec::new()))
    }
}

fn settled_deposit_on(account: &AccountId, date: CalendarDate) -> SettledRowSet {
    let deposit_at = kst_at(date, 10);
    let item = Transaction::try_new(TransactionData {
        kind: TransactionKind::Deposit,
        market: domain::Market::Kr,
        currency: Currency::Krw,
        symbol: None,
        asset_class: None,
        isin: None,
        quantity: None,
        filled_price: None,
        amount: Some(money("100000", Currency::Krw)),
        commission: money("0", Currency::Krw),
        tax: money("0", Currency::Krw),
        net_amount: Some(money("100000", Currency::Krw)),
        exchange_rate: None,
        settlement_date: date,
        settlement: Settlement::Settled,
        transaction_time: Some(deposit_at),
        cancellation: Cancellation::Regular,
    })
    .expect("입금 행");
    let stored = StoredTransaction::try_restore(item, deposit_at, None).expect("저장 행");
    SettledRowSet::try_restore(
        account.clone(),
        vec![stored],
        TransactionBatch::try_new(Vec::new()).expect("목록"),
        Some(deposit_at),
    )
    .expect("행 집합")
}

fn missing_for(rows: SettledRowSet, account: &AccountId, now: Timestamp) -> Vec<CalendarDate> {
    let store = MemoryBackfillStore { rows };
    tauri::async_runtime::block_on(super::missing_days_for_account(
        &store,
        &EmptyPortfolios,
        account,
        now,
    ))
    .expect("누락일 계산")
}

#[test]
fn missing_days_skips_empty_accounts_today_weekends_and_caps_lookback() {
    let account = AccountId::new(7);
    let now = kst_at(calendar_date(2026, 3, 10), 9);

    assert_eq!(
        missing_for(SettledRowSet::new(account.clone()), &account, now),
        Vec::new()
    );
    assert_eq!(
        missing_for(
            settled_deposit_on(&account, calendar_date(2026, 3, 10)),
            &account,
            now
        ),
        Vec::new()
    );
    assert_eq!(
        missing_for(
            settled_deposit_on(&account, calendar_date(2026, 3, 6)),
            &account,
            now
        ),
        vec![calendar_date(2026, 3, 6), calendar_date(2026, 3, 9)]
    );

    let capped_days = missing_for(
        settled_deposit_on(&account, calendar_date(2023, 1, 2)),
        &account,
        now,
    );
    assert!(
        capped_days
            .first()
            .is_some_and(|first| *first >= calendar_date(2025, 3, 9)),
        "상한 밖 무한 과거를 잡지 않는다: {:?}",
        capped_days.first()
    );
    assert_eq!(capped_days.last().copied(), Some(calendar_date(2026, 3, 9)));
}

#[derive(Default)]
struct CountingFeed {
    transactions: AtomicUsize,
    cash: AtomicUsize,
    candles: AtomicUsize,
    transaction_failures: AtomicUsize,
    cash_failures: AtomicUsize,
}

fn take_failure(left: &AtomicUsize) -> Option<usize> {
    left.try_update(Ordering::SeqCst, Ordering::SeqCst, |count| {
        count.checked_sub(1)
    })
    .ok()
}

fn complete_empty(account: &AccountId, window: SettlementWindow) -> TransactionRead {
    TransactionRead::Complete(
        application::CompleteTransactionObservation::after_last_page_without_quarantine(
            account.clone(),
            window,
            domain::TransactionFilter::all(),
            application::ObservedTransactionBatch::try_new(Vec::new()).expect("배치"),
            domain::CompletionAttestation::AllPagesAndAllMatchingPendingReceived,
        )
        .expect("완전 응답"),
    )
}

impl PerformanceFeed for CountingFeed {
    fn transactions<'a>(
        &'a self,
        account: &'a AccountId,
        window: SettlementWindow,
    ) -> BoxFuture<'a, Result<TransactionRead, PortError>> {
        let _seen = self.transactions.fetch_add(1, Ordering::SeqCst);
        Box::pin(ready(match take_failure(&self.transaction_failures) {
            Some(_left) => Err(denied(ReadEndpoint::Transactions)),
            None => Ok(complete_empty(account, window)),
        }))
    }

    fn calendar_on(
        &self,
        _market: KnownMarket,
        _date: CalendarDate,
    ) -> BoxFuture<'_, Result<MarketCalendar, PortError>> {
        Box::pin(ready(Err(denied(ReadEndpoint::Calendar))))
    }

    fn fx_at(&self, _at: Timestamp) -> BoxFuture<'_, Result<FxRate, PortError>> {
        Box::pin(ready(Err(denied(ReadEndpoint::FxRate))))
    }

    fn buying_power<'a>(
        &'a self,
        _account: &'a AccountId,
        currency: Currency,
    ) -> BoxFuture<'a, Result<domain::BuyingPower, PortError>> {
        let _seen = self.cash.fetch_add(1, Ordering::SeqCst);
        Box::pin(ready(match take_failure(&self.cash_failures) {
            Some(_left) => Err(denied(ReadEndpoint::BuyingPower)),
            None => Ok(domain::BuyingPower::new(money("100", currency), at(86_400))),
        }))
    }

    fn daily_candles<'a>(
        &'a self,
        _instrument: &'a QuoteInstrument,
        _window: TimeInterval,
    ) -> BoxFuture<'a, Result<Vec<Candle>, PortError>> {
        let _seen = self.candles.fetch_add(1, Ordering::SeqCst);
        Box::pin(ready(Ok(Vec::new())))
    }
}

#[test]
fn a_rejected_rate_keeps_cached_candles_and_only_a_missing_price_drops_them() {
    use application::PerformanceHistorySource as _;
    let feed = Arc::new(CountingFeed::default());
    let shared: Arc<dyn PerformanceFeed> = Arc::<CountingFeed>::clone(&feed);
    let history = FeedHistory::new(shared, Arc::new(Fixed));
    let day = feb(6);
    let window = SettlementWindow::try_new(day, day).expect("하루 구간");
    let fetch =
        || tauri::async_runtime::block_on(history.histories(&rows(), window)).expect("일봉 이력");
    let _first = fetch();
    assert_eq!(feed.candles.load(Ordering::SeqCst), 2, "종목마다 한 번");
    for reason in [
        domain::SnapshotError::MissingFx,
        domain::SnapshotError::InvalidFx,
        domain::SnapshotError::MissingCash,
    ] {
        tauri::async_runtime::block_on(
            history.invalidate_day(day, &application::PerformanceRunError::EdgeDay(day, reason)),
        );
        let _again = fetch();
        assert_eq!(
            feed.candles.load(Ordering::SeqCst),
            2,
            "{reason:?} 실패는 일봉을 다시 받지 않는다"
        );
    }
    tauri::async_runtime::block_on(history.invalidate_day(
        day,
        &application::PerformanceRunError::EdgeDay(day, domain::SnapshotError::MissingPrice),
    ));
    let _refetched = fetch();
    assert_eq!(
        feed.candles.load(Ordering::SeqCst),
        4,
        "시세 누락은 일봉을 다시 받는다"
    );
}

#[test]
fn a_backfill_run_reads_transactions_and_cash_once_per_account_until_it_ends() {
    use application::PerformanceHistorySource as _;
    let feed = Arc::new(CountingFeed::default());
    let shared: Arc<dyn PerformanceFeed> = Arc::<CountingFeed>::clone(&feed);
    let history = FeedHistory::new(shared, Arc::new(Fixed));
    let account = AccountId::new(7);
    let other = AccountId::new(8);
    let source = super::BackfillDayHistory(&history);
    let read_all = |who: &AccountId| {
        tauri::async_runtime::block_on(async {
            let _transactions = source.complete_transactions(who).await;
            let _krw = source.reported_cash(who, Currency::Krw).await;
            let _usd = source.reported_cash(who, Currency::Usd).await;
        });
    };
    read_all(&account);
    read_all(&account);
    assert_eq!(
        feed.transactions.load(Ordering::SeqCst),
        2,
        "실행 밖은 매번 읽는다"
    );
    assert_eq!(feed.cash.load(Ordering::SeqCst), 4);

    tauri::async_runtime::block_on(history.begin_backfill_run());
    for _day in 0_u8..5_u8 {
        read_all(&account);
    }
    read_all(&other);
    assert_eq!(
        feed.transactions.load(Ordering::SeqCst),
        4,
        "실행 안에서는 계좌마다 한 번만 읽는다"
    );
    assert_eq!(feed.cash.load(Ordering::SeqCst), 8, "통화마다 한 번");

    tauri::async_runtime::block_on(history.begin_backfill_run());
    read_all(&account);
    assert_eq!(
        feed.transactions.load(Ordering::SeqCst),
        5,
        "다음 실행은 새로 읽는다"
    );
    tauri::async_runtime::block_on(history.end_backfill_run());
    read_all(&account);
    assert_eq!(feed.transactions.load(Ordering::SeqCst), 6);
    assert_eq!(feed.cash.load(Ordering::SeqCst), 12);
}

#[test]
fn an_invalid_candle_also_drops_the_cached_candles() {
    use application::PerformanceHistorySource as _;
    let feed = Arc::new(CountingFeed::default());
    let shared: Arc<dyn PerformanceFeed> = Arc::<CountingFeed>::clone(&feed);
    let history = FeedHistory::new(shared, Arc::new(Fixed));
    let day = feb(6);
    let window = SettlementWindow::try_new(day, day).expect("하루 구간");
    let _first = tauri::async_runtime::block_on(history.histories(&rows(), window)).expect("이력");
    tauri::async_runtime::block_on(history.invalidate_day(
        day,
        &application::PerformanceRunError::EdgeDay(day, domain::SnapshotError::InvalidCandle),
    ));
    let _again = tauri::async_runtime::block_on(history.histories(&rows(), window)).expect("이력");
    assert_eq!(
        feed.candles.load(Ordering::SeqCst),
        4,
        "잘못된 일봉은 일봉을 다시 받는다"
    );
}

#[test]
fn a_failed_or_empty_read_in_a_backfill_run_is_read_again_for_the_next_day() {
    use application::PerformanceHistorySource as _;
    let feed = Arc::new(CountingFeed {
        transaction_failures: AtomicUsize::new(1),
        cash_failures: AtomicUsize::new(2),
        ..CountingFeed::default()
    });
    let shared: Arc<dyn PerformanceFeed> = Arc::<CountingFeed>::clone(&feed);
    let history = FeedHistory::new(shared, Arc::new(Fixed));
    let account = AccountId::new(7);
    let source = super::BackfillDayHistory(&history);
    let read_day = || {
        tauri::async_runtime::block_on(async {
            (
                source.complete_transactions(&account).await.is_ok(),
                source
                    .reported_cash(&account, Currency::Krw)
                    .await
                    .is_some(),
                source
                    .reported_cash(&account, Currency::Usd)
                    .await
                    .is_some(),
            )
        })
    };
    tauri::async_runtime::block_on(history.begin_backfill_run());
    assert_eq!(read_day(), (false, false, false), "첫날은 일시 장애");
    assert_eq!(
        read_day(),
        (true, true, true),
        "실패와 빈 값은 기억하지 않고 다음 날 다시 읽는다"
    );
    assert_eq!(read_day(), (true, true, true));
    assert_eq!(feed.transactions.load(Ordering::SeqCst), 2);
    assert_eq!(feed.cash.load(Ordering::SeqCst), 4, "받은 값만 기억한다");
}

#[test]
fn the_book_begins_and_ends_a_backfill_run() {
    use application::PerformanceHistorySource as _;
    let feed = Arc::new(CountingFeed::default());
    let shared: Arc<dyn PerformanceFeed> = Arc::<CountingFeed>::clone(&feed);
    let clock: Arc<dyn Clock> = Arc::new(Fixed);
    let book = PerformanceBook::new(
        Arc::new(FeedHistory::new(shared, Arc::clone(&clock))),
        clock,
    );
    let account = AccountId::new(7);
    let source = super::BackfillDayHistory(book.history.as_ref());
    let read = || {
        tauri::async_runtime::block_on(async {
            let _transactions = source.complete_transactions(&account).await;
            let _cash = source.reported_cash(&account, Currency::Krw).await;
        });
    };
    tauri::async_runtime::block_on(book.begin_backfill_run());
    read();
    read();
    assert_eq!(feed.transactions.load(Ordering::SeqCst), 1);
    tauri::async_runtime::block_on(book.end_backfill_run());
    read();
    read();
    assert_eq!(
        (
            feed.transactions.load(Ordering::SeqCst),
            feed.cash.load(Ordering::SeqCst)
        ),
        (3, 3),
        "끝난 실행은 기억을 버린다"
    );
}
