use rust_decimal::Decimal;

use super::sector_scope::{QuarterCoverage, growth_weights, quality_weights, value_weights};
use super::tests::{amt, sample_stock};
use super::{
    CrossSectionSampleBasis, HardFilterCode, NegativeEquityClass, QuantPositionRole,
    QuantScoredRow, QuantSectorBucket, QuantStockInput, evaluate_hard_filters,
    score_market_universe,
};
use crate::Amount;

fn financial(symbol: &str, mult: i64) -> QuantStockInput {
    let mut bank = sample_stock(symbol, QuantPositionRole::Candidate, mult);
    bank.sector = QuantSectorBucket::FinancialsByStatement;
    bank.total_assets_curr = amt(9_000_000_000_000, 0);
    bank.total_assets_prev = amt(8_500_000_000_000, 0);
    bank.equity = amt(
        700_000_000_000_i64.saturating_add(mult.saturating_mul(40_000_000_000)),
        0,
    );
    bank.revenue_ttm = amt(0, 0);
    bank.revenue_prev_fy = amt(0, 0);
    bank.total_debt = amt(0, 0);
    bank.cash_and_short_inv = amt(0, 0);
    bank.ocf_ttm = amt(0, 0);
    bank.fcf_ttm = amt(0, 0);
    bank
}

fn technology(symbol: &str, mult: i64) -> QuantStockInput {
    sample_stock(symbol, QuantPositionRole::Candidate, mult)
}

fn mixed_universe() -> Vec<QuantStockInput> {
    let banks = ["105560", "055550", "086790", "316140", "024110", "138930"];
    let makers = ["005930", "000660", "035420", "035720", "005380", "000270"];
    let mut universe: Vec<QuantStockInput> = Vec::new();
    for (mult, symbol) in (0_i64..).zip(banks) {
        universe.push(financial(symbol, mult));
    }
    for (mult, symbol) in (0_i64..).zip(makers) {
        universe.push(technology(symbol, mult));
    }
    universe
}

fn with_unused_columns_scrambled(universe: &[QuantStockInput]) -> Vec<QuantStockInput> {
    universe
        .iter()
        .zip(1_i64..)
        .map(|(stock, step)| {
            let mut scrambled = stock.clone();
            if scrambled.sector == QuantSectorBucket::FinancialsByStatement {
                scrambled.revenue_ttm = amt(step.saturating_mul(7_000_000_000_000), 0);
                scrambled.revenue_prev_fy = amt(step.saturating_mul(900_000_000_000), 0);
                scrambled.ocf_ttm = amt(step.saturating_mul(-3_000_000_000_000), 0);
                scrambled.fcf_ttm = amt(step.saturating_mul(5_000_000_000_000), 0);
                scrambled.total_debt = amt(step.saturating_mul(40_000_000_000_000), 0);
                scrambled.cash_and_short_inv = amt(step.saturating_mul(2_000_000_000_000), 0);
            }
            scrambled
        })
        .collect()
}

fn row_of<'a>(rows: &'a [QuantScoredRow], symbol: &str) -> &'a QuantScoredRow {
    rows.iter()
        .find(|row| row.symbol.as_str() == symbol)
        .expect("채점 행")
}

fn sum(weights: &[Amount]) -> Decimal {
    weights.iter().map(Amount::as_decimal).sum()
}

#[test]
fn financial_scores_ignore_revenue_cash_flow_debt_and_cash_for_every_stock() {
    let universe = mixed_universe();
    let baseline = score_market_universe(&universe);
    assert_eq!(baseline.len(), 12);
    assert!(
        baseline
            .iter()
            .all(|row| row.basis == CrossSectionSampleBasis::MarketWide)
    );
    assert_eq!(
        score_market_universe(&with_unused_columns_scrambled(&universe)),
        baseline
    );
}

#[test]
fn a_financial_stock_still_moves_with_its_return_on_equity_and_assets() {
    let universe = mixed_universe();
    let baseline = score_market_universe(&universe);
    let mut richer = universe;
    for stock in &mut richer {
        if stock.symbol.as_str() == "105560" {
            stock.net_income_ttm = amt(400_000_000_000, 0);
        }
    }
    let raised = score_market_universe(&richer);
    assert!(
        row_of(&raised, "105560").quality_score.as_decimal()
            > row_of(&baseline, "105560").quality_score.as_decimal()
    );
    assert!(
        row_of(&raised, "105560").value_score.as_decimal()
            > row_of(&baseline, "105560").value_score.as_decimal()
    );
}

