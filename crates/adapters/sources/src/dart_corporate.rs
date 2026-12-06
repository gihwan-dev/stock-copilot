use application::{InformationError, ResponseMismatch};
use domain::{
    Amount, AmountInput, CallOptionPresence, CapitalRaisePurpose, DartStructuredEvent,
    OfferingAllocationMethod, TreasuryActionKind,
};
use serde::Deserialize;

use crate::DartCorpCode;

fn schema_error() -> InformationError {
    InformationError::InvalidResponse(ResponseMismatch::Schema)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DartCorporateEndpoint {
    PaidInCapitalIncrease,
    ConvertibleBondIssue,
    TreasuryStockAcquisition,
}

impl DartCorporateEndpoint {
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::PaidInCapitalIncrease => "piicDecsn",
            Self::ConvertibleBondIssue => "cvbdIsDecsn",
            Self::TreasuryStockAcquisition => "tsstkAqDecsn",
        }
    }
}

#[must_use]
pub fn build_dart_corporate_action_url(
    endpoint: DartCorporateEndpoint,
    corp_code: &DartCorpCode,
    start_ymd: &str,
    end_ymd: &str,
) -> String {
    format!(
        "https://opendart.fss.or.kr/api/{}.json?corp_code={}&bgn_de={start_ymd}&end_de={end_ymd}",
        endpoint.slug(),
        corp_code.as_str(),
    )
}

fn parse_clean_amount(raw: &str) -> Amount {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|ch| *ch != ',' && !ch.is_ascii_whitespace())
        .collect();
    if cleaned.is_empty() || cleaned == "-" {
        return Amount::ZERO;
    }
    Amount::parse(&AmountInput::new(&cleaned))
        .ok()
        .unwrap_or(Amount::ZERO)
}

fn classify_raise_purpose(fclt: Amount, oper: Amount, debt: Amount) -> CapitalRaisePurpose {
    let fclt_d = fclt.as_decimal();
    let oper_d = oper.as_decimal();
    let debt_d = debt.as_decimal();
    if oper_d > fclt_d || debt_d > fclt_d {
        CapitalRaisePurpose::OperatingOrDebtRepayment
    } else if fclt_d > oper_d && fclt_d > debt_d {
        CapitalRaisePurpose::FacilityOrAcquisitionLocked
    } else {
        CapitalRaisePurpose::OtherGeneral
    }
}

#[derive(Deserialize)]
struct WireRightsEnvelope {
    status: String,
    #[serde(default)]
    list: Vec<WireRightsRow>,
}

#[derive(Deserialize)]
struct WireRightsRow {
    #[serde(default)]
    ic_mthn: String,
    #[serde(default)]
    nstk_ostk_cnt: String,
    #[serde(default)]
    bfic_tisstk_ostk: String,
    #[serde(default)]
    fdpp_fclt: String,
    #[serde(default)]
    fdpp_op: String,
    #[serde(default)]
    fdpp_dtrp: String,
    #[serde(default)]
    dsc_rt: String,
}

pub fn parse_dart_rights_offering_json(
    body: &[u8],
) -> Result<Vec<DartStructuredEvent>, InformationError> {
    let parsed: WireRightsEnvelope = serde_json::from_slice(body).map_err(|_err| schema_error())?;
    if parsed.status != "000" {
        return Ok(Vec::new());
    }
    let out = parsed
        .list
        .into_iter()
        .map(|row| {
            let method = if row.ic_mthn.contains("제3자") {
                OfferingAllocationMethod::ThirdPartyStrategic
            } else {
                OfferingAllocationMethod::ShareholderOrPublic
            };
            let purpose = classify_raise_purpose(
                parse_clean_amount(&row.fdpp_fclt),
                parse_clean_amount(&row.fdpp_op),
                parse_clean_amount(&row.fdpp_dtrp),
            );
            DartStructuredEvent::RightsOffering {
                method,
                purpose,
                new_shares: parse_clean_amount(&row.nstk_ostk_cnt),
                pre_issue_shares: parse_clean_amount(&row.bfic_tisstk_ostk),
                discount_pct: parse_clean_amount(&row.dsc_rt),
            }
        })
        .collect();
    Ok(out)
}

#[derive(Deserialize)]
struct WireBondEnvelope {
    status: String,
    #[serde(default)]
    list: Vec<WireBondRow>,
}

#[derive(Deserialize)]
struct WireBondRow {
    #[serde(default)]
    bd_fta: String,
    #[serde(default)]
    cv_prc: String,
    #[serde(rename = "act_mktprcfl_cvprc_lwtrsprc", default)]
    refix_floor_prc: String,
    #[serde(default)]
    fdpp_fclt: String,
    #[serde(default)]
    fdpp_op: String,
    #[serde(default)]
    fdpp_dtrp: String,
    #[serde(rename = "rmislmt_lt70p", default)]
    call_note: String,
}

