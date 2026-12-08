use crate::{FxRateQuery, MarketDataRepository, PortfolioRepository, SystemPortError};
use domain::{
    AccountId, Allocation, FxPair, FxRate, FxRateKind, FxValidity, PortfolioValuation,
    SectorAssignments, SyncOutcome, Timestamp,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoredView<Value> {
    Missing,
    Recorded(RecordedView<Value>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewFreshness {
    DefinitionPending,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedView<Value> {
    freshness: ViewFreshness,
    recorded_at: Timestamp,
    outcome: SyncOutcome<Value>,
    exchange_rate_lookup: Result<Option<FxRate>, SystemPortError>,
}
impl<Value> RecordedView<Value> {
    #[must_use]
    pub const fn recorded_at(&self) -> Timestamp {
        self.recorded_at
    }
    #[must_use]
    pub const fn outcome(&self) -> &SyncOutcome<Value> {
        &self.outcome
    }
    pub const fn exchange_rate_lookup(&self) -> &Result<Option<FxRate>, SystemPortError> {
        &self.exchange_rate_lookup
    }
    #[must_use]
    pub const fn freshness(&self) -> ViewFreshness {
        self.freshness
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FxLookupPolicy {
    StrictValidOnly,
    AllowLastKnown,
}

#[derive(Debug)]
pub struct GetPortfolioView<'a, Repository, Market> {
    repository: &'a Repository,
    market: &'a Market,
    fx_policy: FxLookupPolicy,
}
impl<'a, Repository: PortfolioRepository, Market: MarketDataRepository>
    GetPortfolioView<'a, Repository, Market>
{
    #[must_use]
    pub const fn new(repository: &'a Repository, market: &'a Market) -> Self {
        Self {
            repository,
            market,
            fx_policy: FxLookupPolicy::StrictValidOnly,
        }
    }
    #[must_use]
    pub const fn allowing_last_known_fx(mut self) -> Self {
        self.fx_policy = FxLookupPolicy::AllowLastKnown;
        self
    }
    async fn resolve_fx_rate(
        &self,
        recorded_at: Timestamp,
    ) -> (Result<Option<FxRate>, SystemPortError>, Option<FxRate>) {
        let at_recorded = self
            .market
            .fx_rate(
                FxPair::UsdKrw,
                FxRateKind::Mid,
                FxRateQuery::At(recorded_at),
            )
            .await;
        match self.fx_policy {
            FxLookupPolicy::StrictValidOnly => {
                let rate = usable_rate(&at_recorded, recorded_at);
                (at_recorded, rate)
            }
            FxLookupPolicy::AllowLastKnown => match at_recorded {
                Ok(Some(found)) => {
                    let lookup = Ok(Some(found));
                    let rate = usable_last_known_at(&lookup, recorded_at);
                    (lookup, rate)
                }
                Ok(None) => {
                    let latest = self
                        .market
                        .fx_rate(FxPair::UsdKrw, FxRateKind::Mid, FxRateQuery::Latest)
                        .await;
                    let rate = usable_latest(&latest);
                    (latest, rate)
                }
                Err(error) => (Err(error), None),
            },
        }
    }
    pub async fn execute(
        &self,
        account: &AccountId,
    ) -> Result<StoredView<PortfolioValuation>, SystemPortError> {
        let Some(record) = self.repository.latest(account).await? else {
            return Ok(StoredView::Missing);
        };
        let (exchange_rate_lookup, rate) = match record.outcome() {
            SyncOutcome::Complete(_) | SyncOutcome::Partial(_) => {
                self.resolve_fx_rate(record.recorded_at()).await
            }
            SyncOutcome::Failed | SyncOutcome::AccessBlocked => (Ok(None), None),
        };
        let outcome = match record.outcome() {
            SyncOutcome::Complete(value) => SyncOutcome::Complete(value.evaluate(rate)),
            SyncOutcome::Partial(value) => SyncOutcome::Partial(value.evaluate(rate)),
            SyncOutcome::Failed => SyncOutcome::Failed,
            SyncOutcome::AccessBlocked => SyncOutcome::AccessBlocked,
        };
        Ok(StoredView::Recorded(RecordedView {
            freshness: ViewFreshness::DefinitionPending,
            recorded_at: record.recorded_at(),
            outcome,
            exchange_rate_lookup,
        }))
    }
}

#[derive(Debug)]
pub struct GetAllocationView<'a, Repository, Market> {
    portfolio: GetPortfolioView<'a, Repository, Market>,
    assignments: SectorAssignments,
}
impl<'a, Repository: PortfolioRepository, Market: MarketDataRepository>
    GetAllocationView<'a, Repository, Market>
{
    #[must_use]
    pub fn new(repository: &'a Repository, market: &'a Market) -> Self {
        Self {
            portfolio: GetPortfolioView::new(repository, market),
            assignments: SectorAssignments::default(),
        }
    }
    #[must_use]
    pub fn with_assignments(self, assignments: SectorAssignments) -> Self {
        Self {
            portfolio: self.portfolio,
            assignments,
        }
    }
    #[must_use]
    pub fn allowing_last_known_fx(self) -> Self {
        Self {
            portfolio: self.portfolio.allowing_last_known_fx(),
            assignments: self.assignments,
        }
    }
    pub async fn execute(
        &self,
        account: &AccountId,
    ) -> Result<StoredView<Allocation>, SystemPortError> {
        let view = match self.portfolio.execute(account).await? {
            StoredView::Missing => return Ok(StoredView::Missing),
            StoredView::Recorded(value) => value,
        };
        let assignments = &self.assignments;
        let outcome = match view.outcome {
            SyncOutcome::Complete(value) => {
                SyncOutcome::Complete(Allocation::new(&value, assignments))
            }
            SyncOutcome::Partial(value) => {
                SyncOutcome::Partial(Allocation::new(&value, assignments))
            }
            SyncOutcome::Failed => SyncOutcome::Failed,
            SyncOutcome::AccessBlocked => SyncOutcome::AccessBlocked,
        };
        Ok(StoredView::Recorded(RecordedView {
            freshness: view.freshness,
            recorded_at: view.recorded_at,
            outcome,
            exchange_rate_lookup: view.exchange_rate_lookup,
        }))
    }
}

fn usable_rate(lookup: &Result<Option<FxRate>, SystemPortError>, at: Timestamp) -> Option<FxRate> {
    lookup.as_ref().ok().copied().flatten().filter(|rate| {
        rate.pair() == FxPair::UsdKrw
            && rate.kind() == FxRateKind::Mid
            && rate.validity_at(at) == FxValidity::Valid
    })
}

fn usable_last_known_at(
    lookup: &Result<Option<FxRate>, SystemPortError>,
    at: Timestamp,
) -> Option<FxRate> {
    lookup.as_ref().ok().copied().flatten().filter(|rate| {
        rate.pair() == FxPair::UsdKrw && rate.kind() == FxRateKind::Mid && rate.as_of() <= at
    })
}

fn usable_latest(lookup: &Result<Option<FxRate>, SystemPortError>) -> Option<FxRate> {
    lookup
        .as_ref()
        .ok()
        .copied()
        .flatten()
        .filter(|rate| rate.pair() == FxPair::UsdKrw && rate.kind() == FxRateKind::Mid)
}

#[cfg(test)]
mod tests {
    use super::usable_rate;
    use crate::{SystemFailure, SystemPort, SystemPortError};
    use domain::{
        FxPair, FxRate, FxRateKind, FxSource, Nanosecond, NumericInput, OffsetSeconds,
        TimeInterval, Timestamp, UnixSeconds,
    };
    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각")
    }
    fn expected_rate(rate: FxRate, timestamp: Timestamp) -> Option<FxRate> {
        match (rate.pair(), rate.kind()) {
            (FxPair::UsdKrw, FxRateKind::Mid) => {
                [at(100), at(173)].contains(&timestamp).then_some(rate)
            }
            (FxPair::UsdKrw, FxRateKind::Buy)
            | (FxPair::KrwUsd, FxRateKind::Mid | FxRateKind::Buy) => None,
        }
    }
    #[test]
    fn only_mid_usd_krw_inside_half_open_validity_is_usable() {
        for (pair, kind) in [
            (FxPair::UsdKrw, FxRateKind::Mid),
            (FxPair::UsdKrw, FxRateKind::Buy),
            (FxPair::KrwUsd, FxRateKind::Mid),
            (FxPair::KrwUsd, FxRateKind::Buy),
        ] {
            let rate = FxRate::parse(
                &NumericInput::try_new("13").expect("입력"),
                pair,
                kind,
                TimeInterval::try_new(at(100), at(200)).expect("구간"),
                FxSource::TossOpenApi,
            )
            .expect("환율");
            for timestamp in [at(99), at(100), at(173), at(200), at(201)] {
                assert_eq!(
                    usable_rate(&Ok(Some(rate)), timestamp),
                    expected_rate(rate, timestamp)
                );
            }
        }
        assert_eq!(usable_rate(&Ok(None), at(123)), None);
        assert_eq!(
            usable_rate(
                &Err(SystemPortError::new(
                    SystemPort::Repository,
                    SystemFailure::InvalidData
                )),
                at(123)
            ),
            None
        );
    }
}

#[cfg(test)]
mod fx_fallback_tests {
    use super::{usable_last_known_at, usable_latest};
    use crate::{SystemFailure, SystemPort, SystemPortError};
    use domain::{
        FxPair, FxRate, FxRateKind, FxSource, Nanosecond, NumericInput, OffsetSeconds,
        TimeInterval, Timestamp, UnixSeconds,
    };

    fn stamp(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각")
    }

    fn rate(pair: FxPair, kind: FxRateKind, start: i64, end: i64) -> FxRate {
        FxRate::parse(
            &NumericInput::try_new("1350").expect("숫자"),
            pair,
            kind,
            TimeInterval::try_new(stamp(start), stamp(end)).expect("구간"),
            FxSource::TossOpenApi,
        )
        .expect("환율")
    }

    #[test]
    fn usable_last_known_at_enforces_pair_kind_and_non_future_as_of_boundary() {
        let valid = rate(FxPair::UsdKrw, FxRateKind::Mid, 100, 200);
        assert_eq!(
            usable_last_known_at(&Ok(Some(valid)), stamp(500)),
            Some(valid)
        );
        assert_eq!(
            usable_last_known_at(&Ok(Some(valid)), stamp(200)),
            Some(valid)
        );
        assert_eq!(
            usable_last_known_at(&Ok(Some(valid)), stamp(100)),
            Some(valid)
        );
        assert_eq!(usable_last_known_at(&Ok(Some(valid)), stamp(99)), None);

        for (pair, kind) in [
            (FxPair::UsdKrw, FxRateKind::Buy),
            (FxPair::KrwUsd, FxRateKind::Mid),
            (FxPair::KrwUsd, FxRateKind::Buy),
        ] {
            let wrong = rate(pair, kind, 100, 200);
            assert_eq!(usable_last_known_at(&Ok(Some(wrong)), stamp(100)), None);
            assert_eq!(usable_last_known_at(&Ok(Some(wrong)), stamp(500)), None);
        }

        assert_eq!(usable_last_known_at(&Ok(None), stamp(150)), None);
        let err = SystemPortError::new(SystemPort::Repository, SystemFailure::InvalidData);
        assert_eq!(usable_last_known_at(&Err(err), stamp(150)), None);
    }

    #[test]
    fn usable_latest_accepts_only_mid_usd_krw() {
        let valid = rate(FxPair::UsdKrw, FxRateKind::Mid, 300, 400);
        assert_eq!(usable_latest(&Ok(Some(valid))), Some(valid));

        for (pair, kind) in [
            (FxPair::UsdKrw, FxRateKind::Buy),
            (FxPair::KrwUsd, FxRateKind::Mid),
            (FxPair::KrwUsd, FxRateKind::Buy),
        ] {
            let wrong = rate(pair, kind, 300, 400);
            assert_eq!(usable_latest(&Ok(Some(wrong))), None);
        }

        assert_eq!(usable_latest(&Ok(None)), None);
        let err = SystemPortError::new(SystemPort::Repository, SystemFailure::InvalidData);
        assert_eq!(usable_latest(&Err(err)), None);
    }
}
