use crate::ipc::state::BoxFuture;
use crate::performance_book::{FeedHistory, PerformanceBook, PerformanceFeed};
use crate::platform::scheduled_ports::{
    missing_days_across_accounts, recompute_day_across_accounts,
};
use application::{
    AccessDenial, CompleteTransactionObservation, EventBus, EventSubscriber, HttpStatus,
    ObservedTransaction, ObservedTransactionBatch, PortError, PortErrorKind, PortfolioRepository,
    RawTransactionRow, ReadEndpoint, RecordOutcome, SettledRowsSource, SystemPortError,
    TransactionRead, ValuationRepository, WriteCompleted,
};
use domain::{
    AccountId, AssetClass, BuyingPower, CalendarDate, CalendarYear, Cancellation, Candle,
    CandleObservation, CandlePeriod, CandleStatus, CandleTime, CompletionAttestation, Currency,
    DayNumber, DomainEvent, DomainEventKind, FxPair, FxRate, FxRateKind, FxSource, InstrumentId,
    KnownMarket, Market, MarketCalendar, Money, MonthNumber, Nanosecond, NumericInput,
    OffsetSeconds, Ohlcv, Portfolio, Price, PriceAdjustment, Quantity, QuoteInstrument,
    SettledRowSet, Settlement, SettlementWindow, SpanSeconds, StoredTransaction, Symbol,
    SyncRecord, TimeInterval, TimeSpan, Timestamp, Transaction, TransactionBatch, TransactionData,
    TransactionFilter, TransactionKind, TransactionPrice, UnixSeconds, ValuationSnapshot,
    valuation_time,
};
use scheduler::TodayValuation;
use scheduler::{
    DailyValuationJob, DailyValuationPort, DisabledAiJobQueue, ExchangeMarketCalendar, JobError,
    JobRegistry, JobRunDetail, JobRunOutcome, ScheduledJob, ScheduledJobId, Scheduler,
    SchedulerOptions, TransactionSyncPort, TransactionSyncTally, TransactionsSyncJob,
};
use std::collections::{BTreeMap, BTreeSet};
use std::future::ready;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use testkit_ports::SteppedClock;

const KST_OFFSET: i32 = 32_400;

fn date(year: i32, month: u8, day: u8) -> CalendarDate {
    CalendarDate::from_parts(
        CalendarYear::new(year),
        MonthNumber::new(month),
        DayNumber::new(day),
    )
    .expect("날짜")
}

fn kst(day: CalendarDate, hours: u64) -> Timestamp {
    let midnight = day
        .start_at_offset(OffsetSeconds::new(KST_OFFSET))
        .expect("자정");
    let offset = TimeSpan::try_new(
        SpanSeconds::new(hours.checked_mul(3_600).expect("초")),
        Nanosecond::new(0),
    )
    .expect("기간");
    midnight.checked_add(offset).expect("시각")
}

fn kst_unix(unix_seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(unix_seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(KST_OFFSET),
    )
    .expect("시각")
}

fn money(text: &str, currency: Currency) -> Money {
    Money::parse(&NumericInput::try_new(text).expect("입력"), currency).expect("금액")
}

fn price(text: &str, currency: Currency) -> Price {
    Price::try_new(money(text, currency)).expect("가격")
}

fn qty(text: &str) -> Quantity {
    Quantity::parse(&NumericInput::try_new(text).expect("입력")).expect("수량")
}

fn unavailable(endpoint: ReadEndpoint) -> PortError {
    PortError::new(
        endpoint,
        HttpStatus::NotReceived,
        PortErrorKind::AccessDenied(AccessDenial::InvalidCredentials),
    )
}

fn deposit_row(currency: Currency, day: CalendarDate, amount: &str) -> Transaction {
    Transaction::try_new(TransactionData {
        kind: TransactionKind::Deposit,
        market: match currency {
            Currency::Krw => Market::Kr,
            Currency::Usd => Market::Us,
        },
        currency,
        symbol: None,
        asset_class: None,
        isin: None,
        quantity: None,
        filled_price: None,
        amount: Some(money(amount, currency)),
        commission: money("0", currency),
        tax: money("0", currency),
        net_amount: Some(money(amount, currency)),
        exchange_rate: None,
        settlement_date: day,
        settlement: Settlement::Settled,
        transaction_time: Some(kst(day, 10)),
        cancellation: Cancellation::Regular,
    })
    .expect("입금")
}

