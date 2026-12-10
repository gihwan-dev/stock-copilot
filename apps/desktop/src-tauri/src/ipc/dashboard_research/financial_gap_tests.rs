use super::{UiComparisonData, UiQuantComparisonRow, deterministic};
use crate::holdings_link::InstrumentDirectory;
use crate::unavailable::Unavailable;
use application::{
    DataAvailability, FinancialFact, FinancialLine, FinancialSource, FinancialStatement,
    FinancialUnit, Fundamentals, InformationError, MetricValue,
};
use domain::{
    Amount, AmountInput, CalendarDate, CommonShare, Currency, DisplayInstrumentName, InstrumentId,
    KoreanMasterDetail, LiquidationTrading, ListingStatus, MasterCode, MasterInstrument,
    MasterInstrumentRow, MasterSecurityType, Nanosecond, NxtTrading, OffsetSeconds,
    QuantPositionRole, QuantSectorBucket, Symbol, Timestamp, TradingSuspension, UnixSeconds,
    UntrustedText,
};

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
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
        observed_at: at(1_796_000_000),
    })
    .expect("국내 마스터")
}

struct BankStyleStatements;

impl Fundamentals for BankStyleStatements {
    fn statements(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> impl Future<Output = Result<DataAvailability<Vec<FinancialStatement>>, InformationError>> + Send
    {
        let lines = [
            ("BS: 자산총계", "700000"),
            ("BS: 자본총계", "60000"),
            ("IS: 순이자이익", "12000"),
            ("IS: 당기순이익", "5000"),
        ]
        .into_iter()
        .map(|(label, value)| {
            FinancialLine::new(
                UntrustedText::try_new(label).expect("계정"),
                FinancialFact::new(
                    MetricValue::new(Amount::parse(&AmountInput::new(value)).expect("금액")),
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
        _period_end: CalendarDate,
    ) -> impl Future<Output = Result<DataAvailability<FinancialFact>, InformationError>> + Send
    {
        std::future::ready(Ok(DataAvailability::NoData))
    }
}

fn gap_for(code: &str, name: &str) -> UiComparisonData {
    let directory = InstrumentDirectory::default();
    directory.replace(&[kr_master(code, name)]);
    let entry = directory
        .entry(&Symbol::try_new(code).expect("종목"))
        .expect("항목");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("런타임");
    let gathered = runtime.block_on(deterministic::gather_target_parts(
        &BankStyleStatements,
        &Unavailable,
        &entry,
        QuantPositionRole::Candidate,
        at(1_796_000_000),
    ));
    match gathered {
        Ok(_scored) => UiComparisonData::Scored,
        Err(gap) => gap,
    }
}

#[test]
fn a_financial_company_whose_statements_do_not_fit_the_general_layout_says_so() {
    assert_eq!(
        gap_for("105560", "KB금융"),
        UiComparisonData::FinancialFormat
    );
}

#[test]
fn a_non_financial_company_with_the_same_gap_still_reports_no_financials() {
    assert_eq!(
        gap_for("005930", "삼성전자"),
        UiComparisonData::NoFinancials
    );
}

#[test]
fn only_a_missing_financials_gap_is_relabelled_for_financial_companies() {
    for kept in [
        UiComparisonData::KeyMissing,
        UiComparisonData::FetchFailed,
        UiComparisonData::Deferred,
        UiComparisonData::ShortHistory,
    ] {
        assert_eq!(
            deterministic::gap_for_sector(kept, QuantSectorBucket::Financials),
            kept
        );
    }
    assert_eq!(
        deterministic::gap_for_sector(
            UiComparisonData::NoFinancials,
            QuantSectorBucket::InformationTech
        ),
        UiComparisonData::NoFinancials
    );
}

#[test]
fn the_financial_format_reason_reaches_the_screen_under_its_own_name() {
    let row = UiQuantComparisonRow {
        symbol: String::from("105560"),
        display_name: String::from("KB금융"),
        role: super::UiQuantRole::Candidate,
        detail: super::ResearchDetail::Available,
        data: UiComparisonData::FinancialFormat,
        scores: None,
    };
    let wire = serde_json::to_value(&row).expect("json");
    assert_eq!(
        wire.get("data").and_then(serde_json::Value::as_str),
        Some("financialFormat")
    );
}
