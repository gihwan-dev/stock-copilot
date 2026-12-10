use rust_decimal::Decimal;

use super::{
    FactorZScore, MetricDirection, NegativeEquityClass, QuantSectorBucket, QuantStockInput,
    RawPillars, SurvivorEntry, ZERO_Z, robust_standardize,
};
use crate::Amount;
use crate::volatility_arithmetic::saturating_product;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MetricScope {
    AllSectors,
    StandardOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum QuarterCoverage {
    Complete,
    Partial,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OperatingCashFlow {
    Reported,
    NotRead,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MetricUse {
    Used,
    Unused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SectorKind {
    FinancialStatement,
    Standard,
}

pub(super) fn operating_cash_flow(sector: QuantSectorBucket) -> OperatingCashFlow {
    match sector_kind(sector) {
        SectorKind::FinancialStatement => OperatingCashFlow::NotRead,
        SectorKind::Standard => OperatingCashFlow::Reported,
    }
}

fn sector_kind(sector: QuantSectorBucket) -> SectorKind {
    match sector {
        QuantSectorBucket::FinancialsByStatement => SectorKind::FinancialStatement,
        QuantSectorBucket::Financials
        | QuantSectorBucket::InformationTech
        | QuantSectorBucket::Communication
        | QuantSectorBucket::ConsumerDiscretionary
        | QuantSectorBucket::ConsumerStaples
        | QuantSectorBucket::Healthcare
        | QuantSectorBucket::Industrials
        | QuantSectorBucket::MaterialsEnergy
        | QuantSectorBucket::Utilities
        | QuantSectorBucket::EquityReit => SectorKind::Standard,
    }
}

fn metric_use(sector: QuantSectorBucket, scope: MetricScope) -> MetricUse {
    match (scope, sector_kind(sector)) {
        (MetricScope::StandardOnly, SectorKind::FinancialStatement) => MetricUse::Unused,
        (MetricScope::AllSectors, SectorKind::FinancialStatement | SectorKind::Standard)
        | (MetricScope::StandardOnly, SectorKind::Standard) => MetricUse::Used,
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
        SectorKind::FinancialStatement => [
            Amount::new(Decimal::new(3_846, 4)),
            Amount::new(Decimal::new(3_846, 4)),
            Amount::new(Decimal::new(2_308, 4)),
            Amount::new(Decimal::new(0, 4)),
            Amount::new(Decimal::new(0, 4)),
        ],
        SectorKind::Standard => [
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
            SectorKind::FinancialStatement,
            NegativeEquityClass::PositiveEquity
            | NegativeEquityClass::BuybackQuality
            | NegativeEquityClass::DistressedNegative,
        ) => [
            Amount::new(Decimal::new(6_923, 4)),
            Amount::new(Decimal::new(0, 4)),
            Amount::new(Decimal::new(3_077, 4)),
        ],
        (SectorKind::Standard, NegativeEquityClass::BuybackQuality) => [
            Amount::new(Decimal::new(5_625, 4)),
            Amount::new(Decimal::new(4_375, 4)),
            Amount::new(Decimal::new(0, 4)),
        ],
        (
            SectorKind::Standard,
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
        (SectorKind::FinancialStatement, QuarterCoverage::Complete) => [
            Amount::new(Decimal::new(0, 4)),
            Amount::new(Decimal::new(6_667, 4)),
            Amount::new(Decimal::new(3_333, 4)),
        ],
        (SectorKind::FinancialStatement, QuarterCoverage::Partial) => [
            Amount::new(Decimal::new(0, 4)),
            Amount::new(Decimal::new(10_000, 4)),
            Amount::new(Decimal::new(0, 4)),
        ],
        (SectorKind::Standard, QuarterCoverage::Complete) => [
            Amount::new(Decimal::new(4_000, 4)),
            Amount::new(Decimal::new(4_000, 4)),
            Amount::new(Decimal::new(2_000, 4)),
        ],
        (SectorKind::Standard, QuarterCoverage::Partial) => [
            Amount::new(Decimal::new(5_000, 4)),
            Amount::new(Decimal::new(5_000, 4)),
            Amount::new(Decimal::new(0, 4)),
        ],
    }
}

pub(super) fn annual_growth_anchor(sector: QuantSectorBucket, raw: &RawPillars) -> Amount {
    let position = match sector_kind(sector) {
        SectorKind::FinancialStatement => 1_usize,
        SectorKind::Standard => 0_usize,
    };
    raw.g_metrics
        .get(position)
        .copied()
        .unwrap_or(Amount::new(Decimal::ZERO))
}

pub(super) fn operating_growth_floor(input: &QuantStockInput, avg_ta: Amount) -> Amount {
    match sector_kind(input.sector) {
        SectorKind::FinancialStatement => {
            let assets = Amount::new(input.total_assets_curr.as_decimal().max(Decimal::ONE));
            let equity_floor = saturating_product(assets, Amount::new(Decimal::new(5, 2)));
            let equity = Amount::new(input.equity.as_decimal().max(equity_floor.as_decimal()));
            saturating_product(equity, Amount::new(Decimal::new(2, 2)))
        }
        SectorKind::Standard => saturating_product(avg_ta, Amount::new(Decimal::new(5, 2))),
    }
}
