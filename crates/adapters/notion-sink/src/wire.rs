use application::SinkFailure;
use serde_json::Value;

use crate::schema::{ACCOUNT_PROPERTY, KEY_PROPERTY};

pub(crate) fn notion_id(value: &Value, pointer: &str) -> Result<String, SinkFailure> {
    let text = value
        .pointer(pointer)
        .and_then(Value::as_str)
        .ok_or(SinkFailure::InvalidResponse)?;
    if !text.is_empty()
        && text.len() <= 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
    {
        Ok(String::from(text))
    } else {
        Err(SinkFailure::InvalidResponse)
    }
}

pub(crate) fn results(value: &Value) -> Result<&Vec<Value>, SinkFailure> {
    value
        .get("results")
        .and_then(Value::as_array)
        .ok_or(SinkFailure::InvalidResponse)
}

pub(crate) fn next_cursor(value: &Value) -> Option<String> {
    value
        .get("has_more")
        .and_then(Value::as_bool)
        .filter(|more| *more)
        .and_then(|_more| value.get("next_cursor"))
        .and_then(Value::as_str)
        .filter(|cursor| {
            !cursor.is_empty()
                && cursor
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        })
        .map(String::from)
}

pub(crate) fn child_database_title(block: &Value) -> Option<&str> {
    block
        .get("type")
        .and_then(Value::as_str)
        .filter(|kind| *kind == "child_database")
        .and_then(|_kind| block.pointer("/child_database/title"))
        .and_then(Value::as_str)
}

fn plain_text(items: &Value) -> Option<String> {
    let joined: String = items
        .as_array()?
        .iter()
        .filter_map(|item| {
            item.get("plain_text")
                .or_else(|| item.pointer("/text/content"))
                .and_then(Value::as_str)
        })
        .collect();
    Some(joined).filter(|text| !text.is_empty())
}

#[derive(Debug, Clone)]
pub(crate) struct ExistingRow {
    pub(crate) page_id: String,
    pub(crate) account: Option<String>,
}

pub(crate) fn existing_row(page: &Value) -> Option<(String, ExistingRow)> {
    let properties = page.get("properties")?;
    let key = plain_text(properties.get(KEY_PROPERTY)?.get("title")?)?;
    let account = properties
        .get(ACCOUNT_PROPERTY)
        .and_then(|property| property.pointer("/select/name"))
        .and_then(Value::as_str)
        .map(String::from);
    let page_id = notion_id(page, "/id").ok()?;
    Some((key, ExistingRow { page_id, account }))
}
