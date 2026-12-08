use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, RwLock};

use application::{
    Clock, DataAvailability, FinancialFact, FinancialStatement, Fundamentals, InformationError,
};
use domain::{CalendarDate, KnownMarket, Nanosecond, SpanSeconds, Symbol, TimeSpan, Timestamp};

#[must_use]
pub fn infer_symbol_market(symbol: &str) -> KnownMarket {
    let trimmed = symbol.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() == 6_usize && bytes.first().is_some_and(u8::is_ascii_digit) {
        return KnownMarket::Kr;
    }
    if bytes.iter().any(u8::is_ascii_alphabetic) {
        return KnownMarket::Us;
    }
    KnownMarket::Kr
}

#[must_use]
pub fn classify_symbol_market(
    symbol: &Symbol,
    directory: Option<&crate::holdings_link::InstrumentDirectory>,
) -> KnownMarket {
    directory.and_then(|dir| dir.entry(symbol)).map_or_else(
        || infer_symbol_market(symbol.as_str()),
        |entry| entry.market,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FundamentalsAccess {
    Allowed,
    Disabled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateClearScope {
    All,
    SameMarket,
}

pub trait FundamentalsGate: Send + Sync {
    fn check_allowed(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<FundamentalsAccess, InformationError>> + Send + '_>>;

    fn check_symbol_allowed<'a>(
        &'a self,
        _symbol: &'a Symbol,
    ) -> Pin<Box<dyn Future<Output = Result<FundamentalsAccess, InformationError>> + Send + 'a>>
    {
        self.check_allowed()
    }

    fn clear_scope_on_disable(&self) -> GateClearScope {
        GateClearScope::All
    }
}

type Key = (Symbol, CalendarDate);

const NO_DATA_TTL_SECONDS: u64 = 21_600;

fn default_no_data_ttl() -> TimeSpan {
    match TimeSpan::try_new(SpanSeconds::new(NO_DATA_TTL_SECONDS), Nanosecond::new(0)) {
        Ok(span) => span,
        Err(_) => TimeSpan::DAY,
    }
}

#[derive(Clone)]
enum Entry<T> {
    Available(T),
    NoData { recorded_at: Option<Timestamp> },
}

pub struct RememberedFundamentals<F> {
    inner: F,
    clock: Option<Arc<dyn Clock>>,
    no_data_ttl: TimeSpan,
    gate: Option<Arc<dyn FundamentalsGate>>,
    statements: RwLock<BTreeMap<Key, Entry<Vec<FinancialStatement>>>>,
    shares: RwLock<BTreeMap<Key, Entry<FinancialFact>>>,
}

impl<F: std::fmt::Debug> std::fmt::Debug for RememberedFundamentals<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RememberedFundamentals")
            .field("inner", &self.inner)
            .finish_non_exhaustive()
    }
}

impl<F> RememberedFundamentals<F> {
    #[must_use]
    pub fn new(inner: F) -> Self {
        Self {
            inner,
            clock: None,
            no_data_ttl: default_no_data_ttl(),
            gate: None,
            statements: RwLock::new(BTreeMap::new()),
            shares: RwLock::new(BTreeMap::new()),
        }
    }

    #[must_use]
    pub fn with_clock(inner: F, clock: Arc<dyn Clock>) -> Self {
        Self {
            inner,
            clock: Some(clock),
            no_data_ttl: default_no_data_ttl(),
            gate: None,
            statements: RwLock::new(BTreeMap::new()),
            shares: RwLock::new(BTreeMap::new()),
        }
    }

    #[must_use]
    pub const fn with_no_data_ttl(mut self, ttl: TimeSpan) -> Self {
        self.no_data_ttl = ttl;
        self
    }

    #[must_use]
    pub fn with_gate(mut self, gate: Arc<dyn FundamentalsGate>) -> Self {
        self.gate = Some(gate);
        self
    }

    #[must_use]
    pub const fn inner(&self) -> &F {
        &self.inner
    }

    pub fn clear(&self) {
        clear_book(&self.statements);
        clear_book(&self.shares);
    }
}

impl<F: Sync> RememberedFundamentals<F> {
    async fn check_access_for(
        &self,
        symbol: &Symbol,
    ) -> Result<FundamentalsAccess, InformationError> {
        let Some(gate) = self.gate.as_ref() else {
            return Ok(FundamentalsAccess::Allowed);
        };
        let access = gate.check_symbol_allowed(symbol).await?;
        if access == FundamentalsAccess::Disabled {
            match gate.clear_scope_on_disable() {
                GateClearScope::All => self.clear(),
                GateClearScope::SameMarket => {
                    let target_market = infer_symbol_market(symbol.as_str());
                    clear_market_book(&self.statements, target_market);
                    clear_market_book(&self.shares, target_market);
                }
            }
        }
        Ok(access)
    }
}

fn clear_book<T>(book: &RwLock<BTreeMap<Key, Entry<T>>>) {
    match book.write() {
        Ok(mut guard) => guard.clear(),
        Err(poisoned) => poisoned.into_inner().clear(),
    }
}

fn clear_market_book<T>(book: &RwLock<BTreeMap<Key, Entry<T>>>, market: KnownMarket) {
    match book.write() {
        Ok(mut guard) => guard.retain(|(sym, _), _| infer_symbol_market(sym.as_str()) != market),
        Err(poisoned) => poisoned
            .into_inner()
            .retain(|(sym, _), _| infer_symbol_market(sym.as_str()) != market),
    }
}

fn forget<T>(book: &RwLock<BTreeMap<Key, Entry<T>>>, key: &Key) {
    let _removed = match book.write() {
        Ok(mut guard) => guard.remove(key),
        Err(poisoned) => poisoned.into_inner().remove(key),
    };
}

fn recall<T: Clone>(
    book: &RwLock<BTreeMap<Key, Entry<T>>>,
    key: &Key,
    clock: Option<&Arc<dyn Clock>>,
    no_data_ttl: TimeSpan,
) -> Option<DataAvailability<T>> {
    let entry = match book.read() {
        Ok(guard) => guard.get(key).cloned(),
        Err(poisoned) => poisoned.into_inner().get(key).cloned(),
    }?;
    match entry {
        Entry::Available(found) => Some(DataAvailability::Available(found)),
        Entry::NoData { recorded_at } => match (clock, recorded_at) {
            (Some(source), Some(at)) => match at.elapsed_until(source.now()) {
                Ok(elapsed) if elapsed < no_data_ttl => Some(DataAvailability::NoData),
                Ok(_) | Err(_) => {
                    forget(book, key);
                    None
                }
            },
            (Some(_) | None, None) | (None, Some(_)) => Some(DataAvailability::NoData),
        },
    }
}

fn keep<T: Clone>(
    book: &RwLock<BTreeMap<Key, Entry<T>>>,
    key: Key,
    read: &DataAvailability<T>,
    clock: Option<&Arc<dyn Clock>>,
) {
    let entry = match read {
        DataAvailability::Available(found) => Entry::Available(found.clone()),
        DataAvailability::NoData => Entry::NoData {
            recorded_at: clock.map(|source| source.now()),
        },
        DataAvailability::NotConfigured => {
            forget(book, &key);
            return;
        }
    };
    let _previous = match book.write() {
        Ok(mut guard) => guard.insert(key, entry),
        Err(poisoned) => poisoned.into_inner().insert(key, entry),
    };
}

impl<F: Fundamentals> Fundamentals for RememberedFundamentals<F> {
    async fn statements(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> Result<DataAvailability<Vec<FinancialStatement>>, InformationError> {
        if self.check_access_for(symbol).await? == FundamentalsAccess::Disabled {
            return Ok(DataAvailability::NotConfigured);
        }
        let key = (symbol.clone(), period_end);
        if let Some(found) = recall(
            &self.statements,
            &key,
            self.clock.as_ref(),
            self.no_data_ttl,
        ) {
            return Ok(found);
        }
        let read = self.inner.statements(symbol, period_end).await?;
        keep(&self.statements, key, &read, self.clock.as_ref());
        Ok(read)
    }

    async fn share_count(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> Result<DataAvailability<FinancialFact>, InformationError> {
        if self.check_access_for(symbol).await? == FundamentalsAccess::Disabled {
            return Ok(DataAvailability::NotConfigured);
        }
        let key = (symbol.clone(), period_end);
        if let Some(found) = recall(&self.shares, &key, self.clock.as_ref(), self.no_data_ttl) {
            return Ok(found);
        }
        let read = self.inner.share_count(symbol, period_end).await?;
        keep(&self.shares, key, &read, self.clock.as_ref());
        Ok(read)
    }
}

#[cfg(test)]
mod tests;
