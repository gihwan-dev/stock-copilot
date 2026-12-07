use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use application::{
    CallResult, Clock, DataAvailability, DiagnosticEvent, DiagnosticText, DiagnosticsSink,
    HttpStatusCode, InformationError, KeyCheckOutcome, MacroFact, MacroObservation, MacroSeries,
    MacroSeriesId, MacroSource, MacroUnit, MetricValue, ResetTime, ResponseMismatch, SecretValue,
    SourceCall,
};
use domain::{
    Amount, AmountInput, CalendarDate, CalendarYear, DataSource, DayNumber, MonthNumber,
    Nanosecond, SpanSeconds, TimeSpan, Timestamp,
};
use reqwest::Client;
use reqwest::Url;
use reqwest::header::USER_AGENT;
use serde::Deserialize;
use tokio::sync::Mutex;

use crate::endpoint::wire_url;
use crate::headers::STANDARD_USER_AGENT;
use crate::http::{configured_client, read_bounded_body, transport_failure};
use crate::{SourceEndpoint, SourceHttpError, SourceWait, kst_date};

const ECOS_HOST: &str = "ecos.bok.or.kr";
const ECOS_MIN_INTERVAL: Duration = Duration::from_secs(1);
const ECOS_MAX_ROWS: u16 = 1_000_u16;
const ECOS_PROBE_ROWS: u16 = 5_u16;
const ECOS_PROBE_LOOKBACK_DAYS: u64 = 14_u64;
const DAY_SECONDS: u64 = 86_400_u64;
const STATISTIC_SEARCH_PREFIX: &str = "/StatisticSearch/";
const REDACTED_SEGMENT: &str = "<REDACTED>";

fn schema_error() -> InformationError {
    InformationError::InvalidResponse(ResponseMismatch::Schema)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EcosCycle {
    Daily,
    Monthly,
}

impl EcosCycle {
    #[must_use]
    pub const fn as_code(self) -> &'static str {
        match self {
            Self::Daily => "D",
            Self::Monthly => "M",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EcosSeries {
    BokBaseRate,
    KrBond3Y,
    KrBond10Y,
    UsdKrw,
    KrExportIndex,
    KrCpiHeadline,
}

impl EcosSeries {
    pub const ALL: [Self; 6] = [
        Self::BokBaseRate,
        Self::KrBond3Y,
        Self::KrBond10Y,
        Self::UsdKrw,
        Self::KrExportIndex,
        Self::KrCpiHeadline,
    ];

    #[must_use]
    pub const fn series_id(self) -> &'static str {
        match self {
            Self::BokBaseRate => "ECOS_722Y001_0101000",
            Self::KrBond3Y => "ECOS_817Y002_01020000",
            Self::KrBond10Y => "ECOS_817Y002_01021000",
            Self::UsdKrw => "ECOS_731Y001_0000001",
            Self::KrExportIndex => "ECOS_403Y001_T",
            Self::KrCpiHeadline => "ECOS_901Y009_0",
        }
    }

    #[must_use]
    pub const fn stat_code(self) -> &'static str {
        match self {
            Self::BokBaseRate => "722Y001",
            Self::KrBond3Y | Self::KrBond10Y => "817Y002",
            Self::UsdKrw => "731Y001",
            Self::KrExportIndex => "403Y001",
            Self::KrCpiHeadline => "901Y009",
        }
    }

    #[must_use]
    pub const fn item_code(self) -> &'static str {
        match self {
            Self::BokBaseRate => "0101000",
            Self::KrBond3Y => "01020000",
            Self::KrBond10Y => "01021000",
            Self::UsdKrw => "0000001",
            Self::KrExportIndex => "T",
            Self::KrCpiHeadline => "0",
        }
    }

    #[must_use]
    pub const fn cycle(self) -> EcosCycle {
        match self {
            Self::BokBaseRate | Self::KrBond3Y | Self::KrBond10Y | Self::UsdKrw => EcosCycle::Daily,
            Self::KrExportIndex | Self::KrCpiHeadline => EcosCycle::Monthly,
        }
    }

    #[must_use]
    pub const fn unit(self) -> MacroUnit {
        match self {
            Self::BokBaseRate | Self::KrBond3Y | Self::KrBond10Y => MacroUnit::Percent,
            Self::UsdKrw => MacroUnit::KrwPerUsd,
            Self::KrExportIndex | Self::KrCpiHeadline => MacroUnit::IndexPoints,
        }
    }

    #[must_use]
    pub fn from_series(series: &MacroSeriesId) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|item| item.series_id() == series.as_str())
    }
}

