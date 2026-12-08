use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::sync::Arc;

use application::{
    CollectedCount, DataAvailability, DiagnosticEvent, DiagnosticText, DiagnosticsSink,
    FinancialFact, FinancialLine, FinancialSource, FinancialStatement, FinancialUnit, Fundamentals,
    InformationError, MetricValue, ParseDropDiagnosis, ParseDropReason, ParseDropSource,
    ParseDropStage, ResponseMismatch,
};
use domain::{
    Amount, AmountInput, CalendarDate, CalendarYear, Currency, DataSource, DayNumber, Money,
    MonthNumber, Nanosecond, NumericInput, SpanSeconds, Symbol, TimeSpan, Timestamp, UntrustedText,
};
use serde::Deserialize;
use tokio::sync::Mutex;

use crate::{
    HttpDataSource, SecCik, SecEdgarClient, SecTickerCikMap, SourceFetch, SourceFetchOutcome,
    SourceHttpClient, SourceHttpError, http_error_to_information, http_status_to_error,
};

const MAX_SEC_COMPANY_CACHE: usize = 256;
const SEC_TICKER_MAP_TTL_SECONDS: u64 = 86_400;
const ANNUAL_FORMS: [&str; 5] = ["10-K", "10-K/A", "20-F", "20-F/A", "40-F"];

fn schema_error() -> InformationError {
    InformationError::InvalidResponse(ResponseMismatch::Schema)
}

#[must_use]
pub fn build_sec_company_facts_url(cik: &SecCik) -> String {
    format!(
        "https://data.sec.gov/api/xbrl/companyfacts/CIK{}.json",
        cik.as_str()
    )
}

#[derive(Deserialize)]
struct RawCompanyFacts {
    #[serde(default)]
    facts: BTreeMap<String, BTreeMap<String, RawConcept>>,
}

#[derive(Deserialize)]
struct RawConcept {
    #[serde(default)]
    units: BTreeMap<String, Vec<RawFactItem>>,
}

