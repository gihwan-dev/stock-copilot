use rust_decimal::Decimal;

use super::{
    FactorZScore, MetricDirection, NegativeEquityClass, QuantSectorBucket, RawPillars,
    SurvivorEntry, ZERO_Z, robust_standardize,
};
use crate::Amount;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MetricScope {
    AllSectors,
    NonFinancial,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum QuarterCoverage {
    Complete,
    Partial,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MetricUse {
    Used,
    Unused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SectorKind {
    Financial,
    NonFinancial,
}

fn sector_kind(sector: QuantSectorBucket) -> SectorKind {
    match sector {
        QuantSectorBucket::Financials => SectorKind::Financial,
        QuantSectorBucket::InformationTech
        | QuantSectorBucket::Communication
        | QuantSectorBucket::ConsumerDiscretionary
        | QuantSectorBucket::ConsumerStaples
        | QuantSectorBucket::Healthcare
        | QuantSectorBucket::Industrials
        | QuantSectorBucket::MaterialsEnergy
        | QuantSectorBucket::Utilities
        | QuantSectorBucket::EquityReit => SectorKind::NonFinancial,
    }
}

fn metric_use(sector: QuantSectorBucket, scope: MetricScope) -> MetricUse {
    match (scope, sector_kind(sector)) {
        (MetricScope::NonFinancial, SectorKind::Financial) => MetricUse::Unused,
        (MetricScope::AllSectors, SectorKind::Financial | SectorKind::NonFinancial)
        | (MetricScope::NonFinancial, SectorKind::NonFinancial) => MetricUse::Used,
    }
}

pub(super) fn standardize_scoped(
    survivors: &[SurvivorEntry<'_>],
    pick: fn(&RawPillars) -> Amount,
    dir: MetricDirection,
    scope: MetricScope,
) -> Vec<FactorZScore> {
    let used: Vec<Amount> = survivors
        .iter()
        .filter(|entry| metric_use(entry.item.sector, scope) == MetricUse::Used)
        .map(|entry| pick(&entry.pillars))
        .collect();
    let mut standardized = robust_standardize(&used, dir).into_iter();
    survivors
        .iter()
        .map(|entry| match metric_use(entry.item.sector, scope) {
            MetricUse::Used => standardized.next().unwrap_or(ZERO_Z),
            MetricUse::Unused => ZERO_Z,
        })
        .collect()
}

pub(super) fn quality_weights(sector: QuantSectorBucket) -> [Amount; 5] {
    match sector_kind(sector) {
        SectorKind::Financial => [
            Amount::new(Decimal::new(3_846, 4)),
            Amount::new(Decimal::new(3_846, 4)),
            Amount::new(Decimal::new(2_308, 4)),
            Amount::new(Decimal::new(0, 4)),
            Amount::new(Decimal::new(0, 4)),
        ],
        SectorKind::NonFinancial => [
            Amount::new(Decimal::new(2_500, 4)),
            Amount::new(Decimal::new(2_500, 4)),
            Amount::new(Decimal::new(1_500, 4)),
            Amount::new(Decimal::new(2_000, 4)),
            Amount::new(Decimal::new(1_500, 4)),
        ],
    }
}

pub(super) fn value_weights(sector: QuantSectorBucket, equity: NegativeEquityClass) -> [Amount; 3] {
    match (sector_kind(sector), equity) {
        (
            SectorKind::Financial,
            NegativeEquityClass::PositiveEquity
            | NegativeEquityClass::BuybackQuality
            | NegativeEquityClass::DistressedNegative,
        ) => [
            Amount::new(Decimal::new(6_923, 4)),
            Amount::new(Decimal::new(0, 4)),
            Amount::new(Decimal::new(3_077, 4)),
        ],
        (SectorKind::NonFinancial, NegativeEquityClass::BuybackQuality) => [
            Amount::new(Decimal::new(5_625, 4)),
            Amount::new(Decimal::new(4_375, 4)),
            Amount::new(Decimal::new(0, 4)),
        ],
        (
            SectorKind::NonFinancial,
            NegativeEquityClass::PositiveEquity | NegativeEquityClass::DistressedNegative,
        ) => [
            Amount::new(Decimal::new(4_500, 4)),
            Amount::new(Decimal::new(3_500, 4)),
            Amount::new(Decimal::new(2_000, 4)),
        ],
    }
}

pub(super) fn growth_weights(sector: QuantSectorBucket, quarter: QuarterCoverage) -> [Amount; 3] {
    match (sector_kind(sector), quarter) {
        (SectorKind::Financial, QuarterCoverage::Complete) => [
            Amount::new(Decimal::new(0, 4)),
            Amount::new(Decimal::new(6_667, 4)),
            Amount::new(Decimal::new(3_333, 4)),
        ],
        (SectorKind::Financial, QuarterCoverage::Partial) => [
            Amount::new(Decimal::new(0, 4)),
            Amount::new(Decimal::new(10_000, 4)),
            Amount::new(Decimal::new(0, 4)),
        ],
        (SectorKind::NonFinancial, QuarterCoverage::Complete) => [
            Amount::new(Decimal::new(4_000, 4)),
            Amount::new(Decimal::new(4_000, 4)),
            Amount::new(Decimal::new(2_000, 4)),
        ],
        (SectorKind::NonFinancial, QuarterCoverage::Partial) => [
            Amount::new(Decimal::new(5_000, 4)),
            Amount::new(Decimal::new(5_000, 4)),
            Amount::new(Decimal::new(0, 4)),
        ],
    }
}

pub(super) fn annual_growth_anchor(sector: QuantSectorBucket, raw: &RawPillars) -> Amount {
    let position = match sector_kind(sector) {
        SectorKind::Financial => 1_usize,
        SectorKind::NonFinancial => 0_usize,
    };
    raw.g_metrics
        .get(position)
        .copied()
        .unwrap_or(Amount::new(Decimal::ZERO))
}
