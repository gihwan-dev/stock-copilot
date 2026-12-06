use std::cmp::Ordering;
use std::collections::BTreeSet;

use rust_decimal::Decimal;

use crate::macro_regime::{RoundPlaces, round_banker};
use crate::volatility_arithmetic::{
    quotient_or, saturating_difference, saturating_product, saturating_sum,
};
use crate::{Amount, KnownMarket, UntrustedText};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EventDirection {
    Bullish,
    Bearish,
    MixedCheckRequired,
    Neutral,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EventMateriality {
    Critical,
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapitalRaisePurpose {
    FacilityOrAcquisitionLocked,
    OperatingOrDebtRepayment,
    OtherGeneral,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfferingAllocationMethod {
    ShareholderOrPublic,
    ThirdPartyStrategic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallOptionPresence {
    ThirdPartyCallAttached,
    Absent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreasuryActionKind {
    CancelShares,
    DirectBuyback,
    TrustExtension,
    BlockOrMarketDisposal,
    EmployeeCompensationSmall,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupplyContractMetaKind {
    Signed,
    TerminatedOrDelayedWarning,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DartStructuredEvent {
    RightsOffering {
        method: OfferingAllocationMethod,
        purpose: CapitalRaisePurpose,
        new_shares: Amount,
        pre_issue_shares: Amount,
        discount_pct: Amount,
    },
    ConvertibleOrWarrantBond {
        principal_krw: Amount,
        refixing_floor_price: Amount,
        pre_issue_shares: Amount,
        purpose: CapitalRaisePurpose,
        call_option: CallOptionPresence,
    },
    TreasuryStock {
        action: TreasuryActionKind,
        share_ratio_pct: Amount,
    },
    CashDividendChange {
        dps_change_pct: Amount,
        dividend_yield_pct: Amount,
    },
    KindSupplyContractMeta {
        kind: SupplyContractMetaKind,
    },
    GovernanceEmergency,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sec8KItemKind {
    MaterialAgreementSigned,
    MaterialAgreementTerminated,
    BankruptcyOrDelistingOrDefault,
    MaterialImpairment,
    AuditorChange,
    RestatementNonReliance,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form4PlanStatus {
    DiscretionaryOpenMarketBuy,
    Rule10b5OneOrOptionOrTax,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClusterInsiderCount {
    TwoOrMoreWithin14Days,
    SingleInsider,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sec13ScheduleKind {
    NewActive13D,
    ExitBelowFivePercent13DA,
    Passive13G,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecStructuredEvent {
    Form8K(Sec8KItemKind),
    Form4Buy {
        status: Form4PlanStatus,
        purchase_usd: Amount,
        holding_increase_pct: Amount,
        cluster: ClusterInsiderCount,
    },
    Schedule13(Sec13ScheduleKind),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventVerdict {
    direction: EventDirection,
    materiality: EventMateriality,
    worst_dilution_pct: Option<Amount>,
}

impl EventVerdict {
    #[must_use]
    pub const fn direction(self) -> EventDirection {
        self.direction
    }

    #[must_use]
    pub const fn materiality(self) -> EventMateriality {
        self.materiality
    }

    #[must_use]
    pub const fn worst_dilution_pct(self) -> Option<Amount> {
        self.worst_dilution_pct
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PricedInError {
    InvalidCandleHighBelowLow,
    NonPositivePrice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PricedInScore(u8);

impl PricedInScore {
    #[must_use]
    pub const fn new(value: u8) -> Self {
        if value > 100 { Self(100) } else { Self(value) }
    }

    #[must_use]
    pub const fn as_u8(&self) -> &u8 {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PricedInZone {
    Fresh,
    PartialPricedIn,
    HighChasingRisk,
    PanicExhaustionCaution,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PricedInAssessment {
    score: PricedInScore,
    ibs: Amount,
    zone: PricedInZone,
}

impl PricedInAssessment {
    #[must_use]
    pub const fn score(self) -> PricedInScore {
        self.score
    }

    #[must_use]
    pub const fn ibs(self) -> Amount {
        self.ibs
    }

    #[must_use]
    pub const fn zone(self) -> PricedInZone {
        self.zone
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PricedInInputs {
    pub market: KnownMarket,
    pub direction: EventDirection,
    pub prev_close: Amount,
    pub open: Amount,
    pub high: Amount,
    pub low: Amount,
    pub close: Amount,
    pub volume: Amount,
    pub turnover_optional: Option<Amount>,
    pub median_volume_20d: Amount,
    pub car_5d_pct: Amount,
    pub car_20d_pct: Amount,
    pub atr_stretch_multiple: Amount,
    pub kr_retail_vs_inst_divergence: Amount,
    pub us_cmf_20d: Amount,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PricInInputsWrapper(pub PricedInInputs);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SimHashSignature(u64);

impl SimHashSignature {
    #[must_use]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn as_u64(&self) -> &u64 {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewsNoiseVerdict {
    Pass,
    DropLowSignalPattern,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowedDisplayToken(String);

impl AllowedDisplayToken {
    #[must_use]
    pub fn new(value: &str) -> Self {
        Self(value.trim().to_owned())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostAuditVerdict {
    Passed,
    RejectedUnallowedNumber,
    RejectedAdvisoryCopy,
    RejectedEvasiveCopy,
    RejectedUxForbiddenWord,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct NumericCore(String);

#[derive(Debug, Clone, Copy)]
struct SubScore(u8);

const ZERO_AMT: Amount = Amount::new(Decimal::ZERO);
const ONE_AMT: Amount = Amount::new(Decimal::ONE);

fn hundred() -> Amount {
    Amount::new(Decimal::from(100_u32))
}

fn plain_verdict(direction: EventDirection, materiality: EventMateriality) -> EventVerdict {
    EventVerdict {
        direction,
        materiality,
        worst_dilution_pct: None,
    }
}

fn safe_pct(numer: Amount, denom: Amount) -> Amount {
    if denom.as_decimal() <= Decimal::ZERO {
        ZERO_AMT
    } else {
        let ratio = quotient_or(numer, denom, ZERO_AMT);
        round_banker(saturating_product(ratio, hundred()), RoundPlaces::new(2))
    }
}

fn eval_dart_rights(
    method: OfferingAllocationMethod,
    purpose: CapitalRaisePurpose,
    new_shares: Amount,
    pre_issue_shares: Amount,
    discount_pct: Amount,
) -> EventVerdict {
    let dil = safe_pct(new_shares, pre_issue_shares);
    match (method, purpose) {
        (
            OfferingAllocationMethod::ThirdPartyStrategic,
            CapitalRaisePurpose::FacilityOrAcquisitionLocked,
        ) => EventVerdict {
            direction: EventDirection::Bullish,
            materiality: if dil.as_decimal() >= Decimal::from(10_u32) {
                EventMateriality::High
            } else {
                EventMateriality::Medium
            },
            worst_dilution_pct: Some(dil),
        },
        (
            OfferingAllocationMethod::ShareholderOrPublic
            | OfferingAllocationMethod::ThirdPartyStrategic,
            CapitalRaisePurpose::FacilityOrAcquisitionLocked
            | CapitalRaisePurpose::OperatingOrDebtRepayment
            | CapitalRaisePurpose::OtherGeneral,
        ) => {
            let critical = dil.as_decimal() >= Decimal::from(20_u32)
                || purpose == CapitalRaisePurpose::OperatingOrDebtRepayment
                || discount_pct.as_decimal() > Decimal::from(30_u32);
            EventVerdict {
                direction: EventDirection::Bearish,
                materiality: if critical {
                    EventMateriality::Critical
                } else {
                    EventMateriality::High
                },
                worst_dilution_pct: Some(dil),
            }
        }
    }
}

fn eval_dart_cb(
    principal_krw: Amount,
    refixing_floor_price: Amount,
    pre_issue_shares: Amount,
    purpose: CapitalRaisePurpose,
    call_option: CallOptionPresence,
) -> EventVerdict {
    let shares = if refixing_floor_price.as_decimal() <= Decimal::ZERO {
        ZERO_AMT
    } else {
        quotient_or(principal_krw, refixing_floor_price, ZERO_AMT)
    };
    let worst_dil = safe_pct(shares, pre_issue_shares);
    let toxic = worst_dil.as_decimal() >= Decimal::from(15_u32)
        || (call_option == CallOptionPresence::ThirdPartyCallAttached
            && purpose == CapitalRaisePurpose::OperatingOrDebtRepayment);
    EventVerdict {
        direction: EventDirection::Bearish,
        materiality: if toxic {
            EventMateriality::Critical
        } else {
            EventMateriality::High
        },
        worst_dilution_pct: Some(worst_dil),
    }
}

fn eval_dart_treasury(action: TreasuryActionKind, share_ratio_pct: Amount) -> EventVerdict {
    let large = share_ratio_pct.as_decimal() >= Decimal::from(3_u32);
    match action {
        TreasuryActionKind::CancelShares => plain_verdict(
            EventDirection::Bullish,
            if large {
                EventMateriality::Critical
            } else {
                EventMateriality::High
            },
        ),
        TreasuryActionKind::DirectBuyback => plain_verdict(
            EventDirection::Bullish,
            if large {
                EventMateriality::High
            } else {
                EventMateriality::Medium
            },
        ),
        TreasuryActionKind::TrustExtension | TreasuryActionKind::EmployeeCompensationSmall => {
            plain_verdict(EventDirection::Neutral, EventMateriality::Low)
        }
        TreasuryActionKind::BlockOrMarketDisposal => plain_verdict(
            EventDirection::Bearish,
            if large {
                EventMateriality::High
            } else {
                EventMateriality::Medium
            },
        ),
    }
}

fn eval_dart_dividend(dps_change_pct: Amount, dividend_yield_pct: Amount) -> EventVerdict {
    let chg = dps_change_pct.as_decimal();
    let yld = dividend_yield_pct.as_decimal();
    if chg <= Decimal::from(-20_i32) {
        plain_verdict(EventDirection::Bearish, EventMateriality::High)
    } else if chg >= Decimal::from(30_u32) && yld >= Decimal::from(4_u32) {
        plain_verdict(EventDirection::Bullish, EventMateriality::High)
    } else {
        plain_verdict(EventDirection::Neutral, EventMateriality::Medium)
    }
}

#[must_use]
pub fn evaluate_dart_event(event: &DartStructuredEvent) -> EventVerdict {
    match event {
        DartStructuredEvent::RightsOffering {
            method,
            purpose,
            new_shares,
            pre_issue_shares,
            discount_pct,
        } => eval_dart_rights(
            *method,
            *purpose,
            *new_shares,
            *pre_issue_shares,
            *discount_pct,
        ),
        DartStructuredEvent::ConvertibleOrWarrantBond {
            principal_krw,
            refixing_floor_price,
            pre_issue_shares,
            purpose,
            call_option,
        } => eval_dart_cb(
            *principal_krw,
            *refixing_floor_price,
            *pre_issue_shares,
            *purpose,
            *call_option,
        ),
        DartStructuredEvent::TreasuryStock {
            action,
            share_ratio_pct,
        } => eval_dart_treasury(*action, *share_ratio_pct),
        DartStructuredEvent::CashDividendChange {
            dps_change_pct,
            dividend_yield_pct,
        } => eval_dart_dividend(*dps_change_pct, *dividend_yield_pct),
        DartStructuredEvent::KindSupplyContractMeta { kind } => match kind {
            SupplyContractMetaKind::Signed => {
                plain_verdict(EventDirection::Bullish, EventMateriality::Medium)
            }
            SupplyContractMetaKind::TerminatedOrDelayedWarning => {
                plain_verdict(EventDirection::Bearish, EventMateriality::Critical)
            }
        },
        DartStructuredEvent::GovernanceEmergency => {
            plain_verdict(EventDirection::Bearish, EventMateriality::Critical)
        }
    }
}

fn eval_sec_form4(
    status: Form4PlanStatus,
    purchase_usd: Amount,
    holding_increase_pct: Amount,
    cluster: ClusterInsiderCount,
) -> EventVerdict {
    match status {
        Form4PlanStatus::Rule10b5OneOrOptionOrTax => {
            plain_verdict(EventDirection::Neutral, EventMateriality::Low)
        }
        Form4PlanStatus::DiscretionaryOpenMarketBuy => {
            let large = purchase_usd.as_decimal() >= Decimal::from(100_000_u32)
                && holding_increase_pct.as_decimal() >= Decimal::from(10_u32);
            let high = large || cluster == ClusterInsiderCount::TwoOrMoreWithin14Days;
            plain_verdict(
                EventDirection::Bullish,
                if high {
                    EventMateriality::High
                } else {
                    EventMateriality::Medium
                },
            )
        }
    }
}

#[must_use]
pub fn evaluate_sec_event(event: &SecStructuredEvent) -> EventVerdict {
    match event {
        SecStructuredEvent::Form8K(kind) => match kind {
            Sec8KItemKind::MaterialAgreementSigned => {
                plain_verdict(EventDirection::MixedCheckRequired, EventMateriality::Medium)
            }
            Sec8KItemKind::AuditorChange => {
                plain_verdict(EventDirection::Bearish, EventMateriality::High)
            }
            Sec8KItemKind::MaterialAgreementTerminated
            | Sec8KItemKind::MaterialImpairment
            | Sec8KItemKind::BankruptcyOrDelistingOrDefault
            | Sec8KItemKind::RestatementNonReliance => {
                plain_verdict(EventDirection::Bearish, EventMateriality::Critical)
            }
        },
        SecStructuredEvent::Form4Buy {
            status,
            purchase_usd,
            holding_increase_pct,
            cluster,
        } => eval_sec_form4(*status, *purchase_usd, *holding_increase_pct, *cluster),
        SecStructuredEvent::Schedule13(kind) => match kind {
            Sec13ScheduleKind::NewActive13D => {
                plain_verdict(EventDirection::Bullish, EventMateriality::High)
            }
            Sec13ScheduleKind::ExitBelowFivePercent13DA => {
                plain_verdict(EventDirection::Bearish, EventMateriality::High)
            }
            Sec13ScheduleKind::Passive13G => {
                plain_verdict(EventDirection::Neutral, EventMateriality::Low)
            }
        },
    }
}

pub fn compute_ibs(
    prev_close: Amount,
    high: Amount,
    low: Amount,
    close: Amount,
) -> Result<Amount, PricedInError> {
    let hi_dec = high.as_decimal();
    let lo_dec = low.as_decimal();
    let cl_dec = close.as_decimal();
    let pv_dec = prev_close.as_decimal();
    if hi_dec < lo_dec {
        return Err(PricedInError::InvalidCandleHighBelowLow);
    }
    if hi_dec == lo_dec {
        let fallback = match cl_dec.cmp(&pv_dec) {
            Ordering::Greater => Decimal::ONE,
            Ordering::Less => Decimal::ZERO,
            Ordering::Equal => Decimal::new(5_000, 4),
        };
        return Ok(Amount::new(fallback));
    }
    let ratio = quotient_or(
        saturating_difference(close, low),
        saturating_difference(high, low),
        Amount::new(Decimal::new(5_000, 4)),
    );
    let clamped = ratio.as_decimal().clamp(Decimal::ZERO, Decimal::ONE);
    Ok(round_banker(Amount::new(clamped), RoundPlaces::new(4)))
}

#[must_use]
pub fn us_daily_reference_price(
    high: Amount,
    low: Amount,
    close: Amount,
    volume: Amount,
    turnover_optional: Option<Amount>,
) -> Amount {
    let hi_dec = high.as_decimal();
    let lo_dec = low.as_decimal();
    if volume.as_decimal() > Decimal::ZERO
        && let Some(turn) = turnover_optional
    {
        let vwap = quotient_or(turn, volume, Amount::new(Decimal::NEGATIVE_ONE));
        if lo_dec <= vwap.as_decimal() && vwap.as_decimal() <= hi_dec {
            return round_banker(vwap, RoundPlaces::new(4));
        }
    }
    let sum_hlc = saturating_sum(saturating_sum(high, low), close);
    let typical = quotient_or(sum_hlc, Amount::new(Decimal::from(3_u32)), close);
    round_banker(typical, RoundPlaces::new(4))
}

fn score_car_and_intraday(inp: &PricedInInputs, ibs: Amount) -> (SubScore, SubScore) {
    let bearish = inp.direction == EventDirection::Bearish;
    let car5 = inp.car_5d_pct.as_decimal();
    let car20 = inp.car_20d_pct.as_decimal();
    let pts_a = if !bearish {
        if car5 >= Decimal::from(15_u32) || car20 >= Decimal::from(25_u32) {
            30
        } else if car5 >= Decimal::from(8_u32) || car20 >= Decimal::from(15_u32) {
            18
        } else {
            0
        }
    } else if car5 <= Decimal::from(-15_i32) || car20 <= Decimal::from(-25_i32) {
        30
    } else if car5 <= Decimal::from(-8_i32) || car20 <= Decimal::from(-15_i32) {
        18
    } else {
        0
    };
    let gap_pct = safe_pct(
        saturating_difference(inp.open, inp.prev_close),
        inp.prev_close,
    )
    .as_decimal();
    let ibs_dec = ibs.as_decimal();
    let pts_b = if !bearish {
        if gap_pct >= Decimal::from(3_u32) && ibs_dec <= Decimal::new(25, 2) {
            25
        } else if ibs_dec <= Decimal::new(35, 2) && gap_pct >= Decimal::ONE {
            12
        } else {
            0
        }
    } else if gap_pct <= Decimal::from(-3_i32) && ibs_dec >= Decimal::new(70, 2) {
        25
    } else if ibs_dec >= Decimal::new(60, 2) && gap_pct <= Decimal::NEGATIVE_ONE {
        12
    } else {
        0
    };
    (SubScore(pts_a), SubScore(pts_b))
}

fn score_flow_divergence(inp: &PricedInInputs, rvol: Amount) -> SubScore {
    let bearish = inp.direction == EventDirection::Bearish;
    let pts = match inp.market {
        KnownMarket::Kr => {
            let div = inp.kr_retail_vs_inst_divergence.as_decimal();
            if (!bearish && div >= Decimal::from(10_u32))
                || (bearish && div <= Decimal::from(-10_i32))
            {
                20
            } else {
                0
            }
        }
        KnownMarket::Us => {
            let ref_px = us_daily_reference_price(
                inp.high,
                inp.low,
                inp.close,
                inp.volume,
                inp.turnover_optional,
            );
            let close_vs_ref =
                safe_pct(saturating_difference(inp.close, ref_px), ref_px).as_decimal();
            let cmf = inp.us_cmf_20d.as_decimal();
            let rvol_ok = rvol.as_decimal() >= Decimal::TWO;
            if (!bearish
                && close_vs_ref <= Decimal::new(-150, 2)
                && rvol_ok
                && cmf <= Decimal::new(-10, 2))
                || (bearish
                    && close_vs_ref >= Decimal::new(150, 2)
                    && rvol_ok
                    && cmf >= Decimal::new(10, 2))
            {
                20
            } else {
                0
            }
        }
    };
    SubScore(pts)
}

pub fn evaluate_priced_in(
    inputs: &PricInInputsWrapper,
) -> Result<PricedInAssessment, PricedInError> {
    let inp = &inputs.0;
    if inp.prev_close.as_decimal() <= Decimal::ZERO || inp.close.as_decimal() <= Decimal::ZERO {
        return Err(PricedInError::NonPositivePrice);
    }
    let ibs = compute_ibs(inp.prev_close, inp.high, inp.low, inp.close)?;
    let (pts_a, pts_b) = score_car_and_intraday(inp, ibs);
    let rvol = if inp.median_volume_20d.as_decimal() <= Decimal::ZERO {
        ONE_AMT
    } else {
        quotient_or(inp.volume, inp.median_volume_20d, ONE_AMT)
    };
    let pts_c: u8 = if rvol.as_decimal() >= Decimal::from(3_u32) && (pts_a.0 > 0 || pts_b.0 > 0) {
        15
    } else if rvol.as_decimal() >= Decimal::TWO {
        8
    } else {
        0
    };
    let stretch = inp.atr_stretch_multiple.as_decimal();
    let pts_d: u8 = if stretch >= Decimal::from(3_u32) {
        10
    } else if stretch >= Decimal::TWO && pts_a.0 > 0 {
        6
    } else {
        0
    };
    let pts_e = score_flow_divergence(inp, rvol);
    let total = pts_a
        .0
        .saturating_add(pts_b.0)
        .saturating_add(pts_c)
        .saturating_add(pts_d)
        .saturating_add(pts_e.0);
    let score = PricedInScore::new(total);
    let zone = if score.0 >= 65 {
        if inp.direction == EventDirection::Bearish {
            PricedInZone::PanicExhaustionCaution
        } else {
            PricedInZone::HighChasingRisk
        }
    } else if score.0 >= 35 {
        PricedInZone::PartialPricedIn
    } else {
        PricedInZone::Fresh
    };
    Ok(PricedInAssessment { score, ibs, zone })
}

#[must_use]
pub fn classify_news_headline_noise(title: &UntrustedText) -> NewsNoiseVerdict {
    let raw = title.as_untrusted_str();
    let noisy_tags = [
        "[특징주]",
        "[로보뉴스]",
        "[AI시황]",
        "[포토]",
        "[부고]",
        "[인사]",
        "Why ",
        "Price Target Reiterated",
    ];
    if noisy_tags.iter().any(|tag| raw.contains(tag)) {
        NewsNoiseVerdict::DropLowSignalPattern
    } else {
        NewsNoiseVerdict::Pass
    }
}

#[must_use]
pub fn compute_simhash64(text: &UntrustedText) -> SimHashSignature {
    let mut weights = [0_i32; 64];
    for raw_token in text.as_untrusted_str().split_whitespace() {
        let cleaned: String = raw_token
            .chars()
            .filter(|ch| ch.is_alphanumeric())
            .collect();
        if cleaned.chars().count() < 2 {
            continue;
        }
        let mut hash: u64 = 14_695_981_039_346_656_037;
        for byte in cleaned.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(1_099_511_628_211);
        }
        for (bit_shift, slot) in (0_u32..64_u32).zip(weights.iter_mut()) {
            let mask = 1_u64.checked_shl(bit_shift).unwrap_or(0);
            if (hash & mask) != 0 {
                *slot = slot.saturating_add(1);
            } else {
                *slot = slot.saturating_sub(1);
            }
        }
    }
    let mut sig = 0_u64;
    for (bit_shift, tally) in (0_u32..64_u32).zip(weights.iter()) {
        if *tally > 0_i32 {
            sig |= 1_u64.checked_shl(bit_shift).unwrap_or(0);
        }
    }
    SimHashSignature::new(sig)
}

#[must_use]
pub const fn is_near_duplicate_simhash(
    left: SimHashSignature,
    right: SimHashSignature,
) -> NewsNoiseVerdict {
    if (left.0 ^ right.0).count_ones() <= 3 {
        NewsNoiseVerdict::DropLowSignalPattern
    } else {
        NewsNoiseVerdict::Pass
    }
}

fn extract_numeric_cores(source: &AllowedDisplayToken) -> Vec<NumericCore> {
    let mut out = Vec::new();
    let mut current = String::new();
    for ch in source.as_str().chars() {
        if ch.is_ascii_digit() || (ch == '.' && !current.is_empty()) {
            current.push(ch);
        } else if ch == ',' && !current.is_empty() {
        } else if !current.is_empty() {
            let trimmed = current.trim_end_matches('.').to_owned();
            if !trimmed.is_empty() {
                out.push(NumericCore(trimmed));
            }
            current.clear();
        }
    }
    if !current.is_empty() {
        let trimmed = current.trim_end_matches('.').to_owned();
        if !trimmed.is_empty() {
            out.push(NumericCore(trimmed));
        }
    }
    out
}

#[must_use]
pub fn audit_research_output(
    output: &UntrustedText,
    allowed_tokens: &[AllowedDisplayToken],
) -> PostAuditVerdict {
    let raw = output.as_untrusted_str();
    let ux_forbidden = [
        "보정",
        "MCP",
        "세션",
        "프로필",
        "격리",
        "큐",
        "사전 점검",
        "토큰",
    ];
    if ux_forbidden.iter().any(|word| raw.contains(word)) {
        return PostAuditVerdict::RejectedUxForbiddenWord;
    }
    let evasive = [
        "판단할 수 없",
        "판단 불가",
        "이전 값이 없어",
        "방향을 알 수 없",
    ];
    if evasive.iter().any(|phrase| raw.contains(phrase)) {
        return PostAuditVerdict::RejectedEvasiveCopy;
    }
    let advisory = [
        "지금 매수하세요",
        "즉시 매도하세요",
        "적극 매수",
        "강력 추천",
    ];
    if advisory.iter().any(|phrase| raw.contains(phrase)) {
        return PostAuditVerdict::RejectedAdvisoryCopy;
    }
    let mut allowed_numbers: BTreeSet<NumericCore> = BTreeSet::new();
    for small in [
        "1", "2", "3", "4", "5", "6", "7", "10", "14", "20", "30", "52", "60", "100",
    ] {
        allowed_numbers.insert(NumericCore(String::from(small)));
    }
    for token in allowed_tokens {
        for num in extract_numeric_cores(token) {
            allowed_numbers.insert(num);
        }
    }
    let candidate = AllowedDisplayToken::new(raw);
    for found in extract_numeric_cores(&candidate) {
        if !allowed_numbers.contains(&found) {
            return PostAuditVerdict::RejectedUnallowedNumber;
        }
    }
    PostAuditVerdict::Passed
}

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;

    use super::{
        AllowedDisplayToken, CallOptionPresence, CapitalRaisePurpose, DartStructuredEvent,
        EventDirection, EventMateriality, PostAuditVerdict, audit_research_output, compute_ibs,
        evaluate_dart_event, us_daily_reference_price,
    };
    use crate::{Amount, UntrustedText};

    fn amt(value: i64, scale: u32) -> Amount {
        Amount::new(Decimal::new(value, scale))
    }

    #[test]
    fn convertible_bond_refixing_worst_dilution_flags_critical_overhang() {
        let cb = DartStructuredEvent::ConvertibleOrWarrantBond {
            principal_krw: amt(30_000_000_000, 0),
            refixing_floor_price: amt(3_500, 0),
            pre_issue_shares: amt(40_000_000, 0),
            purpose: CapitalRaisePurpose::OperatingOrDebtRepayment,
            call_option: CallOptionPresence::ThirdPartyCallAttached,
        };
        let verdict = evaluate_dart_event(&cb);
        assert_eq!(verdict.direction(), EventDirection::Bearish);
        assert_eq!(verdict.materiality(), EventMateriality::Critical);
        assert!(verdict.worst_dilution_pct().expect("dil").as_decimal() > Decimal::from(20_u32));
    }

    #[test]
    fn ibs_limit_up_down_and_us_typical_price_guard_against_zero_range_and_split_skew() {
        let limit_up = compute_ibs(
            amt(10_000, 0),
            amt(13_000, 0),
            amt(13_000, 0),
            amt(13_000, 0),
        )
        .expect("limit up");
        assert_eq!(limit_up.as_decimal(), Decimal::ONE);

        let limit_down = compute_ibs(amt(10_000, 0), amt(7_000, 0), amt(7_000, 0), amt(7_000, 0))
            .expect("limit down");
        assert_eq!(limit_down.as_decimal(), Decimal::ZERO);

        let split_skewed = us_daily_reference_price(
            amt(200, 0),
            amt(190, 0),
            amt(196, 0),
            amt(1_000_000, 0),
            Some(amt(1_960_000_000, 0)),
        );
        assert_eq!(split_skewed.as_decimal(), Decimal::new(1_953_333, 4));
    }

    #[test]
    fn post_auditor_catches_hallucinated_numbers_evasive_copy_and_ux6_words() {
        let pair = [
            AllowedDisplayToken::new("150.0억 원"),
            AllowedDisplayToken::new("+3.25%"),
        ];
        let valid =
            UntrustedText::try_new("계약 규모는 150.0억 원이며 주가는 +3.25% 반응했어요 [1].")
                .expect("valid");
        assert_eq!(
            audit_research_output(&valid, &pair),
            PostAuditVerdict::Passed
        );

        let hallucinated =
            UntrustedText::try_new("계약 규모는 980.5억 원에 달해요 [1].").expect("hall");
        assert_eq!(
            audit_research_output(&hallucinated, &pair),
            PostAuditVerdict::RejectedUnallowedNumber
        );

        let single = std::slice::from_ref(&pair[0]);
        let evasive = UntrustedText::try_new("이전 값이 없어 방향을 판단할 수 없습니다 [1].")
            .expect("evasive");
        assert_eq!(
            audit_research_output(&evasive, single),
            PostAuditVerdict::RejectedEvasiveCopy
        );

        let ux_bad =
            UntrustedText::try_new("정규 세션 마감 후 보정된 수치예요 [1].").expect("ux_bad");
        assert_eq!(
            audit_research_output(&ux_bad, single),
            PostAuditVerdict::RejectedUxForbiddenWord
        );
    }
}
