use rust_decimal::Decimal;

use super::tests::{amt, sample_stock};
use super::{
    CrossSectionSampleBasis, FactorZScore, QuantPositionRole, QuantScoredRow, QuantSectorBucket,
    QuantStockInput, SurvivorEntry, extract_raw_pillars, growth_columns, quality_columns,
    score_market_universe, value_columns,
};

const BASELINE_MARKET_WIDE: [(&str, [&str; 6]); 11] = [
    ("105560", ["36.13", "31.07", "27.88", "27.52", "31.65", "0"]),
    (
        "055550",
        ["37.06", "37.39", "39.08", "38.76", "37.80", "10.00"],
    ),
    (
        "086790",
        ["37.93", "43.69", "50.00", "50.00", "43.88", "30.00"],
    ),
    (
        "316140",
        ["38.76", "50.00", "59.68", "61.24", "49.77", "50.00"],
    ),
    (
        "138930",
        ["39.54", "56.30", "63.02", "72.48", "54.68", "70.00"],
    ),
    (
        "005930",
        ["50.00", "38.76", "25.85", "27.52", "38.51", "20.00"],
    ),
    (
        "000660",
        ["53.69", "46.92", "35.08", "38.76", "45.88", "40.00"],
    ),
    (
        "035420",
        ["57.26", "55.09", "44.03", "50.00", "53.17", "60.00"],
    ),
    (
        "035720",
        ["60.74", "63.27", "52.74", "61.24", "60.40", "80.00"],
    ),
    (
        "005380",
        ["64.13", "71.44", "61.24", "72.48", "67.56", "90.00"],
    ),
    (
        "000270",
        ["67.47", "79.60", "66.75", "83.72", "74.25", "100"],
    ),
];

const BASELINE_ABSOLUTE: [(&str, [&str; 6]); 3] = [
    ("105560", ["60.48", "57.50", "77.92", "73.33", "64.77", "0"]),
    (
        "055550",
        ["66.44", "65.00", "92.93", "85.33", "73.76", "50.00"],
    ),
    (
        "005930",
        ["91.78", "71.10", "79.62", "79.33", "81.26", "100"],
    ),
];

struct Reported {
    assets: [i64; 2],
    equity: i64,
    operating: [i64; 2],
    before: &'static str,
    after: &'static str,
}

const REPORTED: [Reported; 10] = [
    Reported {
        assets: [797_923_033_000_000, 757_845_532_000_000],
        equity: 59_048_211_000_000,
        operating: [8_517_711_000_000, 8_045_261_000_000],
        before: "0.0121",
        after: "0.0587",
    },
    Reported {
        assets: [786_013_485_000_000, 739_764_256_000_000],
        equity: 57_959_272_000_000,
        operating: [7_023_357_000_000, 6_458_670_000_000],
        before: "0.0148",
        after: "0.0874",
    },
    Reported {
        assets: [350_685_701_000_000, 312_218_844_000_000],
        equity: 62_724_296_000_000,
        operating: [2_580_469_000_000, 2_499_751_000_000],
        before: "0.0049",
        after: "0.0323",
    },
    Reported {
        assets: [96_450_389_944_868, 87_269_492_540_789],
        equity: 21_257_792_584_430,
        operating: [2_659_143_002_144, 2_649_596_688_033],
        before: "0.0021",
        after: "0.0036",
    },
    Reported {
        assets: [150_283_930_000_000, 137_176_998_000_000],
        equity: 13_303_614_000_000,
        operating: [1_915_104_000_000, 1_188_076_000_000],
        before: "0.1012",
        after: "0.6119",
    },
    Reported {
        assets: [32_174_782_000_000, 29_494_083_000_000],
        equity: 8_863_284_000_000,
        operating: [853_695_000_000, 885_421_000_000],
        before: "-0.0206",
        after: "-0.0358",
    },
    Reported {
        assets: [76_409_775_000_000, 62_805_282_000_000],
        equity: 6_749_866_000_000,
        operating: [649_371_000_000, 606_880_000_000],
        before: "0.0122",
        after: "0.0700",
    },
    Reported {
        assets: [500_692_621_000_000, 472_219_838_000_000],
        equity: 36_454_735_000_000,
        operating: [3_655_589_000_000, 3_594_087_000_000],
        before: "0.0025",
        after: "0.0171",
    },
    Reported {
        assets: [136_161_928_000_000, 109_220_199_000_000],
        equity: 12_010_273_000_000,
        operating: [2_345_329_000_000, 1_199_724_000_000],
        before: "0.1867",
        after: "0.9549",
    },
    Reported {
        assets: [178_534_378_000_000, 160_146_432_000_000],
        equity: 13_875_234_000_000,
        operating: [1_147_250_000_000, 1_096_965_000_000],
        before: "0.0059",
        after: "0.0458",
    },
];

