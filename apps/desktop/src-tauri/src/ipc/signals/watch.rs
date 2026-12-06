use std::collections::BTreeMap;
use std::sync::{OnceLock, RwLock};

use application::ScorecardView;
use domain::{
    Candle, DisclosureReading, GaugeCapFlag, HeldWatchInputs, HoldingEntry, HysteresisLatch,
    InstrumentId, JudgedSampleCount, KnownMarket, Market, MarketTradingStatus, Price,
    RiskDisclosureFact, SampleReadinessStage, ShortfallMeasurement, Symbol, Timestamp,
    TrailingStopOutcome, Transaction, ValuedHolding, WatchBuyInputs, WatchCardState,
    assess_trailing_stop, assess_unheld_watch, build_task_gauge_facts, classify_sample_readiness,
    estimated_entry, holding_entry, step_held_watch_state, step_unheld_watch_state,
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
    recent_adjusted_candles, settled_rows,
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
    #[serde(rename = "aiCounterargument")]
    pub ai_counterargument: Option<String>,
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
    let submission = latest.submission();
    let facts = build_task_gauge_facts(
        submission.probability().into_probability(),
        submission.task_key().task().base_probability(),
    );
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

struct HeldWatchCheck {
    watch_state: UiWatchState,
    stop_line: Option<UiMoney>,
    margin_pct: Option<String>,
}

struct HeldInputArgs<'a> {
    instrument_id: &'a InstrumentId,
    market: UiMarketState,
    price: Option<Price>,
    candles: &'a [Candle],
    entry: Option<HoldingEntry>,
}

struct Purchase<'a> {
    market: Market,
    symbol: &'a Symbol,
    paid: Price,
}

fn purchase_of<'a>(held: &'a [ValuedHolding], symbol: &Symbol) -> Option<Purchase<'a>> {
    let found = held
        .iter()
        .find(|item| item.instrument().symbol() == symbol)?;
    Some(Purchase {
        market: found.instrument().market(),
        symbol: found.instrument().symbol(),
        paid: Price::try_new(found.holding().acquisition_price().money()).ok()?,
    })
}

fn entry_of(
    purchase: Option<Purchase<'_>>,
    rows: &[Transaction],
    candles: &[Candle],
) -> Option<HoldingEntry> {
    let bought = purchase?;
    holding_entry(rows.iter(), (&bought.market, bought.symbol), bought.paid)
        .or_else(|| estimated_entry(candles, bought.paid))
}