fn buy_row(
    market: KnownMarket,
    symbol: &str,
    day: CalendarDate,
    quantity: &str,
    unit_price: &str,
) -> Transaction {
    let currency = match market {
        KnownMarket::Kr => Currency::Krw,
        KnownMarket::Us => Currency::Usd,
    };
    Transaction::try_new(TransactionData {
        kind: TransactionKind::Buy,
        market: Market::from(market),
        currency,
        symbol: Some(Symbol::try_new(symbol).expect("심볼")),
        asset_class: Some(AssetClass::Stock),
        isin: None,
        quantity: Some(qty(quantity)),
        filled_price: Some(TransactionPrice::try_new(money(unit_price, currency)).expect("체결가")),
        amount: Some(money(unit_price, currency)),
        commission: money("0", currency),
        tax: money("0", currency),
        net_amount: Some(money(unit_price, currency)),
        exchange_rate: None,
        settlement_date: day,
        settlement: Settlement::Settled,
        transaction_time: Some(kst(day, 10)),
        cancellation: Cancellation::Regular,
    })
    .expect("매수")
}

fn daily_candle(
    instrument: &InstrumentId,
    day: CalendarDate,
    currency: Currency,
    close: &str,
    collected_at: Timestamp,
) -> Candle {
    let day_start = day
        .start_at_offset(OffsetSeconds::new(0))
        .expect("UTC 자정");
    let value = price(close, currency);
    Candle::try_new(
        instrument.clone(),
        CandleTime::try_new(day_start, CandlePeriod::Daily).expect("일봉 시각"),
        PriceAdjustment::Raw,
        Ohlcv::try_new(value, value, value, value, qty("100")).expect("OHLCV"),
        CandleObservation::new(collected_at, CandleStatus::Finalized),
    )
    .expect("일봉")
}

#[derive(Default)]
struct InMemoryStore {
    rows: RwLock<BTreeMap<AccountId, SettledRowSet>>,
    snapshots: RwLock<BTreeMap<AccountId, Vec<ValuationSnapshot>>>,
    portfolios: RwLock<BTreeMap<AccountId, SyncRecord<Portfolio>>>,
}

impl InMemoryStore {
    fn seed_transactions(
        &self,
        account: &AccountId,
        transactions: &[Transaction],
        recorded_at: Timestamp,
    ) {
        let stored = transactions
            .iter()
            .cloned()
            .map(|item| StoredTransaction::try_restore(item, recorded_at, None).expect("저장 행"))
            .collect();
        let set = SettledRowSet::try_restore(
            account.clone(),
            stored,
            TransactionBatch::try_new(Vec::new()).expect("목록"),
            Some(recorded_at),
        )
        .expect("행 집합");
        if let Ok(mut guard) = self.rows.write() {
            let _previous = guard.insert(account.clone(), set);
        }
    }

    fn snapshots_of(&self, account: &AccountId) -> Vec<ValuationSnapshot> {
        self.snapshots
            .read()
            .expect("스냅샷 잠금")
            .get(account)
            .map_or_else(Vec::new, Vec::clone)
    }
}

impl SettledRowsSource for InMemoryStore {
    fn settled_rows(
        &self,
        account: &AccountId,
    ) -> impl Future<Output = Result<SettledRowSet, SystemPortError>> + Send {
        let rows = self
            .rows
            .read()
            .ok()
            .and_then(|guard| guard.get(account).cloned())
            .unwrap_or_else(|| SettledRowSet::new(account.clone()));
        ready(Ok(rows))
    }
}

impl ValuationRepository for InMemoryStore {
    fn append(
        &self,
        account: &AccountId,
        snapshot: &ValuationSnapshot,
    ) -> impl Future<Output = Result<RecordOutcome, SystemPortError>> + Send {
        let outcome = if let Ok(mut guard) = self.snapshots.write() {
            let entry = guard.entry(account.clone()).or_default();
            if entry.contains(snapshot) {
                RecordOutcome::AlreadyRecorded
            } else {
                entry.push(snapshot.clone());
                RecordOutcome::Recorded
            }
        } else {
            RecordOutcome::AlreadyRecorded
        };
        ready(Ok(outcome))
    }

    fn history(
        &self,
        account: &AccountId,
        window: TimeInterval,
    ) -> impl Future<Output = Result<Vec<ValuationSnapshot>, SystemPortError>> + Send {
        let mut found: Vec<ValuationSnapshot> = self
            .snapshots_of(account)
            .into_iter()
            .filter(|snapshot| {
                let valued = snapshot.valuation_at();
                valued >= window.start() && valued < window.end()
            })
            .collect();
        found.sort_by_key(ValuationSnapshot::valuation_at);
        ready(Ok(found))
    }
}

impl PortfolioRepository for InMemoryStore {
    fn record(
        &self,
        account: &AccountId,
        record: &SyncRecord<Portfolio>,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        if let Ok(mut guard) = self.portfolios.write() {
            let _previous = guard.insert(account.clone(), record.clone());
        }
        ready(Ok(WriteCompleted))
    }