#[derive(Deserialize)]
struct RawFactItem {
    #[serde(default)]
    start: Option<String>,
    #[serde(default)]
    end: Option<String>,
    val: serde_json::Number,
    #[serde(default)]
    fp: Option<String>,
    #[serde(default)]
    form: Option<String>,
    #[serde(default)]
    filed: Option<String>,
    #[serde(default)]
    accn: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecAnnualRecord {
    pub fiscal_year: i32,
    pub fiscal_end: CalendarDate,
    pub revenue: Amount,
    pub operating_income: Amount,
    pub net_income: Amount,
    pub total_assets: Amount,
    pub equity: Amount,
    pub treasury_stock_abs: Option<Amount>,
    pub cash_and_short_inv: Amount,
    pub total_debt: Amount,
    pub operating_cash_flow: Amount,
    pub capital_expenditure: Amount,
    pub shares_outstanding: Option<Amount>,
}

#[derive(Default)]
struct SecParseDrops {
    invalid_dates: u32,
    unparseable_amounts: u32,
}

fn saturating_u32(value: usize) -> u32 {
    let Ok(converted) = u32::try_from(value) else {
        return u32::MAX;
    };
    converted
}

fn emit_sec_drop(
    sink: Option<&dyn DiagnosticsSink>,
    reason: ParseDropReason,
    dropped: u32,
    kept: u32,
    detail: &str,
) {
    if dropped == 0_u32 {
        return;
    }
    if let Some(target) = sink {
        target.record(&DiagnosticEvent::ParseDrop(ParseDropDiagnosis {
            source: ParseDropSource::from_data_source(DataSource::SecEdgar),
            stage: ParseDropStage::SecFundamentals,
            reason,
            dropped: CollectedCount::new(dropped),
            kept: CollectedCount::new(kept),
            detail: DiagnosticText::new(detail),
        }));
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum FiscalPeriodTag {
    Other,
    FullYear,
}

#[derive(Clone)]
struct DurationValue {
    end: CalendarDate,
    filed: CalendarDate,
    amount: Amount,
    accn: Option<String>,
}

#[derive(Clone, Copy)]
struct InstantFact {
    end: CalendarDate,
    filed: CalendarDate,
    amount: Amount,
    period: FiscalPeriodTag,
}

#[derive(Clone)]
struct ShareFact {
    start: Option<CalendarDate>,
    end: CalendarDate,
    filed: CalendarDate,
    amount: Amount,
    accn: Option<String>,
}

fn parse_iso_date(raw: &str) -> Option<CalendarDate> {
    let trimmed = raw.trim();
    let mut parts = trimmed.split('-');
    let year = parts.next()?.parse::<i32>().ok()?;
    let month = parts.next()?.parse::<u8>().ok()?;
    let day = parts.next()?.parse::<u8>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    CalendarDate::from_parts(
        CalendarYear::new(year),
        MonthNumber::new(month),
        DayNumber::new(day),
    )
    .ok()
}

fn to_time_date(date: CalendarDate) -> Option<time::Date> {
    let month = time::Month::try_from(*date.month().as_u8()).ok()?;
    time::Date::from_calendar_date(*date.year().as_i32(), month, *date.day().as_u8()).ok()
}

fn days_between(start: CalendarDate, end: CalendarDate) -> Option<i64> {
    let start_date = to_time_date(start)?;
    let end_date = to_time_date(end)?;
    end_date
        .to_julian_day()
        .checked_sub(start_date.to_julian_day())
        .map(i64::from)
}

fn expand_scientific(raw: &str) -> Option<String> {
    let lower = raw.to_ascii_lowercase();
    let Some((mantissa, exp_str)) = lower.split_once('e') else {
        return Some(raw.to_owned());
    };
    let negative = mantissa.starts_with('-');
    let unsigned = mantissa
        .strip_prefix('-')
        .or_else(|| mantissa.strip_prefix('+'))
        .unwrap_or(mantissa);
    let exponent = exp_str.parse::<i32>().ok()?;
    if !(-28_i32..=28_i32).contains(&exponent) {
        return None;
    }
    let (whole, frac) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let digits = format!("{whole}{frac}");
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let frac_len = i32::try_from(frac.len()).ok()?;
    let shift = exponent.checked_sub(frac_len)?;
    let mut result = String::new();
    if negative {
        result.push('-');
    }
    if shift >= 0_i32 {
        result.push_str(&digits);
        let zeros = usize::try_from(shift).ok()?;
        for _ in 0..zeros {
            result.push('0');
        }
    } else {
        let dec_from_right = usize::try_from(shift.checked_neg()?).ok()?;
        if dec_from_right >= digits.len() {
            result.push_str("0.");
            for _ in 0..dec_from_right.saturating_sub(digits.len()) {
                result.push('0');
            }
            result.push_str(&digits);
        } else {
            let split = digits.len().saturating_sub(dec_from_right);
            result.push_str(digits.get(..split)?);
            result.push('.');
            result.push_str(digits.get(split..)?);
        }
    }
    Some(result)
}

fn parse_sec_amount(number: &serde_json::Number) -> Option<Amount> {
    let expanded = expand_scientific(&number.to_string())?;
    Amount::parse(&AmountInput::new(&expanded)).ok()
}

fn abs_amount(amount: Amount) -> Amount {
    let raw = amount.as_decimal().to_string();
    let stripped = raw.strip_prefix('-').unwrap_or(&raw);
    match Amount::parse(&AmountInput::new(stripped)) {
        Ok(parsed) => parsed,
        Err(_error) => amount,
    }
}

fn sum_usd(left: Amount, right: Amount) -> Amount {
    let left_money = NumericInput::try_new(&left.as_decimal().to_string())
        .ok()
        .and_then(|input| Money::parse(&input, Currency::Usd).ok());
    let right_money = NumericInput::try_new(&right.as_decimal().to_string())
        .ok()
        .and_then(|input| Money::parse(&input, Currency::Usd).ok());
    left_money
        .zip(right_money)
        .and_then(|(left_usd, right_usd)| left_usd.checked_add(&right_usd).ok())
        .map_or(left, |sum| sum.amount())
}

fn is_annual_form(form: Option<&str>) -> bool {
    form.is_some_and(|raw| ANNUAL_FORMS.contains(&raw.trim()))
}

fn epoch_fallback_date() -> Option<CalendarDate> {
    CalendarDate::from_parts(
        CalendarYear::new(1970_i32),
        MonthNumber::new(1),
        DayNumber::new(1),
    )
    .ok()
}

fn fiscal_year_for_annual_end(end: CalendarDate) -> i32 {
    let year = *end.year().as_i32();
    if *end.month().as_u8() == 1_u8 && *end.day().as_u8() <= 15_u8 {
        year.saturating_sub(1)
    } else {
        year
    }
}

fn fiscal_period_tag(fp: Option<&str>) -> FiscalPeriodTag {
    if fp == Some("FY") {
        FiscalPeriodTag::FullYear
    } else {
        FiscalPeriodTag::Other
    }
}

fn normalized_accn(accn: Option<&str>) -> Option<String> {
    accn.map(str::trim)
        .filter(|raw| !raw.is_empty())
        .map(str::to_owned)
}

fn is_annual_duration(item: &RawFactItem, end: CalendarDate) -> bool {
    match item.start.as_deref().and_then(parse_iso_date) {
        Some(start) => {
            days_between(start, end).is_some_and(|days| (330_i64..=385_i64).contains(&days))
        }
        None => fiscal_period_tag(item.fp.as_deref()) == FiscalPeriodTag::FullYear,
    }
}

fn extract_duration_by_year(
    root: &RawCompanyFacts,
    taxonomy: &str,
    concept: &str,
    unit_key: &str,
    drops: &mut SecParseDrops,
) -> BTreeMap<i32, DurationValue> {
    let mut by_year: BTreeMap<i32, DurationValue> = BTreeMap::new();
    let Some(items) = root
        .facts
        .get(taxonomy)
        .and_then(|concepts| concepts.get(concept))
        .and_then(|entry| entry.units.get(unit_key))
    else {
        return by_year;
    };
    let Some(default_filed) = epoch_fallback_date() else {
        return by_year;
    };
    for item in items {
        if !is_annual_form(item.form.as_deref()) {
            continue;
        }
        let Some(end) = item.end.as_deref().and_then(parse_iso_date) else {
            drops.invalid_dates = drops.invalid_dates.saturating_add(1_u32);
            continue;
        };
        if !is_annual_duration(item, end) {
            continue;
        }
        let filed = item
            .filed
            .as_deref()
            .and_then(parse_iso_date)
            .unwrap_or(default_filed);
        let Some(amount) = parse_sec_amount(&item.val) else {
            drops.unparseable_amounts = drops.unparseable_amounts.saturating_add(1_u32);
            continue;
        };
        let target_year = fiscal_year_for_annual_end(end);
        let candidate = DurationValue {
            end,
            filed,
            amount,
            accn: normalized_accn(item.accn.as_deref()),
        };
        let replace = by_year.get(&target_year).is_none_or(|existing| {
            (candidate.end, candidate.filed) >= (existing.end, existing.filed)
        });
        if replace {
            let _prev = by_year.insert(target_year, candidate);
        }
    }
    by_year
}

fn extract_instant_facts(
    root: &RawCompanyFacts,
    taxonomy: &str,
    concept: &str,
    unit_key: &str,
    drops: &mut SecParseDrops,
) -> Vec<InstantFact> {
    let Some(items) = root
        .facts
        .get(taxonomy)
        .and_then(|concepts| concepts.get(concept))
        .and_then(|entry| entry.units.get(unit_key))
    else {
        return Vec::new();
    };
    let Some(default_filed) = epoch_fallback_date() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        if !is_annual_form(item.form.as_deref()) {
            continue;
        }
        let Some(end) = item.end.as_deref().and_then(parse_iso_date) else {
            drops.invalid_dates = drops.invalid_dates.saturating_add(1_u32);
            continue;
        };
        let filed = item
            .filed
            .as_deref()
            .and_then(parse_iso_date)
            .unwrap_or(default_filed);
        let Some(amount) = parse_sec_amount(&item.val) else {
            drops.unparseable_amounts = drops.unparseable_amounts.saturating_add(1_u32);
            continue;
        };
        out.push(InstantFact {
            end,
            filed,
            amount,
            period: fiscal_period_tag(item.fp.as_deref()),
        });
    }
    out
}

fn extract_share_facts(
    root: &RawCompanyFacts,
    taxonomy: &str,
    concept: &str,
    unit_key: &str,
    drops: &mut SecParseDrops,
) -> Vec<ShareFact> {
    let Some(items) = root
        .facts
        .get(taxonomy)
        .and_then(|concepts| concepts.get(concept))
        .and_then(|entry| entry.units.get(unit_key))
    else {
        return Vec::new();
    };
    let Some(default_filed) = epoch_fallback_date() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        if !is_annual_form(item.form.as_deref()) {
            continue;
        }
        let Some(end) = item.end.as_deref().and_then(parse_iso_date) else {
            drops.invalid_dates = drops.invalid_dates.saturating_add(1_u32);
            continue;
        };
        let Some(amount) = parse_sec_amount(&item.val) else {
            drops.unparseable_amounts = drops.unparseable_amounts.saturating_add(1_u32);
            continue;
        };
        if amount.as_decimal().is_sign_negative() || amount.as_decimal().is_zero() {
            continue;
        }
        let filed = item
            .filed
            .as_deref()
            .and_then(parse_iso_date)
            .unwrap_or(default_filed);
        out.push(ShareFact {
            start: item.start.as_deref().and_then(parse_iso_date),
            end,
            filed,
            amount,
            accn: normalized_accn(item.accn.as_deref()),
        });
    }
    out
}

fn first_duration_for_year(
    maps: &[BTreeMap<i32, DurationValue>],
    year: i32,
) -> Option<&DurationValue> {
    maps.iter().find_map(|map| map.get(&year))
}

fn resolve_instant_for_end(facts: &[InstantFact], annual_end: CalendarDate) -> Option<InstantFact> {
    let exact = facts
        .iter()
        .copied()
        .filter(|fact| fact.end == annual_end)
        .max_by_key(|fact| (fact.period, fact.filed));
    if exact.is_some() {
        return exact;
    }
    facts
        .iter()
        .copied()
        .filter(|fact| {
            fact.period == FiscalPeriodTag::FullYear
                && days_between(annual_end, fact.end)
                    .is_some_and(|days| (-7_i64..=7_i64).contains(&days))
        })
        .max_by_key(|fact| fact.filed)
}

fn first_instant_for_end(
    series: &[Vec<InstantFact>],
    annual_end: CalendarDate,
) -> Option<InstantFact> {
    series
        .iter()
        .find_map(|facts| resolve_instant_for_end(facts, annual_end))
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum AccessionMatch {
    Different,
    Same,
}

fn share_matches_record(
    fact: &ShareFact,
    annual_end: CalendarDate,
    accession: AccessionMatch,
) -> bool {
    let Some(delta) = days_between(annual_end, fact.end) else {
        return false;
    };
    if let Some(start) = fact.start {
        days_between(start, fact.end).is_some_and(|days| (330_i64..=385_i64).contains(&days))
            && (-7_i64..=7_i64).contains(&delta)
    } else {
        match accession {
            AccessionMatch::Same => (-7_i64..=180_i64).contains(&delta),
            AccessionMatch::Different => (-7_i64..=150_i64).contains(&delta),
        }
    }
}

fn resolve_share_for_record(
    facts: &[ShareFact],
    annual_end: CalendarDate,
    annual_accn: Option<&str>,
) -> Option<Amount> {
    facts
        .iter()
        .filter_map(|fact| {
            let accession = if annual_accn.is_some() && fact.accn.as_deref() == annual_accn {
                AccessionMatch::Same
            } else {
                AccessionMatch::Different
            };
            share_matches_record(fact, annual_end, accession)
                .then_some(((accession, fact.filed, fact.end), fact.amount))
        })
        .max_by_key(|(rank, _)| *rank)
        .map(|(_, amount)| amount)
}

fn first_share_for_record(
    series: &[Vec<ShareFact>],
    annual_end: CalendarDate,
    annual_accn: Option<&str>,
) -> Option<Amount> {
    series
        .iter()
        .find_map(|facts| resolve_share_for_record(facts, annual_end, annual_accn))
}

fn collect_duration_maps(
    root: &RawCompanyFacts,
    tags: &[(&str, &str)],
    unit_key: &str,
    drops: &mut SecParseDrops,
) -> Vec<BTreeMap<i32, DurationValue>> {
    tags.iter()
        .map(|(taxonomy, concept)| {
            extract_duration_by_year(root, taxonomy, concept, unit_key, drops)
        })
        .collect()
}

fn collect_instant_series(
    root: &RawCompanyFacts,
    tags: &[(&str, &str)],
    unit_key: &str,
    drops: &mut SecParseDrops,
) -> Vec<Vec<InstantFact>> {
    tags.iter()
        .map(|(taxonomy, concept)| extract_instant_facts(root, taxonomy, concept, unit_key, drops))
        .collect()
}

fn collect_share_series(
    root: &RawCompanyFacts,
    tags: &[(&str, &str)],
    unit_key: &str,
    drops: &mut SecParseDrops,
) -> Vec<Vec<ShareFact>> {
    tags.iter()
        .map(|(taxonomy, concept)| extract_share_facts(root, taxonomy, concept, unit_key, drops))
        .collect()
}

const REVENUE_TAGS: &[(&str, &str)] = &[
    (
        "us-gaap",
        "RevenueFromContractWithCustomerExcludingAssessedTax",
    ),
    ("us-gaap", "Revenues"),
    (
        "us-gaap",
        "RevenueFromContractWithCustomerIncludingAssessedTax",
    ),
    ("us-gaap", "SalesRevenueNet"),
    ("us-gaap", "SalesRevenueGoodsNet"),
    ("us-gaap", "RevenuesNetOfInterestExpense"),
    ("ifrs-full", "Revenue"),
];

const EBIT_TAGS: &[(&str, &str)] = &[
    ("us-gaap", "OperatingIncomeLoss"),
    ("ifrs-full", "ProfitLossFromOperatingActivities"),
    (
        "us-gaap",
        "IncomeLossFromContinuingOperationsBeforeIncomeTaxesExtraordinaryItemsNoncontrollingInterest",
    ),
];

const NET_INCOME_TAGS: &[(&str, &str)] = &[
    ("us-gaap", "NetIncomeLoss"),
    ("us-gaap", "ProfitLoss"),
    ("us-gaap", "NetIncomeLossAvailableToCommonStockholdersBasic"),
    ("ifrs-full", "ProfitLossAttributableToOwnersOfParent"),
];

const ASSET_TAGS: &[(&str, &str)] = &[("us-gaap", "Assets"), ("ifrs-full", "Assets")];

const EQUITY_TAGS: &[(&str, &str)] = &[
    ("us-gaap", "StockholdersEquity"),
    (
        "us-gaap",
        "StockholdersEquityIncludingPortionAttributableToNoncontrollingInterest",
    ),
    ("ifrs-full", "EquityAttributableToOwnersOfParent"),
    ("ifrs-full", "Equity"),
];

const TREASURY_STOCK_TAGS: &[(&str, &str)] = &[
    ("us-gaap", "TreasuryStockValue"),
    ("us-gaap", "TreasuryStockCommonValue"),
    ("us-gaap", "TreasuryStockValueAcquiredCostMethod"),
    ("ifrs-full", "TreasuryShares"),
];

const OCF_TAGS: &[(&str, &str)] = &[
    ("us-gaap", "NetCashProvidedByUsedInOperatingActivities"),
    (
        "us-gaap",
        "NetCashProvidedByUsedInOperatingActivitiesContinuingOperations",
    ),
    ("ifrs-full", "CashFlowsFromUsedInOperatingActivities"),
];

const CAPEX_TAGS: &[(&str, &str)] = &[
    ("us-gaap", "PaymentsToAcquirePropertyPlantAndEquipment"),
    ("us-gaap", "PaymentsToAcquireProductiveAssets"),
    (
        "ifrs-full",
        "PurchaseOfPropertyPlantAndEquipmentClassifiedAsInvestingActivities",
    ),
];

const SHARE_TAGS: &[(&str, &str)] = &[
    ("dei", "EntityCommonStockSharesOutstanding"),
    ("us-gaap", "CommonStockSharesOutstanding"),
    ("us-gaap", "WeightedAverageNumberOfDilutedSharesOutstanding"),
    ("us-gaap", "WeightedAverageNumberOfSharesOutstandingBasic"),
];

type DurationSeries = Vec<BTreeMap<i32, DurationValue>>;
type InstantSeries = Vec<Vec<InstantFact>>;
type ShareSeries = Vec<Vec<ShareFact>>;

struct SecCashTables {
    combined: InstantSeries,
    cash_only: InstantSeries,
    short_inv: InstantSeries,
    fallback: InstantSeries,
}

struct SecDebtTables {
    long_and_lease: Vec<InstantFact>,
    debt_current: Vec<InstantFact>,
    short_borrowings: Vec<InstantFact>,
    long_noncurrent: Vec<InstantFact>,
    long_current: Vec<InstantFact>,
    long_generic: Vec<InstantFact>,
}

struct SecFactTables {
    revenue: DurationSeries,
    ebit: DurationSeries,
    net_income: DurationSeries,
    assets: InstantSeries,
    equity: InstantSeries,
    treasury_stock: InstantSeries,
    ocf: DurationSeries,
    capex: DurationSeries,
    shares: ShareSeries,
    cash: SecCashTables,
    debt: SecDebtTables,
}

fn load_sec_cash_tables(root: &RawCompanyFacts, drops: &mut SecParseDrops) -> SecCashTables {
    SecCashTables {
        combined: collect_instant_series(
            root,
            &[("us-gaap", "CashCashEquivalentsAndShortTermInvestments")],
            "USD",
            drops,
        ),
        cash_only: collect_instant_series(
            root,
            &[("us-gaap", "CashAndCashEquivalentsAtCarryingValue")],
            "USD",
            drops,
        ),
        short_inv: collect_instant_series(
            root,
            &[
                ("us-gaap", "ShortTermInvestments"),
                ("us-gaap", "MarketableSecuritiesCurrent"),
            ],
            "USD",
            drops,
        ),
        fallback: collect_instant_series(
            root,
            &[
                ("us-gaap", "CashAndDueFromBanks"),
                ("ifrs-full", "CashAndCashEquivalents"),
            ],
            "USD",
            drops,
        ),
    }
}

fn load_sec_debt_tables(root: &RawCompanyFacts, drops: &mut SecParseDrops) -> SecDebtTables {
    let mut load = |concept: &str| extract_instant_facts(root, "us-gaap", concept, "USD", drops);
    SecDebtTables {
        long_and_lease: load("LongTermDebtAndCapitalLeaseObligations"),
        debt_current: load("DebtCurrent"),
        short_borrowings: load("ShortTermBorrowings"),
        long_noncurrent: load("LongTermDebtNoncurrent"),
        long_current: load("LongTermDebtCurrent"),
        long_generic: load("LongTermDebt"),
    }
}

fn load_sec_fact_tables(root: &RawCompanyFacts, drops: &mut SecParseDrops) -> SecFactTables {
    SecFactTables {
        revenue: collect_duration_maps(root, REVENUE_TAGS, "USD", drops),
        ebit: collect_duration_maps(root, EBIT_TAGS, "USD", drops),
        net_income: collect_duration_maps(root, NET_INCOME_TAGS, "USD", drops),
        assets: collect_instant_series(root, ASSET_TAGS, "USD", drops),
        equity: collect_instant_series(root, EQUITY_TAGS, "USD", drops),
        treasury_stock: collect_instant_series(root, TREASURY_STOCK_TAGS, "USD", drops),
        ocf: collect_duration_maps(root, OCF_TAGS, "USD", drops),
        capex: collect_duration_maps(root, CAPEX_TAGS, "USD", drops),
        shares: collect_share_series(root, SHARE_TAGS, "shares", drops),
        cash: load_sec_cash_tables(root, drops),
        debt: load_sec_debt_tables(root, drops),
    }
}

fn resolve_cash_for_end(tables: &SecCashTables, annual_end: CalendarDate) -> Amount {
    if let Some(item) = first_instant_for_end(&tables.combined, annual_end) {
        return item.amount;
    }
    if let Some(cash) = first_instant_for_end(&tables.cash_only, annual_end) {
        let extra = first_instant_for_end(&tables.short_inv, annual_end)
            .map_or(Amount::ZERO, |item| item.amount);
        return sum_usd(cash.amount, extra);
    }
    first_instant_for_end(&tables.fallback, annual_end).map_or(Amount::ZERO, |item| item.amount)
}

fn resolve_debt_for_end(tables: &SecDebtTables, annual_end: CalendarDate) -> Amount {
    if let Some(main) = resolve_instant_for_end(&tables.long_and_lease, annual_end) {
        let current = resolve_instant_for_end(&tables.debt_current, annual_end)
            .or_else(|| resolve_instant_for_end(&tables.short_borrowings, annual_end))
            .map_or(Amount::ZERO, |item| item.amount);
        return sum_usd(main.amount, current);
    }
    let parts: Vec<Amount> = [
        &tables.long_noncurrent,
        &tables.long_current,
        &tables.short_borrowings,
    ]
    .iter()
    .filter_map(|facts| resolve_instant_for_end(facts, annual_end).map(|item| item.amount))
    .collect();
    if !parts.is_empty() {
        return parts.into_iter().fold(Amount::ZERO, sum_usd);
    }
    resolve_instant_for_end(&tables.long_generic, annual_end)
        .map_or(Amount::ZERO, |item| item.amount)
}

fn build_annual_record(tables: &SecFactTables, year: i32) -> Option<SecAnnualRecord> {
    let rev = first_duration_for_year(&tables.revenue, year)?;
    let annual_end = rev.end;
    let ebit = first_duration_for_year(&tables.ebit, year)?;
    let net = first_duration_for_year(&tables.net_income, year)?;
    let assets = first_instant_for_end(&tables.assets, annual_end)?;
    let equity = first_instant_for_end(&tables.equity, annual_end)?;
    let ocf = first_duration_for_year(&tables.ocf, year)?;
    let capex = first_duration_for_year(&tables.capex, year)
        .map_or(Amount::ZERO, |item| abs_amount(item.amount));
    let shares = first_share_for_record(&tables.shares, annual_end, rev.accn.as_deref());
    let treasury_stock_abs = first_instant_for_end(&tables.treasury_stock, annual_end)
        .map(|item| abs_amount(item.amount))
        .filter(|amount| !amount.as_decimal().is_zero());
    Some(SecAnnualRecord {
        fiscal_year: year,
        fiscal_end: annual_end,
        revenue: rev.amount,
        operating_income: ebit.amount,
        net_income: net.amount,
        total_assets: assets.amount,
        equity: equity.amount,
        treasury_stock_abs,
        cash_and_short_inv: resolve_cash_for_end(&tables.cash, annual_end),
        total_debt: resolve_debt_for_end(&tables.debt, annual_end),
        operating_cash_flow: ocf.amount,
        capital_expenditure: capex,
        shares_outstanding: shares,
    })
}

fn root_has_fact_items(root: &RawCompanyFacts) -> bool {
    root.facts.values().any(|concepts| {
        concepts
            .values()
            .any(|entry| entry.units.values().any(|items| !items.is_empty()))
    })
}

struct SecBuildSummary {
    kept: u32,
    incomplete_years: u32,
    latest_incomplete: bool,
    has_fact_items: bool,
}

fn record_sec_parse_drops(
    drops: &SecParseDrops,
    summary: &SecBuildSummary,
    sink: Option<&dyn DiagnosticsSink>,
) {
    if drops.invalid_dates > 0_u32 {
        emit_sec_drop(
            sink,
            ParseDropReason::InvalidRowTimestamp,
            drops.invalid_dates,
            summary.kept,
            "sec-invalid-end-date",
        );
    }
    if drops.unparseable_amounts > 0_u32 {
        emit_sec_drop(
            sink,
            ParseDropReason::UnparseableAmount,
            drops.unparseable_amounts,
            summary.kept,
            "sec-unparseable-amount",
        );
    }
    let has_parse_failure = drops.invalid_dates > 0_u32 || drops.unparseable_amounts > 0_u32;
    if summary.incomplete_years > 0_u32 && (summary.kept == 0_u32 || summary.latest_incomplete) {
        let reported = if summary.kept == 0_u32 {
            summary.incomplete_years
        } else {
            1_u32
        };
        emit_sec_drop(
            sink,
            ParseDropReason::MissingRequiredField,
            reported,
            summary.kept,
            "sec-annual-record-incomplete",
        );
    } else if summary.has_fact_items
        && summary.kept == 0_u32
        && !has_parse_failure
        && summary.incomplete_years == 0_u32
    {
        emit_sec_drop(
            sink,
            ParseDropReason::UnmappedAccountLabel,
            1_u32,
            0_u32,
            "sec-facts-no-mapped-annual-records",
        );
    }
}

fn parse_sec_company_facts_with_diagnostics(
    body: &[u8],
    sink: Option<&dyn DiagnosticsSink>,
) -> Result<BTreeMap<i32, SecAnnualRecord>, InformationError> {
    let root: RawCompanyFacts = serde_json::from_slice(body).map_err(|_error| schema_error())?;
    let mut drops = SecParseDrops::default();
    let tables = load_sec_fact_tables(&root, &mut drops);
    let mut years: BTreeSet<i32> = BTreeSet::new();
    for map in &tables.revenue {
        years.extend(map.keys().copied());
    }
    let latest_year = years.iter().next_back().copied();
    let mut out = BTreeMap::new();
    let mut incomplete_years = 0_u32;
    let mut latest_incomplete = false;
    for year in &years {
        if let Some(record) = build_annual_record(&tables, *year) {
            let _prev = out.insert(*year, record);
        } else {
            incomplete_years = incomplete_years.saturating_add(1_u32);
            if latest_year == Some(*year) {
                latest_incomplete = true;
            }
        }
    }
    record_sec_parse_drops(
        &drops,
        &SecBuildSummary {
            kept: saturating_u32(out.len()),
            incomplete_years,
            latest_incomplete,
            has_fact_items: root_has_fact_items(&root),
        },
        sink,
    );
    Ok(out)
}

pub fn parse_sec_company_facts(
    body: &[u8],
) -> Result<BTreeMap<i32, SecAnnualRecord>, InformationError> {
    parse_sec_company_facts_with_diagnostics(body, None)
}

fn usd_line(
    label: &str,
    amount: Amount,
    as_of: CalendarDate,
) -> Result<FinancialLine, InformationError> {
    let text = UntrustedText::try_new(label).map_err(|_error| schema_error())?;
    Ok(FinancialLine::new(
        text,
        FinancialFact::new(
            MetricValue::new(amount),
            FinancialUnit::Currency(Currency::Usd),
            as_of,
            FinancialSource::SecEdgar,
        ),
    ))
}

fn record_to_statements(
    symbol: &Symbol,
    period_end: CalendarDate,
    record: &SecAnnualRecord,
) -> Result<Vec<FinancialStatement>, InformationError> {
    let as_of = record.fiscal_end;
    let income = vec![
        usd_line("IS: Revenue", record.revenue, as_of)?,
        usd_line("IS: OperatingIncome", record.operating_income, as_of)?,
        usd_line("IS: NetIncome", record.net_income, as_of)?,
    ];
    let mut balance = vec![
        usd_line("BS: TotalAssets", record.total_assets, as_of)?,
        usd_line("BS: StockholdersEquity", record.equity, as_of)?,
        usd_line(
            "BS: CashAndCashEquivalents",
            record.cash_and_short_inv,
            as_of,
        )?,
        usd_line("BS: TotalDebt", record.total_debt, as_of)?,
    ];
    if let Some(treasury) = record.treasury_stock_abs {
        balance.push(usd_line("BS: TreasuryStock", treasury, as_of)?);
    }
    let cash_flow = vec![
        usd_line("CF: OperatingCashFlow", record.operating_cash_flow, as_of)?,
        usd_line("CF: CapitalExpenditures", record.capital_expenditure, as_of)?,
    ];
    Ok(vec![
        FinancialStatement::new(symbol.clone(), period_end, income),
        FinancialStatement::new(symbol.clone(), period_end, balance),
        FinancialStatement::new(symbol.clone(), period_end, cash_flow),
    ])
}

#[derive(Default)]
struct CompanyCacheState {
    entries: BTreeMap<SecCik, BTreeMap<i32, SecAnnualRecord>>,
    order: VecDeque<SecCik>,
}

#[derive(Default)]
pub struct SecFundamentalsCache {
    ticker_map: Mutex<Option<(Timestamp, SecTickerCikMap)>>,
    companies: Mutex<CompanyCacheState>,
}

impl fmt::Debug for SecFundamentalsCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecFundamentalsCache")
            .finish_non_exhaustive()
    }
}

