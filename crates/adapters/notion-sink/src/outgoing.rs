use application::CollectRecord;
use serde_json::Value;

use crate::load::record_rows;
use crate::rows::trade_key;

fn leaves(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::String(text) => found.push(text.clone()),
        Value::Number(number) => found.push(number.to_string()),
        Value::Array(items) => items.iter().for_each(|item| leaves(item, found)),
        Value::Object(fields) => fields.iter().for_each(|(name, item)| {
            found.push(name.clone());
            leaves(item, found);
        }),
        Value::Null | Value::Bool(_) => {}
    }
}

#[must_use]
pub fn outgoing_texts(record: &CollectRecord) -> Vec<String> {
    let mut found = Vec::new();
    if let CollectRecord::TransactionCancel(cancel) = record {
        found.push(String::from(cancel.account.as_str()));
        found.push(String::from(cancel.execution_id.as_str()));
        found.extend(trade_key(&cancel.account, &cancel.execution_id).ok());
    }
    for row in record_rows(record).into_iter().flatten() {
        found.push(row.key);
        leaves(&row.properties, &mut found);
    }
    found
}
