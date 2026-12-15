use application::{CollectRecord, SinkTable};
use serde_json::Value;

use crate::load::record_rows;
use crate::properties::PropertyKind;
use crate::rows::trade_key;
use crate::schema::{ACCOUNT_PROPERTY, columns};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextShape {
    Free,
    Structured,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingText {
    pub shape: TextShape,
    pub text: String,
}

const fn structured_text_columns(table: SinkTable) -> &'static [&'static str] {
    match table {
        SinkTable::CurrentHoldings | SinkTable::HoldingSnapshots => &[ACCOUNT_PROPERTY, "종목코드"],
        SinkTable::AccountSummaries => &[ACCOUNT_PROPERTY],
        SinkTable::Transactions => &[ACCOUNT_PROPERTY, "체결 ID", "종목코드", "종목명"],
        SinkTable::Disclosures => &["공시 ID", "종목코드"],
        SinkTable::News => &["기사 ID"],
        SinkTable::DailyPrices => &["종목코드"],
        SinkTable::RunLog => &[],
    }
}

fn column_shape(table: SinkTable, column: &str) -> TextShape {
    let kind = columns(table)
        .into_iter()
        .find(|(name, _kind)| *name == column)
        .map(|(_name, kind)| kind);
    match kind {
        Some(
            PropertyKind::Title
            | PropertyKind::Number
            | PropertyKind::Won
            | PropertyKind::Date
            | PropertyKind::Url,
        ) => TextShape::Structured,
        Some(PropertyKind::RichText | PropertyKind::Select) => {
            if structured_text_columns(table).contains(&column) {
                TextShape::Structured
            } else {
                TextShape::Free
            }
        }
        None => TextShape::Free,
    }
}

fn push(found: &mut Vec<OutgoingText>, shape: TextShape, text: String) {
    found.push(OutgoingText { shape, text });
}

fn leaves(value: &Value, shape: TextShape, found: &mut Vec<OutgoingText>) {
    match value {
        Value::String(text) => push(found, shape, text.clone()),
        Value::Number(number) => push(found, shape, number.to_string()),
        Value::Array(items) => {
            for item in items {
                leaves(item, shape, found);
            }
        }
        Value::Object(fields) => {
            for (name, item) in fields {
                push(found, TextShape::Structured, name.clone());
                leaves(item, shape, found);
            }
        }
        Value::Null | Value::Bool(_) => {}
    }
}

#[must_use]
pub fn outgoing_texts(record: &CollectRecord) -> Vec<OutgoingText> {
    let mut found = Vec::new();
    match record {
        CollectRecord::TransactionCancel(cancel) => {
            let mut texts = vec![
                String::from(cancel.account.as_str()),
                String::from(cancel.execution_id.as_str()),
            ];
            texts.extend(trade_key(&cancel.account, &cancel.execution_id).ok());
            for text in texts {
                push(&mut found, TextShape::Structured, text);
            }
        }
        CollectRecord::CurrentHoldings(_)
        | CollectRecord::HoldingSnapshot(_)
        | CollectRecord::Transaction(_)
        | CollectRecord::DailyPrice(_)
        | CollectRecord::Disclosure(_)
        | CollectRecord::News(_)
        | CollectRecord::AccountSummary(_) => {}
    }
    let table = record.table();
    for row in record_rows(record).into_iter().flatten() {
        push(&mut found, TextShape::Structured, row.key);
        match row.properties {
            Value::Object(fields) => {
                for (column, value) in fields {
                    let shape = column_shape(table, &column);
                    push(&mut found, TextShape::Structured, column);
                    leaves(&value, shape, &mut found);
                }
            }
            other @ (Value::Null
            | Value::Bool(_)
            | Value::Number(_)
            | Value::String(_)
            | Value::Array(_)) => leaves(&other, TextShape::Free, &mut found),
        }
    }
    found
}
