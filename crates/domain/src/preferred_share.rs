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
    fn from_symbol(symbol: &Symbol) -> Self {
        Self(symbol.as_str().chars().take(5_usize).collect())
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
        .is_ok_and(|quote| match quote.market() {
            KnownMarket::Kr => true,
            KnownMarket::Us => false,
        });
    if !is_kr {
        return KoreanStockKind::Other;
    }
    match instrument.row().security_type.known() {
        Some(ExcludedSecurityType::Stock) => KoreanStockKind::Stock,
        Some(
            ExcludedSecurityType::ForeignStock
            | ExcludedSecurityType::DepositaryReceipt
            | ExcludedSecurityType::InfrastructureFund
            | ExcludedSecurityType::Reit
            | ExcludedSecurityType::Etf
            | ExcludedSecurityType::ForeignEtf
            | ExcludedSecurityType::Etn
            | ExcludedSecurityType::StockWarrants,
        )
        | None => KoreanStockKind::Other,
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
        if candidate.as_str().chars().count() >= 2_usize {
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
    pref_prefix: &KrxSymbolPrefix,
    prefix_ownership: PrefixOwnership,
    matched: &[&'a MasterInstrument],
) -> Option<&'a MasterInstrument> {
    let by_prefix: Vec<&'a MasterInstrument> = matched
        .iter()
        .copied()
        .filter(|candidate| KrxSymbolPrefix::from_symbol(&candidate.row().symbol) == *pref_prefix)
        .collect();
    if let [single] = by_prefix.as_slice() {
        return Some(*single);
    }
    let prefix_occupied = match prefix_ownership {
        PrefixOwnership::Occupied => true,
        PrefixOwnership::Free => false,
    };
    if by_prefix.len() > 1_usize || prefix_occupied {
        return None;
    }
    match stem.length_kind() {
        StemLength::Short => return None,
        StemLength::Distinct => {}
    }
    match matched {
        [single] => Some(*single),
        _ => None,
    }
}

#[must_use]
pub fn resolve_korean_parent_common_share<'a>(
    preferred: &MasterInstrument,
    instruments: &'a [MasterInstrument],
) -> Option<&'a MasterInstrument> {
    match (korean_stock_kind(preferred), preferred.row().common_share) {
        (KoreanStockKind::Stock, CommonShare::Other) => {}
        (KoreanStockKind::Other, CommonShare::Common | CommonShare::Other)
        | (KoreanStockKind::Stock, CommonShare::Common) => return None,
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
            let is_common = match (
                korean_stock_kind(candidate),
                candidate.row().common_share,
                candidate.row().listing_status,
            ) {
                (
                    KoreanStockKind::Stock,
                    CommonShare::Common,
                    ListingStatus::Scheduled | ListingStatus::Active,
                ) => true,
                (
                    KoreanStockKind::Other,
                    CommonShare::Common | CommonShare::Other,
                    ListingStatus::Scheduled | ListingStatus::Active | ListingStatus::Delisted,
                )
                | (
                    KoreanStockKind::Stock,
                    CommonShare::Other,
                    ListingStatus::Scheduled | ListingStatus::Active | ListingStatus::Delisted,
                )
                | (KoreanStockKind::Stock, CommonShare::Common, ListingStatus::Delisted) => false,
            };
            is_common && candidate.row().symbol != *pref_symbol
        })
        .collect();
    let prefix_ownership = if common_stocks
        .iter()
        .any(|candidate| KrxSymbolPrefix::from_symbol(&candidate.row().symbol) == pref_prefix)
    {
        PrefixOwnership::Occupied
    } else {
        PrefixOwnership::Free
    };
    for stem in &stems {
        let matched: Vec<&'a MasterInstrument> = common_stocks
            .iter()
            .copied()
            .filter(|candidate| IssuerStem::from_display_name(&candidate.row().name) == *stem)
            .collect();
        if !matched.is_empty() {
            return select_common_for_stem(stem, &pref_prefix, prefix_ownership, &matched);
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
