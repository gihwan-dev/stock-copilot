use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::sync::Arc;

use application::{
    CollectedCount, CredentialSource, DataAvailability, DiagnosticEvent, DiagnosticText,
    DiagnosticsSink, FinancialFact, FinancialLine, FinancialSource, FinancialStatement,
    FinancialUnit, Fundamentals, InformationError, MetricValue, ParseDropDiagnosis,
    ParseDropReason, ParseDropSource, ParseDropStage, ResponseMismatch, SecretValue,
};
use domain::{
    Amount, AmountInput, CalendarDate, CalendarYear, Currency, DataSource, DayNumber,
    FinancialsExtraction, MonthNumber, Symbol, UntrustedText,
    extract_annual_financials_or_zero_cash,
};
use serde::Deserialize;
use tokio::sync::Mutex;

use crate::dart_disclosures::map_dart_status_code;
use crate::{
    DartCorpCode, DartCorpCodeMap, HttpDataSource, SourceCredential, SourceFetch,
    SourceFetchOutcome, SourceHttpClient, collapse_whitespace, http_error_to_information,
    http_status_to_error,
};

fn schema_error() -> InformationError {
    InformationError::InvalidResponse(ResponseMismatch::Schema)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DartReportCode {
    Q1,
    HalfYear,
    Q3,
    Annual,
}

impl DartReportCode {
    #[must_use]
    pub fn from_period_end(period_end: CalendarDate) -> Option<Self> {
        match *period_end.month().as_u8() {
            3_u8 => Some(Self::Q1),
            6_u8 => Some(Self::HalfYear),
            9_u8 => Some(Self::Q3),
            12_u8 => Some(Self::Annual),
            _ => None,
        }
    }

    #[must_use]
    pub const fn as_code(self) -> &'static str {
        match self {
            Self::Q1 => "11013",
            Self::HalfYear => "11012",
            Self::Q3 => "11014",
            Self::Annual => "11011",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DartStatementScope {
    Consolidated,
    Separate,
}

impl DartStatementScope {
    #[must_use]
    pub const fn as_fs_div(self) -> &'static str {
        match self {
            Self::Consolidated => "CFS",
            Self::Separate => "OFS",
        }
    }
}

#[must_use]
pub fn build_dart_fundamentals_url(
    corp_code: &DartCorpCode,
    business_year: i32,
    report_code: DartReportCode,
    scope: DartStatementScope,
) -> String {
    format!(
        "https://opendart.fss.or.kr/api/fnlttSinglAcntAll.json?corp_code={}&bsns_year={business_year:04}&reprt_code={}&fs_div={}",
        corp_code.as_str(),
        report_code.as_code(),
        scope.as_fs_div(),
    )
}

#[derive(Deserialize)]
struct WireDartFinancialResponse {
    status: String,
    #[serde(default)]
    list: Vec<WireDartFinancialRow>,
}

#[derive(Deserialize)]
struct WireDartFinancialRow {
    #[serde(default)]
    sj_div: String,
    #[serde(default)]
    account_nm: String,
    #[serde(default)]
    thstrm_amount: String,
    #[serde(default)]
    frmtrm_amount: String,
    #[serde(default)]
    currency: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DartAmountColumn {
    Current,
    Prior,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum IncomeSignStyle {
    Signed,
    Unsigned,
}

impl DartAmountColumn {
    fn raw(self, row: &WireDartFinancialRow) -> &str {
        match self {
            Self::Current => &row.thstrm_amount,
            Self::Prior => &row.frmtrm_amount,
        }
    }
}

fn parse_dart_amount(raw: &str) -> Result<Option<Amount>, InformationError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "-" || trimmed == "--" {
        return Ok(None);
    }
    let compact: String = trimmed
        .chars()
        .filter(|ch| *ch != ',' && !ch.is_ascii_whitespace())
        .collect();
    let normalized = compact.strip_prefix('+').unwrap_or(&compact);
    if normalized.is_empty() {
        return Ok(None);
    }
    let amount = Amount::parse(&AmountInput::new(normalized)).map_err(|_error| schema_error())?;
    Ok(Some(amount))
}

fn parse_dart_currency(raw: &str) -> Option<Currency> {
    match raw.trim().to_ascii_uppercase().as_str() {
        "" | "KRW" => Some(Currency::Krw),
        "USD" => Some(Currency::Usd),
        _ => None,
    }
}

fn is_income_section(section: &str) -> bool {
    section == "IS" || section == "CIS"
}

fn income_sign_style(rows: &[WireDartFinancialRow]) -> IncomeSignStyle {
    let has_negative = rows.iter().any(|row| {
        let section = collapse_whitespace(&row.sj_div);
        if !is_income_section(&section) {
            return false;
        }
        let current_neg = parse_dart_amount(&row.thstrm_amount)
            .ok()
            .flatten()
            .is_some_and(|amount| amount.as_decimal().is_sign_negative());
        let prior_neg = parse_dart_amount(&row.frmtrm_amount)
            .ok()
            .flatten()
            .is_some_and(|amount| amount.as_decimal().is_sign_negative());
        current_neg || prior_neg
    });
    if has_negative {
        IncomeSignStyle::Signed
    } else {
        IncomeSignStyle::Unsigned
    }
}

fn format_line_label(
    sj_div: &str,
    account_nm: &str,
    amount: Amount,
    column: DartAmountColumn,
    sign_style: IncomeSignStyle,
) -> Result<UntrustedText, InformationError> {
    let section = collapse_whitespace(sj_div);
    let raw_account = collapse_whitespace(account_nm);
    if raw_account.is_empty() {
        return Err(schema_error());
    }
    let positive = amount.as_decimal().is_sign_positive() && !amount.as_decimal().is_zero();
    let preserve_income_sign = is_income_section(&section)
        && (column == DartAmountColumn::Prior || sign_style == IncomeSignStyle::Signed);
    let account = if positive
        && preserve_income_sign
        && raw_account.contains("손실")
        && !raw_account.contains("이익")
        && !raw_account.contains("손익")
    {
        raw_account.replace("손실", "이익(손실)")
    } else if positive
        && section == "CF"
        && column == DartAmountColumn::Prior
        && raw_account.contains("순현금유출")
    {
        raw_account.replace("순현금유출", "순현금흐름")
    } else {
        raw_account
    };
    let text = if section.is_empty() {
        account
    } else {
        format!("{section}: {account}")
    };
    UntrustedText::try_new(&text).map_err(|_error| schema_error())
}

fn saturating_u32(value: usize) -> u32 {
    let Ok(converted) = u32::try_from(value) else {
        return u32::MAX;
    };
    converted
}

fn emit_dart_drop(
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
            source: ParseDropSource::from_data_source(DataSource::DartFundamentals),
            stage: ParseDropStage::DartFundamentals,
            reason,
            dropped: CollectedCount::new(dropped),
            kept: CollectedCount::new(kept),
            detail: DiagnosticText::new(detail),
        }));
    }
}

