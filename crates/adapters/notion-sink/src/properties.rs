use application::DecimalText;
use serde_json::{Map, Number, Value, json};

pub const MAX_TEXT_CHARS: usize = 2000;
pub const MAX_SELECT_CHARS: usize = 100;
pub const MAX_SIGNIFICANT_DIGITS: usize = 15;
const KEY_SEPARATOR: char = '|';

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PropertyError {
    InvalidNumber,
    TooPrecise,
    TextTooLong,
    SelectComma,
    SelectTooLong,
    KeySeparator,
    InvalidTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PropertyKind {
    Title,
    RichText,
    Number,
    Won,
    Select,
    Date,
    Url,
}

impl PropertyKind {
    pub(crate) fn schema(self) -> Value {
        match self {
            Self::Title => json!({ "title": {} }),
            Self::RichText => json!({ "rich_text": {} }),
            Self::Number => json!({ "number": { "format": "number" } }),
            Self::Won => json!({ "number": { "format": "won" } }),
            Self::Select => json!({ "select": { "options": [] } }),
            Self::Date => json!({ "date": {} }),
            Self::Url => json!({ "url": {} }),
        }
    }

    pub(crate) const fn type_name(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::RichText => "rich_text",
            Self::Number | Self::Won => "number",
            Self::Select => "select",
            Self::Date => "date",
            Self::Url => "url",
        }
    }
}

fn bounded(text: &str) -> Result<&str, PropertyError> {
    if text.chars().count() > MAX_TEXT_CHARS {
        Err(PropertyError::TextTooLong)
    } else {
        Ok(text)
    }
}

pub(crate) fn key_part(text: &str) -> Result<&str, PropertyError> {
    if text.contains(KEY_SEPARATOR) {
        Err(PropertyError::KeySeparator)
    } else {
        Ok(text)
    }
}

pub(crate) fn title(text: &str) -> Result<Value, PropertyError> {
    let content = bounded(text)?;
    Ok(json!({ "title": [{ "type": "text", "text": { "content": content } }] }))
}

pub(crate) fn rich_text(text: Option<&str>) -> Result<Value, PropertyError> {
    match text {
        None => Ok(json!({ "rich_text": [] })),
        Some(content) => {
            let checked = bounded(content)?;
            Ok(json!({ "rich_text": [{ "type": "text", "text": { "content": checked } }] }))
        }
    }
}

pub(crate) fn select(text: Option<&str>) -> Result<Value, PropertyError> {
    match text {
        None => Ok(json!({ "select": null })),
        Some(name) if name.contains(',') => Err(PropertyError::SelectComma),
        Some(name) if name.chars().count() > MAX_SELECT_CHARS => Err(PropertyError::SelectTooLong),
        Some(name) => Ok(json!({ "select": { "name": name } })),
    }
}

pub(crate) fn date(text: &str) -> Value {
    json!({ "date": { "start": text } })
}

pub(crate) fn empty_date() -> Value {
    json!({ "date": null })
}

pub(crate) fn url(text: &str) -> Value {
    json!({ "url": text })
}

fn plain_digits(text: &str) -> Option<String> {
    let unsigned = text.strip_prefix('-').unwrap_or(text);
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, "0"));
    let shaped = !whole.is_empty()
        && !fraction.is_empty()
        && whole.bytes().all(|byte| byte.is_ascii_digit())
        && fraction.bytes().all(|byte| byte.is_ascii_digit());
    shaped.then(|| [whole, fraction].concat())
}

pub(crate) fn significant_digits(text: &str) -> Option<usize> {
    let digits = plain_digits(text)?;
    Some(
        digits
            .trim_start_matches('0')
            .trim_end_matches('0')
            .chars()
            .count(),
    )
}

pub(crate) fn number_from_decimal(value: &DecimalText) -> Result<Number, PropertyError> {
    let significant = significant_digits(value.as_str()).ok_or(PropertyError::InvalidNumber)?;
    if significant > MAX_SIGNIFICANT_DIGITS {
        return Err(PropertyError::TooPrecise);
    }
    value
        .as_str()
        .parse::<f64>()
        .ok()
        .and_then(Number::from_f64)
        .ok_or(PropertyError::InvalidNumber)
}

pub(crate) fn number(value: Option<&DecimalText>) -> Result<Value, PropertyError> {
    match value {
        Some(decimal) => Ok(json!({ "number": number_from_decimal(decimal)? })),
        None => Ok(json!({ "number": null })),
    }
}

pub(crate) fn count(value: usize) -> Value {
    json!({ "number": value })
}

#[derive(Debug, Default)]
pub(crate) struct Properties(Map<String, Value>);

impl Properties {
    pub(crate) fn set(&mut self, name: &str, value: Value) -> &mut Self {
        self.0.insert(String::from(name), value);
        self
    }

    pub(crate) fn into_value(self) -> Value {
        Value::Object(self.0)
    }
}
