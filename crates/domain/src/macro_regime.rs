use rust_decimal::Decimal;

use crate::volatility_arithmetic::{
    quotient_or, saturating_difference, saturating_product, saturating_sum, square_root,
};
use crate::{Amount, KnownMarket, Ratio, Symbol};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct BasisPoints(Decimal);

impl BasisPoints {
    #[must_use]
    pub const fn new(value: Decimal) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn as_decimal(&self) -> Decimal {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PercentChange(Decimal);

impl PercentChange {
    #[must_use]
    pub const fn new(value: Decimal) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn as_decimal(&self) -> Decimal {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacroChangeValue {
    BasisPoints(BasisPoints),
    RelativePercent(PercentChange),
    AbsolutePrice(Amount),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacroMathError {
    NonPositiveReference,
    Overflow,
    InsufficientObservations,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FxSeriesOrigin {
    SpotAccumulated,
    ProxyUsdFuturesEtf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HomogeneousFxChange {
    origin: FxSeriesOrigin,
    change: PercentChange,
}

impl HomogeneousFxChange {
    #[must_use]
    pub const fn origin(self) -> FxSeriesOrigin {
        self.origin
    }

    #[must_use]
    pub const fn change(self) -> PercentChange {
        self.change
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurveLevelRegime {
    Inverted,
    Flat,
    Normal,
    Steep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurveDynamicRegime {
    Unchanged,
    BullSteepening,
    BearSteepening,
    BullFlattening,
    BearFlattening,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct YieldPair {
    short_yield: Amount,
    long_yield: Amount,
}

impl YieldPair {
    #[must_use]
    pub const fn new(short_yield: Amount, long_yield: Amount) -> Self {
        Self {
            short_yield,
            long_yield,
        }
    }

    #[must_use]
    pub const fn short_yield(self) -> Amount {
        self.short_yield
    }

    #[must_use]
    pub const fn long_yield(self) -> Amount {
        self.long_yield
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemberCount(usize);

impl MemberCount {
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
pub struct TossSectorGateInput {
    pub market: KnownMarket,
    pub members: MemberCount,
    pub total_market_cap: Amount,
    pub average_turnover_20d: Amount,
    pub top_member_market_cap: Amount,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectorGateVerdict {
    Accepted,
    AcceptedSingleStockProxy,
    RejectedTooFewMembers,
    RejectedLowMarketCap,
    RejectedLowTurnover,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StandardIndustryGroup {
    Semiconductors,
    TechHardware,
    SoftwarePlatform,
    AutosBattery,
    IndustrialsDefense,
    BioHealthcare,
    Financials,
    ConsumerStaples,
    EnergyMaterials,
    UtilitiesTelecom,
    EquityReit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MacroFactorZScores {
    pub long_rate: Amount,
    pub usd_krw: Amount,
    pub oil_price: Amount,
    pub kr_exports: Option<Amount>,
    pub credit_vix: Amount,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoldingMacroExposure {
    pub symbol: Symbol,
    pub market: KnownMarket,
    pub group: StandardIndustryGroup,
    pub weight: Ratio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacroStance {
    Tailwind,
    Neutral,
    Headwind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortfolioMacroFit {
    fundamental_score: Amount,
    stance: MacroStance,
    us_fx_translation_cushion: Amount,
}

impl PortfolioMacroFit {
    #[must_use]
    pub const fn fundamental_score(&self) -> Amount {
        self.fundamental_score
    }

    #[must_use]
    pub const fn stance(&self) -> MacroStance {
        self.stance
    }

    #[must_use]
    pub const fn us_fx_translation_cushion(&self) -> Amount {
        self.us_fx_translation_cushion
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsolidationBasis {
    Consolidated,
    Separate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FiscalYear(i32);

impl FiscalYear {
    #[must_use]
    pub const fn new(value: i32) -> Self {
        Self(value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CumulativeFlowPair {
    pub fiscal_year: FiscalYear,
    pub basis: ConsolidationBasis,
    pub annual_total: Amount,
    pub nine_month_cumulative: Amount,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TtmReconciliation {
    Consistent(Amount),
    RestatementSuspected(Amount),
}

impl TtmReconciliation {
    #[must_use]
    pub const fn adopted_ttm(self) -> Amount {
        match self {
            Self::Consistent(value) | Self::RestatementSuspected(value) => value,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SueSurpriseGrade {
    StrongBeat,
    Beat,
    InLine,
    Miss,
    StrongMiss,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DimensionlessSueReport {
    sue_mcap: Amount,
    sue_vol: Amount,
    grade: SueSurpriseGrade,
}

impl DimensionlessSueReport {
    #[must_use]
    pub const fn sue_mcap(self) -> Amount {
        self.sue_mcap
    }

    #[must_use]
    pub const fn sue_vol(self) -> Amount {
        self.sue_vol
    }

    #[must_use]
    pub const fn grade(self) -> SueSurpriseGrade {
        self.grade
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilingSessionTiming {
    BeforeMarketClose,
    AtOrAfterMarketClose,
    NonTradingDay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EarningsEventAlignment {
    SameTradingDay,
    NextTradingDay,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct RoundPlaces(u32);

impl RoundPlaces {
    pub(crate) const fn new(value: u32) -> Self {
        Self(value)
    }
}

const ZERO_AMT: Amount = Amount::new(Decimal::ZERO);
const ONE_AMT: Amount = Amount::new(Decimal::ONE);

pub(crate) fn round_banker(value: Amount, places: RoundPlaces) -> Amount {
    let dec = value.as_decimal();
    let curr_scale = dec.scale();
    if curr_scale <= places.0 {
        return value;
    }
    let drop_places = curr_scale.saturating_sub(places.0);
    let div_u = 10_u128.saturating_pow(drop_places);
    if div_u == 0 {
        return value;
    }
    let mant = dec.mantissa();
    let abs_mant = mant.unsigned_abs();
    let (Some(quot), Some(rem)) = (abs_mant.checked_div(div_u), abs_mant.checked_rem(div_u)) else {
        return value;
    };
    let half = div_u.checked_div(2).unwrap_or(0);
    let is_odd = quot.checked_rem(2) == Some(1);
    let bumped = if rem > half || (rem == half && is_odd) {
        quot.saturating_add(1)
    } else {
        quot
    };
    let Ok(signed_base) = i128::try_from(bumped) else {
        return value;
    };
    let signed = if mant < 0 {
        signed_base.saturating_neg()
    } else {
        signed_base
    };
    Amount::new(Decimal::from_i128_with_scale(signed, places.0))
}

fn hundred() -> Amount {
    Amount::new(Decimal::from(100_u32))
}

#[must_use]
pub fn compute_rate_bp_change(previous: Amount, current: Amount) -> BasisPoints {
    let diff = saturating_difference(current, previous);
    let bp = round_banker(saturating_product(diff, hundred()), RoundPlaces::new(2));
    BasisPoints::new(bp.as_decimal())
}

pub fn compute_positive_index_change(
    previous: Amount,
    current: Amount,
) -> Result<PercentChange, MacroMathError> {
    if previous.as_decimal() <= Decimal::ZERO || current.as_decimal() <= Decimal::ZERO {
        return Err(MacroMathError::NonPositiveReference);
    }
    let ratio = quotient_or(current, previous, ONE_AMT);
    let rel = saturating_difference(ratio, ONE_AMT);
    let pct = round_banker(saturating_product(rel, hundred()), RoundPlaces::new(2));
    Ok(PercentChange::new(pct.as_decimal()))
}

pub fn compute_signed_price_change(
    previous: Amount,
    current: Amount,
) -> Result<MacroChangeValue, MacroMathError> {
    if previous.as_decimal() > Decimal::ZERO && current.as_decimal() > Decimal::ZERO {
        compute_positive_index_change(previous, current).map(MacroChangeValue::RelativePercent)
    } else {
        let diff = round_banker(
            saturating_difference(current, previous),
            RoundPlaces::new(2),
        );
        Ok(MacroChangeValue::AbsolutePrice(diff))
    }
}

pub fn compute_three_month_annualized(
    three_months_ago: Amount,
    current: Amount,
) -> Result<PercentChange, MacroMathError> {
    if three_months_ago.as_decimal() <= Decimal::ZERO || current.as_decimal() <= Decimal::ZERO {
        return Err(MacroMathError::NonPositiveReference);
    }
    let ratio = quotient_or(current, three_months_ago, ONE_AMT);
    let sq = saturating_product(ratio, ratio);
    let fourth = saturating_product(sq, sq);
    let pct = round_banker(
        saturating_product(saturating_difference(fourth, ONE_AMT), hundred()),
        RoundPlaces::new(2),
    );
    Ok(PercentChange::new(pct.as_decimal()))
}

pub fn compute_homogeneous_fx_change(
    spot_window: Option<(Amount, Amount)>,
    etf_window: Option<(Amount, Amount)>,
) -> Result<HomogeneousFxChange, MacroMathError> {
    match spot_window {
        Some((spot_prev, spot_curr)) => {
            let change = compute_positive_index_change(spot_prev, spot_curr)?;
            Ok(HomogeneousFxChange {
                origin: FxSeriesOrigin::SpotAccumulated,
                change,
            })
        }
        None => match etf_window {
            Some((etf_prev, etf_curr)) => {
                let change = compute_positive_index_change(etf_prev, etf_curr)?;
                Ok(HomogeneousFxChange {
                    origin: FxSeriesOrigin::ProxyUsdFuturesEtf,
                    change,
                })
            }
            None => Err(MacroMathError::InsufficientObservations),
        },
    }
}

#[must_use]
pub fn classify_curve_level(pair: YieldPair) -> CurveLevelRegime {
    let spread = saturating_difference(pair.long_yield, pair.short_yield).as_decimal();
    let flat_cap = Decimal::new(25, 2);
    let normal_cap = Decimal::new(125, 2);
    if spread < Decimal::ZERO {
        CurveLevelRegime::Inverted
    } else if spread < flat_cap {
        CurveLevelRegime::Flat
    } else if spread < normal_cap {
        CurveLevelRegime::Normal
    } else {
        CurveLevelRegime::Steep
    }
}

#[must_use]
pub fn classify_curve_dynamic(previous: YieldPair, current: YieldPair) -> CurveDynamicRegime {
    let dy_short = Amount::new(compute_rate_bp_change(previous.short_yield, current.short_yield).0);
    let dy_long = Amount::new(compute_rate_bp_change(previous.long_yield, current.long_yield).0);
    let delta_spread = saturating_difference(dy_long, dy_short).as_decimal();
    let threshold = Decimal::from(5_u32);
    let short_abs = dy_short.as_decimal().abs();
    let long_abs = dy_long.as_decimal().abs();
    if delta_spread.abs() < threshold {
        CurveDynamicRegime::Unchanged
    } else if delta_spread >= threshold {
        if short_abs > long_abs {
            CurveDynamicRegime::BullSteepening
        } else {
            CurveDynamicRegime::BearSteepening
        }
    } else if long_abs > short_abs {
        CurveDynamicRegime::BullFlattening
    } else {
        CurveDynamicRegime::BearFlattening
    }
}

#[must_use]
pub fn evaluate_toss_sector_gate(input: &TossSectorGateInput) -> SectorGateVerdict {
    if input.members.0 < 5 {
        return SectorGateVerdict::RejectedTooFewMembers;
    }
    let (min_cap, min_turnover) = match input.market {
        KnownMarket::Kr => (
            Decimal::from(3_000_000_000_000_i64),
            Decimal::from(50_000_000_000_i64),
        ),
        KnownMarket::Us => (
            Decimal::from(30_000_000_000_i64),
            Decimal::from(500_000_000_i64),
        ),
    };
    if input.total_market_cap.as_decimal() < min_cap {
        return SectorGateVerdict::RejectedLowMarketCap;
    }
    if input.average_turnover_20d.as_decimal() < min_turnover {
        return SectorGateVerdict::RejectedLowTurnover;
    }
    let seventy_pct = Amount::new(Decimal::new(70, 2));
    let cap_limit = saturating_product(input.total_market_cap, seventy_pct);
    if input.top_member_market_cap.as_decimal() > cap_limit.as_decimal() {
        SectorGateVerdict::AcceptedSingleStockProxy
    } else {
        SectorGateVerdict::Accepted
    }
}

#[derive(Debug, Clone, Copy)]
struct Sensitivity(i32);

const S_M2: Sensitivity = Sensitivity(-2);
const S_M1: Sensitivity = Sensitivity(-1);
const S_0: Sensitivity = Sensitivity(0);
const S_P1: Sensitivity = Sensitivity(1);
const S_P2: Sensitivity = Sensitivity(2);

const fn group_sensitivities(group: StandardIndustryGroup) -> [Sensitivity; 5] {
    match group {
        StandardIndustryGroup::Semiconductors => [S_M1, S_P2, S_M1, S_P2, S_M2],
        StandardIndustryGroup::TechHardware => [S_M1, S_P1, S_M1, S_P2, S_M1],
        StandardIndustryGroup::SoftwarePlatform => [S_M2, S_0, S_0, S_0, S_M2],
        StandardIndustryGroup::AutosBattery => [S_M1, S_P2, S_M1, S_P1, S_M2],
        StandardIndustryGroup::IndustrialsDefense => [S_0, S_P1, S_0, S_P2, S_M1],
        StandardIndustryGroup::BioHealthcare | StandardIndustryGroup::EquityReit => {
            [S_M2, S_0, S_0, S_0, S_M1]
        }
        StandardIndustryGroup::Financials => [S_P2, S_M1, S_0, S_0, S_M2],
        StandardIndustryGroup::ConsumerStaples => [S_0, S_M1, S_M1, S_0, S_P1],
        StandardIndustryGroup::EnergyMaterials => [S_P1, S_0, S_P2, S_P1, S_M1],
        StandardIndustryGroup::UtilitiesTelecom => [S_M1, S_M1, S_M2, S_0, S_P1],
    }
}

fn clip_half_z(value: Amount) -> Amount {
    let half = quotient_or(value, Amount::new(Decimal::TWO), ZERO_AMT);
    Amount::new(half.as_decimal().clamp(Decimal::NEGATIVE_ONE, Decimal::ONE))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectorTurnoverVerdict {
    Sufficient,
    Thin,
}

#[must_use]
pub fn classify_sector_turnover(market: KnownMarket, turnover: Amount) -> SectorTurnoverVerdict {
    let floor = match market {
        KnownMarket::Kr => Decimal::from(50_000_000_000_i64),
        KnownMarket::Us => Decimal::from(500_000_000_i64),
    };
    if turnover.as_decimal() < floor {
        SectorTurnoverVerdict::Thin
    } else {
        SectorTurnoverVerdict::Sufficient
    }
}

#[must_use]
pub fn equal_portfolio_weight(members: MemberCount) -> Ratio {
    let count = Decimal::from(members.0.max(1));
    Ratio::of_amount(quotient_or(
        Amount::new(Decimal::ONE),
        Amount::new(count),
        ZERO_AMT,
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacroSeriesShape {
    RateLevel,
    PositivePrice,
}

#[derive(Debug, Clone, Copy)]
struct ChangeHorizon(usize);

const FACTOR_HORIZON: ChangeHorizon = ChangeHorizon(21);
const FACTOR_MIN_CHANGES: ChangeHorizon = ChangeHorizon(120);

fn horizon_change(earlier: Amount, later: Amount, shape: MacroSeriesShape) -> Option<Amount> {
    match shape {
        MacroSeriesShape::RateLevel => Some(saturating_difference(later, earlier)),
        MacroSeriesShape::PositivePrice => {
            if earlier.as_decimal() <= Decimal::ZERO || later.as_decimal() <= Decimal::ZERO {
                return None;
            }
            Some(saturating_difference(
                quotient_or(later, earlier, earlier),
                Amount::new(Decimal::ONE),
            ))
        }
    }
}

#[must_use]
pub fn macro_factor_z_score(values: &[Amount], shape: MacroSeriesShape) -> Option<Amount> {
    let changes: Vec<Amount> = values
        .iter()
        .zip(values.iter().skip(FACTOR_HORIZON.0))
        .filter_map(|(earlier, later)| horizon_change(*earlier, *later, shape))
        .collect();
    if changes.len() < FACTOR_MIN_CHANGES.0 {
        return None;
    }
    let latest = *changes.last()?;
    let count = Amount::new(Decimal::from(changes.len()));
    let total = changes.iter().copied().fold(ZERO_AMT, saturating_sum);
    let mean = quotient_or(total, count, ZERO_AMT);
    let squared = changes.iter().fold(ZERO_AMT, |acc, value| {
        let gap = saturating_difference(*value, mean);
        saturating_sum(acc, saturating_product(gap, gap))
    });
    let denominator = Amount::new(Decimal::from(changes.len().saturating_sub(1)));
    let variance = quotient_or(squared, denominator, ZERO_AMT);
    let sigma = square_root(Ratio::of_amount(variance)).ok()?.as_decimal();
    if sigma <= Decimal::ZERO {
        return Some(ZERO_AMT);
    }
    let z_value = quotient_or(
        saturating_difference(latest, mean),
        Amount::new(sigma),
        ZERO_AMT,
    );
    Some(round_banker(z_value, RoundPlaces::new(4)))
}

#[must_use]
pub fn evaluate_portfolio_macro_fit(
    holdings: &[HoldingMacroExposure],
    factors: &MacroFactorZScores,
) -> PortfolioMacroFit {
    let clipped = [
        clip_half_z(factors.long_rate),
        clip_half_z(factors.usd_krw),
        clip_half_z(factors.oil_price),
        factors.kr_exports.map_or(ZERO_AMT, clip_half_z),
        clip_half_z(factors.credit_vix),
    ];
    let mut weighted_sum = ZERO_AMT;
    let mut us_weight = ZERO_AMT;
    for item in holdings {
        let sens = group_sensitivities(item.group);
        let stock_fit = clipped
            .iter()
            .zip(sens.iter())
            .fold(ZERO_AMT, |acc, (z_val, sens_val)| {
                let term = saturating_product(*z_val, Amount::new(Decimal::from(sens_val.0)));
                saturating_sum(acc, term)
            });
        let wt = Amount::new(item.weight.as_decimal());
        weighted_sum = saturating_sum(weighted_sum, saturating_product(stock_fit, wt));
        if item.market == KnownMarket::Us {
            us_weight = saturating_sum(us_weight, wt);
        }
    }
    let rounded_fit = round_banker(weighted_sum, RoundPlaces::new(4));
    let pos_band = Decimal::new(25, 2);
    let neg_band = Decimal::new(-25, 2);
    let stance = if rounded_fit.as_decimal() >= pos_band {
        MacroStance::Tailwind
    } else if rounded_fit.as_decimal() <= neg_band {
        MacroStance::Headwind
    } else {
        MacroStance::Neutral
    };
    let fx_cushion = round_banker(
        saturating_product(us_weight, clip_half_z(factors.usd_krw)),
        RoundPlaces::new(4),
    );
    PortfolioMacroFit {
        fundamental_score: rounded_fit,
        stance,
        us_fx_translation_cushion: fx_cushion,
    }
}

pub fn derive_q4_standalone(
    annual: CumulativeFlowPair,
    nine_month: CumulativeFlowPair,
) -> Result<Amount, MacroMathError> {
    if annual.fiscal_year != nine_month.fiscal_year || annual.basis != nine_month.basis {
        return Err(MacroMathError::InsufficientObservations);
    }
    Ok(saturating_difference(
        annual.annual_total,
        nine_month.nine_month_cumulative,
    ))
}

#[must_use]
pub fn reconcile_ttm_hybrid(
    ttm_formula_one: Amount,
    ttm_four_quarter_sum: Amount,
    average_total_assets: Amount,
) -> TtmReconciliation {
    let diff = saturating_difference(ttm_formula_one, ttm_four_quarter_sum)
        .as_decimal()
        .abs();
    let larger_ttm = Amount::new(
        ttm_formula_one
            .as_decimal()
            .abs()
            .max(ttm_four_quarter_sum.as_decimal().abs()),
    );
    let rel_bound = saturating_product(larger_ttm, Amount::new(Decimal::new(50, 4))).as_decimal();
    let asset_abs = Amount::new(average_total_assets.as_decimal().abs());
    let asset_bound = saturating_product(asset_abs, Amount::new(Decimal::new(5, 4))).as_decimal();
    let tolerance = rel_bound.max(asset_bound);
    if diff <= tolerance {
        TtmReconciliation::Consistent(ttm_formula_one)
    } else {
        TtmReconciliation::RestatementSuspected(ttm_four_quarter_sum)
    }
}

fn dimensionless_sample_sigma(normalized: &[Amount]) -> Result<Amount, MacroMathError> {
    let count = Amount::new(Decimal::from(normalized.len()));
    let total = normalized.iter().copied().fold(ZERO_AMT, saturating_sum);
    let mean = quotient_or(total, count, ZERO_AMT);
    let sq_sum = normalized.iter().fold(ZERO_AMT, |acc, val| {
        let dev = saturating_difference(*val, mean);
        saturating_sum(acc, saturating_product(dev, dev))
    });
    let variance = quotient_or(sq_sum, Amount::new(Decimal::from(7_u32)), ZERO_AMT);
    if variance.as_decimal() <= Decimal::ZERO {
        return Ok(ZERO_AMT);
    }
    match square_root(Ratio::new(variance.as_decimal())) {
        Ok(root) => Ok(Amount::new(root.as_decimal())),
        Err(_) => Err(MacroMathError::Overflow),
    }
}

fn classify_sue_grade(sue_vol: Amount) -> SueSurpriseGrade {
    let val = sue_vol.as_decimal();
    let strong_pos = Decimal::new(150, 2);
    let mild_pos = Decimal::new(50, 2);
    let strong_neg = Decimal::new(-150, 2);
    let mild_neg = Decimal::new(-50, 2);
    if val >= strong_pos {
        SueSurpriseGrade::StrongBeat
    } else if val >= mild_pos {
        SueSurpriseGrade::Beat
    } else if val <= strong_neg {
        SueSurpriseGrade::StrongMiss
    } else if val <= mild_neg {
        SueSurpriseGrade::Miss
    } else {
        SueSurpriseGrade::InLine
    }
}

pub fn evaluate_dimensionless_sue(
    yoy_operating_income_diffs: &[Amount],
    prior_market_cap: Amount,
) -> Result<DimensionlessSueReport, MacroMathError> {
    if prior_market_cap.as_decimal() <= Decimal::ZERO {
        return Err(MacroMathError::NonPositiveReference);
    }
    if yoy_operating_income_diffs.len() < 8 {
        return Err(MacroMathError::InsufficientObservations);
    }
    let recent = yoy_operating_income_diffs
        .get(yoy_operating_income_diffs.len().saturating_sub(8)..)
        .ok_or(MacroMathError::InsufficientObservations)?;
    let normalized: Vec<Amount> = recent
        .iter()
        .map(|diff| quotient_or(*diff, prior_market_cap, ZERO_AMT))
        .collect();
    let latest = *normalized
        .last()
        .ok_or(MacroMathError::InsufficientObservations)?;
    let sigma = dimensionless_sample_sigma(&normalized)?;
    let denom = Amount::new(sigma.as_decimal().max(Decimal::new(10, 4)));
    let sue_vol = round_banker(quotient_or(latest, denom, ZERO_AMT), RoundPlaces::new(4));
    Ok(DimensionlessSueReport {
        sue_mcap: round_banker(latest, RoundPlaces::new(4)),
        sue_vol,
        grade: classify_sue_grade(sue_vol),
    })
}

#[must_use]
pub const fn align_earnings_event_day(timing: FilingSessionTiming) -> EarningsEventAlignment {
    match timing {
        FilingSessionTiming::BeforeMarketClose => EarningsEventAlignment::SameTradingDay,
        FilingSessionTiming::AtOrAfterMarketClose | FilingSessionTiming::NonTradingDay => {
            EarningsEventAlignment::NextTradingDay
        }
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;

    use super::{
        CurveDynamicRegime, EarningsEventAlignment, FilingSessionTiming, FxSeriesOrigin,
        MacroChangeValue, MemberCount, SectorGateVerdict, SueSurpriseGrade, TossSectorGateInput,
        TtmReconciliation, YieldPair, align_earnings_event_day, classify_curve_dynamic,
        compute_homogeneous_fx_change, compute_signed_price_change, evaluate_dimensionless_sue,
        evaluate_toss_sector_gate, reconcile_ttm_hybrid,
    };
    use super::{
        HoldingMacroExposure, MacroFactorZScores, MacroSeriesShape, MacroStance,
        SectorTurnoverVerdict, StandardIndustryGroup, classify_sector_turnover,
        equal_portfolio_weight, evaluate_portfolio_macro_fit, macro_factor_z_score,
    };
    use crate::{Amount, KnownMarket, Ratio, Symbol};

    fn amt(value: i64, scale: u32) -> Amount {
        Amount::new(Decimal::new(value, scale))
    }

    #[test]
    fn curve_dynamic_partitions_plane_including_symmetric_twists_without_deadzone() {
        let base = YieldPair::new(amt(300, 2), amt(350, 2));
        assert_eq!(
            classify_curve_dynamic(base, YieldPair::new(amt(298, 2), amt(351, 2))),
            CurveDynamicRegime::Unchanged
        );
        assert_eq!(
            classify_curve_dynamic(base, YieldPair::new(amt(297, 2), amt(353, 2))),
            CurveDynamicRegime::BearSteepening
        );
        assert_eq!(
            classify_curve_dynamic(base, YieldPair::new(amt(292, 2), amt(348, 2))),
            CurveDynamicRegime::BullSteepening
        );
        assert_eq!(
            classify_curve_dynamic(base, YieldPair::new(amt(303, 2), amt(347, 2))),
            CurveDynamicRegime::BearFlattening
        );
        assert_eq!(
            classify_curve_dynamic(base, YieldPair::new(amt(302, 2), amt(344, 2))),
            CurveDynamicRegime::BullFlattening
        );
    }

    #[test]
    fn homogeneous_fx_never_mixes_spot_and_etf_levels_and_oil_handles_negative_prices() {
        let proxy = compute_homogeneous_fx_change(None, Some((amt(13_500, 0), amt(13_770, 0))))
            .expect("etf fallback");
        assert_eq!(proxy.origin(), FxSeriesOrigin::ProxyUsdFuturesEtf);
        assert_eq!(proxy.change().as_decimal(), Decimal::new(200, 2));

        let spot = compute_homogeneous_fx_change(
            Some((amt(1_400, 0), amt(1_414, 0))),
            Some((amt(13_500, 0), amt(13_770, 0))),
        )
        .expect("spot preferred");
        assert_eq!(spot.origin(), FxSeriesOrigin::SpotAccumulated);
        assert_eq!(spot.change().as_decimal(), Decimal::new(100, 2));

        let negative_oil = compute_signed_price_change(amt(-37, 0), amt(20, 0)).expect("oil");
        assert_eq!(negative_oil, MacroChangeValue::AbsolutePrice(amt(57, 0)));
    }

    #[test]
    fn toss_sector_gate_filters_noise_and_flags_single_stock_proxy() {
        let noisy = TossSectorGateInput {
            market: KnownMarket::Kr,
            members: MemberCount::new(3),
            total_market_cap: amt(5_000_000_000_000, 0),
            average_turnover_20d: amt(100_000_000_000, 0),
            top_member_market_cap: amt(1_000_000_000_000, 0),
        };
        assert_eq!(
            evaluate_toss_sector_gate(&noisy),
            SectorGateVerdict::RejectedTooFewMembers
        );

        let proxy = TossSectorGateInput {
            market: KnownMarket::Kr,
            members: MemberCount::new(8),
            total_market_cap: amt(10_000_000_000_000, 0),
            average_turnover_20d: amt(80_000_000_000, 0),
            top_member_market_cap: amt(7_500_000_000_000, 0),
        };
        assert_eq!(
            evaluate_toss_sector_gate(&proxy),
            SectorGateVerdict::AcceptedSingleStockProxy
        );
    }

    #[test]
    fn hybrid_ttm_and_trillion_krw_dimensionless_sue_converge_cleanly() {
        let near_bep = reconcile_ttm_hybrid(
            amt(200_000_000, 0),
            amt(195_000_000, 0),
            amt(500_000_000_000, 0),
        );
        assert_eq!(near_bep, TtmReconciliation::Consistent(amt(200_000_000, 0)));

        let restated = reconcile_ttm_hybrid(
            amt(50_000_000_000, 0),
            amt(35_000_000_000, 0),
            amt(500_000_000_000, 0),
        );
        assert_eq!(
            restated,
            TtmReconciliation::RestatementSuspected(amt(35_000_000_000, 0))
        );

        let diffs = [
            amt(1_000_000_000_000, 0),
            amt(1_200_000_000_000, 0),
            amt(900_000_000_000, 0),
            amt(1_100_000_000_000, 0),
            amt(1_050_000_000_000, 0),
            amt(950_000_000_000, 0),
            amt(1_150_000_000_000, 0),
            amt(3_500_000_000_000, 0),
        ];
        let report =
            evaluate_dimensionless_sue(&diffs, amt(400_000_000_000_000, 0)).expect("sue ok");
        assert_eq!(report.grade(), SueSurpriseGrade::StrongBeat);
        assert_eq!(
            align_earnings_event_day(FilingSessionTiming::AtOrAfterMarketClose),
            EarningsEventAlignment::NextTradingDay
        );
    }

    #[test]
    fn macro_factor_z_score_needs_a_year_of_changes_and_flags_recent_jumps() {
        let short: Vec<Amount> = (0_i64..100).map(|day| amt(400 + day, 2)).collect();
        assert_eq!(
            macro_factor_z_score(&short, MacroSeriesShape::RateLevel),
            None
        );
        let mut calm: Vec<Amount> = [400_i64, 401, 402, 403, 404]
            .into_iter()
            .cycle()
            .take(230)
            .map(|value| amt(value, 2))
            .collect();
        calm.extend((0_i64..21).map(|step| amt(420 + step * 3, 2)));
        let rising = macro_factor_z_score(&calm, MacroSeriesShape::RateLevel).expect("z");
        assert!(rising.as_decimal() > Decimal::from(3_u32));
        let price_like = calm.clone();
        let price_z =
            macro_factor_z_score(&price_like, MacroSeriesShape::PositivePrice).expect("가격 z");
        assert!(price_z.as_decimal() > Decimal::ZERO);
        let flat = vec![amt(1_300, 0); 200];
        assert_eq!(
            macro_factor_z_score(&flat, MacroSeriesShape::PositivePrice)
                .map(|z_value| z_value.as_decimal()),
            Some(Decimal::ZERO)
        );
    }

    #[test]
    fn missing_export_factor_is_excluded_from_portfolio_fit() {
        let holding = HoldingMacroExposure {
            symbol: Symbol::try_new("005930").expect("종목"),
            market: KnownMarket::Kr,
            group: StandardIndustryGroup::Semiconductors,
            weight: Ratio::of_amount(amt(1, 0)),
        };
        let factors = MacroFactorZScores {
            long_rate: amt(0, 0),
            usd_krw: amt(2, 0),
            oil_price: amt(0, 0),
            kr_exports: None,
            credit_vix: amt(0, 0),
        };
        let fit = evaluate_portfolio_macro_fit(std::slice::from_ref(&holding), &factors);
        assert_eq!(fit.stance(), MacroStance::Tailwind);
        assert_eq!(fit.fundamental_score().as_decimal(), Decimal::from(2_u32));
        let with_exports = MacroFactorZScores {
            kr_exports: Some(amt(-2, 0)),
            ..factors
        };
        let damped = evaluate_portfolio_macro_fit(&[holding], &with_exports);
        assert_eq!(damped.fundamental_score().as_decimal(), Decimal::ZERO);
    }

    #[test]
    fn sector_turnover_floor_and_equal_weight_are_domain_rules() {
        assert_eq!(
            classify_sector_turnover(KnownMarket::Kr, amt(49_999_999_999, 0)),
            SectorTurnoverVerdict::Thin
        );
        assert_eq!(
            classify_sector_turnover(KnownMarket::Kr, amt(50_000_000_000, 0)),
            SectorTurnoverVerdict::Sufficient
        );
        assert_eq!(
            classify_sector_turnover(KnownMarket::Us, amt(499_999_999, 0)),
            SectorTurnoverVerdict::Thin
        );
        assert_eq!(
            equal_portfolio_weight(MemberCount::new(4)).as_decimal(),
            Decimal::new(25, 2)
        );
        assert_eq!(
            equal_portfolio_weight(MemberCount::new(0)).as_decimal(),
            Decimal::ONE
        );
    }
}