fn validate_ecos_key(secret: &SecretValue) -> Result<&str, SourceHttpError> {
    let bytes = secret.as_exposed_secret();
    if bytes.is_empty() || bytes.len() > 256 {
        return Err(SourceHttpError::InvalidCredential);
    }
    let text = std::str::from_utf8(bytes).map_err(|_err| SourceHttpError::InvalidCredential)?;
    let safe = text
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"-._~".contains(&byte));
    if !safe {
        return Err(SourceHttpError::InvalidCredential);
    }
    Ok(text)
}

fn format_ecos_date(date: CalendarDate, cycle: EcosCycle) -> String {
    match cycle {
        EcosCycle::Daily => format!(
            "{:04}{:02}{:02}",
            *date.year().as_i32(),
            *date.month().as_u8(),
            *date.day().as_u8()
        ),
        EcosCycle::Monthly => format!("{:04}{:02}", *date.year().as_i32(), *date.month().as_u8()),
    }
}

pub fn build_ecos_statistic_url(
    series: EcosSeries,
    secret: &SecretValue,
    from: CalendarDate,
    through: CalendarDate,
    row_limit: u16,
) -> Result<String, SourceHttpError> {
    let key = validate_ecos_key(secret)?;
    let limit = row_limit.max(1_u16);
    let cycle = series.cycle();
    Ok(format!(
        "https://{ECOS_HOST}/api/StatisticSearch/{key}/json/kr/1/{limit}/{}/{}/{}/{}/{}",
        series.stat_code(),
        cycle.as_code(),
        format_ecos_date(from, cycle),
        format_ecos_date(through, cycle),
        series.item_code(),
    ))
}

#[must_use]
pub fn redact_ecos_url(raw: &str) -> String {
    let Some(start) = raw.find(STATISTIC_SEARCH_PREFIX) else {
        return raw.to_owned();
    };
    let key_start = start.saturating_add(STATISTIC_SEARCH_PREFIX.len());
    let Some(prefix) = raw.get(..key_start) else {
        return raw.to_owned();
    };
    let Some(after) = raw.get(key_start..) else {
        return raw.to_owned();
    };
    match after.find('/') {
        Some(slash) => {
            let tail = after.get(slash..).unwrap_or("");
            format!("{prefix}{REDACTED_SEGMENT}{tail}")
        }
        None => format!("{prefix}{REDACTED_SEGMENT}"),
    }
}

#[derive(Deserialize)]
struct WireEcosResponse {
    #[serde(rename = "StatisticSearch")]
    statistic_search: Option<WireEcosSearch>,
    #[serde(rename = "RESULT")]
    result: Option<WireEcosResult>,
}

#[derive(Deserialize)]
struct WireEcosSearch {
    #[serde(default)]
    row: Vec<WireEcosRow>,
}

#[derive(Deserialize)]
struct WireEcosRow {
    #[serde(rename = "TIME", default)]
    time: String,
    #[serde(rename = "DATA_VALUE", default)]
    data_value: String,
}

#[derive(Deserialize)]
struct WireEcosResult {
    #[serde(rename = "CODE", default)]
    code: String,
}

fn parse_ecos_time(raw: &str, cycle: EcosCycle) -> Option<CalendarDate> {
    let digits = raw.trim();
    match cycle {
        EcosCycle::Daily => {
            if digits.len() != 8 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            let year = digits.get(0..4)?.parse::<i32>().ok()?;
            let month = digits.get(4..6)?.parse::<u8>().ok()?;
            let day = digits.get(6..8)?.parse::<u8>().ok()?;
            CalendarDate::from_parts(
                CalendarYear::new(year),
                MonthNumber::new(month),
                DayNumber::new(day),
            )
            .ok()
        }
        EcosCycle::Monthly => {
            if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            let year = digits.get(0..4)?.parse::<i32>().ok()?;
            let month = digits.get(4..6)?.parse::<u8>().ok()?;
            month_end_date(CalendarYear::new(year), MonthNumber::new(month))
        }
    }
}