#[derive(Default)]
struct DartBuildStats {
    unsupported_currency: u32,
    kept_lines: u32,
}

fn build_dart_statements_with_stats(
    symbol: &Symbol,
    period_end: CalendarDate,
    rows: &[WireDartFinancialRow],
    column: DartAmountColumn,
    sink: Option<&dyn DiagnosticsSink>,
) -> Result<(Vec<FinancialStatement>, DartBuildStats), InformationError> {
    let sign_style = income_sign_style(rows);
    let mut section_order: Vec<String> = Vec::new();
    let mut grouped: BTreeMap<String, Vec<FinancialLine>> = BTreeMap::new();
    let mut stats = DartBuildStats::default();
    for row in rows {
        let parsed_amount = match parse_dart_amount(column.raw(row)) {
            Ok(Some(amount)) => amount,
            Ok(None) => continue,
            Err(error) => {
                emit_dart_drop(
                    sink,
                    ParseDropReason::UnparseableAmount,
                    1_u32,
                    stats.kept_lines,
                    "dart-amount-parse-failed",
                );
                return Err(error);
            }
        };
        let Some(currency) = parse_dart_currency(&row.currency) else {
            stats.unsupported_currency = stats.unsupported_currency.saturating_add(1_u32);
            continue;
        };
        let label = format_line_label(
            &row.sj_div,
            &row.account_nm,
            parsed_amount,
            column,
            sign_style,
        )?;
        let fact = FinancialFact::new(
            MetricValue::new(parsed_amount),
            FinancialUnit::Currency(currency),
            period_end,
            FinancialSource::Dart,
        );
        let section_key = collapse_whitespace(&row.sj_div);
        if !grouped.contains_key(&section_key) {
            section_order.push(section_key.clone());
        }
        grouped
            .entry(section_key)
            .or_default()
            .push(FinancialLine::new(label, fact));
        stats.kept_lines = stats.kept_lines.saturating_add(1_u32);
    }
    let mut statements = Vec::with_capacity(section_order.len());
    for section in section_order {
        if let Some(lines) = grouped.remove(&section)
            && !lines.is_empty()
        {
            statements.push(FinancialStatement::new(symbol.clone(), period_end, lines));
        }
    }
    Ok((statements, stats))
}

