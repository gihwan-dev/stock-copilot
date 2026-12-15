use std::collections::BTreeSet;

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

pub const MAX_LIST_PAGES: usize = 1000;

#[derive(Debug, Default)]
pub(crate) struct Pager {
    seen: BTreeSet<String>,
    pages: usize,
}

impl Pager {
    pub(crate) fn advance(&mut self, listing: &Value) -> Result<Option<String>, SinkFailure> {
        self.pages = self.pages.saturating_add(1);
        let more = match listing.get("has_more") {
            None | Some(Value::Null | Value::Bool(false)) => false,
            Some(Value::Bool(true)) => true,
            Some(_other) => return Err(SinkFailure::InvalidResponse),
        };
        if !more {
            return Ok(None);
        }
        let cursor = listing
            .get("next_cursor")
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .ok_or(SinkFailure::InvalidResponse)?;
        if self.pages >= MAX_LIST_PAGES || !self.seen.insert(String::from(cursor)) {
            return Err(SinkFailure::InvalidResponse);
        }
        Ok(Some(String::from(cursor)))
    }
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExistingRow {
    pub(crate) page_id: String,
    pub(crate) account: Option<String>,
    pub(crate) created_time: Option<String>,
}

pub(crate) fn existing_row(page: &Value) -> Result<Option<(String, ExistingRow)>, SinkFailure> {
    let page_id = notion_id(page, "/id")?;
    let Some(properties) = page.get("properties") else {
        return Ok(None);
    };
    let Some(key) = properties
        .get(KEY_PROPERTY)
        .and_then(|property| property.get("title"))
        .and_then(plain_text)
    else {
        return Ok(None);
    };
    let account = properties
        .get(ACCOUNT_PROPERTY)
        .and_then(|property| property.pointer("/select/name"))
        .and_then(Value::as_str)
        .map(String::from);
    let created_time = page
        .get("created_time")
        .and_then(Value::as_str)
        .map(String::from);
    Ok(Some((
        key,
        ExistingRow {
            page_id,
            account,
            created_time,
        },
    )))
}
