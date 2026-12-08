use application::{
    BriefingSource, BrokerRead, FundamentalsReading, MacroFactorKind, MacroFactorLevel,
    MacroFactorReading, read_annual_fundamentals, read_macro_factors,
};
use domain::{
    AllowedDisplayToken, Amount, CalendarDate, CandlePeriod, CautionReason, DisplayPrecision,
    ExcludedSecurityType, HardFilterCode, HoldingMacroExposure, KnownMarket, MacroStance,
    MarketWarningState, MasterTradingState, MemberCount, Money, NewsNoiseVerdict, PriceAdjustment,
    QuantPositionRole, QuantScoredRow, QuantSectorBucket, QuantStockInput, QuantStockSources,
    ReplacementHint, ReviewTier, SectorTurnoverVerdict, SimHashSignature, StandardIndustryGroup,
    Symbol, TimeInterval, TimeSpan, Timestamp, assemble_quant_stock_input,
    classify_news_headline_noise, classify_sector_turnover, compute_simhash64, display_amount,
    equal_portfolio_weight, evaluate_portfolio_macro_fit, is_near_duplicate_simhash,
    score_market_universe, summarize_daily_prices,
};
use std::future::Future;
use std::time::Duration;

use tauri::{AppHandle, Manager, Runtime};

use super::{
    PortTypes, Ports, ResearchDetail, UiCautionCode, UiComparisonData, UiLayerStatus,
    UiMacroFactor, UiMacroFactorKind, UiQuantComparisonRow, UiQuantRole, UiQuantScores,
    UiResearchLayerCard, UiReviewTier, UiSwapHint, inputs,
};
use crate::holdings_link::{DirectoryEntry, InstrumentDirectory};

const COMPARISON_BUDGET: Duration = Duration::from_secs(140);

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

