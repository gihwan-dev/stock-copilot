use std::collections::BTreeMap;
use std::future::{Future, ready};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};

use application::{
    CachedFundamentals, DataAvailability, FinancialFact, FinancialLine, FinancialSource,
    FinancialStatement, FinancialUnit, Fundamentals, FundamentalsCacheRepository, InformationError,
    MetricValue, ResetTime, SystemPortError, WriteCompleted,
};
use domain::{
    Amount, AmountInput, CalendarDate, CalendarYear, Currency, DayNumber, KnownMarket, MonthNumber,
    Symbol, UntrustedText,
};

use super::RememberedFundamentals;

type CacheKey = (Symbol, CalendarDate);

const UNCODED: [&str; 3] = ["BS: 자산총계", "CIS: 순이자손익", "CIS: 영업이익"];
const CODED: [&str; 3] = [
    "BS@ifrs-full_Assets: 자산총계",
    "CIS@ifrs-full_InterestRevenueExpense: 순이자손익",
    "CIS@ifrs-full_ProfitLossFromOperatingActivities: 영업이익",
];

#[derive(Clone, Copy)]
enum Refetch {
    Coded,
    Fails,
    Empty,
}

struct CountingDart {
    reply: Refetch,
    calls: AtomicUsize,
}

impl CountingDart {
    const fn new(reply: Refetch) -> Self {
        Self {
            reply,
            calls: AtomicUsize::new(0),
        }
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

#[derive(Default)]
struct MemoryCache {
    statements: RwLock<BTreeMap<CacheKey, CachedFundamentals<Vec<FinancialStatement>>>>,
}

fn year_end() -> CalendarDate {
    CalendarDate::from_parts(
        CalendarYear::new(2025_i32),
        MonthNumber::new(12),
        DayNumber::new(31),
    )
    .expect("날짜")
}

fn bank() -> Symbol {
    Symbol::try_new("055550").expect("종목")
}

fn statements(labels: &[&str], source: FinancialSource) -> Vec<FinancialStatement> {
    let lines = labels
        .iter()
        .map(|label| {
            FinancialLine::new(
                UntrustedText::try_new(label).expect("계정"),
                FinancialFact::new(
                    MetricValue::new(Amount::parse(&AmountInput::new("100")).expect("금액")),
                    FinancialUnit::Currency(Currency::Krw),
                    year_end(),
                    source,
                ),
            )
        })
        .collect();
    vec![FinancialStatement::new(bank(), year_end(), lines)]
}

fn unavailable() -> InformationError {
    InformationError::Unavailable(ResetTime::NotProvided)
}

impl Fundamentals for CountingDart {
    fn statements(
        &self,
        _symbol: &Symbol,
        _period_end: CalendarDate,
    ) -> impl Future<Output = Result<DataAvailability<Vec<FinancialStatement>>, InformationError>> + Send
    {
        let _seen = self.calls.fetch_add(1, Ordering::SeqCst);
        ready(match self.reply {
            Refetch::Coded => Ok(DataAvailability::Available(statements(
                &CODED,
                FinancialSource::Dart,
            ))),
            Refetch::Fails => Err(unavailable()),
            Refetch::Empty => Ok(DataAvailability::NoData),
        })
    }

    fn share_count(
        &self,
        _symbol: &Symbol,
        _period_end: CalendarDate,
    ) -> impl Future<Output = Result<DataAvailability<FinancialFact>, InformationError>> + Send
    {
        ready(Ok(DataAvailability::NoData))
    }
}

impl FundamentalsCacheRepository for MemoryCache {
    fn load_statements(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> impl Future<
        Output = Result<Option<CachedFundamentals<Vec<FinancialStatement>>>, SystemPortError>,
    > + Send {
        ready(Ok(self
            .statements
            .read()
            .expect("잠금")
            .get(&(symbol.clone(), period_end))
            .cloned()))
    }

    fn save_statements(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
        entry: &CachedFundamentals<Vec<FinancialStatement>>,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        let _previous = self
            .statements
            .write()
            .expect("잠금")
            .insert((symbol.clone(), period_end), entry.clone());
        ready(Ok(WriteCompleted))
    }

    fn delete_statements(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        let _removed = self
            .statements
            .write()
            .expect("잠금")
            .remove(&(symbol.clone(), period_end));
        ready(Ok(WriteCompleted))
    }

    fn load_share_count(
        &self,
        _symbol: &Symbol,
        _period_end: CalendarDate,
    ) -> impl Future<Output = Result<Option<CachedFundamentals<FinancialFact>>, SystemPortError>> + Send
    {
        ready(Ok(None))
    }

    fn save_share_count(
        &self,
        _symbol: &Symbol,
        _period_end: CalendarDate,
        _entry: &CachedFundamentals<FinancialFact>,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        ready(Ok(WriteCompleted))
    }

    fn delete_share_count(
        &self,
        _symbol: &Symbol,
        _period_end: CalendarDate,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        ready(Ok(WriteCompleted))
    }

    fn clear_all(&self) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        ready(Ok(WriteCompleted))
    }

    fn clear_market(
        &self,
        _market: KnownMarket,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        ready(Ok(WriteCompleted))
    }
}

fn seeded(labels: &[&str], source: FinancialSource) -> Arc<MemoryCache> {
    let store = Arc::new(MemoryCache::default());
    let _seeded = store.statements.write().expect("잠금").insert(
        (bank(), year_end()),
        CachedFundamentals::Available(statements(labels, source)),
    );
    store
}

fn read_twice(
    inner: CountingDart,
    store: &Arc<MemoryCache>,
) -> (
    DataAvailability<Vec<FinancialStatement>>,
    DataAvailability<Vec<FinancialStatement>>,
    usize,
) {
    let remembered = RememberedFundamentals::new(inner).with_store(Arc::clone(store));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("런타임");
    let first = runtime
        .block_on(remembered.statements(&bank(), year_end()))
        .expect("첫 읽기");
    let second = runtime
        .block_on(remembered.statements(&bank(), year_end()))
        .expect("두 번째 읽기");
    (first, second, remembered.inner().calls())
}

fn stored(store: &MemoryCache) -> Option<CachedFundamentals<Vec<FinancialStatement>>> {
    store
        .statements
        .read()
        .expect("잠금")
        .get(&(bank(), year_end()))
        .cloned()
}

#[test]
fn an_uncoded_dart_cache_entry_is_fetched_once_again_and_replaced_with_codes() {
    let store = seeded(&UNCODED, FinancialSource::Dart);
    let coded = DataAvailability::Available(statements(&CODED, FinancialSource::Dart));
    let (first, second, calls) = read_twice(CountingDart::new(Refetch::Coded), &store);
    assert_eq!(first, coded);
    assert_eq!(second, coded);
    assert_eq!(calls, 1_usize);
    assert_eq!(
        stored(&store),
        Some(CachedFundamentals::Available(statements(
            &CODED,
            FinancialSource::Dart
        )))
    );
    let (restarted, _, restarted_calls) = read_twice(CountingDart::new(Refetch::Coded), &store);
    assert_eq!(restarted, coded);
    assert_eq!(restarted_calls, 0_usize);
}

#[test]
fn a_failed_or_empty_refetch_keeps_serving_the_old_entry_without_retrying() {
    for reply in [Refetch::Fails, Refetch::Empty] {
        let store = seeded(&UNCODED, FinancialSource::Dart);
        let old = DataAvailability::Available(statements(&UNCODED, FinancialSource::Dart));
        let (first, second, calls) = read_twice(CountingDart::new(reply), &store);
        assert_eq!(first, old);
        assert_eq!(second, old);
        assert_eq!(calls, 1_usize);
        assert_eq!(
            stored(&store),
            Some(CachedFundamentals::Available(statements(
                &UNCODED,
                FinancialSource::Dart
            )))
        );
    }
}

#[test]
fn coded_sec_and_foreign_labels_are_served_from_the_cache_without_a_call() {
    for (labels, source) in [
        (CODED.to_vec(), FinancialSource::Dart),
        (UNCODED.to_vec(), FinancialSource::SecEdgar),
        (vec!["매출액", "Revenue"], FinancialSource::Dart),
    ] {
        let store = seeded(&labels, source);
        let (first, _, calls) = read_twice(CountingDart::new(Refetch::Coded), &store);
        assert_eq!(
            first,
            DataAvailability::Available(statements(&labels, source))
        );
        assert_eq!(calls, 0_usize);
    }
}
