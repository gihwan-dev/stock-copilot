use std::collections::{BTreeMap, VecDeque};

use rust_decimal::Decimal;

use crate::macro_regime::{RoundPlaces, round_banker};
use crate::volatility_arithmetic::{
    quotient_or, saturating_difference, saturating_product, saturating_sum,
};
use crate::{Amount, KnownMarket, Symbol};

mod sector_scope;
use sector_scope::{
    MetricScope, OperatingCashFlow, QuarterCoverage, annual_growth_anchor, growth_weights,
    operating_cash_flow, operating_growth_floor, quality_weights, standardize_scoped,
    value_weights,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct QuantScore(Decimal);

impl QuantScore {
    #[must_use]
    pub fn new(value: Decimal) -> Self {
        let clamped = value.clamp(Decimal::ZERO, Decimal::from(100_u32));
        let rounded = round_banker(Amount::new(clamped), RoundPlaces::new(2));
        Self(rounded.as_decimal())
    }

    #[must_use]
    pub const fn as_decimal(&self) -> Decimal {
        self.0
    }

    #[must_use]
    pub fn display(&self, precision: crate::DisplayPrecision) -> crate::DisplayDigits {
        crate::display_amount(Amount::new(self.0), precision)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct FactorZScore(Decimal);

impl FactorZScore {
    #[must_use]
    pub fn new(value: Decimal) -> Self {
        let clamped = value.clamp(Decimal::from(-3_i32), Decimal::from(3_u32));
        let rounded = round_banker(Amount::new(clamped), RoundPlaces::new(4));
        Self(rounded.as_decimal())
    }

    #[must_use]
    pub const fn as_decimal(&self) -> Decimal {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetricDirection {
    HigherIsBetter,
    LowerIsBetter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuantPositionRole {
    Held,
    Candidate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum QuantSectorBucket {
    InformationTech,
    Communication,
    ConsumerDiscretionary,
    ConsumerStaples,
    Healthcare,
    Industrials,
    MaterialsEnergy,
    Utilities,
    Financials,
    EquityReit,
    FinancialsByStatement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecurityEligibility {
    CommonOrReit,
    ExcludedType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarketWarningState {
    Clear,
    WarnedOrHalted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsecutiveOperatingLoss {
    TwoYearsOrMore,
    Clear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrendHealth {
    Intact,
    Broken,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettledBarCount(usize);

impl SettledBarCount {
    #[must_use]
    pub const fn new(value: usize) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn as_usize(&self) -> &usize {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NegativeEquityClass {
    PositiveEquity,
    BuybackQuality,
    DistressedNegative,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardFilterCode {
    H0InsufficientHistoryOrData,
    H1MarketWarning,
    H2LowLiquidityOrPenny,
    H3FinancialDistress,
    H4CreditOrShortOverheat,
    H5ExcessiveDilution,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewTier {
    PriorityReview,
    WatchPending,
    CautionNeeded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RecommendationGrade {
    StrongRecommend,
    PositiveReview,
    NeutralWatch,
    CautiousHold,
    Avoid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CautionReason {
    HardFilterDisqualified(HardFilterCode),
    EarningsIllusionPenalty,
    WeakQuality,
    OperatingAndCashLoss,
    OvervaluedLowQuality,
    ShortTermOverheated,
    HighCreditOrShort,
    ShareDilutionWarning,
    BrokenTrend,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplacementHint {
    ConsiderSwapOverWeakestHolding,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrossSectionSampleBasis {
    SectorNeutral,
    MarketWide,
    AbsoluteFallback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KrFlowInputs {
    pub foreign_inst_net_ratio: Amount,
    pub program_non_arb_ratio: Amount,
    pub margin_balance_pct: Amount,
    pub short_turnover_20d_pct: Amount,
    pub lending_growth_20d_pct: Amount,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuantStockInput {
    pub symbol: Symbol,
    pub market: KnownMarket,
    pub role: QuantPositionRole,
    pub sector: QuantSectorBucket,
    pub eligibility: SecurityEligibility,
    pub warning: MarketWarningState,
    pub settled_bars: SettledBarCount,
    pub close_price: Amount,
    pub market_cap: Amount,
    pub listed_shares: Amount,
    pub average_turnover_20d: Amount,
    pub total_assets_curr: Amount,
    pub total_assets_prev: Amount,
    pub total_debt: Amount,
    pub cash_and_short_inv: Amount,
    pub equity: Amount,
    pub treasury_stock_abs: Option<Amount>,
    pub three_year_buyback_and_div: Option<Amount>,
    pub revenue_ttm: Amount,
    pub revenue_prev_fy: Amount,
    pub ebit_ttm: Amount,
    pub ebit_prev_fy: Amount,
    pub net_income_ttm: Amount,
    pub ocf_ttm: Amount,
    pub fcf_ttm: Amount,
    pub recent_quarter_growth: Option<Amount>,
    pub consecutive_loss: ConsecutiveOperatingLoss,
    pub share_growth_1y_pct: Option<Amount>,
    pub return_20d_pct: Amount,
    pub momentum_risk_adj: Amount,
    pub near_52w_high_ratio: Amount,
    pub volume_flow_20d: Amount,
    pub trend: TrendHealth,
    pub kr_flow: Option<KrFlowInputs>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuantScoredRow {
    pub symbol: Symbol,
    pub market: KnownMarket,
    pub role: QuantPositionRole,
    pub sector: QuantSectorBucket,
    pub quality_score: QuantScore,
    pub value_score: QuantScore,
    pub growth_score: QuantScore,
    pub momentum_score: QuantScore,
    pub total_score: QuantScore,
    pub percentile_rank: QuantScore,
    pub basis: CrossSectionSampleBasis,
    pub tier: ReviewTier,
    pub grade: RecommendationGrade,
    pub cautions: Vec<CautionReason>,
    pub replacement: ReplacementHint,
}

#[derive(Debug, Clone, Copy)]
struct RawPillars {
    q_metrics: [Amount; 5],
    v_metrics: [Amount; 3],
    buyback_neg_eq: NegativeEquityClass,
    g_metrics: [Amount; 2],
    g_quarter: Option<Amount>,
    m_price: [Amount; 3],
    m_kr_flow: Option<[Amount; 3]>,
}

#[derive(Debug, Clone)]
struct SurvivorEntry<'input> {
    item: &'input QuantStockInput,
    hard_codes: Vec<HardFilterCode>,
    pillars: RawPillars,
}

#[derive(Debug, Clone, Copy)]
struct SurvivorIndex(usize);

#[derive(Debug, Clone, Copy)]
struct PillarTuple {
    quality: QuantScore,
    value: QuantScore,
    growth: QuantScore,
    momentum: QuantScore,
    total: QuantScore,
}

const ZERO_AMT: Amount = Amount::new(Decimal::ZERO);
const ONE_AMT: Amount = Amount::new(Decimal::ONE);
const TWO_AMT: Amount = Amount::new(Decimal::TWO);
const ZERO_Z: FactorZScore = FactorZScore(Decimal::ZERO);

fn round_r4(val: Amount) -> Amount {
    round_banker(val, RoundPlaces::new(4))
}

fn round_r2(val: Amount) -> Amount {
    round_banker(val, RoundPlaces::new(2))
}

fn safe_div(num: Amount, den: Amount) -> Amount {
    quotient_or(num, den, ZERO_AMT)
}

fn average_assets(input: &QuantStockInput) -> Amount {
    if input.total_assets_prev.as_decimal() <= Decimal::ZERO {
        input.total_assets_curr
    } else {
        let sum = saturating_sum(input.total_assets_curr, input.total_assets_prev);
        round_r4(safe_div(sum, TWO_AMT))
    }
}

fn effective_ic(input: &QuantStockInput, avg_ta: Amount) -> Amount {
    let raw = saturating_difference(
        saturating_sum(input.total_debt, input.equity),
        input.cash_and_short_inv,
    );
    let floor = saturating_product(avg_ta, Amount::new(Decimal::new(15, 2)));
    round_r4(Amount::new(raw.as_decimal().max(floor.as_decimal())))
}

fn effective_ev(input: &QuantStockInput) -> Amount {
    let raw = saturating_difference(
        saturating_sum(input.market_cap, input.total_debt),
        input.cash_and_short_inv,
    );
    let floor = saturating_product(input.market_cap, Amount::new(Decimal::new(10, 2)));
    round_r4(Amount::new(raw.as_decimal().max(floor.as_decimal())))
}

fn estimated_interest(input: &QuantStockInput) -> Amount {
    let rate = match input.market {
        KnownMarket::Kr => Amount::new(Decimal::new(550, 4)),
        KnownMarket::Us => Amount::new(Decimal::new(600, 4)),
    };
    round_r4(saturating_product(input.total_debt, rate))
}

#[must_use]
pub fn classify_negative_equity(input: &QuantStockInput) -> NegativeEquityClass {
    let eq_dec = input.equity.as_decimal();
    if eq_dec > Decimal::ZERO {
        return NegativeEquityClass::PositiveEquity;
    }
    let avg_ta = average_assets(input);
    let ic = effective_ic(input, avg_ta);
    let ebit = input.ebit_ttm;
    let ocf = input.ocf_ttm;
    let fcf = input.fcf_ttm;
    let roic = safe_div(ebit, ic);
    let est_int = estimated_interest(input);
    let profitable = ebit.as_decimal() > Decimal::ZERO
        && ocf.as_decimal() > Decimal::ZERO
        && fcf.as_decimal() > Decimal::ZERO;
    let high_roic = roic.as_decimal() >= Decimal::new(1_500, 4);
    let triple_int = saturating_product(est_int, Amount::new(Decimal::from(3_u32)));
    let interest_safe =
        est_int.as_decimal() <= Decimal::ZERO || ebit.as_decimal() >= triple_int.as_decimal();
    let treasury_backed = input.treasury_stock_abs.is_some_and(|treasury| {
        saturating_sum(input.equity, Amount::new(treasury.as_decimal().abs())).as_decimal()
            > Decimal::ZERO
    }) || input
        .three_year_buyback_and_div
        .is_some_and(|returned| returned.as_decimal() > eq_dec.abs());
    if profitable && high_roic && interest_safe && treasury_backed {
        NegativeEquityClass::BuybackQuality
    } else {
        NegativeEquityClass::DistressedNegative
    }
}

fn check_h0_and_h1(input: &QuantStockInput, codes: &mut Vec<HardFilterCode>) {
    if input.eligibility == SecurityEligibility::ExcludedType
        || input.settled_bars.0 < 200
        || input.total_assets_curr.as_decimal() <= Decimal::ZERO
        || input.market_cap.as_decimal() <= Decimal::ZERO
        || input.listed_shares.as_decimal() <= Decimal::ZERO
    {
        codes.push(HardFilterCode::H0InsufficientHistoryOrData);
    }
    if input.warning == MarketWarningState::WarnedOrHalted {
        codes.push(HardFilterCode::H1MarketWarning);
    }
}

fn check_h2_and_h3(input: &QuantStockInput, codes: &mut Vec<HardFilterCode>) {
    let (min_turnover, min_cap, min_price, min_rev) = match input.market {
        KnownMarket::Kr => (
            Decimal::from(500_000_000_i64),
            Decimal::from(50_000_000_000_i64),
            Decimal::from(1_000_i64),
            Decimal::from(5_000_000_000_i64),
        ),
        KnownMarket::Us => (
            Decimal::from(1_000_000_i64),
            Decimal::from(100_000_000_i64),
            Decimal::from(2_i64),
            Decimal::from(5_000_000_i64),
        ),
    };
    if input.average_turnover_20d.as_decimal() < min_turnover
        || input.market_cap.as_decimal() < min_cap
        || input.close_price.as_decimal() < min_price
    {
        codes.push(HardFilterCode::H2LowLiquidityOrPenny);
    }
    let is_fin = input.sector == QuantSectorBucket::Financials
        || input.sector == QuantSectorBucket::FinancialsByStatement;
    let neg_eq = classify_negative_equity(input);
    let ocf_abs_two = saturating_product(Amount::new(input.ocf_ttm.as_decimal().abs()), TWO_AMT);
    let runway_short = input.consecutive_loss == ConsecutiveOperatingLoss::TwoYearsOrMore
        && input.ocf_ttm.as_decimal() < Decimal::ZERO
        && input.cash_and_short_inv.as_decimal() < ocf_abs_two.as_decimal();
    let est_int = estimated_interest(input);
    let zombie = !is_fin
        && est_int.as_decimal() > Decimal::ZERO
        && input.ebit_ttm.as_decimal() < est_int.as_decimal()
        && input.consecutive_loss == ConsecutiveOperatingLoss::TwoYearsOrMore;
    if (!is_fin && input.revenue_ttm.as_decimal() < min_rev)
        || neg_eq == NegativeEquityClass::DistressedNegative
        || runway_short
        || zombie
    {
        codes.push(HardFilterCode::H3FinancialDistress);
    }
}

#[must_use]
pub fn evaluate_hard_filters(input: &QuantStockInput) -> Vec<HardFilterCode> {
    let mut codes = Vec::new();
    check_h0_and_h1(input, &mut codes);
    check_h2_and_h3(input, &mut codes);
    if input.market == KnownMarket::Kr
        && let Some(flow) = input.kr_flow
    {
        let high_margin = flow.margin_balance_pct.as_decimal() >= Decimal::from(8_u32);
        let short_trap = flow.short_turnover_20d_pct.as_decimal() >= Decimal::from(20_u32)
            && flow.lending_growth_20d_pct.as_decimal() >= Decimal::from(30_u32);
        if high_margin || short_trap {
            codes.push(HardFilterCode::H4CreditOrShortOverheat);
        }
    }
    if let Some(growth) = input.share_growth_1y_pct {
        let dilution = growth.as_decimal();
        let cash_burn = operating_cash_flow(input.sector) == OperatingCashFlow::Reported
            && input.ocf_ttm.as_decimal() <= Decimal::ZERO;
        if dilution >= Decimal::from(30_u32) || (dilution >= Decimal::from(20_u32) && cash_burn) {
            codes.push(HardFilterCode::H5ExcessiveDilution);
        }
    }
    codes
}

#[must_use]
pub fn vecdeque_median(values: &[Amount]) -> Amount {
    let mut sorted: Vec<Decimal> = values.iter().map(Amount::as_decimal).collect();
    sorted.sort();
    let mut deque: VecDeque<Decimal> = sorted.into_iter().collect();
    while deque.len() > 2 {
        let _front = deque.pop_front();
        let _back = deque.pop_back();
    }
    let left = deque.pop_front();
    let right = deque.pop_back().or(left);
    left.zip(right).map_or(ZERO_AMT, |(low, high)| {
        let sum = saturating_sum(Amount::new(low), Amount::new(high));
        round_r4(saturating_product(sum, Amount::new(Decimal::new(5_000, 4))))
    })
}

#[must_use]
pub fn robust_standardize(values: &[Amount], direction: MetricDirection) -> Vec<FactorZScore> {
    let sign = match direction {
        MetricDirection::HigherIsBetter => ONE_AMT,
        MetricDirection::LowerIsBetter => Amount::new(Decimal::NEGATIVE_ONE),
    };
    let med = vecdeque_median(values);
    let abs_devs: Vec<Amount> = values
        .iter()
        .map(|val| Amount::new(saturating_difference(*val, med).as_decimal().abs()))
        .collect();
    let mad = vecdeque_median(&abs_devs);
    let eps = Decimal::new(1, 6);
    let total_dev = abs_devs.iter().copied().fold(ZERO_AMT, saturating_sum);
    let mean_ad = safe_div(total_dev, Amount::new(Decimal::from(abs_devs.len())));
    values
        .iter()
        .map(|val| {
            let centered = saturating_product(saturating_difference(*val, med), sign);
            if mad.as_decimal() >= eps {
                let numer = saturating_product(centered, Amount::new(Decimal::new(6_745, 4)));
                FactorZScore::new(safe_div(numer, mad).as_decimal())
            } else if mean_ad.as_decimal() >= eps {
                let numer = saturating_product(centered, Amount::new(Decimal::new(7_979, 4)));
                FactorZScore::new(safe_div(numer, mean_ad).as_decimal())
            } else {
                ZERO_Z
            }
        })
        .collect()
}

fn clamp_amt(val: Amount, lo: Amount, hi: Amount) -> Amount {
    round_r4(Amount::new(
        val.as_decimal().clamp(lo.as_decimal(), hi.as_decimal()),
    ))
}

fn quality_metrics(input: &QuantStockInput, avg_ta: Amount, ic: Amount) -> [Amount; 5] {
    let ta = Amount::new(input.total_assets_curr.as_decimal().max(Decimal::ONE));
    let rev = Amount::new(input.revenue_ttm.as_decimal().max(Decimal::ONE));
    let neg_one = Amount::new(Decimal::NEGATIVE_ONE);
    match input.sector {
        QuantSectorBucket::Financials | QuantSectorBucket::FinancialsByStatement => {
            let eq_floor = saturating_product(ta, Amount::new(Decimal::new(5, 2)));
            let eq_pos = Amount::new(input.equity.as_decimal().max(eq_floor.as_decimal()));
            [
                round_r4(safe_div(input.net_income_ttm, eq_pos)),
                round_r4(safe_div(input.net_income_ttm, avg_ta)),
                round_r4(safe_div(input.equity, ta)),
                ZERO_AMT,
                ZERO_AMT,
            ]
        }
        QuantSectorBucket::EquityReit => {
            let cash_roa = round_r4(safe_div(input.ocf_ttm, avg_ta));
            let opm = clamp_amt(safe_div(input.ebit_ttm, rev), neg_one, ONE_AMT);
            let accr = round_r4(safe_div(
                saturating_difference(input.net_income_ttm, input.ocf_ttm),
                avg_ta,
            ));
            let net_debt = round_r4(safe_div(
                saturating_difference(input.total_debt, input.cash_and_short_inv),
                ta,
            ));
            [cash_roa, cash_roa, opm, accr, net_debt]
        }
        QuantSectorBucket::InformationTech
        | QuantSectorBucket::Communication
        | QuantSectorBucket::ConsumerDiscretionary
        | QuantSectorBucket::ConsumerStaples
        | QuantSectorBucket::Healthcare
        | QuantSectorBucket::Industrials
        | QuantSectorBucket::MaterialsEnergy
        | QuantSectorBucket::Utilities => {
            let roic = round_r4(safe_div(input.ebit_ttm, ic));
            let cop = round_r4(safe_div(input.ocf_ttm, avg_ta));
            let opm = clamp_amt(safe_div(input.ebit_ttm, rev), neg_one, ONE_AMT);
            let accr = round_r4(safe_div(
                saturating_difference(input.net_income_ttm, input.ocf_ttm),
                avg_ta,
            ));
            let net_debt = round_r4(safe_div(
                saturating_difference(input.total_debt, input.cash_and_short_inv),
                ta,
            ));
            [roic, cop, opm, accr, net_debt]
        }
    }
}

fn value_metrics(input: &QuantStockInput, ev: Amount, mc: Amount) -> [Amount; 3] {
    let ey = match input.sector {
        QuantSectorBucket::Financials | QuantSectorBucket::FinancialsByStatement => {
            round_r4(safe_div(input.net_income_ttm, mc))
        }
        QuantSectorBucket::EquityReit => round_r4(safe_div(input.ocf_ttm, mc)),
        QuantSectorBucket::InformationTech
        | QuantSectorBucket::Communication
        | QuantSectorBucket::ConsumerDiscretionary
        | QuantSectorBucket::ConsumerStaples
        | QuantSectorBucket::Healthcare
        | QuantSectorBucket::Industrials
        | QuantSectorBucket::MaterialsEnergy
        | QuantSectorBucket::Utilities => round_r4(safe_div(input.ebit_ttm, ev)),
    };
    [
        ey,
        round_r4(safe_div(input.fcf_ttm, ev)),
        round_r4(safe_div(input.equity, mc)),
    ]
}

fn growth_metrics(input: &QuantStockInput, avg_ta: Amount) -> [Amount; 2] {
    let rev_floor = match input.market {
        KnownMarket::Kr => Decimal::from(5_000_000_000_i64),
        KnownMarket::Us => Decimal::from(5_000_000_i64),
    };
    let neg_one = Amount::new(Decimal::NEGATIVE_ONE);
    let neg_two = Amount::new(Decimal::from(-2_i32));
    let three = Amount::new(Decimal::from(3_u32));
    let g_rev = clamp_amt(
        safe_div(
            saturating_difference(input.revenue_ttm, input.revenue_prev_fy),
            Amount::new(input.revenue_prev_fy.as_decimal().max(rev_floor)),
        ),
        neg_one,
        three,
    );
    let ebit_floor = operating_growth_floor(input, avg_ta);
    let ebit_denom = Amount::new(
        input
            .ebit_prev_fy
            .as_decimal()
            .abs()
            .max(ebit_floor.as_decimal()),
    );
    let g_ebit = clamp_amt(
        safe_div(
            saturating_difference(input.ebit_ttm, input.ebit_prev_fy),
            ebit_denom,
        ),
        neg_two,
        three,
    );
    [g_rev, g_ebit]
}

fn quarter_growth_metric(input: &QuantStockInput) -> Option<Amount> {
    input.recent_quarter_growth.map(|growth| {
        clamp_amt(
            growth,
            Amount::new(Decimal::from(-2_i32)),
            Amount::new(Decimal::from(3_u32)),
        )
    })
}

fn extract_raw_pillars(input: &QuantStockInput) -> RawPillars {
    let avg_ta = Amount::new(average_assets(input).as_decimal().max(Decimal::ONE));
    let ic = Amount::new(effective_ic(input, avg_ta).as_decimal().max(Decimal::ONE));
    let ev = Amount::new(effective_ev(input).as_decimal().max(Decimal::ONE));
    let mc = Amount::new(input.market_cap.as_decimal().max(Decimal::ONE));
    let half = Amount::new(Decimal::new(50, 2));
    let kr_flow = input.kr_flow.map(|flow| {
        let burden = saturating_sum(
            saturating_product(flow.margin_balance_pct, half),
            saturating_product(flow.short_turnover_20d_pct, half),
        );
        [
            round_r4(flow.foreign_inst_net_ratio),
            round_r4(flow.program_non_arb_ratio),
            round_r4(saturating_difference(ZERO_AMT, burden)),
        ]
    });
    RawPillars {
        q_metrics: quality_metrics(input, avg_ta, ic),
        v_metrics: value_metrics(input, ev, mc),
        buyback_neg_eq: classify_negative_equity(input),
        g_metrics: growth_metrics(input, avg_ta),
        g_quarter: quarter_growth_metric(input),
        m_price: [
            round_r4(input.momentum_risk_adj),
            round_r4(input.near_52w_high_ratio),
            round_r4(input.volume_flow_20d),
        ],
        m_kr_flow: kr_flow,
    }
}

fn map_z_to_score(z_score: FactorZScore) -> QuantScore {
    let shifted = saturating_sum(Amount::new(z_score.0), Amount::new(Decimal::from(3_u32)));
    let ratio = safe_div(shifted, Amount::new(Decimal::from(6_u32)));
    let scaled = saturating_product(ratio, Amount::new(Decimal::from(100_u32)));
    QuantScore::new(scaled.as_decimal())
}

fn weighted_total_score(
    s_q: QuantScore,
    s_v: QuantScore,
    s_g: QuantScore,
    s_m: QuantScore,
) -> QuantScore {
    let sum = blend_pairs(&[
        (Amount::new(s_q.0), Amount::new(Decimal::new(35, 2))),
        (Amount::new(s_v.0), Amount::new(Decimal::new(30, 2))),
        (Amount::new(s_g.0), Amount::new(Decimal::new(15, 2))),
        (Amount::new(s_m.0), Amount::new(Decimal::new(20, 2))),
    ]);
    QuantScore::new(sum.as_decimal())
}

fn apply_illusion_penalty(input: &QuantStockInput, pre_q: QuantScore) -> QuantScore {
    if has_earnings_illusion(input).is_some() {
        let reduced =
            saturating_difference(Amount::new(pre_q.0), Amount::new(Decimal::from(15_u32)));
        QuantScore::new(reduced.as_decimal().max(Decimal::ZERO))
    } else {
        pre_q
    }
}

fn absolute_fallback_tuple(input: &QuantStockInput, raw: &RawPillars) -> PillarTuple {
    let q_first = raw.q_metrics.first().copied().unwrap_or(ZERO_AMT);
    let q_z = FactorZScore::new(
        saturating_product(
            saturating_difference(q_first, Amount::new(Decimal::new(8, 2))),
            Amount::new(Decimal::from(12_u32)),
        )
        .as_decimal(),
    );
    let v_first = raw.v_metrics.first().copied().unwrap_or(ZERO_AMT);
    let v_z = FactorZScore::new(
        saturating_product(
            saturating_difference(v_first, Amount::new(Decimal::new(6, 2))),
            Amount::new(Decimal::from(15_u32)),
        )
        .as_decimal(),
    );
    let g_first = annual_growth_anchor(input.sector, raw);
    let g_z = FactorZScore::new(
        saturating_product(
            saturating_difference(g_first, Amount::new(Decimal::new(5, 2))),
            Amount::new(Decimal::from(6_u32)),
        )
        .as_decimal(),
    );
    let m_first = raw.m_price.first().copied().unwrap_or(ZERO_AMT);
    let m_base = saturating_product(m_first, Amount::new(Decimal::new(80, 2)));
    let m_bonus = match (input.market, raw.m_kr_flow) {
        (KnownMarket::Kr, Some([first, _, _])) => {
            saturating_product(first, Amount::new(Decimal::from(20_u32)))
        }
        (KnownMarket::Kr, None) | (KnownMarket::Us, _) => ZERO_AMT,
    };
    let m_z = FactorZScore::new(saturating_sum(m_base, m_bonus).as_decimal());
    let s_q = apply_illusion_penalty(input, map_z_to_score(q_z));
    let s_v = map_z_to_score(v_z);
    let s_g = map_z_to_score(g_z);
    let s_m = map_z_to_score(m_z);
    PillarTuple {
        quality: s_q,
        value: s_v,
        growth: s_g,
        momentum: s_m,
        total: weighted_total_score(s_q, s_v, s_g, s_m),
    }
}

fn has_earnings_illusion(input: &QuantStockInput) -> Option<CautionReason> {
    let ni = input.net_income_ttm.as_decimal();
    let ebit_pos = Amount::new(input.ebit_ttm.as_decimal().max(Decimal::ZERO));
    let ebit_cap = saturating_product(ebit_pos, Amount::new(Decimal::new(150, 2))).as_decimal();
    let ocf_cap =
        saturating_product(input.net_income_ttm, Amount::new(Decimal::new(50, 2))).as_decimal();
    (ni > Decimal::ZERO && ni > ebit_cap && input.ocf_ttm.as_decimal() < ocf_cap)
        .then_some(CautionReason::EarningsIllusionPenalty)
}

fn collect_cautions(
    input: &QuantStockInput,
    hard_codes: &[HardFilterCode],
    s_q: QuantScore,
    s_v: QuantScore,
) -> Vec<CautionReason> {
    let mut out: Vec<CautionReason> = hard_codes
        .iter()
        .copied()
        .map(CautionReason::HardFilterDisqualified)
        .collect();
    if let Some(reason) = has_earnings_illusion(input) {
        out.push(reason);
    }
    if s_q.0 < Decimal::from(30_u32) {
        out.push(CautionReason::WeakQuality);
    }
    if input.sector != QuantSectorBucket::Financials
        && input.sector != QuantSectorBucket::FinancialsByStatement
        && input.ebit_ttm.as_decimal() < Decimal::ZERO
        && input.ocf_ttm.as_decimal() < Decimal::ZERO
    {
        out.push(CautionReason::OperatingAndCashLoss);
    }
    if s_v.0 < Decimal::from(20_u32) && s_q.0 < Decimal::from(50_u32) {
        out.push(CautionReason::OvervaluedLowQuality);
    }
    if input.return_20d_pct.as_decimal() >= Decimal::from(40_u32) && s_v.0 < Decimal::from(35_u32) {
        out.push(CautionReason::ShortTermOverheated);
    }
    if input.market == KnownMarket::Kr
        && input.kr_flow.is_some_and(|flow| {
            flow.margin_balance_pct.as_decimal() >= Decimal::from(5_u32)
                || flow.short_turnover_20d_pct.as_decimal() >= Decimal::from(15_u32)
        })
    {
        out.push(CautionReason::HighCreditOrShort);
    }
    if input
        .share_growth_1y_pct
        .is_some_and(|growth| growth.as_decimal() >= Decimal::from(15_u32))
    {
        out.push(CautionReason::ShareDilutionWarning);
    }
    if input.trend == TrendHealth::Broken {
        out.push(CautionReason::BrokenTrend);
    }
    out
}

fn z_at(vec: &[FactorZScore], idx: SurvivorIndex) -> Amount {
    vec.get(idx.0).map_or(ZERO_AMT, |item| Amount::new(item.0))
}

fn blend_pairs(pairs: &[(Amount, Amount)]) -> Amount {
    pairs.iter().fold(ZERO_AMT, |acc, (val, weight)| {
        saturating_sum(acc, saturating_product(*val, *weight))
    })
}

fn standardize_pillar(
    survivors: &[SurvivorEntry<'_>],
    pick: fn(&RawPillars) -> Amount,
    dir: MetricDirection,
) -> Vec<FactorZScore> {
    let vals: Vec<Amount> = survivors.iter().map(|entry| pick(&entry.pillars)).collect();
    robust_standardize(&vals, dir)
}

fn blend_columns(columns: &[Vec<FactorZScore>], idx: SurvivorIndex, weights: &[Amount]) -> Amount {
    let pairs: Vec<(Amount, Amount)> = columns
        .iter()
        .zip(weights.iter())
        .map(|(column, weight)| (z_at(column, idx), *weight))
        .collect();
    round_r4(blend_pairs(&pairs))
}

fn quality_columns(survivors: &[SurvivorEntry<'_>]) -> [Vec<FactorZScore>; 5] {
    let up = MetricDirection::HigherIsBetter;
    let down = MetricDirection::LowerIsBetter;
    let every = MetricScope::AllSectors;
    let standard_only = MetricScope::StandardOnly;
    [
        standardize_scoped(
            survivors,
            |raw| raw.q_metrics.first().copied().unwrap_or(ZERO_AMT),
            up,
            every,
        ),
        standardize_scoped(
            survivors,
            |raw| raw.q_metrics.get(1).copied().unwrap_or(ZERO_AMT),
            up,
            every,
        ),
        standardize_scoped(
            survivors,
            |raw| raw.q_metrics.get(2).copied().unwrap_or(ZERO_AMT),
            up,
            every,
        ),
        standardize_scoped(
            survivors,
            |raw| raw.q_metrics.get(3).copied().unwrap_or(ZERO_AMT),
            down,
            standard_only,
        ),
        standardize_scoped(
            survivors,
            |raw| raw.q_metrics.get(4).copied().unwrap_or(ZERO_AMT),
            down,
            standard_only,
        ),
    ]
}

fn compute_quality_z(survivors: &[SurvivorEntry<'_>]) -> Vec<FactorZScore> {
    let columns = quality_columns(survivors);
    let raw_vec: Vec<Amount> = survivors
        .iter()
        .enumerate()
        .map(|(pos, surv)| {
            blend_columns(
                &columns,
                SurvivorIndex(pos),
                &quality_weights(surv.item.sector),
            )
        })
        .collect();
    robust_standardize(&raw_vec, MetricDirection::HigherIsBetter)
}

fn value_columns(survivors: &[SurvivorEntry<'_>]) -> [Vec<FactorZScore>; 3] {
    let up = MetricDirection::HigherIsBetter;
    [
        standardize_scoped(
            survivors,
            |raw| raw.v_metrics.first().copied().unwrap_or(ZERO_AMT),
            up,
            MetricScope::AllSectors,
        ),
        standardize_scoped(
            survivors,
            |raw| raw.v_metrics.get(1).copied().unwrap_or(ZERO_AMT),
            up,
            MetricScope::StandardOnly,
        ),
        standardize_scoped(
            survivors,
            |raw| raw.v_metrics.get(2).copied().unwrap_or(ZERO_AMT),
            up,
            MetricScope::AllSectors,
        ),
    ]
}

fn compute_value_z(survivors: &[SurvivorEntry<'_>]) -> Vec<FactorZScore> {
    let columns = value_columns(survivors);
    let raw_vec: Vec<Amount> = survivors
        .iter()
        .enumerate()
        .map(|(pos, surv)| {
            blend_columns(
                &columns,
                SurvivorIndex(pos),
                &value_weights(surv.item.sector, surv.pillars.buyback_neg_eq),
            )
        })
        .collect();
    robust_standardize(&raw_vec, MetricDirection::HigherIsBetter)
}

fn growth_columns(survivors: &[SurvivorEntry<'_>]) -> [Vec<FactorZScore>; 3] {
    let up = MetricDirection::HigherIsBetter;
    [
        standardize_scoped(
            survivors,
            |raw| raw.g_metrics.first().copied().unwrap_or(ZERO_AMT),
            up,
            MetricScope::StandardOnly,
        ),
        standardize_scoped(
            survivors,
            |raw| raw.g_metrics.get(1).copied().unwrap_or(ZERO_AMT),
            up,
            MetricScope::AllSectors,
        ),
        standardize_scoped(
            survivors,
            |raw| raw.g_quarter.unwrap_or(ZERO_AMT),
            up,
            MetricScope::AllSectors,
        ),
    ]
}

fn compute_growth_z(survivors: &[SurvivorEntry<'_>]) -> Vec<FactorZScore> {
    let quarter = if survivors
        .iter()
        .all(|entry| entry.pillars.g_quarter.is_some())
    {
        QuarterCoverage::Complete
    } else {
        QuarterCoverage::Partial
    };
    let columns = growth_columns(survivors);
    let raw_vec: Vec<Amount> = survivors
        .iter()
        .enumerate()
        .map(|(pos, surv)| {
            blend_columns(
                &columns,
                SurvivorIndex(pos),
                &growth_weights(surv.item.sector, quarter),
            )
        })
        .collect();
    robust_standardize(&raw_vec, MetricDirection::HigherIsBetter)
}

fn compute_momentum_z(survivors: &[SurvivorEntry<'_>], market: KnownMarket) -> Vec<FactorZScore> {
    let up = MetricDirection::HigherIsBetter;
    let mp0 = standardize_pillar(
        survivors,
        |raw| raw.m_price.first().copied().unwrap_or(ZERO_AMT),
        up,
    );
    let mp1 = standardize_pillar(
        survivors,
        |raw| raw.m_price.get(1).copied().unwrap_or(ZERO_AMT),
        up,
    );
    let mp2 = standardize_pillar(
        survivors,
        |raw| raw.m_price.get(2).copied().unwrap_or(ZERO_AMT),
        up,
    );
    let flow_complete = survivors
        .iter()
        .all(|entry| entry.pillars.m_kr_flow.is_some());
    let mf0 = standardize_pillar(
        survivors,
        |raw| raw.m_kr_flow.map_or(ZERO_AMT, |[first, _, _]| first),
        up,
    );
    let mf1 = standardize_pillar(
        survivors,
        |raw| raw.m_kr_flow.map_or(ZERO_AMT, |[_, second, _]| second),
        up,
    );
    let mf2 = standardize_pillar(
        survivors,
        |raw| raw.m_kr_flow.map_or(ZERO_AMT, |[_, _, third]| third),
        up,
    );
    let raw_vec: Vec<Amount> = (0..survivors.len())
        .map(|pos| {
            let idx = SurvivorIndex(pos);
            let pmom = blend_pairs(&[
                (z_at(&mp0, idx), Amount::new(Decimal::new(45, 2))),
                (z_at(&mp1, idx), Amount::new(Decimal::new(35, 2))),
                (z_at(&mp2, idx), Amount::new(Decimal::new(20, 2))),
            ]);
            let combined = match (market, flow_complete) {
                (KnownMarket::Kr, true) => {
                    let kflow = blend_pairs(&[
                        (z_at(&mf0, idx), Amount::new(Decimal::new(45, 2))),
                        (z_at(&mf1, idx), Amount::new(Decimal::new(25, 2))),
                        (z_at(&mf2, idx), Amount::new(Decimal::new(30, 2))),
                    ]);
                    blend_pairs(&[
                        (pmom, Amount::new(Decimal::new(60, 2))),
                        (kflow, Amount::new(Decimal::new(40, 2))),
                    ])
                }
                (KnownMarket::Kr, false) | (KnownMarket::Us, _) => pmom,
            };
            round_r4(combined)
        })
        .collect();
    robust_standardize(&raw_vec, up)
}

fn cross_sectional_tuples(
    survivors: &[SurvivorEntry<'_>],
    market: KnownMarket,
) -> Vec<PillarTuple> {
    let q_std = compute_quality_z(survivors);
    let v_std = compute_value_z(survivors);
    let g_std = compute_growth_z(survivors);
    let m_std = compute_momentum_z(survivors, market);
    survivors
        .iter()
        .enumerate()
        .map(|(pos, surv)| {
            let pre_q = map_z_to_score(q_std.get(pos).copied().unwrap_or(ZERO_Z));
            let s_q = apply_illusion_penalty(surv.item, pre_q);
            let s_v = map_z_to_score(v_std.get(pos).copied().unwrap_or(ZERO_Z));
            let s_g = map_z_to_score(g_std.get(pos).copied().unwrap_or(ZERO_Z));
            let s_m = map_z_to_score(m_std.get(pos).copied().unwrap_or(ZERO_Z));
            PillarTuple {
                quality: s_q,
                value: s_v,
                growth: s_g,
                momentum: s_m,
                total: weighted_total_score(s_q, s_v, s_g, s_m),
            }
        })
        .collect()
}

fn select_sample_basis(survivors: &[SurvivorEntry<'_>]) -> CrossSectionSampleBasis {
    let mut clean_count: usize = 0;
    let mut sector_counts: BTreeMap<QuantSectorBucket, usize> = BTreeMap::new();
    for surv in survivors {
        if surv.hard_codes.is_empty() {
            clean_count = clean_count.saturating_add(1);
            let count = sector_counts.entry(surv.item.sector).or_insert(0);
            *count = count.saturating_add(1);
        }
    }
    if clean_count < 5 {
        CrossSectionSampleBasis::AbsoluteFallback
    } else if sector_counts.values().any(|cnt| *cnt >= 15) {
        CrossSectionSampleBasis::SectorNeutral
    } else {
        CrossSectionSampleBasis::MarketWide
    }
}

fn percentile_rank_of(score: QuantScore, all_totals: &[QuantScore]) -> QuantScore {
    let n_total = all_totals.len();
    if n_total <= 1 {
        return QuantScore::new(Decimal::from(50_u32));
    }
    let less = all_totals.iter().filter(|other| other.0 < score.0).count();
    let equal_other = all_totals
        .iter()
        .filter(|other| other.0 == score.0)
        .count()
        .saturating_sub(1);
    let tie_half = saturating_product(
        Amount::new(Decimal::from(equal_other)),
        Amount::new(Decimal::new(50, 2)),
    );
    let numer = saturating_sum(Amount::new(Decimal::from(less)), tie_half);
    let denom = Amount::new(Decimal::from(n_total.saturating_sub(1)));
    let pct = round_r2(saturating_product(
        safe_div(numer, denom),
        Amount::new(Decimal::from(100_u32)),
    ));
    QuantScore::new(pct.as_decimal())
}

fn determine_review_tier(
    item: &QuantStockInput,
    tup: PillarTuple,
    pct_rank: QuantScore,
    basis: CrossSectionSampleBasis,
    cautions: &[CautionReason],
) -> ReviewTier {
    if !cautions.is_empty() {
        return ReviewTier::CautionNeeded;
    }
    let balanced = tup.quality.0 >= Decimal::from(55_u32)
        && tup.value.0 >= Decimal::from(50_u32)
        && tup.growth.0 >= Decimal::from(40_u32)
        && tup.momentum.0 >= Decimal::from(45_u32);
    let high_enough = if basis == CrossSectionSampleBasis::AbsoluteFallback {
        tup.total.0 >= Decimal::from(75_u32)
    } else {
        tup.total.0 >= Decimal::from(68_u32) && pct_rank.0 >= Decimal::from(80_u32)
    };
    if balanced && item.trend == TrendHealth::Intact && high_enough {
        ReviewTier::PriorityReview
    } else {
        ReviewTier::WatchPending
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CautionSeverity {
    HardFilter,
    FatalFinancial,
    Advisory,
}

const fn classify_caution(reason: CautionReason) -> CautionSeverity {
    match reason {
        CautionReason::HardFilterDisqualified(_) => CautionSeverity::HardFilter,
        CautionReason::OperatingAndCashLoss | CautionReason::EarningsIllusionPenalty => {
            CautionSeverity::FatalFinancial
        }
        CautionReason::WeakQuality
        | CautionReason::OvervaluedLowQuality
        | CautionReason::ShortTermOverheated
        | CautionReason::HighCreditOrShort
        | CautionReason::ShareDilutionWarning
        | CautionReason::BrokenTrend => CautionSeverity::Advisory,
    }
}

fn determine_recommendation_grade(
    item: &QuantStockInput,
    tup: PillarTuple,
    basis: CrossSectionSampleBasis,
    cautions: &[CautionReason],
) -> RecommendationGrade {
    let has_hard = cautions
        .iter()
        .copied()
        .any(|reason| classify_caution(reason) == CautionSeverity::HardFilter);
    let has_fatal = cautions
        .iter()
        .copied()
        .any(|reason| classify_caution(reason) != CautionSeverity::Advisory);
    let has_op_cash_loss = cautions.contains(&CautionReason::OperatingAndCashLoss);
    if tup.total.0 < Decimal::from(35_u32) || has_hard || has_op_cash_loss {
        return RecommendationGrade::Avoid;
    }
    let balanced = tup.quality.0 >= Decimal::from(55_u32)
        && tup.value.0 >= Decimal::from(50_u32)
        && tup.growth.0 >= Decimal::from(40_u32)
        && tup.momentum.0 >= Decimal::from(45_u32);
    let strong_floor = if basis == CrossSectionSampleBasis::AbsoluteFallback {
        Decimal::from(75_u32)
    } else {
        Decimal::from(72_u32)
    };
    if !has_fatal && balanced && item.trend == TrendHealth::Intact && tup.total.0 >= strong_floor {
        return RecommendationGrade::StrongRecommend;
    }
    if !has_fatal && cautions.len() <= 1 && tup.total.0 >= Decimal::from(58_u32) {
        return RecommendationGrade::PositiveReview;
    }
    if !has_fatal && cautions.len() <= 2 && tup.total.0 >= Decimal::from(45_u32) {
        return RecommendationGrade::NeutralWatch;
    }
    RecommendationGrade::CautiousHold
}

fn build_scored_row(
    item: &QuantStockInput,
    hard_codes: &[HardFilterCode],
    tup: PillarTuple,
    all_totals: &[QuantScore],
    basis_and_weakest: (CrossSectionSampleBasis, Option<QuantScore>),
) -> QuantScoredRow {
    let (basis, weakest_held) = basis_and_weakest;
    let pct_rank = percentile_rank_of(tup.total, all_totals);
    let cautions = collect_cautions(item, hard_codes, tup.quality, tup.value);
    let tier = determine_review_tier(item, tup, pct_rank, basis, &cautions);
    let grade = determine_recommendation_grade(item, tup, basis, &cautions);
    let replacement = match (item.role, tier, weakest_held) {
        (QuantPositionRole::Candidate, ReviewTier::PriorityReview, Some(weak)) => {
            let threshold = saturating_sum(Amount::new(weak.0), Amount::new(Decimal::from(15_u32)));
            if tup.total.0 >= threshold.as_decimal() {
                ReplacementHint::ConsiderSwapOverWeakestHolding
            } else {
                ReplacementHint::None
            }
        }
        (QuantPositionRole::Held | QuantPositionRole::Candidate, _, _) => ReplacementHint::None,
    };
    QuantScoredRow {
        symbol: item.symbol.clone(),
        market: item.market,
        role: item.role,
        sector: item.sector,
        quality_score: tup.quality,
        value_score: tup.value,
        growth_score: tup.growth,
        momentum_score: tup.momentum,
        total_score: tup.total,
        percentile_rank: pct_rank,
        basis,
        tier,
        grade,
        cautions,
        replacement,
    }
}

#[must_use]
pub fn score_market_universe(inputs: &[QuantStockInput]) -> Vec<QuantScoredRow> {
    let survivors: Vec<SurvivorEntry<'_>> = inputs
        .iter()
        .filter_map(|item| {
            let hard = evaluate_hard_filters(item);
            (hard.is_empty() || item.role == QuantPositionRole::Held).then(|| SurvivorEntry {
                item,
                hard_codes: hard,
                pillars: extract_raw_pillars(item),
            })
        })
        .collect();
    let market = inputs.first().map_or(KnownMarket::Kr, |first| first.market);
    let basis = select_sample_basis(&survivors);
    let tuples: Vec<PillarTuple> = if basis == CrossSectionSampleBasis::AbsoluteFallback {
        survivors
            .iter()
            .map(|surv| absolute_fallback_tuple(surv.item, &surv.pillars))
            .collect()
    } else {
        cross_sectional_tuples(&survivors, market)
    };
    let all_totals: Vec<QuantScore> = tuples.iter().map(|tup| tup.total).collect();
    let weakest_held = survivors
        .iter()
        .zip(tuples.iter())
        .filter(|(surv, _)| surv.item.role == QuantPositionRole::Held)
        .map(|(_, tup)| tup.total)
        .min();
    survivors
        .into_iter()
        .zip(tuples)
        .map(|(surv, tup)| {
            build_scored_row(
                surv.item,
                &surv.hard_codes,
                tup,
                &all_totals,
                (basis, weakest_held),
            )
        })
        .collect()
}

#[cfg(test)]
mod branch_tests;
#[cfg(test)]
mod financial_scope_tests;
#[cfg(test)]
mod financial_tests;
#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;

    use super::{
        ConsecutiveOperatingLoss, HardFilterCode, KrFlowInputs, MarketWarningState,
        MetricDirection, NegativeEquityClass, QuantPositionRole, QuantSectorBucket,
        QuantStockInput, ReplacementHint, ReviewTier, SecurityEligibility, SettledBarCount,
        TrendHealth, classify_negative_equity, evaluate_hard_filters, robust_standardize,
        score_market_universe, vecdeque_median,
    };
    use crate::{Amount, KnownMarket, Symbol};

    pub(super) fn amt(value: i64, scale: u32) -> Amount {
        Amount::new(Decimal::new(value, scale))
    }

    pub(super) fn sample_stock(
        symbol: &str,
        role: QuantPositionRole,
        mult: i64,
    ) -> QuantStockInput {
        let step_50b = mult.saturating_mul(50_000_000_000);
        let step_20b = mult.saturating_mul(20_000_000_000);
        let step_15b = mult.saturating_mul(15_000_000_000);
        QuantStockInput {
            symbol: Symbol::try_new(symbol).expect("sym"),
            market: KnownMarket::Kr,
            role,
            sector: QuantSectorBucket::InformationTech,
            eligibility: SecurityEligibility::CommonOrReit,
            warning: MarketWarningState::Clear,
            settled_bars: SettledBarCount::new(260),
            close_price: amt(50_000, 0),
            market_cap: amt(1_000_000_000_000, 0),
            listed_shares: amt(20_000_000, 0),
            average_turnover_20d: amt(15_000_000_000, 0),
            total_assets_curr: amt(800_000_000_000, 0),
            total_assets_prev: amt(750_000_000_000, 0),
            total_debt: amt(100_000_000_000, 0),
            cash_and_short_inv: amt(200_000_000_000, 0),
            equity: amt(550_000_000_000, 0),
            treasury_stock_abs: Some(amt(0, 0)),
            three_year_buyback_and_div: Some(amt(0, 0)),
            revenue_ttm: amt(600_000_000_000_i64.saturating_add(step_50b), 0),
            revenue_prev_fy: amt(520_000_000_000, 0),
            ebit_ttm: amt(90_000_000_000_i64.saturating_add(step_20b), 0),
            ebit_prev_fy: amt(70_000_000_000, 0),
            net_income_ttm: amt(75_000_000_000_i64.saturating_add(step_15b), 0),
            ocf_ttm: amt(95_000_000_000_i64.saturating_add(step_20b), 0),
            fcf_ttm: amt(65_000_000_000_i64.saturating_add(step_15b), 0),
            recent_quarter_growth: Some(amt(15_i64.saturating_add(mult.saturating_mul(5)), 2)),
            consecutive_loss: ConsecutiveOperatingLoss::Clear,
            share_growth_1y_pct: Some(amt(0, 0)),
            return_20d_pct: amt(5, 0),
            momentum_risk_adj: amt(80_i64.saturating_add(mult.saturating_mul(20)), 2),
            near_52w_high_ratio: amt(92, 2),
            volume_flow_20d: amt(12_i64.saturating_add(mult.saturating_mul(3)), 2),
            trend: TrendHealth::Intact,
            kr_flow: Some(KrFlowInputs {
                foreign_inst_net_ratio: amt(2_i64.saturating_add(mult), 2),
                program_non_arb_ratio: amt(1_i64.saturating_add(mult), 2),
                margin_balance_pct: amt(150, 2),
                short_turnover_20d_pct: amt(300, 2),
                lending_growth_20d_pct: amt(0, 0),
            }),
        }
    }

    #[test]
    fn vecdeque_median_and_sequential_mad_mean_ad_handle_zero_mad_samples() {
        assert_eq!(
            vecdeque_median(&[amt(10, 0), amt(2, 0), amt(6, 0)]).as_decimal(),
            Decimal::from(6_u32)
        );
        assert_eq!(
            vecdeque_median(&[amt(1, 0), amt(3, 0), amt(5, 0), amt(9, 0)]).as_decimal(),
            Decimal::from(4_u32)
        );
        let zero_mad_sample = [amt(0, 0), amt(0, 0), amt(0, 0), amt(10, 0), amt(20, 0)];
        let zs = robust_standardize(&zero_mad_sample, MetricDirection::HigherIsBetter);
        assert_eq!(zs.first().expect("z0").as_decimal(), Decimal::ZERO);
        assert!(zs.last().expect("z_last").as_decimal() > Decimal::ONE);

        let all_equal = [amt(5, 0), amt(5, 0), amt(5, 0)];
        let eq_zs = robust_standardize(&all_equal, MetricDirection::HigherIsBetter);
        assert!(
            eq_zs
                .iter()
                .all(|z_item| z_item.as_decimal() == Decimal::ZERO)
        );
    }

    #[test]
    fn buyback_quality_negative_equity_is_spared_while_distressed_is_filtered() {
        let mut burger = sample_stock("MCD", QuantPositionRole::Candidate, 2);
        burger.market = KnownMarket::Us;
        burger.equity = amt(-6_000_000_000, 0);
        burger.treasury_stock_abs = Some(amt(70_000_000_000, 0));
        burger.total_assets_curr = amt(55_000_000_000, 0);
        burger.total_assets_prev = amt(52_000_000_000, 0);
        burger.total_debt = amt(38_000_000_000, 0);
        burger.cash_and_short_inv = amt(4_000_000_000, 0);
        burger.market_cap = amt(210_000_000_000, 0);
        burger.ebit_ttm = amt(11_500_000_000, 0);
        burger.ocf_ttm = amt(9_500_000_000, 0);
        burger.fcf_ttm = amt(7_300_000_000, 0);
        assert_eq!(
            classify_negative_equity(&burger),
            NegativeEquityClass::BuybackQuality
        );
        assert_eq!(evaluate_hard_filters(&burger), Vec::<HardFilterCode>::new());

        let mut distressed = burger;
        distressed.ebit_ttm = amt(-500_000_000, 0);
        assert_eq!(
            classify_negative_equity(&distressed),
            NegativeEquityClass::DistressedNegative
        );
        assert!(evaluate_hard_filters(&distressed).contains(&HardFilterCode::H3FinancialDistress));
    }

    #[test]
    fn uncollected_flow_dilution_and_buyback_values_are_not_guessed() {
        let mut open = sample_stock("005930", QuantPositionRole::Candidate, 0);
        open.kr_flow = None;
        open.share_growth_1y_pct = None;
        open.recent_quarter_growth = None;
        assert_eq!(evaluate_hard_filters(&open), Vec::<HardFilterCode>::new());

        let mut overheated = sample_stock("000660", QuantPositionRole::Candidate, 0);
        overheated.kr_flow = overheated.kr_flow.map(|flow| KrFlowInputs {
            margin_balance_pct: amt(900, 2),
            ..flow
        });
        assert!(
            evaluate_hard_filters(&overheated).contains(&HardFilterCode::H4CreditOrShortOverheat)
        );

        let mut negative = sample_stock("MCD", QuantPositionRole::Candidate, 2);
        negative.equity = amt(-6_000_000_000, 0);
        negative.treasury_stock_abs = None;
        negative.three_year_buyback_and_div = None;
        assert_eq!(
            classify_negative_equity(&negative),
            NegativeEquityClass::DistressedNegative
        );

        let universe: Vec<QuantStockInput> = (0_i64..6)
            .map(|mult| {
                let mut stock = sample_stock("035420", QuantPositionRole::Candidate, mult);
                stock.kr_flow = None;
                stock.recent_quarter_growth = None;
                stock.share_growth_1y_pct = None;
                stock
            })
            .collect();
        let scored = score_market_universe(&universe);
        assert_eq!(scored.len(), 6);
        assert!(
            scored
                .iter()
                .zip(scored.iter().skip(1))
                .all(|(lower, higher)| lower.momentum_score <= higher.momentum_score)
        );
    }

    #[test]
    fn held_disqualified_stock_stays_visible_with_caution_and_strong_candidate_triggers_swap_hint()
    {
        let mut weak_held = sample_stock("000020", QuantPositionRole::Held, -3);
        weak_held.settled_bars = SettledBarCount::new(150);
        let s1 = sample_stock("005930", QuantPositionRole::Candidate, -1);
        let s2 = sample_stock("000660", QuantPositionRole::Candidate, 0);
        let s3 = sample_stock("035420", QuantPositionRole::Candidate, 1);
        let s4 = sample_stock("051910", QuantPositionRole::Candidate, 2);
        let top = sample_stock("012450", QuantPositionRole::Candidate, 5);

        let scored = score_market_universe(&[weak_held, s1, s2, s3, s4, top]);
        assert_eq!(scored.len(), 6);
        let held_row = scored.first().expect("held");
        assert_eq!(held_row.tier, ReviewTier::CautionNeeded);
        let top_row = scored.last().expect("top");
        assert_eq!(top_row.tier, ReviewTier::PriorityReview);
        assert_eq!(
            top_row.replacement,
            ReplacementHint::ConsiderSwapOverWeakestHolding
        );
    }
}

#[cfg(test)]
mod grade_tests {
    use super::tests::{amt, sample_stock};
    use super::{
        QuantPositionRole, RecommendationGrade, ReviewTier, SettledBarCount, TrendHealth,
        score_market_universe,
    };

    #[test]
    fn grades_separate_five_levels_and_keep_strong_broken_trend_above_avoid() {
        let mut distressed = sample_stock("000020", QuantPositionRole::Held, -3);
        distressed.settled_bars = SettledBarCount::new(150);
        let mut broken_solid = sample_stock("005930", QuantPositionRole::Candidate, 3);
        broken_solid.trend = TrendHealth::Broken;
        let weak = sample_stock("000100", QuantPositionRole::Candidate, -3);
        let mid_low = sample_stock("000200", QuantPositionRole::Candidate, -1);
        let mid = sample_stock("000300", QuantPositionRole::Candidate, 0);
        let mid_high = sample_stock("000400", QuantPositionRole::Candidate, 1);
        let strong = sample_stock("012450", QuantPositionRole::Candidate, 5);
        let mut op_cash_loss = sample_stock("000999", QuantPositionRole::Held, -2);
        op_cash_loss.ebit_ttm = amt(-10_000_000_000, 0);
        op_cash_loss.ocf_ttm = amt(-8_000_000_000, 0);

        let scored = score_market_universe(&[
            distressed,
            broken_solid,
            weak,
            mid_low,
            mid,
            mid_high,
            strong,
            op_cash_loss,
        ]);
        let by_sym = |code: &str| {
            scored
                .iter()
                .find(|row| row.symbol.as_str() == code)
                .expect("종목")
        };
        assert_eq!(by_sym("000020").grade, RecommendationGrade::Avoid);
        assert_eq!(by_sym("000999").grade, RecommendationGrade::Avoid);
        assert_eq!(by_sym("012450").grade, RecommendationGrade::StrongRecommend);
        let broken_row = by_sym("005930");
        assert_eq!(broken_row.tier, ReviewTier::CautionNeeded);
        assert_eq!(broken_row.grade, RecommendationGrade::PositiveReview);
        assert!(by_sym("000100").grade >= RecommendationGrade::CautiousHold);
    }
}
