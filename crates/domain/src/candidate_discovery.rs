use crate::{
    CommonShare, Currency, EvidenceKind, ExcludedSecurityType, KnownMarket, LiquidationTrading,
    MasterInstrument, MasterTradingState, Money, RankingKind, SectorId, StockWarning,
    StockWarnings, Symbol,
};
use rust_decimal::Decimal;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoverySource {
    Ranking(RankingKind),
    Sector(SectorId),
    Supply,
    Disclosure,
    News,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceGrounds {
    Substantive,
    MarketOnly,
    Absent,
}

impl EvidenceGrounds {
    #[must_use]
    pub fn of(kinds: &[EvidenceKind]) -> Self {
        let mut grounds = Self::Absent;
        for kind in kinds {
            match *kind {
                EvidenceKind::Disclosure | EvidenceKind::Financials | EvidenceKind::News => {
                    return Self::Substantive;
                }
                EvidenceKind::Quote | EvidenceKind::Supply => grounds = Self::MarketOnly,
                EvidenceKind::Thesis | EvidenceKind::InvestorProfile | EvidenceKind::Web => {}
            }
        }
        grounds
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscoveryExclusion {
    NotStock,
    NotCommonShare,
    Liquidation,
    NotTrading,
    Cautioned,
}

#[must_use]
pub fn warning_exclusion(warnings: &StockWarnings) -> Option<DiscoveryExclusion> {
    warnings
        .warnings()
        .iter()
        .find_map(|warning| match warning {
            StockWarning::LiquidationTrading => Some(DiscoveryExclusion::Liquidation),
            StockWarning::Overheated
            | StockWarning::InvestmentWarning
            | StockWarning::InvestmentRisk
            | StockWarning::StockWarrants
            | StockWarning::Unknown(_) => Some(DiscoveryExclusion::Cautioned),
            StockWarning::ViStaticAndDynamic | StockWarning::ViStatic | StockWarning::ViDynamic => {
                None
            }
        })
}

#[must_use]
pub fn discovery_exclusion(master: &MasterInstrument) -> Option<DiscoveryExclusion> {
    let row = master.row();
    match row.security_type.known() {
        Some(
            ExcludedSecurityType::Stock
            | ExcludedSecurityType::ForeignStock
            | ExcludedSecurityType::DepositaryReceipt,
        ) => {}
        Some(
            ExcludedSecurityType::InfrastructureFund
            | ExcludedSecurityType::Reit
            | ExcludedSecurityType::Etf
            | ExcludedSecurityType::ForeignEtf
            | ExcludedSecurityType::Etn
            | ExcludedSecurityType::StockWarrants,
        )
        | None => return Some(DiscoveryExclusion::NotStock),
    }
    if row.common_share == CommonShare::Other {
        return Some(DiscoveryExclusion::NotCommonShare);
    }
    if row
        .korean_detail
        .is_some_and(|detail| detail.liquidation == LiquidationTrading::Liquidation)
    {
        return Some(DiscoveryExclusion::Liquidation);
    }
    match master.trading_state() {
        MasterTradingState::Trading => None,
        MasterTradingState::Suspended => Some(DiscoveryExclusion::NotTrading),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CapBand {
    Large,
    Mid,
    Small,
}

impl CapBand {
    #[must_use]
    pub fn of(market_cap: Option<Money>) -> Self {
        let Some(value) = market_cap.filter(|money| money.currency() == Currency::Krw) else {
            return Self::Small;
        };
        let amount = value.amount().as_decimal();
        if amount >= Decimal::from(10_000_000_000_000_i64) {
            Self::Large
        } else if amount >= Decimal::from(1_000_000_000_000_i64) {
            Self::Mid
        } else {
            Self::Small
        }
    }

    #[must_use]
    pub fn of_market(market_cap: Option<Money>) -> Self {
        let Some(value) = market_cap else {
            return Self::Small;
        };
        let amount = value.amount().as_decimal();
        match value.currency() {
            Currency::Krw => {
                if amount >= Decimal::from(10_000_000_000_000_i64) {
                    Self::Large
                } else if amount >= Decimal::from(1_000_000_000_000_i64) {
                    Self::Mid
                } else {
                    Self::Small
                }
            }
            Currency::Usd => {
                if amount >= Decimal::from(10_000_000_000_i64) {
                    Self::Large
                } else if amount >= Decimal::from(2_000_000_000_i64) {
                    Self::Mid
                } else {
                    Self::Small
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryInput {
    pub symbol: Symbol,
    pub source: DiscoverySource,
    pub market_cap: Option<Money>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryCandidate {
    symbol: Symbol,
    sources: Vec<DiscoverySource>,
    band: CapBand,
}

impl DiscoveryCandidate {
    #[must_use]
    pub const fn symbol(&self) -> &Symbol {
        &self.symbol
    }
    #[must_use]
    pub fn sources(&self) -> &[DiscoverySource] {
        &self.sources
    }
    #[must_use]
    pub const fn band(&self) -> CapBand {
        self.band
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiscoverySlots(u8);

impl DiscoverySlots {
    #[must_use]
    pub const fn new(value: u8) -> Self {
        Self(value)
    }
    #[must_use]
    pub const fn as_u8(&self) -> &u8 {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiscoveryQuota {
    pub large: DiscoverySlots,
    pub mid: DiscoverySlots,
    pub small: DiscoverySlots,
}

impl DiscoveryQuota {
    pub const DEFAULT: Self = Self {
        large: DiscoverySlots(2),
        mid: DiscoverySlots(3),
        small: DiscoverySlots(3),
    };
    const fn slots(self, band: CapBand) -> DiscoverySlots {
        match band {
            CapBand::Large => self.large,
            CapBand::Mid => self.mid,
            CapBand::Small => self.small,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiscoverySeed(u64);

impl DiscoverySeed {
    #[must_use]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }
}

fn merge(inputs: &[DiscoveryInput], skip: &BTreeSet<Symbol>) -> Vec<DiscoveryCandidate> {
    let mut merged: Vec<(DiscoveryCandidate, Option<Money>)> = Vec::new();
    for input in inputs {
        if skip.contains(&input.symbol) {
            continue;
        }
        match merged
            .iter_mut()
            .find(|(candidate, _cap)| candidate.symbol == input.symbol)
        {
            Some((candidate, cap)) => {
                if !candidate.sources.contains(&input.source) {
                    candidate.sources.push(input.source.clone());
                }
                if cap.is_none() {
                    *cap = input.market_cap;
                }
            }
            None => merged.push((
                DiscoveryCandidate {
                    symbol: input.symbol.clone(),
                    sources: vec![input.source.clone()],
                    band: CapBand::Small,
                },
                input.market_cap,
            )),
        }
    }
    merged
        .into_iter()
        .map(|(mut candidate, cap)| {
            candidate.band = CapBand::of(cap);
            candidate
        })
        .collect()
}

fn shuffle(items: &mut [DiscoveryCandidate], seed: DiscoverySeed) {
    items.sort_by_cached_key(|candidate| {
        let mut state = seed.0 ^ 0xCBF2_9CE4_8422_2325;
        for byte in candidate.symbol.as_str().bytes() {
            state ^= u64::from(byte);
            state = state.wrapping_mul(0x0100_0000_01B3);
        }
        state ^= state >> 33_u32;
        state = state.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
        state ^= state >> 33_u32;
        (state, candidate.symbol.clone())
    });
}

#[must_use]
pub fn select_discovery_candidates(
    inputs: &[DiscoveryInput],
    skip: &BTreeSet<Symbol>,
    quota: DiscoveryQuota,
    seed: DiscoverySeed,
) -> Vec<DiscoveryCandidate> {
    let mut merged = merge(inputs, skip);
    merged.sort_by_key(|candidate| std::cmp::Reverse(candidate.sources.len()));
    let mut chosen = Vec::new();
    for band in [CapBand::Large, CapBand::Mid, CapBand::Small] {
        let limit = usize::from(*quota.slots(band).as_u8());
        chosen.extend(
            merged
                .iter()
                .filter(|candidate| candidate.band == band)
                .take(limit)
                .cloned(),
        );
    }
    shuffle(&mut chosen, seed);
    chosen
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SectorCapLimit(u8);

impl SectorCapLimit {
    pub const DEFAULT: Self = Self(2);

    #[must_use]
    pub const fn new(value: u8) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn as_u8(&self) -> &u8 {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiversifiedDiscoveryInput {
    pub symbol: Symbol,
    pub market: KnownMarket,
    pub source: DiscoverySource,
    pub market_cap: Option<Money>,
    pub sector: Option<SectorId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiversifiedDiscoveryConfig {
    pub kr_quota: DiscoveryQuota,
    pub us_quota: DiscoveryQuota,
    pub max_per_sector: SectorCapLimit,
}

impl DiversifiedDiscoveryConfig {
    pub const DEFAULT: Self = Self {
        kr_quota: DiscoveryQuota {
            large: DiscoverySlots(3),
            mid: DiscoverySlots(2),
            small: DiscoverySlots(3),
        },
        us_quota: DiscoveryQuota {
            large: DiscoverySlots(3),
            mid: DiscoverySlots(2),
            small: DiscoverySlots(1),
        },
        max_per_sector: SectorCapLimit::DEFAULT,
    };

    const fn quota_for(self, market: KnownMarket) -> DiscoveryQuota {
        match market {
            KnownMarket::Kr => self.kr_quota,
            KnownMarket::Us => self.us_quota,
        }
    }
}

struct MergedDiversified {
    candidate: DiscoveryCandidate,
    market: KnownMarket,
    sector: Option<SectorId>,
    market_cap: Option<Money>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct CandidateOrderKey(u64);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct SectorPickCount(usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PickOutcome {
    Picked,
    Skipped,
}

fn candidate_hash(symbol: &Symbol, seed: DiscoverySeed) -> CandidateOrderKey {
    let mut state = seed.0 ^ 0xCBF2_9CE4_8422_2325;
    for byte in symbol.as_str().bytes() {
        state ^= u64::from(byte);
        state = state.wrapping_mul(0x0100_0000_01B3);
    }
    state ^= state >> 33_u32;
    state = state.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    state ^= state >> 33_u32;
    CandidateOrderKey(state)
}

fn sector_from_input(input: &DiversifiedDiscoveryInput) -> Option<SectorId> {
    input.sector.clone().or_else(|| match &input.source {
        DiscoverySource::Sector(id) => Some(id.clone()),
        DiscoverySource::Ranking(_)
        | DiscoverySource::Supply
        | DiscoverySource::Disclosure
        | DiscoverySource::News => None,
    })
}

fn merge_diversified(
    inputs: &[DiversifiedDiscoveryInput],
    skip: &BTreeSet<Symbol>,
) -> Vec<MergedDiversified> {
    let mut merged: Vec<MergedDiversified> = Vec::new();
    for input in inputs {
        if skip.contains(&input.symbol) {
            continue;
        }
        let sector = sector_from_input(input);
        match merged
            .iter_mut()
            .find(|entry| entry.candidate.symbol == input.symbol)
        {
            Some(entry) => {
                if !entry.candidate.sources.contains(&input.source) {
                    entry.candidate.sources.push(input.source.clone());
                }
                if entry.market_cap.is_none() {
                    entry.market_cap = input.market_cap;
                }
                if entry.sector.is_none() {
                    entry.sector = sector;
                }
            }
            None => merged.push(MergedDiversified {
                candidate: DiscoveryCandidate {
                    symbol: input.symbol.clone(),
                    sources: vec![input.source.clone()],
                    band: CapBand::Small,
                },
                market: input.market,
                sector,
                market_cap: input.market_cap,
            }),
        }
    }
    for entry in &mut merged {
        entry.candidate.band = CapBand::of_market(entry.market_cap);
    }
    merged
}

fn try_pick_diversified(
    entry: &MergedDiversified,
    max_per_sector: SectorCapLimit,
    sector_counts: &mut BTreeMap<SectorId, SectorPickCount>,
    picked_symbols: &mut BTreeSet<Symbol>,
    chosen: &mut Vec<DiscoveryCandidate>,
) -> PickOutcome {
    let cap = usize::from(*max_per_sector.as_u8());
    if picked_symbols.contains(&entry.candidate.symbol) {
        return PickOutcome::Skipped;
    }
    if let Some(sector) = &entry.sector
        && sector_counts
            .get(sector)
            .is_some_and(|count| count.0 >= cap)
    {
        return PickOutcome::Skipped;
    }
    if let Some(sector) = &entry.sector {
        let count = sector_counts.entry(sector.clone()).or_default();
        count.0 = count.0.saturating_add(1);
    }
    let _inserted = picked_symbols.insert(entry.candidate.symbol.clone());
    chosen.push(entry.candidate.clone());
    PickOutcome::Picked
}

fn take_market_diversified(
    entries: &[MergedDiversified],
    market: KnownMarket,
    quota: DiscoveryQuota,
    max_per_sector: SectorCapLimit,
    seed: DiscoverySeed,
) -> Vec<DiscoveryCandidate> {
    let mut pool: Vec<&MergedDiversified> = entries
        .iter()
        .filter(|entry| entry.market == market)
        .collect();
    pool.sort_by_cached_key(|entry| {
        (
            std::cmp::Reverse(entry.candidate.sources.len()),
            candidate_hash(&entry.candidate.symbol, seed),
            entry.candidate.symbol.clone(),
        )
    });
    let total_limit = usize::from(*quota.large.as_u8())
        .saturating_add(usize::from(*quota.mid.as_u8()))
        .saturating_add(usize::from(*quota.small.as_u8()));
    let mut sector_counts: BTreeMap<SectorId, SectorPickCount> = BTreeMap::new();
    let mut picked_symbols: BTreeSet<Symbol> = BTreeSet::new();
    let mut chosen: Vec<DiscoveryCandidate> = Vec::new();
    for band in [CapBand::Large, CapBand::Mid, CapBand::Small] {
        let mut remaining = usize::from(*quota.slots(band).as_u8());
        for entry in &pool {
            if remaining == 0 {
                break;
            }
            if entry.candidate.band == band
                && try_pick_diversified(
                    entry,
                    max_per_sector,
                    &mut sector_counts,
                    &mut picked_symbols,
                    &mut chosen,
                ) == PickOutcome::Picked
            {
                remaining = remaining.saturating_sub(1);
            }
        }
    }
    for entry in &pool {
        if chosen.len() >= total_limit {
            break;
        }
        if entry.candidate.band != CapBand::Small {
            let _picked = try_pick_diversified(
                entry,
                max_per_sector,
                &mut sector_counts,
                &mut picked_symbols,
                &mut chosen,
            );
        }
    }
    chosen
}

#[must_use]
pub fn select_diversified_candidates(
    inputs: &[DiversifiedDiscoveryInput],
    skip: &BTreeSet<Symbol>,
    config: DiversifiedDiscoveryConfig,
    seed: DiscoverySeed,
) -> Vec<DiscoveryCandidate> {
    let merged = merge_diversified(inputs, skip);
    let kr = take_market_diversified(
        &merged,
        KnownMarket::Kr,
        config.quota_for(KnownMarket::Kr),
        config.max_per_sector,
        seed,
    );
    let us = take_market_diversified(
        &merged,
        KnownMarket::Us,
        config.quota_for(KnownMarket::Us),
        config.max_per_sector,
        seed,
    );
    let mut interleaved = Vec::with_capacity(kr.len().saturating_add(us.len()));
    let mut kr_iter = kr.into_iter();
    let mut us_iter = us.into_iter();
    loop {
        match (kr_iter.next(), us_iter.next()) {
            (Some(kr_item), Some(us_item)) => {
                interleaved.push(kr_item);
                interleaved.push(us_item);
            }
            (Some(kr_item), None) => interleaved.push(kr_item),
            (None, Some(us_item)) => interleaved.push(us_item),
            (None, None) => break,
        }
    }
    interleaved
}

#[cfg(test)]
mod tests {
    use super::{
        CapBand, DiscoveryInput, DiscoveryQuota, DiscoverySeed, DiscoverySlots, DiscoverySource,
        select_discovery_candidates,
    };
    use crate::{Currency, Money, NumericInput, RankingKind, SectorId, Symbol};
    use proptest::prelude::{ProptestConfig, any};
    use proptest::{prop_assert_eq, proptest};
    use std::collections::BTreeSet;

    fn krw(value: &str) -> Money {
        Money::parse(&NumericInput::try_new(value).expect("입력"), Currency::Krw).expect("금액")
    }
    fn symbol(value: &str) -> Symbol {
        Symbol::try_new(value).expect("심볼")
    }
    fn input(name: &str, source: DiscoverySource, cap: Option<Money>) -> DiscoveryInput {
        DiscoveryInput {
            symbol: symbol(name),
            source,
            market_cap: cap,
        }
    }
    fn ranking() -> DiscoverySource {
        DiscoverySource::Ranking(RankingKind::from_code(
            &crate::MasterCode::try_new("TRADING_VALUE").expect("코드"),
        ))
    }
    fn sector() -> DiscoverySource {
        DiscoverySource::Sector(SectorId::try_new("semis").expect("섹터"))
    }
    fn quota(large: u8, mid: u8, small: u8) -> DiscoveryQuota {
        DiscoveryQuota {
            large: DiscoverySlots::new(large),
            mid: DiscoverySlots::new(mid),
            small: DiscoverySlots::new(small),
        }
    }

    #[test]
    fn cap_bands_use_krw_thresholds_and_unknown_is_small() {
        assert_eq!(CapBand::of(Some(krw("10000000000000"))), CapBand::Large);
        assert_eq!(CapBand::of(Some(krw("9999999999999"))), CapBand::Mid);
        assert_eq!(CapBand::of(Some(krw("1000000000000"))), CapBand::Mid);
        assert_eq!(CapBand::of(Some(krw("999999999999"))), CapBand::Small);
        assert_eq!(CapBand::of(None), CapBand::Small);
        let usd = Money::parse(
            &NumericInput::try_new("99999999999999").expect("입력"),
            Currency::Usd,
        )
        .ok();
        assert_eq!(CapBand::of(usd), CapBand::Small);
    }

    #[test]
    fn duplicates_merge_sources_known_symbols_are_skipped_and_bands_are_capped() {
        let inputs = vec![
            input("BIG1", ranking(), Some(krw("20000000000000"))),
            input("BIG2", ranking(), Some(krw("30000000000000"))),
            input("BIG1", sector(), None),
            input("BIG3", DiscoverySource::Supply, Some(krw("40000000000000"))),
            input("MID1", sector(), Some(krw("2000000000000"))),
            input("HELD", ranking(), Some(krw("2000000000000"))),
            input("TINY", DiscoverySource::Supply, None),
            input("TINY", DiscoverySource::Supply, None),
        ];
        let skip = BTreeSet::from([symbol("HELD")]);
        let chosen =
            select_discovery_candidates(&inputs, &skip, quota(2, 1, 1), DiscoverySeed::new(7));
        let mut names: Vec<_> = chosen
            .iter()
            .map(|candidate| candidate.symbol().clone())
            .collect();
        names.sort();
        assert_eq!(
            names,
            vec![
                symbol("BIG1"),
                symbol("BIG2"),
                symbol("MID1"),
                symbol("TINY")
            ]
        );
        let big = chosen
            .iter()
            .find(|candidate| candidate.symbol() == &symbol("BIG1"))
            .expect("BIG1");
        assert_eq!(big.sources(), &[ranking(), sector()]);
        assert_eq!(big.band(), CapBand::Large);
        let tiny = chosen
            .iter()
            .find(|candidate| candidate.symbol() == &symbol("TINY"))
            .expect("TINY");
        assert_eq!(tiny.sources(), &[DiscoverySource::Supply]);
        assert_eq!(
            select_discovery_candidates(&inputs, &skip, quota(0, 0, 0), DiscoverySeed::new(1))
                .len(),
            0
        );
        assert_eq!(*DiscoveryQuota::DEFAULT.large.as_u8(), 2);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(testkit::property_cases()))]
        #[test]
        fn shuffling_is_a_deterministic_permutation(seed in any::<u64>(), count in 0_u8..12) {
            let inputs: Vec<_> = (0..count)
                .map(|index| input(&format!("S{index}"), DiscoverySource::Supply, None))
                .collect();
            let first = select_discovery_candidates(&inputs, &BTreeSet::new(), quota(0, 0, 12), DiscoverySeed::new(seed));
            let again = select_discovery_candidates(&inputs, &BTreeSet::new(), quota(0, 0, 12), DiscoverySeed::new(seed));
            prop_assert_eq!(&first, &again);
            let mut names: Vec<_> = first.iter().map(|candidate| candidate.symbol().clone()).collect();
            names.sort();
            let mut expected: Vec<_> = inputs.iter().map(|item| item.symbol.clone()).collect();
            expected.sort();
            prop_assert_eq!(names, expected);
        }
    }
}

#[cfg(test)]
mod pool_rule_tests {
    use super::{DiscoveryExclusion, EvidenceGrounds, discovery_exclusion};
    use crate::{
        CommonShare, Currency, DisplayInstrumentName, EvidenceKind, InstrumentId,
        KoreanMasterDetail, LiquidationTrading, ListingStatus, MasterCode, MasterInstrument,
        MasterInstrumentRow, MasterSecurityType, Nanosecond, NxtTrading, OffsetSeconds, Symbol,
        Timestamp, TradingSuspension, UnixSeconds,
    };

    #[test]
    fn broker_warnings_keep_a_listing_out_except_for_volatility_halts() {
        let instrument = crate::ResolvedOrderInstrument::reported_by_broker(
            Symbol::try_new("000001").expect("심볼"),
            crate::KnownMarket::Kr,
        )
        .expect("종목");
        let now = Timestamp::from_parts(
            UnixSeconds::new(1_800_000_000),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각");
        let judged = |codes: &[&str]| {
            super::warning_exclusion(&crate::StockWarnings::from_lookup_result(
                instrument.clone(),
                codes
                    .iter()
                    .map(|code| {
                        crate::StockWarning::from_code(MasterCode::try_new(code).expect("코드"))
                    })
                    .collect(),
                now,
            ))
        };
        assert_eq!(judged(&[]), None);
        assert_eq!(
            judged(&["VI_STATIC", "VI_DYNAMIC", "VI_STATIC_AND_DYNAMIC"]),
            None
        );
        for code in [
            "OVERHEATED",
            "INVESTMENT_WARNING",
            "INVESTMENT_RISK",
            "STOCK_WARRANTS",
            "SOMETHING_NEW",
        ] {
            assert_eq!(
                judged(&["VI_STATIC", code]),
                Some(DiscoveryExclusion::Cautioned)
            );
        }
        assert_eq!(
            judged(&["LIQUIDATION_TRADING"]),
            Some(DiscoveryExclusion::Liquidation)
        );
    }

    fn row(security: &str) -> MasterInstrumentRow {
        MasterInstrumentRow {
            listing_market: MasterCode::try_new("KOSPI").expect("시장"),
            symbol: Symbol::try_new("000001").expect("심볼"),
            instrument_id: InstrumentId::try_new("KR0000000001").expect("식별자"),
            name: DisplayInstrumentName::try_new("합성 종목").expect("이름"),
            security_type: MasterSecurityType::from_code(
                MasterCode::try_new(security).expect("유형"),
            ),
            currency: Currency::Krw,
            listing_status: ListingStatus::Active,
            common_share: CommonShare::Common,
            korean_detail: Some(KoreanMasterDetail {
                liquidation: LiquidationTrading::Regular,
                krx: TradingSuspension::Clear,
                nxt: NxtTrading::Unsupported,
            }),
            observed_at: Timestamp::from_parts(
                UnixSeconds::new(1_800_000_000),
                Nanosecond::new(0),
                OffsetSeconds::new(0),
            )
            .expect("시각"),
        }
    }
    fn verdict(row: MasterInstrumentRow) -> Option<DiscoveryExclusion> {
        discovery_exclusion(&MasterInstrument::try_new(row).expect("마스터"))
    }

    #[test]
    fn only_tradable_common_stocks_stay_in_the_pool() {
        for security in ["STOCK", "FOREIGN_STOCK", "DEPOSITARY_RECEIPT"] {
            assert_eq!(verdict(row(security)), None);
        }
        for security in [
            "ETF",
            "FOREIGN_ETF",
            "ETN",
            "REIT",
            "INFRASTRUCTURE_FUND",
            "STOCK_WARRANTS",
            "SOMETHING_NEW",
        ] {
            assert_eq!(verdict(row(security)), Some(DiscoveryExclusion::NotStock));
        }
        let mut preferred = row("STOCK");
        preferred.common_share = CommonShare::Other;
        assert_eq!(verdict(preferred), Some(DiscoveryExclusion::NotCommonShare));
        let mut liquidation = row("STOCK");
        liquidation.korean_detail = Some(KoreanMasterDetail {
            liquidation: LiquidationTrading::Liquidation,
            krx: TradingSuspension::Clear,
            nxt: NxtTrading::Unsupported,
        });
        assert_eq!(verdict(liquidation), Some(DiscoveryExclusion::Liquidation));
        let mut halted = row("STOCK");
        halted.korean_detail = Some(KoreanMasterDetail {
            liquidation: LiquidationTrading::Regular,
            krx: TradingSuspension::Suspended,
            nxt: NxtTrading::Unsupported,
        });
        assert_eq!(verdict(halted), Some(DiscoveryExclusion::NotTrading));
        for status in [ListingStatus::Scheduled, ListingStatus::Delisted] {
            let mut unlisted = row("STOCK");
            unlisted.listing_status = status;
            assert_eq!(verdict(unlisted), Some(DiscoveryExclusion::NotTrading));
        }
    }

    #[test]
    fn price_and_supply_alone_never_ground_an_analysis() {
        assert_eq!(EvidenceGrounds::of(&[]), EvidenceGrounds::Absent);
        assert_eq!(
            EvidenceGrounds::of(&[EvidenceKind::Web, EvidenceKind::Thesis]),
            EvidenceGrounds::Absent
        );
        assert_eq!(
            EvidenceGrounds::of(&[EvidenceKind::Quote, EvidenceKind::Supply, EvidenceKind::Web]),
            EvidenceGrounds::MarketOnly
        );
        for kind in [
            EvidenceKind::Disclosure,
            EvidenceKind::Financials,
            EvidenceKind::News,
        ] {
            assert_eq!(
                EvidenceGrounds::of(&[EvidenceKind::Quote, kind, EvidenceKind::Supply]),
                EvidenceGrounds::Substantive
            );
        }
    }
}

#[cfg(test)]
mod diversification_tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::{
        CapBand, DiscoverySeed, DiscoverySource, DiversifiedDiscoveryConfig,
        DiversifiedDiscoveryInput, select_diversified_candidates,
    };
    use crate::{Currency, KnownMarket, Money, NumericInput, SectorId, Symbol};

    fn money(raw: &str, currency: Currency) -> Money {
        Money::parse(&NumericInput::try_new(raw).expect("숫자"), currency).expect("금액")
    }

    fn sym(raw: &str) -> Symbol {
        Symbol::try_new(raw).expect("심볼")
    }

    fn sector(raw: &str) -> SectorId {
        SectorId::try_new(raw).expect("섹터")
    }

    #[test]
    fn market_cap_band_classifies_both_krw_and_usd_thresholds() {
        assert_eq!(
            CapBand::of_market(Some(money("10000000000", Currency::Usd))),
            CapBand::Large
        );
        assert_eq!(
            CapBand::of_market(Some(money("2000000000", Currency::Usd))),
            CapBand::Mid
        );
        assert_eq!(
            CapBand::of_market(Some(money("1999999999", Currency::Usd))),
            CapBand::Small
        );
        assert_eq!(
            CapBand::of_market(Some(money("10000000000000", Currency::Krw))),
            CapBand::Large
        );
        assert_eq!(CapBand::of_market(None), CapBand::Small);
    }

    fn sample_diversified_inputs() -> Vec<DiversifiedDiscoveryInput> {
        let mut inputs = Vec::new();
        for idx in 1_u8..=8_u8 {
            inputs.push(DiversifiedDiscoveryInput {
                symbol: sym(&format!("01178{idx}")),
                market: KnownMarket::Kr,
                source: DiscoverySource::Sector(sector("battery-chem")),
                market_cap: Some(money("15000000000000", Currency::Krw)),
                sector: Some(sector("battery-chem")),
            });
        }
        for (code, sec, cap) in [
            ("005930", "semis", "400000000000000"),
            ("000660", "semis", "120000000000000"),
            ("035420", "internet", "30000000000000"),
            ("105560", "banks", "35000000000000"),
            ("068270", "bio", "40000000000000"),
            ("012450", "defense", "20000000000000"),
        ] {
            inputs.push(DiversifiedDiscoveryInput {
                symbol: sym(code),
                market: KnownMarket::Kr,
                source: DiscoverySource::Sector(sector(sec)),
                market_cap: Some(money(cap, Currency::Krw)),
                sector: Some(sector(sec)),
            });
        }
        for (code, sec, cap) in [
            ("NVDA", "us-semis", "3000000000000"),
            ("AAPL", "us-hw", "3500000000000"),
            ("MSFT", "us-sw", "3100000000000"),
            ("LLY", "us-health", "800000000000"),
            ("JPM", "us-banks", "600000000000"),
            ("XOM", "us-energy", "500000000000"),
        ] {
            inputs.push(DiversifiedDiscoveryInput {
                symbol: sym(code),
                market: KnownMarket::Us,
                source: DiscoverySource::Sector(sector(sec)),
                market_cap: Some(money(cap, Currency::Usd)),
                sector: Some(sector(sec)),
            });
        }
        inputs
    }

    fn count_sector_hits(chosen: &[super::DiscoveryCandidate]) -> BTreeMap<String, usize> {
        let mut by_sector: BTreeMap<String, usize> = BTreeMap::new();
        for src in chosen.iter().flat_map(super::DiscoveryCandidate::sources) {
            if let DiscoverySource::Sector(sec) = src {
                let count = by_sector.entry(sec.as_str().to_owned()).or_insert(0);
                *count = count.saturating_add(1);
            }
        }
        by_sector
    }

    #[test]
    fn diversified_selection_caps_single_sector_at_two_and_balances_kr_and_us() {
        let inputs = sample_diversified_inputs();
        let chosen = select_diversified_candidates(
            &inputs,
            &BTreeSet::new(),
            DiversifiedDiscoveryConfig::DEFAULT,
            DiscoverySeed::new(42),
        );
        let by_sector = count_sector_hits(&chosen);
        let kr_count = chosen
            .iter()
            .filter(|item| {
                item.symbol().as_str().starts_with('0') || item.symbol().as_str().starts_with('1')
            })
            .count();
        let us_count = chosen.len().saturating_sub(kr_count);
        assert!(by_sector.get("battery-chem").copied().unwrap_or(0) <= 2);
        assert_eq!(kr_count, 8);
        assert_eq!(us_count, 6);
        assert_eq!(chosen.len(), 14);
    }

    #[test]
    fn market_cap_band_classifies_krw_mid_and_small_thresholds() {
        assert_eq!(
            CapBand::of_market(Some(money("9999999999999", Currency::Krw))),
            CapBand::Mid
        );
        assert_eq!(
            CapBand::of_market(Some(money("1000000000000", Currency::Krw))),
            CapBand::Mid
        );
        assert_eq!(
            CapBand::of_market(Some(money("999999999999", Currency::Krw))),
            CapBand::Small
        );
    }

    fn div_input(
        code: &str,
        market: KnownMarket,
        source: DiscoverySource,
        cap: Option<(&str, Currency)>,
        sec: Option<&str>,
    ) -> DiversifiedDiscoveryInput {
        DiversifiedDiscoveryInput {
            symbol: sym(code),
            market,
            source,
            market_cap: cap.map(|(raw, currency)| money(raw, currency)),
            sector: sec.map(sector),
        }
    }

    fn sample_merge_and_us_excess_inputs() -> Vec<DiversifiedDiscoveryInput> {
        vec![
            div_input(
                "005930",
                KnownMarket::Kr,
                DiscoverySource::Supply,
                Some(("400000000000000", Currency::Krw)),
                None,
            ),
            div_input(
                "SKIPME",
                KnownMarket::Us,
                DiscoverySource::Supply,
                Some(("500000000000", Currency::Usd)),
                None,
            ),
            div_input(
                "SMALL1",
                KnownMarket::Us,
                DiscoverySource::Supply,
                None,
                None,
            ),
            div_input(
                "SMALL1",
                KnownMarket::Us,
                DiscoverySource::Disclosure,
                None,
                None,
            ),
            div_input("NVDA", KnownMarket::Us, DiscoverySource::Supply, None, None),
            div_input(
                "NVDA",
                KnownMarket::Us,
                DiscoverySource::News,
                Some(("3000000000000", Currency::Usd)),
                Some("us-semis"),
            ),
            div_input(
                "NVDA",
                KnownMarket::Us,
                DiscoverySource::News,
                Some(("1000000000", Currency::Usd)),
                Some("us-other"),
            ),
            div_input(
                "AAPL",
                KnownMarket::Us,
                DiscoverySource::Sector(sector("us-hw")),
                Some(("3500000000000", Currency::Usd)),
                None,
            ),
            div_input(
                "MSFT",
                KnownMarket::Us,
                DiscoverySource::Sector(sector("us-sw")),
                Some(("3100000000000", Currency::Usd)),
                Some("us-sw"),
            ),
        ]
    }

    #[test]
    fn diversified_selection_merges_duplicates_skips_excluded_and_fills_us_excess() {
        let inputs = sample_merge_and_us_excess_inputs();
        let config = DiversifiedDiscoveryConfig {
            kr_quota: super::DiscoveryQuota {
                large: super::DiscoverySlots::new(1),
                mid: super::DiscoverySlots::new(0),
                small: super::DiscoverySlots::new(0),
            },
            us_quota: super::DiscoveryQuota {
                large: super::DiscoverySlots::new(1),
                mid: super::DiscoverySlots::new(1),
                small: super::DiscoverySlots::new(0),
            },
            max_per_sector: super::SectorCapLimit::new(1),
        };
        let skip = BTreeSet::from([sym("SKIPME")]);
        let chosen = select_diversified_candidates(&inputs, &skip, config, DiscoverySeed::new(7));
        assert_eq!(chosen.len(), 3);
        assert_eq!(chosen[0].symbol(), &sym("005930"));
        assert_eq!(chosen[1].symbol(), &sym("NVDA"));
        assert_eq!(
            chosen[1].sources(),
            &[DiscoverySource::Supply, DiscoverySource::News]
        );
        assert_eq!(chosen[1].band(), CapBand::Large);
        assert!(chosen.iter().all(|item| item.symbol() != &sym("SKIPME")));
        assert!(chosen.iter().all(|item| item.symbol() != &sym("SMALL1")));
        assert_eq!(count_sector_hits(&chosen).values().sum::<usize>(), 1);
    }
}
