use application::{
    BatchFlow, BriefingSource, BrokerRead, CollectedCount, DiagnosticEvent, DiagnosticText,
    ExplainedFundamentals, FundamentalsGap, FundamentalsOutage, FundamentalsReading,
    MacroFactorKind, MacroFactorLevel, MacroFactorReading, ParseDropDiagnosis, ParseDropReason,
    ParseDropSource, ParseDropStage, read_annual_fundamentals_explained,
    read_macro_factors_with_diagnostics,
};
use domain::{
    AllowedDisplayToken, Amount, CalendarDate, CandlePeriod, CautionReason, CommonShare, Currency,
    DisplayPrecision, ExcludedSecurityType, HardFilterCode, HoldingMacroExposure, KnownMarket,
    MacroStance, MarketWarningState, MasterTradingState, MemberCount, Money, NewsNoiseVerdict,
    PriceAdjustment, QuantPositionRole, QuantScore, QuantScoredRow, QuantSectorBucket,
    QuantStockInput, QuantStockSources, RecommendationGrade, ReplacementHint, ReviewTier,
    SectorTurnoverVerdict, SecurityEligibility, SimHashSignature, StandardIndustryGroup,
    StatementLayout, Symbol, TimeInterval, TimeSpan, Timestamp, assemble_quant_stock_input,
    classify_news_headline_noise, classify_sector_turnover, compute_simhash64, display_amount,
    equal_portfolio_weight, evaluate_portfolio_macro_fit, is_near_duplicate_simhash,
    score_market_universe, summarize_daily_prices,
};
use std::future::Future;
use std::pin::Pin;
use std::task::Poll;
use std::time::Duration;

use tauri::{AppHandle, Manager, Runtime};

use super::{
    PortTypes, Ports, ResearchDetail, UiCautionCode, UiComparisonData, UiLayerStatus,
    UiMacroFactor, UiMacroFactorKind, UiQuantComparisonRow, UiQuantRole, UiQuantScores,
    UiRecommendationGrade, UiResearchLayerCard, UiReviewTier, UiSwapHint, inputs,
};
use crate::holdings_link::{DirectoryEntry, InstrumentDirectory};

const COMPARISON_BUDGET: Duration = Duration::from_secs(140);
const MAX_CONCURRENT_GATHERS: usize = 6;
const MAX_SCORED_CANDIDATES: usize = 12;
const SUFFICIENT_SCORED_PER_MARKET: usize = 4;
const MAX_NO_FINANCIALS_WHEN_SPARSE: usize = 2;

const NOISY_SECTOR_KEYWORDS: [&str; 10] = [
    "버스",
    "아이스크림",
    "아연",
    "완구",
    "시멘트",
    "제지",
    "수산",
    "창투",
    "목재",
    "유리",
];

pub(super) fn is_noisy_micro_sector(
    label: &str,
    market: KnownMarket,
    trading_amount: Option<&Money>,
) -> bool {
    if NOISY_SECTOR_KEYWORDS.iter().any(|kw| label.contains(kw)) {
        return true;
    }
    trading_amount.is_some_and(|turnover| {
        classify_sector_turnover(market, turnover.amount()) == SectorTurnoverVerdict::Thin
    })
}

fn tokens_from_evidence(evidence: &[BriefingSource]) -> Vec<AllowedDisplayToken> {
    evidence
        .iter()
        .map(|src| AllowedDisplayToken::new(src.title.as_untrusted_str()))
        .collect()
}

fn infer_industry_group(name: &str, market: KnownMarket) -> StandardIndustryGroup {
    if name.contains("반도체") || name.contains("하이닉스") || name.contains("NVIDIA") {
        StandardIndustryGroup::Semiconductors
    } else if name.contains("전자") || name.contains("Apple") {
        StandardIndustryGroup::TechHardware
    } else if name.contains("바이오") || name.contains("제약") {
        StandardIndustryGroup::BioHealthcare
    } else if name.contains("금융") || name.contains("은행") || name.contains("지주") {
        StandardIndustryGroup::Financials
    } else if name.contains("배터리") || name.contains("에너지") || name.contains("현대차")
    {
        StandardIndustryGroup::AutosBattery
    } else {
        match market {
            KnownMarket::Kr => StandardIndustryGroup::IndustrialsDefense,
            KnownMarket::Us => StandardIndustryGroup::SoftwarePlatform,
        }
    }
}

const FINANCIAL_NAME_KEYWORDS: [&str; 15] = [
    "금융",
    "은행",
    "뱅크",
    "뱅코프",
    "증권",
    "보험",
    "인슈어런스",
    "파이낸셜",
    "화재",
    "해상",
    "손해",
    "카드",
    "캐피탈",
    "캐피털",
    "생명",
];

fn is_financial_name(name: &str) -> bool {
    !name.contains("생명과학")
        && FINANCIAL_NAME_KEYWORDS
            .iter()
            .any(|keyword| name.contains(keyword))
}

pub(super) const fn is_financial_layout(layout: StatementLayout) -> bool {
    match layout {
        StatementLayout::Financial => true,
        StatementLayout::General => false,
    }
}

pub(super) fn is_financial_issuer(name: &str, layout: StatementLayout) -> bool {
    is_financial_layout(layout) || is_financial_name(name)
}

pub(super) fn infer_quant_sector(name: &str) -> QuantSectorBucket {
    if name.contains("금융")
        || name.contains("은행")
        || name.contains("증권")
        || name.contains("보험")
    {
        QuantSectorBucket::Financials
    } else if name.contains("리츠") || name.contains("REIT") {
        QuantSectorBucket::EquityReit
    } else if name.contains("바이오") || name.contains("제약") || name.contains("헬스") {
        QuantSectorBucket::Healthcare
    } else if name.contains("전력") || name.contains("가스") || name.contains("통신") {
        QuantSectorBucket::Utilities
    } else {
        QuantSectorBucket::InformationTech
    }
}

pub(super) fn scoring_sector(name: &str, layout: StatementLayout) -> QuantSectorBucket {
    match layout {
        StatementLayout::Financial => QuantSectorBucket::FinancialsByStatement,
        StatementLayout::General => infer_quant_sector(name),
    }
}