    fn latest(
        &self,
        account: &AccountId,
    ) -> impl Future<Output = Result<Option<SyncRecord<Portfolio>>, SystemPortError>> + Send {
        let latest = self
            .portfolios
            .read()
            .ok()
            .and_then(|guard| guard.get(account).cloned());
        ready(Ok(latest))
    }
}

struct BackfillFeed {
    transactions: BTreeMap<AccountId, Vec<Transaction>>,
    closes: RwLock<BTreeMap<(String, CalendarDate), String>>,
    fx_rates: RwLock<BTreeMap<CalendarDate, i32>>,
    collected_at: Timestamp,
    candle_calls: AtomicUsize,
}

impl BackfillFeed {
    fn set_close(&self, symbol: &str, day: CalendarDate, close: &str) {
        if let Ok(mut guard) = self.closes.write() {
            let _previous = guard.insert((String::from(symbol), day), String::from(close));
        }
    }

    fn set_fx(&self, day: CalendarDate, rate: i32) {
        if let Ok(mut guard) = self.fx_rates.write() {
            let _previous = guard.insert(day, rate);
        }
    }

    fn candle_fetch_count(&self) -> usize {
        self.candle_calls.load(Ordering::SeqCst)
    }
}

impl PerformanceFeed for BackfillFeed {
    fn transactions<'a>(
        &'a self,
        account: &'a AccountId,
        window: SettlementWindow,
    ) -> BoxFuture<'a, Result<TransactionRead, PortError>> {
        let observed_rows: Vec<ObservedTransaction> = match self.transactions.get(account) {
            Some(rows) => rows
                .iter()
                .cloned()
                .map(|item| {
                    ObservedTransaction::new(item, RawTransactionRow::new(String::from("{}")))
                })
                .collect(),
            None => Vec::new(),
        };
        let batch = ObservedTransactionBatch::try_new(observed_rows).expect("배치");
        let complete = CompleteTransactionObservation::after_last_page_without_quarantine(
            account.clone(),
            window,
            TransactionFilter::all(),
            batch,
            CompletionAttestation::AllPagesAndAllMatchingPendingReceived,
        )
        .expect("완전 응답");
        Box::pin(ready(Ok(TransactionRead::Complete(complete))))
    }

    fn calendar_on(
        &self,
        market: KnownMarket,
        date: CalendarDate,
    ) -> BoxFuture<'_, Result<MarketCalendar, PortError>> {
        let probe = match market {
            KnownMarket::Kr => kst(date, 12),
            KnownMarket::Us => date
                .start_at_offset(OffsetSeconds::new(0))
                .expect("자정")
                .checked_add(
                    TimeSpan::try_new(SpanSeconds::new(15 * 3_600), Nanosecond::new(0))
                        .expect("오후"),
                )
                .expect("미국 정오"),
        };
        let calendar = scheduler::market_calendar_at(market, probe)
            .ok_or_else(|| unavailable(ReadEndpoint::Calendar));
        Box::pin(ready(calendar))
    }

    fn fx_at(&self, at: Timestamp) -> BoxFuture<'_, Result<FxRate, PortError>> {
        let day = at
            .date_at_offset(OffsetSeconds::new(KST_OFFSET))
            .expect("KST 날짜");
        let rate = self
            .fx_rates
            .read()
            .ok()
            .and_then(|guard| guard.get(&day).copied())
            .map_or_else(
                || Err(unavailable(ReadEndpoint::FxRate)),
                |value| {
                    let until = at.checked_add(TimeSpan::DAY).expect("다음날");
                    Ok(FxRate::parse(
                        &NumericInput::try_new(&value.to_string()).expect("환율 입력"),
                        FxPair::UsdKrw,
                        FxRateKind::Mid,
                        TimeInterval::try_new(at, until).expect("구간"),
                        FxSource::TossOpenApi,
                    )
                    .expect("환율"))
                },
            );
        Box::pin(ready(rate))
    }

    fn buying_power<'a>(
        &'a self,
        _account: &'a AccountId,
        _currency: Currency,
    ) -> BoxFuture<'a, Result<BuyingPower, PortError>> {
        Box::pin(ready(Err(unavailable(ReadEndpoint::BuyingPower))))
    }

    fn daily_candles<'a>(
        &'a self,
        instrument: &'a QuoteInstrument,
        _window: TimeInterval,
    ) -> BoxFuture<'a, Result<Vec<Candle>, PortError>> {
        let _seen = self.candle_calls.fetch_add(1, Ordering::SeqCst);
        let symbol = instrument.symbol().as_str();
        let currency = instrument.currency();
        let candles = match self.closes.read() {
            Ok(guard) => guard
                .iter()
                .filter(|((known_symbol, _day), _close)| known_symbol == symbol)
                .map(|((_known, day), close)| {
                    daily_candle(
                        instrument.instrument_id(),
                        *day,
                        currency,
                        close,
                        self.collected_at,
                    )
                })
                .collect(),
            Err(_) => Vec::new(),
        };
        Box::pin(ready(Ok(candles)))
    }
}

