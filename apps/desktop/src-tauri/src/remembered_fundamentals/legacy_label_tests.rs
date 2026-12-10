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
const UNCODED_CONSOLIDATED: [&str; 4] = [
    "BS: 자산총계",
    "BS: 비지배지분",
    "CIS: 순이자손익",
    "CIS: 영업이익",
];
const CODED_SEPARATE: [&str; 3] = [
    "BS@ifrs-full_Assets: 자산총계",
    "CIS@ifrs-full_InterestRevenueExpense: 순이자손익",
    "CIS@ifrs-full_ProfitLossFromOperatingActivities: 영업이익",
];
const CODED_MINORITY: &str = "BS@ifrs-full_NoncontrollingInterests: 비지배지분";
const SUMMED_SHARES: &str = "581584132";
const COMMON_SHARES: &str = "436049860";

#[derive(Clone, Copy)]
enum Refetch {
    Coded,
    CodedSeparate,
    CodedConsolidated,
    CodedConsolidatedZeroMinority,
    Fails,
    Empty,
}

#[derive(Clone, Copy)]
enum ShareReply {
    Common,
    Fails,
    Empty,
}

struct CountingDart {
    reply: Refetch,
    share_reply: ShareReply,
    calls: AtomicUsize,
    share_calls: AtomicUsize,
}

impl CountingDart {
    const fn new(reply: Refetch) -> Self {
        Self::with_shares(reply, ShareReply::Empty)
    }