fn build_exposures(
    held_symbols: &[Symbol],
    directory: Option<&InstrumentDirectory>,
) -> Vec<HoldingMacroExposure> {
    let eq_weight = equal_portfolio_weight(MemberCount::new(held_symbols.len()));
    held_symbols
        .iter()
        .map(|sym| {
            let (mkt, name) = directory
                .and_then(|dir| dir.entry(sym))
                .map_or((KnownMarket::Kr, String::new()), |ent| {
                    (ent.market, ent.name.as_str().to_owned())
                });
            HoldingMacroExposure {
                symbol: sym.clone(),
                market: mkt,
                group: infer_industry_group(&name, mkt),
                weight: eq_weight,
            }
        })
        .collect()
}

pub(super) fn deduplicate_holdings_evidence(evidence: Vec<BriefingSource>) -> Vec<BriefingSource> {
    let mut kept: Vec<BriefingSource> = Vec::new();
    let mut signatures: Vec<SimHashSignature> = Vec::new();
    for src in evidence {
        if src.origin != domain::InformationSource::Web {
            if classify_news_headline_noise(&src.title) == NewsNoiseVerdict::DropLowSignalPattern {
                continue;
            }
            let sig = compute_simhash64(&src.title);
            let dup = signatures.iter().any(|prev| {
                is_near_duplicate_simhash(*prev, sig) == NewsNoiseVerdict::DropLowSignalPattern
            });
            if dup {
                continue;
            }
            signatures.push(sig);
        }
        kept.push(src);
    }
    kept
}

fn held_count_of(count: usize) -> u32 {
    u32::try_from(count).ok().unwrap_or(u32::MAX)
}

fn evidence_metrics(evidence: &[BriefingSource]) -> Vec<String> {
    evidence
        .iter()
        .take(4)
        .map(|item| item.title.as_untrusted_str().to_owned())
        .collect()
}

const fn ui_factor_kind(kind: MacroFactorKind) -> UiMacroFactorKind {
    match kind {
        MacroFactorKind::LongRate => UiMacroFactorKind::LongRate,
        MacroFactorKind::UsdKrw => UiMacroFactorKind::UsdKrw,
        MacroFactorKind::OilPrice => UiMacroFactorKind::OilPrice,
        MacroFactorKind::Volatility => UiMacroFactorKind::Volatility,
    }
}

fn iso_date(date: CalendarDate) -> String {
    format!(
        "{:04}-{:02}-{:02}",
        date.year().as_i32(),
        date.month().as_u8(),
        date.day().as_u8()
    )
}

fn digits(amount: Amount, places: u8) -> String {
    DisplayPrecision::try_new(places).map_or_else(
        |_error| amount.as_decimal().to_string(),
        |precision| display_amount(amount, precision).as_str().to_owned(),
    )
}

fn ui_factor(level: &MacroFactorLevel) -> UiMacroFactor {
    UiMacroFactor {
        kind: ui_factor_kind(level.kind),
        latest: digits(level.latest, 2),
        z_score: digits(level.z_score, 2),
        as_of: iso_date(level.as_of),
    }
}

pub(super) fn economy_card(
    reading: MacroFactorReading,
    evidence: &[BriefingSource],
    held_symbols: &[Symbol],
    directory: Option<&InstrumentDirectory>,
) -> UiResearchLayerCard {
    let (status, factors) = match reading {
        MacroFactorReading::Ready { factors, levels } => {
            let fit =
                evaluate_portfolio_macro_fit(&build_exposures(held_symbols, directory), &factors);
            let status = match fit.stance() {
                MacroStance::Tailwind => UiLayerStatus::MacroTailwind,
                MacroStance::Neutral => UiLayerStatus::MacroNeutral,
                MacroStance::Headwind => UiLayerStatus::MacroHeadwind,
            };
            (status, levels.iter().map(ui_factor).collect())
        }
        MacroFactorReading::NotConfigured => (UiLayerStatus::MacroKeyMissing, Vec::new()),
        MacroFactorReading::Unavailable => (UiLayerStatus::MacroUnavailable, Vec::new()),
    };
    UiResearchLayerCard {
        status,
        held_count: held_count_of(held_symbols.len()),
        factors,
        metrics: evidence_metrics(evidence),
    }
}

pub(super) async fn build_economy_card<P: PortTypes>(
    ports: &Ports<P>,
    evidence: &[BriefingSource],
    held_symbols: &[Symbol],
    directory: Option<&InstrumentDirectory>,
    now: Timestamp,
) -> (Vec<UiResearchLayerCard>, Vec<AllowedDisplayToken>) {
    let reading = read_macro_factors_with_diagnostics(
        ports.macro_series.as_ref(),
        now,
        Some(&crate::diagnostics_log::GlobalDiagnostics),
    )
    .await;
    (
        vec![economy_card(reading, evidence, held_symbols, directory)],
        tokens_from_evidence(evidence),
    )
}

pub(super) fn build_holdings_card(
    evidence: &[BriefingSource],
    held_count: usize,
) -> (Vec<UiResearchLayerCard>, Vec<AllowedDisplayToken>) {
    let disclosure_seen = evidence.iter().any(|src| match src.origin {
        domain::InformationSource::Disclosure(_) => true,
        domain::InformationSource::Web | domain::InformationSource::News(_) => false,
    });
    let card = UiResearchLayerCard {
        status: if disclosure_seen {
            UiLayerStatus::DisclosureReview
        } else {
            UiLayerStatus::NoDisclosure
        },
        held_count: held_count_of(held_count),
        factors: Vec::new(),
        metrics: evidence_metrics(evidence),
    };
    (vec![card], tokens_from_evidence(evidence))
}