fn build_dart_statements(
    symbol: &Symbol,
    period_end: CalendarDate,
    rows: &[WireDartFinancialRow],
    column: DartAmountColumn,
) -> Result<Vec<FinancialStatement>, InformationError> {
    build_dart_statements_with_stats(symbol, period_end, rows, column, None)
        .map(|(statements, _stats)| statements)
}

struct PriorAnnualStatements {
    period_end: CalendarDate,
    statements: Vec<FinancialStatement>,
}

struct ParsedFinancialResponse {
    current: DataAvailability<Vec<FinancialStatement>>,
    prior: Option<PriorAnnualStatements>,
}

fn parse_prior_annual_statements(
    symbol: &Symbol,
    period_end: CalendarDate,
    report_code: DartReportCode,
    rows: &[WireDartFinancialRow],
) -> Option<PriorAnnualStatements> {
    match report_code {
        DartReportCode::Annual => {}
        DartReportCode::Q1 | DartReportCode::HalfYear | DartReportCode::Q3 => return None,
    }
    let prior_year = CalendarYear::new(period_end.year().as_i32().saturating_sub(1));
    let prior_end =
        CalendarDate::from_parts(prior_year, MonthNumber::new(12), DayNumber::new(31)).ok()?;
    let statements =
        build_dart_statements(symbol, prior_end, rows, DartAmountColumn::Prior).ok()?;
    if statements.is_empty() {
        return None;
    }
    let krw_lines: Vec<(UntrustedText, Amount)> = statements
        .iter()
        .flat_map(FinancialStatement::lines)
        .filter(|line| line.fact().unit() == FinancialUnit::Currency(Currency::Krw))
        .map(|line| (line.label().clone(), *line.fact().value().amount()))
        .collect();
    match extract_annual_financials_or_zero_cash(&krw_lines) {
        FinancialsExtraction::Complete(_) => Some(PriorAnnualStatements {
            period_end: prior_end,
            statements,
        }),
        FinancialsExtraction::MissingCoreAccount => None,
    }
}

fn has_complete_core_accounts(statements: &[FinancialStatement]) -> bool {
    for currency in [Currency::Krw, Currency::Usd] {
        let lines: Vec<(UntrustedText, Amount)> = statements
            .iter()
            .flat_map(FinancialStatement::lines)
            .filter(|line| line.fact().unit() == FinancialUnit::Currency(currency))
            .map(|line| (line.label().clone(), *line.fact().value().amount()))
            .collect();
        if !lines.is_empty() {
            match extract_annual_financials_or_zero_cash(&lines) {
                FinancialsExtraction::Complete(_) => return true,
                FinancialsExtraction::MissingCoreAccount => {}
            }
        }
    }
    false
}

fn record_dart_statement_drops(
    list_len: usize,
    report_code: Option<DartReportCode>,
    statements: &[FinancialStatement],
    stats: &DartBuildStats,
    sink: Option<&dyn DiagnosticsSink>,
) {
    if stats.unsupported_currency > 0_u32 {
        emit_dart_drop(
            sink,
            ParseDropReason::CurrencyOrPeriodMismatch,
            stats.unsupported_currency,
            stats.kept_lines,
            "dart-unsupported-currency-rows",
        );
    }
    if statements.is_empty() {
        if stats.unsupported_currency == 0_u32 {
            emit_dart_drop(
                sink,
                ParseDropReason::MissingRequiredField,
                saturating_u32(list_len),
                0_u32,
                "dart-nonempty-list-yielded-no-lines",
            );
        }
        return;
    }
    let expects_annual_core = match report_code {
        None | Some(DartReportCode::Annual) => true,
        Some(DartReportCode::Q1 | DartReportCode::HalfYear | DartReportCode::Q3) => false,
    };
    if expects_annual_core && !has_complete_core_accounts(statements) {
        emit_dart_drop(
            sink,
            ParseDropReason::UnmappedAccountLabel,
            1_u32,
            stats.kept_lines,
            "dart-missing-core-accounts",
        );
    }
}

