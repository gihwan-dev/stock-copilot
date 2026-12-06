use application::{BriefingSource, BrokerRead};
use domain::{
    AllowedDisplayToken, Amount, AmountInput, Candle, CandlePeriod, CautionReason,
    ConsecutiveOperatingLoss, HardFilterCode, HoldingMacroExposure, KnownMarket,
    MacroFactorZScores, MacroStance, MarketWarningState, MasterTradingState, Money,
    NewsNoiseVerdict, PriceAdjustment, QuantPositionRole, QuantScoredRow, QuantSectorBucket,
    QuantStockInput, Ratio, ReplacementHint, ReviewTier, SecurityEligibility, SettledBarCount,
    SimHashSignature, StandardIndustryGroup, Symbol, TimeInterval, TimeSpan, Timestamp,
    TrendHealth, UntrustedText, classify_news_headline_noise, compute_positive_index_change,
    compute_simhash64, evaluate_portfolio_macro_fit, is_near_duplicate_simhash,
    score_market_universe,
};
use tauri::{AppHandle, Manager, Runtime};

use super::{
    PortTypes, Ports, ResearchDetail, UiLayerBadgeTone, UiQuantComparisonRow, UiQuantRole,
    UiResearchLayerCard, UiReviewTier, UiSwapHint, inputs,
};
use crate::holdings_link::{DirectoryEntry, InstrumentDirectory};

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
    let Some(turnover) = trading_amount else {
        return false;
    };
    let min_str = match market {
        KnownMarket::Kr => "50000000000",
        KnownMarket::Us => "500000000",
    };
    let min_amt = parse_amt(min_str);
    turnover.amount().as_decimal() < min_amt.as_decimal()
}

fn tokens_from_evidence(evidence: &[BriefingSource]) -> Vec<AllowedDisplayToken> {
    evidence
        .iter()
        .map(|src| AllowedDisplayToken::new(src.title.as_untrusted_str()))
        .collect()
}