fn within_ttl(earlier: Timestamp, later: Timestamp, seconds: u64) -> bool {
    let span = TimeSpan::try_new(SpanSeconds::new(seconds), Nanosecond::new(0_u32)).ok();
    match (earlier.elapsed_until(later), span) {
        (Ok(elapsed), Some(limit)) => elapsed <= limit,
        (Err(_future), _) => true,
        (Ok(_), None) => false,
    }
}

impl SecFundamentalsCache {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn clear(&self) {
        *self.ticker_map.lock().await = None;
        let mut guard = self.companies.lock().await;
        guard.entries.clear();
        guard.order.clear();
    }

    async fn recall_ticker_map(&self, now: Timestamp) -> Option<SecTickerCikMap> {
        let guard = self.ticker_map.lock().await;
        let (fetched, map) = guard.as_ref()?;
        within_ttl(*fetched, now, SEC_TICKER_MAP_TTL_SECONDS).then(|| map.clone())
    }

    async fn remember_ticker_map(&self, now: Timestamp, map: SecTickerCikMap) {
        *self.ticker_map.lock().await = Some((now, map));
    }

    async fn recall_company(&self, cik: &SecCik) -> Option<BTreeMap<i32, SecAnnualRecord>> {
        let mut guard = self.companies.lock().await;
        let found = guard.entries.get(cik).cloned()?;
        guard.order.retain(|existing| existing != cik);
        guard.order.push_back(cik.clone());
        Some(found)
    }

