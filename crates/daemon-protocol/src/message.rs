use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::command::CommandId;
use crate::event::WireEvent;
use crate::token::ConnectionToken;
use crate::version::{ProtocolVersion, VersionRange};

const MAX_APP_VERSION_BYTES: usize = 64_usize;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AppVersion(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppVersionError {
    Empty,
    TooLong,
    InvalidCharacter,
}

impl fmt::Display for AppVersionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("app version is empty"),
            Self::TooLong => f.write_str("app version is longer than 64 bytes"),
            Self::InvalidCharacter => {
                f.write_str("app version has a character outside [0-9A-Za-z.+-]")
            }
        }
    }
}

fn validate_app_version(text: &str) -> Result<(), AppVersionError> {
    if text.is_empty() {
        return Err(AppVersionError::Empty);
    }
    if text.len() > MAX_APP_VERSION_BYTES {
        return Err(AppVersionError::TooLong);
    }
    if !text
        .chars()
        .all(|symbol| symbol.is_ascii_alphanumeric() || ".+-".contains(symbol))
    {
        return Err(AppVersionError::InvalidCharacter);
    }
    Ok(())
}

impl AppVersion {
    pub fn try_new(raw: &str) -> Result<Self, AppVersionError> {
        validate_app_version(raw)?;
        Ok(Self(raw.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for AppVersion {
    type Error = AppVersionError;

    fn try_from(raw: String) -> Result<Self, Self::Error> {
        validate_app_version(&raw)?;
        Ok(Self(raw))
    }
}

impl From<AppVersion> for String {
    fn from(version: AppVersion) -> Self {
        version.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RequestId(u64);

impl RequestId {
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StreamId(u64);

impl StreamId {
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ConnectionId(u64);

impl ConnectionId {
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Payload(Value);

impl Payload {
    #[must_use]
    pub const fn new(value: Value) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn none() -> Self {
        Self(Value::Null)
    }

    #[must_use]
    pub const fn as_value(&self) -> &Value {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RefusalReason {
    ScreenTooOld,
    ScreenTooNew,
    BadToken,
    Busy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ErrorKind {
    #[serde(rename = "user-fixable")]
    UserFixable,
    #[serde(rename = "retryable")]
    Retryable,
    #[serde(rename = "bug")]
    Bug,
    #[serde(rename = "no-data")]
    NoData,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireError {
    kind: ErrorKind,
}

impl WireError {
    #[must_use]
    pub const fn new(kind: ErrorKind) -> Self {
        Self { kind }
    }

    #[must_use]
    pub const fn kind(self) -> ErrorKind {
        self.kind
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResponseResult {
    Ok(Payload),
    Err(WireError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StreamEndReason {
    Completed,
    Cancelled,
    Interrupted,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum Message {
    Hello {
        versions: VersionRange,
        app_version: AppVersion,
        token: ConnectionToken,
    },
    Welcome {
        version: ProtocolVersion,
        app_version: AppVersion,
        connection: ConnectionId,
    },
    Refused {
        reason: RefusalReason,
    },
    Request {
        id: RequestId,
        command: CommandId,
        args: Payload,
    },
    Response {
        id: RequestId,
        result: ResponseResult,
    },
    Event {
        event: WireEvent,
        args: Payload,
    },
    StreamChunk {
        stream: StreamId,
        chunk: Payload,
    },
    StreamEnd {
        stream: StreamId,
        reason: StreamEndReason,
    },
    Ping,
    Pong,
    Draining,
}

impl Message {
    #[must_use]
    pub const fn misdirected(id: RequestId) -> Self {
        Self::Response {
            id,
            result: ResponseResult::Err(WireError::new(ErrorKind::Bug)),
        }
    }
}
