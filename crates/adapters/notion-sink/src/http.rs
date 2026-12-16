use std::fmt;
use std::time::Duration;

use application::{SecretValue, SinkFailure};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderValue, RETRY_AFTER};
use reqwest::{Client, Method, StatusCode, Url};
use serde_json::Value;

use crate::endpoint::{EndpointMode, NotionEndpoint};
use crate::pace::RequestPacer;

pub const NOTION_VERSION: &str = "2026-03-11";
pub const VIEWS_NOTION_VERSION: &str = "2026-12-01";
pub const RATE_LIMIT_RETRIES: u32 = 3;
pub const SERVER_RETRIES: u32 = 2;
const DEFAULT_RETRY_AFTER: Duration = Duration::from_secs(1);
pub const MAX_RETRY_AFTER: Duration = Duration::from_secs(60);
const SERVER_BACKOFF: Duration = Duration::from_secs(1);

pub struct NotionToken(SecretValue);

impl fmt::Debug for NotionToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NotionToken(<redacted>)")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenError {
    Empty,
    NotHeaderSafe,
}

impl NotionToken {
    pub fn new(value: SecretValue) -> Result<Self, TokenError> {
        let bytes = value.as_exposed_secret();
        if bytes.iter().all(u8::is_ascii_whitespace) {
            return Err(TokenError::Empty);
        }
        if bytes.iter().all(u8::is_ascii_graphic) {
            Ok(Self(value))
        } else {
            Err(TokenError::NotHeaderSafe)
        }
    }

