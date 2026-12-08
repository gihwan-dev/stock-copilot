use std::collections::BTreeMap;

use crate::{
    CommonShare, DisplayInstrumentName, ExcludedSecurityType, KnownMarket, ListingStatus,
    MasterInstrument, Symbol,
};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct IssuerStem(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StemLength {
    Short,
    Distinct,
}

impl IssuerStem {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn from_display_name(name: &DisplayInstrumentName) -> Self {
        Self(
            name.as_str()
                .chars()
                .filter(|ch| !ch.is_whitespace())
                .map(|ch| ch.to_ascii_lowercase())
                .collect(),
        )
    }

    fn length_kind(&self) -> StemLength {
        if self.0.chars().count() < 3_usize {
            StemLength::Short
        } else {
            StemLength::Distinct
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct KrxSymbolPrefix(String);

impl KrxSymbolPrefix {
    fn from_symbol(symbol: &Symbol) -> Option<Self> {
        symbol.as_str().get(..5_usize).map(str::to_owned).map(Self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KoreanStockKind {
    Stock,
    Other,
}

fn korean_stock_kind(instrument: &MasterInstrument) -> KoreanStockKind {
    let is_kr = instrument
        .quote_instrument()
        .is_ok_and(|quote| *quote.market() == KnownMarket::Kr);
    if is_kr && instrument.row().security_type.known() == Some(ExcludedSecurityType::Stock) {
        KoreanStockKind::Stock
    } else {
        KoreanStockKind::Other
    }
}

#[must_use]
pub fn preferred_issuer_stems(name: &DisplayInstrumentName) -> Vec<IssuerStem> {
    let trimmed = name.as_str().trim();
    let without_tag = ["(전환)", "(신형)", "(구형)"]
        .into_iter()
        .find_map(|tag| trimmed.strip_suffix(tag).map(str::trim_end))
        .unwrap_or(trimmed);
    let before_b = without_tag
        .strip_suffix('B')
        .or_else(|| without_tag.strip_suffix('b'))
        .filter(|prefix| prefix.ends_with('우'))
        .unwrap_or(without_tag);
    let Some(raw_stem) = before_b.strip_suffix('우').map(str::trim_end) else {
        return Vec::new();
    };
    let normalize = |raw: &str| -> String {
        raw.chars()
            .filter(|ch| !ch.is_whitespace())
            .map(|ch| ch.to_ascii_lowercase())
            .collect()
    };
    let mut stems = Vec::new();
    let exact = normalize(raw_stem);
    if exact.chars().count() >= 2_usize {
        stems.push(IssuerStem(exact));
    }
    let without_series = raw_stem
        .strip_suffix(|ch: char| ('1'..='9').contains(&ch))
        .map(str::trim_end);
    if let Some(base) = without_series {
        let normalized = normalize(base);
        let candidate = IssuerStem(normalized);
        if candidate.as_str().chars().count() >= 2_usize && !stems.contains(&candidate) {
            stems.push(candidate);
        }
    }
    stems
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PrefixOwnership {
    Occupied,
    Free,
}

fn select_common_for_stem<'a>(
    stem: &IssuerStem,
    pref_prefix: Option<&KrxSymbolPrefix>,
    prefix_ownership: PrefixOwnership,
    common_stocks: &[&'a MasterInstrument],
) -> Option<&'a MasterInstrument> {
    let matched: Vec<&'a MasterInstrument> = common_stocks
        .iter()
        .copied()
        .filter(|candidate| IssuerStem::from_display_name(&candidate.row().name) == *stem)
        .collect();
    if matched.is_empty() {
        return None;
    }
    let by_prefix: Vec<&'a MasterInstrument> = matched
        .iter()
        .copied()
        .filter(|candidate| {
            KrxSymbolPrefix::from_symbol(&candidate.row().symbol).as_ref() == pref_prefix
        })
        .collect();
    if let [single] = by_prefix.as_slice() {
        return Some(*single);
    }
    if by_prefix.len() > 1_usize || prefix_ownership == PrefixOwnership::Occupied {
        return None;
    }
    if stem.length_kind() == StemLength::Short {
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
    if korean_stock_kind(preferred) != KoreanStockKind::Stock
        || preferred.row().common_share != CommonShare::Other
    {
        return None;
    }
    let stems = preferred_issuer_stems(&preferred.row().name);
    if stems.is_empty() {
        return None;
    }
    let pref_symbol = &preferred.row().symbol;
    let pref_prefix = KrxSymbolPrefix::from_symbol(pref_symbol);
    let common_stocks: Vec<&'a MasterInstrument> = instruments
        .iter()
        .filter(|candidate| {
            korean_stock_kind(candidate) == KoreanStockKind::Stock
                && candidate.row().common_share == CommonShare::Common
                && candidate.row().listing_status != ListingStatus::Delisted
                && candidate.row().symbol != *pref_symbol
        })
        .collect();
    let prefix_ownership = if pref_prefix.is_some()
        && common_stocks
            .iter()
            .any(|candidate| KrxSymbolPrefix::from_symbol(&candidate.row().symbol) == pref_prefix)
    {
        PrefixOwnership::Occupied
    } else {
        PrefixOwnership::Free
    };
    for stem in &stems {
        let has_name_match = common_stocks
            .iter()
            .any(|candidate| IssuerStem::from_display_name(&candidate.row().name) == *stem);
        if has_name_match {
            return select_common_for_stem(
                stem,
                pref_prefix.as_ref(),
                prefix_ownership,
                &common_stocks,
            );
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
