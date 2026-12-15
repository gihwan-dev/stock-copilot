use std::fmt;
use std::path::{Path, PathBuf};

use notion_sink::{NotionPageId, NotionPages};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigError {
    HomeUnknown,
    Unreadable,
    Malformed,
    UnknownKey,
    DuplicateKey,
    MissingPage,
    InvalidPageId,
    SamePage,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::HomeUnknown => "홈 폴더를 알 수 없어 기본 설정 파일 위치를 정하지 못했습니다. --config로 경로를 주세요.",
            Self::Unreadable => "설정 파일을 읽지 못했습니다. 기본 위치는 ~/.config/stock-collect/config.toml입니다.",
            Self::Malformed => "설정 파일 형식이 올바르지 않습니다. [notion] 아래에 data_page = \"…\", test_page = \"…\" 형태로 적어 주세요.",
            Self::UnknownKey => "설정 파일에 알 수 없는 항목이 있습니다. [notion]의 data_page, test_page만 씁니다.",
            Self::DuplicateKey => "설정 파일에 같은 항목이 두 번 있습니다.",
            Self::MissingPage => "설정 파일에 data_page와 test_page가 모두 있어야 합니다.",
            Self::InvalidPageId => "노션 페이지 ID는 32자리 16진수(하이픈 허용)여야 합니다.",
            Self::SamePage => "data_page와 test_page는 서로 다른 노션 페이지여야 합니다.",
        })
    }
}

#[must_use]
pub fn default_path(home: &Path) -> PathBuf {
    home.join(".config")
        .join("stock-collect")
        .join("config.toml")
}

fn quoted(value: &str) -> Result<&str, ConfigError> {
    value
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .filter(|inner| !inner.contains('"'))
        .ok_or(ConfigError::Malformed)
}

fn without_comment(line: &str) -> &str {
    line.split_once('#')
        .map_or(line, |(before, _comment)| before)
        .trim()
}

fn store(slot: &mut Option<NotionPageId>, value: &str) -> Result<(), ConfigError> {
    if slot.is_some() {
        return Err(ConfigError::DuplicateKey);
    }
    *slot = Some(NotionPageId::parse(quoted(value)?).map_err(|_error| ConfigError::InvalidPageId)?);
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Root,
    Notion,
    Other,
}

pub fn parse_config(contents: &str) -> Result<NotionPages, ConfigError> {
    let mut section = Section::Root;
    let mut data_slot = None;
    let mut test_slot = None;
    for raw in contents.lines() {
        let line = without_comment(raw);
        if line.is_empty() {
            continue;
        }
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            section = if name.trim() == "notion" {
                Section::Notion
            } else {
                Section::Other
            };
            continue;
        }
        let (key, value) = line.split_once('=').ok_or(ConfigError::Malformed)?;
        match (section, key.trim()) {
            (Section::Notion, "data_page") => store(&mut data_slot, value.trim())?,
            (Section::Notion, "test_page") => store(&mut test_slot, value.trim())?,
            (Section::Notion | Section::Root, _) => return Err(ConfigError::UnknownKey),
            (Section::Other, _) => {}
        }
    }
    match (data_slot, test_slot) {
        (Some(data), Some(test)) if data == test => Err(ConfigError::SamePage),
        (Some(data), Some(test)) => Ok(NotionPages { data, test }),
        (Some(_) | None, Some(_) | None) => Err(ConfigError::MissingPage),
    }
}

pub fn read_config(path: &Path) -> Result<NotionPages, ConfigError> {
    let text = std::fs::read_to_string(path).map_err(|_error| ConfigError::Unreadable)?;
    parse_config(&text)
}
