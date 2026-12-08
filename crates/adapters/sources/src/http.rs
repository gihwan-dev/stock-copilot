use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use application::{
    CallResult, Clock, ConditionalGet, CredentialSource, DiagnosticEvent, DiagnosticText,
    DiagnosticsSink, HttpStatusCode, InformationError, ResetTime, ResponseMismatch, SecretValue,
    SourceAttemptOutcome, SourceCall, TransportFailure,
};
use opendart_tls::{PinnedClient, PinnedFailure, PinnedHeaders, PinnedResponse, PinnedUrl};
use reqwest::Client;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::header::{HeaderMap, HeaderValue, IF_MODIFIED_SINCE, IF_NONE_MATCH, USER_AGENT};

use crate::endpoint::{EndpointMode, resolve_logical_url, wire_url};
use crate::headers::{SourceHeaderPlan, resolve_headers};
use crate::rate_limiter::{BucketBudget, SourceRateLimiter};
use crate::{
    ConditionalValidators, ContactUserAgent, HttpDataSource, SourceEndpoint, SourceRegistry,
    SourceWait,
};

const MAX_BODY_BYTES: usize = 8_388_608;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceHttpError {
    InvalidEndpoint,
    DisallowedUrl,
    InvalidHeader,
    InvalidCredential,
    MissingContactUserAgent,
    Configuration,
    Transport,
    RedirectBlocked,
    UnexpectedNotModified,
    ResponseTooLarge,
    RateLimited,
}

pub struct SourceCredential {
    source: CredentialSource,
    value: SecretValue,
}

impl fmt::Debug for SourceCredential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SourceCredential")
            .field("source", &self.source)
            .field("value", &"<redacted>")
            .finish()
    }
}

impl SourceCredential {
    #[must_use]
    pub const fn new(source: CredentialSource, value: SecretValue) -> Self {
        Self { source, value }
    }

    #[must_use]
    pub const fn source(&self) -> CredentialSource {
        self.source
    }

    #[must_use]
    pub const fn value(&self) -> &SecretValue {
        &self.value
    }
}

pub struct SourceFetch {
    source: HttpDataSource,
    url: String,
    validators: Option<ConditionalValidators>,
    credential: Option<SourceCredential>,
}

impl fmt::Debug for SourceFetch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SourceFetch")
            .field("source", &self.source)
            .field("has_validators", &self.validators.is_some())
            .field("has_credential", &self.credential.is_some())
            .finish_non_exhaustive()
    }
}

impl SourceFetch {
    #[must_use]
    pub fn new(source: HttpDataSource, url: &str) -> Self {
        Self {
            source,
            url: url.to_owned(),
            validators: None,
            credential: None,
        }
    }

    #[must_use]
    pub fn with_validators(mut self, validators: ConditionalValidators) -> Self {
        self.validators = Some(validators);
        self
    }

    #[must_use]
    pub fn with_credential(mut self, credential: SourceCredential) -> Self {
        self.credential = Some(credential);
        self
    }

    #[must_use]
    pub const fn source(&self) -> HttpDataSource {
        self.source
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct SourcePayload {
    status: u16,
    body: Vec<u8>,
    etag: Option<String>,
    last_modified: Option<String>,
    content_type: Option<String>,
}

impl fmt::Debug for SourcePayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SourcePayload")
            .field("status", &self.status)
            .field("body_len", &self.body.len())
            .field("has_etag", &self.etag.is_some())
            .field("has_last_modified", &self.last_modified.is_some())
            .finish_non_exhaustive()
    }
}

impl SourcePayload {
    #[must_use]
    pub const fn status(&self) -> u16 {
        self.status
    }

    #[must_use]
    pub fn body(&self) -> &[u8] {
        &self.body
    }

    #[must_use]
    pub fn etag(&self) -> Option<&str> {
        self.etag.as_deref()
    }

    #[must_use]
    pub fn last_modified(&self) -> Option<&str> {
        self.last_modified.as_deref()
    }