pub fn parse_dart_convertible_bond_json(
    body: &[u8],
    pre_issue_shares: Amount,
) -> Result<Vec<DartStructuredEvent>, InformationError> {
    let parsed: WireBondEnvelope = serde_json::from_slice(body).map_err(|_err| schema_error())?;
    if parsed.status != "000" {
        return Ok(Vec::new());
    }
    let zero_d = parse_clean_amount("0").as_decimal();
    let out = parsed
        .list
        .into_iter()
        .map(|row| {
            let floor_raw = parse_clean_amount(&row.refix_floor_prc);
            let conv_raw = parse_clean_amount(&row.cv_prc);
            let floor = if floor_raw.as_decimal() > zero_d {
                floor_raw
            } else {
                conv_raw
            };
            let purpose = classify_raise_purpose(
                parse_clean_amount(&row.fdpp_fclt),
                parse_clean_amount(&row.fdpp_op),
                parse_clean_amount(&row.fdpp_dtrp),
            );
            let call_option = if row.call_note.contains("콜옵션")
                || row.call_note.contains("매도청구권")
            {
                CallOptionPresence::ThirdPartyCallAttached
            } else {
                CallOptionPresence::Absent
            };
            DartStructuredEvent::ConvertibleOrWarrantBond {
                principal_krw: parse_clean_amount(&row.bd_fta),
                refixing_floor_price: floor,
                pre_issue_shares,
                purpose,
                call_option,
            }
        })
        .collect();
    Ok(out)
}

#[derive(Deserialize)]
struct WireTreasuryEnvelope {
    status: String,
    #[serde(default)]
    list: Vec<WireTreasuryRow>,
}

#[derive(Deserialize)]
struct WireTreasuryRow {
    #[serde(default)]
    aq_pp: String,
    #[serde(default)]
    aq_mth: String,
    #[serde(default)]
    aqpln_stk_ostk: String,
}

fn compute_share_ratio_pct(planned: Amount, listed_shares: Amount) -> Amount {
    let zero_amt = parse_clean_amount("0");
    if listed_shares.as_decimal() <= zero_amt.as_decimal() {
        return zero_amt;
    }
    domain::NumericInput::try_new(&planned.as_decimal().to_string())
        .ok()
        .and_then(|num_in| domain::Money::parse(&num_in, domain::Currency::Krw).ok())
        .and_then(|num| {
            let den_in =
                domain::NumericInput::try_new(&listed_shares.as_decimal().to_string()).ok()?;
            let den = domain::Money::parse(&den_in, domain::Currency::Krw).ok()?;
            let post = den.checked_add(&num).ok()?;
            let chg = domain::compute_positive_index_change(listed_shares, post.amount()).ok()?;
            Amount::parse(&AmountInput::new(&chg.as_decimal().to_string())).ok()
        })
        .unwrap_or(zero_amt)
}

pub fn parse_dart_treasury_stock_json(
    body: &[u8],
    listed_shares: Amount,
) -> Result<Vec<DartStructuredEvent>, InformationError> {
    let parsed: WireTreasuryEnvelope =
        serde_json::from_slice(body).map_err(|_err| schema_error())?;
    if parsed.status != "000" {
        return Ok(Vec::new());
    }
    let out = parsed
        .list
        .into_iter()
        .map(|row| {
            let action = if row.aq_pp.contains("소각") {
                TreasuryActionKind::CancelShares
            } else if row.aq_mth.contains("신탁") && row.aq_pp.contains("연장") {
                TreasuryActionKind::TrustExtension
            } else {
                TreasuryActionKind::DirectBuyback
            };
            let planned = parse_clean_amount(&row.aqpln_stk_ostk);
            DartStructuredEvent::TreasuryStock {
                action,
                share_ratio_pct: compute_share_ratio_pct(planned, listed_shares),
            }
        })
        .collect();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use domain::{Amount, AmountInput, EventDirection, EventMateriality, evaluate_dart_event};

    use super::{parse_dart_convertible_bond_json, parse_dart_treasury_stock_json};

    #[test]
    fn dart_corporate_parses_overhang_cb_and_share_cancellation() {
        let cb_payload = concat!(
            r#"{"status":"000","list":[{"bd_fta":"25,000,000,000","cv_prc":"5,000","#,
            r#""act_mktprcfl_cvprc_lwtrsprc":"3,500","fdpp_fclt":"0","#,
            r#""fdpp_op":"15,000,000,000","fdpp_dtrp":"10,000,000,000","#,
            r#""rmislmt_lt70p":"콜옵션 30%"}]}"#
        );
        let pre = Amount::parse(&AmountInput::new("30000000")).expect("pre");
        let cbs = parse_dart_convertible_bond_json(cb_payload.as_bytes(), pre).expect("cbs");
        let cb_verdict = evaluate_dart_event(cbs.first().expect("cb"));
        assert_eq!(cb_verdict.direction(), EventDirection::Bearish);
        assert_eq!(cb_verdict.materiality(), EventMateriality::Critical);

        let ts_payload = concat!(
            r#"{"status":"000","list":[{"aq_pp":"자기주식 소각","#,
            r#""aq_mth":"장내직접취득","aqpln_stk_ostk":"1,200,000"}]}"#
        );
        let ts = parse_dart_treasury_stock_json(ts_payload.as_bytes(), pre).expect("ts");
        let ts_verdict = evaluate_dart_event(ts.first().expect("ts0"));
        assert_eq!(ts_verdict.direction(), EventDirection::Bullish);
        assert_eq!(ts_verdict.materiality(), EventMateriality::Critical);
    }
}
