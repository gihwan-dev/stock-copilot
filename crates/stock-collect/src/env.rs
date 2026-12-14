use std::fmt;

use application::SecretValue;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollectEnvVar {
    TossClientId,
    TossClientSecret,
    DartApiKey,
    FredApiKey,
    NotionToken,
}

impl CollectEnvVar {
    pub const ALL: [Self; 5] = [
        Self::TossClientId,
        Self::TossClientSecret,
        Self::DartApiKey,
        Self::FredApiKey,
        Self::NotionToken,
    ];

    #[must_use]
    pub const fn requirement(self) -> EnvRequirement {
        match self {
            Self::TossClientId | Self::TossClientSecret => EnvRequirement::Required,
            Self::DartApiKey | Self::FredApiKey => EnvRequirement::Optional,
            Self::NotionToken => EnvRequirement::RequiredFromStageTwo,
        }
    }

    #[must_use]
    pub const fn keychain_name(self) -> KeychainName {
        KeychainName(self)
    }
}

impl fmt::Display for CollectEnvVar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TossClientId => "STOCK_COLLECT_TOSS_CLIENT_ID",
            Self::TossClientSecret => "STOCK_COLLECT_TOSS_CLIENT_SECRET",
            Self::DartApiKey => "STOCK_COLLECT_DART_API_KEY",
            Self::FredApiKey => "STOCK_COLLECT_FRED_API_KEY",
            Self::NotionToken => "STOCK_COLLECT_NOTION_TOKEN",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeychainName(CollectEnvVar);

impl fmt::Display for KeychainName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.0 {
            CollectEnvVar::TossClientId => "toss-client-id",
            CollectEnvVar::TossClientSecret => "toss-client-secret",
            CollectEnvVar::DartApiKey => "dart-api-key",
            CollectEnvVar::FredApiKey => "fred-api-key",
            CollectEnvVar::NotionToken => "notion-stock-collect",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvRequirement {
    Required,
    Optional,
    RequiredFromStageTwo,
}

impl fmt::Display for EnvRequirement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Required => "필수",
            Self::Optional => "선택",
            Self::RequiredFromStageTwo => "2단계부터 필수",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvPresence {
    Present,
    Absent,
}

impl fmt::Display for EnvPresence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Present => "있음",
            Self::Absent => "없음",
        })
    }
}

#[derive(Debug)]
pub enum EnvReading {
    Set(SecretValue),
    Unset,
}

impl EnvReading {
    #[must_use]
    pub fn usable(self) -> Option<SecretValue> {
        match self {
            Self::Set(value) => match presence_of(&value) {
                EnvPresence::Present => Some(value),
                EnvPresence::Absent => None,
            },
            Self::Unset => None,
        }
    }

    #[must_use]
    pub fn presence(self) -> EnvPresence {
        self.usable()
            .map_or(EnvPresence::Absent, |_value| EnvPresence::Present)
    }
}

fn presence_of(value: &SecretValue) -> EnvPresence {
    std::str::from_utf8(value.as_exposed_secret()).map_or(EnvPresence::Absent, |text| {
        if text.trim().is_empty() {
            EnvPresence::Absent
        } else {
            EnvPresence::Present
        }
    })
}

pub trait EnvSource {
    fn read(&self, variable: CollectEnvVar) -> EnvReading;
}