    async fn remember_company(&self, cik: SecCik, records: BTreeMap<i32, SecAnnualRecord>) {
        let mut guard = self.companies.lock().await;
        if guard.entries.contains_key(&cik) {
            guard.order.retain(|existing| existing != &cik);
            guard.order.push_back(cik.clone());
            let _previous = guard.entries.insert(cik, records);
            return;
        }
        while guard.entries.len() >= MAX_SEC_COMPANY_CACHE {
            let Some(oldest) = guard.order.pop_front() else {
                break;
            };
            let _evicted = guard.entries.remove(&oldest);
        }
        guard.order.push_back(cik.clone());
        let _previous = guard.entries.insert(cik, records);
    }
}

#[derive(Clone)]
pub struct SecFundamentalsClient {
    client: Arc<SourceHttpClient>,
    cache: Arc<SecFundamentalsCache>,
    fixed_map: Option<Arc<SecTickerCikMap>>,
    diagnostics: Option<Arc<dyn DiagnosticsSink>>,
}

impl fmt::Debug for SecFundamentalsClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecFundamentalsClient")
            .finish_non_exhaustive()
    }
}

impl SecFundamentalsClient {
    #[must_use]
    pub fn new(client: Arc<SourceHttpClient>) -> Self {
        Self {
            client,
            cache: Arc::new(SecFundamentalsCache::default()),
            fixed_map: None,
            diagnostics: None,
        }
    }

