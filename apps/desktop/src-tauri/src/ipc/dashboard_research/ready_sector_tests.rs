use super::deterministic;
use crate::holdings_link::InstrumentDirectory;
use application::{
    DataAvailability, FinancialFact, FinancialLine, FinancialSource, FinancialStatement,
    FinancialUnit, Fundamentals, InformationError, MetricValue,
};
use domain::{
    Amount, AmountInput, CalendarDate, Candle, CandleObservation, CandlePeriod, CandleStatus,
    CandleTime, CommonShare, Currency, DisplayInstrumentName, InstrumentId, KoreanMasterDetail,
    LiquidationTrading, ListingStatus, MasterCode, MasterInstrument, MasterInstrumentRow,
    MasterSecurityType, Money, Nanosecond, NumericInput, NxtTrading, OffsetSeconds, Ohlcv, Price,
    PriceAdjustment, QuantPositionRole, QuantSectorBucket, Quantity, StatementLayout, Symbol,
    Timestamp, TradingSuspension, UnixSeconds, UntrustedText, statement_layout,
};
use testkit_ports::scripted::ScriptedBrokerRead;

const NOW_UNIX: i64 = 1_796_000_000;

const CONSOLIDATED_WITH_INSURER: [(&str, &str); 8] = [
    ("BS: 자산총계", "450000000000000"),
    ("BS: 자본총계", "360000000000000"),
    ("BS: 현금및현금성자산", "90000000000000"),
    ("BS: 보험계약부채", "40000000000000"),
    ("IS: 매출액", "300000000000000"),
    ("IS: 영업이익", "35000000000000"),
    ("IS: 당기순이익", "30000000000000"),
    ("CF: 영업활동현금흐름", "55000000000000"),
];

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn amount(raw: &str) -> Amount {
    Amount::parse(&AmountInput::new(raw)).expect("금액")
}

fn kr_master(code: &str, name: &str) -> MasterInstrument {
    MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new("KOSPI").expect("시장"),
        symbol: Symbol::try_new(code).expect("종목"),
        instrument_id: InstrumentId::try_new(&format!("kr-{code}")).expect("식별자"),
        name: DisplayInstrumentName::try_new(name).expect("이름"),
        security_type: MasterSecurityType::from_code(MasterCode::try_new("STOCK").expect("유형")),
        currency: Currency::Krw,
        listing_status: ListingStatus::Active,
        common_share: CommonShare::Common,
        korean_detail: Some(KoreanMasterDetail {
            liquidation: LiquidationTrading::Regular,
            krx: TradingSuspension::Clear,
            nxt: NxtTrading::Unsupported,
        }),
        observed_at: at(NOW_UNIX),
    })
    .expect("국내 마스터")
}

fn daily_candles(code: &str) -> Vec<Candle> {
    let price = Price::try_new(
        Money::parse(
            &NumericInput::try_new("72000").expect("숫자"),
            Currency::Krw,
        )
        .expect("화폐"),
    )
    .expect("가격");
    let volume =
        Quantity::parse(&NumericInput::try_new("15000000").expect("거래량")).expect("수량");
    let ohlcv = Ohlcv::try_new(price, price, price, price, volume).expect("OHLCV");
    let end_day = NOW_UNIX.div_euclid(86_400_i64).saturating_mul(86_400_i64);
    (0_i64..260_i64)
        .rev()
        .map(|offset| {
            let day = end_day.saturating_sub(offset.saturating_mul(86_400_i64));
            Candle::try_new(
                InstrumentId::try_new(&format!("kr-{code}")).expect("식별자"),
                CandleTime::try_new(at(day), CandlePeriod::Daily).expect("캔들 시각"),
                PriceAdjustment::Raw,
                ohlcv,
                CandleObservation::new(at(NOW_UNIX), CandleStatus::Finalized),
            )
            .expect("캔들")
        })
        .collect()
}

struct ConsolidatedStatements;