fn parse_dart_financial_response_with_diagnostics(
    symbol: &Symbol,
    period_end: CalendarDate,
    report_code: Option<DartReportCode>,
    body: &[u8],
    sink: Option<&dyn DiagnosticsSink>,
) -> Result<ParsedFinancialResponse, InformationError> {
    let parsed: WireDartFinancialResponse =
        serde_json::from_slice(body).map_err(|_error| schema_error())?;
    match map_dart_status_code(&parsed.status)? {
        DataAvailability::Available(()) => {}
        DataAvailability::NoData => {
            return Ok(ParsedFinancialResponse {
                current: DataAvailability::NoData,
                prior: None,
            });
        }
        DataAvailability::NotConfigured => {
            return Ok(ParsedFinancialResponse {
                current: DataAvailability::NotConfigured,
                prior: None,
            });
        }
    }
    if parsed.list.is_empty() {
        return Ok(ParsedFinancialResponse {
            current: DataAvailability::NoData,
            prior: None,
        });
    }
    let (statements, stats) = build_dart_statements_with_stats(
        symbol,
        period_end,
        &parsed.list,
        DartAmountColumn::Current,
        sink,
    )?;
    record_dart_statement_drops(parsed.list.len(), report_code, &statements, &stats, sink);
    if statements.is_empty() {
        return Ok(ParsedFinancialResponse {
            current: DataAvailability::NoData,
            prior: None,
        });
    }
    let prior = report_code
        .and_then(|code| parse_prior_annual_statements(symbol, period_end, code, &parsed.list));
    Ok(ParsedFinancialResponse {
        current: DataAvailability::Available(statements),
        prior,
    })
}

fn parse_dart_financial_response(
    symbol: &Symbol,
    period_end: CalendarDate,
    report_code: Option<DartReportCode>,
    body: &[u8],
) -> Result<ParsedFinancialResponse, InformationError> {
    parse_dart_financial_response_with_diagnostics(symbol, period_end, report_code, body, None)
}

pub fn parse_dart_financial_statements(
    symbol: &Symbol,
    period_end: CalendarDate,
    body: &[u8],
) -> Result<DataAvailability<Vec<FinancialStatement>>, InformationError> {
    parse_dart_financial_response(symbol, period_end, None, body).map(|parsed| parsed.current)
}

#[must_use]
pub fn build_dart_share_count_url(
    corp_code: &DartCorpCode,
    business_year: i32,
    report_code: DartReportCode,
) -> String {
    format!(
        "https://opendart.fss.or.kr/api/stockTotqySttus.json?corp_code={}&bsns_year={business_year:04}&reprt_code={}",
        corp_code.as_str(),
        report_code.as_code(),
    )
}

#[derive(Deserialize)]
struct WireDartShareResponse {
    status: String,
    #[serde(default)]
    list: Vec<WireDartShareRow>,
}

#[derive(Deserialize)]
struct WireDartShareRow {
    #[serde(default)]
    se: String,
    #[serde(default)]
    istc_totqy: String,
    #[serde(default)]
    distb_stock_co: String,
}

fn positive_count(value: &Amount) -> bool {
    let raw = value.as_decimal();
    raw.is_sign_positive() && !raw.is_zero()
}