    #[must_use]
    pub fn with_cache(mut self, cache: Arc<SecFundamentalsCache>) -> Self {
        self.cache = cache;
        self
    }

    #[must_use]
    pub fn with_ticker_map(mut self, map: Arc<SecTickerCikMap>) -> Self {
        self.fixed_map = Some(map);
        self
    }

    #[must_use]
    pub fn with_diagnostics(mut self, sink: Arc<dyn DiagnosticsSink>) -> Self {
        self.diagnostics = Some(sink);
        self
    }

    fn diagnostics_sink(&self) -> Option<&dyn DiagnosticsSink> {
        self.diagnostics
            .as_deref()
            .or_else(|| self.client.diagnostics_sink().map(Arc::as_ref))
    }

    async fn resolve_cik(
        &self,
        symbol: &Symbol,
    ) -> Result<DataAvailability<SecCik>, InformationError> {
        if let Some(fixed) = self.fixed_map.as_ref() {
            return Ok(fixed
                .cik_for_symbol(symbol)
                .cloned()
                .map_or(DataAvailability::NoData, DataAvailability::Available));
        }
        let now = self.client.now();
        if let Some(map) = self.cache.recall_ticker_map(now).await {
            return Ok(map
                .cik_for_symbol(symbol)
                .cloned()
                .map_or(DataAvailability::NoData, DataAvailability::Available));
        }
        let edgar = SecEdgarClient::new(Arc::clone(&self.client));
        match edgar.fetch_ticker_cik_map().await? {
            DataAvailability::Available(map) => {
                let cik = map.cik_for_symbol(symbol).cloned();
                self.cache.remember_ticker_map(now, map).await;
                Ok(cik.map_or(DataAvailability::NoData, DataAvailability::Available))
            }
            DataAvailability::NotConfigured => Ok(DataAvailability::NotConfigured),
            DataAvailability::NoData => Ok(DataAvailability::NoData),
        }
    }

