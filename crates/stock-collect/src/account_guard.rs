use std::fmt;

use serde_json::Value;

const SHOWN_DIGITS: usize = 6;
const MIN_ACCOUNT_DIGITS: usize = 8;
const DECIMAL_ZEROS: [u32; 66] = [
    0x0030, 0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66, 0x0CE6,
    0x0D66, 0x0DE6, 0x0E50, 0x0ED0, 0x0F20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80,
    0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0,
    0xFF10, 0x104A0, 0x10D30, 0x11066, 0x110F0, 0x11136, 0x111D0, 0x112F0, 0x11450, 0x114D0,
    0x11650, 0x116C0, 0x11730, 0x118E0, 0x11950, 0x11C50, 0x11D50, 0x11DA0, 0x16A60, 0x16AC0,
    0x16B50, 0x1D7CE, 0x1D7D8, 0x1D7E2, 0x1D7EC, 0x1D7F6, 0x1E140, 0x1E2F0, 0x1E950, 0x1FBF0,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mention {
    Clear,
    Found,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardError {
    Malformed,
    TooShort,
    Empty,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cell {
    Known(u32),
    Unknown,
}

#[derive(Clone, PartialEq, Eq, Default)]
pub struct AccountNumbers {
    patterns: Vec<[u32; SHOWN_DIGITS]>,
}

impl fmt::Debug for AccountNumbers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AccountNumbers(<redacted> x{})", self.patterns.len())
    }
}

fn decimal_value(letter: char) -> Option<u32> {
    let code = u32::from(letter);
    DECIMAL_ZEROS
        .iter()
        .find(|zero| (**zero..zero.saturating_add(10)).contains(&code))
        .map(|zero| code.saturating_sub(*zero))
}

fn cell(letter: char) -> Option<Cell> {
    if !letter.is_numeric() {
        return None;
    }
    Some(decimal_value(letter).map_or(Cell::Unknown, Cell::Known))
}

fn digit_runs(text: &str) -> Vec<Vec<Cell>> {
    let mut runs: Vec<Vec<Cell>> = vec![Vec::new()];
    for letter in text.chars() {
        if let Some(found) = cell(letter) {
            if let Some(last) = runs.last_mut() {
                last.push(found);
            }
        } else if letter.is_alphabetic() && runs.last().is_some_and(|last| !last.is_empty()) {
            runs.push(Vec::new());
        }
    }
    runs
}

fn shown_windows(run: &[Cell]) -> impl Iterator<Item = &[Cell]> {
    (0..run.len().saturating_sub(SHOWN_DIGITS.saturating_sub(1)))
        .filter_map(move |start| run.get(start..start.saturating_add(SHOWN_DIGITS)))
}

impl AccountNumbers {
    #[must_use]
    pub fn none() -> Self {
        Self::default()
    }

    pub fn from_numbers<'a, I: IntoIterator<Item = &'a str>>(
        numbers: I,
    ) -> Result<Self, GuardError> {
        let mut patterns = Vec::new();
        let mut remember = |pattern: [u32; SHOWN_DIGITS]| {
            if !patterns.contains(&pattern) {
                patterns.push(pattern);
            }
        };
        for number in numbers {
            let digits: Vec<u32> = digit_runs(number)
                .into_iter()
                .flatten()
                .map(|found| match found {
                    Cell::Known(digit) => Some(digit),
                    Cell::Unknown => None,
                })
                .collect::<Option<Vec<u32>>>()
                .ok_or(GuardError::Malformed)?;
            if digits.len() < MIN_ACCOUNT_DIGITS {
                return Err(GuardError::TooShort);
            }
            let start = digits.len().saturating_sub(SHOWN_DIGITS);
            for window in [digits.get(..SHOWN_DIGITS), digits.get(start..)] {
                let pattern: [u32; SHOWN_DIGITS] = window
                    .and_then(|slice| slice.try_into().ok())
                    .ok_or(GuardError::Malformed)?;
                remember(pattern);
            }
        }
        if patterns.is_empty() {
            return Err(GuardError::Empty);
        }
        Ok(Self { patterns })
    }

    pub fn from_accounts_body(body: &[u8]) -> Result<Self, GuardError> {
        let parsed: Value = serde_json::from_slice(body).map_err(|_error| GuardError::Malformed)?;
        let rows = parsed
            .get("result")
            .and_then(Value::as_array)
            .ok_or(GuardError::Malformed)?;
        let numbers = rows
            .iter()
            .map(|row| row.get("accountNo").and_then(Value::as_str))
            .collect::<Option<Vec<&str>>>()
            .ok_or(GuardError::Malformed)?;
        Self::from_numbers(numbers)
    }

    #[must_use]
    pub fn mentions(&self, text: &str) -> Mention {
        if self.patterns.is_empty() {
            return Mention::Clear;
        }
        let fits = |window: &[Cell], pattern: &[u32; SHOWN_DIGITS]| {
            window
                .iter()
                .zip(pattern)
                .all(|(found, wanted)| match found {
                    Cell::Known(digit) => digit == wanted,
                    Cell::Unknown => true,
                })
        };
        let found = digit_runs(text).iter().any(|run| {
            shown_windows(run).any(|window| self.patterns.iter().any(|known| fits(window, known)))
        });
        if found {
            Mention::Found
        } else {
            Mention::Clear
        }
    }

    #[must_use]
    pub fn mentions_any<'a, I: IntoIterator<Item = &'a str>>(&self, texts: I) -> Mention {
        if texts
            .into_iter()
            .any(|text| self.mentions(text) == Mention::Found)
        {
            Mention::Found
        } else {
            Mention::Clear
        }
    }

    #[must_use]
    pub fn mentions_value(&self, value: &Value) -> Mention {
        let mut texts = Vec::new();
        value_texts(value, &mut texts);
        self.mentions_any(texts.iter().map(String::as_str))
    }
}

fn value_texts(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::String(text) => found.push(text.clone()),
        Value::Number(number) => found.push(number.to_string()),
        Value::Array(items) => items.iter().for_each(|item| value_texts(item, found)),
        Value::Object(fields) => fields.iter().for_each(|(name, item)| {
            found.push(name.clone());
            value_texts(item, found);
        }),
        Value::Null | Value::Bool(_) => {}
    }
}