    #[must_use]
    pub fn content_type(&self) -> Option<&str> {
        self.content_type.as_deref()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceFetchOutcome {
    Modified(SourcePayload),
    NotModified,
    HttpFailure {
        status: u16,
        retry_after_seconds: Option<u64>,
    },
}

#[derive(Debug)]
struct LoopbackResolver;

impl Resolve for LoopbackResolver {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            if name.as_str() != "localhost" {
                let error: Box<dyn std::error::Error + Send + Sync> =
                    Box::new(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
                return Err(error);
            }
            let addresses: Addrs = Box::new(std::iter::once(SocketAddr::new(
                IpAddr::V4(Ipv4Addr::LOCALHOST),
                0,
            )));
            Ok(addresses)
        })
    }
}

pub(crate) fn configured_client(mode: EndpointMode) -> reqwest::ClientBuilder {
    let builder = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(30))
        .http1_only();
    match mode {
        EndpointMode::Live => builder.https_only(true),
        EndpointMode::Loopback(_) => builder
            .https_only(false)
            .dns_resolver(Arc::new(LoopbackResolver)),
    }
}

fn read_header(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

fn parse_retry_after_seconds(headers: &HeaderMap) -> Option<u64> {
    parse_retry_after_text(read_header(headers, "retry-after").as_deref())
}

fn parse_retry_after_text(value: Option<&str>) -> Option<u64> {
    let trimmed = value?.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    trimmed.parse::<u64>().ok()
}

pub(crate) async fn read_bounded_body(
    mut response: reqwest::Response,
    status: u16,
) -> Result<SourcePayload, SourceHttpError> {
    let etag = read_header(response.headers(), "etag");
    let last_modified = read_header(response.headers(), "last-modified");
    let content_type = read_header(response.headers(), "content-type");
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_error| SourceHttpError::Transport)?
    {
        if body.len().saturating_add(chunk.len()) > MAX_BODY_BYTES {
            return Err(SourceHttpError::ResponseTooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(SourcePayload {
        status,
        body,
        etag,
        last_modified,
        content_type,
    })
}

struct CallWatch {
    source: HttpDataSource,
    host: Option<String>,
    started: domain::Timestamp,
}

fn io_failure(error: &std::io::Error) -> Option<TransportFailure> {
    use std::io::ErrorKind;
    let kind = error.kind();
    if kind == ErrorKind::ConnectionRefused {
        Some(TransportFailure::Refused)
    } else if kind == ErrorKind::ConnectionReset || kind == ErrorKind::ConnectionAborted {
        Some(TransportFailure::Reset)
    } else if kind == ErrorKind::PermissionDenied
        || kind == ErrorKind::NetworkUnreachable
        || kind == ErrorKind::HostUnreachable
    {
        Some(TransportFailure::Blocked)
    } else if kind == ErrorKind::TimedOut {
        Some(TransportFailure::Timeout)
    } else {
        None
    }
}

fn text_failure(text: &str) -> Option<TransportFailure> {
    let lower = text.to_ascii_lowercase();
    if lower.contains("dns error") || lower.contains("failed to lookup") {
        Some(TransportFailure::Dns)
    } else if lower.contains("certificate")
        || lower.contains("handshake")
        || lower.contains("tls")
        || lower.contains("alert")
    {
        Some(TransportFailure::Tls)
    } else if lower.contains("operation not permitted") {
        Some(TransportFailure::Blocked)
    } else if lower.contains("connection refused") {
        Some(TransportFailure::Refused)
    } else if lower.contains("connection reset") {
        Some(TransportFailure::Reset)
    } else {
        None
    }
}

#[must_use]
pub fn classify_transport(error: &(dyn std::error::Error + 'static)) -> Option<TransportFailure> {
    let mut current: Option<&(dyn std::error::Error + 'static)> = Some(error);
    let mut found = None;
    while let Some(layer) = current {
        let here = layer
            .downcast_ref::<std::io::Error>()
            .and_then(io_failure)
            .or_else(|| text_failure(&layer.to_string()));
        if here.is_some() {
            found = here;
        }
        current = layer.source();
    }
    found
}

pub(crate) fn transport_failure(error: &reqwest::Error) -> TransportFailure {
    if error.is_timeout() {
        return TransportFailure::Timeout;
    }
    match classify_transport(error) {
        Some(found) => found,
        None if error.is_connect() => TransportFailure::Connect,
        None => TransportFailure::Other,
    }
}

const fn pinned_transport(failure: PinnedFailure) -> TransportFailure {
    match failure {
        PinnedFailure::Dns => TransportFailure::Dns,
        PinnedFailure::Tls => TransportFailure::Tls,
        PinnedFailure::Timeout => TransportFailure::Timeout,
        PinnedFailure::Connect => TransportFailure::Connect,
        PinnedFailure::OtherHost
        | PinnedFailure::Setup
        | PinnedFailure::Protocol
        | PinnedFailure::TooLarge => TransportFailure::Other,
    }
}

fn pinned_payload(response: PinnedResponse) -> Result<SourcePayload, SourceHttpError> {
    let status = response.status();
    let etag = response.header("etag").map(str::to_owned);
    let last_modified = response.header("last-modified").map(str::to_owned);
    let content_type = response.header("content-type").map(str::to_owned);
    let body = response.into_body().map_err(|failure| match failure {
        PinnedFailure::TooLarge => SourceHttpError::ResponseTooLarge,
        PinnedFailure::OtherHost
        | PinnedFailure::Setup
        | PinnedFailure::Dns
        | PinnedFailure::Connect
        | PinnedFailure::Tls
        | PinnedFailure::Timeout
        | PinnedFailure::Protocol => SourceHttpError::Transport,
    })?;
    Ok(SourcePayload {
        status,
        body,
        etag,
        last_modified,
        content_type,
    })
}

pub struct SourceHttpClient {
    client: Client,
    pinned: Option<PinnedClient>,
    endpoint: SourceEndpoint,
    limiter: SourceRateLimiter,
    contact: Option<ContactUserAgent>,
    diagnostics: Option<Arc<dyn DiagnosticsSink>>,
}

impl fmt::Debug for SourceHttpClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SourceHttpClient(<redacted>)")
    }
}

impl SourceHttpClient {
    pub fn new(
        endpoint: SourceEndpoint,
        clock: Arc<dyn Clock>,
        wait: Arc<dyn SourceWait>,
        contact: Option<ContactUserAgent>,
    ) -> Result<Self, SourceHttpError> {
        let client = configured_client(endpoint.mode())
            .build()
            .map_err(|_error| SourceHttpError::Configuration)?;
        let pinned = match endpoint.mode() {
            EndpointMode::Live => {
                Some(PinnedClient::new().map_err(|_error| SourceHttpError::Configuration)?)
            }
            EndpointMode::Loopback(port) => Some(PinnedClient::loopback(port)),
        };
        Ok(Self {
            client,
            pinned,
            endpoint,
            limiter: SourceRateLimiter::new(clock, wait),
            contact,
            diagnostics: None,
        })
    }

    #[must_use]
    pub fn with_diagnostics(mut self, sink: Arc<dyn DiagnosticsSink>) -> Self {
        self.diagnostics = Some(sink);
        self
    }

    #[must_use]
    pub const fn diagnostics_sink(&self) -> Option<&Arc<dyn DiagnosticsSink>> {
        self.diagnostics.as_ref()
    }

    pub fn record_parse_drop(&self, diagnosis: application::ParseDropDiagnosis) {
        if *diagnosis.dropped.as_u32() == 0_u32 {
            return;
        }
        if let Some(sink) = self.diagnostics.as_ref() {
            sink.record(&DiagnosticEvent::ParseDrop(diagnosis));
        }
    }

    #[must_use]
    pub fn now(&self) -> domain::Timestamp {
        self.limiter.current_timestamp()
    }

    pub fn report_rejection(&self, source: HttpDataSource, detail: &str) {
        if let Some(sink) = self.diagnostics.as_ref() {
            sink.record(&DiagnosticEvent::SourceRejected {
                source: source.data_source(),
                detail: DiagnosticText::new(detail),
            });
        }
    }

    fn observe(&self, watch: &CallWatch, result: CallResult) {
        let Some(sink) = self.diagnostics.as_ref() else {
            return;
        };
        sink.record(&DiagnosticEvent::SourceCall(SourceCall {
            source: watch.source.data_source(),
            host: DiagnosticText::new(watch.host.as_deref().unwrap_or("-")),
            result,
            duration: watch.started.elapsed_until(self.now()).ok(),
        }));
    }

    fn pinned_route(&self, logical: &reqwest::Url) -> Option<(&PinnedClient, PinnedUrl)> {
        let client = self.pinned.as_ref()?;
        PinnedUrl::parse(logical.as_str())
            .ok()
            .map(|url| (client, url))
    }

    pub async fn fetch(&self, target: &SourceFetch) -> Result<SourceFetchOutcome, SourceHttpError> {
        let spec = SourceRegistry::spec(target.source);
        let headers = resolve_headers(spec, self.contact.as_ref(), target.validators.as_ref())?;
        let logical = resolve_logical_url(spec, &target.url, target.credential.as_ref())?;
        let wire_url = wire_url(self.endpoint, &logical)?;
        let mut budget = self.limiter.lock(spec.bucket()).await;
        self.limiter.admit(&mut budget).await?;
        let watch = CallWatch {
            source: target.source,
            host: wire_url.host_str().map(str::to_owned),
            started: self.now(),
        };
        if let Some((client, url)) = self.pinned_route(&logical) {
            let call = PinnedCall {
                client,
                url: &url,
                headers: &headers,
                conditional: spec.conditional_get(),
            };
            let outcome = self.fetch_pinned(call, &watch, &mut budget).await;
            self.limiter.mark_finished(&mut budget);
            return outcome;
        }
        let mut call = self
            .client
            .get(wire_url)
            .header(USER_AGENT, headers.user_agent);
        if let Some(etag) = headers.if_none_match {
            call = call.header(IF_NONE_MATCH, etag);
        }
        if let Some(modified) = headers.if_modified_since {
            call = call.header(IF_MODIFIED_SINCE, modified);
        }
        let response = match call.send().await {
            Ok(resp) => resp,
            Err(error) => {
                self.limiter.mark_finished(&mut budget);
                self.observe(&watch, CallResult::Transport(transport_failure(&error)));
                return Err(SourceHttpError::Transport);
            }
        };
        self.observe(
            &watch,
            CallResult::Status(HttpStatusCode::new(response.status().as_u16())),
        );
        let outcome = self
            .settle_response(response, spec.conditional_get(), &mut budget)
            .await;
        self.limiter.mark_finished(&mut budget);
        outcome
    }

    async fn settle_response(
        &self,
        response: reqwest::Response,
        conditional: ConditionalGet,
        budget: &mut BucketBudget,
    ) -> Result<SourceFetchOutcome, SourceHttpError> {
        let status = response.status().as_u16();
        match status {
            304 => match conditional {
                ConditionalGet::Supported => Ok(SourceFetchOutcome::NotModified),
                ConditionalGet::Unsupported => Err(SourceHttpError::UnexpectedNotModified),
            },
            300..=399 => Err(SourceHttpError::RedirectBlocked),
            200..=299 => read_bounded_body(response, status)
                .await
                .map(SourceFetchOutcome::Modified),
            429 | 503 => {
                let retry_after = parse_retry_after_seconds(response.headers());
                if let Some(seconds) = retry_after {
                    self.limiter.defer_seconds(budget, seconds);
                }
                Ok(SourceFetchOutcome::HttpFailure {
                    status,
                    retry_after_seconds: retry_after,
                })
            }
            _ => Ok(SourceFetchOutcome::HttpFailure {
                status,
                retry_after_seconds: parse_retry_after_seconds(response.headers()),
            }),
        }
    }

    async fn fetch_pinned(
        &self,
        call: PinnedCall<'_>,
        watch: &CallWatch,
        budget: &mut BucketBudget,
    ) -> Result<SourceFetchOutcome, SourceHttpError> {
        let response = match call
            .client
            .get(call.url, pinned_headers(call.headers)?, MAX_BODY_BYTES)
            .await
        {
            Ok(response) => response,
            Err(failure) => {
                self.observe(watch, CallResult::Transport(pinned_transport(failure)));
                return Err(SourceHttpError::Transport);
            }
        };
        let status = response.status();
        self.observe(watch, CallResult::Status(HttpStatusCode::new(status)));
        let retry_after = parse_retry_after_text(response.header("retry-after"));
        match status {
            304 => match call.conditional {
                ConditionalGet::Supported => Ok(SourceFetchOutcome::NotModified),
                ConditionalGet::Unsupported => Err(SourceHttpError::UnexpectedNotModified),
            },
            300..=399 => Err(SourceHttpError::RedirectBlocked),
            200..=299 => pinned_payload(response).map(SourceFetchOutcome::Modified),
            429 | 503 => {
                if let Some(seconds) = retry_after {
                    self.limiter.defer_seconds(budget, seconds);
                }
                Ok(SourceFetchOutcome::HttpFailure {
                    status,
                    retry_after_seconds: retry_after,
                })
            }
            _ => Ok(SourceFetchOutcome::HttpFailure {
                status,
                retry_after_seconds: retry_after,
            }),
        }
    }
}

struct PinnedCall<'a> {
    client: &'a PinnedClient,
    url: &'a PinnedUrl,
    headers: &'a SourceHeaderPlan,
    conditional: ConditionalGet,
}

fn header_text(value: &HeaderValue) -> Result<&str, SourceHttpError> {
    value
        .to_str()
        .map_err(|_error| SourceHttpError::InvalidHeader)
}

fn pinned_headers(plan: &SourceHeaderPlan) -> Result<PinnedHeaders<'_>, SourceHttpError> {
    Ok(PinnedHeaders {
        user_agent: header_text(&plan.user_agent)?,
        if_none_match: plan.if_none_match.as_ref().map(header_text).transpose()?,
        if_modified_since: plan
            .if_modified_since
            .as_ref()
            .map(header_text)
            .transpose()?,
    })
}

#[must_use]
pub fn http_status_to_error(source: HttpDataSource, status: u16) -> InformationError {
    match status {
        401 | 403 => match SourceRegistry::spec(source).credential() {
            crate::CredentialRequirement::Optional(cred) => {
                InformationError::InvalidCredential(cred)
            }
            crate::CredentialRequirement::None => {
                InformationError::Unavailable(ResetTime::NotProvided)
            }
        },
        429 | 500..=599 => InformationError::Unavailable(ResetTime::NotProvided),
        _ => InformationError::InvalidResponse(ResponseMismatch::Schema),
    }
}

#[must_use]
pub fn http_error_to_information(
    source: HttpDataSource,
    error: SourceHttpError,
) -> InformationError {
    match error {
        SourceHttpError::InvalidCredential => match SourceRegistry::spec(source).credential() {
            crate::CredentialRequirement::Optional(cred) => {
                InformationError::InvalidCredential(cred)
            }
            crate::CredentialRequirement::None => {
                InformationError::InvalidResponse(ResponseMismatch::Schema)
            }
        },
        SourceHttpError::Transport | SourceHttpError::RateLimited => {
            InformationError::Unavailable(ResetTime::NotProvided)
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

#[must_use]
pub fn outcome_to_attempt(
    source: HttpDataSource,
    result: &Result<SourceFetchOutcome, SourceHttpError>,
) -> SourceAttemptOutcome {
    match result {
        Ok(SourceFetchOutcome::Modified(_) | SourceFetchOutcome::NotModified) => {
            SourceAttemptOutcome::Succeeded
        }
        Ok(SourceFetchOutcome::HttpFailure { status, .. }) => match status {
            401 | 403 => match SourceRegistry::spec(source).credential() {
                crate::CredentialRequirement::Optional(cred) => {
                    SourceAttemptOutcome::Failed(InformationError::InvalidCredential(cred))
                }
                crate::CredentialRequirement::None => SourceAttemptOutcome::Failed(
                    InformationError::Unavailable(ResetTime::NotProvided),
                ),
            },
            429 | 500..=599 => {
                SourceAttemptOutcome::Failed(InformationError::Unavailable(ResetTime::NotProvided))
            }
            _ => SourceAttemptOutcome::Failed(InformationError::InvalidResponse(
                ResponseMismatch::Schema,
            )),
        },
        Err(SourceHttpError::MissingContactUserAgent) => SourceAttemptOutcome::NotConfigured,
        Err(SourceHttpError::InvalidCredential) => {
            match SourceRegistry::spec(source).credential() {
                crate::CredentialRequirement::Optional(cred) => {
                    SourceAttemptOutcome::Failed(InformationError::InvalidCredential(cred))
                }
                crate::CredentialRequirement::None => SourceAttemptOutcome::Failed(
                    InformationError::InvalidResponse(ResponseMismatch::Schema),
                ),
            }
        }
        Err(SourceHttpError::Transport | SourceHttpError::RateLimited) => {
            SourceAttemptOutcome::Failed(InformationError::Unavailable(ResetTime::NotProvided))
        }
        Err(
            SourceHttpError::InvalidEndpoint
            | SourceHttpError::DisallowedUrl
            | SourceHttpError::InvalidHeader
            | SourceHttpError::Configuration
            | SourceHttpError::RedirectBlocked
            | SourceHttpError::UnexpectedNotModified
            | SourceHttpError::ResponseTooLarge,
        ) => SourceAttemptOutcome::Failed(InformationError::InvalidResponse(
            ResponseMismatch::Schema,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::{EndpointMode, LoopbackResolver, SourceHttpError, configured_client};
    use reqwest::dns::Resolve;

    #[test]
    fn live_client_configuration_rejects_plaintext_before_connecting() {
        let probe = testkit::ConnectionProbe::bind().expect("probe");
        let port = probe.port().expect("port");
        let client = configured_client(EndpointMode::Live)
            .build()
            .expect("client");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let outcome = rt
            .block_on(async {
                tokio::time::timeout(
                    std::time::Duration::from_secs(1),
                    client.get(format!("http://127.0.0.1:{port}/feed")).send(),
                )
                .await
            })
            .expect("scheme refusal before I/O")
            .map_err(|error| {
                assert!(error.is_builder());
                SourceHttpError::Transport
            });
        assert_eq!(outcome.expect_err("plaintext"), SourceHttpError::Transport);
        assert_eq!(
            probe.observe().expect("probe"),
            testkit::ConnectionObservation::NoConnection
        );
    }

    #[test]
    fn builder_keeps_documented_timeouts_and_http1() {
        for mode in [EndpointMode::Live, EndpointMode::Loopback(8080)] {
            let config = format!("{:?}", configured_client(mode));
            assert!(config.contains("connect_timeout: 5s"), "{config}");
            assert!(config.contains("timeout: 30s"), "{config}");
            assert!(config.contains("http1_only: true"), "{config}");
        }
    }

    #[test]
    fn loopback_resolver_allows_only_localhost() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let addresses: Vec<_> = rt
            .block_on(LoopbackResolver.resolve("localhost".parse().expect("name")))
            .expect("loopback")
            .collect();
        assert_eq!(addresses, vec!["127.0.0.1:0".parse().expect("address")]);
        let _err = rt
            .block_on(LoopbackResolver.resolve("other.invalid".parse().expect("name")))
            .map(Iterator::collect::<Vec<_>>)
            .expect_err("non-localhost");
    }
}
