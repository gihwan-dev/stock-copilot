use crate::{DataAvailability, InformationError, SystemPortError, WriteCompleted};
use domain::{Amount, CalendarDate, Currency, KnownMarket, Symbol, Timestamp};
use std::future::Future;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinancialUnit {
    Currency(Currency),
    Percent,
    Multiple,
    Count,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinancialSource {
    Dart,
    SecEdgar,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MetricValue(Amount);
impl MetricValue {
    #[must_use]
    pub const fn new(value: Amount) -> Self {
        Self(value)
    }
    #[must_use]
    pub const fn amount(&self) -> &Amount {
        &self.0
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinancialFact {
    value: MetricValue,
    unit: FinancialUnit,
    as_of: CalendarDate,
    source: FinancialSource,
}
impl FinancialFact {
    #[must_use]
    pub const fn new(
        value: MetricValue,
        unit: FinancialUnit,
        as_of: CalendarDate,
        source: FinancialSource,
    ) -> Self {
        Self {
            value,
            unit,
            as_of,
            source,
        }
    }
    #[must_use]
    pub const fn value(&self) -> &MetricValue {
        &self.value
    }
    #[must_use]
    pub const fn unit(&self) -> FinancialUnit {
        self.unit
    }
    #[must_use]
    pub const fn as_of(&self) -> CalendarDate {
        self.as_of
    }
    #[must_use]
    pub const fn source(&self) -> FinancialSource {
        self.source
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinancialLine {
    label: domain::UntrustedText,
    fact: FinancialFact,
}
impl FinancialLine {
    #[must_use]
    pub const fn new(label: domain::UntrustedText, fact: FinancialFact) -> Self {
        Self { label, fact }
    }
    #[must_use]
    pub const fn label(&self) -> &domain::UntrustedText {
        &self.label
    }
    #[must_use]
    pub const fn fact(&self) -> &FinancialFact {
        &self.fact
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinancialStatement {
    symbol: Symbol,
    period_end: CalendarDate,
    lines: Vec<FinancialLine>,
}
impl FinancialStatement {
    #[must_use]
    pub const fn new(symbol: Symbol, period_end: CalendarDate, lines: Vec<FinancialLine>) -> Self {
        Self {
            symbol,
            period_end,
            lines,
        }
    }
    #[must_use]
    pub const fn symbol(&self) -> &Symbol {
        &self.symbol
    }
    #[must_use]
    pub const fn period_end(&self) -> CalendarDate {
        self.period_end
    }
    #[must_use]
    pub const fn lines(&self) -> &Vec<FinancialLine> {
        &self.lines
    }
}

pub trait Fundamentals: Send + Sync {
    fn statements(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> impl Future<Output = Result<DataAvailability<Vec<FinancialStatement>>, InformationError>> + Send;

    fn share_count(
        &self,
        _symbol: &Symbol,
        _period_end: CalendarDate,
    ) -> impl Future<Output = Result<DataAvailability<FinancialFact>, InformationError>> + Send
    {
        std::future::ready(Ok(DataAvailability::NoData))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CachedFundamentals<T> {
    Available(T),
    NoData { recorded_at: Option<Timestamp> },
}

pub trait FundamentalsCacheRepository: Send + Sync {
    fn load_statements(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> impl Future<
        Output = Result<Option<CachedFundamentals<Vec<FinancialStatement>>>, SystemPortError>,
    > + Send;

    fn save_statements(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
        entry: &CachedFundamentals<Vec<FinancialStatement>>,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send;

    fn delete_statements(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send;

    fn load_share_count(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> impl Future<Output = Result<Option<CachedFundamentals<FinancialFact>>, SystemPortError>> + Send;

    fn save_share_count(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
        entry: &CachedFundamentals<FinancialFact>,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send;

    fn delete_share_count(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send;

    fn clear_all(&self) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send;

    fn clear_market(
        &self,
        market: KnownMarket,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send;
}