const fn caution_code(reason: CautionReason) -> UiCautionCode {
    match reason {
        CautionReason::HardFilterDisqualified(code) => match code {
            HardFilterCode::H0InsufficientHistoryOrData => UiCautionCode::InsufficientData,
            HardFilterCode::H1MarketWarning => UiCautionCode::MarketWarning,
            HardFilterCode::H2LowLiquidityOrPenny => UiCautionCode::LowLiquidity,
            HardFilterCode::H3FinancialDistress => UiCautionCode::FinancialDistress,
            HardFilterCode::H4CreditOrShortOverheat => UiCautionCode::CreditOverheat,
            HardFilterCode::H5ExcessiveDilution => UiCautionCode::ExcessiveDilution,
        },
        CautionReason::EarningsIllusionPenalty => UiCautionCode::EarningsIllusion,
        CautionReason::WeakQuality => UiCautionCode::WeakQuality,
        CautionReason::OperatingAndCashLoss => UiCautionCode::OperatingCashLoss,
        CautionReason::OvervaluedLowQuality => UiCautionCode::Overvalued,
        CautionReason::ShortTermOverheated => UiCautionCode::ShortTermOverheated,
        CautionReason::HighCreditOrShort => UiCautionCode::HighCreditOrShort,
        CautionReason::ShareDilutionWarning => UiCautionCode::DilutionWarning,
        CautionReason::BrokenTrend => UiCautionCode::BrokenTrend,
    }
}

const fn ui_role(role: QuantPositionRole) -> UiQuantRole {
    match role {
        QuantPositionRole::Held => UiQuantRole::Held,
        QuantPositionRole::Candidate => UiQuantRole::Candidate,
    }
}

fn score_text(score: QuantScore) -> String {
    DisplayPrecision::try_new(1).map_or_else(
        |_error| score.as_decimal().to_string(),
        |precision| score.display(precision).as_str().to_owned(),
    )
}

const fn ui_grade(grade: RecommendationGrade) -> UiRecommendationGrade {
    match grade {
        RecommendationGrade::StrongRecommend => UiRecommendationGrade::StrongRecommend,
        RecommendationGrade::PositiveReview => UiRecommendationGrade::PositiveReview,
        RecommendationGrade::NeutralWatch => UiRecommendationGrade::NeutralWatch,
        RecommendationGrade::CautiousHold => UiRecommendationGrade::CautiousHold,
        RecommendationGrade::Avoid => UiRecommendationGrade::Avoid,
    }
}

fn vs_weakest_text(total: QuantScore, weakest_held: Option<QuantScore>) -> Option<String> {
    let weak = weakest_held?;
    let diff_dec = total.as_decimal().checked_sub(weak.as_decimal())?;
    let rounded = domain::AmountInput::new(&diff_dec.to_string());
    let amount = Amount::parse(&rounded).ok()?;
    let formatted = digits(amount, 1);
    if diff_dec.is_sign_negative() {
        Some(formatted)
    } else {
        Some(format!("+{formatted}"))
    }
}

const fn ui_swap_hint(replacement: ReplacementHint) -> UiSwapHint {
    match replacement {
        ReplacementHint::ConsiderSwapOverWeakestHolding => UiSwapHint::ConsiderSwap,
        ReplacementHint::None => UiSwapHint::None,
    }
}

fn scores_of(
    row: &QuantScoredRow,
    fiscal_year: &str,
    weakest_held: Option<QuantScore>,
) -> UiQuantScores {
    let vs_weakest_holding = match row.role {
        QuantPositionRole::Candidate => vs_weakest_text(row.total_score, weakest_held),
        QuantPositionRole::Held => None,
    };
    UiQuantScores {
        total_score: score_text(row.total_score),
        percentile_rank: score_text(row.percentile_rank),
        quality_score: score_text(row.quality_score),
        value_score: score_text(row.value_score),
        growth_score: score_text(row.growth_score),
        momentum_score: score_text(row.momentum_score),
        tier: match row.tier {
            ReviewTier::PriorityReview => UiReviewTier::PriorityReview,
            ReviewTier::WatchPending => UiReviewTier::WatchPending,
            ReviewTier::CautionNeeded => UiReviewTier::CautionNeeded,
        },
        grade: ui_grade(row.grade),
        vs_weakest_holding,
        swap_hint: ui_swap_hint(row.replacement),
        caution: row.cautions.first().copied().map(caution_code),
        fiscal_year: fiscal_year.to_owned(),
    }
}

fn base_row(
    entry: &DirectoryEntry,
    role: QuantPositionRole,
    data: UiComparisonData,
) -> UiQuantComparisonRow {
    UiQuantComparisonRow {
        symbol: entry.master.row().symbol.as_str().to_owned(),
        display_name: entry.name.as_str().to_owned(),
        role: ui_role(role),
        detail: ResearchDetail::Available,
        data,
        scores: None,
    }
}

fn is_kr_stock(entry: &DirectoryEntry) -> bool {
    match entry.market {
        KnownMarket::Kr => match entry.master.row().security_type.known() {
            Some(ExcludedSecurityType::Stock) => true,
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
            | None => false,
        },
        KnownMarket::Us => false,
    }
}

pub(super) fn select_comparison_targets(
    directory: &InstrumentDirectory,
    held_symbols: &[Symbol],
    candidate_pool: &[Symbol],
) -> Vec<(DirectoryEntry, QuantPositionRole)> {
    let mut targets: Vec<(DirectoryEntry, QuantPositionRole)> = Vec::new();
    for entry in candidate_pool
        .iter()
        .filter(|sym| !held_symbols.contains(sym))
        .filter_map(|sym| directory.entry(sym))
        .filter(is_kr_stock)
    {
        let seen = targets
            .iter()
            .any(|(existing, _)| existing.master.row().symbol == entry.master.row().symbol);
        if !seen {
            targets.push((entry, QuantPositionRole::Candidate));
        }
    }
    if targets.is_empty() {
        return Vec::new();
    }
    for entry in held_symbols
        .iter()
        .filter_map(|sym| directory.entry(sym))
        .filter(is_kr_stock)
    {
        let seen = targets
            .iter()
            .any(|(existing, _)| existing.master.row().symbol == entry.master.row().symbol);
        if !seen {
            targets.push((entry, QuantPositionRole::Held));
        }
    }
    targets
}