#[derive(Default)]
struct RecordingEvents {
    accounts: RwLock<Vec<AccountId>>,
}

struct RecordingEventsHandle(Arc<RecordingEvents>);

impl EventSubscriber for RecordingEventsHandle {
    fn on_event(&self, event: &DomainEvent) -> Result<(), application::SubscriberFailure> {
        if let DomainEvent::ValuationSnapshotTaken(account) = event
            && let Ok(mut guard) = self.0.accounts.write()
        {
            guard.push(account.clone());
        }
        Ok(())
    }
}

struct BackfillPort {
    store: Arc<InMemoryStore>,
    book: Arc<PerformanceBook>,
    accounts: Vec<AccountId>,
    events: Arc<EventBus>,
}

impl DailyValuationPort for BackfillPort {
    fn record_today(
        &self,
        _now: Timestamp,
    ) -> impl Future<Output = Result<TodayValuation, JobError>> + Send {
        ready(Ok(TodayValuation::Recorded))
    }

    async fn missing_days(&self, now: Timestamp) -> Result<Vec<CalendarDate>, JobError> {
        missing_days_across_accounts(
            self.store.as_ref(),
            self.store.as_ref(),
            &self.accounts,
            now,
        )
        .await
    }

    async fn recompute_day(&self, day: CalendarDate) -> Result<(), JobError> {
        recompute_day_across_accounts(
            self.book.as_ref(),
            (self.store.as_ref(), self.store.as_ref()),
            &self.accounts,
            self.events.as_ref(),
            day,
        )
        .await
    }
}

struct BackfillHarness {
    clock: Arc<SteppedClock>,
    feed: Arc<BackfillFeed>,
    store: Arc<InMemoryStore>,
    events: Arc<RecordingEvents>,
    port: Arc<BackfillPort>,
}

impl BackfillHarness {
    fn new(
        now: Timestamp,
        accounts: Vec<(AccountId, Vec<Transaction>)>,
        closes: &[(&str, CalendarDate, &str)],
        fx_rates: &[(CalendarDate, i32)],
    ) -> Self {
        let clock = Arc::new(SteppedClock::new(now));
        let store = Arc::new(InMemoryStore::default());
        let mut account_ids = Vec::new();
        let mut tx_map = BTreeMap::new();
        for (account, rows) in accounts {
            if !rows.is_empty() {
                store.seed_transactions(&account, &rows, now);
            }
            account_ids.push(account.clone());
            let _previous = tx_map.insert(account, rows);
        }
        let mut close_map = BTreeMap::new();
        for &(symbol, day, close) in closes {
            let _previous = close_map.insert((String::from(symbol), day), String::from(close));
        }
        let mut fx_map = BTreeMap::new();
        for &(day, rate) in fx_rates {
            let _previous = fx_map.insert(day, rate);
        }
        let feed = Arc::new(BackfillFeed {
            transactions: tx_map,
            closes: RwLock::new(close_map),
            fx_rates: RwLock::new(fx_map),
            collected_at: now,
            candle_calls: AtomicUsize::new(0),
        });
        let shared_clock: Arc<dyn application::Clock> = Arc::<SteppedClock>::clone(&clock);
        let shared_feed: Arc<dyn PerformanceFeed> = Arc::<BackfillFeed>::clone(&feed);
        let book = Arc::new(PerformanceBook::new(
            Arc::new(FeedHistory::new(shared_feed, Arc::clone(&shared_clock))),
            shared_clock,
        ));
        let events = Arc::new(RecordingEvents::default());
        let mut bus_builder = application::EventBusBuilder::default();
        let _subscription = bus_builder.subscribe(
            BTreeSet::from([DomainEventKind::ValuationSnapshotTaken]),
            RecordingEventsHandle(Arc::clone(&events)),
        );
        let port = Arc::new(BackfillPort {
            store: Arc::clone(&store),
            book,
            accounts: account_ids,
            events: Arc::new(bus_builder.build()),
        });
        Self {
            clock,
            feed,
            store,
            events,
            port,
        }
    }

