use application::{CredentialSource, KeyCheckOutcome, SecretValue};
use serde::Deserialize;

use crate::dart_disclosures::format_yyyymmdd;
use crate::{
    HttpDataSource, SourceCredential, SourceFetch, SourceFetchOutcome, SourceHttpClient,
    SourceHttpError, kst_date,
};

const FRED_PROBE_URL: &str = "https://api.stlouisfed.org/fred/series/observations?series_id=DGS10&sort_order=desc&limit=1&file_type=json";

#[derive(Deserialize)]
struct WireDartStatus {
    status: String,
}

const fn transport_outcome(error: SourceHttpError) -> KeyCheckOutcome {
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

const fn dart_http_outcome(status: u16) -> KeyCheckOutcome {
    match status {
        401 | 403 => KeyCheckOutcome::KeyRejected,
        429 => KeyCheckOutcome::RateLimited,
        _ => KeyCheckOutcome::ServiceTrouble,
    }
}

const fn fred_http_outcome(status: u16) -> KeyCheckOutcome {
    match status {
        400 | 401 | 403 => KeyCheckOutcome::KeyRejected,
        429 => KeyCheckOutcome::RateLimited,
        _ => KeyCheckOutcome::ServiceTrouble,
    }
}

fn dart_status_outcome(body: &[u8]) -> KeyCheckOutcome {
    let Ok(parsed) = serde_json::from_slice::<WireDartStatus>(body) else {
        return KeyCheckOutcome::ServiceTrouble;
    };
    match parsed.status.trim() {
        "000" | "013" => KeyCheckOutcome::Confirmed,
        "010" | "011" => KeyCheckOutcome::KeyRejected,
        "012" => KeyCheckOutcome::IpBlocked,
        "020" => KeyCheckOutcome::QuotaExceeded,
        "901" => KeyCheckOutcome::AccountAction,
        _ => KeyCheckOutcome::ServiceTrouble,
    }
}

pub async fn check_dart_key(client: &SourceHttpClient, key: SecretValue) -> KeyCheckOutcome {
    let Some(today) = kst_date(client.now()) else {
        return KeyCheckOutcome::ServiceTrouble;
    };
    let day = format_yyyymmdd(today);
    let url = format!(
        "https://opendart.fss.or.kr/api/list.json?bgn_de={day}&end_de={day}&page_no=1&page_count=1"
    );
    let fetch = SourceFetch::new(HttpDataSource::DartDisclosureApi, &url)
        .with_credential(SourceCredential::new(CredentialSource::Dart, key));
    match client.fetch(&fetch).await {
        Ok(SourceFetchOutcome::Modified(payload)) => dart_status_outcome(payload.body()),
        Ok(SourceFetchOutcome::NotModified) => KeyCheckOutcome::ServiceTrouble,
        Ok(SourceFetchOutcome::HttpFailure { status, .. }) => dart_http_outcome(status),
        Err(error) => transport_outcome(error),
    }
}

pub async fn check_fred_key(client: &SourceHttpClient, key: SecretValue) -> KeyCheckOutcome {
    let fetch = SourceFetch::new(HttpDataSource::Fred, FRED_PROBE_URL)
        .with_credential(SourceCredential::new(CredentialSource::Fred, key));
    match client.fetch(&fetch).await {
        Ok(SourceFetchOutcome::Modified(_payload)) => KeyCheckOutcome::Confirmed,
        Ok(SourceFetchOutcome::NotModified) => KeyCheckOutcome::ServiceTrouble,
        Ok(SourceFetchOutcome::HttpFailure { status, .. }) => fred_http_outcome(status),
        Err(error) => transport_outcome(error),
    }
}
