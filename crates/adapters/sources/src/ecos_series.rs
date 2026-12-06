use application::{InformationError, ResponseMismatch};
use domain::{Amount, AmountInput, CalendarDate, CalendarYear, DayNumber, MonthNumber};
use serde::Deserialize;

fn schema_error() -> InformationError {
    InformationError::InvalidResponse(ResponseMismatch::Schema)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EcosSeriesSpec {
    BaseRate722Y001,
    Ktb3Y817Y002,
    Ktb10Y817Y002,
    UsdKrw731Y001Daily,
    Cpi901Y009Monthly,
    ExportValue403Y001Monthly,
}

impl EcosSeriesSpec {
    #[must_use]
    pub const fn stat_code(self) -> &'static str {
        match self {
            Self::BaseRate722Y001 => "722Y001",
            Self::Ktb3Y817Y002 | Self::Ktb10Y817Y002 => "817Y002",
            Self::UsdKrw731Y001Daily => "731Y001",
            Self::Cpi901Y009Monthly => "901Y009",
            Self::ExportValue403Y001Monthly => "403Y001",
        }
    }

    #[must_use]
    pub const fn expected_cycle(self) -> &'static str {
        match self {
            Self::BaseRate722Y001
            | Self::Ktb3Y817Y002
            | Self::Ktb10Y817Y002
            | Self::UsdKrw731Y001Daily => "D",
            Self::Cpi901Y009Monthly | Self::ExportValue403Y001Monthly => "M",
        }
    }

    #[must_use]
    pub const fn item_code(self) -> &'static str {
        match self {
            Self::BaseRate722Y001 => "0101000",
            Self::Ktb3Y817Y002 => "010200000",
            Self::Ktb10Y817Y002 => "010210000",
            Self::UsdKrw731Y001Daily => "0000001",
            Self::Cpi901Y009Monthly => "0",
            Self::ExportValue403Y001Monthly => "*AA",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EcosObservation {
    pub spec: EcosSeriesSpec,
    pub as_of: CalendarDate,
    pub value: Amount,
    pub unit_name: String,
}

#[must_use]
pub fn build_ecos_statistic_url(
    api_key: &str,
    spec: EcosSeriesSpec,
    start_period: &str,
    end_period: &str,
) -> String {
    format!(
        "https://ecos.bok.or.kr/api/StatisticSearch/{api_key}/json/kr/1/300/{}/{}/{start_period}/{end_period}/{}",
        spec.stat_code(),
        spec.expected_cycle(),
        spec.item_code(),
    )
}

#[must_use]
pub fn redact_ecos_path_key(raw_url: &str) -> String {
    let marker = "/StatisticSearch/";
    let Some((prefix, rest)) = raw_url.split_once(marker) else {
        return raw_url.to_owned();
    };
    match rest.split_once('/') {
        Some((_secret_segment, tail)) => format!("{prefix}{marker}<REDACTED>/{tail}"),
        None => format!("{prefix}{marker}<REDACTED>"),
    }
}

#[derive(Deserialize)]
struct WireEcosEnvelope {
    #[serde(rename = "StatisticSearch")]
    statistic_search: Option<WireEcosBody>,
}

#[derive(Deserialize)]
struct WireEcosBody {
    #[serde(default)]
    row: Vec<WireEcosRow>,
}

#[derive(Deserialize)]
struct WireEcosRow {
    #[serde(rename = "CYCLE", default)]
    cycle: String,
    #[serde(rename = "TIME", default)]
    time: String,
    #[serde(rename = "DATA_VALUE", default)]
    data_value: String,
    #[serde(rename = "UNIT_NAME", default)]
    unit_name: String,
}

fn parse_ecos_period_date(raw_time: &str, cycle: &str) -> Option<CalendarDate> {
    let trimmed = raw_time.trim();
    if cycle == "D" && trimmed.len() == 8 {
        let yr = trimmed.get(0..4)?.parse::<i32>().ok()?;
        let mo = trimmed.get(4..6)?.parse::<u8>().ok()?;
        let dy = trimmed.get(6..8)?.parse::<u8>().ok()?;
        CalendarDate::from_parts(
            CalendarYear::new(yr),
            MonthNumber::new(mo),
            DayNumber::new(dy),
        )
        .ok()
    } else if cycle == "M" && trimmed.len() == 6 {
        let yr = trimmed.get(0..4)?.parse::<i32>().ok()?;
        let mo = trimmed.get(4..6)?.parse::<u8>().ok()?;
        CalendarDate::from_parts(
            CalendarYear::new(yr),
            MonthNumber::new(mo),
            DayNumber::new(1),
        )
        .ok()
    } else {
        None
    }
}

fn parse_ecos_amount(raw: &str) -> Result<Option<Amount>, InformationError> {
    let compact: String = raw
        .trim()
        .chars()
        .filter(|ch| *ch != ',' && !ch.is_ascii_whitespace())
        .collect();
    if compact.is_empty() || compact == "-" {
        return Ok(None);
    }
    Amount::parse(&AmountInput::new(&compact))
        .map(Some)
        .map_err(|_err| schema_error())
}

fn verify_cpi_unit(
    spec: EcosSeriesSpec,
    reference_unit: &mut Option<String>,
    unit_trimmed: &str,
) -> Result<(), InformationError> {
    if spec != EcosSeriesSpec::Cpi901Y009Monthly {
        return Ok(());
    }
    match reference_unit.as_deref() {
        Some(prev_unit) if prev_unit != unit_trimmed => Err(schema_error()),
        Some(_) => Ok(()),
        None => {
            *reference_unit = Some(unit_trimmed.to_owned());
            Ok(())
        }
    }
}

pub fn parse_ecos_observations_json(
    body: &[u8],
    spec: EcosSeriesSpec,
) -> Result<Vec<EcosObservation>, InformationError> {
    let parsed: WireEcosEnvelope = serde_json::from_slice(body).map_err(|_err| schema_error())?;
    let Some(search_body) = parsed.statistic_search else {
        return Ok(Vec::new());
    };
    let expected_cycle = spec.expected_cycle();
    let mut reference_unit: Option<String> = None;
    let mut out = Vec::new();
    for row in search_body.row {
        let cycle_norm = row.cycle.trim();
        if !cycle_norm.is_empty() && cycle_norm != expected_cycle {
            return Err(schema_error());
        }
        let unit_trimmed = row.unit_name.trim().to_owned();
        verify_cpi_unit(spec, &mut reference_unit, &unit_trimmed)?;
        let Some(amount) = parse_ecos_amount(&row.data_value)? else {
            continue;
        };
        let as_of = parse_ecos_period_date(&row.time, expected_cycle).ok_or_else(schema_error)?;
        out.push(EcosObservation {
            spec,
            as_of,
            value: amount,
            unit_name: unit_trimmed,
        });
    }
    out.sort_by_key(|item| item.as_of);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{
        EcosSeriesSpec, build_ecos_statistic_url, parse_ecos_observations_json,
        redact_ecos_path_key,
    };

    #[test]
    fn ecos_url_redactor_scrubs_api_key_segment_without_touching_stat_codes() {
        let raw = build_ecos_statistic_url(
            "MY_SUPER_SECRET_ECOS_KEY",
            EcosSeriesSpec::UsdKrw731Y001Daily,
            "20260101",
            "20260331",
        );
        let scrubbed = redact_ecos_path_key(&raw);
        assert!(!scrubbed.contains("MY_SUPER_SECRET_ECOS_KEY"));
        assert!(scrubbed.contains("/StatisticSearch/<REDACTED>/json/kr/1/300/731Y001/D/"));
    }

    #[test]
    fn ecos_parser_rejects_mixed_cpi_base_years_and_wrong_fx_cycle() {
        let mixed_cpi = br#"{
            "StatisticSearch": {
                "row": [
                    {"CYCLE":"M","TIME":"202512","DATA_VALUE":"114.20","UNIT_NAME":"2020=100"},
                    {"CYCLE":"M","TIME":"202601","DATA_VALUE":"100.40","UNIT_NAME":"2025=100"}
                ]
            }
        }"#;
        assert_eq!(
            parse_ecos_observations_json(mixed_cpi, EcosSeriesSpec::Cpi901Y009Monthly),
            Err(super::schema_error())
        );

        let monthly_fx = r#"{
            "StatisticSearch": {
                "row": [
                    {"CYCLE":"M","TIME":"202601","DATA_VALUE":"1430.5","UNIT_NAME":"원"}
                ]
            }
        }"#;
        assert_eq!(
            parse_ecos_observations_json(monthly_fx.as_bytes(), EcosSeriesSpec::UsdKrw731Y001Daily,),
            Err(super::schema_error())
        );

        let clean_fx = r#"{
            "StatisticSearch": {
                "row": [
                    {"CYCLE":"D","TIME":"20260302","DATA_VALUE":"1,442.50","UNIT_NAME":"원"}
                ]
            }
        }"#;
        let obs =
            parse_ecos_observations_json(clean_fx.as_bytes(), EcosSeriesSpec::UsdKrw731Y001Daily)
                .expect("ok");
        assert_eq!(obs.len(), 1);
    }
}
