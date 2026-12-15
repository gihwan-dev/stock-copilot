use application::DecimalText;
use serde_json::{Map, Number, Value, json};

const MAX_RICH_TEXT_CHARS: usize = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PropertyError {
    InvalidNumber,
    KeyTooLong,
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
}

fn clipped(text: &str) -> String {
    text.chars().take(MAX_RICH_TEXT_CHARS).collect()
}

pub(crate) fn title(text: &str) -> Result<Value, PropertyError> {
    if text.chars().count() > MAX_RICH_TEXT_CHARS {
        return Err(PropertyError::KeyTooLong);
    }
    Ok(json!({ "title": [{ "type": "text", "text": { "content": text } }] }))
}

pub(crate) fn rich_text(text: Option<&str>) -> Value {
    text.map_or_else(
        || json!({ "rich_text": [] }),
        |content| json!({ "rich_text": [{ "type": "text", "text": { "content": clipped(content) } }] }),
    )
}

pub(crate) fn select(text: Option<&str>) -> Value {
    text.map_or_else(
        || json!({ "select": null }),
        |name| json!({ "select": { "name": clipped(&name.replace(',', " ")) } }),
    )
}

pub(crate) fn date(text: &str) -> Value {
    json!({ "date": { "start": text } })
}

pub(crate) fn url(text: &str) -> Value {
    json!({ "url": text })
}

pub(crate) fn number_from_decimal(value: &DecimalText) -> Result<Number, PropertyError> {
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
