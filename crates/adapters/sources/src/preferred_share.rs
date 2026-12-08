use std::collections::BTreeMap;

use domain::{
    CommonShare, ExcludedSecurityType, KnownMarket, ListingStatus, MasterInstrument, Symbol,
};

const MIN_ISSUER_STEM_CHARS: usize = 2;
const MIN_UNPREFIXED_STEM_CHARS: usize = 3;
const KRX_SYMBOL_PREFIX_LEN: usize = 5;
const PREFERRED_TAGS: [&str; 3] = ["(전환)", "(신형)", "(구형)"];

fn normalize_stem(raw: &str) -> String {
    raw.chars()
        .filter(|ch| !ch.is_whitespace())
        .map(|ch| ch.to_ascii_lowercase())
        .collect()
}

fn strip_preferred_tag(raw: &str) -> &str {
    let trimmed = raw.trim();
    for tag in PREFERRED_TAGS {
        if let Some(rest) = trimmed.strip_suffix(tag) {
            return rest.trim_end();
        }
    }
    trimmed
}

fn strip_preferred_suffix(raw: &str) -> Option<&str> {
    let without_tag = strip_preferred_tag(raw);
    let before_b = without_tag
        .strip_suffix('B')
        .or_else(|| without_tag.strip_suffix('b'))
        .filter(|prefix| prefix.ends_with('우'))
        .unwrap_or(without_tag);
    before_b.strip_suffix('우').map(str::trim_end)
}

#[must_use]
pub fn preferred_issuer_stems(name: &str) -> Vec<String> {
    let Some(raw_stem) = strip_preferred_suffix(name) else {
        return Vec::new();
    };
    let mut stems = Vec::new();
    let exact = normalize_stem(raw_stem);
    if exact.chars().count() >= MIN_ISSUER_STEM_CHARS {
        stems.push(exact);
    }
    let without_series = raw_stem
        .strip_suffix(|ch: char| ('1'..='9').contains(&ch))
        .map(str::trim_end);
    if let Some(base) = without_series {
        let normalized = normalize_stem(base);
        if normalized.chars().count() >= MIN_ISSUER_STEM_CHARS && !stems.contains(&normalized) {
            stems.push(normalized);
        }
    }
    stems
}

fn is_korean_stock(instrument: &MasterInstrument) -> bool {
    instrument
        .quote_instrument()
        .is_ok_and(|quote| *quote.market() == KnownMarket::Kr)
        && instrument.row().security_type.known() == Some(ExcludedSecurityType::Stock)
}

fn symbol_prefix(symbol: &Symbol) -> Option<&str> {
    symbol.as_str().get(..KRX_SYMBOL_PREFIX_LEN)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PrefixOwnership {
    Occupied,
    Free,
}

fn select_common_for_stem<'a>(
    stem: &str,
    pref_prefix: Option<&str>,
    prefix_ownership: PrefixOwnership,
    common_stocks: &[&'a MasterInstrument],
) -> Option<&'a MasterInstrument> {
    let matched: Vec<&'a MasterInstrument> = common_stocks
        .iter()
        .copied()
        .filter(|candidate| normalize_stem(candidate.row().name.as_str()) == stem)
        .collect();
    if matched.is_empty() {
        return None;
    }
    let by_prefix: Vec<&'a MasterInstrument> = matched
        .iter()
        .copied()
        .filter(|candidate| symbol_prefix(&candidate.row().symbol) == pref_prefix)
        .collect();
    if let [single] = by_prefix.as_slice() {
        return Some(*single);
    }
    if by_prefix.len() > 1_usize || prefix_ownership == PrefixOwnership::Occupied {
        return None;
    }
    if stem.chars().count() < MIN_UNPREFIXED_STEM_CHARS {
        return None;
    }
    match matched.as_slice() {
        [single] => Some(*single),
        _ => None,
    }
}

#[must_use]
pub fn resolve_korean_parent_common_share<'a>(
    preferred: &MasterInstrument,
    instruments: &'a [MasterInstrument],
) -> Option<&'a MasterInstrument> {
    if !is_korean_stock(preferred) || preferred.row().common_share != CommonShare::Other {
        return None;
    }
    let stems = preferred_issuer_stems(preferred.row().name.as_str());
    if stems.is_empty() {
        return None;
    }
    let pref_symbol = &preferred.row().symbol;
    let pref_prefix = symbol_prefix(pref_symbol);
    let common_stocks: Vec<&'a MasterInstrument> = instruments
        .iter()
        .filter(|candidate| {
            is_korean_stock(candidate)
                && candidate.row().common_share == CommonShare::Common
                && candidate.row().listing_status != ListingStatus::Delisted
                && candidate.row().symbol != *pref_symbol
        })
        .collect();
    let prefix_ownership = if pref_prefix.is_some()
        && common_stocks
            .iter()
            .any(|candidate| symbol_prefix(&candidate.row().symbol) == pref_prefix)
    {
        PrefixOwnership::Occupied
    } else {
        PrefixOwnership::Free
    };
    for stem in &stems {
        let has_name_match = common_stocks
            .iter()
            .any(|candidate| normalize_stem(candidate.row().name.as_str()) == *stem);
        if has_name_match {
            return select_common_for_stem(stem, pref_prefix, prefix_ownership, &common_stocks);
        }
    }
    None
}

#[must_use]
pub fn korean_preferred_parent_map(instruments: &[MasterInstrument]) -> BTreeMap<Symbol, Symbol> {
    let mut map = BTreeMap::new();
    for instrument in instruments {
        if let Some(parent) = resolve_korean_parent_common_share(instrument, instruments) {
            let _previous =
                map.insert(instrument.row().symbol.clone(), parent.row().symbol.clone());
        }
    }
    map
}
