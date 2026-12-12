use std::fmt;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use subtle::{Choice, ConstantTimeEq};

pub const TOKEN_BYTES: usize = 32_usize;
const TOKEN_HEX_CHARS: usize = 64_usize;
const HEX_RADIX: u32 = 16_u32;

#[derive(Clone)]
pub struct ConnectionToken([u8; TOKEN_BYTES]);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenFormatError {
    WrongLength,
    NotLowercaseHex,
}

impl fmt::Display for TokenFormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongLength => f.write_str("connection token must be 64 hex characters"),
            Self::NotLowercaseHex => f.write_str("connection token must be lowercase hex"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenCheck {
    Matched,
    Rejected,
}

impl fmt::Debug for ConnectionToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ConnectionToken(<redacted>)")
    }
}

impl ConstantTimeEq for ConnectionToken {
    fn ct_eq(&self, other: &Self) -> Choice {
        self.0.ct_eq(&other.0)
    }
}

impl PartialEq for ConnectionToken {
    fn eq(&self, other: &Self) -> bool {
        bool::from(self.ct_eq(other))
    }
}

impl Eq for ConnectionToken {}

fn is_lowercase_hex(symbol: char) -> bool {
    symbol.is_ascii_digit() || ('a'..='f').contains(&symbol)
}

fn parse_pair(pair: [char; 2]) -> Result<u8, TokenFormatError> {
    let text: String = pair.iter().collect();
    u8::from_str_radix(&text, HEX_RADIX).map_err(|_failure| TokenFormatError::NotLowercaseHex)
}

impl ConnectionToken {
    #[must_use]
    pub const fn from_bytes(bytes: [u8; TOKEN_BYTES]) -> Self {
        Self(bytes)
    }

    pub fn parse_hex(text: &str) -> Result<Self, TokenFormatError> {
        if !text.chars().all(is_lowercase_hex) {
            return Err(TokenFormatError::NotLowercaseHex);
        }
        if text.len() != TOKEN_HEX_CHARS {
            return Err(TokenFormatError::WrongLength);
        }
        let symbols: Vec<char> = text.chars().collect();
        let (pairs, _odd) = symbols.as_chunks::<2>();
        let bytes = pairs
            .iter()
            .map(|&pair| parse_pair(pair))
            .collect::<Result<Vec<u8>, TokenFormatError>>()?;
        <[u8; TOKEN_BYTES]>::try_from(bytes)
            .map(Self)
            .map_err(|_short| TokenFormatError::WrongLength)
    }

    #[must_use]
    pub fn to_hex(&self) -> String {
        self.0
            .iter()
            .flat_map(|&byte| [byte.wrapping_shr(4_u32), byte & 0x0f_u8])
            .filter_map(|nibble| char::from_digit(u32::from(nibble), HEX_RADIX))
            .collect()
    }

    #[must_use]
    pub fn check(&self, presented: &Self) -> TokenCheck {
        if bool::from(self.ct_eq(presented)) {
            TokenCheck::Matched
        } else {
            TokenCheck::Rejected
        }
    }
}

impl Serialize for ConnectionToken {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for ConnectionToken {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse_hex(&text).map_err(D::Error::custom)
    }
}