fn is_multi_market_stock(entry: &DirectoryEntry) -> bool {
    match entry.market {
        KnownMarket::Kr => is_kr_stock(entry),
        KnownMarket::Us => match entry.master.row().security_type.known() {
            Some(
                ExcludedSecurityType::Stock
                | ExcludedSecurityType::ForeignStock
                | ExcludedSecurityType::DepositaryReceipt,
            ) => true,
            Some(
                ExcludedSecurityType::InfrastructureFund
                | ExcludedSecurityType::Reit
                | ExcludedSecurityType::Etf
                | ExcludedSecurityType::ForeignEtf
                | ExcludedSecurityType::Etn
                | ExcludedSecurityType::StockWarrants,
            )
            | None => false,
        },
    }
}

fn has_us_entry(
    directory: &InstrumentDirectory,
    held_symbols: &[Symbol],
    candidate_pool: &[Symbol],
) -> bool {
    candidate_pool
        .iter()
        .chain(held_symbols.iter())
        .filter_map(|sym| directory.entry(sym))
        .any(|entry| entry.market == KnownMarket::Us)
}

pub(super) fn select_multi_market_comparison_targets(
    directory: &InstrumentDirectory,
    held_symbols: &[Symbol],
    candidate_pool: &[Symbol],
) -> Vec<(DirectoryEntry, QuantPositionRole)> {
    if !has_us_entry(directory, held_symbols, candidate_pool) {
        return select_comparison_targets(directory, held_symbols, candidate_pool);
    }
    let mut targets: Vec<(DirectoryEntry, QuantPositionRole)> = Vec::new();
    for entry in candidate_pool
        .iter()
        .filter(|sym| !held_symbols.contains(sym))
        .filter_map(|sym| directory.entry(sym))
        .filter(is_multi_market_stock)
    {
        let seen = targets
            .iter()
            .any(|(existing, _)| existing.master.row().symbol == entry.master.row().symbol);
        if !seen {
            targets.push((entry, QuantPositionRole::Candidate));
        }
    }
    if targets.is_empty() {
        return Vec::new();
    }
    for entry in held_symbols
        .iter()
        .filter_map(|sym| directory.entry(sym))
        .filter(is_multi_market_stock)
    {
        let seen = targets
            .iter()
            .any(|(existing, _)| existing.master.row().symbol == entry.master.row().symbol);
        if !seen {
            targets.push((entry, QuantPositionRole::Held));
        }
    }
    targets
}

pub(super) const fn fundamentals_gap(reading: &FundamentalsReading) -> Option<UiComparisonData> {
    match reading {
        FundamentalsReading::Ready(_) => None,
        FundamentalsReading::NotConfigured => Some(UiComparisonData::KeyMissing),
        FundamentalsReading::NoData => Some(UiComparisonData::NoFinancials),
        FundamentalsReading::Unavailable => Some(UiComparisonData::FetchFailed),
    }
}

pub(super) const fn fundamentals_gap_for_market(
    reading: &FundamentalsReading,
    market: KnownMarket,
) -> Option<UiComparisonData> {
    match (market, reading) {
        (KnownMarket::Us, FundamentalsReading::NotConfigured) => {
            Some(UiComparisonData::SecContactMissing)
        }
        (KnownMarket::Kr, FundamentalsReading::NotConfigured)
        | (
            KnownMarket::Kr | KnownMarket::Us,
            FundamentalsReading::Ready(_)
            | FundamentalsReading::NoData
            | FundamentalsReading::Unavailable,
        ) => fundamentals_gap(reading),
    }
}

pub(super) fn missing_fundamentals_gap(gap: FundamentalsGap, name: &str) -> UiComparisonData {
    match gap {
        FundamentalsGap::NoStatements | FundamentalsGap::CurrencyMismatch => {
            UiComparisonData::NoFinancials
        }
        FundamentalsGap::NoShareCount => UiComparisonData::NoShareCount,
        FundamentalsGap::CoreAccountsMissing(layout) => {
            if is_financial_issuer(name, layout) {
                UiComparisonData::FinancialFormat
            } else {
                UiComparisonData::UnreadableStatements
            }
        }
    }
}

pub(super) fn unwrap_explained_for_market(
    explained: ExplainedFundamentals,
    market: KnownMarket,
    name: &str,
) -> Result<(Box<application::AnnualFundamentals>, StatementLayout), UiComparisonData> {
    match explained {
        ExplainedFundamentals::Ready(annual, layout) => Ok((annual, layout)),
        ExplainedFundamentals::Missing(gap) => Err(missing_fundamentals_gap(gap, name)),
        ExplainedFundamentals::Unavailable(FundamentalsOutage::Transient) => {
            Err(UiComparisonData::Deferred)
        }
        other @ (ExplainedFundamentals::NotConfigured
        | ExplainedFundamentals::Unavailable(FundamentalsOutage::Persistent)) => {
            Err(fundamentals_gap_for_market(&other.reading(), market)
                .unwrap_or(UiComparisonData::FetchFailed))
        }
    }
}

pub(super) const fn share_class_eligibility(entry: &DirectoryEntry) -> SecurityEligibility {
    match (entry.market, entry.master.row().common_share) {
        (KnownMarket::Kr, CommonShare::Other) => SecurityEligibility::ExcludedType,
        (KnownMarket::Kr | KnownMarket::Us, CommonShare::Common)
        | (KnownMarket::Us, CommonShare::Other) => SecurityEligibility::CommonOrReit,
    }
}

pub(super) fn eligible_candidate_pool(
    directory: &InstrumentDirectory,
    candidate_pool: &[Symbol],
) -> Vec<Symbol> {
    candidate_pool
        .iter()
        .filter(|symbol| {
            directory.entry(symbol).is_none_or(|entry| {
                share_class_eligibility(&entry) == SecurityEligibility::CommonOrReit
            })
        })
        .cloned()
        .collect()
}

fn price_window(now: Timestamp) -> Option<TimeInterval> {
    let span = TimeSpan::try_new(
        domain::SpanSeconds::new(400_u64.saturating_mul(86_400)),
        domain::Nanosecond::new(0),
    )
    .ok()?;
    let start = now.checked_sub(span).ok()?;
    TimeInterval::try_new(start, now).ok()
}

