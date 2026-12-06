use std::sync::RwLock;

use application::resolve_estimates::{ResolutionDataIssue, ResolutionInputs};
use application::{AiRunId, PortError, ReasoningEffort, RuleOutcomeMarketData};
use domain::{
    AdjustmentBasis, BuyRuleVerdict, Candle, EstimateSubmissionRecord, InstrumentId, KnownMarket,
    Nanosecond, OffsetSeconds, PriceAdjustment, QuoteInstrument, RuleMeasurements,
    RuleSignalDirection, RuleSignalSnapshot, RuleSignalSnapshotId, RuleSignalSnapshotParts,
    RuleStopState, RuleVersion, SpanSeconds, Symbol, TimeInterval, TimeSpan, Timestamp,
    UnixSeconds, VolumeOutcome,
};

use super::{
    RULE_OUTCOME_UNRESOLVED, ResolutionReads, RuleOutcomeData, benchmark_quote, outcome_window,
};
use crate::holdings_link::InstrumentDirectory;
use crate::ipc::state::BoxFuture;

const SIGNAL_UTC: i64 = 1_781_000_000;

fn kst(utc: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(utc),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

fn days(count: u64) -> TimeSpan {
    TimeSpan::try_new(
        SpanSeconds::new(count.checked_mul(86_400).expect("초")),
        Nanosecond::new(0),
    )
    .expect("간격")
}

fn snapshot(id: &str, market: KnownMarket, symbol: &str) -> RuleSignalSnapshot {
    let raised = kst(SIGNAL_UTC);
    RuleSignalSnapshot::from_parts(RuleSignalSnapshotParts {
        snapshot_id: RuleSignalSnapshotId::try_new(id).expect("ID"),
        occurrence_id: None,
        instrument: InstrumentId::try_new(&format!("inst-{symbol}")).expect("종목"),
        market,
        symbol: Symbol::try_new(symbol).expect("코드"),
        direction: RuleSignalDirection::Buy,
        signal_date: raised.offset_calendar_date(),
        raised_at: raised,
        rule_version: RuleVersion::current(),
        buy_verdict: BuyRuleVerdict::Met,
        checks: Vec::new(),
        volume: VolumeOutcome::Normal,
        stop_state: RuleStopState::Unavailable,
        measurements: RuleMeasurements::default(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Read {
    symbol: Symbol,
    instrument: InstrumentId,
    window: TimeInterval,
    adjustment: PriceAdjustment,
}

#[derive(Default)]
struct RecordingReads {
    reads: RwLock<Vec<Read>>,
    fail: Option<PortError>,
}

impl RecordingReads {
    fn reads(&self) -> Vec<Read> {
        self.reads.read().expect("잠금").clone()
    }
}

impl ResolutionReads for RecordingReads {
    fn inputs<'a>(
        &'a self,
        _record: &'a EstimateSubmissionRecord<AiRunId, ReasoningEffort>,
        _now: Timestamp,
    ) -> BoxFuture<'a, Result<ResolutionInputs, ResolutionDataIssue>> {
        Box::pin(async { Err(ResolutionDataIssue::Read(RULE_OUTCOME_UNRESOLVED)) })
    }

    fn daily_candles<'a>(
        &'a self,
        instrument: &'a QuoteInstrument,
        window: TimeInterval,
        adjustment: PriceAdjustment,
    ) -> BoxFuture<'a, Result<Vec<Candle>, PortError>> {
        self.reads.write().expect("잠금").push(Read {
            symbol: instrument.symbol().clone(),
            instrument: instrument.saved_state().instrument_id,
            window,
            adjustment,
        });
        let result = self.fail.map_or_else(|| Ok(Vec::new()), Err);
        Box::pin(async move { result })
    }
}

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("런타임")
        .block_on(future)
}

fn etf_master(symbol: &str, id: &str) -> domain::MasterInstrument {
    domain::MasterInstrument::try_new(domain::MasterInstrumentRow {
        listing_market: domain::MasterCode::try_new("KOSPI").expect("시장"),
        symbol: Symbol::try_new(symbol).expect("심볼"),
        instrument_id: InstrumentId::try_new(id).expect("ID"),
        name: domain::DisplayInstrumentName::try_new("지수 ETF").expect("이름"),
        security_type: domain::MasterSecurityType::from_code(
            domain::MasterCode::try_new("ETF").expect("유형"),
        ),
        currency: domain::Currency::Krw,
        listing_status: domain::ListingStatus::Active,
        common_share: domain::CommonShare::Common,
        korean_detail: Some(domain::KoreanMasterDetail {
            liquidation: domain::LiquidationTrading::Regular,
            krx: domain::TradingSuspension::Clear,
            nxt: domain::NxtTrading::Unsupported,
        }),
        observed_at: kst(SIGNAL_UTC),
    })
    .expect("마스터")
}

