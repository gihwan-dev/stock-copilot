#[cfg(test)]
mod tests {
    use application::{
        AccessDenial, CompleteTransactionObservation, EventSubscriber, HttpStatus,
        ObservedTransaction, ObservedTransactionBatch, PortError, PortErrorKind, RawTransactionRow,
        ReadEndpoint, SecretValue, TransactionRead, TransactionSyncRecord,
        TransactionSyncRepository, ValuationRepository,
    };
    use domain::{
        AccountId, AssetClass, BuyingPower, CalendarDate, CalendarYear, Cancellation, Candle,
        CandleObservation, CandlePeriod, CandleStatus, CandleTime, CompletionAttestation, Currency,
        DayNumber, DomainEvent, DomainEventKind, FxPair, FxRate, FxRateKind, FxSource,
        InstrumentId, KnownMarket, Market, MarketCalendar, Money, MonthNumber, Nanosecond,
        NumericInput, OffsetSeconds, Ohlcv, Price, PriceAdjustment, Quantity, QuoteInstrument,
        SettledRowSet, Settlement, SettlementWindow, SpanSeconds, Symbol, TimeInterval, TimeSpan,
        Timestamp, Transaction, TransactionData, TransactionFilter, TransactionKind,
        TransactionPrice, UnixSeconds, ValuationSnapshot, valuation_time,
    };
    use scheduler::{
        DailyValuationJob, DailyValuationPort, DisabledAiJobQueue, ExchangeMarketCalendar,
        IntradayWatchInbox, JobError, JobRegistry, JobRunDetail, JobRunOutcome, ScheduledJob,
        ScheduledJobId, Scheduler, SchedulerOptions,
    };
    use src_tauri::broker_link::AccountSlot;
    use src_tauri::database::DatabaseFactory;
    use src_tauri::ipc::state::BoxFuture;
    use src_tauri::performance_book::{FeedHistory, PerformanceBook, PerformanceFeed};
    use src_tauri::platform::scheduled_ports::AppStoredJobs;
    use src_tauri::platform::scheduling::register_stored_jobs;
    use src_tauri::ports::{PortTypes, Ports};
    use src_tauri::unavailable::{Unavailable, UnavailableFeed};
    use std::collections::{BTreeMap, BTreeSet};
    use std::future::ready;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, RwLock};
    use store_sqlite::{
        Database, DatabasePath, SharedDatabase, SqlitePortfolioStore, SqliteRepositories,
    };
    use tauri::test::{mock_builder, mock_context, noop_assets};
    use testkit_ports::SteppedClock;

    const KST_OFFSET: i32 = 32_400;
    static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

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
            filled_price: Some(
                TransactionPrice::try_new(money(unit_price, currency)).expect("체결가"),
            ),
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

    #[derive(Clone, Copy)]
    enum FxSupply {
        Fixed(i32),
        Missing,
    }

    struct BackfillFeed {
        transactions: Vec<Transaction>,
        closes: RwLock<BTreeMap<(String, CalendarDate), String>>,
        fx: FxSupply,
        collected_at: Timestamp,
    }

    impl BackfillFeed {
        fn set_close(&self, symbol: &str, day: CalendarDate, close: &str) {
            if let Ok(mut guard) = self.closes.write() {
                let _previous = guard.insert((String::from(symbol), day), String::from(close));
            }
        }
    }

    impl PerformanceFeed for BackfillFeed {
        fn transactions<'a>(
            &'a self,
            account: &'a AccountId,
            window: SettlementWindow,
        ) -> BoxFuture<'a, Result<TransactionRead, PortError>> {
            let observed_rows: Vec<ObservedTransaction> = self
                .transactions
                .iter()
                .cloned()
                .map(|item| {
                    ObservedTransaction::new(item, RawTransactionRow::new(String::from("{}")))
                })
                .collect();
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
            let rate = match self.fx {
                FxSupply::Fixed(value) => {
                    let until = at.checked_add(TimeSpan::DAY).expect("다음날");
                    Ok(FxRate::parse(
                        &NumericInput::try_new(&value.to_string()).expect("환율 입력"),
                        FxPair::UsdKrw,
                        FxRateKind::Mid,
                        TimeInterval::try_new(at, until).expect("구간"),
                        FxSource::TossOpenApi,
                    )
                    .expect("환율"))
                }
                FxSupply::Missing => Err(unavailable(ReadEndpoint::FxRate)),
            };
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

    #[derive(Debug)]
    struct BackfillPorts;

    impl PortTypes for BackfillPorts {
        type BrokerRead = testkit_ports::scripted::ScriptedBrokerRead;
        type MarketInfo = Unavailable;
        type MacroSeries = Unavailable;
        type NewsFeed = UnavailableFeed;
        type Fundamentals = Unavailable;
        type AiProvider = testkit_ports::chat_fakes::ScriptedAiProvider;
        type ChatRepository = testkit_ports::chat_fakes::MemoryChatRepository;
        type ChatRunLedger = testkit_ports::chat_fakes::MemoryChatRunLedger;
        type ChatQueuePort = testkit_ports::chat_fakes::ScriptedChatQueue;
        type WarmChatRuntime = testkit_ports::chat_fakes::ScriptedWarmChatRuntime;
        type AiJobQueue = DisabledAiJobQueue;
        type PortfolioRepository = SqlitePortfolioStore;
        type TransactionRepository = Unavailable;
        type MarketDataRepository = Unavailable;
        type NewsRepository = Unavailable;
        type ThesisRepository = Unavailable;
        type EstimateRepository = Unavailable;
        type SignalRepository = Unavailable;
        type ProposalRepository = Unavailable;
        type ValuationRepository = Unavailable;
        type SettingsRepository = testkit_ports::memory::MemorySettingsRepository;
        type AuditLog = Unavailable;
        type SecretStore = testkit_ports::system_fakes::MemorySecretStore;
        type Clock = SteppedClock;
        type Notifier = Unavailable;
        type UserPresence = testkit_ports::ScriptedPresence;
    }

    fn backfill_ports(
        repositories: &SqliteRepositories,
        clock: Arc<SteppedClock>,
        events: Arc<application::EventBus>,
        accounts: Vec<AccountId>,
    ) -> Ports<BackfillPorts> {
        Ports {
            broker_read: Arc::new(testkit_ports::scripted::ScriptedBrokerRead::default()),
            market_info: Arc::new(Unavailable),
            macro_series: Arc::new(Unavailable),
            news_feeds: Vec::new(),
            fundamentals: Arc::new(Unavailable),
            ai_provider: Arc::new(testkit_ports::chat_fakes::ScriptedAiProvider::default()),
            chat_repository: Arc::new(testkit_ports::chat_fakes::MemoryChatRepository::default()),
            chat_ledger: Arc::new(testkit_ports::chat_fakes::MemoryChatRunLedger::default()),
            chat_queue: Arc::new(testkit_ports::chat_fakes::ScriptedChatQueue::default()),
            warm_chat: Arc::new(testkit_ports::chat_fakes::ScriptedWarmChatRuntime::default()),
            ai_jobs: Arc::new(DisabledAiJobQueue),
            portfolios: Arc::new(SqlitePortfolioStore::new(repositories.clone())),
            transactions: Arc::new(Unavailable),
            market_data: Arc::new(Unavailable),
            news: Arc::new(Unavailable),
            theses: Arc::new(Unavailable),
            estimates: Arc::new(Unavailable),
            signals: Arc::new(Unavailable),
            proposals: Arc::new(Unavailable),
            valuations: Arc::new(Unavailable),
            settings: Arc::new(testkit_ports::memory::MemorySettingsRepository::default()),
            audit: Arc::new(Unavailable),
            secrets: Arc::new(testkit_ports::system_fakes::MemorySecretStore::default()),
            clock,
            notifier: Arc::new(Unavailable),
            presence: Arc::new(testkit_ports::ScriptedPresence::new([], [])),
            events,
            saved_accounts: AccountSlot::with(accounts),
            database: Arc::new(DatabaseFactory(Box::new(|_path, _key| {
                Err(application::SystemPortError::new(
                    application::SystemPort::Repository,
                    application::SystemFailure::InvalidData,
                ))
            }))),
        }
    }

    struct BackfillHarness {
        account: AccountId,
        clock: Arc<SteppedClock>,
        feed: Arc<BackfillFeed>,
        events: Arc<RecordingEvents>,
        shared: SharedDatabase,
        repositories: SqliteRepositories,
        jobs: Arc<AppStoredJobs<tauri::test::MockRuntime, BackfillPorts>>,
        directory: PathBuf,
    }

    fn open_test_database(
        tag: &str,
        clock: &SteppedClock,
    ) -> (PathBuf, SharedDatabase, SqliteRepositories) {
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::SeqCst);
        let directory = PathBuf::from("../../../target/gap-pr4a")
            .join(format!("{tag}-{}-{sequence}", std::process::id()));
        let path = DatabasePath::new(directory.join("store.db"));
        src_tauri::database::prepare_directory(&path).expect("임시 폴더");
        let database =
            Database::open(&path, &SecretValue::new(vec![41_u8; 32]), clock).expect("SQLite 열기");
        let shared = SharedDatabase::new();
        tauri::async_runtime::block_on(async {
            assert!(shared.install(database).await.is_none());
        });
        let repositories = SqliteRepositories::new(shared.clone());
        (directory, shared, repositories)
    }

    impl BackfillHarness {
        fn new(
            tag: &str,
            now: Timestamp,
            transactions: Vec<Transaction>,
            closes: &[(&str, CalendarDate, &str)],
            fx: FxSupply,
        ) -> Self {
            let account = AccountId::new(77);
            let clock = Arc::new(SteppedClock::new(now));
            let (directory, shared, repositories) = open_test_database(tag, clock.as_ref());
            seed_transactions(&repositories, &account, &transactions, now);

            let mut close_map = BTreeMap::new();
            for &(symbol, day, close) in closes {
                let _previous = close_map.insert((String::from(symbol), day), String::from(close));
            }
            let feed = Arc::new(BackfillFeed {
                transactions,
                closes: RwLock::new(close_map),
                fx,
                collected_at: now,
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
            let ports = backfill_ports(
                &repositories,
                Arc::clone(&clock),
                Arc::new(bus_builder.build()),
                vec![account.clone()],
            );
            let app = mock_builder()
                .manage(ports)
                .manage(book)
                .build(mock_context(noop_assets()))
                .expect("모의 앱");
            let jobs = Arc::new(AppStoredJobs::new(
                app.handle().clone(),
                repositories.clone(),
            ));
            Self {
                account,
                clock,
                feed,
                events,
                shared,
                repositories,
                jobs,
                directory,
            }
        }

        async fn stored_snapshots(&self) -> Vec<ValuationSnapshot> {
            let window = TimeInterval::try_new(kst(date(2026, 3, 1), 0), kst(date(2026, 3, 20), 0))
                .expect("조회 구간");
            self.repositories
                .history(&self.account, window)
                .await
                .expect("이력 조회")
        }
    }

    impl Drop for BackfillHarness {
        fn drop(&mut self) {
            tauri::async_runtime::block_on(async {
                let _closed = self.shared.close().await;
            });
            let _removed = std::fs::remove_dir_all(&self.directory);
        }
    }

    fn seed_transactions(
        repositories: &SqliteRepositories,
        account: &AccountId,
        transactions: &[Transaction],
        now: Timestamp,
    ) {
        let Some(first_day) = transactions
            .iter()
            .map(|row| row.data().settlement_date)
            .min()
        else {
            return;
        };
        let last_day = transactions
            .iter()
            .map(|row| row.data().settlement_date)
            .max()
            .unwrap_or(first_day);
        let window = SettlementWindow::try_new(first_day, last_day).expect("결제 구간");
        let observed_rows: Vec<ObservedTransaction> = transactions
            .iter()
            .cloned()
            .map(|item| ObservedTransaction::new(item, RawTransactionRow::new(String::from("{}"))))
            .collect();
        let batch = ObservedTransactionBatch::try_new(observed_rows).expect("배치");
        let complete = CompleteTransactionObservation::after_last_page_without_quarantine(
            account.clone(),
            window,
            TransactionFilter::all(),
            batch,
            CompletionAttestation::AllPagesAndAllMatchingPendingReceived,
        )
        .expect("완전 응답");
        let previous = SettledRowSet::new(account.clone());
        let record = TransactionSyncRecord::from_observation(
            &previous,
            window,
            now,
            Ok(TransactionRead::Complete(complete)),
        );
        tauri::async_runtime::block_on(async {
            let _written = repositories
                .record_sync(account, &previous, None, &record)
                .await
                .expect("거래 저장");
        });
    }

    #[test]
    fn daily_valuation_backfills_multiple_missing_days_in_order_and_is_idempotent() {
        let now = kst(date(2026, 3, 10), 9);
        let start = date(2026, 3, 4);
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
        let harness =
            BackfillHarness::new("ordered", now, transactions, &closes, FxSupply::Fixed(1350));
        let expected = vec![
            date(2026, 3, 4),
            date(2026, 3, 5),
            date(2026, 3, 6),
            date(2026, 3, 9),
        ];
        tauri::async_runtime::block_on(async {
            assert_eq!(harness.jobs.missing_days(now).await, Ok(expected.clone()));
            let job = DailyValuationJob::new(Arc::clone(&harness.jobs));
            let detail = job.run(now).await.expect("백필 실행");
            assert_eq!(detail, JobRunDetail::new("valuation_recorded", 4));
            let saved = harness.stored_snapshots().await;
            let saved_dates: Vec<CalendarDate> = saved
                .iter()
                .map(ValuationSnapshot::settlement_date)
                .collect();
            assert_eq!(saved_dates, expected);
            assert_eq!(harness.jobs.missing_days(now).await, Ok(Vec::new()));
            assert_eq!(harness.events.accounts.read().expect("이벤트").len(), 4);

            let later = kst(date(2026, 3, 10), 10);
            harness.clock.advance_to(later).expect("시계 전진");
            assert_eq!(harness.jobs.recompute_day(date(2026, 3, 5)).await, Ok(()));
            let rerun = job.run(later).await.expect("재실행 멱등");
            assert_eq!(rerun, JobRunDetail::new("valuation_recorded", 0));
            assert_eq!(harness.stored_snapshots().await.len(), 4);
        });
    }

    #[test]
    fn daily_valuation_backfill_refuses_fake_snapshot_on_missing_price_and_retries_later() {
        let now = kst(date(2026, 3, 10), 9);
        let start = date(2026, 3, 4);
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
            "missing-price",
            now,
            transactions,
            &closes,
            FxSupply::Fixed(1350),
        );
        tauri::async_runtime::block_on(async {
            let job = DailyValuationJob::new(Arc::clone(&harness.jobs));
            let first_run = job.run(now).await;
            match first_run {
                Err(JobError::ExecutionFailed(_)) => {}
                other => panic!("시세 누락은 실패로 보고해야 한다: {other:?}"),
            }
            let partial_dates: Vec<CalendarDate> = harness
                .stored_snapshots()
                .await
                .iter()
                .map(ValuationSnapshot::settlement_date)
                .collect();
            assert_eq!(
                partial_dates,
                vec![date(2026, 3, 4), date(2026, 3, 5), date(2026, 3, 9)]
            );
            assert_eq!(
                harness.jobs.missing_days(now).await,
                Ok(vec![date(2026, 3, 6)])
            );

            harness.feed.set_close("005930", date(2026, 3, 6), "73000");
            let retry = job.run(now).await.expect("시세 복구 뒤 재시도");
            assert_eq!(retry, JobRunDetail::new("valuation_recorded", 1));
            assert_eq!(harness.stored_snapshots().await.len(), 4);
            assert_eq!(harness.jobs.missing_days(now).await, Ok(Vec::new()));
        });
    }

    fn assert_execution_failed<T: std::fmt::Debug>(result: Result<T, JobError>, label: &str) {
        match result {
            Err(JobError::ExecutionFailed(_)) => {}
            other => panic!("{label}: {other:?}"),
        }
    }

    #[test]
    fn daily_valuation_backfill_refuses_fake_snapshot_on_missing_fx_and_rejects_today_or_future() {
        let now = kst(date(2026, 3, 10), 9);
        let start = date(2026, 3, 4);
        let transactions = vec![
            deposit_row(Currency::Usd, start, "1000"),
            buy_row(KnownMarket::Us, "AAPL", start, "1", "200"),
        ];
        let closes = [
            ("AAPL", date(2026, 3, 3), "199"),
            ("AAPL", date(2026, 3, 4), "201"),
            ("AAPL", date(2026, 3, 5), "202"),
            ("AAPL", date(2026, 3, 6), "203"),
            ("AAPL", date(2026, 3, 9), "204"),
        ];
        let harness =
            BackfillHarness::new("missing-fx", now, transactions, &closes, FxSupply::Missing);
        tauri::async_runtime::block_on(async {
            let job = DailyValuationJob::new(Arc::clone(&harness.jobs));
            assert_execution_failed(job.run(now).await, "환율 누락은 실패로 보고해야 한다");
            assert_eq!(harness.stored_snapshots().await.len(), 0);
            for blocked_day in [date(2026, 3, 10), date(2026, 3, 11)] {
                assert_execution_failed(
                    harness.jobs.recompute_day(blocked_day).await,
                    "오늘·미래 날짜는 백필 거부",
                );
            }
            assert!(valuation_time(date(2026, 3, 9)) < now, "과거 평가 시각");
        });
    }

    #[test]
    fn registered_transactions_sync_skips_weekend_ticks_after_startup() {
        let saturday_afternoon = kst_unix(1_772_859_600);
        let thirty_minutes_later = kst_unix(1_772_861_400);
        let clock = Arc::new(SteppedClock::new(saturday_afternoon));
        let repositories = SqliteRepositories::new(SharedDatabase::new());
        let ports = backfill_ports(
            &repositories,
            Arc::clone(&clock),
            Arc::new(application::EventBusBuilder::default().build()),
            Vec::new(),
        );
        let app = mock_builder()
            .manage(ports)
            .build(mock_context(noop_assets()))
            .expect("앱");
        let mut registry = JobRegistry::new();
        register_stored_jobs::<tauri::test::MockRuntime, BackfillPorts>(
            &mut registry,
            app.handle(),
            &repositories,
            None,
            Arc::new(IntradayWatchInbox::new()),
        )
        .expect("작업 등록");
        let scheduler = Scheduler::with_options(
            Arc::clone(&clock),
            Arc::new(DisabledAiJobQueue),
            registry,
            SchedulerOptions {
                calendars: Arc::new(ExchangeMarketCalendar::new(Arc::clone(&clock))),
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
}