fn parse_share_amount_or_drop(
    raw: &str,
    detail: &str,
    sink: Option<&dyn DiagnosticsSink>,
) -> Result<Option<Amount>, InformationError> {
    match parse_dart_amount(raw) {
        Ok(value) => Ok(value),
        Err(error) => {
            emit_dart_drop(
                sink,
                ParseDropReason::UnparseableAmount,
                1_u32,
                0_u32,
                detail,
            );
            Err(error)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShareCountBasis {
    CommonShares,
    EveryShareClass,
}

fn share_row_labelled<'a>(
    rows: &'a [WireDartShareRow],
    labels: &[&str],
) -> Option<&'a WireDartShareRow> {
    rows.iter().find(|row| {
        let label = collapse_whitespace(&row.se);
        labels.contains(&label.as_str())
    })
}

fn find_share_row(rows: &[WireDartShareRow], basis: ShareCountBasis) -> Option<&WireDartShareRow> {
    let common = ["보통주", "보통주식"];
    let total = ["합계", "계"];
    match basis {
        ShareCountBasis::CommonShares => {
            share_row_labelled(rows, &common).or_else(|| share_row_labelled(rows, &total))
        }
        ShareCountBasis::EveryShareClass => share_row_labelled(rows, &total),
    }
}

fn parse_dart_share_count_with_diagnostics(
    period_end: CalendarDate,
    body: &[u8],
    sink: Option<&dyn DiagnosticsSink>,
) -> Result<DataAvailability<FinancialFact>, InformationError> {
    parse_dart_share_count_on_basis(period_end, body, ShareCountBasis::CommonShares, sink)
}

fn parse_dart_share_count_on_basis(
    period_end: CalendarDate,
    body: &[u8],
    basis: ShareCountBasis,
    sink: Option<&dyn DiagnosticsSink>,
) -> Result<DataAvailability<FinancialFact>, InformationError> {
    let parsed: WireDartShareResponse =
        serde_json::from_slice(body).map_err(|_error| schema_error())?;
    match map_dart_status_code(&parsed.status)? {
        DataAvailability::Available(()) => {}
        DataAvailability::NoData => return Ok(DataAvailability::NoData),
        DataAvailability::NotConfigured => return Ok(DataAvailability::NotConfigured),
    }
    if parsed.list.is_empty() {
        return Ok(DataAvailability::NoData);
    }
    let Some(common) = find_share_row(&parsed.list, basis) else {
        emit_dart_drop(
            sink,
            ParseDropReason::UnmappedAccountLabel,
            saturating_u32(parsed.list.len()),
            0_u32,
            "dart-share-count-row-unmapped",
        );
        return Ok(DataAvailability::NoData);
    };
    let floating = parse_share_amount_or_drop(
        &common.distb_stock_co,
        "dart-share-count-floating-unparseable",
        sink,
    )?;
    let issued = parse_share_amount_or_drop(
        &common.istc_totqy,
        "dart-share-count-issued-unparseable",
        sink,
    )?;
    let Some(count) = floating
        .filter(positive_count)
        .or_else(|| issued.filter(positive_count))
    else {
        emit_dart_drop(
            sink,
            ParseDropReason::UnparseableAmount,
            1_u32,
            0_u32,
            "dart-share-count-non-positive",
        );
        return Ok(DataAvailability::NoData);
    };
    Ok(DataAvailability::Available(FinancialFact::new(
        MetricValue::new(count),
        FinancialUnit::Count,
        period_end,
        FinancialSource::Dart,
    )))
}

pub fn parse_dart_share_count(
    period_end: CalendarDate,
    body: &[u8],
) -> Result<DataAvailability<FinancialFact>, InformationError> {
    parse_dart_share_count_with_diagnostics(period_end, body, None)
}

const MAX_PRIOR_CACHE_ENTRIES: usize = 512;

type PriorStatementKey = (Symbol, CalendarDate, DartReportCode, DartStatementScope);

#[derive(Default)]
struct PriorCacheState {
    entries: BTreeMap<PriorStatementKey, Vec<FinancialStatement>>,
    order: VecDeque<PriorStatementKey>,
}

#[derive(Default)]
pub struct DartPriorStatementsCache {
    state: Mutex<PriorCacheState>,
}

impl fmt::Debug for DartPriorStatementsCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DartPriorStatementsCache")
            .finish_non_exhaustive()
    }
}

impl DartPriorStatementsCache {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn clear(&self) {
        let mut guard = self.state.lock().await;
        guard.entries.clear();
        guard.order.clear();
    }

    async fn recall(&self, key: &PriorStatementKey) -> Option<Vec<FinancialStatement>> {
        let mut guard = self.state.lock().await;
        let found = guard.entries.get(key).cloned()?;
        guard.order.retain(|existing| existing != key);
        guard.order.push_back(key.clone());
        Some(found)
    }

    async fn remember(&self, key: PriorStatementKey, statements: Vec<FinancialStatement>) {
        let mut guard = self.state.lock().await;
        if guard.entries.contains_key(&key) {
            guard.order.retain(|existing| existing != &key);
            guard.order.push_back(key.clone());
            let _previous = guard.entries.insert(key, statements);
            return;
        }
        while guard.entries.len() >= MAX_PRIOR_CACHE_ENTRIES {
            let Some(oldest) = guard.order.pop_front() else {
                break;
            };
            let _evicted = guard.entries.remove(&oldest);
        }
        guard.order.push_back(key.clone());
        let _previous = guard.entries.insert(key, statements);
    }
}

#[derive(Clone)]
pub struct DartFundamentalsClient {
    client: Arc<SourceHttpClient>,
    api_key: Option<Arc<SecretValue>>,
    corp_map: Arc<DartCorpCodeMap>,
    prior_cache: Arc<DartPriorStatementsCache>,
    diagnostics: Option<Arc<dyn DiagnosticsSink>>,
}

impl fmt::Debug for DartFundamentalsClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DartFundamentalsClient")
            .field("configured", &self.api_key.is_some())
            .field("corp_map_len", &self.corp_map.len())
            .finish_non_exhaustive()
    }
}

impl DartFundamentalsClient {
    #[must_use]
    pub fn new(
        client: Arc<SourceHttpClient>,
        api_key: Option<Arc<SecretValue>>,
        corp_map: Arc<DartCorpCodeMap>,
    ) -> Self {
        Self {
            client,
            api_key,
            corp_map,
            prior_cache: Arc::new(DartPriorStatementsCache::default()),
            diagnostics: None,
        }
    }