    fn snapshot_dates(&self, account: &AccountId) -> Vec<CalendarDate> {
        let mut dates: Vec<CalendarDate> = self
            .store
            .snapshots_of(account)
            .iter()
            .map(ValuationSnapshot::settlement_date)
            .collect();
        dates.sort_unstable();
        dates
    }
}

fn assert_execution_failed<T: std::fmt::Debug>(result: Result<T, JobError>, label: &str) {
    match result {
        Err(JobError::ExecutionFailed(_)) => {}
        other => panic!("{label}: {other:?}"),
    }
}

fn fx_days(days: &[CalendarDate], rate: i32) -> Vec<(CalendarDate, i32)> {
    days.iter().map(|&day| (day, rate)).collect()
}

#[test]
fn daily_valuation_backfills_multiple_missing_days_in_order_and_is_idempotent() {
    let account = AccountId::new(77);
    let now = kst(date(2026, 3, 10), 9);
    let start = date(2026, 3, 4);
    let expected = vec![
        date(2026, 3, 4),
        date(2026, 3, 5),
        date(2026, 3, 6),
        date(2026, 3, 9),
    ];
    let transactions = vec![
        deposit_row(Currency::Krw, start, "100000"),
        buy_row(KnownMarket::Kr, "005930", start, "1", "70000"),
    ];
    let closes = [
        ("005930", date(2026, 3, 4), "71000"),
        ("005930", date(2026, 3, 5), "72000"),
        ("005930", date(2026, 3, 6), "73000"),
        ("005930", date(2026, 3, 9), "74000"),
    ];
    let harness = BackfillHarness::new(
        now,
        vec![(account.clone(), transactions)],
        &closes,
        &fx_days(&expected, 1350),
    );
    tauri::async_runtime::block_on(async {
        assert_eq!(harness.port.missing_days(now).await, Ok(expected.clone()));
        let job = DailyValuationJob::new(Arc::clone(&harness.port));
        let detail = job.run(now).await.expect("백필 실행");
        assert_eq!(detail, JobRunDetail::new("valuation_recorded", 4));
        assert_eq!(harness.snapshot_dates(&account), expected);
        assert_eq!(harness.feed.candle_fetch_count(), 1);
        assert_eq!(harness.port.missing_days(now).await, Ok(Vec::new()));
        assert_eq!(harness.events.accounts.read().expect("이벤트").len(), 4);

        let later = kst(date(2026, 3, 10), 10);
        harness.clock.advance_to(later).expect("시계 전진");
        assert_eq!(harness.port.recompute_day(date(2026, 3, 5)).await, Ok(()));
        let rerun = job.run(later).await.expect("재실행 멱등");
        assert_eq!(rerun, JobRunDetail::new("valuation_recorded", 0));
        assert_eq!(harness.store.snapshots_of(&account).len(), 4);
    });
}

#[test]
fn daily_valuation_backfill_refuses_fake_snapshot_on_missing_price_and_retries_later() {
    let account = AccountId::new(77);
    let now = kst(date(2026, 3, 10), 9);
    let start = date(2026, 3, 4);
    let days = [
        date(2026, 3, 4),
        date(2026, 3, 5),
        date(2026, 3, 6),
        date(2026, 3, 9),
    ];
    let transactions = vec![
        deposit_row(Currency::Krw, start, "100000"),
        buy_row(KnownMarket::Kr, "005930", start, "1", "70000"),
    ];
    let closes = [
        ("005930", date(2026, 3, 4), "71000"),
        ("005930", date(2026, 3, 5), "72000"),
        ("005930", date(2026, 3, 9), "74000"),
    ];
    let harness = BackfillHarness::new(
        now,
        vec![(account.clone(), transactions)],
        &closes,
        &fx_days(&days, 1350),
    );
    tauri::async_runtime::block_on(async {
        let job = DailyValuationJob::new(Arc::clone(&harness.port));
        assert_execution_failed(job.run(now).await, "시세 누락은 실패로 보고해야 한다");
        assert_eq!(
            harness.snapshot_dates(&account),
            vec![date(2026, 3, 4), date(2026, 3, 5), date(2026, 3, 9)]
        );
        assert_eq!(
            harness.port.missing_days(now).await,
            Ok(vec![date(2026, 3, 6)])
        );

        harness.feed.set_close("005930", date(2026, 3, 6), "73000");
        let retry = job.run(now).await.expect("시세 복구 뒤 재시도");
        assert_eq!(retry, JobRunDetail::new("valuation_recorded", 1));
        assert_eq!(harness.store.snapshots_of(&account).len(), 4);
        assert_eq!(harness.port.missing_days(now).await, Ok(Vec::new()));
    });
}

