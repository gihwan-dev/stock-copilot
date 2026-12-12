use std::fmt;

use serde::{Deserialize, Serialize};

use crate::message::RefusalReason;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct ProtocolVersion(u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionError {
    Zero,
    InvertedRange,
}

impl fmt::Display for VersionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Zero => f.write_str("protocol version starts at 1"),
            Self::InvertedRange => f.write_str("protocol version range min exceeds max"),
        }
    }
}

impl ProtocolVersion {
    pub const V1: Self = Self(1_u32);
    pub const CURRENT: Self = Self::V1;

    pub const fn try_new(raw: u32) -> Result<Self, VersionError> {
        if raw == 0_u32 {
            Err(VersionError::Zero)
        } else {
            Ok(Self(raw))
        }
    }

    #[must_use]
    pub const fn as_u32(self) -> u32 {
        self.0
    }

    #[must_use]
    pub fn previous(self) -> Option<Self> {
        let raw = self.0.checked_sub(1_u32)?;
        Self::try_new(raw).ok()
    }

    #[must_use]
    pub fn oldest_accepted(self) -> Self {
        self.previous().unwrap_or(self)
    }
}

impl TryFrom<u32> for ProtocolVersion {
    type Error = VersionError;

    fn try_from(raw: u32) -> Result<Self, Self::Error> {
        Self::try_new(raw)
    }
}

impl From<ProtocolVersion> for u32 {
    fn from(version: ProtocolVersion) -> Self {
        version.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "RawVersionRange")]
pub struct VersionRange {
    min: ProtocolVersion,
    max: ProtocolVersion,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawVersionRange {
    min: ProtocolVersion,
    max: ProtocolVersion,
}

impl TryFrom<RawVersionRange> for VersionRange {
    type Error = VersionError;

    fn try_from(raw: RawVersionRange) -> Result<Self, Self::Error> {
        Self::try_new(raw.min, raw.max)
    }
}

impl VersionRange {
    pub fn try_new(min: ProtocolVersion, max: ProtocolVersion) -> Result<Self, VersionError> {
        if min > max {
            return Err(VersionError::InvertedRange);
        }
        Ok(Self { min, max })
    }

    #[must_use]
    pub const fn single(version: ProtocolVersion) -> Self {
        Self {
            min: version,
            max: version,
        }
    }

    #[must_use]
    pub const fn min(self) -> ProtocolVersion {
        self.min
    }

    #[must_use]
    pub const fn max(self) -> ProtocolVersion {
        self.max
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Negotiation {
    Agreed(ProtocolVersion),
    Refused(RefusalReason),
}

#[must_use]
pub fn negotiate(screen: VersionRange, daemon_current: ProtocolVersion) -> Negotiation {
    if screen.max() < daemon_current.oldest_accepted() {
        return Negotiation::Refused(RefusalReason::ScreenTooOld);
    }
    if screen.min() > daemon_current {
        return Negotiation::Refused(RefusalReason::ScreenTooNew);
    }
    Negotiation::Agreed(screen.max().min(daemon_current))
}