pub(crate) struct ScoredTarget {
    pub(crate) input: QuantStockInput,
    pub(crate) fiscal_year: String,
}

#[derive(Debug)]
pub(crate) struct GatherHalt(std::sync::RwLock<application::OutageStreak>);

impl GatherHalt {
    pub(crate) const fn new() -> Self {
        Self(std::sync::RwLock::new(application::OutageStreak::new()))
    }

    fn flow(&self) -> BatchFlow {
        match self.0.read() {
            Ok(guard) => guard.flow(),
            Err(poisoned) => poisoned.into_inner().flow(),
        }
    }

    fn note(&self, failure: &application::PortError) {
        let _flow = match self.0.write() {
            Ok(mut guard) => guard.after_read(failure),
            Err(poisoned) => poisoned.into_inner().after_read(failure),
        };
    }

    fn note_success(&self) {
        match self.0.write() {
            Ok(mut guard) => guard.after_success(),
            Err(poisoned) => poisoned.into_inner().after_success(),
        }
    }
}

#[derive(Clone)]
pub(crate) struct TargetRead {
    now: Timestamp,
    halt: std::sync::Arc<GatherHalt>,
}

impl From<Timestamp> for TargetRead {
    fn from(now: Timestamp) -> Self {
        Self {
            now,
            halt: std::sync::Arc::new(GatherHalt::new()),
        }
    }
}

async fn fetch_daily_candles<B: BrokerRead>(
    broker_read: &B,
    entry: &DirectoryEntry,
    read: &TargetRead,
) -> Result<Vec<domain::Candle>, UiComparisonData> {
    let quote = entry
        .master
        .quote_instrument()
        .map_err(|_error| UiComparisonData::FetchFailed)?;
    let window = price_window(read.now).ok_or(UiComparisonData::FetchFailed)?;
    if read.halt.flow() == BatchFlow::Halt {
        return Err(UiComparisonData::Deferred);
    }
    broker_read
        .candles(
            &quote,
            window,
            CandlePeriod::Daily,
            PriceAdjustment::Adjusted(domain::AdjustmentBasis::new(read.now)),
        )
        .await
        .map_or_else(
            |failure| {
                read.halt.note(&failure);
                Err(candle_gap(failure))
            },
            |bars| {
                read.halt.note_success();
                Ok(bars)
            },
        )
}

pub(super) const fn candle_gap(failure: application::PortError) -> UiComparisonData {
    match failure.kind() {
        application::PortErrorKind::Unavailable { .. }
        | application::PortErrorKind::MasterNotReady(_) => UiComparisonData::Deferred,
        application::PortErrorKind::AccessDenied(_)
        | application::PortErrorKind::NotFound(_)
        | application::PortErrorKind::InvalidResponse(_)
        | application::PortErrorKind::Unsupported(_)
        | application::PortErrorKind::InvalidRequest(_) => UiComparisonData::FetchFailed,
    }
}

const fn expected_currency_for_market(market: KnownMarket) -> Currency {
    match market {
        KnownMarket::Kr => Currency::Krw,
        KnownMarket::Us => Currency::Usd,
    }
}

const fn quant_source_for_market(market: KnownMarket) -> domain::DataSource {
    match market {
        KnownMarket::Kr => domain::DataSource::DartFundamentals,
        KnownMarket::Us => domain::DataSource::SecEdgar,
    }
}

fn saturating_u32(value: usize) -> u32 {
    let Ok(converted) = u32::try_from(value) else {
        return u32::MAX;
    };
    converted
}

fn record_quant_drop(market: KnownMarket, reason: ParseDropReason, dropped: u32, detail: &str) {
    crate::diagnostics_log::record(&DiagnosticEvent::ParseDrop(ParseDropDiagnosis {
        source: ParseDropSource::from_data_source(quant_source_for_market(market)),
        stage: ParseDropStage::QuantInputs,
        reason,
        dropped: CollectedCount::new(dropped),
        kept: CollectedCount::new(0_u32),
        detail: DiagnosticText::new(detail),
    }));
}

pub(crate) async fn gather_target_parts<
    F: application::Fundamentals,
    B: BrokerRead,
    R: Into<TargetRead>,
>(
    fundamentals: &F,
    broker_read: &B,
    entry: &DirectoryEntry,
    role: QuantPositionRole,
    moment: R,
) -> Result<ScoredTarget, UiComparisonData> {
    let read = moment.into();
    if read.halt.flow() == BatchFlow::Halt {
        return Err(UiComparisonData::Deferred);
    }
    let now = read.now;
    let symbol = &entry.master.row().symbol;
    let explained = read_annual_fundamentals_explained(
        fundamentals,
        symbol,
        now,
        Some(&crate::diagnostics_log::GlobalDiagnostics),
    )
    .await;
    let (annual, layout) =
        unwrap_explained_for_market(explained, entry.market, entry.name.as_str())?;
    let sector = scoring_sector(entry.name.as_str(), layout);
    if annual.currency != expected_currency_for_market(entry.market) {
        record_quant_drop(
            entry.market,
            ParseDropReason::CurrencyOrPeriodMismatch,
            1_u32,
            &format!("quant-currency-mismatch symbol={}", symbol.as_str()),
        );
        return Err(UiComparisonData::NoFinancials);
    }
    let bars = fetch_daily_candles(broker_read, entry, &read).await?;
    let Some(prices) = summarize_daily_prices(&bars) else {
        if !bars.is_empty() {
            record_quant_drop(
                entry.market,
                ParseDropReason::MissingRequiredField,
                saturating_u32(bars.len()),
                &format!("quant-candles-no-daily-bars symbol={}", symbol.as_str()),
            );
        }
        return Err(UiComparisonData::ShortHistory);
    };
    let mut input = assemble_quant_stock_input(&QuantStockSources {
        symbol: symbol.clone(),
        market: entry.market,
        role,
        sector,
        warning: match entry.trading {
            MasterTradingState::Trading => MarketWarningState::Clear,
            MasterTradingState::Suspended => MarketWarningState::WarnedOrHalted,
        },
        prices,
        shares_outstanding: annual.shares_outstanding,
        latest_year: annual.latest,
        previous_year: annual.previous,
    });
    input.treasury_stock_abs = annual.treasury_stock_abs;
    Ok(ScoredTarget {
        input,
        fiscal_year: annual.fiscal_year.as_i32().to_string(),
    })
}