fn month_end_date(year: CalendarYear, month: MonthNumber) -> Option<CalendarDate> {
    for day in [31_u8, 30_u8, 29_u8, 28_u8] {
        if let Ok(valid) = CalendarDate::from_parts(year, month, DayNumber::new(day)) {
            return Some(valid);
        }
    }
    None
}

fn parse_ecos_value(raw: &str) -> Result<Option<Amount>, InformationError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "-" || trimmed == "." || trimmed.eq_ignore_ascii_case("N/A")
    {
        return Ok(None);
    }
    let compact: String = trimmed
        .chars()
        .filter(|ch| *ch != ',' && !ch.is_ascii_whitespace())
        .collect();
    if compact.is_empty() {
        return Ok(None);
    }
    Amount::parse(&AmountInput::new(&compact))
        .map(Some)
        .map_err(|_err| schema_error())
}

fn map_ecos_result_code(code: &str) -> Result<DataAvailability<()>, InformationError> {
    match code.trim() {
        "INFO-200" => Ok(DataAvailability::NoData),
        "INFO-100" => Err(InformationError::InvalidResponse(
            ResponseMismatch::Validation,
        )),
        "ERROR-500" | "ERROR-600" | "ERROR-601" => {
            Err(InformationError::Unavailable(ResetTime::NotProvided))
        }
        _ => Err(schema_error()),
    }
}

fn within(date: CalendarDate, from: CalendarDate, through: CalendarDate) -> bool {
    from <= date && date <= through
}

pub fn parse_ecos_statistic_search_json(
    body: &[u8],
    series: EcosSeries,
    from: CalendarDate,
    through: CalendarDate,
) -> Result<DataAvailability<Vec<MacroObservation>>, InformationError> {
    let parsed: WireEcosResponse = serde_json::from_slice(body).map_err(|_err| schema_error())?;
    if let Some(result) = parsed.result {
        match map_ecos_result_code(&result.code)? {
            DataAvailability::NoData => return Ok(DataAvailability::NoData),
            DataAvailability::NotConfigured => return Ok(DataAvailability::NotConfigured),
            DataAvailability::Available(()) => {}
        }
    }
    let Some(search) = parsed.statistic_search else {
        return Err(schema_error());
    };
    let id = MacroSeriesId::try_new(series.series_id()).map_err(|_err| schema_error())?;
    let mut observations = Vec::new();
    for row in search.row {
        let date = parse_ecos_time(&row.time, series.cycle()).ok_or_else(schema_error)?;
        if !within(date, from, through) {
            continue;
        }
        let Some(amount) = parse_ecos_value(&row.data_value)? else {
            continue;
        };
        observations.push(MacroObservation::new(
            id.clone(),
            MacroFact::new(
                MetricValue::new(amount),
                series.unit(),
                date,
                MacroSource::BokEcos,
            ),
        ));
    }
    observations.sort_by_key(|observation| observation.fact().as_of());
    observations.dedup_by_key(|observation| observation.fact().as_of());
    if observations.is_empty() {
        Ok(DataAvailability::NoData)
    } else {
        Ok(DataAvailability::Available(observations))
    }
}

fn ecos_probe_body_outcome(body: &[u8]) -> KeyCheckOutcome {
    let Ok(parsed) = serde_json::from_slice::<WireEcosResponse>(body) else {
        return KeyCheckOutcome::ServiceTrouble;
    };
    if let Some(result) = parsed.result {
        return match result.code.trim() {
            "INFO-200" => KeyCheckOutcome::Confirmed,
            "INFO-100" => KeyCheckOutcome::KeyRejected,
            _ => KeyCheckOutcome::ServiceTrouble,
        };
    }
    match parsed.statistic_search {
        Some(_) => KeyCheckOutcome::Confirmed,
        None => KeyCheckOutcome::ServiceTrouble,
    }
}

fn validate_logical_ecos_url(raw: &str) -> Result<Url, SourceHttpError> {
    let parsed = Url::parse(raw).map_err(|_err| SourceHttpError::DisallowedUrl)?;
    let host_ok = parsed
        .host_str()
        .is_some_and(|host| host.eq_ignore_ascii_case(ECOS_HOST));
    if parsed.scheme() != "https" || !host_ok || parsed.fragment().is_some() {
        return Err(SourceHttpError::DisallowedUrl);
    }
    Ok(parsed)
}

