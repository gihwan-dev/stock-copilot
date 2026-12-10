use std::collections::BTreeMap;
use std::future::Future;
use std::sync::{Arc, RwLock};

use application::{
    AiEvent, BriefingSource, CollectedCount, DataAvailability, DiagnosticEvent, DiagnosticText,
    DiagnosticsSink, DisclosureCardFact, DisclosureTriggerLog, FeedDiagnosis, FeedRunResult,
    FinancialFact, FinancialLine, FinancialSource, FinancialStatement, FinancialUnit, Fundamentals,
    GetImportantDisclosureCards, ImportantDisclosureCard, InformationError, IsolationCheck,
    LinkProbe, MetricValue, ParseDropDiagnosis, ParseDropReason, ParseDropSource, ParseDropStage,
    SourceStatus, SystemPortError, TrackedInstrument, read_annual_fundamentals_with_diagnostics,
};
use domain::{
    AccountId, AcquisitionPrice, AllowedDisplayToken, Amount, AmountInput, BrokerOrder,
    BrokerOrderCoverage, BrokerOrderId, BrokerOrderMoney, BrokerOrderPrice, BrokerOrderRow,
    BrokerOrderSize, BrokerOrderStatus, BrokerOrderTime, BrokerOrderType, BrokerTimeInForce,
    BuyingPower, CalendarDate, CalendarYear, Candle, CandleObservation, CandlePeriod, CandleStatus,
    CandleTime, ClientOrderId, CommonShare, Currency, DataSource, DayNumber, DisclosureGrade,
    DisclosureKey, DisplayInstrumentName, FinancialsExtraction, HardFilterCode, Holding,
    HoldingObservation, InformationSource, InstrumentId, KindReceiptNo, KnownMarket,
    KoreanMasterDetail, KrOrderPrice, LiquidationTrading, ListingStatus, LocalSubmission,
    LocalSubmissionResult, MasterCode, MasterInstrument, MasterInstrumentRow, MasterSecurityType,
    Money, MonthNumber, Nanosecond, NegativeEquityClass, NormalizedUrl, NumericInput,
    OffsetSeconds, Ohlcv, OrderSide, OrderTerms, Portfolio, Price, PriceAdjustment,
    QuantPositionRole, Quantity, Ratio, ReceiptNo, ReportedHolding, ResolvedOrderInstrument,
    Symbol, SyncOutcome, SyncRecord, Timestamp, TradingSuspension, UnixSeconds, UntrustedText,
    WholeOrderQuantity, classify_negative_equity, evaluate_hard_filters,
    extract_annual_financials_or_zero_cash, reconcile_orders, score_market_universe,
};
use tauri::test::{mock_builder, mock_context, noop_assets};
use testkit_ports::chat_fakes::ScriptedAiEventStream;
use testkit_ports::memory::MemoryReply;
use testkit_ports::scripted::ScriptedBrokerRead;

use crate::collected_links::linked_instrument_ids;
use crate::diagnostics_log::{DiagnosticsLog, PARSE_DROP_LIMIT, format_line};
use crate::holdings_link::InstrumentDirectory;
use crate::ipc::dashboard_research::{
    ResearchNotice, UiCautionCode, UiComparisonData, UiQuantRole, deterministic, generate, inputs,
    merge_withheld_fallback,
};
use crate::ipc::important_disclosures::{
    DisclosureCardSource, ImportantDisclosureIpcState, UiDisclosureLevel, expand_held_names,
    load_important_disclosures,
};
use crate::ipc::instruments::HeldName;
use crate::ipc::self_check::{
    AiLimit, AiStatusProbe, ClaudeInstall, GetStatusRequest, SelfCheckIpcState, SelfCheckScope,
    SourceStatusList, UiOrderReconciliationIssueKind, UiOrderReconciliationStatus,
    UiParseDropReason, UiParseDropStage, get_status, status_view,
};
use crate::ipc::state::BoxFuture;
use crate::news_tracking::{match_names, preferred_parent_links};
use crate::order_tracking::{
    LoadedOrderHistory, ObservedReconciliation, OrderTrackingBackend, OrderTrackingState,
    TrackingRefreshSummary,
};
use crate::platform::feed_watch::record_feed_with;
use crate::tests::support;

const NOW_UNIX: i64 = 1_796_817_600;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn date(year: i32, month: u8, day: u8) -> CalendarDate {
    CalendarDate::from_parts(
        CalendarYear::new(year),
        MonthNumber::new(month),
        DayNumber::new(day),
    )
    .expect("날짜")
}

fn amt(raw: &str) -> Amount {
    Amount::parse(&AmountInput::new(raw)).expect("금액")
}

fn money(raw: &str, currency: Currency) -> Money {
    Money::parse(&NumericInput::try_new(raw).expect("숫자"), currency).expect("화폐")
}

fn sym(raw: &str) -> Symbol {
    Symbol::try_new(raw).expect("심볼")
}

fn id(raw: &str) -> InstrumentId {
    InstrumentId::try_new(raw).expect("식별자")
}

struct StatementSpec<'a> {
    code: &'a str,
    period: CalendarDate,
    currency: Currency,
    source: FinancialSource,
}

fn statement_with_lines(spec: &StatementSpec<'_>, rows: &[(&str, &str)]) -> FinancialStatement {
    let lines = rows
        .iter()
        .map(|(label, value)| {
            FinancialLine::new(
                UntrustedText::try_new(label).expect("라벨"),
                FinancialFact::new(
                    MetricValue::new(amt(value)),
                    FinancialUnit::Currency(spec.currency),
                    spec.period,
                    spec.source,
                ),
            )
        })
        .collect();
    FinancialStatement::new(sym(spec.code), spec.period, lines)
}

struct ReadyAi;
impl AiStatusProbe for ReadyAi {
    fn install(&self) -> ClaudeInstall {
        ClaudeInstall::Installed
    }
    fn limit(&self) -> BoxFuture<'_, AiLimit> {
        Box::pin(std::future::ready(AiLimit::Available))
    }
}

struct EmptySources;
impl SourceStatusList for EmptySources {
    fn list(&self) -> BoxFuture<'_, Result<Vec<SourceStatus>, SystemPortError>> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }
}

fn kr_master(inst_id: &str, code: &str, name: &str, common: CommonShare) -> MasterInstrument {
    MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new("KOSPI").expect("시장"),
        symbol: sym(code),
        instrument_id: id(inst_id),
        name: DisplayInstrumentName::try_new(name).expect("이름"),
        security_type: MasterSecurityType::from_code(MasterCode::try_new("STOCK").expect("유형")),
        currency: Currency::Krw,
        listing_status: ListingStatus::Active,
        common_share: common,
        korean_detail: Some(KoreanMasterDetail {
            liquidation: LiquidationTrading::Regular,
            krx: TradingSuspension::Clear,
            nxt: domain::NxtTrading::Unsupported,
        }),
        observed_at: at(NOW_UNIX),
    })
    .expect("국내 마스터")
}

