use std::collections::BTreeMap;
use std::sync::{OnceLock, RwLock};

use application::ScorecardView;
use domain::{
    Amount, AmountInput, BuyRuleInputs, Candle, ConditionOutcome, GaugeCapFlag, HeldWatchInputs,
    HysteresisLatch, InstrumentId, JudgedSampleCount, MarketTradingStatus, Price,
    SampleReadinessStage, ShortfallMeasurement, Symbol, Timestamp, TrailingStopOutcome,
    ValuedHolding, WatchCardState, assess_buy_rule, assess_trailing_stop,
    build_probability_gauge_facts, classify_sample_readiness, estimated_entry,
    evaluate_unheld_from_rule_inputs, step_held_watch_state, step_unheld_watch_state,
};
use serde::Serialize;
use specta::Type;

use super::{
    SignalsIpcState, SubmissionRecord, UiBuyCondition, UiMarketState, UiSignalDirection,
    market_state, ui_condition,
};
use crate::holdings_link::InstrumentDirectory;
use crate::ipc::instruments::{
    InstrumentsIpcState, Tracked, UiInstrumentOrigin, current_holdings, last_prices,
    recent_daily_candles,
};
use crate::ipc::portfolio::{UiMoney, ui_money};
use crate::ipc::state::ScreenState;

const RULE_LOOKBACK_DAYS: u64 = 400;

static WATCH_LATCHES: OnceLock<RwLock<BTreeMap<InstrumentId, HysteresisLatch>>> = OnceLock::new();

fn read_latch(instrument: &InstrumentId) -> HysteresisLatch {
    let lock = WATCH_LATCHES.get_or_init(|| RwLock::new(BTreeMap::new()));
    match lock.read() {
        Ok(guard) => guard
            .get(instrument)
            .copied()
            .unwrap_or(HysteresisLatch::Calm),
        Err(poisoned) => poisoned
            .into_inner()
            .get(instrument)
            .copied()
            .unwrap_or(HysteresisLatch::Calm),
    }
}

