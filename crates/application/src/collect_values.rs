use std::fmt;

use domain::{CalendarDate, CalendarYear, DayNumber, MonthNumber};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordValueError {
    Empty,
    TooLong,
    InvalidDecimal,
    TooPrecise,
    InvalidDate,
    InvalidInstant,
    InvalidUrl,
    AccountNumberLike,
}

impl fmt::Display for RecordValueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Empty => "빈 값",
            Self::TooLong => "2000자를 넘는 값",
            Self::InvalidDecimal => "숫자 문자열 형식이 아님",
            Self::TooPrecise => "유효숫자 15자리를 넘는 숫자",
            Self::InvalidDate => "실제 날짜(YYYY-MM-DD)가 아님",
            Self::InvalidInstant => "시각(RFC 3339) 형식이 아님",
            Self::InvalidUrl => "주소(http·https 절대 주소) 형식이 아님",
            Self::AccountNumberLike => {
                "계좌번호로 보이는 숫자(하이픈·공백·점·빗금을 빼고 연속 숫자 10개 이상)"
            }
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RecordText(String);

impl RecordText {
    pub fn try_new(value: String) -> Result<Self, RecordValueError> {
        if value.trim().is_empty() {
            return Err(RecordValueError::Empty);
        }
        if value.chars().count() > 2000 {
            return Err(RecordValueError::TooLong);
        }
        Ok(Self(value))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct BrokerText(String);

impl BrokerText {
    pub fn try_new(value: String) -> Result<Self, RecordValueError> {
        let text = RecordText::try_new(value)?;
        let mut run = 0_u32;
        for letter in text.as_str().chars() {
            if letter.is_whitespace() || ['-', '.', '/'].contains(&letter) {
                continue;
            }
            run = if letter.is_numeric() {
                run.saturating_add(1)
            } else {
                0
            };
            if run >= 10 {
                return Err(RecordValueError::AccountNumberLike);
            }
        }
        Ok(Self(text.0))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct DecimalText(String);

impl DecimalText {
    pub fn try_new(value: String) -> Result<Self, RecordValueError> {
        let invalid = RecordValueError::InvalidDecimal;
        if value.len() > 40 {
            return Err(invalid);
        }
        let digits =
            |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
        let body = value.strip_prefix('-').unwrap_or(&value);
        let (whole, fraction) = body.split_once('.').unwrap_or((body, "0"));
        if !digits(whole) || !digits(fraction) {
            return Err(invalid);
        }
        let joined = [whole, fraction].concat();
        let significant = joined
            .trim_start_matches('0')
            .trim_end_matches('0')
            .chars()
            .count();
        if significant > 15 {
            return Err(RecordValueError::TooPrecise);
        }
        Ok(Self(value))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RecordDate(String);

impl RecordDate {
    pub fn try_new(value: String) -> Result<Self, RecordValueError> {
        let candidate = Self(value);
        candidate.calendar()?;
        Ok(candidate)
    }

    fn calendar(&self) -> Result<CalendarDate, RecordValueError> {
        let invalid = RecordValueError::InvalidDate;
        let field = |part: Option<&str>, width| {
            part.filter(|digits| {
                digits.len() == width && digits.bytes().all(|byte| byte.is_ascii_digit())
            })
            .and_then(|digits| digits.parse::<u16>().ok())
            .ok_or(invalid)
        };
        let mut parts = self.0.split('-');
        let year = field(parts.next(), 4)?;
        let month = field(parts.next(), 2)?;
        let day = field(parts.next(), 2)?;
        if parts.next().is_some() {
            return Err(invalid);
        }
        CalendarDate::from_parts(
            CalendarYear::new(i32::from(year)),
            MonthNumber::new(u8::try_from(month).or(Err(invalid))?),
            DayNumber::new(u8::try_from(day).or(Err(invalid))?),
        )
        .or(Err(invalid))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RecordInstant(String);

impl RecordInstant {
    pub fn try_new(value: String) -> Result<Self, RecordValueError> {
        let candidate = Self(value);
        candidate.checked()?;
        Ok(candidate)
    }

    fn checked(&self) -> Result<(), RecordValueError> {
        let invalid = RecordValueError::InvalidInstant;
        let field = |part: &str, high| {
            if part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_digit()) {
                part.parse::<u8>()
                    .ok()
                    .filter(|number| *number <= high)
                    .map(|_number| ())
                    .ok_or(invalid)
            } else {
                Err(invalid)
            }
        };
        let (date, time) = self.0.split_once('T').ok_or(invalid)?;
        RecordDate::try_new(date.to_owned()).or(Err(invalid))?;
        let (clock, offset) = match time.strip_suffix('Z') {
            Some(clock) => (clock, None),
            None => time
                .rsplit_once(['+', '-'])
                .map(|(clock, offset)| (clock, Some(offset)))
                .ok_or(invalid)?,
        };
        let mut parts = clock.split(':');
        let (Some(hour), Some(minute), Some(second), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(invalid);
        };
        field(hour, 23)?;
        field(minute, 59)?;
        let (whole, fraction) = second.split_once('.').unwrap_or((second, "0"));
        field(whole, 60)?;
        if fraction.is_empty() || !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(invalid);
        }
        offset.map_or(Ok(()), |zone| {
            let (zone_hour, zone_minute) = zone.split_once(':').ok_or(invalid)?;
            field(zone_hour, 23)?;
            field(zone_minute, 59)
        })
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RecordUrl(String);

impl RecordUrl {
    pub fn try_new(value: String) -> Result<Self, RecordValueError> {
        let text = RecordText::try_new(value)?;
        let invalid = RecordValueError::InvalidUrl;
        let rest = text
            .as_str()
            .strip_prefix("https://")
            .or_else(|| text.as_str().strip_prefix("http://"))
            .ok_or(invalid)?;
        if rest.starts_with(['/', '?', '#'])
            || rest.is_empty()
            || text
                .as_str()
                .chars()
                .any(|letter| letter.is_whitespace() || letter.is_control())
        {
            return Err(invalid);
        }
        Ok(Self(text.0))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