fn us_master(inst_id: &str, code: &str, name: &str) -> MasterInstrument {
    MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new("NASDAQ").expect("시장"),
        symbol: sym(code),
        instrument_id: id(inst_id),
        name: DisplayInstrumentName::try_new(name).expect("이름"),
        security_type: MasterSecurityType::from_code(MasterCode::try_new("STOCK").expect("유형")),
        currency: Currency::Usd,
        listing_status: ListingStatus::Active,
        common_share: CommonShare::Common,
        korean_detail: None,
        observed_at: at(NOW_UNIX),
    })
    .expect("미국 마스터")
}

fn make_daily_candles(
    inst_id: &str,
    currency: Currency,
    close_raw: &str,
    volume_raw: &str,
    count: i64,
) -> Vec<Candle> {
    let price = Price::try_new(money(close_raw, currency)).expect("가격");
    let volume =
        Quantity::parse(&NumericInput::try_new(volume_raw).expect("거래량")).expect("수량");
    let ohlcv = Ohlcv::try_new(price, price, price, price, volume).expect("OHLCV");
    let end_day = NOW_UNIX.div_euclid(86_400_i64).saturating_mul(86_400_i64);
    (0_i64..count)
        .rev()
        .map(|offset| {
            let day_sec = end_day.saturating_sub(offset.saturating_mul(86_400_i64));
            let time = CandleTime::try_new(at(day_sec), CandlePeriod::Daily).expect("캔들시각");
            Candle::try_new(
                id(inst_id),
                time,
                PriceAdjustment::Raw,
                ohlcv,
                CandleObservation::new(at(NOW_UNIX), CandleStatus::Finalized),
            )
            .expect("캔들")
        })
        .collect()
}

struct MapFundamentals {
    statements: BTreeMap<(Symbol, i32), Vec<FinancialStatement>>,
    shares: BTreeMap<Symbol, Amount>,
    source: FinancialSource,
}

