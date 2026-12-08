use std::collections::BTreeMap;
use std::future::{Future, ready};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};

use application::{
    CachedFundamentals, DataAvailability, FinancialFact, FinancialLine, FinancialSource,
    FinancialStatement, FinancialUnit, Fundamentals, FundamentalsCacheRepository, InformationError,
    MetricValue, RetryDelay, SystemFailure, SystemPort, SystemPortError, WriteCompleted,
};
use domain::{
    Amount, AmountInput, CalendarDate, CalendarYear, Currency, DayNumber, KnownMarket, MonthNumber,
    Nanosecond, OffsetSeconds, SpanSeconds, Symbol, TimeSpan, Timestamp, UnixSeconds,
    UntrustedText,
};

use super::{
    FundamentalsAccess, FundamentalsGate, GateClearScope, RememberedFundamentals,
    classify_symbol_market, infer_symbol_market,
};

type CacheKey = (Symbol, CalendarDate);
type StatementMap = BTreeMap<CacheKey, CachedFundamentals<Vec<FinancialStatement>>>;
type ShareMap = BTreeMap<CacheKey, CachedFundamentals<FinancialFact>>;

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

fn us_statements(sym: &Symbol) -> Vec<FinancialStatement> {
    vec![FinancialStatement::new(
        sym.clone(),
        year_end(),
        vec![FinancialLine::new(
            UntrustedText::try_new("Revenue").expect("항목"),
            FinancialFact::new(
                MetricValue::new(Amount::parse(&AmountInput::new("391035000000")).expect("수")),
                FinancialUnit::Currency(Currency::Usd),
                year_end(),
                FinancialSource::SecEdgar,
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

fn kr_share_fact() -> FinancialFact {
    FinancialFact::new(
        MetricValue::new(Amount::parse(&AmountInput::new("5969782550")).expect("수")),
        FinancialUnit::Count,
        year_end(),
        FinancialSource::Dart,
    )
}

#[derive(Default)]
struct MemoryFundamentalsCache {
    closed: AtomicBool,
    statements: RwLock<StatementMap>,
    shares: RwLock<ShareMap>,
}

impl MemoryFundamentalsCache {
    fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }

    fn unavailable() -> SystemPortError {
        SystemPortError::new(
            SystemPort::Repository,
            SystemFailure::Unavailable(RetryDelay::Unknown),
        )
    }
}

impl FundamentalsCacheRepository for MemoryFundamentalsCache {
    fn load_statements(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> impl Future<
        Output = Result<Option<CachedFundamentals<Vec<FinancialStatement>>>, SystemPortError>,
    > + Send {
        let reply = if self.closed.load(Ordering::SeqCst) {
            Err(Self::unavailable())
        } else {
            Ok(self
                .statements
                .read()
                .expect("lock")
                .get(&(symbol.clone(), period_end))
                .cloned())
        };
        ready(reply)
    }

    fn save_statements(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
        entry: &CachedFundamentals<Vec<FinancialStatement>>,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        let reply = if self.closed.load(Ordering::SeqCst) {
            Err(Self::unavailable())
        } else {
            let _prev = self
                .statements
                .write()
                .expect("lock")
                .insert((symbol.clone(), period_end), entry.clone());
            Ok(WriteCompleted)
        };
        ready(reply)
    }

    fn delete_statements(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        let reply = if self.closed.load(Ordering::SeqCst) {
            Err(Self::unavailable())
        } else {
            let _removed = self
                .statements
                .write()
                .expect("lock")
                .remove(&(symbol.clone(), period_end));
            Ok(WriteCompleted)
        };
        ready(reply)
    }

    fn load_share_count(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> impl Future<Output = Result<Option<CachedFundamentals<FinancialFact>>, SystemPortError>> + Send
    {
        let reply = if self.closed.load(Ordering::SeqCst) {
            Err(Self::unavailable())
        } else {
            Ok(self
                .shares
                .read()
                .expect("lock")
                .get(&(symbol.clone(), period_end))
                .cloned())
        };
        ready(reply)
    }

    fn save_share_count(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
        entry: &CachedFundamentals<FinancialFact>,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        let reply = if self.closed.load(Ordering::SeqCst) {
            Err(Self::unavailable())
        } else {
            let _prev = self
                .shares
                .write()
                .expect("lock")
                .insert((symbol.clone(), period_end), entry.clone());
            Ok(WriteCompleted)
        };
        ready(reply)
    }

    fn delete_share_count(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        let reply = if self.closed.load(Ordering::SeqCst) {
            Err(Self::unavailable())
        } else {
            let _removed = self
                .shares
                .write()
                .expect("lock")
                .remove(&(symbol.clone(), period_end));
            Ok(WriteCompleted)
        };
        ready(reply)
    }

    fn clear_all(&self) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        let reply = if self.closed.load(Ordering::SeqCst) {
            Err(Self::unavailable())
        } else {
            self.statements.write().expect("lock").clear();
            self.shares.write().expect("lock").clear();
            Ok(WriteCompleted)
        };
        ready(reply)
    }

    fn clear_market(
        &self,
        market: KnownMarket,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        let reply = if self.closed.load(Ordering::SeqCst) {
            Err(Self::unavailable())
        } else {
            self.statements
                .write()
                .expect("lock")
                .retain(|(sym, _), _| infer_symbol_market(sym.as_str()) != market);
            self.shares
                .write()
                .expect("lock")
                .retain(|(sym, _), _| infer_symbol_market(sym.as_str()) != market);
            Ok(WriteCompleted)
        };
        ready(reply)
    }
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
    ) -> impl Future<Output = Result<DataAvailability<Vec<FinancialStatement>>, InformationError>> + Send
    {
        let _count = self.statements_calls.fetch_add(1, Ordering::SeqCst);
        let reply = match symbol.as_str() {
            "005930" => Ok(DataAvailability::Available(kr_statements(symbol))),
            "AAPL" => Ok(DataAvailability::Available(us_statements(symbol))),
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
            "005930" => Ok(DataAvailability::Available(kr_share_fact())),
            "000660" => Ok(DataAvailability::NoData),
            _ => Ok(DataAvailability::NotConfigured),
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

async fn seed_l2(
    store: &Arc<MemoryFundamentalsCache>,
    clock: &Arc<testkit_ports::SteppedClock>,
    ttl: TimeSpan,
) {
    let first = RememberedFundamentals::with_clock(
        CountingUpstream::default(),
        Arc::<testkit_ports::SteppedClock>::clone(clock),
    )
    .with_no_data_ttl(ttl)
    .with_store(Arc::clone(store));
    let (kr, missing, us) = (ticker("005930"), ticker("000660"), ticker("AAPL"));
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
    assert_eq!(
        first.share_count(&missing, year_end()).await,
        Ok(DataAvailability::NoData)
    );
}

async fn assert_restarted_l2_behaviour(
    store: &Arc<MemoryFundamentalsCache>,
    clock: &Arc<testkit_ports::SteppedClock>,
    ttl: TimeSpan,
) {
    let (kr, missing, us) = (ticker("005930"), ticker("000660"), ticker("AAPL"));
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
    .with_store(Arc::clone(store));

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
    assert_eq!(
        restarted.share_count(&missing, year_end()).await,
        Ok(DataAvailability::NoData)
    );
    assert_eq!(restarted.inner().statements_calls.load(Ordering::SeqCst), 0);
    assert_eq!(restarted.inner().share_calls.load(Ordering::SeqCst), 0);

    clock.advance_to(stamp(1_700_004_000)).expect("TTL 경과");
    assert_eq!(
        restarted.statements(&missing, year_end()).await,
        Ok(DataAvailability::NoData)
    );
    assert_eq!(
        restarted.share_count(&missing, year_end()).await,
        Ok(DataAvailability::NoData)
    );
    assert_eq!(restarted.inner().statements_calls.load(Ordering::SeqCst), 1);
    assert_eq!(restarted.inner().share_calls.load(Ordering::SeqCst), 1);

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
fn l2_cache_serves_fresh_instances_with_zero_network_calls_and_handles_expiry_and_disable() {
    let clock = Arc::new(testkit_ports::SteppedClock::new(stamp(1_700_000_000)));
    let ttl = TimeSpan::try_new(SpanSeconds::new(3_600), Nanosecond::new(0)).expect("ttl");
    let store = Arc::new(MemoryFundamentalsCache::default());
    let kr = ticker("005930");
    tauri::async_runtime::block_on(async {
        seed_l2(&store, &clock, ttl).await;
        assert_restarted_l2_behaviour(&store, &clock, ttl).await;
        store.close();
        let fallback = RememberedFundamentals::with_clock(
            CountingUpstream::default(),
            Arc::<testkit_ports::SteppedClock>::clone(&clock),
        )
        .with_store(Arc::clone(&store));
        assert_eq!(
            fallback.statements(&kr, year_end()).await,
            Ok(DataAvailability::Available(kr_statements(&kr)))
        );
        assert_eq!(fallback.inner().statements_calls.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn infer_and_classify_symbol_market_handles_boundary_cases() {
    assert_eq!(infer_symbol_market("005930"), KnownMarket::Kr);
    assert_eq!(infer_symbol_market(" 005930 "), KnownMarket::Kr);
    assert_eq!(infer_symbol_market("00593K"), KnownMarket::Kr);
    assert_eq!(infer_symbol_market("12345"), KnownMarket::Kr);
    assert_eq!(infer_symbol_market("1234567"), KnownMarket::Kr);
    assert_eq!(infer_symbol_market("1234A"), KnownMarket::Us);
    assert_eq!(infer_symbol_market("123456A"), KnownMarket::Us);
    assert_eq!(infer_symbol_market("A05930"), KnownMarket::Us);
    assert_eq!(infer_symbol_market("AAPL"), KnownMarket::Us);
    assert_eq!(infer_symbol_market("BRK.B"), KnownMarket::Us);

    let sym = ticker("AAPL");
    assert_eq!(classify_symbol_market(&sym, None), KnownMarket::Us);
    let master = testkit_ports::estimate_fixtures::sample_master().expect("합성 마스터");
    let dir = crate::holdings_link::InstrumentDirectory::default();
    dir.replace(std::slice::from_ref(&master));
    let dir_symbol = &master.row().symbol;
    let expected = dir.entry(dir_symbol).expect("등록").market;
    assert_eq!(classify_symbol_market(dir_symbol, Some(&dir)), expected);
}

async fn assert_not_configured_evicts_l2(
    remembered: &RememberedFundamentals<CountingUpstream>,
    store: &MemoryFundamentalsCache,
    clock: &testkit_ports::SteppedClock,
) {
    let unconfigured = ticker("UNCONF");
    let recorded = Some(stamp(1_700_000_000));
    store
        .save_statements(
            &unconfigured,
            year_end(),
            &CachedFundamentals::NoData {
                recorded_at: recorded,
            },
        )
        .await
        .expect("사전 저장");
    store
        .save_share_count(
            &unconfigured,
            year_end(),
            &CachedFundamentals::NoData {
                recorded_at: recorded,
            },
        )
        .await
        .expect("사전 저장");
    clock.advance_to(stamp(1_700_000_060)).expect("만료 시각");
    assert_eq!(
        remembered.statements(&unconfigured, year_end()).await,
        Ok(DataAvailability::NotConfigured)
    );
    assert_eq!(
        remembered.share_count(&unconfigured, year_end()).await,
        Ok(DataAvailability::NotConfigured)
    );
    assert_eq!(
        store
            .load_statements(&unconfigured, year_end())
            .await
            .expect("삭제 확인"),
        None
    );
    assert_eq!(
        store
            .load_share_count(&unconfigured, year_end())
            .await
            .expect("삭제 확인"),
        None
    );
}

async fn seed_kr_and_us(remembered: &RememberedFundamentals<CountingUpstream>) {
    let (kr, us) = (ticker("005930"), ticker("AAPL"));
    assert_eq!(
        remembered.statements(&kr, year_end()).await,
        Ok(DataAvailability::Available(kr_statements(&kr)))
    );
    assert_eq!(
        remembered.share_count(&kr, year_end()).await,
        Ok(DataAvailability::Available(kr_share_fact()))
    );
    assert_eq!(
        remembered.statements(&us, year_end()).await,
        Ok(DataAvailability::Available(us_statements(&us)))
    );
    assert_eq!(
        remembered.share_count(&us, year_end()).await,
        Ok(DataAvailability::Available(us_share_fact()))
    );
}

#[test]
fn same_market_gate_disable_clears_only_target_market_in_l1_and_l2_and_not_configured_evicts_l2() {
    let clock = Arc::new(testkit_ports::SteppedClock::new(stamp(1_700_000_000)));
    let ttl = TimeSpan::try_new(SpanSeconds::new(60), Nanosecond::new(0)).expect("ttl");
    let store = Arc::new(MemoryFundamentalsCache::default());
    let (kr, us) = (ticker("005930"), ticker("AAPL"));
    let gate_allowed = Arc::new(AtomicBool::new(true));
    let remembered = RememberedFundamentals::with_clock(
        CountingUpstream::default(),
        Arc::<testkit_ports::SteppedClock>::clone(&clock),
    )
    .with_no_data_ttl(ttl)
    .with_gate(Arc::new(ToggleGate {
        allowed: Arc::clone(&gate_allowed),
        scope: GateClearScope::SameMarket,
    }))
    .with_store(Arc::clone(&store));

    tauri::async_runtime::block_on(async {
        seed_kr_and_us(&remembered).await;
        gate_allowed.store(false, Ordering::SeqCst);
        assert_eq!(
            remembered.statements(&kr, year_end()).await,
            Ok(DataAvailability::NotConfigured)
        );
        assert_eq!(
            store.load_statements(&kr, year_end()).await.expect("조회"),
            None
        );
        assert_eq!(
            store.load_share_count(&kr, year_end()).await.expect("조회"),
            None
        );
        assert!(
            store
                .load_statements(&us, year_end())
                .await
                .expect("유지")
                .is_some()
        );
        assert!(
            store
                .load_share_count(&us, year_end())
                .await
                .expect("유지")
                .is_some()
        );

        gate_allowed.store(true, Ordering::SeqCst);
        assert_eq!(
            remembered.statements(&us, year_end()).await,
            Ok(DataAvailability::Available(us_statements(&us)))
        );
        assert_eq!(
            remembered.inner().statements_calls.load(Ordering::SeqCst),
            2
        );
        assert_not_configured_evicts_l2(&remembered, &store, &clock).await;
    });
}
