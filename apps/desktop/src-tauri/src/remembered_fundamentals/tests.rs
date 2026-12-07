use std::future::{Future, ready};
use std::sync::atomic::{AtomicUsize, Ordering};

use application::{
    DataAvailability, FinancialFact, FinancialSource, FinancialStatement, FinancialUnit,
    Fundamentals, InformationError, MetricValue, ResponseMismatch,
};
use domain::{Amount, AmountInput, CalendarDate, CalendarYear, DayNumber, MonthNumber, Symbol};

use super::RememberedFundamentals;

#[derive(Debug, Default)]
struct CountingDart {
    statements: AtomicUsize,
    shares: AtomicUsize,
}

fn year_end() -> CalendarDate {
    CalendarDate::from_parts(
        CalendarYear::new(2025_i32),
        MonthNumber::new(12),
        DayNumber::new(31),
    )
    .expect("날짜")
}

fn symbol(text: &str) -> Symbol {
    Symbol::try_new(text).expect("종목")
}

fn shares() -> FinancialFact {
    FinancialFact::new(
        MetricValue::new(Amount::parse(&AmountInput::new("1000")).expect("수")),
        FinancialUnit::Count,
        year_end(),
        FinancialSource::Dart,
    )
}

fn statement(symbol: &Symbol, period_end: CalendarDate) -> Vec<FinancialStatement> {
    vec![FinancialStatement::new(
        symbol.clone(),
        period_end,
        Vec::new(),
    )]
}

const fn broken() -> InformationError {
    InformationError::InvalidResponse(ResponseMismatch::Validation)
}

impl Fundamentals for CountingDart {
    fn statements(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> impl Future<Output = Result<DataAvailability<Vec<FinancialStatement>>, InformationError>> + Send
    {
        let _seen = self.statements.fetch_add(1, Ordering::SeqCst);
        ready(match symbol.as_str() {
            "000001" => Ok(DataAvailability::Available(statement(symbol, period_end))),
            "000002" => Ok(DataAvailability::NoData),
            _ => Err(broken()),
        })
    }

    fn share_count(
        &self,
        symbol: &Symbol,
        _period_end: CalendarDate,
    ) -> impl Future<Output = Result<DataAvailability<FinancialFact>, InformationError>> + Send
    {
        let _seen = self.shares.fetch_add(1, Ordering::SeqCst);
        ready(match symbol.as_str() {
            "000001" => Ok(DataAvailability::Available(shares())),
            _ => Ok(DataAvailability::NotConfigured),
        })
    }
}

#[test]
fn filed_annual_reports_are_read_once_and_gaps_are_asked_again() {
    let remembered = RememberedFundamentals::new(CountingDart::default());
    tauri::async_runtime::block_on(async {
        for _ in 0_u8..3 {
            assert_eq!(
                remembered.statements(&symbol("000001"), year_end()).await,
                Ok(DataAvailability::Available(statement(
                    &symbol("000001"),
                    year_end()
                )))
            );
            assert_eq!(
                remembered.share_count(&symbol("000001"), year_end()).await,
                Ok(DataAvailability::Available(shares()))
            );
        }
        for _ in 0_u8..2 {
            assert_eq!(
                remembered.statements(&symbol("000002"), year_end()).await,
                Ok(DataAvailability::NoData)
            );
            assert_eq!(
                remembered.statements(&symbol("000003"), year_end()).await,
                Err(broken())
            );
            assert_eq!(
                remembered.share_count(&symbol("000002"), year_end()).await,
                Ok(DataAvailability::NotConfigured)
            );
        }
    });
    let inner = &remembered.inner;
    assert_eq!(inner.statements.load(Ordering::SeqCst), 1 + 1 + 2);
    assert_eq!(inner.shares.load(Ordering::SeqCst), 1 + 2);
}

#[derive(Debug, Default)]
struct SequenceDart {
    statements_calls: AtomicUsize,
    shares_calls: AtomicUsize,
    statement_replies: std::sync::RwLock<
        std::collections::VecDeque<
            Result<DataAvailability<Vec<FinancialStatement>>, InformationError>,
        >,
    >,
    share_replies: std::sync::RwLock<
        std::collections::VecDeque<Result<DataAvailability<FinancialFact>, InformationError>>,
    >,
}

impl Fundamentals for SequenceDart {
    fn statements(
        &self,
        _symbol: &Symbol,
        _period_end: CalendarDate,
    ) -> impl Future<Output = Result<DataAvailability<Vec<FinancialStatement>>, InformationError>> + Send
    {
        let _seen = self.statements_calls.fetch_add(1, Ordering::SeqCst);
        let reply = self
            .statement_replies
            .write()
            .expect("lock")
            .pop_front()
            .expect("scripted statement reply");
        ready(reply)
    }