impl Fundamentals for MapFundamentals {
    fn statements(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> impl Future<Output = Result<DataAvailability<Vec<FinancialStatement>>, InformationError>> + Send
    {
        let year = *period_end.year().as_i32();
        let found = self
            .statements
            .get(&(symbol.clone(), year))
            .cloned()
            .map_or(DataAvailability::NoData, DataAvailability::Available);
        std::future::ready(Ok(found))
    }

    fn share_count(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> impl Future<Output = Result<DataAvailability<FinancialFact>, InformationError>> + Send
    {
        let found = self
            .shares
            .get(symbol)
            .copied()
            .map_or(DataAvailability::NoData, |count| {
                DataAvailability::Available(FinancialFact::new(
                    MetricValue::new(count),
                    FinancialUnit::Count,
                    period_end,
                    self.source,
                ))
            });
        std::future::ready(Ok(found))
    }
}

fn written_log_lines(directory: &std::path::Path, expected: usize) -> Vec<String> {
    let path = directory.join(crate::diagnostics_log::LOG_FILE);
    tauri::async_runtime::block_on(async move {
        let deadline = tokio::time::Instant::now()
            .checked_add(std::time::Duration::from_secs(10_u64))
            .expect("기한");
        loop {
            let text = match std::fs::read_to_string(&path) {
                Ok(text) => text,
                Err(error) => {
                    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
                    String::new()
                }
            };
            if text.matches('\n').count() >= expected {
                return text.lines().map(str::to_owned).collect();
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "진단 기록 줄이 제때 쓰이지 않았다"
            );
            tokio::time::sleep(std::time::Duration::from_millis(5_u64)).await;
        }
    })
}

fn remove_test_directory(directory: &std::path::Path) {
    std::fs::remove_dir_all(directory).expect("임시 폴더 지우기");
    assert!(!directory.exists());
}

fn record_p0_drops(log: &DiagnosticsLog, clock: &testkit_ports::SteppedClock) {
    let dart_drop = ParseDropDiagnosis {
        source: ParseDropSource::from_data_source(DataSource::DartFundamentals),
        stage: ParseDropStage::DartFundamentals,
        reason: ParseDropReason::UnmappedAccountLabel,
        dropped: CollectedCount::new(2_u32),
        kept: CollectedCount::new(10_u32),
        detail: DiagnosticText::new("dart-missing-core-accounts"),
    };
    assert_eq!(
        format_line(at(NOW_UNIX), &DiagnosticEvent::ParseDrop(dart_drop.clone())),
        "2026-12-09T21:00:00+09:00 parse_drop source=dart-fundamentals stage=dart-fundamentals reason=unmapped-account-label dropped=2 kept=10 detail=\"dart-missing-core-accounts\""
    );
    let toss_drop = ParseDropDiagnosis {
        source: ParseDropSource::TossBroker,
        stage: ParseDropStage::MarketCandles,
        reason: ParseDropReason::InvalidRowTimestamp,
        dropped: CollectedCount::new(1_u32),
        kept: CollectedCount::new(10_u32),
        detail: DiagnosticText::new("history-skipped unreadable=0 future=1 candle=0"),
    };
    assert!(
        format_line(at(NOW_UNIX), &DiagnosticEvent::ParseDrop(toss_drop))
            .contains("parse_drop source=toss-broker stage=market-candles")
    );
    let ai_drop = ParseDropDiagnosis {
        source: ParseDropSource::AiAnalysis,
        stage: ParseDropStage::AiOutputVerification,
        reason: ParseDropReason::ClaimVerificationRejected,
        dropped: CollectedCount::new(1_u32),
        kept: CollectedCount::new(0_u32),
        detail: DiagnosticText::new("dashboard-research-audit-withheld"),
    };
    assert!(
        format_line(at(NOW_UNIX), &DiagnosticEvent::ParseDrop(ai_drop))
            .contains("parse_drop source=ai-analysis stage=ai-output-verification")
    );
    log.record(&DiagnosticEvent::ParseDrop(dart_drop.clone()));
    clock
        .advance_to(at(NOW_UNIX.saturating_add(60_i64)))
        .expect("시각");
    log.record(&DiagnosticEvent::ParseDrop(ParseDropDiagnosis {
        dropped: CollectedCount::new(3_u32),
        detail: DiagnosticText::new("dart-second-drop"),
        ..dart_drop
    }));
    log.record(&DiagnosticEvent::ParseDrop(ParseDropDiagnosis {
        source: ParseDropSource::AiAnalysis,
        stage: ParseDropStage::AiOutputVerification,
        reason: ParseDropReason::ClaimVerificationRejected,
        dropped: CollectedCount::new(0_u32),
        kept: CollectedCount::new(1_u32),
        detail: DiagnosticText::new("ignored-zero-drop"),
    }));
}

fn run_p0_parse_drop_flow(directory: &std::path::Path) {
    let clock = Arc::new(testkit_ports::SteppedClock::new(at(NOW_UNIX)));
    let log = DiagnosticsLog::start(
        directory.to_path_buf(),
        Arc::<testkit_ports::SteppedClock>::clone(&clock),
    );
    record_p0_drops(log.as_ref(), clock.as_ref());
    let summaries = log.parse_drops();
    assert_eq!(summaries.len(), 1_usize);
    assert_eq!(summaries[0].dropped_count, 5_u32);
    assert_eq!(summaries[0].detail, "dart-second-drop");
    assert!(summaries.len() <= PARSE_DROP_LIMIT);

    let app = mock_builder()
        .manage(SelfCheckIpcState::with_statuses(
            Arc::new(ReadyAi),
            Arc::new(EmptySources),
        ))
        .manage(Some(Arc::clone(&log)))
        .build(mock_context(noop_assets()))
        .expect("시험 앱");
    let status = tauri::async_runtime::block_on(get_status(
        app.handle().clone(),
        GetStatusRequest {
            scope: SelfCheckScope::Current,
        },
    ))
    .expect("상태");
    assert_eq!(status.parse_drops.len(), 1_usize);
    assert_eq!(status.parse_drops[0].source, "dart-fundamentals");
    assert_eq!(
        status.parse_drops[0].stage,
        UiParseDropStage::DartFundamentals
    );
    assert_eq!(
        status.parse_drops[0].reason,
        UiParseDropReason::UnmappedAccountLabel
    );
    assert_eq!(status.parse_drops[0].dropped_count, 5_u32);
}

#[test]
fn p0_parse_drop_logs_structured_line_aggregates_with_cap_and_reaches_status_view() {
    let directory = testkit::canonical_temp_dir()
        .expect("temp")
        .join(format!("sc-parse-drop-p0-{}", std::process::id()));
    let _cleared = std::fs::remove_dir_all(&directory);
    run_p0_parse_drop_flow(&directory);
    let baseline = status_view(ClaudeInstall::Installed, AiLimit::Available, &[]);
    assert!(
        !serde_json::to_string(&baseline)
            .expect("직렬화")
            .contains("parse_drops")
    );
    let lines = written_log_lines(&directory, 3_usize);
    assert_eq!(lines.len(), 3_usize);
    assert!(lines[0].ends_with(
        " parse_drop source=dart-fundamentals stage=dart-fundamentals reason=unmapped-account-label dropped=2 kept=10 detail=\"dart-missing-core-accounts\""
    ));
    assert!(lines[1].ends_with(" detail=\"dart-second-drop\""));
    assert!(lines[2].ends_with(" detail=\"ignored-zero-drop\""));
    remove_test_directory(&directory);
}

const CAP_TEST_SOURCES: [ParseDropSource; 5] = [
    ParseDropSource::from_data_source(DataSource::DartFundamentals),
    ParseDropSource::from_data_source(DataSource::SecEdgar),
    ParseDropSource::from_data_source(DataSource::KindDisclosure),
    ParseDropSource::TossBroker,
    ParseDropSource::AiAnalysis,
];

const CAP_TEST_REASONS: [ParseDropReason; 7] = [
    ParseDropReason::UnmappedAccountLabel,
    ParseDropReason::UnparseableAmount,
    ParseDropReason::CurrencyOrPeriodMismatch,
    ParseDropReason::InvalidRowTimestamp,
    ParseDropReason::UnlinkedIssuer,
    ParseDropReason::MissingRequiredField,
    ParseDropReason::PartialBatchDropped,
];

fn run_parse_drop_eviction_check(directory: &std::path::Path) {
    let clock = Arc::new(testkit_ports::SteppedClock::new(at(NOW_UNIX)));
    let log = DiagnosticsLog::start(
        directory.to_path_buf(),
        Arc::<testkit_ports::SteppedClock>::clone(&clock),
    );
    let mut keys = Vec::new();
    for (source_idx, source) in CAP_TEST_SOURCES.iter().enumerate() {
        for (reason_idx, reason) in CAP_TEST_REASONS.iter().enumerate() {
            let step = i64::try_from(
                source_idx
                    .saturating_mul(CAP_TEST_REASONS.len())
                    .saturating_add(reason_idx),
            )
            .expect("step");
            clock
                .advance_to(at(NOW_UNIX.saturating_add(step)))
                .expect("시각");
            let detail = format!("cap-key-{step}");
            log.record(&DiagnosticEvent::ParseDrop(ParseDropDiagnosis {
                source: *source,
                stage: ParseDropStage::QuantInputs,
                reason: *reason,
                dropped: CollectedCount::new(1_u32),
                kept: CollectedCount::new(0_u32),
                detail: DiagnosticText::new(&detail),
            }));
            keys.push((*source, *reason, detail));
        }
    }
    assert_eq!(keys.len(), 35_usize);
    let summaries = log.parse_drops();
    assert_eq!(summaries.len(), PARSE_DROP_LIMIT);
    for (evicted_source, evicted_reason, _) in &keys[..3] {
        assert!(
            !summaries
                .iter()
                .any(|row| { row.source == *evicted_source && row.reason == *evicted_reason })
        );
    }
    for (kept_source, kept_reason, _) in &keys[3..] {
        assert!(
            summaries
                .iter()
                .any(|row| { row.source == *kept_source && row.reason == *kept_reason })
        );
    }
    assert_eq!(summaries[0].detail, "cap-key-34");
}

#[test]
fn p0_parse_drop_evicts_oldest_entries_when_recording_35_distinct_keys() {
    let directory = testkit::canonical_temp_dir()
        .expect("temp")
        .join(format!("sc-parse-drop-cap-{}", std::process::id()));
    let _cleared = std::fs::remove_dir_all(&directory);
    run_parse_drop_eviction_check(&directory);
    remove_test_directory(&directory);
}

fn domestic_corpus_fundamentals() -> MapFundamentals {
    let profitable_rows: &[(&str, &str)] = &[
        ("BS: 자산총계", "450000000000000"),
        ("BS: 자본총계", "360000000000000"),
        ("BS: 현금및현금성자산", "90000000000000"),
        ("IS: 매출액", "300000000000000"),
        ("IS: 영업이익", "35000000000000"),
        ("IS: 당기순이익", "30000000000000"),
        ("CF: 영업활동현금흐름", "55000000000000"),
    ];
    let loss_making_rows: &[(&str, &str)] = &[
        ("BS: 자산총계", "8000000000000"),
        ("BS: 자본총계", "4000000000000"),
        ("BS: 현금및현금성자산", "1200000000000"),
        ("IS: 매출액", "5000000000000"),
        ("IS: 연결영업손실", "250000000000"),
        ("IS: 당기순손실", "300000000000"),
        ("CF: 영업활동현금흐름", "100000000000"),
    ];
    let financial_holding_rows: &[(&str, &str)] = &[
        ("BS: 자산총계", "720000000000000"),
        ("BS: 자본총계", "58000000000000"),
        ("BS: 현금및예치금", "30000000000000"),
        ("IS: 영업수익", "82000000000000"),
        ("IS: 영업이익(손실)합계", "6800000000000"),
        (
            "IS: 지배기업의소유주에게귀속되는당기순손익",
            "5000000000000",
        ),
        ("CF: 영업활동현금흐름", "9000000000000"),
    ];
    let mut statements = BTreeMap::new();
    for (code, rows) in [
        ("005930", profitable_rows),
        ("035720", loss_making_rows),
        ("105560", financial_holding_rows),
        ("005387", profitable_rows),
    ] {
        for year in [2024_i32, 2025_i32] {
            let spec = StatementSpec {
                code,
                period: date(year, 12, 31),
                currency: Currency::Krw,
                source: FinancialSource::Dart,
            };
            statements.insert((sym(code), year), vec![statement_with_lines(&spec, rows)]);
        }
    }
    let mut shares = BTreeMap::new();
    shares.insert(sym("005930"), amt("5969782550"));
    shares.insert(sym("035720"), amt("444000000"));
    shares.insert(sym("105560"), amt("390000000"));
    shares.insert(sym("005387"), amt("209000000"));
    MapFundamentals {
        statements,
        shares,
        source: FinancialSource::Dart,
    }
}

fn assert_domestic_loss_extraction(fundamentals: &MapFundamentals) {
    let loss_lines: Vec<(UntrustedText, Amount)> = fundamentals.statements
        [&(sym("035720"), 2025_i32)]
        .iter()
        .flat_map(FinancialStatement::lines)
        .map(|line| (line.label().clone(), *line.fact().value().amount()))
        .collect();
    let FinancialsExtraction::Complete(loss_fin) =
        extract_annual_financials_or_zero_cash(&loss_lines)
    else {
        panic!("적자 기업 추출 기대");
    };
    assert_eq!(loss_fin.operating_income, amt("-250000000000"));
    assert_eq!(loss_fin.net_income, amt("-300000000000"));
}

fn corpus1_directory_and_broker() -> (InstrumentDirectory, ScriptedBrokerRead) {
    let directory = InstrumentDirectory::default();
    directory.replace(&[
        kr_master("KR7005930003", "005930", "삼성전자", CommonShare::Common),
        kr_master("KR7035720002", "035720", "카카오", CommonShare::Common),
        kr_master("KR7105560007", "105560", "KB금융", CommonShare::Common),
        kr_master("KR7005380001", "005380", "현대차", CommonShare::Common),
        kr_master("KR7005382007", "005387", "현대차2우B", CommonShare::Other),
    ]);
    let broker = ScriptedBrokerRead::default();
    for (inst_id, close, volume) in [
        ("KR7005930003", "72000", "15000000"),
        ("KR7035720002", "42000", "2500000"),
        ("KR7105560007", "88000", "1800000"),
        ("KR7005382007", "165000", "650000"),
    ] {
        broker.script_candles().push(Ok(make_daily_candles(
            inst_id,
            Currency::Krw,
            close,
            volume,
            260_i64,
        )));
    }
    (directory, broker)
}

#[test]
fn corpus1_domestic_financials_variants_penetrate_adapter_domain_and_comparison_viewmodel() {
    let fundamentals = domestic_corpus_fundamentals();
    assert_domestic_loss_extraction(&fundamentals);
    let (directory, broker) = corpus1_directory_and_broker();
    tauri::async_runtime::block_on(async {
        let mut scored_inputs = Vec::new();
        for (code, role) in [
            ("005930", QuantPositionRole::Held),
            ("035720", QuantPositionRole::Held),
            ("105560", QuantPositionRole::Candidate),
            ("005387", QuantPositionRole::Held),
        ] {
            let entry = directory.entry(&sym(code)).expect("엔트리");
            let target = deterministic::gather_target_parts(
                &fundamentals,
                &broker,
                &entry,
                role,
                at(NOW_UNIX),
            )
            .await
            .expect("정량 입력 조립");
            scored_inputs.push((target.input, target.fiscal_year));
        }
        let loss_input = &scored_inputs
            .iter()
            .find(|(input, _)| input.symbol == sym("035720"))
            .expect("적자 종목")
            .0;
        assert!(loss_input.ebit_ttm.as_decimal().is_sign_negative());
        let rows = deterministic::comparison_rows(&directory, &scored_inputs, Vec::new());
        assert_eq!(rows.len(), 4_usize);
        for code in ["005930", "035720", "105560", "005387"] {
            let row = rows
                .iter()
                .find(|item| item.symbol == code)
                .expect("비교 행");
            assert_eq!(row.data, UiComparisonData::Scored);
            assert!(row.scores.is_some());
        }
        let pref_row = rows
            .iter()
            .find(|item| item.symbol == "005387")
            .expect("우선주 행");
        assert_eq!(pref_row.display_name, "현대차2우B");
    });
}

struct UsCorpusSpec<'a> {
    code: &'a str,
    period_2024: CalendarDate,
    period_2025: CalendarDate,
    equity: &'a str,
    treasury: Option<&'a str>,
    ebit: &'a str,
    net: &'a str,
}

#[derive(Clone, Copy)]
enum SecYearSlot {
    Prior,
    Latest,
}

fn sec_statement(
    code: &str,
    period: CalendarDate,
    spec: &UsCorpusSpec<'_>,
    slot: SecYearSlot,
) -> FinancialStatement {
    let (ebit, net) = match slot {
        SecYearSlot::Latest => (spec.ebit, spec.net),
        SecYearSlot::Prior => ("10000000000", "8000000000"),
    };
    let mut rows = vec![
        ("IS: Revenue", "36000000000"),
        ("IS: OperatingIncome", ebit),
        ("IS: NetIncome", net),
        ("BS: TotalAssets", "55000000000"),
        ("BS: StockholdersEquity", spec.equity),
        ("BS: CashAndCashEquivalents", "4000000000"),
        ("BS: TotalDebt", "38000000000"),
        ("CF: OperatingCashFlow", "9500000000"),
        ("CF: CapitalExpenditures", "2200000000"),
    ];
    if let Some(treasury_val) = spec.treasury {
        rows.push(("BS: TreasuryStock", treasury_val));
    }
    statement_with_lines(
        &StatementSpec {
            code,
            period,
            currency: Currency::Usd,
            source: FinancialSource::SecEdgar,
        },
        &rows,
    )
}

fn us_corpus_specs() -> [UsCorpusSpec<'static>; 4] {
    [
        UsCorpusSpec {
            code: "AAPL",
            period_2024: date(2024, 9, 28),
            period_2025: date(2025, 9, 27),
            equity: "60000000000",
            treasury: None,
            ebit: "12000000000",
            net: "10000000000",
        },
        UsCorpusSpec {
            code: "NVDA",
            period_2024: date(2024, 1, 28),
            period_2025: date(2025, 1, 26),
            equity: "45000000000",
            treasury: None,
            ebit: "15000000000",
            net: "13000000000",
        },
        UsCorpusSpec {
            code: "MCD",
            period_2024: date(2024, 12, 31),
            period_2025: date(2025, 12, 31),
            equity: "-6000000000",
            treasury: Some("70000000000"),
            ebit: "11500000000",
            net: "8500000000",
        },
        UsCorpusSpec {
            code: "DIST",
            period_2024: date(2024, 12, 31),
            period_2025: date(2025, 12, 31),
            equity: "-6000000000",
            treasury: None,
            ebit: "-500000000",
            net: "-1200000000",
        },
    ]
}

fn us_corpus_fundamentals() -> MapFundamentals {
    let specs = us_corpus_specs();
    let mut statements = BTreeMap::new();
    let mut shares = BTreeMap::new();
    for spec in &specs {
        statements.insert(
            (sym(spec.code), 2024_i32),
            vec![sec_statement(
                spec.code,
                spec.period_2024,
                spec,
                SecYearSlot::Prior,
            )],
        );
        statements.insert(
            (sym(spec.code), 2025_i32),
            vec![sec_statement(
                spec.code,
                spec.period_2025,
                spec,
                SecYearSlot::Latest,
            )],
        );
        shares.insert(sym(spec.code), amt("1000000000"));
    }
    MapFundamentals {
        statements,
        shares,
        source: FinancialSource::SecEdgar,
    }
}

fn assert_us_negative_equity_domain_invariance(
    scored_inputs: &[(domain::QuantStockInput, String)],
) {
    let raw_inputs: Vec<domain::QuantStockInput> = scored_inputs
        .iter()
        .map(|(input, _)| input.clone())
        .collect();
    let baseline_scored = score_market_universe(&raw_inputs);
    let mcd_domain = baseline_scored
        .iter()
        .find(|row| row.symbol == sym("MCD"))
        .expect("MCD 도메인 점수");
    assert!(mcd_domain.quality_score.as_decimal() > Amount::ZERO.as_decimal());
    assert!(mcd_domain.value_score.as_decimal() > Amount::ZERO.as_decimal());
    assert!(mcd_domain.total_score.as_decimal() > Amount::ZERO.as_decimal());
    let mut deeper_inputs = raw_inputs;
    for item in &mut deeper_inputs {
        if item.symbol == sym("MCD") {
            item.equity = amt("-14000000000");
        }
    }
    let deeper_scored = score_market_universe(&deeper_inputs);
    let mcd_deeper = deeper_scored
        .iter()
        .find(|row| row.symbol == sym("MCD"))
        .expect("MCD 음수자본 불변 점수");
    assert_eq!(mcd_deeper.value_score, mcd_domain.value_score);

    let dist_domain = baseline_scored
        .iter()
        .find(|row| row.symbol == sym("DIST"))
        .expect("DIST 도메인 점수");
    assert!(dist_domain.quality_score.as_decimal() < mcd_domain.quality_score.as_decimal());
    assert!(dist_domain.total_score.as_decimal() < mcd_domain.total_score.as_decimal());
}

fn assert_us_negative_equity_rows(
    directory: &InstrumentDirectory,
    scored_inputs: &[(domain::QuantStockInput, String)],
) {
    let mcd = &scored_inputs
        .iter()
        .find(|(item, _)| item.symbol == sym("MCD"))
        .expect("MCD")
        .0;
    assert!(mcd.equity.as_decimal().is_sign_negative());
    assert_eq!(mcd.treasury_stock_abs, Some(amt("70000000000")));
    assert_eq!(
        classify_negative_equity(mcd),
        NegativeEquityClass::BuybackQuality
    );
    assert_eq!(evaluate_hard_filters(mcd).len(), 0_usize);

    let dist = &scored_inputs
        .iter()
        .find(|(item, _)| item.symbol == sym("DIST"))
        .expect("DIST")
        .0;
    assert_eq!(
        classify_negative_equity(dist),
        NegativeEquityClass::DistressedNegative
    );
    assert!(evaluate_hard_filters(dist).contains(&HardFilterCode::H3FinancialDistress));
    assert_us_negative_equity_domain_invariance(scored_inputs);

    let rows = deterministic::comparison_rows(directory, scored_inputs, Vec::new());
    assert_eq!(rows.len(), 4_usize);
    let mcd_row = rows.iter().find(|row| row.symbol == "MCD").expect("MCD 행");
    assert_eq!(mcd_row.data, UiComparisonData::Scored);
    assert_eq!(mcd_row.role, UiQuantRole::Candidate);
    let mcd_scores = mcd_row.scores.as_ref().expect("점수");
    assert_eq!(mcd_scores.caution, None);
    assert_ne!(mcd_scores.total_score, "0.0");

    let dist_row = rows
        .iter()
        .find(|row| row.symbol == "DIST")
        .expect("DIST 행");
    assert_eq!(dist_row.data, UiComparisonData::Scored);
    let dist_scores = dist_row.scores.as_ref().expect("점수");
    assert_eq!(dist_scores.caution, Some(UiCautionCode::FinancialDistress));
}

#[test]
fn corpus2_us_non_december_fiscal_years_and_negative_equity_penetrate_safely() {
    let sec = us_corpus_fundamentals();
    let directory = InstrumentDirectory::default();
    directory.replace(&[
        us_master("us-AAPL", "AAPL", "Apple"),
        us_master("us-NVDA", "NVDA", "NVIDIA"),
        us_master("us-MCD", "MCD", "McDonalds"),
        us_master("us-DIST", "DIST", "Distressed Corp"),
    ]);
    let broker = ScriptedBrokerRead::default();
    for code in ["AAPL", "NVDA", "MCD", "DIST"] {
        broker.script_candles().push(Ok(make_daily_candles(
            &format!("us-{code}"),
            Currency::Usd,
            "210",
            "5000000",
            260_i64,
        )));
    }
    tauri::async_runtime::block_on(async {
        let mut scored_inputs = Vec::new();
        for (code, role) in [
            ("AAPL", QuantPositionRole::Candidate),
            ("NVDA", QuantPositionRole::Candidate),
            ("MCD", QuantPositionRole::Candidate),
            ("DIST", QuantPositionRole::Held),
        ] {
            let entry = directory.entry(&sym(code)).expect("엔트리");
            let target =
                deterministic::gather_target_parts(&sec, &broker, &entry, role, at(NOW_UNIX))
                    .await
                    .expect("미국 정량 조립");
            assert_eq!(target.fiscal_year, "2025");
            scored_inputs.push((target.input, target.fiscal_year));
        }
        assert_us_negative_equity_rows(&directory, &scored_inputs);
    });
}

struct StaticDisclosureCards(Vec<DisclosureCardFact>);

impl DisclosureTriggerLog for StaticDisclosureCards {
    fn recorded_since(
        &self,
        _since: Timestamp,
    ) -> impl Future<Output = Result<Vec<DisclosureCardFact>, SystemPortError>> + Send {
        std::future::ready(Ok(self.0.clone()))
    }
}

struct CorpusDisclosureSource {
    facts: Vec<DisclosureCardFact>,
}

impl DisclosureCardSource for CorpusDisclosureSource {
    fn cards(
        &self,
        held: Vec<InstrumentId>,
    ) -> BoxFuture<'_, Result<Vec<ImportantDisclosureCard>, SystemPortError>> {
        let log = StaticDisclosureCards(self.facts.clone());
        let clock = testkit_ports::SteppedClock::new(at(NOW_UNIX));
        Box::pin(async move {
            GetImportantDisclosureCards {
                log: &log,
                clock: &clock,
            }
            .execute(&held)
            .await
        })
    }
}