#[test]
fn daily_valuation_backfill_refuses_carried_fx_after_prior_day_success_and_retries_when_fx_returns()
{
    let account = AccountId::new(88);
    let now = kst(date(2026, 3, 6), 9);
    let day_one = date(2026, 3, 4);
    let day_two = date(2026, 3, 5);
    let transactions = vec![
        deposit_row(Currency::Usd, day_one, "1000"),
        buy_row(KnownMarket::Us, "AAPL", day_one, "1", "200"),
    ];
    let closes = [
        ("AAPL", date(2026, 3, 3), "199"),
        ("AAPL", day_one, "201"),
        ("AAPL", day_two, "202"),
    ];
    let harness = BackfillHarness::new(
        now,
        vec![(account.clone(), transactions)],
        &closes,
        &[(day_one, 1_350_i32)],
    );
    tauri::async_runtime::block_on(async {
        let job = DailyValuationJob::new(Arc::clone(&harness.port));
        assert_execution_failed(
            job.run(now).await,
            "D2 환율 누락 시 이월 환율로 확정하지 않고 실패해야 한다",
        );
        assert_eq!(harness.snapshot_dates(&account), vec![day_one]);
        assert_eq!(harness.port.missing_days(now).await, Ok(vec![day_two]));

        harness.feed.set_fx(day_two, 1360);
        let retry = job.run(now).await.expect("D2 환율 복구 뒤 재시도");
        assert_eq!(retry, JobRunDetail::new("valuation_recorded", 1));
        assert_eq!(harness.snapshot_dates(&account), vec![day_one, day_two]);
        assert_eq!(harness.port.missing_days(now).await, Ok(Vec::new()));
    });
}

#[test]
fn daily_valuation_backfill_skips_new_and_inactive_accounts_before_their_activity_start() {
    let older = AccountId::new(101);
    let newer = AccountId::new(102);
    let inactive = AccountId::new(103);
    let now = kst(date(2026, 3, 10), 9);
    let days = [
        date(2026, 3, 4),
        date(2026, 3, 5),
        date(2026, 3, 6),
        date(2026, 3, 9),
    ];
    let older_rows = vec![
        deposit_row(Currency::Krw, date(2026, 3, 4), "100000"),
        buy_row(KnownMarket::Kr, "005930", date(2026, 3, 4), "1", "70000"),
    ];
    let newer_rows = vec![deposit_row(Currency::Krw, date(2026, 3, 9), "50000")];
    let closes = [
        ("005930", date(2026, 3, 4), "71000"),
        ("005930", date(2026, 3, 5), "72000"),
        ("005930", date(2026, 3, 6), "73000"),
        ("005930", date(2026, 3, 9), "74000"),
    ];
    let harness = BackfillHarness::new(
        now,
        vec![
            (older.clone(), older_rows),
            (newer.clone(), newer_rows),
            (inactive.clone(), Vec::new()),
        ],
        &closes,
        &fx_days(&days, 1350),
    );
    tauri::async_runtime::block_on(async {
        let job = DailyValuationJob::new(Arc::clone(&harness.port));
        let detail = job.run(now).await.expect("다중 계좌 백필");
        assert_eq!(detail, JobRunDetail::new("valuation_recorded", 4));
        assert_eq!(harness.snapshot_dates(&older), days.to_vec());
        assert_eq!(harness.snapshot_dates(&newer), vec![date(2026, 3, 9)]);
        assert_eq!(harness.snapshot_dates(&inactive), Vec::new());
        assert_eq!(harness.port.missing_days(now).await, Ok(Vec::new()));
    });
}

#[test]
fn daily_valuation_backfill_rejects_today_or_future_dates() {
    let account = AccountId::new(99);
    let now = kst(date(2026, 3, 10), 9);
    let rows = vec![deposit_row(Currency::Krw, date(2026, 3, 9), "100000")];
    let harness = BackfillHarness::new(
        now,
        vec![(account.clone(), rows)],
        &[],
        &[(date(2026, 3, 9), 1_350_i32)],
    );
    tauri::async_runtime::block_on(async {
        for blocked_day in [date(2026, 3, 10), date(2026, 3, 11)] {
            assert_execution_failed(
                harness.port.recompute_day(blocked_day).await,
                "오늘·미래 날짜는 백필 거부",
            );
        }
        assert_eq!(harness.store.snapshots_of(&account).len(), 0);
        assert!(valuation_time(date(2026, 3, 9)) < now, "과거 평가 시각");
    });
}

struct NoopTransactionsSync;

impl TransactionSyncPort for NoopTransactionsSync {
    fn sync_all(
        &self,
        _now: Timestamp,
    ) -> impl Future<Output = Result<TransactionSyncTally, JobError>> + Send {
        ready(Ok(TransactionSyncTally::default()))
    }
}