    async fn load_company_records(
        &self,
        symbol: &Symbol,
    ) -> Result<DataAvailability<BTreeMap<i32, SecAnnualRecord>>, InformationError> {
        let cik = match self.resolve_cik(symbol).await? {
            DataAvailability::Available(found) => found,
            DataAvailability::NotConfigured => return Ok(DataAvailability::NotConfigured),
            DataAvailability::NoData => return Ok(DataAvailability::NoData),
        };
        if let Some(cached) = self.cache.recall_company(&cik).await {
            return Ok(DataAvailability::Available(cached));
        }
        let url = build_sec_company_facts_url(&cik);
        let fetch = SourceFetch::new(HttpDataSource::SecEdgar, &url);
        let outcome = match self.client.fetch(&fetch).await {
            Ok(outcome) => outcome,
            Err(SourceHttpError::MissingContactUserAgent) => {
                return Ok(DataAvailability::NotConfigured);
            }
            Err(other) => return Err(http_error_to_information(HttpDataSource::SecEdgar, other)),
        };
        let payload = match outcome {
            SourceFetchOutcome::Modified(data) => data,
            SourceFetchOutcome::NotModified => return Ok(DataAvailability::NoData),
            SourceFetchOutcome::HttpFailure { status, .. } => {
                return Err(http_status_to_error(HttpDataSource::SecEdgar, status));
            }
        };
        let records =
            parse_sec_company_facts_with_diagnostics(payload.body(), self.diagnostics_sink())?;
        self.cache.remember_company(cik, records.clone()).await;
        Ok(DataAvailability::Available(records))
    }
}