fn run_unlinked_feed_check(dir: &std::path::Path) {
    let log = DiagnosticsLog::start(
        dir.to_path_buf(),
        Arc::new(testkit_ports::SteppedClock::new(at(NOW_UNIX))),
    );
    for non_issuer_source in [DataSource::BankOfKorea, DataSource::Yonhap] {
        record_feed_with(
            log.as_ref(),
            FeedDiagnosis {
                source: non_issuer_source,
                result: FeedRunResult::Collected,
                fetched: CollectedCount::new(4_u32),
                duplicates: CollectedCount::new(0_u32),
                known: CollectedCount::new(0_u32),
                stored: CollectedCount::new(4_u32),
                linked: CollectedCount::new(0_u32),
                probe: LinkProbe::default(),
            },
        );
    }
    assert_eq!(log.parse_drops().len(), 0_usize);
    record_feed_with(
        log.as_ref(),
        FeedDiagnosis {
            source: DataSource::DartDisclosureApi,
            result: FeedRunResult::Collected,
            fetched: CollectedCount::new(3_u32),
            duplicates: CollectedCount::new(0_u32),
            known: CollectedCount::new(0_u32),
            stored: CollectedCount::new(3_u32),
            linked: CollectedCount::new(2_u32),
            probe: LinkProbe::default(),
        },
    );
    let drops = log.parse_drops();
    assert_eq!(drops.len(), 1_usize);
    assert_eq!(
        drops[0].source,
        ParseDropSource::from_data_source(DataSource::DartDisclosureApi)
    );
    assert_eq!(drops[0].stage, ParseDropStage::Disclosures);
    assert_eq!(drops[0].reason, ParseDropReason::UnlinkedIssuer);
    assert_eq!(drops[0].dropped_count, 1_u32);
}

