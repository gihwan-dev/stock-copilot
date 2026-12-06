use std::collections::BTreeMap;

use application::{InformationError, ResponseMismatch};
use domain::{
    Amount, AmountInput, CalendarDate, CalendarYear, ClusterInsiderCount, ConsolidationBasis,
    CumulativeFlowPair, DayNumber, FiscalYear, Form4PlanStatus, MonthNumber, SecStructuredEvent,
    derive_q4_standalone,
};
use quick_xml::Reader;
use quick_xml::events::Event;
use serde::Deserialize;

use crate::SecCik;

fn schema_error() -> InformationError {
    InformationError::InvalidResponse(ResponseMismatch::Schema)
}

#[must_use]
pub fn build_sec_companyfacts_url(cik: &SecCik) -> String {
    format!(
        "https://data.sec.gov/api/xbrl/companyfacts/CIK{}.json",
        cik.as_str()
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum XbrlDurationBucket {
    StandaloneQuarter,
    NineMonthCumulative,
    AnnualFiscalYear,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XbrlPeriodFact {
    pub fiscal_year: i32,
    pub end_date: CalendarDate,
    pub filed_date: CalendarDate,
    pub bucket: XbrlDurationBucket,
    pub value: Amount,
}

#[derive(Deserialize)]
struct WireCompanyFacts {
    facts: Option<WireTaxonomies>,
}

#[derive(Deserialize)]
struct WireTaxonomies {
    #[serde(rename = "us-gaap")]
    us_gaap: Option<BTreeMap<String, WireConcept>>,
}

#[derive(Deserialize)]
struct WireConcept {
    units: BTreeMap<String, Vec<WireFactEntry>>,
}

#[derive(Deserialize)]
struct WireFactEntry {
    start: Option<String>,
    end: String,
    filed: String,
    fy: Option<i32>,
    val: serde_json::Value,
}

fn parse_ymd(raw: &str) -> Option<CalendarDate> {
    let mut parts = raw.trim().split('-');
    let yr = parts.next()?.parse::<i32>().ok()?;
    let mo = parts.next()?.parse::<u8>().ok()?;
    let dy = parts.next()?.parse::<u8>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    CalendarDate::from_parts(
        CalendarYear::new(yr),
        MonthNumber::new(mo),
        DayNumber::new(dy),
    )
    .ok()
}

fn approx_duration_days(start: CalendarDate, end: CalendarDate) -> i32 {
    let dy_year = (*end.year().as_i32()).saturating_sub(*start.year().as_i32());
    let dy_month =
        i32::from(*end.month().as_u8()).saturating_sub(i32::from(*start.month().as_u8()));
    let dy_day = i32::from(*end.day().as_u8()).saturating_sub(i32::from(*start.day().as_u8()));
    dy_year
        .saturating_mul(365)
        .saturating_add(dy_month.saturating_mul(30))
        .saturating_add(dy_day)
}

fn classify_duration(days: i32) -> Option<XbrlDurationBucket> {
    if (80..=100).contains(&days) {
        Some(XbrlDurationBucket::StandaloneQuarter)
    } else if (260..=280).contains(&days) {
        Some(XbrlDurationBucket::NineMonthCumulative)
    } else if (350..=375).contains(&days) {
        Some(XbrlDurationBucket::AnnualFiscalYear)
    } else {
        None
    }
}

fn json_number_to_amount(val: &serde_json::Value) -> Option<Amount> {
    let text = match val {
        serde_json::Value::Number(num) => num.to_string(),
        serde_json::Value::String(raw) => raw.trim().to_owned(),
        serde_json::Value::Null
        | serde_json::Value::Bool(_)
        | serde_json::Value::Array(_)
        | serde_json::Value::Object(_) => return None,
    };
    Amount::parse(&AmountInput::new(&text)).ok()
}

pub fn parse_sec_flow_concept_facts(
    body: &[u8],
    concept_tags: &[&str],
) -> Result<Vec<XbrlPeriodFact>, InformationError> {
    let parsed: WireCompanyFacts = serde_json::from_slice(body).map_err(|_err| schema_error())?;
    let Some(gaap) = parsed.facts.and_then(|tax| tax.us_gaap) else {
        return Ok(Vec::new());
    };
    let mut dedup: BTreeMap<(CalendarDate, XbrlDurationBucket), XbrlPeriodFact> = BTreeMap::new();
    for tag in concept_tags {
        let Some(concept) = gaap.get(*tag) else {
            continue;
        };
        let Some(usd_rows) = concept.units.get("USD") else {
            continue;
        };
        for row in usd_rows {
            let Some(start_raw) = &row.start else {
                continue;
            };
            let (Some(start_dt), Some(end_dt), Some(filed_dt), Some(amount)) = (
                parse_ymd(start_raw),
                parse_ymd(&row.end),
                parse_ymd(&row.filed),
                json_number_to_amount(&row.val),
            ) else {
                continue;
            };
            let Some(bucket) = classify_duration(approx_duration_days(start_dt, end_dt)) else {
                continue;
            };
            let fy = row.fy.unwrap_or_else(|| *end_dt.year().as_i32());
            let key = (end_dt, bucket);
            let replace = dedup
                .get(&key)
                .is_none_or(|existing| filed_dt >= existing.filed_date);
            if replace {
                dedup.insert(
                    key,
                    XbrlPeriodFact {
                        fiscal_year: fy,
                        end_date: end_dt,
                        filed_date: filed_dt,
                        bucket,
                        value: amount,
                    },
                );
            }
        }
        if !dedup.is_empty() {
            break;
        }
    }
    Ok(dedup.into_values().collect())
}

#[must_use]
pub fn derive_sec_q4_from_facts(facts: &[XbrlPeriodFact], fiscal_year: i32) -> Option<Amount> {
    let annual = facts.iter().find(|item| {
        item.fiscal_year == fiscal_year && item.bucket == XbrlDurationBucket::AnnualFiscalYear
    })?;
    let nine_m = facts.iter().find(|item| {
        item.fiscal_year == fiscal_year && item.bucket == XbrlDurationBucket::NineMonthCumulative
    })?;
    let fy = FiscalYear::new(fiscal_year);
    derive_q4_standalone(
        CumulativeFlowPair {
            fiscal_year: fy,
            basis: ConsolidationBasis::Consolidated,
            annual_total: annual.value,
            nine_month_cumulative: nine_m.value,
        },
        CumulativeFlowPair {
            fiscal_year: fy,
            basis: ConsolidationBasis::Consolidated,
            annual_total: annual.value,
            nine_month_cumulative: nine_m.value,
        },
    )
    .ok()
}

#[derive(Default)]
struct Form4TxDraft {
    code: String,
    shares: String,
    price: String,
    post_shares: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Form4Tag {
    Other,
    Aff10b5One,
    TxCode,
    TxShares,
    TxPrice,
    PostShares,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Form4Block {
    None,
    Shares,
    Price,
    PostShares,
}

struct Form4XmlState {
    in_tx: bool,
    block: Form4Block,
    aff_10b5_1: bool,
    tag: Form4Tag,
    current: Option<Form4TxDraft>,
    txs: Vec<Form4TxDraft>,
}

impl Form4XmlState {
    const fn new() -> Self {
        Self {
            in_tx: false,
            block: Form4Block::None,
            aff_10b5_1: false,
            tag: Form4Tag::Other,
            current: None,
            txs: Vec::new(),
        }
    }

    fn on_start(&mut self, name: &str) {
        match name {
            "nonDerivativeTransaction" => {
                self.in_tx = true;
                self.current = Some(Form4TxDraft::default());
            }
            "aff10b5One" => self.tag = Form4Tag::Aff10b5One,
            "transactionCode" if self.in_tx => self.tag = Form4Tag::TxCode,
            "transactionShares" if self.in_tx => self.block = Form4Block::Shares,
            "transactionPricePerShare" if self.in_tx => self.block = Form4Block::Price,
            "sharesOwnedFollowingTransaction" if self.in_tx => self.block = Form4Block::PostShares,
            "value" if self.in_tx => {
                self.tag = match self.block {
                    Form4Block::Shares => Form4Tag::TxShares,
                    Form4Block::Price => Form4Tag::TxPrice,
                    Form4Block::PostShares => Form4Tag::PostShares,
                    Form4Block::None => Form4Tag::Other,
                };
            }
            _ => {}
        }
    }

    fn on_end(&mut self, name: &str) {
        match name {
            "nonDerivativeTransaction" => {
                self.in_tx = false;
                if let Some(done) = self.current.take() {
                    self.txs.push(done);
                }
            }
            "transactionShares"
            | "transactionPricePerShare"
            | "sharesOwnedFollowingTransaction" => {
                self.block = Form4Block::None;
            }
            _ => {}
        }
        self.tag = Form4Tag::Other;
    }

    fn on_text(&mut self, txt: &str) {
        let trimmed = txt.trim();
        if self.tag == Form4Tag::Aff10b5One {
            if trimmed == "1" || trimmed.eq_ignore_ascii_case("true") {
                self.aff_10b5_1 = true;
            }
            return;
        }
        let Some(draft) = self.current.as_mut() else {
            return;
        };
        match self.tag {
            Form4Tag::TxCode => draft.code.push_str(trimmed),
            Form4Tag::TxShares => draft.shares.push_str(trimmed),
            Form4Tag::TxPrice => draft.price.push_str(trimmed),
            Form4Tag::PostShares => draft.post_shares.push_str(trimmed),
            Form4Tag::Other | Form4Tag::Aff10b5One => {}
        }
    }
}

fn parse_amt_zero(raw: &str) -> Amount {
    Amount::parse(&AmountInput::new(raw.trim()))
        .ok()
        .unwrap_or(Amount::ZERO)
}

fn compute_form4_amounts(shares: Amount, price: Amount, post: Amount) -> (Amount, Amount) {
    let zero_amt = parse_amt_zero("0");
    let hundred_amt = parse_amt_zero("100");
    let Ok(sh_in) = domain::NumericInput::try_new(&shares.as_decimal().to_string()) else {
        return (zero_amt, zero_amt);
    };
    let Ok(sh_money) = domain::Money::parse(&sh_in, domain::Currency::Usd) else {
        return (zero_amt, zero_amt);
    };
    let purchase_usd = sh_money
        .checked_mul(&domain::Ratio::of_amount(price))
        .ok()
        .map_or(shares, |val| val.amount());
    let inc_pct = domain::NumericInput::try_new(&post.as_decimal().to_string())
        .ok()
        .and_then(|post_in| domain::Money::parse(&post_in, domain::Currency::Usd).ok())
        .and_then(|post_money| post_money.checked_sub(&sh_money).ok())
        .and_then(|pre_money| domain::compute_positive_index_change(pre_money.amount(), post).ok())
        .and_then(|chg| Amount::parse(&AmountInput::new(&chg.as_decimal().to_string())).ok())
        .unwrap_or(hundred_amt);
    (purchase_usd, inc_pct)
}

pub fn parse_sec_form4_xml(body: &[u8]) -> Result<Vec<SecStructuredEvent>, InformationError> {
    let xml = std::str::from_utf8(body).map_err(|_err| schema_error())?;
    let mut reader = Reader::from_str(xml);
    reader.config_mut().check_end_names = true;
    let mut state = Form4XmlState::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(st)) => state.on_start(st.local_name().as_ref()),
            Ok(Event::End(en)) => state.on_end(en.local_name().as_ref()),
            Ok(Event::Text(tx)) => state.on_text(tx.as_ref()),
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(_err) => return Err(schema_error()),
        }
    }
    let aff_plan = state.aff_10b5_1;
    let out = state
        .txs
        .into_iter()
        .map(|item| {
            let shares = parse_amt_zero(&item.shares);
            let price = parse_amt_zero(&item.price);
            let post = parse_amt_zero(&item.post_shares);
            let status = if item.code.trim() == "P" && !aff_plan {
                Form4PlanStatus::DiscretionaryOpenMarketBuy
            } else {
                Form4PlanStatus::Rule10b5OneOrOptionOrTax
            };
            let (purchase_usd, inc_pct) = compute_form4_amounts(shares, price, post);
            SecStructuredEvent::Form4Buy {
                status,
                purchase_usd,
                holding_increase_pct: inc_pct,
                cluster: ClusterInsiderCount::SingleInsider,
            }
        })
        .collect();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use domain::{EventDirection, EventMateriality, evaluate_sec_event};

    use super::{derive_sec_q4_from_facts, parse_sec_flow_concept_facts, parse_sec_form4_xml};

    #[test]
    fn companyfacts_derives_standalone_q4_and_form4_distinguishes_open_market_buy() {
        let json = br#"{
            "facts": {
                "us-gaap": {
                    "Revenues": {
                        "units": {
                            "USD": [
                                {"start":"2025-01-01","end":"2025-09-30","filed":"2025-11-02","fy":2025,"val":300000000},
                                {"start":"2025-01-01","end":"2025-12-31","filed":"2026-02-15","fy":2025,"val":420000000}
                            ]
                        }
                    }
                }
            }
        }"#;
        let facts = parse_sec_flow_concept_facts(json, &["Revenues"]).expect("facts");
        let q4 = derive_sec_q4_from_facts(&facts, 2025).expect("q4");
        assert_eq!(q4.as_decimal().to_string(), "120000000");

        let form4 = br"<ownershipDocument>
            <aff10b5One>0</aff10b5One>
            <nonDerivativeTable>
                <nonDerivativeTransaction>
                    <transactionCoding><transactionCode>P</transactionCode></transactionCoding>
                    <transactionAmounts>
                        <transactionShares><value>5000</value></transactionShares>
                        <transactionPricePerShare><value>50</value></transactionPricePerShare>
                    </transactionAmounts>
                    <postTransactionAmounts>
                        <sharesOwnedFollowingTransaction><value>25000</value></sharesOwnedFollowingTransaction>
                    </postTransactionAmounts>
                </nonDerivativeTransaction>
            </nonDerivativeTable>
        </ownershipDocument>";
        let events = parse_sec_form4_xml(form4).expect("form4");
        let verdict = evaluate_sec_event(events.first().expect("ev"));
        assert_eq!(verdict.direction(), EventDirection::Bullish);
        assert_eq!(verdict.materiality(), EventMateriality::High);
    }
}