impl Fundamentals for SecFundamentalsClient {
    async fn statements(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> Result<DataAvailability<Vec<FinancialStatement>>, InformationError> {
        let records = match self.load_company_records(symbol).await? {
            DataAvailability::Available(found) => found,
            DataAvailability::NotConfigured => return Ok(DataAvailability::NotConfigured),
            DataAvailability::NoData => return Ok(DataAvailability::NoData),
        };
        let year = *period_end.year().as_i32();
        let Some(record) = records.get(&year) else {
            return Ok(DataAvailability::NoData);
        };
        let statements = record_to_statements(symbol, period_end, record)?;
        Ok(DataAvailability::Available(statements))
    }

    async fn share_count(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> Result<DataAvailability<FinancialFact>, InformationError> {
        let records = match self.load_company_records(symbol).await? {
            DataAvailability::Available(found) => found,
            DataAvailability::NotConfigured => return Ok(DataAvailability::NotConfigured),
            DataAvailability::NoData => return Ok(DataAvailability::NoData),
        };
        let year = *period_end.year().as_i32();
        let Some(record) = records.get(&year) else {
            return Ok(DataAvailability::NoData);
        };
        let Some(shares) = record.shares_outstanding else {
            return Ok(DataAvailability::NoData);
        };
        Ok(DataAvailability::Available(FinancialFact::new(
            MetricValue::new(shares),
            FinancialUnit::Count,
            record.fiscal_end,
            FinancialSource::SecEdgar,
        )))
    }
}