fn assert_unlinked_feed_parse_drop() {
    let dir = testkit::canonical_temp_dir()
        .expect("temp")
        .join(format!("sc-corpus3-{}", std::process::id()));
    let _cleared = std::fs::remove_dir_all(&dir);
    run_unlinked_feed_check(&dir);
    remove_test_directory(&dir);
}

#[test]
fn corpus3_disclosure_and_news_issuer_linking_reaches_ipc_and_records_unlinked_parse_drop() {
    let directory = InstrumentDirectory::default();
    directory.replace(&[
        kr_master("KR7005930003", "005930", "삼성전자", CommonShare::Common),
        kr_master("KR7005380001", "005380", "현대차", CommonShare::Common),
        kr_master("KR7005382007", "005387", "현대차2우B", CommonShare::Other),
    ]);
    let tracked = vec![
        TrackedInstrument {
            symbol: sym("005930"),
            market: KnownMarket::Kr,
            name: DisplayInstrumentName::try_new("삼성전자").expect("이름"),
            aliases: Vec::new(),
        },
        TrackedInstrument {
            symbol: sym("005387"),
            market: KnownMarket::Kr,
            name: DisplayInstrumentName::try_new("현대차2우B").expect("이름"),
            aliases: Vec::new(),
        },
    ];
    let names = match_names(&tracked, &[], &directory);
    assert!(
        names
            .iter()
            .any(|item| item.name == "삼성전자" && item.instrument == id("005930"))
    );
    assert_eq!(
        preferred_parent_links(&tracked, &directory).get(&id("005380")),
        Some(&vec![id("005387")])
    );
    let linked_for_opaque = linked_instrument_ids(&directory, &id("KR7005930003"));
    assert!(linked_for_opaque.contains(&id("KR7005930003")));
    assert!(linked_for_opaque.contains(&id("005930")));

    let held_expanded = expand_held_names(
        &[HeldName {
            instrument: id("KR7005930003"),
            symbol: sym("005930"),
            name: String::from("삼성전자"),
        }],
        &directory,
    );
    let source = ImportantDisclosureIpcState::new(Arc::new(CorpusDisclosureSource {
        facts: vec![DisclosureCardFact {
            key: DisclosureKey::from_receipt(ReceiptNo::Kind(
                KindReceiptNo::try_new("20261209000010").expect("접수번호"),
            )),
            instrument: id("005930"),
            title: UntrustedText::try_new("삼성전자 단일판매·공급계약 체결").expect("제목"),
            url: NormalizedUrl::try_new("https://kind.krx.co.kr/d/20261209000010").expect("주소"),
            grade: DisclosureGrade::Urgent,
            recorded_at: at(NOW_UNIX.saturating_sub(120_i64)),
        }],
    }));
    let cards = tauri::async_runtime::block_on(load_important_disclosures(&source, &held_expanded))
        .expect("중요 공시");
    assert_eq!(cards.cards.len(), 1_usize);
    assert_eq!(cards.cards[0].symbol, "005930");
    assert_eq!(cards.cards[0].level, UiDisclosureLevel::Urgent);
    assert_unlinked_feed_parse_drop();
}