    #[must_use]
    pub fn with_prior_cache(mut self, prior_cache: Arc<DartPriorStatementsCache>) -> Self {
        self.prior_cache = prior_cache;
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

    async fn recall_prior(&self, key: &PriorStatementKey) -> Option<Vec<FinancialStatement>> {
        self.prior_cache.recall(key).await
    }

    async fn remember_prior(&self, key: PriorStatementKey, statements: Vec<FinancialStatement>) {
        self.prior_cache.remember(key, statements).await;
    }

    pub async fn fetch_statements_with_scope(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
        scope: DartStatementScope,
    ) -> Result<DataAvailability<Vec<FinancialStatement>>, InformationError> {
        let Some(secret) = self.api_key.as_deref() else {
            return Ok(DataAvailability::NotConfigured);
        };
        let Some(corp_code) = self.corp_map.corp_code_for_symbol(symbol) else {
            return Ok(DataAvailability::NoData);
        };
        let Some(report_code) = DartReportCode::from_period_end(period_end) else {
            return Ok(DataAvailability::NoData);
        };
        let lookup_key = (symbol.clone(), period_end, report_code, scope);
        if let Some(cached) = self.recall_prior(&lookup_key).await {
            return Ok(DataAvailability::Available(cached));
        }
        let url =
            build_dart_fundamentals_url(corp_code, *period_end.year().as_i32(), report_code, scope);
        let cred_copy = SecretValue::new(secret.as_exposed_secret().to_vec());
        let fetch = SourceFetch::new(HttpDataSource::DartFundamentals, &url)
            .with_credential(SourceCredential::new(CredentialSource::Dart, cred_copy));
        let outcome =
            self.client.fetch(&fetch).await.map_err(|error| {
                http_error_to_information(HttpDataSource::DartFundamentals, error)
            })?;
        let payload = match outcome {
            SourceFetchOutcome::Modified(data) => data,
            SourceFetchOutcome::NotModified => return Ok(DataAvailability::NoData),
            SourceFetchOutcome::HttpFailure { status, .. } => {
                return Err(http_status_to_error(
                    HttpDataSource::DartFundamentals,
                    status,
                ));
            }
        };
        let parsed = parse_dart_financial_response_with_diagnostics(
            symbol,
            period_end,
            Some(report_code),
            payload.body(),
            self.diagnostics_sink(),
        )?;
        if let Some(prior) = parsed.prior {
            let prior_key = (symbol.clone(), prior.period_end, report_code, scope);
            self.remember_prior(prior_key, prior.statements).await;
        }
        Ok(parsed.current)
    }

    pub async fn fetch_share_count(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> Result<DataAvailability<FinancialFact>, InformationError> {
        let Some(corp_code) = self.corp_map.direct_corp_code_for_symbol(symbol) else {
            return Ok(self.unconfigured_or(DataAvailability::NoData));
        };
        self.fetch_share_count_on_basis(corp_code, period_end, ShareCountBasis::CommonShares)
            .await
    }

    pub async fn fetch_issuer_share_count(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> Result<DataAvailability<FinancialFact>, InformationError> {
        if let Some(corp_code) = self.corp_map.direct_corp_code_for_symbol(symbol) {
            return self
                .fetch_share_count_on_basis(corp_code, period_end, ShareCountBasis::CommonShares)
                .await;
        }
        let Some(corp_code) = self.corp_map.corp_code_for_symbol(symbol) else {
            return Ok(self.unconfigured_or(DataAvailability::NoData));
        };
        self.fetch_share_count_on_basis(corp_code, period_end, ShareCountBasis::EveryShareClass)
            .await
    }

    fn unconfigured_or(
        &self,
        otherwise: DataAvailability<FinancialFact>,
    ) -> DataAvailability<FinancialFact> {
        match self.api_key {
            Some(_) => otherwise,
            None => DataAvailability::NotConfigured,
        }
    }

    async fn fetch_share_count_on_basis(
        &self,
        corp_code: &DartCorpCode,
        period_end: CalendarDate,
        basis: ShareCountBasis,
    ) -> Result<DataAvailability<FinancialFact>, InformationError> {
        let Some(secret) = self.api_key.as_deref() else {
            return Ok(DataAvailability::NotConfigured);
        };
        let Some(report_code) = DartReportCode::from_period_end(period_end) else {
            return Ok(DataAvailability::NoData);
        };
        let url = build_dart_share_count_url(corp_code, *period_end.year().as_i32(), report_code);
        let cred_copy = SecretValue::new(secret.as_exposed_secret().to_vec());
        let fetch = SourceFetch::new(HttpDataSource::DartFundamentals, &url)
            .with_credential(SourceCredential::new(CredentialSource::Dart, cred_copy));
        let outcome =
            self.client.fetch(&fetch).await.map_err(|error| {
                http_error_to_information(HttpDataSource::DartFundamentals, error)
            })?;
        match outcome {
            SourceFetchOutcome::Modified(data) => parse_dart_share_count_on_basis(
                period_end,
                data.body(),
                basis,
                self.diagnostics_sink(),
            ),
            SourceFetchOutcome::NotModified => Ok(DataAvailability::NoData),
            SourceFetchOutcome::HttpFailure { status, .. } => Err(http_status_to_error(
                HttpDataSource::DartFundamentals,
                status,
            )),
        }
    }
}

impl Fundamentals for DartFundamentalsClient {
    async fn statements(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> Result<DataAvailability<Vec<FinancialStatement>>, InformationError> {
        match self
            .fetch_statements_with_scope(symbol, period_end, DartStatementScope::Consolidated)
            .await?
        {
            DataAvailability::Available(stmts) => Ok(DataAvailability::Available(stmts)),
            DataAvailability::NotConfigured => Ok(DataAvailability::NotConfigured),
            DataAvailability::NoData => {
                if self.corp_map.corp_code_for_symbol(symbol).is_none()
                    || DartReportCode::from_period_end(period_end).is_none()
                {
                    return Ok(DataAvailability::NoData);
                }
                self.fetch_statements_with_scope(symbol, period_end, DartStatementScope::Separate)
                    .await
            }
        }
    }

    async fn share_count(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> Result<DataAvailability<FinancialFact>, InformationError> {
        self.fetch_share_count(symbol, period_end).await
    }
}

#[cfg(test)]
mod prior_cache_tests {
    use super::{
        DartPriorStatementsCache, DartReportCode, DartStatementScope, MAX_PRIOR_CACHE_ENTRIES,
    };
    use application::{
        FinancialFact, FinancialLine, FinancialSource, FinancialStatement, FinancialUnit,
        MetricValue,
    };
    use domain::{
        Amount, AmountInput, CalendarDate, CalendarYear, Currency, DayNumber, MonthNumber, Symbol,
        UntrustedText,
    };

    fn date(year: i32) -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(year),
            MonthNumber::new(12),
            DayNumber::new(31),
        )
        .expect("날짜")
    }

    fn statement(symbol: &Symbol, period_end: CalendarDate) -> Vec<FinancialStatement> {
        let fact = FinancialFact::new(
            MetricValue::new(Amount::parse(&AmountInput::new("100")).expect("금액")),
            FinancialUnit::Currency(Currency::Krw),
            period_end,
            FinancialSource::Dart,
        );
        let line = FinancialLine::new(UntrustedText::try_new("IS: 매출액").expect("계정"), fact);
        vec![FinancialStatement::new(
            symbol.clone(),
            period_end,
            vec![line],
        )]
    }

    #[test]
    fn prior_cache_evicts_oldest_entry_above_capacity_and_clears() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("런타임");
        let cache = DartPriorStatementsCache::new();
        let period = date(2024_i32);
        let first_symbol = Symbol::try_new("000000").expect("첫 종목");
        let last_symbol =
            Symbol::try_new(&format!("{MAX_PRIOR_CACHE_ENTRIES:06}")).expect("마지막 종목");
        rt.block_on(async {
            for idx in 0_usize..=MAX_PRIOR_CACHE_ENTRIES {
                let symbol = Symbol::try_new(&format!("{idx:06}")).expect("종목");
                let key = (
                    symbol.clone(),
                    period,
                    DartReportCode::Annual,
                    DartStatementScope::Consolidated,
                );
                cache.remember(key, statement(&symbol, period)).await;
            }
            let first_key = (
                first_symbol,
                period,
                DartReportCode::Annual,
                DartStatementScope::Consolidated,
            );
            let last_key = (
                last_symbol,
                period,
                DartReportCode::Annual,
                DartStatementScope::Consolidated,
            );
            assert!(cache.recall(&first_key).await.is_none());
            assert!(cache.recall(&last_key).await.is_some());
            cache.clear().await;
            assert!(cache.recall(&last_key).await.is_none());
        });
    }
}

#[cfg(test)]
mod prior_sign_tests {
    use application::{DataAvailability, FinancialStatement, FinancialUnit};
    use domain::{
        Amount, AmountInput, CalendarDate, CalendarYear, Currency, DayNumber, FinancialsExtraction,
        MonthNumber, Symbol, UntrustedText, extract_annual_financials_or_zero_cash,
    };

    use super::{DartReportCode, parse_dart_financial_response};

    fn amt(raw: &str) -> Amount {
        Amount::parse(&AmountInput::new(raw)).expect("금액")
    }

    fn date(year: i32) -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(year),
            MonthNumber::new(12),
            DayNumber::new(31),
        )
        .expect("날짜")
    }