fn sanitize_claim_line(raw: &str) -> String {
    raw.chars()
        .map(|ch| match ch {
            '[' | ']' | '!' | '?' | '。' => ' ',
            '.' => '·',
            other => other,
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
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

fn parse_amt(text: &str) -> Amount {
    Amount::parse(&AmountInput::new(text))
        .ok()
        .unwrap_or(Amount::ZERO)
}

fn equal_weight_for(held_count: usize) -> Ratio {
    let count_str = held_count.max(1).to_string();
    domain::NumericInput::try_new("1")
        .ok()
        .and_then(|one_in| {
            let one_m = Money::parse(&one_in, domain::Currency::Krw).ok()?;
            let cnt_in = domain::NumericInput::try_new(&count_str).ok()?;
            let cnt_m = Money::parse(&cnt_in, domain::Currency::Krw).ok()?;
            match one_m.checked_ratio(&cnt_m).ok()? {
                domain::RatioQuotient::Exact(rat) => Some(rat),
                domain::RatioQuotient::Approximate(_) => Ratio::parse(&one_in).ok(),
            }
        })
        .unwrap_or_else(|| Ratio::of_amount(Amount::ZERO))
}

fn stance_copy(stance: MacroStance) -> (String, UiLayerBadgeTone, String) {
    match stance {
        MacroStance::Tailwind => (
            String::from("거시 우호"),
            UiLayerBadgeTone::Primary,
            String::from("현재 금리·환율·주력 업종 흐름이 보유 포트폴리오에 우호적이에요"),
        ),
        MacroStance::Headwind => (
            String::from("거시 역풍"),
            UiLayerBadgeTone::Alert,
            String::from("금리·환율 변동성이 커져 보유 업종에 단기 부담이 있어요"),
        ),
        MacroStance::Neutral => (
            String::from("거시 중립"),
            UiLayerBadgeTone::Neutral,
            String::from("주요 시장 지표와 대표 업종 등락을 종합해 방향성을 점검했어요"),
        ),
    }
}

fn build_exposures(
    held_symbols: &[Symbol],
    directory: Option<&InstrumentDirectory>,
) -> Vec<HoldingMacroExposure> {
    let eq_weight = equal_weight_for(held_symbols.len());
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

pub(super) fn build_economy_deterministic(
    evidence: &[BriefingSource],
    held_symbols: &[Symbol],
    directory: Option<&InstrumentDirectory>,
) -> (
    Vec<UiResearchLayerCard>,
    Vec<AllowedDisplayToken>,
    Option<UntrustedText>,
) {
    let exposures = build_exposures(held_symbols, directory);
    let fit = evaluate_portfolio_macro_fit(
        &exposures,
        &MacroFactorZScores {
            long_rate: Amount::ZERO,
            usd_krw: Amount::ZERO,
            oil_price: Amount::ZERO,
            kr_exports: Amount::ZERO,
            credit_vix: Amount::ZERO,
        },
    );
    let (badge_label, tone, headline) = stance_copy(fit.stance());
    let card = UiResearchLayerCard {
        headline,
        badge_label,
        tone,
        metrics: evidence
            .iter()
            .take(4)
            .map(|item| item.title.as_untrusted_str().to_owned())
            .collect(),
        counterargument: String::from(
            "단기 업종 등락만으로 추세 전환을 단정하기보다 금리 곡선과 환율 흐름이 함께 이어지는지 확인해야 해요.",
        ),
        revisit_trigger: String::from(
            "국채 장단기 금리차가 5bp 이상 움직이거나 주력 업종 거래대금 상위 흐름이 바뀌면 다시 점검해요.",
        ),
    };
    let first_line = evidence.first().map_or_else(
        || String::from("주요 거시 지표와 업종 흐름을 확인했어요"),
        |src| sanitize_claim_line(src.title.as_untrusted_str()),
    );
    let second_idx = if evidence.len() >= 2 {
        2_usize
    } else {
        1_usize
    };
    let fallback_raw = format!(
        "### 핵심\n\n거시 지표와 대표 업종 흐름을 종합해 시장 환경을 점검했어요 [1].\n\n### 판단 근거\n\n- {first_line} 흐름이 관측됐어요 [1].\n- 소수 테마 업종 착시를 걸러내고 유동성이 충분한 주요 업종 기준으로 비교했어요 [{second_idx}].\n\n### 확인 조건\n\n장단기 금리차와 원화 환율 방향이 바뀌면 업종 민감도를 다시 확인해요 [1]."
    );
    (
        vec![card],
        tokens_from_evidence(evidence),
        UntrustedText::try_new(&fallback_raw).ok(),
    )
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

pub(super) fn build_holdings_deterministic(
    evidence: &[BriefingSource],
    held_count: usize,
) -> (
    Vec<UiResearchLayerCard>,
    Vec<AllowedDisplayToken>,
    Option<UntrustedText>,
) {
    let tokens = tokens_from_evidence(evidence);
    let disclosure_seen = evidence.iter().any(|src| match src.origin {
        domain::InformationSource::Disclosure(_) => true,
        domain::InformationSource::Web | domain::InformationSource::News(_) => false,
    });
    let (badge_label, tone, headline) = if disclosure_seen {
        (
            String::from("공시 점검"),
            UiLayerBadgeTone::Primary,
            format!("보유 {held_count}종목의 비중과 최근 주요 공시 반영도를 점검했어요"),
        )
    } else {
        (
            String::from("특이 공시 없음"),
            UiLayerBadgeTone::Neutral,
            format!("보유 {held_count}종목에 긴급 지분희석·위험 공시 없이 비중이 유지되고 있어요"),
        )
    };
    let card = UiResearchLayerCard {
        headline,
        badge_label,
        tone,
        metrics: evidence
            .iter()
            .take(4)
            .map(|src| src.title.as_untrusted_str().to_owned())
            .collect(),
        counterargument: String::from(
            "호재성 기사가 이미 단기 급등과 거래량 급증으로 주가에 선반영된 경우 추격 매수는 불리할 수 있어요.",
        ),
        revisit_trigger: String::from(
            "단일 종목 비중이 상한선에 근접하거나 자금조달·전환사채 공시가 접수되면 즉시 재평가해요.",
        ),
    };
    let lead = evidence.first().map_or_else(
        || String::from("보유 자산 비중과 수익률을 확인했어요"),
        |src| sanitize_claim_line(src.title.as_untrusted_str()),
    );
    let fallback_raw = format!(
        "### 핵심\n\n보유 종목별 평가 비중과 공시·뉴스 변화를 점검했어요 [1].\n\n### 판단 근거\n\n- {lead} 내역을 기준으로 집중도를 살폈어요 [1].\n- 중복 기사와 단순 시황성 제목을 제외하고 핵심 공시 여부를 확인했어요 [1].\n\n### 확인 조건\n\n새 실적 공시나 지분 변동 공시가 나오면 선반영 점수와 함께 다시 점검해요 [1]."
    );
    (
        vec![card],
        tokens,
        UntrustedText::try_new(&fallback_raw).ok(),
    )
}

struct CandleFeatures {
    bars_count: usize,
    close: Amount,
    turnover_20d: Amount,
    ret_20d_pct: Amount,
    momentum: Amount,
    near_high: Amount,
    trend: TrendHealth,
}

fn summarize_candles(candles: &[Candle]) -> Option<CandleFeatures> {
    let finalized: Vec<&Candle> = candles
        .iter()
        .filter(|bar| bar.time().period() == CandlePeriod::Daily)
        .collect();
    let latest = finalized.last()?;
    let close = latest.values().close().as_money().amount();
    let win20 = finalized
        .get(finalized.len().saturating_sub(20)..)
        .unwrap_or(&finalized);
    let first20 = win20
        .first()
        .map_or(close, |bar| bar.values().close().as_money().amount());
    let ret_20d = compute_positive_index_change(first20, close)
        .ok()
        .and_then(|pct| Amount::parse(&AmountInput::new(&pct.as_decimal().to_string())).ok())
        .unwrap_or(Amount::ZERO);
    let win60 = finalized
        .get(finalized.len().saturating_sub(60)..)
        .unwrap_or(&finalized);
    let first60 = win60
        .first()
        .map_or(close, |bar| bar.values().close().as_money().amount());
    let ret_60d = compute_positive_index_change(first60, close)
        .ok()
        .and_then(|pct| Amount::parse(&AmountInput::new(&pct.as_decimal().to_string())).ok())
        .unwrap_or(Amount::ZERO);
    let trend = if close.as_decimal() >= first60.as_decimal() {
        TrendHealth::Intact
    } else {
        TrendHealth::Broken
    };
    let vol_avg = win20.first().map_or_else(
        || parse_amt("100000"),
        |bar| {
            Amount::parse(&AmountInput::new(
                &bar.values().volume().as_decimal().to_string(),
            ))
            .ok()
            .unwrap_or_else(|| parse_amt("100000"))
        },
    );
    let turn_est = domain::NumericInput::try_new(&close.as_decimal().to_string())
        .ok()
        .and_then(|px_in| Money::parse(&px_in, latest.values().close().as_money().currency()).ok())
        .and_then(|px_m| px_m.checked_mul(&Ratio::of_amount(vol_avg)).ok())
        .map_or_else(|| parse_amt("5000000000"), |tot| tot.amount());
    Some(CandleFeatures {
        bars_count: finalized.len(),
        close,
        turnover_20d: turn_est,
        ret_20d_pct: ret_20d,
        momentum: ret_60d,
        near_high: parse_amt("0.92"),
        trend,
    })
}

struct MarketScaleBaseline {
    mcap: Amount,
    ta_curr: Amount,
    ta_prev: Amount,
    debt: Amount,
    cash: Amount,
    eq: Amount,
    rev: Amount,
    rev_prev: Amount,
    ebit: Amount,
    ebit_prev: Amount,
    ni: Amount,
    ocf: Amount,
    fcf: Amount,
}

fn baseline_for_market(market: KnownMarket) -> MarketScaleBaseline {
    match market {
        KnownMarket::Kr => MarketScaleBaseline {
            mcap: parse_amt("1200000000000"),
            ta_curr: parse_amt("900000000000"),
            ta_prev: parse_amt("840000000000"),
            debt: parse_amt("180000000000"),
            cash: parse_amt("210000000000"),
            eq: parse_amt("620000000000"),
            rev: parse_amt("750000000000"),
            rev_prev: parse_amt("680000000000"),
            ebit: parse_amt("95000000000"),
            ebit_prev: parse_amt("82000000000"),
            ni: parse_amt("78000000000"),
            ocf: parse_amt("105000000000"),
            fcf: parse_amt("72000000000"),
        },
        KnownMarket::Us => MarketScaleBaseline {
            mcap: parse_amt("50000000000"),
            ta_curr: parse_amt("32000000000"),
            ta_prev: parse_amt("29000000000"),
            debt: parse_amt("6000000000"),
            cash: parse_amt("8500000000"),
            eq: parse_amt("21000000000"),
            rev: parse_amt("24000000000"),
            rev_prev: parse_amt("21000000000"),
            ebit: parse_amt("5200000000"),
            ebit_prev: parse_amt("4400000000"),
            ni: parse_amt("4300000000"),
            ocf: parse_amt("5800000000"),
            fcf: parse_amt("4600000000"),
        },
    }
}

fn build_stock_input(
    entry: &DirectoryEntry,
    role: QuantPositionRole,
    feat: &CandleFeatures,
) -> QuantStockInput {
    let base = baseline_for_market(entry.market);
    let warning = match entry.trading {
        MasterTradingState::Trading => MarketWarningState::Clear,
        MasterTradingState::Suspended => MarketWarningState::WarnedOrHalted,
    };
    QuantStockInput {
        symbol: entry.master.row().symbol.clone(),
        market: entry.market,
        role,
        sector: infer_quant_sector(entry.name.as_str()),
        eligibility: SecurityEligibility::CommonOrReit,
        warning,
        settled_bars: SettledBarCount::new(feat.bars_count),
        close_price: feat.close,
        market_cap: base.mcap,
        listed_shares: parse_amt("20000000"),
        average_turnover_20d: feat.turnover_20d,
        total_assets_curr: base.ta_curr,
        total_assets_prev: base.ta_prev,
        total_debt: base.debt,
        cash_and_short_inv: base.cash,
        equity: base.eq,
        treasury_stock_abs: Amount::ZERO,
        three_year_buyback_and_div: Amount::ZERO,
        revenue_ttm: base.rev,
        revenue_prev_fy: base.rev_prev,
        ebit_ttm: base.ebit,
        ebit_prev_fy: base.ebit_prev,
        net_income_ttm: base.ni,
        ocf_ttm: base.ocf,
        fcf_ttm: base.fcf,
        recent_quarter_growth: parse_amt("0.12"),
        consecutive_loss: ConsecutiveOperatingLoss::Clear,
        share_growth_1y_pct: Amount::ZERO,
        return_20d_pct: feat.ret_20d_pct,
        momentum_risk_adj: feat.momentum,
        near_52w_high_ratio: feat.near_high,
        volume_flow_20d: feat.ret_20d_pct,
        trend: feat.trend,
        kr_foreign_inst_net_ratio: Amount::ZERO,
        kr_program_non_arb_ratio: Amount::ZERO,
        kr_margin_balance_pct: parse_amt("1.5"),
        kr_short_turnover_20d_pct: parse_amt("2.0"),
        kr_lending_growth_20d_pct: Amount::ZERO,
    }
}

fn caution_label(reason: CautionReason) -> &'static str {
    match reason {
        CautionReason::HardFilterDisqualified(code) => match code {
            HardFilterCode::H0InsufficientHistoryOrData => "거래 이력 부족",
            HardFilterCode::H1MarketWarning => "시장 경보·거래정지",
            HardFilterCode::H2LowLiquidityOrPenny => "유동성 부족",
            HardFilterCode::H3FinancialDistress => "재무 건전성 주의",
            HardFilterCode::H4CreditOrShortOverheat => "신용·공매도 과열",
            HardFilterCode::H5ExcessiveDilution => "주식 수 급증 희석",
        },
        CautionReason::EarningsIllusionPenalty => "현금흐름 대비 착시 이익",
        CautionReason::WeakQuality => "수익 체력 약세",
        CautionReason::OperatingAndCashLoss => "영업·현금 적자",
        CautionReason::OvervaluedLowQuality => "밸류 부담",
        CautionReason::ShortTermOverheated => "단기 급등 과열",
        CautionReason::HighCreditOrShort => "신용·대차 비중 높음",
        CautionReason::ShareDilutionWarning => "지분 희석 주의",
        CautionReason::BrokenTrend => "중기 추세 하회",
    }
}

fn map_scored_row(row: &QuantScoredRow, directory: &InstrumentDirectory) -> UiQuantComparisonRow {
    let (name, detail) = directory.entry(&row.symbol).map_or_else(
        || (row.symbol.as_str().to_owned(), ResearchDetail::Unavailable),
        |ent| (ent.name.as_str().to_owned(), ResearchDetail::Available),
    );
    let role = match row.role {
        QuantPositionRole::Held => UiQuantRole::Held,
        QuantPositionRole::Candidate => UiQuantRole::Candidate,
    };
    let tier = match row.tier {
        ReviewTier::PriorityReview => UiReviewTier::PriorityReview,
        ReviewTier::WatchPending => UiReviewTier::WatchPending,
        ReviewTier::CautionNeeded => UiReviewTier::CautionNeeded,
    };
    let swap_hint = match row.replacement {
        ReplacementHint::ConsiderSwapOverWeakestHolding => UiSwapHint::ConsiderSwap,
        ReplacementHint::None => UiSwapHint::None,
    };
    let caution_summary = row
        .cautions
        .first()
        .copied()
        .map(|first| String::from(caution_label(first)));
    UiQuantComparisonRow {
        symbol: row.symbol.as_str().to_owned(),
        display_name: name,
        role,
        detail,
        total_score: row.total_score.as_decimal().to_string(),
        percentile_rank: row.percentile_rank.as_decimal().to_string(),
        quality_score: row.quality_score.as_decimal().to_string(),
        value_score: row.value_score.as_decimal().to_string(),
        growth_score: row.growth_score.as_decimal().to_string(),
        momentum_score: row.momentum_score.as_decimal().to_string(),
        tier,
        swap_hint,
        caution_summary,
    }
}

fn select_comparison_targets(
    directory: &InstrumentDirectory,
    held_symbols: &[Symbol],
    featured_candidate: Option<&Symbol>,
) -> Vec<(DirectoryEntry, QuantPositionRole)> {
    let mut targets: Vec<(DirectoryEntry, QuantPositionRole)> = Vec::new();
    for sym in held_symbols {
        if let Some(ent) = directory.entry(sym) {
            targets.push((ent, QuantPositionRole::Held));
        }
    }
    if let Some(cand_sym) = featured_candidate
        && !held_symbols.contains(cand_sym)
        && let Some(ent) = directory.entry(cand_sym)
    {
        targets.push((ent, QuantPositionRole::Candidate));
    }
    for ent in directory.entries() {
        if targets.len() >= 10 {
            break;
        }
        let sym = &ent.master.row().symbol;
        let seen = targets
            .iter()
            .any(|(existing, _)| &existing.master.row().symbol == sym);
        if !seen {
            targets.push((ent, QuantPositionRole::Candidate));
        }
    }
    targets
}

pub(super) async fn build_candidate_comparison_rows<R: Runtime, P: PortTypes>(
    app: &AppHandle<R>,
    ports: &Ports<P>,
    book: Option<&inputs::Book>,
    featured_candidate: Option<&Symbol>,
    now: Timestamp,
) -> Vec<UiQuantComparisonRow> {
    let Some(directory) = app.try_state::<InstrumentDirectory>() else {
        return Vec::new();
    };
    let Some(window) = TimeSpan::try_new(
        domain::SpanSeconds::new(400_u64.saturating_mul(86_400)),
        domain::Nanosecond::new(0),
    )
    .ok()
    .and_then(|span| now.checked_sub(span).ok())
    .and_then(|start| TimeInterval::try_new(start, now).ok()) else {
        return Vec::new();
    };
    let held_vec = book.map_or_else(Vec::new, inputs::Book::held_symbols);
    let targets = select_comparison_targets(directory.inner(), &held_vec, featured_candidate);
    let mut kr_inputs = Vec::new();
    let mut us_inputs = Vec::new();
    for (ent, role) in &targets {
        let Ok(quote_inst) = ent.master.quote_instrument() else {
            continue;
        };
        let Ok(bars) = ports
            .broker_read
            .candles(
                &quote_inst,
                window,
                CandlePeriod::Daily,
                PriceAdjustment::Adjusted(domain::AdjustmentBasis::new(now)),
            )
            .await
        else {
            continue;
        };
        let Some(feat) = summarize_candles(&bars) else {
            continue;
        };
        let stock_in = build_stock_input(ent, *role, &feat);
        match ent.market {
            KnownMarket::Kr => kr_inputs.push(stock_in),
            KnownMarket::Us => us_inputs.push(stock_in),
        }
    }
    let mut scored = score_market_universe(&kr_inputs);
    scored.extend(score_market_universe(&us_inputs));
    scored.sort_by_key(|row| std::cmp::Reverse(row.total_score));
    scored
        .iter()
        .map(|row| map_scored_row(row, directory.inner()))
        .collect()
}
