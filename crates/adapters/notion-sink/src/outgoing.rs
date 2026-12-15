use application::{AccountLabel, CollectRecord, SinkTable};
use domain::Symbol;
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

const LABEL_PREFIX: &str = "계좌 ";
const MAX_LABEL_DIGITS: usize = 3;
const NAME_PROPERTY: &str = "종목명";

#[must_use]
pub fn label_shape(text: &str) -> TextShape {
    let numbered = text.strip_prefix(LABEL_PREFIX).filter(|number| {
        (1..=MAX_LABEL_DIGITS).contains(&number.len())
            && number.bytes().all(|byte| byte.is_ascii_digit())
            && !number.starts_with('0')
    });
    match numbered {
        Some(_) => TextShape::Structured,
        None => TextShape::Free,
    }
}

#[must_use]
pub fn code_shape(name: &str, symbol: &str) -> TextShape {
    match Symbol::try_new(name) {
        Ok(code) if code.as_str() == symbol => TextShape::Structured,
        Ok(_) | Err(_) => TextShape::Free,
    }
}

const fn record_account(record: &CollectRecord) -> Option<&AccountLabel> {
    match record {
        CollectRecord::CurrentHoldings(holdings) => Some(&holdings.account),
        CollectRecord::HoldingSnapshot(snapshot) => Some(&snapshot.account),
        CollectRecord::AccountSummary(summary) => Some(&summary.account),
        CollectRecord::Transaction(trade) => Some(&trade.account),
        CollectRecord::TransactionCancel(cancel) => Some(&cancel.account),
        CollectRecord::Disclosure(_) | CollectRecord::News(_) | CollectRecord::DailyPrice(_) => {
            None
        }
    }
}

fn name_shape(record: &CollectRecord) -> TextShape {
    match record {
        CollectRecord::Transaction(trade) => code_shape(trade.name.as_str(), trade.symbol.as_str()),
        CollectRecord::CurrentHoldings(_)
        | CollectRecord::HoldingSnapshot(_)
        | CollectRecord::AccountSummary(_)
        | CollectRecord::TransactionCancel(_)
        | CollectRecord::Disclosure(_)
        | CollectRecord::News(_)
        | CollectRecord::DailyPrice(_) => TextShape::Free,
    }
}

fn account_shape(record: &CollectRecord) -> TextShape {
    record_account(record).map_or(TextShape::Free, |account| label_shape(account.as_str()))
}

const fn structured_text_columns(table: SinkTable) -> &'static [&'static str] {
    match table {
        SinkTable::CurrentHoldings | SinkTable::HoldingSnapshots => &[ACCOUNT_PROPERTY, "종목코드"],
        SinkTable::AccountSummaries => &[ACCOUNT_PROPERTY],
        SinkTable::Transactions => &[ACCOUNT_PROPERTY, "체결 ID", "종목코드", NAME_PROPERTY],
        SinkTable::Disclosures => &["공시 ID", "종목코드"],
        SinkTable::News => &["기사 ID"],
        SinkTable::DailyPrices => &["종목코드"],
        SinkTable::RunLog => &[],
    }
}

fn column_shape(record: &CollectRecord, column: &str) -> TextShape {
    match listed_shape(record.table(), column) {
        TextShape::Free => TextShape::Free,
        TextShape::Structured => match column {
            ACCOUNT_PROPERTY => account_shape(record),
            NAME_PROPERTY => name_shape(record),
            _ => TextShape::Structured,
        },
    }
}

fn listed_shape(table: SinkTable, column: &str) -> TextShape {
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
            push(
                &mut found,
                label_shape(cancel.account.as_str()),
                String::from(cancel.account.as_str()),
            );
            push(
                &mut found,
                TextShape::Structured,
                String::from(cancel.execution_id.as_str()),
            );
            if let Ok(key) = trade_key(&cancel.account, &cancel.execution_id) {
                push(&mut found, TextShape::Structured, key);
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
    for row in record_rows(record).into_iter().flatten() {
        push(&mut found, TextShape::Structured, row.key);
        match row.properties {
            Value::Object(fields) => {
                for (column, value) in fields {
                    let shape = column_shape(record, &column);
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
