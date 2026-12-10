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
    PriceAdjustment, QuantPositionRole, QuantSectorBucket, QuantStockInput, Quantity, Symbol,
    Timestamp, TradingSuspension, UnixSeconds, UntrustedText,
};
use testkit_ports::scripted::ScriptedBrokerRead;

const NOW_UNIX: i64 = 1_796_000_000;

const BANK_HOLDING_FORMAT: [(&str, &str); 9] = [
    ("BS@ifrs-full_Assets: 자산총계", "786013485000000"),
    ("BS@ifrs-full_Equity: 자본총계", "60372324000000"),
    (
        "BS@ifrs-full_EquityAttributableToOwnersOfParent: 지배기업 소유주지분",
        "57959272000000",
    ),
    (
        "BS@ifrs-full_DepositsFromCustomers: 예수부채",
        "447648971000000",
    ),
    (
        "CIS@ifrs-full_InterestRevenueExpense: 순이자손익",
        "11400000000000",
    ),
    (
        "CIS@ifrs-full_ProfitLossFromOperatingActivities: 영업이익",
        "7023357000000",
    ),
    ("CIS@ifrs-full_ProfitLoss: 당기순이익", "5084519000000"),
    (
        "CIS@ifrs-full_ProfitLossAttributableToOwnersOfParent: 지배기업 소유주지분",
        "4971561000000",
    ),
    (
        "CF@ifrs-full_CashFlowsFromUsedInOperatingActivities: 영업활동으로 인한 현금흐름",
        "-9000000000000",
    ),
];

const PLATFORM_FORMAT: [(&str, &str); 8] = [
    ("BS@ifrs-full_Assets: 자산총계", "27783524545811"),
    ("BS@ifrs-full_Equity: 자본총계", "11276217552488"),
    (
        "BS@ifrs-full_CurrentDepositsFromCustomers: 예수부채",
        "3000000000000",
    ),
    ("CIS@ifrs-full_Revenue: 매출액", "8099147815086"),
    ("CIS@ifrs-full_InsuranceRevenue: 보험수익", "40000000000"),
    ("CIS@dart_OperatingIncomeLoss: 영업이익", "732036535379"),
    ("CIS@ifrs-full_ProfitLoss: 당기순이익", "517959587282"),
    (
        "CF@ifrs-full_CashFlowsFromUsedInOperatingActivities: 영업활동현금흐름",
        "1404762595727",
    ),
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

struct Statements(&'static [(&'static str, &'static str)]);

impl Fundamentals for Statements {
    fn statements(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> impl Future<Output = Result<DataAvailability<Vec<FinancialStatement>>, InformationError>> + Send
    {
        let lines = self
            .0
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
            MetricValue::new(amount("477157399")),
            FinancialUnit::Count,
            period_end,
            FinancialSource::Dart,
        ))))
    }
}

fn scored_input(statements: &Statements, code: &str, name: &str) -> QuantStockInput {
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
            statements,
            &broker,
            &entry,
            QuantPositionRole::Candidate,
            at(NOW_UNIX),
        ))
        .expect("정상 채점 입력")
        .input
}

#[test]
fn a_financial_statement_format_scores_as_financials_whatever_the_name_says() {
    for (code, name) in [
        ("055550", "신한지주"),
        ("029780", "삼성카드"),
        ("000810", "삼성화재해상보험"),
        ("900010", "한빛홀딩스"),
    ] {
        let input = scored_input(&Statements(&BANK_HOLDING_FORMAT), code, name);
        assert_eq!(
            input.sector,
            QuantSectorBucket::FinancialsByStatement,
            "{name}"
        );
        assert_eq!(input.net_income_ttm, amount("4971561000000"), "{name}");
        assert_eq!(input.ebit_ttm, amount("7023357000000"), "{name}");
        assert_eq!(input.equity, amount("57959272000000"), "{name}");
        assert_eq!(input.revenue_ttm, amount("0"), "{name}");
        assert_eq!(input.ocf_ttm, amount("0"), "{name}");
        assert_eq!(input.total_debt, amount("0"), "{name}");
    }
}

#[test]
fn a_general_format_never_turns_financial_from_the_wider_name_keywords() {
    for (code, name) in [("035720", "카카오"), ("029780", "삼성카드")] {
        let input = scored_input(&Statements(&PLATFORM_FORMAT), code, name);
        assert_eq!(input.sector, QuantSectorBucket::InformationTech, "{name}");
        assert_eq!(input.revenue_ttm, amount("8099147815086"), "{name}");
    }
}

#[test]
fn a_general_format_named_financial_keeps_the_previous_scoring_bucket() {
    let named_financial = scored_input(&Statements(&PLATFORM_FORMAT), "105560", "KB금융");
    assert_eq!(named_financial.sector, QuantSectorBucket::Financials);
    assert_ne!(
        named_financial.sector,
        QuantSectorBucket::FinancialsByStatement
    );
    assert_eq!(named_financial.revenue_ttm, amount("8099147815086"));
    assert_eq!(named_financial.ocf_ttm, amount("1404762595727"));
}