fn is_candidate_no_financials(row: &UiQuantComparisonRow) -> bool {
    let missing_financials = match row.data {
        UiComparisonData::NoFinancials
        | UiComparisonData::FinancialFormat
        | UiComparisonData::UnreadableStatements
        | UiComparisonData::NoShareCount
        | UiComparisonData::NotCommonShare => true,
        UiComparisonData::Scored
        | UiComparisonData::KeyMissing
        | UiComparisonData::SecContactMissing
        | UiComparisonData::NotCollected
        | UiComparisonData::ShortHistory
        | UiComparisonData::FetchFailed
        | UiComparisonData::Deferred => false,
    };
    row.role == UiQuantRole::Candidate && missing_financials
}

fn filter_missing_rows(
    missing: Vec<UiQuantComparisonRow>,
    scored_kr_candidates: usize,
    scored_us_candidates: usize,
) -> Vec<UiQuantComparisonRow> {
    let mut kept = Vec::with_capacity(missing.len());
    let mut kr_no_fin = 0_usize;
    let mut us_no_fin = 0_usize;
    for row in missing {
        if !is_candidate_no_financials(&row) {
            kept.push(row);
            continue;
        }
        let market = crate::remembered_fundamentals::infer_symbol_market(&row.symbol);
        let (scored_count, seen_count) = match market {
            KnownMarket::Kr => (scored_kr_candidates, &mut kr_no_fin),
            KnownMarket::Us => (scored_us_candidates, &mut us_no_fin),
        };
        if scored_count >= SUFFICIENT_SCORED_PER_MARKET
            || *seen_count >= MAX_NO_FINANCIALS_WHEN_SPARSE
        {
            continue;
        }
        *seen_count = seen_count.saturating_add(1);
        kept.push(row);
    }
    kept
}

fn score_multi_market_inputs(scored_inputs: &[(QuantStockInput, String)]) -> Vec<QuantScoredRow> {
    let kr_inputs: Vec<QuantStockInput> = scored_inputs
        .iter()
        .filter(|(input, _)| input.market == KnownMarket::Kr)
        .map(|(input, _)| input.clone())
        .collect();
    let us_inputs: Vec<QuantStockInput> = scored_inputs
        .iter()
        .filter(|(input, _)| input.market == KnownMarket::Us)
        .map(|(input, _)| input.clone())
        .collect();
    let mut scored = Vec::new();
    if !kr_inputs.is_empty() {
        scored.extend(score_market_universe(&kr_inputs));
    }
    if !us_inputs.is_empty() {
        scored.extend(score_market_universe(&us_inputs));
    }
    scored.sort_by_key(|row| std::cmp::Reverse(row.total_score));
    scored
}

pub(crate) fn comparison_rows(
    directory: &InstrumentDirectory,
    scored_inputs: &[(QuantStockInput, String)],
    missing: Vec<UiQuantComparisonRow>,
) -> Vec<UiQuantComparisonRow> {
    let scored = score_multi_market_inputs(scored_inputs);
    let weakest_held = scored
        .iter()
        .filter(|row| row.role == QuantPositionRole::Held)
        .map(|row| row.total_score)
        .min();
    let mut scored_kr_candidates = 0_usize;
    let mut scored_us_candidates = 0_usize;
    let mut kept_candidates = 0_usize;
    let mut rows: Vec<UiQuantComparisonRow> = Vec::new();
    for row in &scored {
        if row.role == QuantPositionRole::Candidate {
            if kept_candidates >= MAX_SCORED_CANDIDATES {
                continue;
            }
            kept_candidates = kept_candidates.saturating_add(1);
            match row.market {
                KnownMarket::Kr => {
                    scored_kr_candidates = scored_kr_candidates.saturating_add(1);
                }
                KnownMarket::Us => {
                    scored_us_candidates = scored_us_candidates.saturating_add(1);
                }
            }
        }
        let Some(entry) = directory.entry(&row.symbol) else {
            continue;
        };
        let year = scored_inputs
            .iter()
            .find(|(input, _)| input.symbol == row.symbol)
            .map_or("", |(_, year)| year.as_str());
        let mut ui_row = base_row(&entry, row.role, UiComparisonData::Scored);
        ui_row.scores = Some(scores_of(row, year, weakest_held));
        rows.push(ui_row);
    }
    rows.extend(filter_missing_rows(
        missing,
        scored_kr_candidates,
        scored_us_candidates,
    ));
    rows
}

pub(super) async fn gather_within<O, Fut>(
    pending: Vec<Fut>,
    budget: Duration,
) -> Vec<Result<O, UiComparisonData>>
where
    Fut: Future<Output = Result<O, UiComparisonData>>,
{
    let total = pending.len();
    let mut out = Vec::new();
    let _finished_or_late = tokio::time::timeout(budget, async {
        for target in pending {
            out.push(target.await);
        }
    })
    .await;
    out.resize_with(total, || Err(UiComparisonData::Deferred));
    out
}

fn record_completed_slot<O>(
    slots: &mut [Option<Result<O, UiComparisonData>>],
    slot_index: usize,
    result: Result<O, UiComparisonData>,
) {
    if let Some(slot) = slots.get_mut(slot_index) {
        *slot = Some(result);
    }
}