fn store_latch(instrument: InstrumentId, next: HysteresisLatch) {
    let lock = WATCH_LATCHES.get_or_init(|| RwLock::new(BTreeMap::new()));
    match lock.write() {
        Ok(mut guard) => {
            let _prev = guard.insert(instrument, next);
        }
        Err(poisoned) => {
            let _prev = poisoned.into_inner().insert(instrument, next);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiWatchState {
    #[serde(rename = "signal_active")]
    SignalActive,
    #[serde(rename = "near_threshold")]
    NearThreshold,
    #[serde(rename = "watch_neutral")]
    WatchNeutral,
    #[serde(rename = "market_closed_standby")]
    MarketClosedStandby,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiSampleReadiness {
    #[serde(rename = "cold")]
    Cold,
    #[serde(rename = "warming")]
    Warming,
    #[serde(rename = "mature")]
    Mature,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiProbabilityCapFlag {
    #[serde(rename = "within_scale")]
    WithinScale,
    #[serde(rename = "capped_seventy")]
    CappedSeventy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiSignalWatchCard {
    pub symbol: String,
    pub name: String,
    pub origin: UiInstrumentOrigin,
    pub direction: UiSignalDirection,
    #[serde(rename = "watchState")]
    pub watch_state: UiWatchState,
    pub market: UiMarketState,
    pub price: Option<UiMoney>,
    #[serde(rename = "metConditions")]
    pub met_conditions: Vec<UiBuyCondition>,
    #[serde(rename = "metCount")]
    pub met_count: u8,
    #[serde(rename = "shortfallPct")]
    pub shortfall_pct: Option<String>,
    #[serde(rename = "stopLine")]
    pub stop_line: Option<UiMoney>,
    #[serde(rename = "stopMarginPct")]
    pub stop_margin_pct: Option<String>,
    #[serde(rename = "cappedProbability")]
    pub capped_probability: Option<String>,
    #[serde(rename = "capFlag")]
    pub cap_flag: UiProbabilityCapFlag,
    #[serde(rename = "deltaVsBasePp")]
    pub delta_vs_base_pp: Option<String>,
    #[serde(rename = "naturalHitsPerHundred")]
    pub natural_hits_per_hundred: Option<u8>,
    #[serde(rename = "sampleReadiness")]
    pub sample_readiness: UiSampleReadiness,
    #[serde(rename = "headlineSummary")]
    pub headline_summary: String,
    #[serde(rename = "counterargumentFirst")]
    pub counterargument_first: String,
}

const fn map_watch_state(state: WatchCardState) -> UiWatchState {
    match state {
        WatchCardState::SignalActive => UiWatchState::SignalActive,
        WatchCardState::NearThreshold => UiWatchState::NearThreshold,
        WatchCardState::WatchNeutral => UiWatchState::WatchNeutral,
        WatchCardState::MarketClosedStandby => UiWatchState::MarketClosedStandby,
    }
}

const fn map_readiness(stage: SampleReadinessStage) -> UiSampleReadiness {
    match stage {
        SampleReadinessStage::Cold => UiSampleReadiness::Cold,
        SampleReadinessStage::Warming => UiSampleReadiness::Warming,
        SampleReadinessStage::Mature => UiSampleReadiness::Mature,
    }
}

const fn trading_status_of(market: UiMarketState) -> MarketTradingStatus {
    match market {
        UiMarketState::Open => MarketTradingStatus::Open,
        UiMarketState::Closed => MarketTradingStatus::Closed,
    }
}

fn total_judged_samples(scorecards: Option<&ScorecardView>) -> JudgedSampleCount {
    let cards: Vec<&domain::Scorecard> = match scorecards {
        Some(ScorecardView::Cards(set)) => set.cards().iter().collect(),
        Some(ScorecardView::Single(single)) => vec![single],
        Some(ScorecardView::NoObservations | ScorecardView::UnknownCombination) | None => {
            Vec::new()
        }
    };
    let count = cards.into_iter().fold(0_usize, |acc, card| match card {
        domain::Scorecard::Ready(metrics) => {
            acc.saturating_add(metrics.judgment_count().as_usize())
        }
        domain::Scorecard::Pending(pending) => {
            acc.saturating_add(pending.judgment_count().as_usize())
        }
    });
    JudgedSampleCount::new(count)
}

struct ProbabilityDisplay {
    capped: Option<String>,
    cap_flag: UiProbabilityCapFlag,
    delta_pp: Option<String>,
    hits: Option<u8>,
    counterargument: Option<String>,
}

fn extract_probability_display(records: &[SubmissionRecord]) -> ProbabilityDisplay {
    let Some(latest) = records.last() else {
        return ProbabilityDisplay {
            capped: None,
            cap_flag: UiProbabilityCapFlag::WithinScale,
            delta_pp: None,
            hits: None,
            counterargument: None,
        };
    };
    let base_28 = Amount::parse(&AmountInput::new("28"))
        .ok()
        .unwrap_or(Amount::ZERO);
    let prob = latest.submission().probability().into_probability();
    let facts = build_probability_gauge_facts(prob, base_28);
    let cap_flag = match facts.cap_flag() {
        GaugeCapFlag::WithinScale => UiProbabilityCapFlag::WithinScale,
        GaugeCapFlag::CappedAtSeventyPercent => UiProbabilityCapFlag::CappedSeventy,
    };
    ProbabilityDisplay {
        capped: Some(facts.capped_percent().as_decimal().normalize().to_string()),
        cap_flag,
        delta_pp: Some(
            facts
                .delta_vs_base_pp()
                .as_decimal()
                .normalize()
                .to_string(),
        ),
        hits: Some(*facts.hits_out_of_hundred().as_u8()),
        counterargument: Some(
            latest
                .narrative()
                .counterargument
                .as_untrusted_str()
                .to_owned(),
        ),
    }
}

fn held_copy_for(ui_state: UiWatchState, margin_str: &str) -> (String, String) {
    match ui_state {
        UiWatchState::NearThreshold => (
            format!("추적 손절선까지 {margin_str}% 남았어요"),
            String::from(
                "손절선에 가까워졌지만 아직 이탈 전이에요. 장중 일시 흔들림에 성급히 매도하면 반등 구간을 놓칠 수 있어요.",
            ),
        ),
        UiWatchState::MarketClosedStandby => (
            format!("장 마감 대기 · 직전 종가 기준 손절선 여유 {margin_str}%"),
            String::from("장이 열리면 실시간 체결가로 손절선 이탈 여부를 다시 확인해요."),
        ),
        UiWatchState::SignalActive => (
            String::from("추적 손절선을 하회했어요"),
            String::from("일시적 급락 뒤 되돌림 가능성도 함께 점검해 주세요."),
        ),
        UiWatchState::WatchNeutral => (
            format!("보유 추세 유지 중 · 손절선 여유 {margin_str}%"),
            String::from("변동성 확대 시 손절선 간격이 빠르게 줄어들 수 있어요."),
        ),
    }
}

struct HeldWatchCheck {
    watch_state: UiWatchState,
    stop_line: Option<UiMoney>,
    margin_pct: Option<String>,
    headline: String,
    counter: String,
}

struct HeldInputArgs<'a> {
    instrument_id: &'a InstrumentId,
    symbol: &'a Symbol,
    market: UiMarketState,
    price: Option<Price>,
    candles: &'a [Candle],
}

fn check_held_watch(args: &HeldInputArgs<'_>, held: &[ValuedHolding]) -> HeldWatchCheck {
    let prior = read_latch(args.instrument_id);
    let status = trading_status_of(args.market);
    let close_px = args
        .price
        .or_else(|| args.candles.last().map(|bar| bar.values().close()));
    let entry_opt = held
        .iter()
        .find(|item| item.instrument().symbol() == args.symbol)
        .and_then(|item| Price::try_new(item.holding().acquisition_price().money()).ok())
        .or(close_px)
        .and_then(|acq| estimated_entry(args.candles, acq));
    if let (Some(entry), Some(curr_px)) = (entry_opt, close_px) {
        let stop_opt = match assess_trailing_stop(args.candles, &entry) {
            TrailingStopOutcome::Breached(stop) | TrailingStopOutcome::Holding(stop) => Some(stop),
            TrailingStopOutcome::Undetermined(_) => None,
        };
        if let Some(line) = stop_opt
            && let Ok((transition, margin)) = step_held_watch_state(
                prior,
                status,
                &HeldWatchInputs {
                    current_close: curr_px,
                    stop_line: line,
                },
            )
        {
            store_latch(args.instrument_id.clone(), transition.next_latch());
            let margin_str = margin.as_decimal().normalize().to_string();
            let ui_state = map_watch_state(transition.state());
            let (headline, counter) = held_copy_for(ui_state, &margin_str);
            return HeldWatchCheck {
                watch_state: ui_state,
                stop_line: ui_money(&line.as_money()),
                margin_pct: Some(margin_str),
                headline,
                counter,
            };
        }
    }
    let fallback_state = if args.market == UiMarketState::Closed {
        UiWatchState::MarketClosedStandby
    } else {
        UiWatchState::WatchNeutral
    };
    HeldWatchCheck {
        watch_state: fallback_state,
        stop_line: None,
        margin_pct: None,
        headline: String::from("보유 포지션과 가격 추이를 상시 점검하고 있어요"),
        counter: String::from("충분한 일봉 이력이 모이면 변동성 기반 추적 손절선을 함께 표시해요."),
    }
}

fn unheld_copy_for(ui_state: UiWatchState, met_cnt: u8) -> (String, String) {
    match ui_state {
        UiWatchState::NearThreshold => (
            format!("매수 기준 6개 중 {met_cnt}개 충족 · 기준선 근접"),
            String::from(
                "아직 매수 신호가 아니에요. 돌파 직전 추격 매수는 거래량 급증 뒤 단기 되돌림 위험이 커요.",
            ),
        ),
        UiWatchState::MarketClosedStandby => (
            format!("장 마감 대기 · 직전 종가 기준 6개 중 {met_cnt}개 충족"),
            String::from("장이 열리면 시초가 갭과 거래량을 반영해 다시 판정해요."),
        ),
        UiWatchState::SignalActive => (
            String::from("매수 규칙 6개 조건을 모두 충족했어요"),
            String::from("돌파 직후 시장 전반 조정 시 추세가 무효화될 수 있어요."),
        ),
        UiWatchState::WatchNeutral => (
            format!("관찰 중 · 매수 기준 6개 중 {met_cnt}개 충족"),
            String::from("나머지 추세·수급 조건이 갖춰질 때까지 기다리는 구간이에요."),
        ),
    }
}

struct UnheldWatchCheck {
    watch_state: UiWatchState,
    met_conditions: Vec<UiBuyCondition>,
    met_count: u8,
    shortfall_pct: Option<String>,
    headline: String,
    counter: String,
}

fn check_unheld_watch(
    instrument_id: &InstrumentId,
    market: UiMarketState,
    candles: &[Candle],
    now: Timestamp,
) -> UnheldWatchCheck {
    let prior = read_latch(instrument_id);
    let status = trading_status_of(market);
    let inputs = BuyRuleInputs {
        bars: candles,
        benchmark: candles,
        disclosures: &[],
        judged_at: now,
    };
    let report = assess_buy_rule(&inputs);
    let met: Vec<UiBuyCondition> = report
        .checks()
        .iter()
        .filter(|chk| chk.outcome() == ConditionOutcome::Met)
        .map(|chk| ui_condition(chk.kind()))
        .collect();
    let unheld_in = evaluate_unheld_from_rule_inputs(&inputs);
    let transition = step_unheld_watch_state(prior, status, &unheld_in);
    store_latch(instrument_id.clone(), transition.next_latch());
    let met_cnt = *unheld_in.met_strict_count.as_u8();
    let shortfall_str = match unheld_in.single_unmet_shortfall {
        Some(ShortfallMeasurement::ContinuousPercentPoints(pct)) => {
            Some(pct.as_decimal().normalize().to_string())
        }
        Some(ShortfallMeasurement::DiscreteUnmet) | None => None,
    };
    let ui_state = map_watch_state(transition.state());
    let (headline, counter) = unheld_copy_for(ui_state, met_cnt);
    UnheldWatchCheck {
        watch_state: ui_state,
        met_conditions: met,
        met_count: met_cnt,
        shortfall_pct: shortfall_str,
        headline,
        counter,
    }
}

struct WatchContext<'a> {
    prices: Option<&'a BTreeMap<Symbol, Price>>,
    held: &'a [ValuedHolding],
    readiness: UiSampleReadiness,
    now: Timestamp,
}

fn assemble_held_card(
    row: &Tracked,
    mkt: UiMarketState,
    ui_px: Option<UiMoney>,
    readiness: UiSampleReadiness,
    check_and_prob: (HeldWatchCheck, ProbabilityDisplay),
) -> UiSignalWatchCard {
    let (checked, prob_disp) = check_and_prob;
    UiSignalWatchCard {
        symbol: row.symbol.as_str().to_owned(),
        name: row.entry.name.as_str().to_owned(),
        origin: row.origin,
        direction: UiSignalDirection::Sell,
        watch_state: checked.watch_state,
        market: mkt,
        price: ui_px,
        met_conditions: Vec::new(),
        met_count: 0,
        shortfall_pct: None,
        stop_line: checked.stop_line,
        stop_margin_pct: checked.margin_pct,
        capped_probability: prob_disp.capped,
        cap_flag: prob_disp.cap_flag,
        delta_vs_base_pp: prob_disp.delta_pp,
        natural_hits_per_hundred: prob_disp.hits,
        sample_readiness: readiness,
        headline_summary: checked.headline,
        counterargument_first: prob_disp.counterargument.unwrap_or(checked.counter),
    }
}

fn assemble_unheld_card(
    row: &Tracked,
    mkt: UiMarketState,
    ui_px: Option<UiMoney>,
    readiness: UiSampleReadiness,
    check_and_prob: (UnheldWatchCheck, ProbabilityDisplay),
) -> UiSignalWatchCard {
    let (checked, prob_disp) = check_and_prob;
    UiSignalWatchCard {
        symbol: row.symbol.as_str().to_owned(),
        name: row.entry.name.as_str().to_owned(),
        origin: row.origin,
        direction: UiSignalDirection::Buy,
        watch_state: checked.watch_state,
        market: mkt,
        price: ui_px,
        met_conditions: checked.met_conditions,
        met_count: checked.met_count,
        shortfall_pct: checked.shortfall_pct,
        stop_line: None,
        stop_margin_pct: None,
        capped_probability: prob_disp.capped,
        cap_flag: prob_disp.cap_flag,
        delta_vs_base_pp: prob_disp.delta_pp,
        natural_hits_per_hundred: prob_disp.hits,
        sample_readiness: readiness,
        headline_summary: checked.headline,
        counterargument_first: prob_disp.counterargument.unwrap_or(checked.counter),
    }
}

async fn build_single_watch_card(
    state: &SignalsIpcState,
    instruments: &InstrumentsIpcState,
    row: &Tracked,
    ctx: &WatchContext<'_>,
) -> Option<UiSignalWatchCard> {
    let inst_id = row.entry.master.row().instrument_id.clone();
    let records = state.board.records(inst_id.clone()).await.ok()?;
    let price = ctx.prices.and_then(|map| map.get(&row.symbol).copied());
    let candles = match row.entry.master.quote_instrument() {
        Ok(quote_inst) => recent_daily_candles(instruments, quote_inst, RULE_LOOKBACK_DAYS).await,
        Err(_) => Vec::new(),
    };
    if price.is_none() && candles.is_empty() && records.is_empty() {
        return None;
    }
    let mkt = market_state(state, Some(row.entry.market)).await;
    let prob_disp = extract_probability_display(&records);
    let ui_px = price.and_then(|px| ui_money(&px.as_money()));
    match row.origin {
        UiInstrumentOrigin::Holding => {
            let checked = check_held_watch(
                &HeldInputArgs {
                    instrument_id: &inst_id,
                    symbol: &row.symbol,
                    market: mkt,
                    price,
                    candles: &candles,
                },
                ctx.held,
            );
            Some(assemble_held_card(
                row,
                mkt,
                ui_px,
                ctx.readiness,
                (checked, prob_disp),
            ))
        }
        UiInstrumentOrigin::Watchlist => {
            let checked = check_unheld_watch(&inst_id, mkt, &candles, ctx.now);
            Some(assemble_unheld_card(
                row,
                mkt,
                ui_px,
                ctx.readiness,
                (checked, prob_disp),
            ))
        }
    }
}

pub(super) async fn build_watch_cards(
    state: &SignalsIpcState,
    instruments: &InstrumentsIpcState,
    screen: Option<&ScreenState>,
    directory: &InstrumentDirectory,
    active_symbols: &[String],
) -> Vec<UiSignalWatchCard> {
    let Ok(tracked) =
        crate::ipc::instruments::tracked_instruments(instruments, screen, directory).await
    else {
        return Vec::new();
    };
    let remaining: Vec<Tracked> = tracked
        .into_iter()
        .filter(|item| !active_symbols.iter().any(|sym| sym == item.symbol.as_str()))
        .collect();
    if remaining.is_empty() {
        return Vec::new();
    }
    let quote_targets: Vec<_> = remaining
        .iter()
        .filter_map(|row| row.entry.master.quote_instrument().ok())
        .collect();
    let prices = last_prices(instruments, quote_targets).await;
    let held = current_holdings(screen).await;
    let scorecards = state.board.scorecards().await;
    let readiness = map_readiness(classify_sample_readiness(total_judged_samples(
        scorecards.as_ref(),
    )));
    let ctx = WatchContext {
        prices: prices.as_ref(),
        held: &held,
        readiness,
        now: state.clock.now(),
    };
    let mut out = Vec::new();
    for row in &remaining {
        if let Some(watch_card) = build_single_watch_card(state, instruments, row, &ctx).await {
            out.push(watch_card);
        }
    }
    out
}