fn decimal(raw: &str) -> Decimal {
    crate::Amount::parse(&crate::AmountInput::new(raw))
        .expect("소수")
        .as_decimal()
}

fn named_financial(symbol: &str, mult: i64) -> QuantStockInput {
    let mut stock = sample_stock(symbol, QuantPositionRole::Candidate, mult);
    stock.sector = QuantSectorBucket::Financials;
    stock.total_assets_curr = amt(6_000_000_000_000, 0);
    stock.total_assets_prev = amt(5_600_000_000_000, 0);
    stock.equity = amt(
        650_000_000_000_i64.saturating_add(mult.saturating_mul(30_000_000_000)),
        0,
    );
    stock.revenue_prev_fy = amt(
        480_000_000_000_i64.saturating_add(mult.saturating_mul(9_000_000_000)),
        0,
    );
    stock.ebit_prev_fy = amt(
        60_000_000_000_i64.saturating_sub(mult.saturating_mul(4_000_000_000)),
        0,
    );
    stock.total_debt = amt(900_000_000_000, 0);
    stock
}

fn named_universe() -> Vec<QuantStockInput> {
    let mut out = Vec::new();
    for (mult, symbol) in (0_i64..).zip(["105560", "055550", "086790", "316140", "138930"]) {
        out.push(named_financial(symbol, mult));
    }
    for (mult, symbol) in
        (0_i64..).zip(["005930", "000660", "035420", "035720", "005380", "000270"])
    {
        let mut stock = sample_stock(symbol, QuantPositionRole::Candidate, mult);
        stock.revenue_prev_fy = amt(
            500_000_000_000_i64.saturating_add(mult.saturating_mul(30_000_000_000)),
            0,
        );
        out.push(stock);
    }
    out
}

fn assert_baseline(rows: &[QuantScoredRow], expected: &[(&str, [&str; 6])]) {
    assert_eq!(rows.len(), expected.len());
    for (row, (symbol, scores)) in rows.iter().zip(expected) {
        assert_eq!(row.symbol.as_str(), *symbol);
        let found = [
            row.quality_score.as_decimal(),
            row.value_score.as_decimal(),
            row.growth_score.as_decimal(),
            row.momentum_score.as_decimal(),
            row.total_score.as_decimal(),
            row.percentile_rank.as_decimal(),
        ];
        assert_eq!(found, scores.map(decimal), "{symbol}");
    }
}

fn reported_financial(sample: &Reported, sector: QuantSectorBucket) -> QuantStockInput {
    let mut bank = sample_stock("105560", QuantPositionRole::Candidate, 0);
    let [assets, prior_assets] = sample.assets;
    let [operating, prior_operating] = sample.operating;
    bank.sector = sector;
    bank.total_assets_curr = amt(assets, 0);
    bank.total_assets_prev = amt(prior_assets, 0);
    bank.equity = amt(sample.equity, 0);
    bank.ebit_ttm = amt(operating, 0);
    bank.ebit_prev_fy = amt(prior_operating, 0);
    bank.revenue_ttm = amt(0, 0);
    bank.revenue_prev_fy = amt(0, 0);
    bank
}

fn operating_growth(input: &QuantStockInput) -> Decimal {
    extract_raw_pillars(input)
        .g_metrics
        .get(1)
        .map(crate::Amount::as_decimal)
        .expect("영업이익 성장")
}

fn survivors(inputs: &[QuantStockInput]) -> Vec<SurvivorEntry<'_>> {
    inputs
        .iter()
        .map(|item| SurvivorEntry {
            item,
            hard_codes: Vec::new(),
            pillars: extract_raw_pillars(item),
        })
        .collect()
}

fn standard_tail(column: &[FactorZScore], skip: usize) -> Vec<FactorZScore> {
    column.iter().skip(skip).copied().collect()
}

fn reported_bank(symbol: &str, mult: i64) -> QuantStockInput {
    let mut bank = named_financial(symbol, mult);
    bank.sector = QuantSectorBucket::FinancialsByStatement;
    bank.revenue_ttm = amt(0, 0);
    bank.revenue_prev_fy = amt(0, 0);
    bank.total_debt = amt(0, 0);
    bank.cash_and_short_inv = amt(0, 0);
    bank.ocf_ttm = amt(0, 0);
    bank.fcf_ttm = amt(0, 0);
    bank
}