    fn extract_krw(statements: &[FinancialStatement]) -> domain::AnnualFinancials {
        let lines: Vec<(UntrustedText, Amount)> = statements
            .iter()
            .flat_map(FinancialStatement::lines)
            .filter(|line| line.fact().unit() == FinancialUnit::Currency(Currency::Krw))
            .map(|line| (line.label().clone(), *line.fact().value().amount()))
            .collect();
        let FinancialsExtraction::Complete(found) = extract_annual_financials_or_zero_cash(&lines)
        else {
            panic!("연간 재무 추출 기대");
        };
        found
    }

    #[test]
    fn prior_profit_is_not_negated_when_current_year_row_is_named_loss() {
        let body = r#"{
            "status": "000",
            "list": [
                {"sj_div": "BS", "account_nm": "자산총계", "thstrm_amount": "900", "frmtrm_amount": "850", "currency": "KRW"},
                {"sj_div": "BS", "account_nm": "자본총계", "thstrm_amount": "500", "frmtrm_amount": "480", "currency": "KRW"},
                {"sj_div": "BS", "account_nm": "현금및현금성자산", "thstrm_amount": "100", "frmtrm_amount": "90", "currency": "KRW"},
                {"sj_div": "IS", "account_nm": "매출액", "thstrm_amount": "1000", "frmtrm_amount": "950", "currency": "KRW"},
                {"sj_div": "IS", "account_nm": "영업손실", "thstrm_amount": "-100", "frmtrm_amount": "50", "currency": "KRW"},
                {"sj_div": "IS", "account_nm": "당기순손실", "thstrm_amount": "-80", "frmtrm_amount": "40", "currency": "KRW"},
                {"sj_div": "CF", "account_nm": "영업활동현금흐름", "thstrm_amount": "-20", "frmtrm_amount": "60", "currency": "KRW"}
            ]
        }"#;
        let symbol = Symbol::try_new("005930").expect("종목");
        let parsed = parse_dart_financial_response(
            &symbol,
            date(2025_i32),
            Some(DartReportCode::Annual),
            body.as_bytes(),
        )
        .expect("파싱");
        let DataAvailability::Available(current_stmts) = parsed.current else {
            panic!("당기 재무 기대");
        };
        let prior = parsed.prior.expect("전기 재무 기대");
        let current_fin = extract_krw(&current_stmts);
        let prior_fin = extract_krw(&prior.statements);

