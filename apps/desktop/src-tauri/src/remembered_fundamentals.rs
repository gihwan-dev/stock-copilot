use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, RwLock};

use application::{
    CachedFundamentals, Clock, DataAvailability, FinancialFact, FinancialLine, FinancialSource,
    FinancialStatement, Fundamentals, FundamentalsCacheRepository, InformationError,
    SystemPortError, WriteCompleted,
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

type CacheFut<'a, T> = Pin<Box<dyn Future<Output = Result<T, SystemPortError>> + Send + 'a>>;
type CachedStatements = Option<CachedFundamentals<Vec<FinancialStatement>>>;
type CachedShareCount = Option<CachedFundamentals<FinancialFact>>;

trait DynFundamentalsCache: Send + Sync {
    fn load_statements<'a>(
        &'a self,
        symbol: &'a Symbol,
        period_end: CalendarDate,
    ) -> CacheFut<'a, CachedStatements>;

    fn save_statements<'a>(
        &'a self,
        symbol: &'a Symbol,
        period_end: CalendarDate,
        entry: &'a CachedFundamentals<Vec<FinancialStatement>>,
    ) -> CacheFut<'a, WriteCompleted>;

    fn delete_statements<'a>(
        &'a self,
        symbol: &'a Symbol,
        period_end: CalendarDate,
    ) -> CacheFut<'a, WriteCompleted>;

    fn load_share_count<'a>(
        &'a self,
        symbol: &'a Symbol,
        period_end: CalendarDate,
    ) -> CacheFut<'a, CachedShareCount>;

    fn save_share_count<'a>(
        &'a self,
        symbol: &'a Symbol,
        period_end: CalendarDate,
        entry: &'a CachedFundamentals<FinancialFact>,
    ) -> CacheFut<'a, WriteCompleted>;

    fn delete_share_count<'a>(
        &'a self,
        symbol: &'a Symbol,
        period_end: CalendarDate,
    ) -> CacheFut<'a, WriteCompleted>;

    fn clear_all(&self) -> CacheFut<'_, WriteCompleted>;

    fn clear_market(&self, market: KnownMarket) -> CacheFut<'_, WriteCompleted>;
}

struct StoreAdapter<S>(Arc<S>);

impl<S: FundamentalsCacheRepository> DynFundamentalsCache for StoreAdapter<S> {
    fn load_statements<'a>(
        &'a self,
        symbol: &'a Symbol,
        period_end: CalendarDate,
    ) -> CacheFut<'a, CachedStatements> {
        Box::pin(self.0.load_statements(symbol, period_end))
    }

    fn save_statements<'a>(
        &'a self,
        symbol: &'a Symbol,
        period_end: CalendarDate,
        entry: &'a CachedFundamentals<Vec<FinancialStatement>>,
    ) -> CacheFut<'a, WriteCompleted> {
        Box::pin(self.0.save_statements(symbol, period_end, entry))
    }

    fn delete_statements<'a>(
        &'a self,
        symbol: &'a Symbol,
        period_end: CalendarDate,
    ) -> CacheFut<'a, WriteCompleted> {
        Box::pin(self.0.delete_statements(symbol, period_end))
    }

    fn load_share_count<'a>(
        &'a self,
        symbol: &'a Symbol,
        period_end: CalendarDate,
    ) -> CacheFut<'a, CachedShareCount> {
        Box::pin(self.0.load_share_count(symbol, period_end))
    }

    fn save_share_count<'a>(
        &'a self,
        symbol: &'a Symbol,
        period_end: CalendarDate,
        entry: &'a CachedFundamentals<FinancialFact>,
    ) -> CacheFut<'a, WriteCompleted> {
        Box::pin(self.0.save_share_count(symbol, period_end, entry))
    }

    fn delete_share_count<'a>(
        &'a self,
        symbol: &'a Symbol,
        period_end: CalendarDate,
    ) -> CacheFut<'a, WriteCompleted> {
        Box::pin(self.0.delete_share_count(symbol, period_end))
    }

    fn clear_all(&self) -> CacheFut<'_, WriteCompleted> {
        Box::pin(self.0.clear_all())
    }

    fn clear_market(&self, market: KnownMarket) -> CacheFut<'_, WriteCompleted> {
        Box::pin(self.0.clear_market(market))
    }
}

pub struct RememberedFundamentals<F> {
    inner: F,
    clock: Option<Arc<dyn Clock>>,
    no_data_ttl: TimeSpan,
    gate: Option<Arc<dyn FundamentalsGate>>,
    store: Option<Arc<dyn DynFundamentalsCache>>,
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
            store: None,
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
            store: None,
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
    pub fn with_store<S: FundamentalsCacheRepository + 'static>(mut self, store: Arc<S>) -> Self {
        self.store = Some(Arc::new(StoreAdapter(store)));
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
    async fn clear_on_disable(&self, scope: GateClearScope, symbol: &Symbol) {
        match scope {
            GateClearScope::All => {
                self.clear();
                if let Some(store) = self.store.as_ref() {
                    let _cleared = store.clear_all().await;
                }
            }
            GateClearScope::SameMarket => {
                let target_market = infer_symbol_market(symbol.as_str());
                clear_market_book(&self.statements, target_market);
                clear_market_book(&self.shares, target_market);
                if let Some(store) = self.store.as_ref() {
                    let _cleared = store.clear_market(target_market).await;
                }
            }
        }
    }