#[test]
fn expand_held_names_preserves_common_share_name_regardless_of_preferred_order() {
    let directory = InstrumentDirectory::default();
    directory.replace(&[
        kr_master("KR7005380001", "005380", "현대차", CommonShare::Common),
        kr_master("KR7005382007", "005387", "현대차2우B", CommonShare::Other),
    ]);
    let preferred = || HeldName {
        instrument: id("KR7005382007"),
        symbol: sym("005387"),
        name: String::from("현대차2우B"),
    };
    let common = || HeldName {
        instrument: id("KR7005380001"),
        symbol: sym("005380"),
        name: String::from("현대차"),
    };
    for pair in [[preferred(), common()], [common(), preferred()]] {
        let expanded = expand_held_names(&pair, &directory);
        let by_id: BTreeMap<InstrumentId, HeldName> = expanded
            .into_iter()
            .map(|entry| (entry.instrument.clone(), entry))
            .collect();
        assert_eq!(by_id[&id("005380")].name, "현대차");
        assert_eq!(by_id[&id("005380")].symbol, sym("005380"));
        assert_eq!(by_id[&id("KR7005380001")].name, "현대차");
        assert_eq!(by_id[&id("005387")].name, "현대차2우B");
        assert_eq!(by_id[&id("KR7005382007")].name, "현대차2우B");
    }
    let pref_only = expand_held_names(&[preferred()], &directory);
    let pref_map: BTreeMap<InstrumentId, HeldName> = pref_only
        .into_iter()
        .map(|entry| (entry.instrument.clone(), entry))
        .collect();
    assert_eq!(pref_map[&id("005380")].name, "현대차2우B");
    assert_eq!(pref_map[&id("005380")].symbol, sym("005387"));
}

#[derive(Default)]
struct CaptureDrops(RwLock<Vec<ParseDropDiagnosis>>);

impl DiagnosticsSink for CaptureDrops {
    fn record(&self, event: &DiagnosticEvent) {
        if let DiagnosticEvent::ParseDrop(drop) = event {
            self.0.write().expect("잠금").push(drop.clone());
        }
    }
}

