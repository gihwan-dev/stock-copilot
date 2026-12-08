use rust_decimal::Decimal;

use crate::volatility_arithmetic::{
    quotient_or, saturating_difference, saturating_product, saturating_sum, square_root,
};
use crate::{Amount, KnownMarket, Ratio, Symbol};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemberCount(usize);

impl MemberCount {
    #[must_use]
    pub const fn new(value: usize) -> Self {
        Self(value)
    }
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
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct RoundPlaces(u32);

impl RoundPlaces {
    pub(crate) const fn new(value: u32) -> Self {
        Self(value)
    }
}

const ZERO_AMT: Amount = Amount::new(Decimal::ZERO);

pub(crate) fn round_banker(value: Amount, places: RoundPlaces) -> Amount {
    let dec = value.as_decimal();
    let divisor = 10_i128.saturating_pow(dec.scale().saturating_sub(places.0));
    let mantissa = dec.mantissa();
    let quotient = mantissa.checked_div(divisor).unwrap_or(mantissa);
    let twice_remainder = mantissa
        .checked_rem(divisor)
        .unwrap_or(0)
        .saturating_mul(2)
        .saturating_abs();
    let odd_quotient = quotient.checked_rem(2).unwrap_or(0) != 0;
    let rounded = if twice_remainder > divisor || (twice_remainder == divisor && odd_quotient) {
        quotient.saturating_add(mantissa.signum())
    } else {
        quotient
    };
    Amount::new(Decimal::from_i128_with_scale(
        rounded,
        dec.scale().min(places.0),
    ))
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
const MONTHLY_FACTOR_HORIZON: ChangeHorizon = ChangeHorizon(12);
const MONTHLY_FACTOR_MIN_CHANGES: ChangeHorizon = ChangeHorizon(12);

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

fn z_score_with_horizon(
    values: &[Amount],
    shape: MacroSeriesShape,
    horizon: ChangeHorizon,
    min_changes: ChangeHorizon,
) -> Option<Amount> {
    let changes: Vec<Amount> = values
        .iter()
        .zip(values.iter().skip(horizon.0))
        .filter_map(|(earlier, later)| horizon_change(*earlier, *later, shape))
        .collect();
    if changes.len() < min_changes.0 {
        return None;
    }
    let latest = changes.last().copied().unwrap_or(ZERO_AMT);
    let count = Amount::new(Decimal::from(changes.len()));
    let total = changes.iter().copied().fold(ZERO_AMT, saturating_sum);
    let mean = quotient_or(total, count, ZERO_AMT);
    let squared = changes.iter().fold(ZERO_AMT, |acc, value| {
        let gap = saturating_difference(*value, mean);
        saturating_sum(acc, saturating_product(gap, gap))
    });
    let denominator = Amount::new(Decimal::from(changes.len().saturating_sub(1)));
    let variance = quotient_or(squared, denominator, ZERO_AMT);
    let sigma = square_root(Ratio::of_amount(variance))
        .ok()
        .map_or(Decimal::ZERO, |root| root.as_decimal());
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
pub fn macro_factor_z_score(values: &[Amount], shape: MacroSeriesShape) -> Option<Amount> {
    z_score_with_horizon(values, shape, FACTOR_HORIZON, FACTOR_MIN_CHANGES)
}

#[must_use]
pub fn monthly_macro_factor_z_score(values: &[Amount], shape: MacroSeriesShape) -> Option<Amount> {
    z_score_with_horizon(
        values,
        shape,
        MONTHLY_FACTOR_HORIZON,
        MONTHLY_FACTOR_MIN_CHANGES,
    )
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
    PortfolioMacroFit {
        fundamental_score: rounded_fit,
        stance,
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;

    use super::{
        HoldingMacroExposure, MacroFactorZScores, MacroSeriesShape, MacroStance, MemberCount,
        RoundPlaces, SectorTurnoverVerdict, StandardIndustryGroup, classify_sector_turnover,
        equal_portfolio_weight, evaluate_portfolio_macro_fit, macro_factor_z_score, round_banker,
    };
    use crate::{Amount, KnownMarket, Ratio, Symbol};

    fn amt(value: i64, scale: u32) -> Amount {
        Amount::new(Decimal::new(value, scale))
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

    #[test]
    fn non_positive_prices_are_skipped_instead_of_turned_into_changes() {
        let mut prices: Vec<Amount> = [1_300_i64, 1_310, 1_305, 1_320]
            .into_iter()
            .cycle()
            .take(200)
            .map(|value| amt(value, 0))
            .collect();
        let with_gap = macro_factor_z_score(&prices, MacroSeriesShape::PositivePrice);
        prices
            .iter_mut()
            .take(150)
            .for_each(|value| *value = amt(0, 0));
        assert!(with_gap.is_some());
        assert_eq!(
            macro_factor_z_score(&prices, MacroSeriesShape::PositivePrice),
            None
        );
    }

    fn holding(group: StandardIndustryGroup, market: KnownMarket) -> HoldingMacroExposure {
        HoldingMacroExposure {
            symbol: Symbol::try_new("005930").expect("종목"),
            market,
            group,
            weight: Ratio::of_amount(amt(1, 0)),
        }
    }

    #[test]
    fn every_industry_group_has_a_sensitivity_row_and_bands_split_the_three_stances() {
        let factors = MacroFactorZScores {
            long_rate: amt(2, 0),
            usd_krw: amt(0, 0),
            oil_price: amt(0, 0),
            kr_exports: None,
            credit_vix: amt(0, 0),
        };
        let expected = [
            (StandardIndustryGroup::Semiconductors, MacroStance::Headwind),
            (StandardIndustryGroup::TechHardware, MacroStance::Headwind),
            (
                StandardIndustryGroup::SoftwarePlatform,
                MacroStance::Headwind,
            ),
            (StandardIndustryGroup::AutosBattery, MacroStance::Headwind),
            (
                StandardIndustryGroup::IndustrialsDefense,
                MacroStance::Neutral,
            ),
            (StandardIndustryGroup::BioHealthcare, MacroStance::Headwind),
            (StandardIndustryGroup::EquityReit, MacroStance::Headwind),
            (StandardIndustryGroup::Financials, MacroStance::Tailwind),
            (StandardIndustryGroup::ConsumerStaples, MacroStance::Neutral),
            (
                StandardIndustryGroup::EnergyMaterials,
                MacroStance::Tailwind,
            ),
            (
                StandardIndustryGroup::UtilitiesTelecom,
                MacroStance::Headwind,
            ),
        ];
        for (group, stance) in expected {
            let fit = evaluate_portfolio_macro_fit(&[holding(group, KnownMarket::Us)], &factors);
            assert_eq!(fit.stance(), stance, "{group:?}");
        }
        assert_eq!(
            evaluate_portfolio_macro_fit(&[], &factors).stance(),
            MacroStance::Neutral
        );
    }

    #[test]
    fn banker_rounding_keeps_even_digits_on_ties() {
        assert_eq!(
            round_banker(amt(12_345, 4), RoundPlaces::new(3)),
            amt(1_234, 3)
        );
        assert_eq!(
            round_banker(amt(12_355, 4), RoundPlaces::new(3)),
            amt(1_236, 3)
        );
        assert_eq!(round_banker(amt(12, 1), RoundPlaces::new(3)), amt(12, 1));
        assert_eq!(
            round_banker(amt(12_346, 4), RoundPlaces::new(3)),
            amt(1_235, 3)
        );
        assert_eq!(
            round_banker(amt(-12_355, 4), RoundPlaces::new(3)),
            amt(-1_236, 3)
        );
        assert_eq!(
            round_banker(amt(-12_341, 4), RoundPlaces::new(3)),
            amt(-1_234, 3)
        );
    }
}
