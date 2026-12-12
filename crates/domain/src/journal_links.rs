use std::borrow::Borrow;
use std::collections::{BTreeMap, BTreeSet};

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

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct FoldedName(String);

impl Borrow<str> for FoldedName {
    fn borrow(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct KeyBytes(usize);

#[derive(Debug, Clone, Default)]
pub struct JournalSymbolBook {
    codes: BTreeMap<Symbol, JournalSymbol>,
    names: BTreeMap<FoldedName, JournalSymbol>,
    lengths: BTreeMap<NameLead, BTreeSet<KeyBytes>>,
}

const SHORT_NAME_PARTICLES: [char; 22] = [
    '은', '는', '이', '가', '을', '를', '의', '에', '도', '와', '과', '로', '으', '만', '랑', '께',
    '부', '까', '처', '보', '하', '엔',
];

fn is_hangul(character: char) -> bool {
    ('가'..='힣').contains(&character)
}

fn is_short_hangul(key: &str) -> bool {
    key.chars().count() == NAME_MIN_CHARS && key.chars().all(is_hangul)
}

fn short_name_boundary(next: Option<char>) -> bool {
    next.is_none_or(|character| !is_hangul(character) || SHORT_NAME_PARTICLES.contains(&character))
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
                book.add_name(lead, key, symbol);
            }
        }
        book
    }

    fn add_name(&mut self, lead: char, key: String, symbol: JournalSymbol) {
        let _new = self
            .lengths
            .entry(NameLead(lead))
            .or_default()
            .insert(KeyBytes(key.len()));
        let kept = self
            .names
            .entry(FoldedName(key))
            .or_insert_with(|| symbol.clone());
        if symbol.symbol < kept.symbol {
            *kept = symbol;
        }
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
        self.lengths
            .get(&NameLead(lead))?
            .iter()
            .rev()
            .find_map(|&KeyBytes(length)| {
                let key = rest.get(..length)?;
                let symbol = self.names.get(key)?;
                let ends_ascii = key
                    .chars()
                    .last()
                    .is_some_and(|last| last.is_ascii_alphanumeric());
                let next = rest.get(length..)?.chars().next();
                let next_ascii = next.is_some_and(|character| character.is_ascii_alphanumeric());
                let short_glued = is_short_hangul(key) && !short_name_boundary(next);
                if (ends_ascii && next_ascii) || short_glued {
                    None
                } else {
                    Some((symbol, start.checked_add(length)?))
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