#[test]
fn corpus4_ai_verification_passes_grounded_and_preserves_prior_body_on_hallucination() {
    let evidence = vec![BriefingSource {
        title: UntrustedText::try_new("시장 지표 · 코스피 2,650.00 (+1.2%)").expect("제목"),
        url: None,
        origin: InformationSource::Web,
        observed_at: at(NOW_UNIX),
    }];
    let allowed = vec![AllowedDisplayToken::new(
        "시장 지표 · 코스피 2,650.00 (+1.2%)",
    )];
    let test_ports = support::ports();
    for line in [
        "코스피가 2,650.00으로 1.2% 상승했어요 [1]",
        "영업이익이 99.9% 급증했어요 [1]",
    ] {
        test_ports
            .ai_provider
            .script_run()
            .push(Ok(ScriptedAiEventStream::from_events(vec![
                AiEvent::IsolationChecked(IsolationCheck::Passed),
                AiEvent::TextDelta(UntrustedText::try_new(line).expect("본문")),
            ])));
    }
    let capture = CaptureDrops::default();
    let previous_ready =
        tauri::async_runtime::block_on(generate::compose_audited_with_diagnostics(
            &test_ports,
            &application::DashboardSubject::Economy,
            &evidence,
            (Vec::new(), allowed.clone()),
            (at(NOW_UNIX), &capture),
        ));
    assert_eq!(previous_ready.entries.len(), 1_usize);
    assert_eq!(previous_ready.notices.len(), 0_usize);
    assert_eq!(capture.0.read().expect("잠금").len(), 0_usize);

    let withheld_section =
        tauri::async_runtime::block_on(generate::compose_audited_with_diagnostics(
            &test_ports,
            &application::DashboardSubject::Economy,
            &evidence,
            (Vec::new(), allowed),
            (at(NOW_UNIX), &capture),
        ));
    assert_eq!(withheld_section.entries.len(), 0_usize);
    assert_eq!(
        withheld_section.notices,
        vec![ResearchNotice::AiSummaryWithheld]
    );
    let drops = capture.0.read().expect("잠금").clone();
    assert_eq!(drops.len(), 1_usize);
    assert_eq!(drops[0].source, ParseDropSource::AiAnalysis);
    assert_eq!(drops[0].stage, ParseDropStage::AiOutputVerification);
    assert_eq!(drops[0].reason, ParseDropReason::ClaimVerificationRejected);

    let merged = merge_withheld_fallback(withheld_section, Some(&previous_ready));
    assert_eq!(merged.entries.len(), 1_usize);
    assert_eq!(merged.entries[0].body, previous_ready.entries[0].body);
    assert!(merged.notices.contains(&ResearchNotice::AiSummaryWithheld));
}

struct FixedTrackingBackend {
    reconciliation: ObservedReconciliation,
}

impl OrderTrackingBackend for FixedTrackingBackend {
    fn track_order(&self, _account: AccountId, _order_id: BrokerOrderId) -> BoxFuture<'_, ()> {
        Box::pin(std::future::ready(()))
    }
    fn refresh_tracked(&self) -> BoxFuture<'_, TrackingRefreshSummary> {
        Box::pin(std::future::ready(TrackingRefreshSummary::default()))
    }
    fn reconcile_now(&self) -> BoxFuture<'_, Option<ObservedReconciliation>> {
        let value = self.reconciliation.clone();
        Box::pin(std::future::ready(Some(value)))
    }
    fn latest_reconciliation(&self) -> BoxFuture<'_, Option<ObservedReconciliation>> {
        let value = self.reconciliation.clone();
        Box::pin(std::future::ready(Some(value)))
    }
    fn load_order_history(
        &self,
    ) -> BoxFuture<'_, Result<LoadedOrderHistory, crate::ipc::error::IpcError>> {
        Box::pin(std::future::ready(Ok(LoadedOrderHistory {
            recorded_at: at(NOW_UNIX),
            rows: Vec::new(),
            refresh: crate::order_tracking::RefreshHealth::Complete,
        })))
    }
    fn shutdown(&self) {}
}

struct HoldingSpec<'a> {
    code: &'a str,
    market: KnownMarket,
    currency: Currency,
    qty: &'a str,
    buy_price: &'a str,
    eval_amt: &'a str,
    pnl_amt: &'a str,
    rate: &'a str,
}

fn sample_holding(spec: &HoldingSpec<'_>) -> Holding {
    Holding::new(
        ResolvedOrderInstrument::reported_by_broker(sym(spec.code), spec.market).expect("종목"),
        Quantity::parse(&NumericInput::try_new(spec.qty).expect("수량")).expect("수량"),
        AcquisitionPrice::try_new(money(spec.buy_price, spec.currency)).expect("매입가"),
        HoldingObservation::new(
            None,
            Some(
                ReportedHolding::new(
                    money(spec.eval_amt, spec.currency),
                    money(spec.pnl_amt, spec.currency),
                    Ratio::parse(&NumericInput::try_new(spec.rate).expect("비율")).expect("수익률"),
                )
                .expect("평가"),
            ),
            at(NOW_UNIX),
        ),
    )
    .expect("보유")
}

fn assert_partial_multi_account_holdings() {
    let test_ports = support::ports();
    let kr_holding = sample_holding(&HoldingSpec {
        code: "005930",
        market: KnownMarket::Kr,
        currency: Currency::Krw,
        qty: "10",
        buy_price: "70000",
        eval_amt: "720000",
        pnl_amt: "20000",
        rate: "0.028",
    });
    let us_holding = sample_holding(&HoldingSpec {
        code: "AAPL",
        market: KnownMarket::Us,
        currency: Currency::Usd,
        qty: "5",
        buy_price: "180",
        eval_amt: "1050",
        pnl_amt: "150",
        rate: "0.166",
    });
    let cash = |currency| BuyingPower::new(money("0", currency), at(NOW_UNIX));
    let kr_portfolio =
        Portfolio::new(vec![kr_holding], cash(Currency::Krw), cash(Currency::Usd)).expect("국내");
    let us_portfolio =
        Portfolio::new(vec![us_holding], cash(Currency::Krw), cash(Currency::Usd)).expect("미국");
    test_ports
        .portfolios
        .script_latest()
        .push(MemoryReply::Return(Ok(Some(SyncRecord::new(
            at(NOW_UNIX),
            SyncOutcome::Complete(kr_portfolio),
        )))));
    test_ports
        .portfolios
        .script_latest()
        .push(MemoryReply::Return(Ok(Some(SyncRecord::new(
            at(NOW_UNIX),
            SyncOutcome::Partial(us_portfolio),
        )))));
    let book = tauri::async_runtime::block_on(inputs::holdings_for(
        &test_ports,
        &[AccountId::new(101), AccountId::new(202)],
    ))
    .expect("부분 동기화")
    .expect("책");
    assert_eq!(book.coverage, inputs::AccountSyncCoverage::Partial);
    let held = book.held_symbols();
    assert!(held.contains(&sym("005930")));
    assert!(held.contains(&sym("AAPL")));
}

