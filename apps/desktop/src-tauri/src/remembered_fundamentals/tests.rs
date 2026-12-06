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
    assert_eq!(inner.statements.load(Ordering::SeqCst), 1 + 2 + 2);
    assert_eq!(inner.shares.load(Ordering::SeqCst), 1 + 2);
}
