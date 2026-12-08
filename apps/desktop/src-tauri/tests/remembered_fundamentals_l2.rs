#[cfg(test)]
mod tests {
    use std::future::{Future, ready};
    use std::pin::Pin;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use application::{
        DataAvailability, FinancialFact, FinancialLine, FinancialSource, FinancialStatement,
        FinancialUnit, Fundamentals, InformationError, MetricValue,
    };
    use domain::{
        Amount, AmountInput, CalendarDate, CalendarYear, Currency, DayNumber, MonthNumber,
        Nanosecond, OffsetSeconds, SpanSeconds, Symbol, TimeSpan, Timestamp, UnixSeconds,
        UntrustedText,
    };
    use src_tauri::remembered_fundamentals::{
        FundamentalsAccess, FundamentalsGate, GateClearScope, RememberedFundamentals,
    };
    use store_sqlite::{Database, DatabasePath, SharedDatabase, SqliteRepositories};

    fn year_end() -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(2025_i32),
            MonthNumber::new(12),
            DayNumber::new(31),
        )
        .expect("날짜")
    }

    fn stamp(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각")
    }

    fn ticker(raw: &str) -> Symbol {
        Symbol::try_new(raw).expect("종목")
    }

    fn kr_statements(sym: &Symbol) -> Vec<FinancialStatement> {
        vec![FinancialStatement::new(
            sym.clone(),
            year_end(),
            vec![FinancialLine::new(
                UntrustedText::try_new("매출액").expect("항목"),
                FinancialFact::new(
                    MetricValue::new(Amount::parse(&AmountInput::new("1000000000")).expect("수")),
                    FinancialUnit::Currency(Currency::Krw),
                    year_end(),
                    FinancialSource::Dart,
                ),
            )],
        )]
    }

    fn us_share_fact() -> FinancialFact {
        FinancialFact::new(
            MetricValue::new(Amount::parse(&AmountInput::new("15400000000")).expect("수")),
            FinancialUnit::Count,
            year_end(),
            FinancialSource::SecEdgar,
        )
    }

    #[derive(Default)]
    struct CountingUpstream {
        statements_calls: AtomicUsize,
        share_calls: AtomicUsize,
    }

    impl Fundamentals for CountingUpstream {
        fn statements(
            &self,
            symbol: &Symbol,
            _period_end: CalendarDate,
        ) -> impl Future<
            Output = Result<DataAvailability<Vec<FinancialStatement>>, InformationError>,
        > + Send {
            let _count = self.statements_calls.fetch_add(1, Ordering::SeqCst);
            let reply = match symbol.as_str() {
                "005930" => Ok(DataAvailability::Available(kr_statements(symbol))),
                "000660" => Ok(DataAvailability::NoData),
                _ => Ok(DataAvailability::NotConfigured),
            };
            ready(reply)
        }

        fn share_count(
            &self,
            symbol: &Symbol,
            _period_end: CalendarDate,
        ) -> impl Future<Output = Result<DataAvailability<FinancialFact>, InformationError>> + Send
        {
            let _count = self.share_calls.fetch_add(1, Ordering::SeqCst);
            let reply = match symbol.as_str() {
                "AAPL" => Ok(DataAvailability::Available(us_share_fact())),
                _ => Ok(DataAvailability::NoData),
            };
            ready(reply)
        }
    }

    struct ToggleGate {
        allowed: Arc<AtomicBool>,
        scope: GateClearScope,
    }

    impl FundamentalsGate for ToggleGate {
        fn check_allowed(
            &self,
        ) -> Pin<Box<dyn Future<Output = Result<FundamentalsAccess, InformationError>> + Send + '_>>
        {
            let access = if self.allowed.load(Ordering::SeqCst) {
                FundamentalsAccess::Allowed
            } else {
                FundamentalsAccess::Disabled
            };
            Box::pin(ready(Ok(access)))
        }

        fn clear_scope_on_disable(&self) -> GateClearScope {
            self.scope
        }
    }

    async fn seed_l2_before_restart(
        repo: &Arc<SqliteRepositories>,
        clock: &Arc<testkit_ports::SteppedClock>,
        ttl: TimeSpan,
    ) {
        let first = RememberedFundamentals::with_clock(
            CountingUpstream::default(),
            Arc::<testkit_ports::SteppedClock>::clone(clock),
        )
        .with_no_data_ttl(ttl)
        .with_store(Arc::clone(repo));

        let kr = ticker("005930");
        let missing = ticker("000660");
        let us = ticker("AAPL");

        assert_eq!(
            first.statements(&kr, year_end()).await,
            Ok(DataAvailability::Available(kr_statements(&kr)))
        );
        assert_eq!(
            first.statements(&missing, year_end()).await,
            Ok(DataAvailability::NoData)
        );
        assert_eq!(
            first.share_count(&us, year_end()).await,
            Ok(DataAvailability::Available(us_share_fact()))
        );
        assert_eq!(first.inner().statements_calls.load(Ordering::SeqCst), 2);
        assert_eq!(first.inner().share_calls.load(Ordering::SeqCst), 1);
    }

    async fn verify_restarted_cache_and_disable(
        repo: &Arc<SqliteRepositories>,
        clock: &Arc<testkit_ports::SteppedClock>,
        ttl: TimeSpan,
    ) {
        let kr = ticker("005930");
        let missing = ticker("000660");
        let us = ticker("AAPL");
        let gate_allowed = Arc::new(AtomicBool::new(true));
        let restarted = RememberedFundamentals::with_clock(
            CountingUpstream::default(),
            Arc::<testkit_ports::SteppedClock>::clone(clock),
        )
        .with_no_data_ttl(ttl)
        .with_gate(Arc::new(ToggleGate {
            allowed: Arc::clone(&gate_allowed),
            scope: GateClearScope::All,
        }))
        .with_store(Arc::clone(repo));

        assert_eq!(
            restarted.statements(&kr, year_end()).await,
            Ok(DataAvailability::Available(kr_statements(&kr)))
        );
        assert_eq!(
            restarted.statements(&missing, year_end()).await,
            Ok(DataAvailability::NoData)
        );
        assert_eq!(
            restarted.share_count(&us, year_end()).await,
            Ok(DataAvailability::Available(us_share_fact()))
        );
        assert_eq!(restarted.inner().statements_calls.load(Ordering::SeqCst), 0);
        assert_eq!(restarted.inner().share_calls.load(Ordering::SeqCst), 0);

        clock.advance_to(stamp(1_700_004_000)).expect("TTL 경과");
        assert_eq!(
            restarted.statements(&missing, year_end()).await,
            Ok(DataAvailability::NoData)
        );
        assert_eq!(restarted.inner().statements_calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            restarted.statements(&kr, year_end()).await,
            Ok(DataAvailability::Available(kr_statements(&kr)))
        );
        assert_eq!(restarted.inner().statements_calls.load(Ordering::SeqCst), 1);

        gate_allowed.store(false, Ordering::SeqCst);
        assert_eq!(
            restarted.statements(&kr, year_end()).await,
            Ok(DataAvailability::NotConfigured)
        );
        gate_allowed.store(true, Ordering::SeqCst);
        assert_eq!(
            restarted.statements(&kr, year_end()).await,
            Ok(DataAvailability::Available(kr_statements(&kr)))
        );
        assert_eq!(restarted.inner().statements_calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn l2_sqlite_cache_survives_restart_with_zero_network_calls_and_clears_on_disable() {
        let dir = std::path::PathBuf::from("../../../target/test-fundamentals-l2")
            .join(format!("run-{}", std::process::id()));
        let _created = std::fs::create_dir_all(&dir);
        let db_path = dir.join("fundamentals.db");
        let _removed = std::fs::remove_file(&db_path);
        let path = DatabasePath::new(db_path);
        let key = application::SecretValue::new(vec![0x5a_u8; 32]);
        let clock = Arc::new(testkit_ports::SteppedClock::new(stamp(1_700_000_000)));
        let ttl = TimeSpan::try_new(SpanSeconds::new(3_600), Nanosecond::new(0)).expect("ttl");

        tauri::async_runtime::block_on(async {
            let shared = SharedDatabase::new();
            let repo = Arc::new(SqliteRepositories::new(shared.clone()));
            shared
                .install(Database::open(&path, &key, clock.as_ref()).expect("DB 열기"))
                .await;
            seed_l2_before_restart(&repo, &clock, ttl).await;

            shared.close().await.expect("닫기");
            shared
                .install(Database::open(&path, &key, clock.as_ref()).expect("재오픈"))
                .await;
            verify_restarted_cache_and_disable(&repo, &clock, ttl).await;

            shared.close().await.expect("종료 닫기");
            let kr = ticker("005930");
            let closed_fallback = RememberedFundamentals::with_clock(
                CountingUpstream::default(),
                Arc::<testkit_ports::SteppedClock>::clone(&clock),
            )
            .with_store(Arc::clone(&repo));
            assert_eq!(
                closed_fallback.statements(&kr, year_end()).await,
                Ok(DataAvailability::Available(kr_statements(&kr)))
            );
            assert_eq!(
                closed_fallback
                    .inner()
                    .statements_calls
                    .load(Ordering::SeqCst),
                1
            );
        });
        let _cleaned = std::fs::remove_dir_all(&dir);
    }
}