fn check_held_watch(args: &HeldInputArgs<'_>) -> HeldWatchCheck {
    let prior = read_latch(args.instrument_id);
    let status = trading_status_of(args.market);
    let close_px = args
        .price
        .or_else(|| args.candles.last().map(|bar| bar.values().close()));
    if let (Some(entry), Some(curr_px)) = (args.entry, close_px) {
        let stop_opt = match assess_trailing_stop(args.candles, &entry) {
            TrailingStopOutcome::Breached(stop) | TrailingStopOutcome::Holding(stop) => Some(stop),
            TrailingStopOutcome::Undetermined(_) => None,
        };
        if let Some(line) = stop_opt {
            let (transition, margin) = step_held_watch_state(
                prior,
                status,
                &HeldWatchInputs {
                    current_close: curr_px,
                    stop_line: line,
                },
            );
            store_latch(args.instrument_id.clone(), transition.next_latch());
            let margin_str = margin.as_decimal().normalize().to_string();
            return HeldWatchCheck {
                watch_state: map_watch_state(transition.state()),
                stop_line: ui_money(&line.as_money()),
                margin_pct: Some(margin_str),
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
    }
}

struct UnheldWatchCheck {
    watch_state: UiWatchState,
    met_conditions: Vec<UiBuyCondition>,
    met_count: u8,
    shortfall_pct: Option<String>,
}

struct UnheldInputArgs<'a> {
    instrument_id: &'a InstrumentId,
    market: UiMarketState,
    candles: &'a [Candle],
    benchmark: &'a [Candle],
    now: Timestamp,
}

fn check_unheld_watch(args: &UnheldInputArgs<'_>) -> UnheldWatchCheck {
    check_unheld_with(args, DisclosureReading::Unreadable)
}

fn check_unheld_with(
    args: &UnheldInputArgs<'_>,
    disclosures: DisclosureReading<'_>,
) -> UnheldWatchCheck {
    let instrument_id = args.instrument_id;
    let prior = read_latch(instrument_id);
    let status = trading_status_of(args.market);
    let assessment = assess_unheld_watch(&WatchBuyInputs {
        bars: args.candles,
        benchmark: args.benchmark,
        disclosures,
        judged_at: args.now,
    });
    let met: Vec<UiBuyCondition> = assessment
        .met_conditions()
        .iter()
        .map(|kind| ui_condition(*kind))
        .collect();
    let unheld_in = *assessment.inputs();
    let transition = step_unheld_watch_state(prior, status, &unheld_in);
    store_latch(instrument_id.clone(), transition.next_latch());
    let met_cnt = *unheld_in.met_strict_count.as_u8();
    let shortfall_str = match unheld_in.single_unmet_shortfall {
        Some(ShortfallMeasurement::ContinuousPercentPoints(pct)) => {
            Some(pct.as_decimal().normalize().to_string())
        }
        Some(ShortfallMeasurement::DiscreteUnmet) | None => None,
    };
    UnheldWatchCheck {
        watch_state: map_watch_state(transition.state()),
        met_conditions: met,
        met_count: met_cnt,
        shortfall_pct: shortfall_str,
    }
}

struct WatchContext<'a> {
    prices: Option<&'a BTreeMap<Symbol, Price>>,
    benchmarks: &'a MarketBenchmarks,
    held: &'a [ValuedHolding],
    rows: &'a [Transaction],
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
        ai_counterargument: prob_disp.counterargument,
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
        ai_counterargument: prob_disp.counterargument,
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
        Ok(quote_inst) => {
            recent_adjusted_candles(instruments, quote_inst, RULE_LOOKBACK_DAYS).await
        }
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
            let checked = check_held_watch(&HeldInputArgs {
                instrument_id: &inst_id,
                market: mkt,
                price,
                candles: &candles,
                entry: entry_of(purchase_of(ctx.held, &row.symbol), ctx.rows, &candles),
            });
            Some(assemble_held_card(
                row,
                mkt,
                ui_px,
                ctx.readiness,
                (checked, prob_disp),
            ))
        }
        UiInstrumentOrigin::Watchlist => {
            let read: Result<Vec<RiskDisclosureFact>, _> =
                state.board.risk_disclosures(row.symbol.clone()).await;
            let args = UnheldInputArgs {
                instrument_id: &inst_id,
                market: mkt,
                candles: &candles,
                benchmark: ctx.benchmarks.of(row.entry.market),
                now: ctx.now,
            };
            let checked = match &read {
                Ok(facts) => check_unheld_with(&args, DisclosureReading::Read(facts)),
                Err(_unreadable) => check_unheld_watch(&args),
            };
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

#[derive(Default)]
struct MarketBenchmarks {
    kr: Vec<Candle>,
    us: Vec<Candle>,
}

impl MarketBenchmarks {
    fn of(&self, market: KnownMarket) -> &[Candle] {
        match market {
            KnownMarket::Kr => &self.kr,
            KnownMarket::Us => &self.us,
        }
    }
}

async fn benchmark_candles(
    instruments: &InstrumentsIpcState,
    directory: &InstrumentDirectory,
    market: KnownMarket,
) -> Vec<Candle> {
    let Ok(symbol) = Symbol::try_new(crate::signal_flow::benchmark_symbol(market)) else {
        return Vec::new();
    };
    let quote = directory
        .instrument_of(market, &symbol)
        .and_then(|id| directory.master(&id))
        .and_then(|master| master.quote_instrument().ok());
    match quote {
        Some(found) => recent_adjusted_candles(instruments, found, RULE_LOOKBACK_DAYS).await,
        None => Vec::new(),
    }
}

async fn market_benchmarks(
    instruments: &InstrumentsIpcState,
    directory: &InstrumentDirectory,
    rows: &[Tracked],
) -> MarketBenchmarks {
    let mut found = MarketBenchmarks::default();
    for market in [KnownMarket::Kr, KnownMarket::Us] {
        let needed = rows
            .iter()
            .any(|row| row.origin == UiInstrumentOrigin::Watchlist && row.entry.market == market);
        if !needed {
            continue;
        }
        let candles = benchmark_candles(instruments, directory, market).await;
        match market {
            KnownMarket::Kr => found.kr = candles,
            KnownMarket::Us => found.us = candles,
        }
    }
    found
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
    let rows = if remaining
        .iter()
        .any(|row| row.origin == UiInstrumentOrigin::Holding)
    {
        settled_rows(screen).await
    } else {
        Vec::new()
    };
    let benchmarks = market_benchmarks(instruments, directory, &remaining).await;
    let scorecards = state.board.scorecards().await;
    let readiness = map_readiness(classify_sample_readiness(total_judged_samples(
        scorecards.as_ref(),
    )));
    let ctx = WatchContext {
        prices: prices.as_ref(),
        benchmarks: &benchmarks,
        held: &held,
        rows: &rows,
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

#[cfg(test)]
mod reading_tests;
#[cfg(test)]
mod watch_tests;