#[test]
fn financial_pillar_weights_renormalize_over_the_metrics_r18_names() {
    let bank = QuantSectorBucket::FinancialsByStatement;
    let maker = QuantSectorBucket::InformationTech;
    let named = QuantSectorBucket::Financials;
    let positive = NegativeEquityClass::PositiveEquity;
    assert_eq!(
        quality_weights(bank).map(|weight| weight.as_decimal()),
        [
            Decimal::new(3_846, 4),
            Decimal::new(3_846, 4),
            Decimal::new(2_308, 4),
            Decimal::ZERO,
            Decimal::ZERO,
        ]
    );
    assert_eq!(
        value_weights(bank, positive).map(|weight| weight.as_decimal()),
        [
            Decimal::new(6_923, 4),
            Decimal::ZERO,
            Decimal::new(3_077, 4)
        ]
    );
    assert_eq!(
        growth_weights(bank, QuarterCoverage::Partial).map(|weight| weight.as_decimal()),
        [Decimal::ZERO, Decimal::ONE, Decimal::ZERO]
    );
    for weights in [
        quality_weights(bank).to_vec(),
        quality_weights(maker).to_vec(),
        value_weights(bank, positive).to_vec(),
        value_weights(maker, positive).to_vec(),
        value_weights(maker, NegativeEquityClass::BuybackQuality).to_vec(),
        growth_weights(bank, QuarterCoverage::Complete).to_vec(),
        growth_weights(maker, QuarterCoverage::Complete).to_vec(),
        growth_weights(maker, QuarterCoverage::Partial).to_vec(),
    ] {
        assert_eq!(sum(&weights), Decimal::ONE);
    }
    assert_eq!(quality_weights(named), quality_weights(maker));
    assert_eq!(
        value_weights(named, positive),
        value_weights(maker, positive)
    );
    assert_eq!(
        growth_weights(named, QuarterCoverage::Partial),
        growth_weights(maker, QuarterCoverage::Partial)
    );
}

#[test]
fn a_small_universe_grows_financials_on_operating_profit_not_revenue() {
    let base = [financial("105560", 1), technology("005930", 1)];
    let mut revenue_moved = base.clone();
    for stock in &mut revenue_moved {
        stock.revenue_prev_fy = amt(100_000_000_000, 0);
    }
    let before = score_market_universe(&base);
    let after = score_market_universe(&revenue_moved);
    assert!(
        before
            .iter()
            .all(|row| row.basis == CrossSectionSampleBasis::AbsoluteFallback)
    );
    assert_eq!(
        row_of(&after, "105560").growth_score,
        row_of(&before, "105560").growth_score
    );
    assert_ne!(
        row_of(&after, "005930").growth_score,
        row_of(&before, "005930").growth_score
    );
    let mut profit_moved = base;
    for stock in &mut profit_moved {
        stock.ebit_prev_fy = amt(100_000_000_000, 0);
    }
    let slowed = score_market_universe(&profit_moved);
    assert!(
        row_of(&slowed, "105560").growth_score.as_decimal()
            < row_of(&before, "105560").growth_score.as_decimal()
    );
}

fn diluted(mut stock: QuantStockInput, growth_pct: i64) -> Vec<HardFilterCode> {
    stock.share_growth_1y_pct = Some(amt(growth_pct, 0));
    evaluate_hard_filters(&stock)
        .into_iter()
        .filter(|code| *code == HardFilterCode::H5ExcessiveDilution)
        .collect()
}

#[test]
fn reported_financials_are_judged_on_dilution_alone_without_the_unread_cash_flow() {
    let bank = financial("105560", 1);
    assert_eq!(diluted(bank.clone(), 25), Vec::new());
    assert_eq!(diluted(bank, 30), vec![HardFilterCode::H5ExcessiveDilution]);
    let mut named = financial("055550", 1);
    named.sector = QuantSectorBucket::Financials;
    assert_eq!(
        diluted(named, 25),
        vec![HardFilterCode::H5ExcessiveDilution]
    );
    let mut burning = technology("005930", 1);
    burning.ocf_ttm = amt(-1, 0);
    assert_eq!(
        diluted(burning.clone(), 20),
        vec![HardFilterCode::H5ExcessiveDilution]
    );
    assert_eq!(diluted(burning, 19), Vec::new());
    let mut earning = technology("000660", 1);
    earning.ocf_ttm = amt(1, 0);
    assert_eq!(diluted(earning, 25), Vec::new());
}