fn sample_reconciliation_report() -> domain::ReconciliationReport {
    let inst = ResolvedOrderInstrument::reported_by_broker(sym("005930"), KnownMarket::Kr)
        .expect("주문 종목");
    let qty_ten = Quantity::parse(&NumericInput::try_new("10").expect("수량")).expect("수량");
    let price_krw = Price::try_new(money("70000", Currency::Krw)).expect("가격");
    let terms = OrderTerms::KrLimit {
        side: OrderSide::Buy,
        quantity: WholeOrderQuantity::try_new(qty_ten).expect("정수수량"),
        price: KrOrderPrice::try_new(price_krw).expect("호가"),
    };
    let submissions = vec![
        LocalSubmission {
            client_order_id: ClientOrderId::try_new("client-missing-1").expect("id"),
            instrument: inst.clone(),
            terms,
            prepared_at: at(NOW_UNIX.saturating_sub(300_i64)),
            result: LocalSubmissionResult::Accepted(
                BrokerOrderId::try_new("broker-missing-1").expect("bid"),
            ),
        },
        LocalSubmission {
            client_order_id: ClientOrderId::try_new("client-mismatch-2").expect("id"),
            instrument: inst.clone(),
            terms,
            prepared_at: at(NOW_UNIX.saturating_sub(200_i64)),
            result: LocalSubmissionResult::Accepted(
                BrokerOrderId::try_new("broker-mismatch-2").expect("bid"),
            ),
        },
    ];
    let broker_order = BrokerOrder::from_lookup_result(BrokerOrderRow {
        account_id: AccountId::new(101),
        order_id: BrokerOrderId::try_new("broker-mismatch-2").expect("bid"),
        instrument: inst,
        side: OrderSide::Sell,
        status: BrokerOrderStatus::Filled,
        size: BrokerOrderSize::Quantity(qty_ten),
        filled_quantity: qty_ten,
        average_filled_price: Some(price_krw),
        filled_amount: BrokerOrderMoney::Absent,
        filled_at: Some(at(NOW_UNIX.saturating_sub(150_i64))),
        ordered_at: at(NOW_UNIX.saturating_sub(180_i64)),
        canceled_at: BrokerOrderTime::Absent,
        price: BrokerOrderPrice::Known(price_krw),
        order_type: BrokerOrderType::Limit,
        time_in_force: BrokerTimeInForce::Day,
        observed_at: at(NOW_UNIX),
    })
    .expect("브로커 주문");
    reconcile_orders(
        &submissions,
        &[broker_order],
        BrokerOrderCoverage::Complete,
        at(NOW_UNIX),
    )
}

fn run_reconciliation_status_check(dir: &std::path::Path, report: domain::ReconciliationReport) {
    let log = DiagnosticsLog::start(
        dir.to_path_buf(),
        Arc::new(testkit_ports::SteppedClock::new(at(NOW_UNIX))),
    );
    log.record(&DiagnosticEvent::ParseDrop(ParseDropDiagnosis {
        source: ParseDropSource::TossBroker,
        stage: ParseDropStage::Orders,
        reason: ParseDropReason::PartialBatchDropped,
        dropped: CollectedCount::new(1_u32),
        kept: CollectedCount::new(1_u32),
        detail: DiagnosticText::new("closed-order-history-dropped schema=1 unidentified=0"),
    }));
    let app = mock_builder()
        .manage(SelfCheckIpcState::with_statuses(
            Arc::new(ReadyAi),
            Arc::new(EmptySources),
        ))
        .manage(OrderTrackingState::new(Arc::new(FixedTrackingBackend {
            reconciliation: ObservedReconciliation::Checked(report),
        })))
        .manage(Some(Arc::clone(&log)))
        .build(mock_context(noop_assets()))
        .expect("앱");
    let status = tauri::async_runtime::block_on(get_status(
        app.handle().clone(),
        GetStatusRequest {
            scope: SelfCheckScope::Current,
        },
    ))
    .expect("상태");
    let recon = status.order_reconciliation.expect("주문 대조");
    assert_eq!(recon.status, UiOrderReconciliationStatus::Mismatched);
    assert_eq!(recon.issues.len(), 2_usize);
    assert!(
        recon
            .issues
            .iter()
            .any(|issue| issue.kind == UiOrderReconciliationIssueKind::AcceptedButMissing)
    );
    assert!(
        recon
            .issues
            .iter()
            .any(|issue| issue.kind == UiOrderReconciliationIssueKind::ContentMismatch)
    );
    assert_eq!(status.parse_drops.len(), 1_usize);
    assert_eq!(status.parse_drops[0].source, "toss-broker");
    assert_eq!(status.parse_drops[0].stage, UiParseDropStage::Orders);
}

#[test]
fn corpus5_multi_account_partial_sync_and_order_reconciliation_reach_viewmodels() {
    assert_partial_multi_account_holdings();
    let report = sample_reconciliation_report();
    let dir = testkit::canonical_temp_dir()
        .expect("temp")
        .join(format!("sc-corpus5-{}", std::process::id()));
    let _cleared = std::fs::remove_dir_all(&dir);
    run_reconciliation_status_check(&dir, report);
    let lines = written_log_lines(&dir, 1_usize);
    assert_eq!(lines.len(), 1_usize);
    assert!(lines[0].contains(" parse_drop source=toss-broker stage=order-history reason=partial-batch-dropped dropped=1 kept=1 "));
    remove_test_directory(&dir);
}

#[test]
fn p0_research_inputs_emits_parse_drop_for_nonempty_unusable_statements() {
    #[derive(Default)]
    struct Capture(RwLock<Vec<ParseDropDiagnosis>>);
    impl DiagnosticsSink for Capture {
        fn record(&self, event: &DiagnosticEvent) {
            if let DiagnosticEvent::ParseDrop(drop) = event {
                self.0.write().expect("잠금").push(drop.clone());
            }
        }
    }
    let bad_stmt = statement_with_lines(
        &StatementSpec {
            code: "005930",
            period: date(2025, 12, 31),
            currency: Currency::Krw,
            source: FinancialSource::Dart,
        },
        &[("BS: 알수없는계정", "100")],
    );
    let mut map = BTreeMap::new();
    map.insert((sym("005930"), 2025_i32), vec![bad_stmt]);
    let fundamentals = MapFundamentals {
        statements: map,
        shares: BTreeMap::new(),
        source: FinancialSource::Dart,
    };
    let capture = Capture::default();
    let reading = tauri::async_runtime::block_on(read_annual_fundamentals_with_diagnostics(
        &fundamentals,
        &sym("005930"),
        at(NOW_UNIX),
        Some(&capture),
    ));
    assert_eq!(reading, application::FundamentalsReading::NoData);
    let drops = capture.0.read().expect("잠금");
    assert_eq!(drops.len(), 1_usize);
    assert_eq!(drops[0].stage, ParseDropStage::ResearchInputs);
    assert_eq!(drops[0].reason, ParseDropReason::UnmappedAccountLabel);
}
