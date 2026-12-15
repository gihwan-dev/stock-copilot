use std::fmt;
use std::time::Duration;

use application::{SecretValue, SinkFailure};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderValue, RETRY_AFTER};
use reqwest::{Client, Method, StatusCode, Url};
use serde_json::Value;

use crate::endpoint::{EndpointMode, NotionEndpoint};
use crate::pace::RequestPacer;

pub const NOTION_VERSION: &str = "2026-03-11";
pub const RATE_LIMIT_RETRIES: u32 = 3;
pub const SERVER_RETRIES: u32 = 2;
const DEFAULT_RETRY_AFTER: Duration = Duration::from_secs(1);
const MAX_RETRY_AFTER: Duration = Duration::from_secs(60);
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
}

impl Verb {
    fn method(self) -> Method {
        match self {
            Self::Get => Method::GET,
            Self::Post => Method::POST,
            Self::Patch => Method::PATCH,
        }
    }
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

fn retry_after(headers: &reqwest::header::HeaderMap) -> Duration {
    headers
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|text| text.trim().parse::<f64>().ok())
        .filter(|seconds| seconds.is_finite() && *seconds >= 0.0_f64)
        .and_then(|seconds| Duration::try_from_secs_f64(seconds).ok())
        .map_or(DEFAULT_RETRY_AFTER, |span| span.min(MAX_RETRY_AFTER))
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

    async fn attempt(&self, verb: Verb, url: &Url, body: Option<&Value>) -> Attempt {
        self.pacer.acquire().await;
        let mut request = self
            .client
            .request(verb.method(), url.clone())
            .header(AUTHORIZATION, self.authorization.clone())
            .header("Notion-Version", NOTION_VERSION);
        if let Some(json) = body {
            request = request
                .header(CONTENT_TYPE, "application/json")
                .body(json.to_string());
        }
        let Ok(response) = request.send().await else {
            return Attempt::Unreachable;
        };
        let status = response.status();
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Attempt::RetryAfter(retry_after(response.headers()));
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

    pub(crate) async fn call(
        &self,
        verb: Verb,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, SinkFailure> {
        let url = self
            .origin
            .join(path)
            .map_err(|_error| SinkFailure::Rejected)?;
        let mut retries = Retries::default();
        loop {
            match retries.step(self.attempt(verb, &url, body).await) {
                Step::Finish(result) => return result,
                Step::Wait(span) => self.pacer.pause(span).await,
            }
        }
    }
}

enum Step {
    Finish(Result<Value, SinkFailure>),
    Wait(Duration),
}

#[derive(Default)]
struct Retries {
    limited: u32,
    troubled: u32,
}

impl Retries {
    fn step(&mut self, attempt: Attempt) -> Step {
        match attempt {
            Attempt::Done(value) => Step::Finish(Ok(value)),
            Attempt::Failed(failure) => Step::Finish(Err(failure)),
            Attempt::RetryAfter(_) if self.limited >= RATE_LIMIT_RETRIES => {
                Step::Finish(Err(SinkFailure::RateLimited))
            }
            Attempt::RetryAfter(span) => {
                self.limited = self.limited.saturating_add(1);
                Step::Wait(span)
            }
            Attempt::ServerTrouble if self.troubled >= SERVER_RETRIES => {
                Step::Finish(Err(SinkFailure::ServiceTrouble))
            }
            Attempt::Unreachable if self.troubled >= SERVER_RETRIES => {
                Step::Finish(Err(SinkFailure::Unreachable))
            }
            Attempt::ServerTrouble | Attempt::Unreachable => {
                self.troubled = self.troubled.saturating_add(1);
                Step::Wait(SERVER_BACKOFF.saturating_mul(self.troubled))
            }
        }
    }
}