fn infer_quant_sector(name: &str) -> QuantSectorBucket {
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
    let reading = read_macro_factors(ports.macro_series.as_ref(), now).await;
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

fn score_text(score: domain::QuantScore) -> String {
    DisplayPrecision::try_new(1).map_or_else(
        |_error| score.as_decimal().to_string(),
        |precision| score.display(precision).as_str().to_owned(),
    )
}

fn scores_of(row: &QuantScoredRow, fiscal_year: &str) -> UiQuantScores {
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
        swap_hint: match row.replacement {
            ReplacementHint::ConsiderSwapOverWeakestHolding => UiSwapHint::ConsiderSwap,
            ReplacementHint::None => UiSwapHint::None,
        },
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

pub(super) const fn fundamentals_gap(reading: &FundamentalsReading) -> Option<UiComparisonData> {
    match reading {
        FundamentalsReading::Ready(_) => None,
        FundamentalsReading::NotConfigured => Some(UiComparisonData::KeyMissing),
        FundamentalsReading::NoData => Some(UiComparisonData::NoFinancials),
        FundamentalsReading::Unavailable => Some(UiComparisonData::FetchFailed),
    }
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

pub(super) struct ScoredTarget {
    input: QuantStockInput,
    fiscal_year: String,
}

async fn fetch_daily_candles<B: BrokerRead>(
    broker_read: &B,
    entry: &DirectoryEntry,
    now: Timestamp,
) -> Result<Vec<domain::Candle>, UiComparisonData> {
    let quote = entry
        .master
        .quote_instrument()
        .map_err(|_error| UiComparisonData::FetchFailed)?;
    let window = price_window(now).ok_or(UiComparisonData::FetchFailed)?;
    broker_read
        .candles(
            &quote,
            window,
            CandlePeriod::Daily,
            PriceAdjustment::Adjusted(domain::AdjustmentBasis::new(now)),
        )
        .await
        .map_err(|_error| UiComparisonData::FetchFailed)
}

fn unwrap_annual_reading(
    reading: FundamentalsReading,
) -> Result<Box<application::AnnualFundamentals>, UiComparisonData> {
    match reading {
        FundamentalsReading::Ready(annual) => Ok(annual),
        other @ (FundamentalsReading::NotConfigured
        | FundamentalsReading::NoData
        | FundamentalsReading::Unavailable) => {
            Err(fundamentals_gap(&other).unwrap_or(UiComparisonData::FetchFailed))
        }
    }
}

pub(super) async fn gather_target_parts<F: application::Fundamentals, B: BrokerRead>(
    fundamentals: &F,
    broker_read: &B,
    entry: &DirectoryEntry,
    role: QuantPositionRole,
    now: Timestamp,
) -> Result<ScoredTarget, UiComparisonData> {
    match entry.market {
        KnownMarket::Kr => {}
        KnownMarket::Us => return Err(UiComparisonData::NotCollected),
    }
    let symbol = &entry.master.row().symbol;
    let reading = read_annual_fundamentals(fundamentals, symbol, now).await;
    let annual = unwrap_annual_reading(reading)?;
    let bars = fetch_daily_candles(broker_read, entry, now).await?;
    let prices = summarize_daily_prices(&bars).ok_or(UiComparisonData::ShortHistory)?;
    let input = assemble_quant_stock_input(&QuantStockSources {
        symbol: symbol.clone(),
        market: entry.market,
        role,
        sector: infer_quant_sector(entry.name.as_str()),
        warning: match entry.trading {
            MasterTradingState::Trading => MarketWarningState::Clear,
            MasterTradingState::Suspended => MarketWarningState::WarnedOrHalted,
        },
        prices,
        shares_outstanding: annual.shares_outstanding,
        latest_year: annual.latest,
        previous_year: annual.previous,
    });
    Ok(ScoredTarget {
        input,
        fiscal_year: annual.fiscal_year.as_i32().to_string(),
    })
}

async fn gather_target<P: PortTypes>(
    ports: &Ports<P>,
    entry: &DirectoryEntry,
    role: QuantPositionRole,
    now: Timestamp,
) -> Result<ScoredTarget, UiComparisonData> {
    gather_target_parts(
        ports.fundamentals.as_ref(),
        ports.broker_read.as_ref(),
        entry,
        role,
        now,
    )
    .await
}

pub(super) fn comparison_rows(
    directory: &InstrumentDirectory,
    scored_inputs: &[(QuantStockInput, String)],
    missing: Vec<UiQuantComparisonRow>,
) -> Vec<UiQuantComparisonRow> {
    let inputs_only: Vec<QuantStockInput> = scored_inputs
        .iter()
        .map(|(input, _)| input.clone())
        .collect();
    let mut scored = score_market_universe(&inputs_only);
    scored.sort_by_key(|row| std::cmp::Reverse(row.total_score));
    let mut rows: Vec<UiQuantComparisonRow> = scored
        .iter()
        .filter_map(|row| {
            let entry = directory.entry(&row.symbol)?;
            let year = scored_inputs
                .iter()
                .find(|(input, _)| input.symbol == row.symbol)
                .map_or("", |(_, year)| year.as_str());
            let mut ui_row = base_row(&entry, row.role, UiComparisonData::Scored);
            ui_row.scores = Some(scores_of(row, year));
            Some(ui_row)
        })
        .collect();
    rows.extend(missing);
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

pub(super) async fn build_candidate_comparison_rows<R: Runtime, P: PortTypes>(
    app: &AppHandle<R>,
    ports: &Ports<P>,
    book: Option<&inputs::Book>,
    candidate_pool: &[Symbol],
    now: Timestamp,
) -> Vec<UiQuantComparisonRow> {
    let Some(directory) = app.try_state::<InstrumentDirectory>() else {
        return Vec::new();
    };
    let held_vec = book.map_or_else(Vec::new, inputs::Book::held_symbols);
    let targets = select_comparison_targets(directory.inner(), &held_vec, candidate_pool);
    let mut pending = Vec::new();
    for (entry, role) in &targets {
        pending.push(gather_target(ports, entry, *role, now));
    }
    let gathered = gather_within(pending, COMPARISON_BUDGET).await;
    let mut scored_inputs: Vec<(QuantStockInput, String)> = Vec::new();
    let mut missing: Vec<UiQuantComparisonRow> = Vec::new();
    for ((entry, role), result) in targets.iter().zip(gathered) {
        match result {
            Ok(found) => scored_inputs.push((found.input, found.fiscal_year)),
            Err(data) => missing.push(base_row(entry, *role, data)),
        }
    }
    comparison_rows(directory.inner(), &scored_inputs, missing)
}
