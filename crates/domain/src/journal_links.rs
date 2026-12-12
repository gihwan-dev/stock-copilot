use std::collections::{BTreeMap, BTreeSet};

use crate::{DisplayInstrumentName, JournalEntryId, JournalText, KnownMarket, Symbol, Timestamp};

#[cfg(test)]
mod tests;

const LINKS_PER_ENTRY: Limit = Limit(10);
const CODE_CHARS: Limit = Limit(6);
const NAME_MIN_CHARS: Limit = Limit(2);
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Limit(usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Letter(char);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct At(usize);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Folded(String);

impl Folded {
    fn new(text: &str) -> Self {
        Self(text.to_ascii_lowercase())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct KeyBytes(usize);

#[derive(Debug, Clone, Default)]
pub struct JournalSymbolBook {
    codes: BTreeMap<Folded, JournalSymbol>,
    names: BTreeMap<Folded, JournalSymbol>,
    lengths: BTreeMap<Letter, BTreeSet<KeyBytes>>,
}

const SHORT_NAME_PARTICLES: [Letter; 22] = [
    Letter('은'),
    Letter('는'),
    Letter('이'),
    Letter('가'),
    Letter('을'),
    Letter('를'),
    Letter('의'),
    Letter('에'),
    Letter('도'),
    Letter('와'),
    Letter('과'),
    Letter('로'),
    Letter('으'),
    Letter('만'),
    Letter('랑'),
    Letter('께'),
    Letter('부'),
    Letter('까'),
    Letter('처'),
    Letter('보'),
    Letter('하'),
    Letter('엔'),
];

impl JournalSymbolBook {
    #[must_use]
    pub fn new(symbols: Vec<JournalSymbol>) -> Self {
        let mut book = Self::default();
        let code_shaped = |symbol: &Symbol| {
            let text = symbol.as_str();
            text.len() == CODE_CHARS.0
                && text.bytes().all(|byte| byte.is_ascii_alphanumeric())
                && text.bytes().any(|byte| byte.is_ascii_digit())
        };
        for symbol in symbols {
            if symbol.market == KnownMarket::Kr && code_shaped(&symbol.symbol) {
                let _kept = book
                    .codes
                    .entry(Folded::new(symbol.symbol.as_str()))
                    .or_insert_with(|| symbol.clone());
            }
            let key = Folded::new(symbol.name.as_str());
            if key.0.chars().count() >= NAME_MIN_CHARS.0
                && let Some(lead) = key.0.chars().next()
            {
                book.add_name(Letter(lead), key, symbol);
            }
        }
        book
    }

    fn add_name(&mut self, lead: Letter, key: Folded, symbol: JournalSymbol) {
        let _new = self
            .lengths
            .entry(lead)
            .or_default()
            .insert(KeyBytes(key.0.len()));
        let kept = self.names.entry(key).or_insert_with(|| symbol.clone());
        if symbol.symbol < kept.symbol {
            *kept = symbol;
        }
    }

    fn code_at(&self, text: &Folded, start: At) -> Option<(&JournalSymbol, At)> {
        let token: String = text
            .0
            .get(start.0..)
            .unwrap_or("")
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect();
        if token.len() != CODE_CHARS.0 {
            return None;
        }
        let end = start.0.saturating_add(CODE_CHARS.0);
        self.codes
            .get(&Folded(token))
            .map(|symbol| (symbol, At(end)))
    }

    fn name_at(&self, text: &Folded, start: At, lead: Letter) -> Option<(&JournalSymbol, At)> {
        let rest = text.0.get(start.0..).unwrap_or("");
        let hangul = |character| ('가'..='힣').contains(&character);
        self.lengths
            .get(&lead)?
            .iter()
            .rev()
            .find_map(|&KeyBytes(length)| {
                let (key, after) = rest.split_at_checked(length)?;
                let symbol = self.names.get(&Folded(key.to_owned()))?;
                let ends_ascii = key
                    .chars()
                    .last()
                    .is_some_and(|last| last.is_ascii_alphanumeric());
                let next = after.chars().next();
                let next_ascii = next.is_some_and(|character| character.is_ascii_alphanumeric());
                let short = key.chars().count() == NAME_MIN_CHARS.0 && key.chars().all(hangul);
                let open = next.is_none_or(|character| {
                    !hangul(character) || SHORT_NAME_PARTICLES.contains(&Letter(character))
                });
                if (ends_ascii && next_ascii) || (short && !open) {
                    None
                } else {
                    Some((symbol, At(start.0.saturating_add(length))))
                }
            })
    }

    fn hit_at(
        &self,
        text: &Folded,
        index: At,
        before: Option<Letter>,
        character: Letter,
    ) -> Option<(&JournalSymbol, At)> {
        let ascii_start = before.is_none_or(|Letter(prior)| !prior.is_ascii_alphanumeric());
        let word_start = before.is_none_or(|Letter(prior)| !prior.is_alphanumeric());
        let code = (ascii_start && character.0.is_ascii_alphanumeric())
            .then(|| self.code_at(text, index))
            .flatten();
        code.or_else(|| {
            word_start
                .then(|| self.name_at(text, index, character))
                .flatten()
        })
    }

    #[must_use]
    pub fn links(&self, text: &JournalText) -> Vec<JournalSymbol> {
        let folded_text = Folded::new(text.as_str());
        let mut found: Vec<JournalSymbol> = Vec::new();
        let mut previous = None;
        let mut resume = At(0);
        for (index, character) in folded_text.0.char_indices() {
            if found.len() >= LINKS_PER_ENTRY.0 {
                break;
            }
            let before = previous;
            previous = Some(Letter(character));
            if At(index) < resume {
                continue;
            }
            let Some((symbol, end)) =
                self.hit_at(&folded_text, At(index), before, Letter(character))
            else {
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
