use std::fmt;

use application::{AccountLabel, DecimalText, RecordDate, RecordInstant, RecordText, RecordUrl};

const MAX_TEXT_CHARS: usize = 2000;
const MAX_DECIMAL_CHARS: usize = 40;
const ACCOUNT_DIGIT_RUN_LIMIT: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldError {
    Empty,
    TooLong,
    InvalidDecimal,
    InvalidDate,
    InvalidInstant,
    InvalidUrl,
    AccountNumberLike,
}

impl fmt::Display for FieldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Empty => "빈 값",
            Self::TooLong => "너무 긴 값",
            Self::InvalidDecimal => "숫자 문자열 형식이 아님",
            Self::InvalidDate => "날짜(YYYY-MM-DD) 형식이 아님",
            Self::InvalidInstant => "시각(RFC 3339) 형식이 아님",
            Self::InvalidUrl => "주소(http·https) 형식이 아님",
            Self::AccountNumberLike => "계좌번호로 보이는 숫자열(숫자 6자리 이상 연속)",
        })
    }
}

fn checked_text(value: &str) -> Result<(), FieldError> {
    if value.trim().is_empty() {
        Err(FieldError::Empty)
    } else if value.chars().count() > MAX_TEXT_CHARS {
        Err(FieldError::TooLong)
    } else {
        Ok(())
    }
}

fn ascii_digits(part: &str, error: FieldError) -> Result<(), FieldError> {
    if !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()) {
        Ok(())
    } else {
        Err(error)
    }
}

fn digits_of_length(part: &str, length: usize, error: FieldError) -> Result<(), FieldError> {
    ascii_digits(part, error)?;
    if part.len() == length {
        Ok(())
    } else {
        Err(error)
    }
}

fn number_in(part: &str, low: u8, high: u8, error: FieldError) -> Result<(), FieldError> {
    let value: u8 = part.parse().map_err(|_error| error)?;
    if (low..=high).contains(&value) {
        Ok(())
    } else {
        Err(error)
    }
}

fn checked_decimal(value: &str) -> Result<(), FieldError> {
    if value.len() > MAX_DECIMAL_CHARS {
        return Err(FieldError::InvalidDecimal);
    }
    let body = value.strip_prefix('-').unwrap_or(value);
    match body.split_once('.') {
        Some((whole, fraction)) => {
            ascii_digits(whole, FieldError::InvalidDecimal)?;
            ascii_digits(fraction, FieldError::InvalidDecimal)
        }
        None => ascii_digits(body, FieldError::InvalidDecimal),
    }
}

fn checked_date(value: &str, error: FieldError) -> Result<(), FieldError> {
    let mut parts = value.split('-');
    let (Some(year), Some(month), Some(day), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(error);
    };
    digits_of_length(year, 4, error)?;
    digits_of_length(month, 2, error)?;
    digits_of_length(day, 2, error)?;
    number_in(month, 1, 12, error)?;
    number_in(day, 1, 31, error)
}

fn checked_clock(value: &str) -> Result<(), FieldError> {
    let error = FieldError::InvalidInstant;
    let mut parts = value.split(':');
    let (Some(hour), Some(minute), Some(second), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(error);
    };
    digits_of_length(hour, 2, error)?;
    digits_of_length(minute, 2, error)?;
    number_in(hour, 0, 23, error)?;
    number_in(minute, 0, 59, error)?;
    let (whole, fraction) = second
        .split_once('.')
        .map_or((second, None), |(left, right)| (left, Some(right)));
    digits_of_length(whole, 2, error)?;
    number_in(whole, 0, 60, error)?;
    fraction.map_or(Ok(()), |digits| ascii_digits(digits, error))
}

fn checked_offset(value: &str) -> Result<(), FieldError> {
    let error = FieldError::InvalidInstant;
    let (hour, minute) = value.split_once(':').ok_or(error)?;
    digits_of_length(hour, 2, error)?;
    digits_of_length(minute, 2, error)?;
    number_in(hour, 0, 23, error)?;
    number_in(minute, 0, 59, error)
}

fn checked_instant(value: &str) -> Result<(), FieldError> {
    let error = FieldError::InvalidInstant;
    let (date, time) = value.split_once('T').ok_or(error)?;
    checked_date(date, error)?;
    if let Some(clock) = time.strip_suffix('Z') {
        return checked_clock(clock);
    }
    let (clock, offset) = time.rsplit_once(['+', '-']).ok_or(error)?;
    checked_clock(clock)?;
    checked_offset(offset)
}

fn checked_url(value: &str) -> Result<(), FieldError> {
    checked_text(value)?;
    let rest = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"))
        .ok_or(FieldError::InvalidUrl)?;
    if rest.is_empty()
        || value
            .chars()
            .any(|letter| letter.is_whitespace() || letter.is_control())
    {
        Err(FieldError::InvalidUrl)
    } else {
        Ok(())
    }
}

fn checked_account_label(value: &str) -> Result<(), FieldError> {
    checked_text(value)?;
    let mut run: usize = 0;
    for letter in value.chars() {
        run = if letter.is_numeric() {
            run.saturating_add(1)
        } else {
            0
        };
        if run >= ACCOUNT_DIGIT_RUN_LIMIT {
            return Err(FieldError::AccountNumberLike);
        }
    }
    Ok(())
}

pub fn text(value: String) -> Result<RecordText, FieldError> {
    checked_text(&value)?;
    Ok(RecordText::new(value))
}

pub fn account(value: String) -> Result<AccountLabel, FieldError> {
    checked_account_label(&value)?;
    Ok(AccountLabel::new(value))
}

pub fn decimal(value: String) -> Result<DecimalText, FieldError> {
    checked_decimal(&value)?;
    Ok(DecimalText::new(value))
}

pub fn date(value: String) -> Result<RecordDate, FieldError> {
    checked_date(&value, FieldError::InvalidDate)?;
    Ok(RecordDate::new(value))
}

pub fn instant(value: String) -> Result<RecordInstant, FieldError> {
    checked_instant(&value)?;
    Ok(RecordInstant::new(value))
}

pub fn url(value: String) -> Result<RecordUrl, FieldError> {
    checked_url(&value)?;
    Ok(RecordUrl::new(value))
}