        assert_eq!(current_fin.operating_income, amt("-100"));
        assert_eq!(current_fin.net_income, amt("-80"));
        assert_eq!(prior_fin.operating_income, amt("50"));
        assert_eq!(prior_fin.net_income, amt("40"));
    }

    #[test]
    fn signed_income_section_keeps_positive_profit_even_on_loss_label_and_unsigned_prior_is_preserved()
     {
        let signed_mixed = r#"{
            "status": "000",
            "list": [
                {"sj_div": "BS", "account_nm": "자산총계", "thstrm_amount": "900", "frmtrm_amount": "850", "currency": "KRW"},
                {"sj_div": "BS", "account_nm": "자본총계", "thstrm_amount": "500", "frmtrm_amount": "480", "currency": "KRW"},
                {"sj_div": "BS", "account_nm": "현금및현금성자산", "thstrm_amount": "100", "frmtrm_amount": "90", "currency": "KRW"},
                {"sj_div": "IS", "account_nm": "매출액", "thstrm_amount": "1000", "frmtrm_amount": "950", "currency": "KRW"},
                {"sj_div": "IS", "account_nm": "영업손실", "thstrm_amount": "-100", "frmtrm_amount": "50", "currency": "KRW"},
                {"sj_div": "IS", "account_nm": "당기순손실", "thstrm_amount": "25", "frmtrm_amount": "40", "currency": "KRW"},
                {"sj_div": "CF", "account_nm": "영업활동현금흐름", "thstrm_amount": "30", "frmtrm_amount": "60", "currency": "KRW"}
            ]
        }"#;
        let symbol = Symbol::try_new("005930").expect("종목");
        let parsed = parse_dart_financial_response(
            &symbol,
            date(2025_i32),
            Some(DartReportCode::Annual),
            signed_mixed.as_bytes(),
        )
        .expect("파싱");
        let DataAvailability::Available(current_stmts) = parsed.current else {
            panic!("당기 재무 기대");
        };
        let current_fin = extract_krw(&current_stmts);
        assert_eq!(current_fin.operating_income, amt("-100"));
        assert_eq!(current_fin.net_income, amt("25"));
    }
}