#[test]
fn name_rule_financials_on_general_statements_score_exactly_as_before() {
    let wide = score_market_universe(&named_universe());
    assert!(
        wide.iter()
            .all(|row| row.basis == CrossSectionSampleBasis::MarketWide)
    );
    assert_baseline(&wide, &BASELINE_MARKET_WIDE);
    let small = score_market_universe(&[
        named_financial("105560", 1),
        named_financial("055550", 3),
        sample_stock("005930", QuantPositionRole::Held, 2),
    ]);
    assert!(
        small
            .iter()
            .all(|row| row.basis == CrossSectionSampleBasis::AbsoluteFallback)
    );
    assert_baseline(&small, &BASELINE_ABSOLUTE);
}

#[test]
fn reported_financial_operating_growth_uses_an_equity_floor_and_keeps_real_growth() {
    for sample in &REPORTED {
        let reported = reported_financial(sample, QuantSectorBucket::FinancialsByStatement);
        assert_eq!(operating_growth(&reported), decimal(sample.after));
        let named = reported_financial(sample, QuantSectorBucket::Financials);
        assert_eq!(operating_growth(&named), decimal(sample.before));
    }
}

#[test]
fn the_equity_floor_binds_only_when_prior_operating_profit_is_near_zero() {
    let near_zero = Reported {
        assets: [10_000_000_000_000, 9_000_000_000_000],
        equity: 1_000_000_000_000,
        operating: [30_000_000_000, 10_000_000_000],
        before: "0.0421",
        after: "1.0000",
    };
    let reported = reported_financial(&near_zero, QuantSectorBucket::FinancialsByStatement);
    assert_eq!(operating_growth(&reported), decimal(near_zero.after));
    let named = reported_financial(&near_zero, QuantSectorBucket::Financials);
    assert_eq!(operating_growth(&named), decimal(near_zero.before));
    let mut thin_equity = reported;
    thin_equity.equity = amt(-5_000_000_000_000, 0);
    assert_eq!(operating_growth(&thin_equity), decimal("2"));
}

#[test]
fn a_small_universe_scores_reported_financial_growth_on_the_real_rate() {
    let bank = reported_financial(&REPORTED[0], QuantSectorBucket::FinancialsByStatement);
    let rows = score_market_universe(&[bank, sample_stock("005930", QuantPositionRole::Held, 2)]);
    let bank_row = rows
        .iter()
        .find(|row| row.symbol.as_str() == "105560")
        .expect("금융 행");
    assert_eq!(bank_row.basis, CrossSectionSampleBasis::AbsoluteFallback);
    assert_eq!(bank_row.growth_score.as_decimal(), decimal("50.87"));
}

#[test]
fn columns_reported_financials_skip_keep_standard_rows_unchanged() {
    let makers: Vec<QuantStockInput> = (0_i64..6)
        .zip(["005930", "000660", "035420", "035720", "005380", "000270"])
        .map(|(mult, symbol)| {
            let mut maker = sample_stock(symbol, QuantPositionRole::Candidate, mult);
            maker.total_debt = amt(
                100_000_000_000_i64.saturating_add(mult.saturating_mul(60_000_000_000)),
                0,
            );
            maker
        })
        .collect();
    let mut mixed: Vec<QuantStockInput> = (0_i64..5)
        .zip(["105560", "055550", "086790", "316140", "138930"])
        .map(|(mult, symbol)| reported_bank(symbol, mult))
        .collect();
    mixed.extend(makers.iter().cloned());
    let alone = survivors(&makers);
    let together = survivors(&mixed);
    let banks = 5_usize;
    let [_, _, _, accruals_alone, debt_alone] = quality_columns(&alone);
    let [_, _, _, accruals_mixed, debt_mixed] = quality_columns(&together);
    assert_eq!(standard_tail(&accruals_mixed, banks), accruals_alone);
    assert_eq!(standard_tail(&debt_mixed, banks), debt_alone);
    let [_, cash_yield_alone, _] = value_columns(&alone);
    let [_, cash_yield_mixed, _] = value_columns(&together);
    assert_eq!(standard_tail(&cash_yield_mixed, banks), cash_yield_alone);
    let [revenue_alone, _, _] = growth_columns(&alone);
    let [revenue_mixed, _, _] = growth_columns(&together);
    assert_eq!(standard_tail(&revenue_mixed, banks), revenue_alone);
    assert!(
        accruals_mixed
            .iter()
            .take(banks)
            .all(|z_score| z_score.as_decimal().is_zero())
    );
}
