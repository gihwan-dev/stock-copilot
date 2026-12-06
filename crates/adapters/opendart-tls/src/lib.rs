use std::fmt;
use std::time::Duration;

use http_body_util::{BodyExt, Empty, LengthLimitError, Limited};
use hyper::body::Bytes;
use hyper::client::conn::http1;
use hyper::header::{CONNECTION, HOST, HeaderMap, USER_AGENT};
use hyper::{Method, Request, Uri};
use hyper_util::rt::TokioIo;
use tokio::net::TcpStream;

const HTTPS_PORT: u16 = 443;
const CONNECT_LIMIT: Duration = Duration::from_secs(5);
const EXCHANGE_LIMIT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinnedHost {
    OpenDart,
}

impl PinnedHost {
    pub const ALL: [Self; 1] = [Self::OpenDart];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::OpenDart => "opendart.fss.or.kr",
        }
    }

    fn matching(host: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|pinned| pinned.name().eq_ignore_ascii_case(host))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinnedFailure {
    OtherHost,
    Setup,
    Dns,
    Connect,
    Tls,
    Timeout,
    Protocol,
    TooLarge,
}

pub struct PinnedUrl {
    host: PinnedHost,
    target: String,
}

impl fmt::Debug for PinnedUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PinnedUrl")
            .field("host", &self.host)
            .finish_non_exhaustive()
    }
}

impl PinnedUrl {
    pub fn parse(raw: &str) -> Result<Self, PinnedFailure> {
        let uri: Uri = raw.parse().map_err(|_bad| PinnedFailure::OtherHost)?;
        if uri.scheme_str() != Some("https") {
            return Err(PinnedFailure::OtherHost);
        }
        let authority = uri.authority().ok_or(PinnedFailure::OtherHost)?;
        if authority.as_str().contains('@') {
            return Err(PinnedFailure::OtherHost);
        }
        if authority.port_u16().is_some_and(|port| port != HTTPS_PORT) {
            return Err(PinnedFailure::OtherHost);
        }
        let host = PinnedHost::matching(authority.host()).ok_or(PinnedFailure::OtherHost)?;
        let target = uri
            .path_and_query()
            .map_or("/", |path| path.as_str())
            .to_owned();
        Ok(Self { host, target })
    }

    #[must_use]
    pub const fn host(&self) -> PinnedHost {
        self.host
    }
}

pub struct PinnedResponse {
    status: u16,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl fmt::Debug for PinnedResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PinnedResponse")
            .field("status", &self.status)
            .field("body_len", &self.body.len())
            .finish_non_exhaustive()
    }
}

impl PinnedResponse {
    #[must_use]
    pub const fn status(&self) -> u16 {
        self.status
    }

    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)?.to_str().ok()
    }

    #[must_use]
    pub fn into_body(self) -> Vec<u8> {
        self.body
    }
}

pub struct PinnedClient {
    connector: tokio_native_tls::TlsConnector,
}

impl fmt::Debug for PinnedClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PinnedClient")
    }
}

fn connect_failure(error: &std::io::Error) -> PinnedFailure {
    if error.kind() == std::io::ErrorKind::TimedOut {
        return PinnedFailure::Timeout;
    }
    if error.to_string().to_ascii_lowercase().contains("lookup") {
        return PinnedFailure::Dns;
    }
    PinnedFailure::Connect
}

fn body_failure(error: &(dyn std::error::Error + Send + Sync + 'static)) -> PinnedFailure {
    if error.downcast_ref::<LengthLimitError>().is_some() {
        PinnedFailure::TooLarge
    } else {
        PinnedFailure::Protocol
    }
}

impl PinnedClient {
    pub fn new() -> Result<Self, PinnedFailure> {
        let connector = native_tls::TlsConnector::builder()
            .min_protocol_version(Some(native_tls::Protocol::Tlsv12))
            .build()
            .map_err(|_setup| PinnedFailure::Setup)?;
        Ok(Self {
            connector: tokio_native_tls::TlsConnector::from(connector),
        })
    }

    pub async fn get(
        &self,
        url: &PinnedUrl,
        user_agent: &str,
        body_limit: usize,
    ) -> Result<PinnedResponse, PinnedFailure> {
        tokio::time::timeout(EXCHANGE_LIMIT, self.exchange(url, user_agent, body_limit))
            .await
            .map_err(|_elapsed| PinnedFailure::Timeout)?
    }

    async fn exchange(
        &self,
        url: &PinnedUrl,
        user_agent: &str,
        body_limit: usize,
    ) -> Result<PinnedResponse, PinnedFailure> {
        let name = url.host.name();
        let tcp = tokio::time::timeout(CONNECT_LIMIT, TcpStream::connect((name, HTTPS_PORT)))
            .await
            .map_err(|_elapsed| PinnedFailure::Timeout)?
            .map_err(|error| connect_failure(&error))?;
        let tls = self
            .connector
            .connect(name, tcp)
            .await
            .map_err(|_handshake| PinnedFailure::Tls)?;
        let (mut sender, connection) = http1::handshake(TokioIo::new(tls))
            .await
            .map_err(|_handshake| PinnedFailure::Protocol)?;
        let driver = tokio::spawn(connection);
        let request = Request::builder()
            .method(Method::GET)
            .uri(url.target.as_str())
            .header(HOST, name)
            .header(USER_AGENT, user_agent)
            .header(CONNECTION, "close")
            .body(Empty::<Bytes>::new())
            .map_err(|_request| PinnedFailure::Protocol);
        let outcome = match request {
            Ok(built) => match sender.send_request(built).await {
                Ok(response) => {
                    let (parts, body) = response.into_parts();
                    Limited::new(body, body_limit)
                        .collect()
                        .await
                        .map(|collected| PinnedResponse {
                            status: parts.status.as_u16(),
                            headers: parts.headers,
                            body: collected.to_bytes().to_vec(),
                        })
                        .map_err(|error| body_failure(error.as_ref()))
                }
                Err(_send) => Err(PinnedFailure::Protocol),
            },
            Err(failure) => Err(failure),
        };
        driver.abort();
        outcome
    }
}