#[derive(Clone)]
pub struct EcosMacroClient {
    client: Client,
    endpoint: SourceEndpoint,
    clock: Arc<dyn Clock>,
    wait: Arc<dyn SourceWait>,
    last_call: Arc<Mutex<Option<Timestamp>>>,
    diagnostics: Option<Arc<dyn DiagnosticsSink>>,
    api_key: Option<Arc<SecretValue>>,
}

impl fmt::Debug for EcosMacroClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EcosMacroClient")
            .field("configured", &self.api_key.is_some())
            .finish_non_exhaustive()
    }
}

enum EcosHttpReply {
    Body(Vec<u8>),
    HttpStatus(u16),
}

impl EcosMacroClient {
    pub fn new(
        endpoint: SourceEndpoint,
        clock: Arc<dyn Clock>,
        wait: Arc<dyn SourceWait>,
        api_key: Option<Arc<SecretValue>>,
    ) -> Result<Self, SourceHttpError> {
        let client = configured_client(endpoint.mode())
            .build()
            .map_err(|_err| SourceHttpError::Configuration)?;
        Ok(Self {
            client,
            endpoint,
            clock,
            wait,
            last_call: Arc::new(Mutex::new(None)),
            diagnostics: None,
            api_key,
        })
    }

    #[must_use]
    pub fn with_diagnostics(mut self, sink: Arc<dyn DiagnosticsSink>) -> Self {
        self.diagnostics = Some(sink);
        self
    }

    fn observe(&self, started: Timestamp, result: CallResult) {
        let Some(sink) = self.diagnostics.as_ref() else {
            return;
        };
        sink.record(&DiagnosticEvent::SourceCall(SourceCall {
            source: DataSource::BankOfKorea,
            host: DiagnosticText::new(ECOS_HOST),
            result,
            duration: started.elapsed_until(self.clock.now()).ok(),
        }));
    }

    async fn pace(&self) {
        let mut guard = self.last_call.lock().await;
        let now = self.clock.now();
        if let Some(previous) = *guard
            && let Ok(elapsed) = previous.elapsed_until(now)
        {
            let elapsed_secs = *elapsed.as_parts().0.as_u64();
            let elapsed_nanos = *elapsed.as_parts().1.as_u32();
            let elapsed_dur = Duration::new(elapsed_secs, elapsed_nanos);
            if elapsed_dur < ECOS_MIN_INTERVAL {
                self.wait
                    .wait(ECOS_MIN_INTERVAL.saturating_sub(elapsed_dur))
                    .await;
            }
        }
        *guard = Some(self.clock.now());
    }

    async fn fetch_raw(&self, logical_url: &str) -> Result<EcosHttpReply, SourceHttpError> {
        let logical = validate_logical_ecos_url(logical_url)?;
        let target = wire_url(self.endpoint, &logical)?;
        self.pace().await;
        let started = self.clock.now();
        let response = match self
            .client
            .get(target)
            .header(USER_AGENT, STANDARD_USER_AGENT)
            .send()
            .await
        {
            Ok(resp) => resp,
            Err(error) => {
                self.observe(started, CallResult::Transport(transport_failure(&error)));
                return Err(SourceHttpError::Transport);
            }
        };
        let status = response.status().as_u16();
        self.observe(started, CallResult::Status(HttpStatusCode::new(status)));
        match status {
            200..=299 => {
                let payload = read_bounded_body(response, status).await?;
                Ok(EcosHttpReply::Body(payload.body().to_vec()))
            }
            300..=399 => Err(SourceHttpError::RedirectBlocked),
            _ => Ok(EcosHttpReply::HttpStatus(status)),
        }
    }
}

const fn ecos_http_error(error: SourceHttpError) -> InformationError {
    match error {
        SourceHttpError::Transport | SourceHttpError::RateLimited => {
            InformationError::Unavailable(ResetTime::NotProvided)
        }
        SourceHttpError::InvalidCredential => {
            InformationError::InvalidResponse(ResponseMismatch::Validation)
        }
        SourceHttpError::InvalidEndpoint
        | SourceHttpError::DisallowedUrl
        | SourceHttpError::InvalidHeader
        | SourceHttpError::MissingContactUserAgent
        | SourceHttpError::Configuration
        | SourceHttpError::RedirectBlocked
        | SourceHttpError::UnexpectedNotModified
        | SourceHttpError::ResponseTooLarge => {
            InformationError::InvalidResponse(ResponseMismatch::Schema)
        }
    }
}

