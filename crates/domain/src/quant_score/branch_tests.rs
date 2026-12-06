use rust_decimal::Decimal;

use super::tests::{amt, sample_stock};
use super::{
    CautionReason, ConsecutiveOperatingLoss, CrossSectionSampleBasis, HardFilterCode, KrFlowInputs,
    MarketWarningState, NegativeEquityClass, QuantPositionRole, QuantScore, QuantSectorBucket,
    QuantStockInput, ReplacementHint, ReviewTier, TrendHealth, classify_negative_equity,
    evaluate_hard_filters, score_market_universe, vecdeque_median,
};
use crate::{DisplayPrecision, KnownMarket};

fn candidate(symbol: &str, mult: i64) -> QuantStockInput {
    sample_stock(symbol, QuantPositionRole::Candidate, mult)
}

fn us_buyback() -> QuantStockInput {
    let mut burger = candidate("MCD", 2);
    burger.market = KnownMarket::Us;
    burger.equity = amt(-6_000_000_000, 0);
    burger.treasury_stock_abs = None;
    burger.three_year_buyback_and_div = Some(amt(10_000_000_000, 0));
    burger.total_assets_curr = amt(55_000_000_000, 0);
    burger.total_assets_prev = amt(0, 0);
    burger.total_debt = amt(38_000_000_000, 0);
    burger.cash_and_short_inv = amt(4_000_000_000, 0);
    burger.market_cap = amt(210_000_000_000, 0);
    burger.ebit_ttm = amt(11_500_000_000, 0);
    burger.ocf_ttm = amt(9_500_000_000, 0);
    burger.fcf_ttm = amt(7_300_000_000, 0);
    burger
}

#[test]
fn scores_expose_their_value_and_display_digits() {
    let score = QuantScore::new(Decimal::new(61_256, 3));
    assert_eq!(score.as_decimal(), Decimal::new(6_126, 2));
    assert_eq!(
        score
            .display(DisplayPrecision::try_new(1).expect("자릿수"))
            .as_str(),
        "61.3"
    );
    assert_eq!(vecdeque_median(&[]).as_decimal(), Decimal::ZERO);
    assert_eq!(
        vecdeque_median(&[amt(7, 0)]).as_decimal(),
        Decimal::from(7_u32)
    );
}

#[test]
fn hard_filters_flag_warning_liquidity_and_distress() {
    let mut warned = candidate("000001", 0);
    warned.warning = MarketWarningState::WarnedOrHalted;
    assert_eq!(
        evaluate_hard_filters(&warned),
        vec![HardFilterCode::H1MarketWarning]
    );

    let mut penny = candidate("000002", 0);
    penny.close_price = amt(500, 0);
    assert_eq!(
        evaluate_hard_filters(&penny),
        vec![HardFilterCode::H2LowLiquidityOrPenny]
    );

    let mut burning = candidate("000003", 0);
    burning.consecutive_loss = ConsecutiveOperatingLoss::TwoYearsOrMore;
    burning.ocf_ttm = amt(-400_000_000_000, 0);
    assert_eq!(
        evaluate_hard_filters(&burning),
        vec![HardFilterCode::H3FinancialDistress]
    );
    burning.cash_and_short_inv = amt(900_000_000_000, 0);
    burning.ebit_ttm = amt(1, 0);
    assert_eq!(
        evaluate_hard_filters(&burning),
        vec![HardFilterCode::H3FinancialDistress]
    );
    burning.ocf_ttm = amt(10, 0);
    burning.total_debt = amt(0, 0);
    assert_eq!(
        evaluate_hard_filters(&burning),
        Vec::<HardFilterCode>::new()
    );
}

#[test]
fn hard_filters_flag_short_overheat_and_dilution() {
    let mut shorted = candidate("000004", 0);
    shorted.kr_flow = Some(KrFlowInputs {
        foreign_inst_net_ratio: amt(0, 0),
        program_non_arb_ratio: amt(0, 0),
        margin_balance_pct: amt(1, 0),
        short_turnover_20d_pct: amt(25, 0),
        lending_growth_20d_pct: amt(35, 0),
    });
    assert_eq!(
        evaluate_hard_filters(&shorted),
        vec![HardFilterCode::H4CreditOrShortOverheat]
    );

    let mut diluted = candidate("000005", 0);
    diluted.share_growth_1y_pct = Some(amt(25, 0));
    assert_eq!(
        evaluate_hard_filters(&diluted),
        Vec::<HardFilterCode>::new()
    );
    diluted.ocf_ttm = amt(-1, 0);
    assert!(evaluate_hard_filters(&diluted).contains(&HardFilterCode::H5ExcessiveDilution));
    diluted.ocf_ttm = amt(1, 0);
    diluted.share_growth_1y_pct = Some(amt(35, 0));
    assert_eq!(
        evaluate_hard_filters(&diluted),
        vec![HardFilterCode::H5ExcessiveDilution]
    );

    assert_eq!(
        classify_negative_equity(&us_buyback()),
        NegativeEquityClass::BuybackQuality
    );
}