    fn share_count(
        &self,
        _symbol: &Symbol,
        _period_end: CalendarDate,
    ) -> impl Future<Output = Result<DataAvailability<FinancialFact>, InformationError>> + Send
    {
        let _seen = self.shares_calls.fetch_add(1, Ordering::SeqCst);
        let reply = self
            .share_replies
            .write()
            .expect("lock")
            .pop_front()
            .expect("scripted share reply");
        ready(reply)
    }
}

fn stamp(seconds: i64) -> domain::Timestamp {
    domain::Timestamp::from_parts(
        domain::UnixSeconds::new(seconds),
        domain::Nanosecond::new(0),
        domain::OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn sequence_dart(
    statements: Vec<Result<DataAvailability<Vec<FinancialStatement>>, InformationError>>,
    shares_list: Vec<Result<DataAvailability<FinancialFact>, InformationError>>,
) -> SequenceDart {
    SequenceDart {
        statements_calls: AtomicUsize::new(0),
        shares_calls: AtomicUsize::new(0),
        statement_replies: std::sync::RwLock::new(statements.into()),
        share_replies: std::sync::RwLock::new(shares_list.into()),
    }
}

#[test]
fn no_data_is_cached_for_both_statements_and_share_counts_while_errors_retry() {
    let dart = sequence_dart(
        vec![
            Ok(DataAvailability::NoData),
            Err(broken()),
            Ok(DataAvailability::NoData),
        ],
        vec![
            Ok(DataAvailability::NoData),
            Err(broken()),
            Ok(DataAvailability::NotConfigured),
            Ok(DataAvailability::Available(shares())),
        ],
    );
    let remembered = RememberedFundamentals::new(dart);
    tauri::async_runtime::block_on(async {
        for _step in 0_u8..2_u8 {
            assert_eq!(
                remembered.statements(&symbol("000010"), year_end()).await,
                Ok(DataAvailability::NoData)
            );
            assert_eq!(
                remembered.share_count(&symbol("000010"), year_end()).await,
                Ok(DataAvailability::NoData)
            );
        }
        assert_eq!(
            remembered.statements(&symbol("000011"), year_end()).await,
            Err(broken())
        );
        for _step in 0_u8..2_u8 {
            assert_eq!(
                remembered.statements(&symbol("000011"), year_end()).await,
                Ok(DataAvailability::NoData)
            );
        }
        assert_eq!(
            remembered.share_count(&symbol("000012"), year_end()).await,
            Err(broken())
        );
        assert_eq!(
            remembered.share_count(&symbol("000012"), year_end()).await,
            Ok(DataAvailability::NotConfigured)
        );
        for _step in 0_u8..2_u8 {
            assert_eq!(
                remembered.share_count(&symbol("000012"), year_end()).await,
                Ok(DataAvailability::Available(shares()))
            );
        }
    });
    assert_eq!(remembered.inner.statements_calls.load(Ordering::SeqCst), 3);
    assert_eq!(remembered.inner.shares_calls.load(Ordering::SeqCst), 4);
}

#[test]
fn no_data_expires_after_ttl_and_picks_up_newly_filed_reports() {
    let ticker = symbol("005930");
    let dart = sequence_dart(
        vec![
            Ok(DataAvailability::NoData),
            Ok(DataAvailability::Available(statement(&ticker, year_end()))),
        ],
        Vec::new(),
    );
    let clock = std::sync::Arc::new(testkit_ports::SteppedClock::new(stamp(1_700_000_000)));
    let ttl =
        domain::TimeSpan::try_new(domain::SpanSeconds::new(3_600), domain::Nanosecond::new(0))
            .expect("ttl");
    let remembered = RememberedFundamentals::with_clock(
        dart,
        std::sync::Arc::<testkit_ports::SteppedClock>::clone(&clock),
    )
    .with_no_data_ttl(ttl);
    tauri::async_runtime::block_on(async {
        assert_eq!(
            remembered.statements(&ticker, year_end()).await,
            Ok(DataAvailability::NoData)
        );
        clock
            .advance_to(stamp(1_700_003_599))
            .expect("advance within ttl");
        assert_eq!(
            remembered.statements(&ticker, year_end()).await,
            Ok(DataAvailability::NoData)
        );
        assert_eq!(remembered.inner.statements_calls.load(Ordering::SeqCst), 1);

        clock
            .advance_to(stamp(1_700_003_600))
            .expect("advance to ttl");
        assert_eq!(
            remembered.statements(&ticker, year_end()).await,
            Ok(DataAvailability::Available(statement(&ticker, year_end())))
        );
        assert_eq!(remembered.inner.statements_calls.load(Ordering::SeqCst), 2);

        clock
            .advance_to(stamp(1_700_100_000))
            .expect("advance past ttl");
        assert_eq!(
            remembered.statements(&ticker, year_end()).await,
            Ok(DataAvailability::Available(statement(&ticker, year_end())))
        );
        assert_eq!(remembered.inner.statements_calls.load(Ordering::SeqCst), 2);
    });
}

#[test]
fn clock_rollback_rechecks_cached_no_data_entry() {
    struct MutableClock(std::sync::RwLock<domain::Timestamp>);
    impl application::Clock for MutableClock {
        fn now(&self) -> domain::Timestamp {
            *self.0.read().expect("lock")
        }
    }
    let ticker = symbol("000660");
    let dart = sequence_dart(
        Vec::new(),
        vec![
            Ok(DataAvailability::NoData),
            Ok(DataAvailability::Available(shares())),
        ],
    );
    let clock = std::sync::Arc::new(MutableClock(std::sync::RwLock::new(stamp(1_700_005_000))));
    let remembered =
        RememberedFundamentals::with_clock(dart, std::sync::Arc::<MutableClock>::clone(&clock));
    tauri::async_runtime::block_on(async {
        assert_eq!(
            remembered.share_count(&ticker, year_end()).await,
            Ok(DataAvailability::NoData)
        );
        *clock.0.write().expect("lock") = stamp(1_700_004_999);
        assert_eq!(
            remembered.share_count(&ticker, year_end()).await,
            Ok(DataAvailability::Available(shares()))
        );
        assert_eq!(remembered.inner.shares_calls.load(Ordering::SeqCst), 2);
    });
}

#[test]
fn stale_no_data_entry_is_evicted_when_recheck_returns_error_or_not_configured() {
    struct MutableClock(std::sync::RwLock<domain::Timestamp>);
    impl application::Clock for MutableClock {
        fn now(&self) -> domain::Timestamp {
            *self.0.read().expect("lock")
        }
    }
    let ticker = symbol("035420");
    let dart = sequence_dart(
        vec![
            Ok(DataAvailability::NoData),
            Err(broken()),
            Ok(DataAvailability::Available(statement(&ticker, year_end()))),
        ],
        vec![
            Ok(DataAvailability::NoData),
            Ok(DataAvailability::NotConfigured),
            Ok(DataAvailability::Available(shares())),
        ],
    );
    let clock = std::sync::Arc::new(MutableClock(std::sync::RwLock::new(stamp(1_700_005_000))));
    let ttl = domain::TimeSpan::try_new(domain::SpanSeconds::new(60), domain::Nanosecond::new(0))
        .expect("ttl");
    let remembered =
        RememberedFundamentals::with_clock(dart, std::sync::Arc::<MutableClock>::clone(&clock))
            .with_no_data_ttl(ttl);
    tauri::async_runtime::block_on(async {
        assert_eq!(
            remembered.statements(&ticker, year_end()).await,
            Ok(DataAvailability::NoData)
        );
        *clock.0.write().expect("lock") = stamp(1_700_004_999);
        assert_eq!(
            remembered.statements(&ticker, year_end()).await,
            Err(broken())
        );
        *clock.0.write().expect("lock") = stamp(1_700_005_010);
        assert_eq!(
            remembered.statements(&ticker, year_end()).await,
            Ok(DataAvailability::Available(statement(&ticker, year_end())))
        );

        assert_eq!(
            remembered.share_count(&ticker, year_end()).await,
            Ok(DataAvailability::NoData)
        );
        *clock.0.write().expect("lock") = stamp(1_700_005_100);
        assert_eq!(
            remembered.share_count(&ticker, year_end()).await,
            Ok(DataAvailability::NotConfigured)
        );
        *clock.0.write().expect("lock") = stamp(1_700_005_020);
        assert_eq!(
            remembered.share_count(&ticker, year_end()).await,
            Ok(DataAvailability::Available(shares()))
        );
    });
    assert_eq!(remembered.inner.statements_calls.load(Ordering::SeqCst), 3);
    assert_eq!(remembered.inner.shares_calls.load(Ordering::SeqCst), 3);
}
