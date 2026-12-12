use std::collections::BTreeMap;

use crate::{DisplayInstrumentName, JournalEntryId, JournalText, KnownMarket, Symbol, Timestamp};

#[cfg(test)]
mod tests;

const LINKS_PER_ENTRY: usize = 10;
const CODE_CHARS: usize = 6;
const NAME_MIN_CHARS: usize = 2;
pub const REVIEWS_PER_ENTRY: JournalReviewCount = JournalReviewCount(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct JournalReviewCount(u8);

impl JournalReviewCount {
    #[must_use]
    pub const fn as_u8(&self) -> &u8 {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JournalReviewId(u64);

impl JournalReviewId {
    #[must_use]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn as_u64(&self) -> &u64 {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalReview {
    pub id: JournalReviewId,
    pub entry: JournalEntryId,
    pub text: JournalText,
    pub written_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalSymbol {
    pub market: KnownMarket,
    pub symbol: Symbol,
    pub name: DisplayInstrumentName,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct NameLead(char);

#[derive(Debug, Clone, PartialEq, Eq)]
struct FoldedName(String);

#[derive(Debug, Clone)]
struct BookName {
    key: FoldedName,
    symbol: JournalSymbol,
}

#[derive(Debug, Clone, Default)]
pub struct JournalSymbolBook {
    codes: BTreeMap<Symbol, JournalSymbol>,
    names: BTreeMap<NameLead, Vec<BookName>>,
}

fn folded(text: &str) -> String {
    text.to_ascii_lowercase()
}

fn is_code(symbol: &Symbol) -> bool {
    symbol.as_str().len() == CODE_CHARS
        && symbol
            .as_str()
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric())
        && symbol.as_str().bytes().any(|byte| byte.is_ascii_digit())
}

impl JournalSymbolBook {
    #[must_use]
    pub fn new(symbols: Vec<JournalSymbol>) -> Self {
        let mut book = Self::default();
        for symbol in symbols {
            if symbol.market == KnownMarket::Kr && is_code(&symbol.symbol) {
                let _kept = book
                    .codes
                    .entry(symbol.symbol.normalized_ascii())
                    .or_insert_with(|| symbol.clone());
            }
            let key = folded(symbol.name.as_str());
            if key.chars().count() >= NAME_MIN_CHARS
                && let Some(lead) = key.chars().next()
            {
                book.names
                    .entry(NameLead(lead))
                    .or_default()
                    .push(BookName {
                        key: FoldedName(key),
                        symbol,
                    });
            }
        }
        for bucket in book.names.values_mut() {
            bucket.sort_by(|left, right| {
                right
                    .key
                    .0
                    .len()
                    .cmp(&left.key.0.len())
                    .then_with(|| left.symbol.symbol.cmp(&right.symbol.symbol))
            });
        }
        book
    }

    fn code_at(&self, folded_text: &str, start: usize) -> Option<(&JournalSymbol, usize)> {
        let token: String = folded_text
            .get(start..)?
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect();
        if token.len() != CODE_CHARS {
            return None;
        }
        let code = Symbol::try_new(&token).ok()?.normalized_ascii();
        let end = start.checked_add(CODE_CHARS)?;
        self.codes.get(&code).map(|symbol| (symbol, end))
    }

    fn name_at(
        &self,
        folded_text: &str,
        start: usize,
        lead: char,
    ) -> Option<(&JournalSymbol, usize)> {
        let rest = folded_text.get(start..)?;
        self.names.get(&NameLead(lead))?.iter().find_map(|named| {
            let key = &named.key.0;
            if !rest.starts_with(key.as_str()) {
                return None;
            }
            let ends_ascii = key
                .chars()
                .last()
                .is_some_and(|last| last.is_ascii_alphanumeric());
            let next_ascii = rest
                .get(key.len()..)?
                .chars()
                .next()
                .is_some_and(|next| next.is_ascii_alphanumeric());
            if ends_ascii && next_ascii {
                None
            } else {
                Some((&named.symbol, start.checked_add(key.len())?))
            }
        })
    }

    fn hit_at(
        &self,
        folded_text: &str,
        index: usize,
        before: Option<char>,
        character: char,
    ) -> Option<(&JournalSymbol, usize)> {
        let ascii_start = before.is_none_or(|prior| !prior.is_ascii_alphanumeric());
        let word_start = before.is_none_or(|prior| !prior.is_alphanumeric());
        let code = (ascii_start && character.is_ascii_alphanumeric())
            .then(|| self.code_at(folded_text, index))
            .flatten();
        code.or_else(|| {
            word_start
                .then(|| self.name_at(folded_text, index, character))
                .flatten()
        })
    }

    #[must_use]
    pub fn links(&self, text: &JournalText) -> Vec<JournalSymbol> {
        let folded_text = folded(text.as_str());
        let mut found: Vec<JournalSymbol> = Vec::new();
        let mut previous: Option<char> = None;
        let mut resume = 0;
        for (index, character) in folded_text.char_indices() {
            if found.len() >= LINKS_PER_ENTRY {
                break;
            }
            let before = previous;
            previous = Some(character);
            if index < resume {
                continue;
            }
            let Some((symbol, end)) = self.hit_at(&folded_text, index, before, character) else {
                continue;
            };
            resume = end;
            if !found.iter().any(|known| known.symbol == symbol.symbol) {
                found.push(symbol.clone());
            }
        }
        found
    }
}
