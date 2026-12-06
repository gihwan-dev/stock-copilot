use std::collections::BTreeMap;
use std::sync::RwLock;

use application::{
    DataAvailability, FinancialFact, FinancialStatement, Fundamentals, InformationError,
};
use domain::{CalendarDate, Symbol};

type Key = (Symbol, CalendarDate);

pub struct RememberedFundamentals<F> {
    inner: F,
    statements: RwLock<BTreeMap<Key, Vec<FinancialStatement>>>,
    shares: RwLock<BTreeMap<Key, FinancialFact>>,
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
            statements: RwLock::new(BTreeMap::new()),
            shares: RwLock::new(BTreeMap::new()),
        }
    }
}

fn recall<T: Clone>(book: &RwLock<BTreeMap<Key, T>>, key: &Key) -> Option<T> {
    match book.read() {
        Ok(guard) => guard.get(key).cloned(),
        Err(poisoned) => poisoned.into_inner().get(key).cloned(),
    }
}

fn keep<T: Clone>(book: &RwLock<BTreeMap<Key, T>>, key: Key, read: &DataAvailability<T>) {
    if let DataAvailability::Available(found) = read {
        let _previous = match book.write() {
            Ok(mut guard) => guard.insert(key, found.clone()),
            Err(poisoned) => poisoned.into_inner().insert(key, found.clone()),
        };
    }
}

impl<F: Fundamentals> Fundamentals for RememberedFundamentals<F> {
    async fn statements(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> Result<DataAvailability<Vec<FinancialStatement>>, InformationError> {
        let key = (symbol.clone(), period_end);
        if let Some(found) = recall(&self.statements, &key) {
            return Ok(DataAvailability::Available(found));
        }
        let read = self.inner.statements(symbol, period_end).await?;
        keep(&self.statements, key, &read);
        Ok(read)
    }

    async fn share_count(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> Result<DataAvailability<FinancialFact>, InformationError> {
        let key = (symbol.clone(), period_end);
        if let Some(found) = recall(&self.shares, &key) {
            return Ok(DataAvailability::Available(found));
        }
        let read = self.inner.share_count(symbol, period_end).await?;
        keep(&self.shares, key, &read);
        Ok(read)
    }
}

#[cfg(test)]
mod tests;