#[test]
fn outcome_window_starts_two_days_before_the_signal_day_and_ends_now() {
    let signal = kst(SIGNAL_UTC);
    let now = signal.checked_add(days(30)).expect("판정 시각");
    let window = outcome_window(signal.offset_calendar_date(), KnownMarket::Kr, now).expect("창");
    let midnight = signal
        .offset_calendar_date()
        .start_at_offset(OffsetSeconds::new(32_400))
        .expect("자정");
    assert_eq!(window.start(), midnight.checked_sub(days(2)).expect("시작"));
    assert_eq!(window.end(), now);
    let before = midnight.checked_sub(days(3)).expect("이전");
    assert_eq!(
        outcome_window(signal.offset_calendar_date(), KnownMarket::Kr, before),
        None
    );
}

#[test]
fn benchmark_quote_prefers_the_listed_etf_and_falls_back_to_the_fixed_symbol() {
    let empty = InstrumentDirectory::default();
    let kr = benchmark_quote(KnownMarket::Kr, &empty).expect("국내 지수");
    assert_eq!(kr.symbol(), &Symbol::try_new("069500").expect("코드"));
    assert_eq!(
        kr.saved_state().instrument_id,
        InstrumentId::try_new("kr-benchmark-069500").expect("ID")
    );
    let us = benchmark_quote(KnownMarket::Us, &empty).expect("미국 지수");
    assert_eq!(us.symbol(), &Symbol::try_new("SPY").expect("코드"));
    assert_eq!(us.market(), &KnownMarket::Us);
    let listed = InstrumentDirectory::default();
    listed.replace(&[etf_master("069500", "inst-kodex200")]);
    assert_eq!(
        benchmark_quote(KnownMarket::Kr, &listed)
            .expect("목록 지수")
            .saved_state()
            .instrument_id,
        InstrumentId::try_new("inst-kodex200").expect("ID")
    );
}

#[test]
fn rule_outcome_data_reads_the_stock_and_caches_the_index_per_signal_day() {
    let reads = RecordingReads::default();
    let data = RuleOutcomeData::new(&reads, InstrumentDirectory::default());
    let now = kst(SIGNAL_UTC).checked_add(days(10)).expect("판정 시각");
    let first = snapshot("snap-a", KnownMarket::Kr, "005930");
    let second = snapshot("snap-b", KnownMarket::Kr, "000660");
    let _first = block_on(data.candles(&first, now)).expect("첫 조회");
    let _second = block_on(data.candles(&second, now)).expect("둘째 조회");
    let recorded = reads.reads();
    let symbols: Vec<Symbol> = recorded.iter().map(|read| read.symbol.clone()).collect();
    assert_eq!(
        symbols,
        vec![
            Symbol::try_new("005930").expect("코드"),
            Symbol::try_new("069500").expect("코드"),
            Symbol::try_new("000660").expect("코드"),
        ]
    );
    let stock = recorded.first().expect("종목 조회");
    assert_eq!(
        stock.instrument,
        InstrumentId::try_new("inst-005930").expect("ID")
    );
    assert_eq!(
        Some(stock.window),
        outcome_window(first.signal_date(), KnownMarket::Kr, now)
    );
    assert_eq!(
        stock.adjustment,
        PriceAdjustment::Adjusted(AdjustmentBasis::new(stock.window.end()))
    );
}

#[test]
fn rule_outcome_data_propagates_read_failures_for_a_later_retry() {
    let reads = RecordingReads {
        reads: RwLock::new(Vec::new()),
        fail: Some(RULE_OUTCOME_UNRESOLVED),
    };
    let data = RuleOutcomeData::new(&reads, InstrumentDirectory::default());
    let now = kst(SIGNAL_UTC).checked_add(days(10)).expect("판정 시각");
    assert_eq!(
        block_on(data.candles(&snapshot("snap-c", KnownMarket::Us, "AAPL"), now)),
        Err(RULE_OUTCOME_UNRESOLVED)
    );
    let early = kst(SIGNAL_UTC).checked_sub(days(5)).expect("이른 시각");
    assert_eq!(
        block_on(data.candles(&snapshot("snap-d", KnownMarket::Kr, "005930"), early)),
        Err(RULE_OUTCOME_UNRESOLVED)
    );
}