fn poll_active_batch<O, Fut>(
    cx: &mut std::task::Context<'_>,
    queue: &mut std::collections::VecDeque<(usize, Pin<Box<Fut>>)>,
    active: &mut Vec<(usize, Pin<Box<Fut>>)>,
    slots: &mut [Option<Result<O, UiComparisonData>>],
    limit: usize,
) -> Poll<()>
where
    Fut: Future<Output = Result<O, UiComparisonData>>,
{
    loop {
        while active.len() < limit {
            let Some(next) = queue.pop_front() else {
                break;
            };
            active.push(next);
        }
        if active.is_empty() {
            return Poll::Ready(());
        }
        let mut still_active = Vec::with_capacity(active.len());
        let mut completed = false;
        while let Some((slot_index, mut fut)) = active.pop() {
            match fut.as_mut().poll(cx) {
                Poll::Ready(result) => {
                    completed = true;
                    record_completed_slot(slots, slot_index, result);
                }
                Poll::Pending => still_active.push((slot_index, fut)),
            }
        }
        *active = still_active;
        if !completed || queue.is_empty() {
            break;
        }
    }
    if active.is_empty() && queue.is_empty() {
        Poll::Ready(())
    } else {
        Poll::Pending
    }
}

pub(super) async fn gather_concurrent_within<O, Fut>(
    pending: Vec<Fut>,
    budget: Duration,
    max_concurrency: usize,
) -> Vec<Result<O, UiComparisonData>>
where
    Fut: Future<Output = Result<O, UiComparisonData>>,
{
    if max_concurrency <= 1 {
        return gather_within(pending, budget).await;
    }
    let total = pending.len();
    let limit = max_concurrency;
    let mut queue: std::collections::VecDeque<(usize, Pin<Box<Fut>>)> = pending
        .into_iter()
        .enumerate()
        .map(|(idx, fut)| (idx, Box::pin(fut)))
        .collect();
    let mut active: Vec<(usize, Pin<Box<Fut>>)> = Vec::with_capacity(limit.min(total));
    let mut slots: Vec<Option<Result<O, UiComparisonData>>> = (0..total).map(|_| None).collect();
    let _finished_or_late = tokio::time::timeout(
        budget,
        std::future::poll_fn(|cx| {
            poll_active_batch(cx, &mut queue, &mut active, &mut slots, limit)
        }),
    )
    .await;
    slots
        .into_iter()
        .map(|slot| slot.unwrap_or(Err(UiComparisonData::Deferred)))
        .collect()
}

