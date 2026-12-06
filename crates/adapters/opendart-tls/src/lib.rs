use std::fmt;
use std::net::Ipv4Addr;
use std::time::Duration;

use http_body_util::{BodyExt, Empty, LengthLimitError, Limited};
use hyper::body::Bytes;
use hyper::client::conn::http1;
use hyper::header::{CONNECTION, HOST, HeaderMap, IF_MODIFIED_SINCE, IF_NONE_MATCH, USER_AGENT};
use hyper::{Method, Request, Uri};
use hyper_util::rt::TokioIo;
use tokio::net::{TcpStream, ToSocketAddrs};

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
    body: Result<Vec<u8>, PinnedFailure>,
}

impl fmt::Debug for PinnedResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PinnedResponse")
            .field("status", &self.status)
            .field("body_len", &self.body.as_ref().map(Vec::len))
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

    pub fn into_body(self) -> Result<Vec<u8>, PinnedFailure> {
        self.body
    }
}

#[derive(Debug, Clone, Copy)]
pub struct PinnedHeaders<'a> {
    pub user_agent: &'a str,
    pub if_none_match: Option<&'a str>,
    pub if_modified_since: Option<&'a str>,
}

enum Link {
    Public(tokio_native_tls::TlsConnector),
    Loopback(u16),
}

pub struct PinnedClient {
    link: Link,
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

async fn dial<A: ToSocketAddrs>(address: A) -> Result<TcpStream, PinnedFailure> {
    tokio::time::timeout(CONNECT_LIMIT, TcpStream::connect(address))
        .await
        .map_err(|_elapsed| PinnedFailure::Timeout)?
        .map_err(|error| connect_failure(&error))
}

fn request(
    url: &PinnedUrl,
    headers: PinnedHeaders<'_>,
) -> Result<Request<Empty<Bytes>>, PinnedFailure> {
    let mut builder = Request::builder()
        .method(Method::GET)
        .uri(url.target.as_str())
        .header(HOST, url.host.name())
        .header(USER_AGENT, headers.user_agent);
    if let Some(tag) = headers.if_none_match {
        builder = builder.header(IF_NONE_MATCH, tag);
    }
    if let Some(modified) = headers.if_modified_since {
        builder = builder.header(IF_MODIFIED_SINCE, modified);
    }
    builder
        .header(CONNECTION, "close")
        .body(Empty::<Bytes>::new())
        .map_err(|_request| PinnedFailure::Protocol)
}

async fn send<I>(
    io: I,
    built: Request<Empty<Bytes>>,
    body_limit: usize,
) -> Result<PinnedResponse, PinnedFailure>
where
    I: hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
{
    let (mut sender, connection) = http1::handshake(io)
        .await
        .map_err(|_handshake| PinnedFailure::Protocol)?;
    let driver = tokio::spawn(connection);
    let outcome = match sender.send_request(built).await {
        Ok(response) => {
            let (parts, body) = response.into_parts();
            let collected = Limited::new(body, body_limit)
                .collect()
                .await
                .map(|bytes| bytes.to_bytes().to_vec())
                .map_err(|error| body_failure(error.as_ref()));
            Ok(PinnedResponse {
                status: parts.status.as_u16(),
                headers: parts.headers,
                body: collected,
            })
        }
        Err(_send) => Err(PinnedFailure::Protocol),
    };
    driver.abort();
    outcome
}

impl PinnedClient {
    pub fn new() -> Result<Self, PinnedFailure> {
        let connector = native_tls::TlsConnector::builder()
            .min_protocol_version(Some(native_tls::Protocol::Tlsv12))
            .build()
            .map_err(|_setup| PinnedFailure::Setup)?;
        Ok(Self {
            link: Link::Public(tokio_native_tls::TlsConnector::from(connector)),
        })
    }

    #[must_use]
    pub const fn loopback(port: u16) -> Self {
        Self {
            link: Link::Loopback(port),
        }
    }

    pub async fn get(
        &self,
        url: &PinnedUrl,
        headers: PinnedHeaders<'_>,
        body_limit: usize,
    ) -> Result<PinnedResponse, PinnedFailure> {
        tokio::time::timeout(EXCHANGE_LIMIT, self.exchange(url, headers, body_limit))
            .await
            .map_err(|_elapsed| PinnedFailure::Timeout)?
    }

    async fn exchange(
        &self,
        url: &PinnedUrl,
        headers: PinnedHeaders<'_>,
        body_limit: usize,
    ) -> Result<PinnedResponse, PinnedFailure> {
        let built = request(url, headers)?;
        let name = url.host.name();
        match &self.link {
            Link::Public(connector) => {
                let tcp = dial((name, HTTPS_PORT)).await?;
                let tls = connector
                    .connect(name, tcp)
                    .await
                    .map_err(|_handshake| PinnedFailure::Tls)?;
                send(TokioIo::new(tls), built, body_limit).await
            }
            Link::Loopback(port) => {
                let tcp = dial((Ipv4Addr::LOCALHOST, *port)).await?;
                send(TokioIo::new(tcp), built, body_limit).await
            }
        }
    }
}
