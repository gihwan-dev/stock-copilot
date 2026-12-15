use std::fmt;

use notion_sink::TextShape;
use serde_json::{Map, Value};

const SHOWN_DIGITS: usize = 6;
const ANY_TAIL_DIGITS: usize = 5;
const TOSS_TAIL_DIGITS: usize = 4;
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
pub enum Origin {
    Toss,
    Feeds,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Free,
    Structured,
}

const STANDARD_SEPARATORS: [char; 13] = [
    '-', '.', '_', '\u{2010}', '\u{2011}', '\u{2012}', '\u{2013}', '\u{2014}', '\u{2015}',
    '\u{2212}', '\u{FE58}', '\u{FE63}', '\u{FF0D}',
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Gap {
    Clean,
    Plain,
    OneLetter,
    Broken,
}

impl Gap {
    fn after(self, letter: char, shape: Shape) -> Self {
        let standard = letter.is_whitespace() || STANDARD_SEPARATORS.contains(&letter);
        let lettered = letter.is_alphabetic();
        match (shape, self) {
            (Shape::Free | Shape::Structured, Self::Broken) => Self::Broken,
            (Shape::Structured, Self::Clean | Self::Plain | Self::OneLetter) => {
                if standard {
                    Self::Plain
                } else {
                    Self::Broken
                }
            }
            (Shape::Free, Self::Clean | Self::Plain) => {
                if lettered {
                    Self::OneLetter
                } else {
                    Self::Plain
                }
            }
            (Shape::Free, Self::OneLetter) => {
                if lettered {
                    Self::Broken
                } else {
                    Self::OneLetter
                }
            }
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Account {
    head: [u32; SHOWN_DIGITS],
    tail: [u32; SHOWN_DIGITS],
}

#[derive(Clone, PartialEq, Eq)]
pub struct AccountNumbers {
    accounts: Vec<Account>,
}

impl fmt::Debug for AccountNumbers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AccountNumbers(<redacted> x{})", self.accounts.len())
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

fn digit_runs(text: &str, shape: Shape) -> Vec<Vec<Cell>> {
    let mut runs: Vec<Vec<Cell>> = vec![Vec::new()];
    let mut gap = Gap::Clean;
    for letter in text.chars() {
        let Some(found) = cell(letter) else {
            gap = gap.after(letter, shape);
            continue;
        };
        match gap {
            Gap::Broken => runs.push(Vec::new()),
            Gap::Clean | Gap::Plain | Gap::OneLetter => {}
        }
        if let Some(last) = runs.last_mut() {
            last.push(found);
        }
        gap = Gap::Clean;
    }
    runs
}

fn fits(window: &[Cell], pattern: &[u32]) -> Option<()> {
    let same = window.len() == pattern.len()
        && window
            .iter()
            .zip(pattern)
            .all(|(found, wanted)| match found {
                Cell::Known(digit) => digit == wanted,
                Cell::Unknown => true,
            });
    same.then_some(())
}

fn anywhere(run: &[Cell], pattern: &[u32]) -> Option<()> {
    (0..=run.len().saturating_sub(pattern.len()))
        .filter_map(|start| run.get(start..start.saturating_add(pattern.len())))
        .find_map(|window| fits(window, pattern))
}

fn at_end(run: &[Cell], pattern: &[u32]) -> Option<()> {
    let start = run.len().checked_sub(pattern.len())?;
    fits(run.get(start..)?, pattern)
}

const fn short_tail(origin: Origin) -> usize {
    match origin {
        Origin::Toss => TOSS_TAIL_DIGITS,
        Origin::Feeds => ANY_TAIL_DIGITS,
    }
}

impl Account {
    fn parse(number: &str) -> Result<Self, GuardError> {
        if !number
            .chars()
            .all(|letter| letter.is_ascii_digit() || letter == '-' || letter == ' ')
        {
            return Err(GuardError::Malformed);
        }
        let digits: Vec<u32> = number
            .chars()
            .filter_map(|letter| letter.to_digit(10))
            .collect();
        if digits.len() < MIN_ACCOUNT_DIGITS {
            return Err(GuardError::TooShort);
        }
        let start = digits.len().saturating_sub(SHOWN_DIGITS);
        let head = digits
            .get(..SHOWN_DIGITS)
            .and_then(|slice| slice.try_into().ok())
            .ok_or(GuardError::Malformed)?;
        let tail = digits
            .get(start..)
            .and_then(|slice| slice.try_into().ok())
            .ok_or(GuardError::Malformed)?;
        Ok(Self { head, tail })
    }

    fn shown_in(&self, run: &[Cell], origin: Origin, shape: Shape) -> Option<()> {
        let short = self
            .tail
            .get(SHOWN_DIGITS.saturating_sub(short_tail(origin))..)
            .unwrap_or(&self.tail);
        anywhere(run, &self.head)
            .or_else(|| anywhere(run, &self.tail))
            .or_else(|| match shape {
                Shape::Free => at_end(run, short),
                Shape::Structured => None,
            })
    }
}

impl AccountNumbers {
    pub fn from_numbers<'a, I: IntoIterator<Item = &'a str>>(
        numbers: I,
    ) -> Result<Self, GuardError> {
        let mut accounts: Vec<Account> = Vec::new();
        for number in numbers {
            let account = Account::parse(number)?;
            if !accounts.contains(&account) {
                accounts.push(account);
            }
        }
        if accounts.is_empty() {
            return Err(GuardError::Empty);
        }
        Ok(Self { accounts })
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
    pub fn mentions(&self, text: &str, origin: Origin, shape: Shape) -> Mention {
        digit_runs(text, shape)
            .iter()
            .find_map(|run| {
                self.accounts
                    .iter()
                    .find_map(|account| account.shown_in(run, origin, shape))
            })
            .map_or(Mention::Clear, |()| Mention::Found)
    }

    #[must_use]
    pub fn mentions_any<'a, I: IntoIterator<Item = (Shape, &'a str)>>(
        &self,
        texts: I,
        origin: Origin,
    ) -> Mention {
        for (shape, text) in texts {
            match self.mentions(text, origin, shape) {
                Mention::Found => return Mention::Found,
                Mention::Clear => {}
            }
        }
        Mention::Clear
    }

    #[must_use]
    pub fn mentions_value<F: Fn(&Map<String, Value>, &str) -> Shape>(
        &self,
        value: &Value,
        origin: Origin,
        shape_of: F,
    ) -> Mention {
        let mut texts = Vec::new();
        value_texts(value, Shape::Free, &shape_of, &mut texts);
        self.mentions_any(
            texts.iter().map(|(shape, text)| (*shape, text.as_str())),
            origin,
        )
    }
}

#[must_use]
pub const fn guard_shape(shape: TextShape) -> Shape {
    match shape {
        TextShape::Free => Shape::Free,
        TextShape::Structured => Shape::Structured,
    }
}

fn value_texts<F: Fn(&Map<String, Value>, &str) -> Shape>(
    value: &Value,
    shape: Shape,
    shape_of: &F,
    found: &mut Vec<(Shape, String)>,
) {
    match value {
        Value::String(text) => found.push((shape, text.clone())),
        Value::Number(number) => found.push((shape, number.to_string())),
        Value::Array(items) => {
            for item in items {
                value_texts(item, shape, shape_of, found);
            }
        }
        Value::Object(fields) => {
            for (name, item) in fields {
                found.push((Shape::Structured, name.clone()));
                value_texts(item, shape_of(fields, name), shape_of, found);
            }
        }
        Value::Null | Value::Bool(_) => {}
    }
}