    const fn with_shares(reply: Refetch, share_reply: ShareReply) -> Self {
        Self {
            reply,
            share_reply,
            calls: AtomicUsize::new(0),
            share_calls: AtomicUsize::new(0),
        }
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn share_calls(&self) -> usize {
        self.share_calls.load(Ordering::SeqCst)
    }
}

#[derive(Default)]
struct MemoryCache {
    statements: RwLock<BTreeMap<CacheKey, CachedFundamentals<Vec<FinancialStatement>>>>,
    shares: RwLock<BTreeMap<CacheKey, CachedFundamentals<FinancialFact>>>,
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

fn with_minority(base: &[FinancialStatement], label: &str, value: &str) -> Vec<FinancialStatement> {
    let mut lines: Vec<FinancialLine> = base
        .iter()
        .flat_map(|statement| statement.lines().iter().cloned())
        .collect();
    lines.push(FinancialLine::new(
        UntrustedText::try_new(label).expect("계정"),
        FinancialFact::new(
            MetricValue::new(Amount::parse(&AmountInput::new(value)).expect("금액")),
            FinancialUnit::Currency(Currency::Krw),
            year_end(),
            FinancialSource::Dart,
        ),
    ));
    vec![FinancialStatement::new(bank(), year_end(), lines)]
}

fn share_fact(count: &str) -> FinancialFact {
    FinancialFact::new(
        MetricValue::new(Amount::parse(&AmountInput::new(count)).expect("주식 수")),
        FinancialUnit::Count,
        year_end(),
        FinancialSource::Dart,
    )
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
            Refetch::CodedSeparate => Ok(DataAvailability::Available(statements(
                &CODED_SEPARATE,
                FinancialSource::Dart,
            ))),
            Refetch::CodedConsolidated => Ok(DataAvailability::Available(with_minority(
                &statements(&CODED, FinancialSource::Dart),
                CODED_MINORITY,
                "100",
            ))),
            Refetch::CodedConsolidatedZeroMinority => {
                Ok(DataAvailability::Available(with_minority(
                    &statements(&CODED, FinancialSource::Dart),
                    CODED_MINORITY,
                    "0",
                )))
            }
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
        let _seen = self.share_calls.fetch_add(1, Ordering::SeqCst);
        ready(match self.share_reply {
            ShareReply::Common => Ok(DataAvailability::Available(share_fact(COMMON_SHARES))),
            ShareReply::Fails => Err(unavailable()),
            ShareReply::Empty => Ok(DataAvailability::NoData),
        })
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
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> impl Future<Output = Result<Option<CachedFundamentals<FinancialFact>>, SystemPortError>> + Send
    {
        ready(Ok(self
            .shares
            .read()
            .expect("잠금")
            .get(&(symbol.clone(), period_end))
            .cloned()))
    }

    fn save_share_count(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
        entry: &CachedFundamentals<FinancialFact>,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        let _previous = self
            .shares
            .write()
            .expect("잠금")
            .insert((symbol.clone(), period_end), entry.clone());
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

fn seeded_with_shares(labels: &[&str], count: &str) -> Arc<MemoryCache> {
    let store = seeded(labels, FinancialSource::Dart);
    let _seeded = store.shares.write().expect("잠금").insert(
        (bank(), year_end()),
        CachedFundamentals::Available(share_fact(count)),
    );
    store
}

struct PairRun {
    statements: DataAvailability<Vec<FinancialStatement>>,
    shares: DataAvailability<FinancialFact>,
    statement_calls: usize,
    share_calls: usize,
}

fn read_pair_twice(inner: CountingDart, store: &Arc<MemoryCache>) -> PairRun {
    let remembered = RememberedFundamentals::new(inner).with_store(Arc::clone(store));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("런타임");
    let mut last = None;
    for _ in 0_u8..2_u8 {
        let statements = runtime
            .block_on(remembered.statements(&bank(), year_end()))
            .expect("재무제표");
        let shares = runtime
            .block_on(remembered.share_count(&bank(), year_end()))
            .expect("주식 수");
        last = Some((statements, shares));
    }
    let (statements, shares) = last.expect("읽기");
    PairRun {
        statements,
        shares,
        statement_calls: remembered.inner().calls(),
        share_calls: remembered.inner().share_calls(),
    }
}

fn stored_shares(store: &MemoryCache) -> Option<CachedFundamentals<FinancialFact>> {
    store
        .shares
        .read()
        .expect("잠금")
        .get(&(bank(), year_end()))
        .cloned()
}

#[test]
fn an_old_summed_share_count_is_fetched_once_with_the_uncoded_statements() {
    let store = seeded_with_shares(&UNCODED, SUMMED_SHARES);
    let run = read_pair_twice(
        CountingDart::with_shares(Refetch::Coded, ShareReply::Common),
        &store,
    );
    assert_eq!(
        run.shares,
        DataAvailability::Available(share_fact(COMMON_SHARES))
    );
    assert_eq!(run.statement_calls, 1_usize);
    assert_eq!(run.share_calls, 1_usize);
    assert_eq!(
        stored_shares(&store),
        Some(CachedFundamentals::Available(share_fact(COMMON_SHARES)))
    );
    assert_eq!(
        stored(&store),
        Some(CachedFundamentals::Available(statements(
            &CODED,
            FinancialSource::Dart
        )))
    );
    let restarted = read_pair_twice(
        CountingDart::with_shares(Refetch::Coded, ShareReply::Common),
        &store,
    );
    assert_eq!(restarted.statement_calls, 0_usize);
    assert_eq!(restarted.share_calls, 0_usize);
    assert_eq!(
        restarted.shares,
        DataAvailability::Available(share_fact(COMMON_SHARES))
    );
}

#[test]
fn a_failed_share_refetch_keeps_the_old_count_and_retries_only_on_the_next_launch() {
    for reply in [ShareReply::Fails, ShareReply::Empty] {
        let store = seeded_with_shares(&UNCODED, SUMMED_SHARES);
        let run = read_pair_twice(CountingDart::with_shares(Refetch::Coded, reply), &store);
        assert_eq!(
            run.shares,
            DataAvailability::Available(share_fact(SUMMED_SHARES))
        );
        assert_eq!(
            run.statements,
            DataAvailability::Available(statements(&CODED, FinancialSource::Dart))
        );
        assert_eq!(run.statement_calls, 1_usize);
        assert_eq!(run.share_calls, 1_usize);
        assert_eq!(
            stored_shares(&store),
            Some(CachedFundamentals::Available(share_fact(SUMMED_SHARES)))
        );
        assert_eq!(
            stored(&store),
            Some(CachedFundamentals::Available(statements(
                &UNCODED,
                FinancialSource::Dart
            )))
        );
        let next_launch = read_pair_twice(
            CountingDart::with_shares(Refetch::Coded, ShareReply::Common),
            &store,
        );
        assert_eq!(next_launch.statement_calls, 1_usize);
        assert_eq!(next_launch.share_calls, 1_usize);
        assert_eq!(
            next_launch.shares,
            DataAvailability::Available(share_fact(COMMON_SHARES))
        );
    }
}

#[test]
fn a_failed_statement_refetch_leaves_the_old_share_count_untouched() {
    let store = seeded_with_shares(&UNCODED, SUMMED_SHARES);
    let run = read_pair_twice(
        CountingDart::with_shares(Refetch::Fails, ShareReply::Common),
        &store,
    );
    assert_eq!(run.statement_calls, 1_usize);
    assert_eq!(run.share_calls, 0_usize);
    assert_eq!(
        run.shares,
        DataAvailability::Available(share_fact(SUMMED_SHARES))
    );
}

#[test]
fn statements_without_a_stored_share_count_are_refreshed_without_a_share_call() {
    let store = seeded(&UNCODED, FinancialSource::Dart);
    let remembered = RememberedFundamentals::new(CountingDart::with_shares(
        Refetch::Coded,
        ShareReply::Common,
    ))
    .with_store(Arc::clone(&store));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("런타임");
    let read = runtime
        .block_on(remembered.statements(&bank(), year_end()))
        .expect("재무제표");
    assert_eq!(
        read,
        DataAvailability::Available(statements(&CODED, FinancialSource::Dart))
    );
    assert_eq!(remembered.inner().share_calls(), 0_usize);
    assert_eq!(
        stored(&store),
        Some(CachedFundamentals::Available(statements(
            &CODED,
            FinancialSource::Dart
        )))
    );
}

#[test]
fn a_consolidated_entry_is_not_replaced_by_separate_statements() {
    let store = seeded_with_shares(&UNCODED_CONSOLIDATED, SUMMED_SHARES);
    let run = read_pair_twice(
        CountingDart::with_shares(Refetch::CodedSeparate, ShareReply::Common),
        &store,
    );
    let old = statements(&UNCODED_CONSOLIDATED, FinancialSource::Dart);
    assert_eq!(run.statements, DataAvailability::Available(old.clone()));
    assert_eq!(run.statement_calls, 1_usize);
    assert_eq!(run.share_calls, 0_usize);
    assert_eq!(stored(&store), Some(CachedFundamentals::Available(old)));
}

#[test]
fn a_zero_non_controlling_line_alone_does_not_block_the_refetch() {
    let old = with_minority(
        &statements(&UNCODED, FinancialSource::Dart),
        "BS: 비지배지분",
        "0",
    );
    let store = Arc::new(MemoryCache::default());
    let _seeded = store
        .statements
        .write()
        .expect("잠금")
        .insert((bank(), year_end()), CachedFundamentals::Available(old));
    let fresh = statements(&CODED_SEPARATE, FinancialSource::Dart);
    let (first, second, calls) = read_twice(CountingDart::new(Refetch::CodedSeparate), &store);
    assert_eq!(first, DataAvailability::Available(fresh.clone()));
    assert_eq!(second, DataAvailability::Available(fresh.clone()));
    assert_eq!(calls, 1_usize);
    assert_eq!(stored(&store), Some(CachedFundamentals::Available(fresh)));
}

#[test]
fn a_consolidated_entry_accepts_consolidated_statements_even_with_a_zero_minority_line() {
    for (reply, minority) in [
        (Refetch::CodedConsolidated, "100"),
        (Refetch::CodedConsolidatedZeroMinority, "0"),
    ] {
        let store = seeded(&UNCODED_CONSOLIDATED, FinancialSource::Dart);
        let fresh = with_minority(
            &statements(&CODED, FinancialSource::Dart),
            CODED_MINORITY,
            minority,
        );
        let (first, second, calls) = read_twice(CountingDart::new(reply), &store);
        assert_eq!(
            first,
            DataAvailability::Available(fresh.clone()),
            "{minority}"
        );
        assert_eq!(
            second,
            DataAvailability::Available(fresh.clone()),
            "{minority}"
        );
        assert_eq!(calls, 1_usize, "{minority}");
        assert_eq!(
            stored(&store),
            Some(CachedFundamentals::Available(fresh.clone())),
            "{minority}"
        );
        let (restarted, _, restarted_calls) = read_twice(CountingDart::new(reply), &store);
        assert_eq!(restarted, DataAvailability::Available(fresh), "{minority}");
        assert_eq!(restarted_calls, 0_usize, "{minority}");
    }
}