#[test]
fn transactions_sync_with_exchange_calendar_skips_weekend_ticks_after_startup() {
    let saturday_afternoon = kst_unix(1_772_859_600);
    let thirty_minutes_later = kst_unix(1_772_861_400);
    let clock = Arc::new(SteppedClock::new(saturday_afternoon));
    let calendars: Arc<dyn scheduler::MarketCalendarSource> =
        Arc::new(ExchangeMarketCalendar::new(Arc::clone(&clock)));
    let mut registry = JobRegistry::new();
    registry
        .register(TransactionsSyncJob::new(
            Arc::new(NoopTransactionsSync),
            Arc::clone(&calendars),
        ))
        .expect("작업 등록");
    let scheduler = Scheduler::with_options(
        Arc::clone(&clock),
        Arc::new(DisabledAiJobQueue),
        registry,
        SchedulerOptions {
            calendars,
            ..SchedulerOptions::default()
        },
    )
    .expect("스케줄러");
    let startup = tauri::async_runtime::block_on(scheduler.tick_once());
    let startup_tx = startup
        .records
        .iter()
        .find(|record| record.id == ScheduledJobId::TransactionsSync)
        .expect("시작 거래 동기화");
    assert_eq!(
        startup_tx.outcome,
        JobRunOutcome::Executed(JobRunDetail::new("transactions_synced", 0))
    );
    clock.advance_to(thirty_minutes_later).expect("30분 뒤");
    let weekend_tick = tauri::async_runtime::block_on(scheduler.tick_once());
    let weekend_tx = weekend_tick
        .records
        .iter()
        .find(|record| record.id == ScheduledJobId::TransactionsSync)
        .expect("주말 거래 동기화");
    assert_eq!(
        weekend_tx.outcome,
        JobRunOutcome::Executed(JobRunDetail::new("market_closed", 0))
    );
}

struct CallCountingFeed {
    inner: Arc<BackfillFeed>,
    transactions: AtomicUsize,
    cash: AtomicUsize,
}

impl PerformanceFeed for CallCountingFeed {
    fn transactions<'a>(
        &'a self,
        account: &'a AccountId,
        window: SettlementWindow,
    ) -> BoxFuture<'a, Result<TransactionRead, PortError>> {
        let _seen = self.transactions.fetch_add(1, Ordering::SeqCst);
        self.inner.transactions(account, window)
    }

    fn calendar_on(
        &self,
        market: KnownMarket,
        date: CalendarDate,
    ) -> BoxFuture<'_, Result<MarketCalendar, PortError>> {
        self.inner.calendar_on(market, date)
    }

    fn fx_at(&self, at: Timestamp) -> BoxFuture<'_, Result<FxRate, PortError>> {
        self.inner.fx_at(at)
    }

    fn buying_power<'a>(
        &'a self,
        account: &'a AccountId,
        currency: Currency,
    ) -> BoxFuture<'a, Result<BuyingPower, PortError>> {
        let _seen = self.cash.fetch_add(1, Ordering::SeqCst);
        self.inner.buying_power(account, currency)
    }

    fn daily_candles<'a>(
        &'a self,
        instrument: &'a QuoteInstrument,
        window: TimeInterval,
    ) -> BoxFuture<'a, Result<Vec<Candle>, PortError>> {
        self.inner.daily_candles(instrument, window)
    }
}

struct RunScopedPort {
    store: Arc<InMemoryStore>,
    book: Arc<PerformanceBook>,
    accounts: Vec<AccountId>,
    events: EventBus,
}

impl DailyValuationPort for RunScopedPort {
    fn record_today(
        &self,
        _now: Timestamp,
    ) -> impl Future<Output = Result<TodayValuation, JobError>> + Send {
        ready(Ok(TodayValuation::Recorded))
    }

    async fn missing_days(&self, now: Timestamp) -> Result<Vec<CalendarDate>, JobError> {
        crate::platform::scheduled_ports::missing_days_for_backfill_run(
            self.book.as_ref(),
            (self.store.as_ref(), self.store.as_ref()),
            &self.accounts,
            now,
        )
        .await
    }

    async fn recompute_day(&self, day: CalendarDate) -> Result<(), JobError> {
        recompute_day_across_accounts(
            self.book.as_ref(),
            (self.store.as_ref(), self.store.as_ref()),
            &self.accounts,
            &self.events,
            day,
        )
        .await
    }

    async fn finish_backfill(&self) {
        self.book.end_backfill_run().await;
    }
}

