use std::fmt;

use application::{
    AccountLabel, AccountLabelError, BrokerText, DecimalText, RecordDate, RecordInstant,
    RecordText, RecordUrl, RecordValueError,
};

const MAX_SELECT_CHARS: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldError {
    Value(RecordValueError),
    Account(AccountLabelError),
    KeySeparator,
    SelectComma,
    SelectTooLong,
}

impl fmt::Display for FieldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Value(error) => write!(f, "{error}"),
            Self::Account(error) => write!(f, "{error}"),
            Self::KeySeparator => f.write_str("고유 키에 쓰는 세로 막대(|)가 들어 있음"),
            Self::SelectComma => f.write_str("선택 항목 값에 쉼표(,)가 들어 있음"),
            Self::SelectTooLong => f.write_str("선택 항목 값이 100자를 넘음"),
        }
    }
}

impl From<RecordValueError> for FieldError {
    fn from(error: RecordValueError) -> Self {
        Self::Value(error)
    }
}

fn checked_key_part(value: &str) -> Result<(), FieldError> {
    if value.contains('|') {
        Err(FieldError::KeySeparator)
    } else {
        Ok(())
    }
}

fn checked_select(value: &str) -> Result<(), FieldError> {
    if value.contains(',') {
        Err(FieldError::SelectComma)
    } else if value.chars().count() > MAX_SELECT_CHARS {
        Err(FieldError::SelectTooLong)
    } else {
        Ok(())
    }
}

pub fn text(value: String) -> Result<RecordText, FieldError> {
    Ok(RecordText::try_new(value)?)
}

pub fn broker_text(value: String) -> Result<BrokerText, FieldError> {
    Ok(BrokerText::try_new(value)?)
}

pub fn key_text(value: String) -> Result<RecordText, FieldError> {
    let text = RecordText::try_new(value)?;
    checked_key_part(text.as_str())?;
    Ok(text)
}

pub fn broker_select(value: String) -> Result<BrokerText, FieldError> {
    let text = BrokerText::try_new(value)?;
    checked_select(text.as_str())?;
    Ok(text)
}

pub fn key_select_text(value: String) -> Result<RecordText, FieldError> {
    let text = key_text(value)?;
    checked_select(text.as_str())?;
    Ok(text)
}

pub fn account(value: String) -> Result<AccountLabel, FieldError> {
    AccountLabel::try_new(value).map_err(FieldError::Account)
}

pub fn decimal(value: String) -> Result<DecimalText, FieldError> {
    Ok(DecimalText::try_new(value)?)
}

pub fn date(value: String) -> Result<RecordDate, FieldError> {
    Ok(RecordDate::try_new(value)?)
}

pub fn instant(value: String) -> Result<RecordInstant, FieldError> {
    Ok(RecordInstant::try_new(value)?)
}

pub fn url(value: String) -> Result<RecordUrl, FieldError> {
    Ok(RecordUrl::try_new(value)?)
}