const fn ecos_status_error(status: u16) -> InformationError {
    match status {
        401 | 403 => InformationError::InvalidResponse(ResponseMismatch::Validation),
        429 | 500..=599 => InformationError::Unavailable(ResetTime::NotProvided),
        _ => InformationError::InvalidResponse(ResponseMismatch::Schema),
    }
}

impl MacroSeries for EcosMacroClient {
    async fn daily_values(
        &self,
        series: &MacroSeriesId,
        from: CalendarDate,
        through: CalendarDate,
    ) -> Result<DataAvailability<Vec<MacroObservation>>, InformationError> {
        if through < from {
            return Ok(DataAvailability::NoData);
        }
        let Some(ecos) = EcosSeries::from_series(series) else {
            return Ok(DataAvailability::NoData);
        };
        let Some(secret) = self.api_key.as_deref() else {
            return Ok(DataAvailability::NotConfigured);
        };
        let url = build_ecos_statistic_url(ecos, secret, from, through, ECOS_MAX_ROWS)
            .map_err(ecos_http_error)?;
        match self.fetch_raw(&url).await.map_err(ecos_http_error)? {
            EcosHttpReply::Body(body) => {
                parse_ecos_statistic_search_json(&body, ecos, from, through)
            }
            EcosHttpReply::HttpStatus(status) => Err(ecos_status_error(status)),
        }
    }
}

const fn probe_http_error(error: SourceHttpError) -> KeyCheckOutcome {
    match error {
        SourceHttpError::Transport => KeyCheckOutcome::Unreachable,
        SourceHttpError::RateLimited => KeyCheckOutcome::RateLimited,
        SourceHttpError::InvalidCredential => KeyCheckOutcome::KeyRejected,
        SourceHttpError::InvalidEndpoint
        | SourceHttpError::DisallowedUrl
        | SourceHttpError::InvalidHeader
        | SourceHttpError::MissingContactUserAgent
        | SourceHttpError::Configuration
        | SourceHttpError::RedirectBlocked
        | SourceHttpError::UnexpectedNotModified
        | SourceHttpError::ResponseTooLarge => KeyCheckOutcome::ServiceTrouble,
    }
}

const fn probe_status_outcome(status: u16) -> KeyCheckOutcome {
    match status {
        401 | 403 => KeyCheckOutcome::KeyRejected,
        429 => KeyCheckOutcome::RateLimited,
        _ => KeyCheckOutcome::ServiceTrouble,
    }
}

pub async fn check_ecos_key(
    endpoint: SourceEndpoint,
    clock: Arc<dyn Clock>,
    wait: Arc<dyn SourceWait>,
    diagnostics: Option<Arc<dyn DiagnosticsSink>>,
    key: SecretValue,
) -> KeyCheckOutcome {
    let now = clock.now();
    let Some(today) = kst_date(now) else {
        return KeyCheckOutcome::ServiceTrouble;
    };
    let span = TimeSpan::try_new(
        SpanSeconds::new(ECOS_PROBE_LOOKBACK_DAYS.saturating_mul(DAY_SECONDS)),
        Nanosecond::new(0_u32),
    );
    let from = span
        .ok()
        .and_then(|window| now.checked_sub(window).ok())
        .and_then(kst_date)
        .unwrap_or(today);
    let url =
        match build_ecos_statistic_url(EcosSeries::BokBaseRate, &key, from, today, ECOS_PROBE_ROWS)
        {
            Ok(url) => url,
            Err(error) => return probe_http_error(error),
        };
    let Ok(mut client) = EcosMacroClient::new(endpoint, clock, wait, Some(Arc::new(key))) else {
        return KeyCheckOutcome::ServiceTrouble;
    };
    if let Some(sink) = diagnostics {
        client = client.with_diagnostics(sink);
    }
    match client.fetch_raw(&url).await {
        Ok(EcosHttpReply::Body(body)) => ecos_probe_body_outcome(&body),
        Ok(EcosHttpReply::HttpStatus(status)) => probe_status_outcome(status),
        Err(error) => probe_http_error(error),
    }
}