    async fn check_access_for(
        &self,
        symbol: &Symbol,
    ) -> Result<FundamentalsAccess, InformationError> {
        let Some(gate) = self.gate.as_ref() else {
            return Ok(FundamentalsAccess::Allowed);
        };
        let access = gate.check_symbol_allowed(symbol).await?;
        if access == FundamentalsAccess::Disabled {
            self.clear_on_disable(gate.clear_scope_on_disable(), symbol)
                .await;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LabelFormat {
    Coded,
    Uncoded,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CodeRefresh {
    Needed,
    NotNeeded,
}

const DART_SECTIONS: [&str; 5] = ["BS", "IS", "CIS", "CF", "SCE"];

fn label_format(line: &FinancialLine) -> LabelFormat {
    if line.fact().source() != FinancialSource::Dart {
        return LabelFormat::Other;
    }
    let Some((head, _)) = line.label().as_untrusted_str().split_once(':') else {
        return LabelFormat::Other;
    };
    match head.trim().split_once('@') {
        Some((section, _)) if DART_SECTIONS.contains(&section) => LabelFormat::Coded,
        None if DART_SECTIONS.contains(&head.trim()) => LabelFormat::Uncoded,
        Some(_) | None => LabelFormat::Other,
    }
}

fn code_refresh(read: &DataAvailability<Vec<FinancialStatement>>) -> CodeRefresh {
    let DataAvailability::Available(statements) = read else {
        return CodeRefresh::NotNeeded;
    };
    let formats: Vec<LabelFormat> = statements
        .iter()
        .flat_map(|statement| statement.lines().iter().map(label_format))
        .collect();
    if formats.contains(&LabelFormat::Uncoded) && !formats.contains(&LabelFormat::Coded) {
        CodeRefresh::Needed
    } else {
        CodeRefresh::NotNeeded
    }
}

enum CacheRead<T> {
    Hit(DataAvailability<T>),
    Expired,
}

fn evaluate_entry<T>(
    entry: Entry<T>,
    clock: Option<&Arc<dyn Clock>>,
    no_data_ttl: TimeSpan,
) -> CacheRead<T> {
    match entry {
        Entry::Available(found) => CacheRead::Hit(DataAvailability::Available(found)),
        Entry::NoData { recorded_at } => match (clock, recorded_at) {
            (Some(source), Some(at)) => match at.elapsed_until(source.now()) {
                Ok(elapsed) if elapsed < no_data_ttl => CacheRead::Hit(DataAvailability::NoData),
                Ok(_) | Err(_) => CacheRead::Expired,
            },
            (Some(_) | None, None) | (None, Some(_)) => CacheRead::Hit(DataAvailability::NoData),
        },
    }
}

fn insert_entry<T>(book: &RwLock<BTreeMap<Key, Entry<T>>>, key: Key, entry: Entry<T>) {
    let _previous = match book.write() {
        Ok(mut guard) => guard.insert(key, entry),
        Err(poisoned) => poisoned.into_inner().insert(key, entry),
    };
}

fn entry_from_cached<T>(cached: CachedFundamentals<T>) -> Entry<T> {
    match cached {
        CachedFundamentals::Available(found) => Entry::Available(found),
        CachedFundamentals::NoData { recorded_at } => Entry::NoData { recorded_at },
    }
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
    match evaluate_entry(entry, clock, no_data_ttl) {
        CacheRead::Hit(found) => Some(found),
        CacheRead::Expired => {
            forget(book, key);
            None
        }
    }
}

fn keep<T: Clone>(
    book: &RwLock<BTreeMap<Key, Entry<T>>>,
    key: Key,
    read: &DataAvailability<T>,
    clock: Option<&Arc<dyn Clock>>,
) -> Option<CachedFundamentals<T>> {
    let cached = match read {
        DataAvailability::Available(found) => CachedFundamentals::Available(found.clone()),
        DataAvailability::NoData => CachedFundamentals::NoData {
            recorded_at: clock.map(|source| source.now()),
        },
        DataAvailability::NotConfigured => {
            forget(book, &key);
            return None;
        }
    };
    insert_entry(book, key, entry_from_cached(cached.clone()));
    Some(cached)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StatementScope {
    Consolidated,
    NotShown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShareRefresh {
    Settled,
    Pending,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScopeEvidence {
    NonZeroValue,
    AnyLine,
}

fn statement_scope(statements: &[FinancialStatement], evidence: ScopeEvidence) -> StatementScope {
    let consolidated = statements
        .iter()
        .flat_map(FinancialStatement::lines)
        .filter(|line| line.label().as_untrusted_str().contains("비지배"))
        .any(|line| match evidence {
            ScopeEvidence::NonZeroValue => !line.fact().value().amount().as_decimal().is_zero(),
            ScopeEvidence::AnyLine => true,
        });
    if consolidated {
        StatementScope::Consolidated
    } else {
        StatementScope::NotShown
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScopeChange {
    Narrowed,
    Kept,
}

fn scope_change(old: &Entry<Vec<FinancialStatement>>, fresh: &[FinancialStatement]) -> ScopeChange {
    let old_scope = match old {
        Entry::Available(kept) => statement_scope(kept, ScopeEvidence::NonZeroValue),
        Entry::NoData { .. } => StatementScope::NotShown,
    };
    match (old_scope, statement_scope(fresh, ScopeEvidence::AnyLine)) {
        (StatementScope::Consolidated, StatementScope::NotShown) => ScopeChange::Narrowed,
        (StatementScope::Consolidated | StatementScope::NotShown, StatementScope::Consolidated)
        | (StatementScope::NotShown, StatementScope::NotShown) => ScopeChange::Kept,
    }
}

impl<F: Fundamentals> RememberedFundamentals<F> {
    async fn refresh_share_count(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
        store: &Arc<dyn DynFundamentalsCache>,
    ) -> ShareRefresh {
        let Ok(Some(CachedFundamentals::Available(old))) =
            store.load_share_count(symbol, period_end).await
        else {
            return ShareRefresh::Settled;
        };
        if old.source() != FinancialSource::Dart {
            return ShareRefresh::Settled;
        }
        let key = (symbol.clone(), period_end);
        let Ok(read @ DataAvailability::Available(_)) =
            self.inner.share_count(symbol, period_end).await
        else {
            insert_entry(&self.shares, key, Entry::Available(old));
            return ShareRefresh::Pending;
        };
        if let Some(fresh) = keep(&self.shares, key, &read, self.clock.as_ref()) {
            let _saved = store.save_share_count(symbol, period_end, &fresh).await;
        }
        ShareRefresh::Settled
    }

    async fn refresh_codes(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
        store: &Arc<dyn DynFundamentalsCache>,
        old: Entry<Vec<FinancialStatement>>,
    ) -> Option<DataAvailability<Vec<FinancialStatement>>> {
        let key = (symbol.clone(), period_end);
        let fresh = match self.inner.statements(symbol, period_end).await {
            Ok(DataAvailability::Available(fresh))
                if scope_change(&old, &fresh) == ScopeChange::Kept =>
            {
                fresh
            }
            Ok(_) | Err(_) => {
                insert_entry(&self.statements, key, old);
                return None;
            }
        };
        let shares = self.refresh_share_count(symbol, period_end, store).await;
        let read = DataAvailability::Available(fresh);
        if let Some(kept) = keep(&self.statements, key, &read, self.clock.as_ref())
            && shares == ShareRefresh::Settled
        {
            let _saved = store.save_statements(symbol, period_end, &kept).await;
        }
        Some(read)
    }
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
        if let Some(store) = self.store.as_ref()
            && let Ok(Some(cached)) = store.load_statements(symbol, period_end).await
        {
            let entry = entry_from_cached(cached);
            match evaluate_entry(entry.clone(), self.clock.as_ref(), self.no_data_ttl) {
                CacheRead::Hit(found) if code_refresh(&found) == CodeRefresh::Needed => {
                    return Ok(self
                        .refresh_codes(symbol, period_end, store, entry)
                        .await
                        .unwrap_or(found));
                }
                CacheRead::Hit(found) => {
                    insert_entry(&self.statements, key, entry);
                    return Ok(found);
                }
                CacheRead::Expired => {
                    let _deleted = store.delete_statements(symbol, period_end).await;
                }
            }
        }
        let read = self.inner.statements(symbol, period_end).await?;
        let kept = keep(&self.statements, key, &read, self.clock.as_ref());
        if let Some(store) = self.store.as_ref() {
            match kept {
                Some(cached) => {
                    let _saved = store.save_statements(symbol, period_end, &cached).await;
                }
                None => {
                    let _deleted = store.delete_statements(symbol, period_end).await;
                }
            }
        }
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
        if let Some(store) = self.store.as_ref()
            && let Ok(Some(cached)) = store.load_share_count(symbol, period_end).await
        {
            let entry = entry_from_cached(cached);
            match evaluate_entry(entry.clone(), self.clock.as_ref(), self.no_data_ttl) {
                CacheRead::Hit(found) => {
                    insert_entry(&self.shares, key, entry);
                    return Ok(found);
                }
                CacheRead::Expired => {
                    let _deleted = store.delete_share_count(symbol, period_end).await;
                }
            }
        }
        let read = self.inner.share_count(symbol, period_end).await?;
        let kept = keep(&self.shares, key, &read, self.clock.as_ref());
        if let Some(store) = self.store.as_ref() {
            match kept {
                Some(cached) => {
                    let _saved = store.save_share_count(symbol, period_end, &cached).await;
                }
                None => {
                    let _deleted = store.delete_share_count(symbol, period_end).await;
                }
            }
        }
        Ok(read)
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod l2_tests;

#[cfg(test)]
mod legacy_label_tests;