#[derive(Debug, Clone)]
pub(crate) struct GatheredTarget {
    symbol: Symbol,
    role: QuantPositionRole,
    gathered_at: Timestamp,
    outcome: Result<(QuantStockInput, String), UiComparisonData>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReportKey {
    pub(crate) scope: String,
    pub(crate) at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum MemoryReport {
    Unsealed,
    Sealed(ReportKey),
}

#[derive(Debug, Clone)]
struct Remembered {
    report: MemoryReport,
    entries: Vec<GatheredTarget>,
}

#[derive(Debug, Default)]
pub(crate) struct ComparisonMemory(tokio::sync::Mutex<Option<Remembered>>);

impl ComparisonMemory {
    async fn remember_fresh(&self, entries: Vec<GatheredTarget>) {
        *self.0.lock().await = Some(Remembered {
            report: MemoryReport::Unsealed,
            entries,
        });
    }

    pub(crate) async fn seal(&self, report: ReportKey) {
        let mut kept = self.0.lock().await;
        if let Some(found) = kept.as_mut()
            && found.report == MemoryReport::Unsealed
        {
            found.report = MemoryReport::Sealed(report);
        }
    }

    pub(crate) async fn forget_unsealed(&self) {
        let mut kept = self.0.lock().await;
        let unsealed = kept
            .as_ref()
            .is_some_and(|found| found.report == MemoryReport::Unsealed);
        if unsealed {
            *kept = None;
        }
    }

    async fn recall(&self, report: &ReportKey) -> Vec<GatheredTarget> {
        match self.0.lock().await.as_ref() {
            Some(found) if found.report == MemoryReport::Sealed(report.clone()) => {
                found.entries.clone()
            }
            Some(_) | None => Vec::new(),
        }
    }

    async fn refresh(&self, report: &ReportKey, entries: Vec<GatheredTarget>) {
        let mut kept = self.0.lock().await;
        let replace = match kept.as_ref().map(|found| &found.report) {
            None => true,
            Some(MemoryReport::Unsealed) => false,
            Some(MemoryReport::Sealed(sealed)) => {
                sealed == report || (sealed.scope == report.scope && sealed.at < report.at)
            }
        };
        if replace {
            *kept = Some(Remembered {
                report: MemoryReport::Sealed(report.clone()),
                entries,
            });
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GatherMode {
    Fresh,
    RetryDeferred,
}

const MEMORY_REUSE_SECONDS: i64 = 21_600;

fn still_pending(outcome: &Result<(QuantStockInput, String), UiComparisonData>) -> bool {
    match outcome {
        Err(UiComparisonData::Deferred) => true,
        Ok(_)
        | Err(
            UiComparisonData::Scored
            | UiComparisonData::KeyMissing
            | UiComparisonData::SecContactMissing
            | UiComparisonData::NoFinancials
            | UiComparisonData::FinancialFormat
            | UiComparisonData::UnreadableStatements
            | UiComparisonData::NoShareCount
            | UiComparisonData::NotCommonShare
            | UiComparisonData::NotCollected
            | UiComparisonData::ShortHistory
            | UiComparisonData::FetchFailed,
        ) => false,
    }
}

fn reusable(
    remembered: &[GatheredTarget],
    symbol: &Symbol,
    role: QuantPositionRole,
    now: Timestamp,
) -> Option<GatheredTarget> {
    let now_seconds = *now.utc_seconds().as_i64();
    remembered
        .iter()
        .find(|item| {
            item.symbol == *symbol
                && item.role == role
                && !still_pending(&item.outcome)
                && now_seconds.saturating_sub(*item.gathered_at.utc_seconds().as_i64())
                    <= MEMORY_REUSE_SECONDS
        })
        .cloned()
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct GatherPlan<'a> {
    pub(crate) mode: GatherMode,
    pub(crate) remembered: &'a [GatheredTarget],
    pub(crate) now: Timestamp,
}

#[derive(Clone, Copy)]
pub(super) struct ComparisonScope<'a> {
    pub(super) book: Option<&'a inputs::Book>,
    pub(super) candidate_pool: &'a [Symbol],
    pub(super) now: Timestamp,
}

pub(crate) async fn gather_comparison<F: application::Fundamentals, B: BrokerRead>(
    fundamentals: &F,
    broker_read: &B,
    targets: &[(DirectoryEntry, QuantPositionRole)],
    plan: GatherPlan<'_>,
) -> Vec<GatheredTarget> {
    let halt = std::sync::Arc::new(GatherHalt::new());
    let mut settled: Vec<Option<GatheredTarget>> = Vec::with_capacity(targets.len());
    let mut pending = Vec::new();
    let mut pending_slots = Vec::new();
    for (index, (entry, role)) in targets.iter().enumerate() {
        let symbol = entry.master.row().symbol.clone();
        if share_class_eligibility(entry) == SecurityEligibility::ExcludedType {
            settled.push(Some(GatheredTarget {
                symbol,
                role: *role,
                gathered_at: plan.now,
                outcome: Err(UiComparisonData::NotCommonShare),
            }));
            continue;
        }
        let reused = match plan.mode {
            GatherMode::Fresh => None,
            GatherMode::RetryDeferred => reusable(plan.remembered, &symbol, *role, plan.now),
        };
        if let Some(found) = reused {
            settled.push(Some(found));
            continue;
        }
        settled.push(None);
        pending_slots.push(index);
        pending.push(gather_target_parts(
            fundamentals,
            broker_read,
            entry,
            *role,
            TargetRead {
                now: plan.now,
                halt: std::sync::Arc::clone(&halt),
            },
        ));
    }
    let gathered =
        gather_concurrent_within(pending, COMPARISON_BUDGET, MAX_CONCURRENT_GATHERS).await;
    for (index, result) in pending_slots.into_iter().zip(gathered) {
        if let (Some(slot), Some((entry, role))) = (settled.get_mut(index), targets.get(index)) {
            *slot = Some(GatheredTarget {
                symbol: entry.master.row().symbol.clone(),
                role: *role,
                gathered_at: plan.now,
                outcome: result.map(|found| (found.input, found.fiscal_year)),
            });
        }
    }
    settled.into_iter().flatten().collect()
}

pub(crate) fn rows_from_gathered(
    directory: &InstrumentDirectory,
    targets: &[(DirectoryEntry, QuantPositionRole)],
    gathered: &[GatheredTarget],
) -> Vec<UiQuantComparisonRow> {
    let mut scored_inputs: Vec<(QuantStockInput, String)> = Vec::new();
    let mut missing: Vec<UiQuantComparisonRow> = Vec::new();
    for ((entry, role), item) in targets.iter().zip(gathered) {
        match &item.outcome {
            Ok((input, year)) => scored_inputs.push((input.clone(), year.clone())),
            Err(data) => missing.push(base_row(entry, *role, *data)),
        }
    }
    comparison_rows(directory, &scored_inputs, missing)
}

pub(super) async fn build_candidate_comparison_rows<R: Runtime, P: PortTypes>(
    app: &AppHandle<R>,
    ports: &Ports<P>,
    book: Option<&inputs::Book>,
    candidate_pool: &[Symbol],
    now: Timestamp,
) -> Vec<UiQuantComparisonRow> {
    let scope = ComparisonScope {
        book,
        candidate_pool,
        now,
    };
    build_comparison_rows_in(app, ports, scope, None).await
}

#[derive(Clone, Copy)]
pub(crate) struct RowsRequest<'a> {
    pub(crate) held: &'a [Symbol],
    pub(crate) candidate_pool: &'a [Symbol],
    pub(crate) now: Timestamp,
    pub(crate) report: Option<&'a ReportKey>,
}

pub(crate) async fn rows_with_memory<F: application::Fundamentals, B: BrokerRead>(
    memory: Option<&ComparisonMemory>,
    fundamentals: &F,
    broker_read: &B,
    directory: &InstrumentDirectory,
    request: RowsRequest<'_>,
) -> Vec<UiQuantComparisonRow> {
    let pool = eligible_candidate_pool(directory, request.candidate_pool);
    let targets = select_multi_market_comparison_targets(directory, request.held, &pool);
    let remembered = match (memory, request.report) {
        (Some(kept), Some(report)) => kept.recall(report).await,
        (Some(_) | None, None) | (None, Some(_)) => Vec::new(),
    };
    let mode = request
        .report
        .map_or(GatherMode::Fresh, |_report| GatherMode::RetryDeferred);
    let gathered = gather_comparison(
        fundamentals,
        broker_read,
        &targets,
        GatherPlan {
            mode,
            remembered: &remembered,
            now: request.now,
        },
    )
    .await;
    let rows = rows_from_gathered(directory, &targets, &gathered);
    match (memory, request.report) {
        (Some(kept), Some(report)) => kept.refresh(report, gathered).await,
        (Some(kept), None) => kept.remember_fresh(gathered).await,
        (None, Some(_) | None) => {}
    }
    rows
}

pub(super) async fn build_comparison_rows_in<R: Runtime, P: PortTypes>(
    app: &AppHandle<R>,
    ports: &Ports<P>,
    scope: ComparisonScope<'_>,
    report: Option<&ReportKey>,
) -> Vec<UiQuantComparisonRow> {
    let Some(directory) = app.try_state::<InstrumentDirectory>() else {
        return Vec::new();
    };
    let held_vec = scope.book.map_or_else(Vec::new, inputs::Book::held_symbols);
    let memory = app.try_state::<ComparisonMemory>();
    rows_with_memory(
        memory.as_ref().map(tauri::State::inner),
        ports.fundamentals.as_ref(),
        ports.broker_read.as_ref(),
        directory.inner(),
        RowsRequest {
            held: &held_vec,
            candidate_pool: scope.candidate_pool,
            now: scope.now,
            report,
        },
    )
    .await
}

pub(super) async fn forget_unsealed_comparison<R: Runtime>(app: &AppHandle<R>) {
    if let Some(memory) = app.try_state::<ComparisonMemory>() {
        memory.forget_unsealed().await;
    }
}

pub(super) async fn seal_comparison_memory<R: Runtime>(app: &AppHandle<R>, report: ReportKey) {
    if let Some(memory) = app.try_state::<ComparisonMemory>() {
        memory.seal(report).await;
    }
}