impl Fundamentals for ConsolidatedStatements {
    fn statements(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> impl Future<Output = Result<DataAvailability<Vec<FinancialStatement>>, InformationError>> + Send
    {
        let lines = CONSOLIDATED_WITH_INSURER
            .iter()
            .map(|(label, value)| {
                FinancialLine::new(
                    UntrustedText::try_new(label).expect("계정"),
                    FinancialFact::new(
                        MetricValue::new(amount(value)),
                        FinancialUnit::Currency(Currency::Krw),
                        period_end,
                        FinancialSource::Dart,
                    ),
                )
            })
            .collect();
        std::future::ready(Ok(DataAvailability::Available(vec![
            FinancialStatement::new(symbol.clone(), period_end, lines),
        ])))
    }

    fn share_count(
        &self,
        _symbol: &Symbol,
        period_end: CalendarDate,
    ) -> impl Future<Output = Result<DataAvailability<FinancialFact>, InformationError>> + Send
    {
        std::future::ready(Ok(DataAvailability::Available(FinancialFact::new(
            MetricValue::new(amount("5969782550")),
            FinancialUnit::Count,
            period_end,
            FinancialSource::Dart,
        ))))
    }
}

fn scored_sector(code: &str, name: &str) -> QuantSectorBucket {
    let directory = InstrumentDirectory::default();
    directory.replace(&[kr_master(code, name)]);
    let entry = directory
        .entry(&Symbol::try_new(code).expect("종목"))
        .expect("항목");
    let broker = ScriptedBrokerRead::default();
    broker.script_candles().push(Ok(daily_candles(code)));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("런타임");
    runtime
        .block_on(deterministic::gather_target_parts(
            &ConsolidatedStatements,
            &broker,
            &entry,
            QuantPositionRole::Held,
            at(NOW_UNIX),
        ))
        .expect("정상 채점 입력")
        .input
        .sector
}

#[test]
fn the_fixture_really_carries_a_financial_layout_marker() {
    let lines: Vec<(UntrustedText, Amount)> = CONSOLIDATED_WITH_INSURER
        .iter()
        .map(|(label, value)| (UntrustedText::try_new(label).expect("계정"), amount(value)))
        .collect();
    assert_eq!(statement_layout(&lines), StatementLayout::Financial);
}

#[test]
fn a_general_company_consolidating_an_insurer_keeps_its_base_scoring_sector() {
    assert_eq!(
        scored_sector("005930", "삼성전자"),
        QuantSectorBucket::InformationTech
    );
}

#[test]
fn non_financial_names_with_widened_keywords_keep_their_base_scoring_sector() {
    for (code, name) in [
        ("900001", "한빛생명공학"),
        ("900002", "현대해상풍력"),
        ("900003", "스마트카드테크"),
    ] {
        assert_eq!(
            scored_sector(code, name),
            QuantSectorBucket::InformationTech,
            "{name}"
        );
    }
}

#[test]
fn a_name_the_base_rule_called_financial_still_scores_as_financial() {
    assert_eq!(
        scored_sector("105560", "KB금융"),
        QuantSectorBucket::Financials
    );
}

fn three_targets() -> Vec<(crate::holdings_link::DirectoryEntry, QuantPositionRole)> {
    let directory = InstrumentDirectory::default();
    let names = [
        ("005930", "삼성전자"),
        ("000660", "SK하이닉스"),
        ("035420", "NAVER"),
    ];
    directory.replace(
        &names
            .iter()
            .map(|(code, name)| kr_master(code, name))
            .collect::<Vec<_>>(),
    );
    names
        .iter()
        .map(|(code, _name)| {
            (
                directory
                    .entry(&Symbol::try_new(code).expect("종목"))
                    .expect("항목"),
                QuantPositionRole::Candidate,
            )
        })
        .collect()
}

fn candle_outage(cause: application::UnavailableCause) -> application::PortError {
    application::PortError::new(
        application::ReadEndpoint::Candles,
        application::HttpStatus::NotReceived,
        application::PortErrorKind::Unavailable {
            cause,
            retry: application::RetryDelay::Unknown,
        },
    )
}

struct WatchedStatements {
    slow: Option<Symbol>,
    seen: std::sync::RwLock<Vec<Symbol>>,
}

impl WatchedStatements {
    fn new(slow: Option<&str>) -> Self {
        Self {
            slow: slow.map(|code| Symbol::try_new(code).expect("종목")),
            seen: std::sync::RwLock::new(Vec::new()),
        }
    }