#[test]
fn us_universe_with_buyback_quality_scores_on_two_value_metrics() {
    let mut universe: Vec<QuantStockInput> = (0_i64..5)
        .map(|mult| {
            let mut stock = candidate("AAPL", mult);
            stock.market = KnownMarket::Us;
            stock
        })
        .collect();
    universe.push(us_buyback());
    let scored = score_market_universe(&universe);
    assert_eq!(scored.len(), 6);
    assert!(
        scored
            .iter()
            .all(|row| row.basis == CrossSectionSampleBasis::MarketWide)
    );
}

#[test]
fn financial_and_reit_holdings_use_their_own_quality_and_value_metrics() {
    let mut bank = sample_stock("105560", QuantPositionRole::Held, 1);
    bank.sector = QuantSectorBucket::Financials;
    let mut reit = sample_stock("330590", QuantPositionRole::Held, 1);
    reit.sector = QuantSectorBucket::EquityReit;
    let mut universe = vec![bank, reit];
    universe.extend((0_i64..4).map(|mult| candidate("005930", mult)));
    let scored = score_market_universe(&universe);
    assert_eq!(scored.len(), 6);
    assert_eq!(
        scored.first().map(|row| row.sector),
        Some(QuantSectorBucket::Financials)
    );
}

#[test]
fn fifteen_clean_names_in_one_sector_switch_to_sector_neutral_basis() {
    let universe: Vec<QuantStockInput> =
        (0_i64..16).map(|mult| candidate("005930", mult)).collect();
    let scored = score_market_universe(&universe);
    assert!(
        scored
            .iter()
            .all(|row| row.basis == CrossSectionSampleBasis::SectorNeutral)
    );
}

#[test]
fn small_universes_fall_back_to_absolute_scores_and_flag_every_caution() {
    let lone = score_market_universe(&[candidate("005930", 5)]);
    let only = lone.first().expect("한 종목");
    assert_eq!(only.basis, CrossSectionSampleBasis::AbsoluteFallback);
    assert_eq!(only.percentile_rank.as_decimal(), Decimal::from(50_u32));

    let mut troubled = sample_stock("000020", QuantPositionRole::Held, 0);
    troubled.ebit_ttm = amt(-100_000_000_000, 0);
    troubled.ocf_ttm = amt(-10_000_000_000, 0);
    troubled.fcf_ttm = amt(-20_000_000_000, 0);
    troubled.return_20d_pct = amt(45, 0);
    troubled.share_growth_1y_pct = Some(amt(16, 0));
    troubled.trend = TrendHealth::Broken;
    troubled.kr_flow = Some(KrFlowInputs {
        foreign_inst_net_ratio: amt(0, 0),
        program_non_arb_ratio: amt(0, 0),
        margin_balance_pct: amt(6, 0),
        short_turnover_20d_pct: amt(0, 0),
        lending_growth_20d_pct: amt(0, 0),
    });
    let mut illusion = sample_stock("000030", QuantPositionRole::Held, 0);
    illusion.net_income_ttm = amt(400_000_000_000, 0);
    illusion.ocf_ttm = amt(100_000_000_000, 0);
    illusion.kr_flow = None;
    let mut unprofitable = sample_stock("000040", QuantPositionRole::Held, 0);
    unprofitable.net_income_ttm = amt(-1, 0);
    let mut cash_rich = sample_stock("000050", QuantPositionRole::Held, 0);
    cash_rich.net_income_ttm = amt(400_000_000_000, 0);
    cash_rich.ocf_ttm = amt(400_000_000_000, 0);
    let scored = score_market_universe(&[troubled, illusion, unprofitable, cash_rich]);
    let troubled_row = scored.first().expect("부진 종목");
    assert_eq!(troubled_row.tier, ReviewTier::CautionNeeded);
    for reason in [
        CautionReason::WeakQuality,
        CautionReason::OperatingAndCashLoss,
        CautionReason::OvervaluedLowQuality,
        CautionReason::ShortTermOverheated,
        CautionReason::HighCreditOrShort,
        CautionReason::ShareDilutionWarning,
        CautionReason::BrokenTrend,
    ] {
        assert!(troubled_row.cautions.contains(&reason), "{reason:?}");
    }
    assert!(
        scored
            .get(1)
            .expect("이익 착시")
            .cautions
            .contains(&CautionReason::EarningsIllusionPenalty)
    );
}

#[test]
fn a_strong_candidate_close_to_the_weakest_holding_gets_no_swap_hint() {
    let held = sample_stock("000020", QuantPositionRole::Held, 4);
    let mut universe = vec![held];
    universe.extend((-3_i64..1).map(|mult| candidate("005930", mult)));
    universe.push(candidate("012450", 5));
    let scored = score_market_universe(&universe);
    let top = scored.last().expect("후보");
    assert_eq!(top.tier, ReviewTier::PriorityReview);
    assert_eq!(top.replacement, ReplacementHint::None);
}