fn failed_reason<T: std::fmt::Debug>(result: Result<T, JobError>) -> String {
    match result {
        Err(JobError::ExecutionFailed(reason)) => reason,
        other => panic!("실행 실패여야 한다: {other:?}"),
    }
}

struct RunScopedHarness {
    store: Arc<InMemoryStore>,
    inner: Arc<BackfillFeed>,
    feed: Arc<CallCountingFeed>,
    port: Arc<RunScopedPort>,
}

fn run_scoped_us_holding(account: &AccountId, now: Timestamp) -> RunScopedHarness {
    let start = date(2026, 3, 4);
    let rows = vec![
        deposit_row(Currency::Usd, start, "1000"),
        buy_row(KnownMarket::Us, "AAPL", start, "1", "200"),
    ];
    let mut closes = BTreeMap::new();
    for (day, close) in [
        (date(2026, 3, 3), "199"),
        (date(2026, 3, 4), "201"),
        (date(2026, 3, 5), "202"),
        (date(2026, 3, 6), "203"),
        (date(2026, 3, 9), "204"),
    ] {
        let _previous = closes.insert((String::from("AAPL"), day), String::from(close));
    }
    let store = Arc::new(InMemoryStore::default());
    store.seed_transactions(account, &rows, now);
    let inner = Arc::new(BackfillFeed {
        transactions: BTreeMap::from([(account.clone(), rows)]),
        closes: RwLock::new(closes),
        fx_rates: RwLock::new(BTreeMap::new()),
        collected_at: now,
        candle_calls: AtomicUsize::new(0),
    });
    let feed = Arc::new(CallCountingFeed {
        inner: Arc::clone(&inner),
        transactions: AtomicUsize::new(0),
        cash: AtomicUsize::new(0),
    });
    let clock: Arc<dyn application::Clock> = Arc::new(SteppedClock::new(now));
    let shared_feed: Arc<dyn PerformanceFeed> = Arc::<CallCountingFeed>::clone(&feed);
    let port = Arc::new(RunScopedPort {
        store: Arc::clone(&store),
        book: Arc::new(PerformanceBook::new(
            Arc::new(FeedHistory::new(shared_feed, Arc::clone(&clock))),
            clock,
        )),
        accounts: vec![account.clone()],
        events: EventBus::default(),
    });
    RunScopedHarness {
        store,
        inner,
        feed,
        port,
    }
}

#[test]
fn rejected_fx_days_do_not_refetch_candles_and_read_transactions_and_cash_once_per_run() {
    let account = AccountId::new(91);
    let now = kst(date(2026, 3, 10), 9);
    let days = [4, 5, 6, 9].map(|day| date(2026, 3, day)).to_vec();
    let RunScopedHarness {
        store,
        inner,
        feed,
        port,
    } = run_scoped_us_holding(&account, now);
    let counts = || {
        (
            inner.candle_fetch_count(),
            feed.transactions.load(Ordering::SeqCst),
            feed.cash.load(Ordering::SeqCst),
        )
    };
    tauri::async_runtime::block_on(async {
        let job = DailyValuationJob::new(Arc::clone(&port));
        let reason = failed_reason(job.run(now).await);
        assert!(reason.contains("MissingFx"), "환율 거부 사유: {reason}");
        assert!(
            reason.contains(&format!(
                "failed_days=4 first_failed_day={:?} last_failed_day={:?}",
                date(2026, 3, 4),
                date(2026, 3, 9)
            )),
            "실패한 날 수와 첫·마지막 날: {reason}"
        );
        assert_eq!(
            counts(),
            (1, 1, 8),
            "환율 거부로 일봉·거래내역을 날마다 다시 받지 않고, 받지 못한 현금은 날마다 다시 묻는다"
        );
        assert!(
            store.snapshots_of(&account).is_empty(),
            "이월 환율로 확정하지 않는다"
        );

        let _second = failed_reason(job.run(now).await);
        assert_eq!(
            counts(),
            (1, 2, 16),
            "다음 실행은 거래내역을 한 번 다시 읽는다"
        );

        for day in &days {
            inner.set_fx(*day, 1350);
        }
        let recovered = job.run(now).await.expect("환율 복구 뒤 재시도");
        assert_eq!(recovered, JobRunDetail::new("valuation_recorded", 4));
        assert_eq!(counts(), (1, 3, 24));
        assert_eq!(recorded_dates(&store, &account), days);
    });
}

fn recorded_dates(store: &InMemoryStore, account: &AccountId) -> Vec<CalendarDate> {
    let mut recorded: Vec<CalendarDate> = store
        .snapshots_of(account)
        .iter()
        .map(ValuationSnapshot::settlement_date)
        .collect();
    recorded.sort_unstable();
    recorded
}