    fn read_symbols(&self) -> usize {
        let mut seen = self.seen.read().expect("기록").clone();
        seen.sort_by(|left, right| left.as_str().cmp(right.as_str()));
        seen.dedup();
        seen.len()
    }
}

impl Fundamentals for WatchedStatements {
    fn statements(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> impl Future<Output = Result<DataAvailability<Vec<FinancialStatement>>, InformationError>> + Send
    {
        self.seen.write().expect("기록").push(symbol.clone());
        let pause = self.slow.as_ref().filter(|slow| *slow == symbol).cloned();
        let reply = ConsolidatedStatements.statements(symbol, period_end);
        async move {
            if pause.is_some() {
                tokio::task::yield_now().await;
            }
            reply.await
        }
    }

    fn share_count(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> impl Future<Output = Result<DataAvailability<FinancialFact>, InformationError>> + Send
    {
        ConsolidatedStatements.share_count(symbol, period_end)
    }
}

struct Gathered {
    candle_reads: usize,
    statement_reads: usize,
    rows: Vec<UiComparisonDataProbe>,
}

fn gathered_after(
    replies: Vec<Result<Vec<Candle>, application::PortError>>,
    slow: Option<&str>,
) -> Gathered {
    let targets = three_targets();
    let broker = ScriptedBrokerRead::default();
    for reply in replies {
        broker.script_candles().push(reply);
    }
    let statements = WatchedStatements::new(slow);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("런타임");
    let gathered = runtime.block_on(deterministic::gather_comparison(
        &statements,
        &broker,
        &targets,
        deterministic::GatherPlan {
            mode: deterministic::GatherMode::Fresh,
            remembered: &[],
            now: at(NOW_UNIX),
        },
    ));
    let rows =
        deterministic::rows_from_gathered(&InstrumentDirectory::default(), &targets, &gathered);
    Gathered {
        candle_reads: broker.calls().len(),
        statement_reads: statements.read_symbols(),
        rows: rows
            .into_iter()
            .map(|row| UiComparisonDataProbe(row.data))
            .collect(),
    }
}

fn deferred_rows(gathered: &Gathered) -> usize {
    gathered
        .rows
        .iter()
        .filter(|row| **row == UiComparisonDataProbe(super::UiComparisonData::Deferred))
        .count()
}

#[derive(Debug, PartialEq, Eq)]
struct UiComparisonDataProbe(super::UiComparisonData);

#[test]
fn network_or_rate_limit_candle_failures_on_two_candidates_in_a_row_defer_the_rest_unread() {
    for cause in [
        application::UnavailableCause::Network,
        application::UnavailableCause::RateLimited,
    ] {
        let gathered = gathered_after(
            vec![
                Err(candle_outage(cause)),
                Err(candle_outage(cause)),
                Ok(daily_candles("005930")),
            ],
            None,
        );
        assert_eq!(gathered.candle_reads, 2, "{cause:?}");
        assert_eq!(gathered.statement_reads, 2, "{cause:?}");
        assert_eq!(deferred_rows(&gathered), 3, "{cause:?}");
    }
}

#[test]
fn a_candidate_already_reading_statements_when_the_round_stops_skips_its_candles() {
    let cause = application::UnavailableCause::Network;
    let gathered = gathered_after(
        vec![
            Err(candle_outage(cause)),
            Err(candle_outage(cause)),
            Ok(daily_candles("005930")),
        ],
        Some("035420"),
    );
    assert_eq!(gathered.statement_reads, 3);
    assert_eq!(gathered.candle_reads, 2);
    assert_eq!(deferred_rows(&gathered), 3);
}

#[test]
fn one_candidate_failing_on_the_network_does_not_hold_back_the_others() {
    for cause in [
        application::UnavailableCause::Network,
        application::UnavailableCause::RateLimited,
    ] {
        let gathered = gathered_after(
            vec![
                Err(candle_outage(cause)),
                Ok(daily_candles("005930")),
                Ok(daily_candles("005930")),
            ],
            None,
        );
        assert_eq!(gathered.candle_reads, 3, "{cause:?}");
        assert_eq!(gathered.statement_reads, 3, "{cause:?}");
        assert_eq!(deferred_rows(&gathered), 1, "{cause:?}");
    }
}

#[test]
fn a_server_error_still_reads_every_comparison_candidate() {
    let cause = application::UnavailableCause::ServerError;
    let gathered = gathered_after(
        vec![
            Err(candle_outage(cause)),
            Err(candle_outage(cause)),
            Err(candle_outage(cause)),
        ],
        None,
    );
    assert_eq!(gathered.candle_reads, 3);
    assert_eq!(gathered.rows.len(), 3);
}