    fn header(&self) -> Result<HeaderValue, TokenError> {
        let joined = SecretValue::new([b"Bearer ", self.0.as_exposed_secret()].concat());
        let mut header = HeaderValue::from_bytes(joined.as_exposed_secret())
            .map_err(|_error| TokenError::NotHeaderSafe)?;
        header.set_sensitive(true);
        Ok(header)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verb {
    Get,
    Post,
    Patch,
    Delete,
}

impl Verb {
    fn method(self) -> Method {
        match self {
            Self::Get => Method::GET,
            Self::Post => Method::POST,
            Self::Patch => Method::PATCH,
            Self::Delete => Method::DELETE,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ApiVersion {
    Pinned,
    Views,
}

impl ApiVersion {
    const fn header(self) -> &'static str {
        match self {
            Self::Pinned => NOTION_VERSION,
            Self::Views => VIEWS_NOTION_VERSION,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Call<'request> {
    verb: Verb,
    url: &'request Url,
    body: Option<&'request Value>,
    version: ApiVersion,
}

pub(crate) struct NotionHttp {
    client: Client,
    origin: Url,
    authorization: HeaderValue,
    pacer: RequestPacer,
}

impl fmt::Debug for NotionHttp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NotionHttp(<redacted>)")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildError {
    Token(TokenError),
    Client,
}

enum Attempt {
    Done(Value),
    RetryAfter(Duration),
    ServerTrouble,
    Unreachable,
    Failed(SinkFailure),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CallError {
    Definite(SinkFailure),
    Uncertain(SinkFailure, Option<Duration>),
}

impl CallError {
    pub(crate) const fn failure(self) -> SinkFailure {
        match self {
            Self::Definite(failure) | Self::Uncertain(failure, _) => failure,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RetryMode {
    Repeat,
    Once,
}

fn retry_after(headers: &reqwest::header::HeaderMap) -> Attempt {
    let seconds = headers
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|text| text.trim().parse::<u64>().ok());
    match seconds.map(Duration::from_secs) {
        None => Attempt::RetryAfter(DEFAULT_RETRY_AFTER),
        Some(span) if span > MAX_RETRY_AFTER => Attempt::Failed(SinkFailure::RateLimited),
        Some(span) => Attempt::RetryAfter(span),
    }
}

fn failure_for(status: StatusCode) -> SinkFailure {
    match status.as_u16() {
        401 | 403 => SinkFailure::Unauthorized,
        404 => SinkFailure::ParentNotFound,
        _ => SinkFailure::Rejected,
    }
}

impl NotionHttp {
    pub(crate) fn new(
        endpoint: &NotionEndpoint,
        token: &NotionToken,
        pacer: RequestPacer,
    ) -> Result<Self, BuildError> {
        let builder = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(30))
            .http1_only();
        let client = match endpoint.mode() {
            EndpointMode::Public => builder.https_only(true),
            EndpointMode::Loopback => builder.https_only(false),
        }
        .build()
        .map_err(|_error| BuildError::Client)?;
        Ok(Self {
            client,
            origin: endpoint.origin().clone(),
            authorization: token.header().map_err(BuildError::Token)?,
            pacer,
        })
    }

    async fn attempt(&self, call: Call<'_>) -> Attempt {
        self.pacer.acquire().await;
        let mut request = self
            .client
            .request(call.verb.method(), call.url.clone())
            .header(AUTHORIZATION, self.authorization.clone())
            .header("Notion-Version", call.version.header());
        if let Some(json) = call.body {
            request = request
                .header(CONTENT_TYPE, "application/json")
                .body(json.to_string());
        }
        let Ok(response) = request.send().await else {
            return Attempt::Unreachable;
        };
        let status = response.status();
        if status == StatusCode::TOO_MANY_REQUESTS {
            return retry_after(response.headers());
        }
        if status.is_server_error() || status == StatusCode::CONFLICT {
            return Attempt::ServerTrouble;
        }
        if !status.is_success() {
            return Attempt::Failed(failure_for(status));
        }
        match response.bytes().await {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_or(Attempt::Failed(SinkFailure::InvalidResponse), Attempt::Done),
            Err(_error) => Attempt::Unreachable,
        }
    }

    pub(crate) fn url(&self, path: &str) -> Result<Url, SinkFailure> {
        self.origin
            .join(path)
            .map_err(|_error| SinkFailure::Rejected)
    }

    async fn run(&self, call: Call<'_>, mode: RetryMode) -> Result<Value, CallError> {
        let mut retries = Retries {
            limited: 0,
            troubled: 0,
            mode,
        };
        loop {
            match retries.step(self.attempt(call).await) {
                Step::Finish(result) => return result,
                Step::Wait(span) => self.pacer.pause(span).await,
            }
        }
    }

    pub(crate) async fn call(
        &self,
        verb: Verb,
        url: &Url,
        body: Option<&Value>,
    ) -> Result<Value, SinkFailure> {
        let call = Call {
            verb,
            url,
            body,
            version: ApiVersion::Pinned,
        };
        self.run(call, RetryMode::Repeat)
            .await
            .map_err(CallError::failure)
    }

    pub(crate) async fn call_views(
        &self,
        verb: Verb,
        url: &Url,
        body: Option<&Value>,
    ) -> Result<Value, SinkFailure> {
        let call = Call {
            verb,
            url,
            body,
            version: ApiVersion::Views,
        };
        self.run(call, RetryMode::Repeat)
            .await
            .map_err(CallError::failure)
    }

    pub(crate) async fn create(&self, path: &str, body: &Value) -> Result<Value, CallError> {
        self.once(Verb::Post, path, body, ApiVersion::Pinned).await
    }

    pub(crate) async fn once(
        &self,
        verb: Verb,
        path: &str,
        body: &Value,
        version: ApiVersion,
    ) -> Result<Value, CallError> {
        let url = self.url(path).map_err(CallError::Definite)?;
        let call = Call {
            verb,
            url: &url,
            body: Some(body),
            version,
        };
        self.run(call, RetryMode::Once).await
    }

    pub(crate) async fn back_off(&self, attempt: u32, wait: Option<Duration>) {
        self.pacer
            .pause(wait.unwrap_or_else(|| SERVER_BACKOFF.saturating_mul(attempt)))
            .await;
    }
}

enum Step {
    Finish(Result<Value, CallError>),
    Wait(Duration),
}

struct Retries {
    limited: u32,
    troubled: u32,
    mode: RetryMode,
}

impl Retries {
    fn trouble(&mut self, failure: SinkFailure) -> Step {
        match self.mode {
            RetryMode::Once => Step::Finish(Err(CallError::Uncertain(failure, None))),
            RetryMode::Repeat if self.troubled >= SERVER_RETRIES => {
                Step::Finish(Err(CallError::Definite(failure)))
            }
            RetryMode::Repeat => {
                self.troubled = self.troubled.saturating_add(1);
                Step::Wait(SERVER_BACKOFF.saturating_mul(self.troubled))
            }
        }
    }

    fn step(&mut self, attempt: Attempt) -> Step {
        match attempt {
            Attempt::Done(value) => Step::Finish(Ok(value)),
            Attempt::Failed(failure) => Step::Finish(Err(CallError::Definite(failure))),
            Attempt::RetryAfter(span) if self.mode == RetryMode::Once => Step::Finish(Err(
                CallError::Uncertain(SinkFailure::RateLimited, Some(span)),
            )),
            Attempt::RetryAfter(_) if self.limited >= RATE_LIMIT_RETRIES => {
                Step::Finish(Err(CallError::Definite(SinkFailure::RateLimited)))
            }
            Attempt::RetryAfter(span) => {
                self.limited = self.limited.saturating_add(1);
                Step::Wait(span)
            }
            Attempt::ServerTrouble => self.trouble(SinkFailure::ServiceTrouble),
            Attempt::Unreachable => self.trouble(SinkFailure::Unreachable),
        }
    }
}
