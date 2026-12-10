use super::{UiComparisonData, UiQuantComparisonRow, deterministic};
use crate::holdings_link::InstrumentDirectory;
use crate::unavailable::Unavailable;
use application::{
    DataAvailability, ExplainedFundamentals, FinancialFact, FinancialLine, FinancialSource,
    FinancialStatement, FinancialUnit, Fundamentals, FundamentalsGap, FundamentalsOutage,
    InformationError, MetricValue, ResetTime,
};
use domain::{
    Amount, AmountInput, CalendarDate, CommonShare, Currency, DisplayInstrumentName, InstrumentId,
    KnownMarket, KoreanMasterDetail, LiquidationTrading, ListingStatus, MasterCode,
    MasterInstrument, MasterInstrumentRow, MasterSecurityType, Nanosecond, NxtTrading,
    OffsetSeconds, QuantPositionRole, QuantSectorBucket, StatementLayout, Symbol, Timestamp,
    TradingSuspension, UnixSeconds, UntrustedText,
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

#[derive(Clone, Copy)]
enum StatementStyle {
    Bank,
    GeneralWithoutRevenue,
}

struct StatementsWithShareCount(StatementStyle);

fn amount(value: &str) -> MetricValue {
    MetricValue::new(Amount::parse(&AmountInput::new(value)).expect("금액"))
}

impl Fundamentals for StatementsWithShareCount {
    fn statements(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> impl Future<Output = Result<DataAvailability<Vec<FinancialStatement>>, InformationError>> + Send
    {
        let labels: &[(&str, &str)] = match self.0 {
            StatementStyle::Bank => &[
                ("BS: 자산총계", "700000"),
                ("BS: 자본총계", "60000"),
                ("BS: 예수부채", "500000"),
                ("IS: 순이자이익", "12000"),
                ("IS: 당기순이익", "5000"),
            ],
            StatementStyle::GeneralWithoutRevenue => &[
                ("BS: 자산총계", "700000"),
                ("BS: 자본총계", "60000"),
                ("IS: 당기순이익", "5000"),
            ],
        };
        let lines = labels
            .iter()
            .map(|(label, value)| {
                FinancialLine::new(
                    UntrustedText::try_new(label).expect("계정"),
                    FinancialFact::new(
                        amount(value),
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
            amount("5000000"),
            FinancialUnit::Count,
            period_end,
            FinancialSource::Dart,
        ))))
    }
}

fn gap_for(code: &str, name: &str, style: StatementStyle) -> UiComparisonData {
    let directory = InstrumentDirectory::default();
    directory.replace(&[kr_master(code, name)]);
    let entry = directory
        .entry(&Symbol::try_new(code).expect("종목"))
        .expect("항목");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("런타임");
    let gathered = runtime.block_on(deterministic::gather_target_parts(
        &StatementsWithShareCount(style),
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
fn a_bank_layout_without_general_core_accounts_says_financial_format_even_with_a_share_count() {
    assert_eq!(
        gap_for("105560", "KB금융", StatementStyle::Bank),
        UiComparisonData::FinancialFormat
    );
    assert_eq!(
        gap_for("323410", "카카오뱅크", StatementStyle::Bank),
        UiComparisonData::FinancialFormat
    );
}

#[test]
fn a_bank_layout_is_recognised_even_when_the_name_has_no_financial_word() {
    assert_eq!(
        gap_for("999990", "가나다홀딩스", StatementStyle::Bank),
        UiComparisonData::FinancialFormat
    );
}

#[test]
fn a_general_company_missing_core_accounts_reports_unreadable_statements_not_no_financials() {
    assert_eq!(
        gap_for("005930", "삼성전자", StatementStyle::GeneralWithoutRevenue),
        UiComparisonData::UnreadableStatements
    );
}

#[test]
fn an_insurer_or_card_issuer_named_without_the_old_keywords_reports_the_financial_format() {
    for name in [
        "삼성생명",
        "한화생명",
        "삼성화재",
        "현대해상",
        "DB손해보험",
        "카카오뱅크",
        "삼성카드",
        "뱅크오브아메리카",
        "리전스 파이낸셜",
        "피프스서드 뱅코프",
        "프로그레시브 인슈어런스",
        "캐피털원 파이낸셜",
    ] {
        assert!(
            deterministic::is_financial_issuer(name, StatementLayout::General),
            "{name}"
        );
        assert_eq!(
            deterministic::missing_fundamentals_gap(
                FundamentalsGap::CoreAccountsMissing(StatementLayout::General),
                name
            ),
            UiComparisonData::FinancialFormat,
            "{name}"
        );
    }
}

#[test]
fn life_science_and_ordinary_names_are_not_mistaken_for_financial_issuers() {
    for name in ["LG생명과학", "삼성전자", "SK하이닉스", "애플", "엔비디아"] {
        assert!(
            !deterministic::is_financial_issuer(name, StatementLayout::General),
            "{name}"
        );
        assert_eq!(
            deterministic::missing_fundamentals_gap(
                FundamentalsGap::CoreAccountsMissing(StatementLayout::General),
                name
            ),
            UiComparisonData::UnreadableStatements,
            "{name}"
        );
    }
}

#[test]
fn the_scoring_sector_ignores_the_widened_financial_keywords() {
    for (name, sector) in [
        ("삼성카드", QuantSectorBucket::InformationTech),
        ("현대해상", QuantSectorBucket::InformationTech),
        ("한화생명", QuantSectorBucket::InformationTech),
        ("카카오뱅크", QuantSectorBucket::InformationTech),
        ("KB금융", QuantSectorBucket::Financials),
        ("삼성화재해상보험", QuantSectorBucket::Financials),
        ("맥쿼리인프라리츠", QuantSectorBucket::EquityReit),
        ("한국전력", QuantSectorBucket::Utilities),
    ] {
        assert_eq!(deterministic::infer_quant_sector(name), sector, "{name}");
    }
}

#[test]
fn each_missing_fundamentals_gap_keeps_its_own_reason() {
    assert_eq!(
        deterministic::missing_fundamentals_gap(FundamentalsGap::NoStatements, "KB금융"),
        UiComparisonData::NoFinancials
    );
    assert_eq!(
        deterministic::missing_fundamentals_gap(FundamentalsGap::CurrencyMismatch, "KB금융"),
        UiComparisonData::NoFinancials
    );
    assert_eq!(
        deterministic::missing_fundamentals_gap(FundamentalsGap::NoShareCount, "KB금융"),
        UiComparisonData::NoShareCount
    );
    assert_eq!(
        deterministic::missing_fundamentals_gap(
            FundamentalsGap::CoreAccountsMissing(StatementLayout::Financial),
            "가나다홀딩스"
        ),
        UiComparisonData::FinancialFormat
    );
}

#[test]
fn a_transient_fundamentals_outage_waits_while_a_persistent_one_fails() {
    let transient = deterministic::unwrap_explained_for_market(
        ExplainedFundamentals::Unavailable(FundamentalsOutage::Transient),
        KnownMarket::Kr,
        "KB금융",
    );
    assert_eq!(transient.err(), Some(UiComparisonData::Deferred));
    let persistent = deterministic::unwrap_explained_for_market(
        ExplainedFundamentals::Unavailable(FundamentalsOutage::Persistent),
        KnownMarket::Kr,
        "KB금융",
    );
    assert_eq!(persistent.err(), Some(UiComparisonData::FetchFailed));
    let missing_contact = deterministic::unwrap_explained_for_market(
        ExplainedFundamentals::NotConfigured,
        KnownMarket::Us,
        "Apple",
    );
    assert_eq!(
        missing_contact.err(),
        Some(UiComparisonData::SecContactMissing)
    );
}

struct RateLimitedStatements;

impl Fundamentals for RateLimitedStatements {
    fn statements(
        &self,
        _symbol: &Symbol,
        _period_end: CalendarDate,
    ) -> impl Future<Output = Result<DataAvailability<Vec<FinancialStatement>>, InformationError>> + Send
    {
        std::future::ready(Err(InformationError::Unavailable(ResetTime::NotProvided)))
    }

    fn share_count(
        &self,
        _symbol: &Symbol,
        _period_end: CalendarDate,
    ) -> impl Future<Output = Result<DataAvailability<FinancialFact>, InformationError>> + Send
    {
        std::future::ready(Err(InformationError::Unavailable(ResetTime::NotProvided)))
    }
}

#[test]
fn a_rate_limited_dart_read_defers_the_row_instead_of_hardening_into_a_fetch_failure() {
    let directory = InstrumentDirectory::default();
    directory.replace(&[kr_master("105560", "KB금융")]);
    let entry = directory
        .entry(&Symbol::try_new("105560").expect("종목"))
        .expect("항목");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("런타임");
    let gathered = runtime.block_on(deterministic::gather_target_parts(
        &RateLimitedStatements,
        &Unavailable,
        &entry,
        QuantPositionRole::Candidate,
        at(1_796_000_000),
    ));
    assert_eq!(gathered.err(), Some(UiComparisonData::Deferred));
}

#[test]
fn each_new_comparison_reason_reaches_the_screen_under_its_own_name() {
    for (data, wire_name) in [
        (UiComparisonData::FinancialFormat, "financialFormat"),
        (
            UiComparisonData::UnreadableStatements,
            "unreadableStatements",
        ),
        (UiComparisonData::NoShareCount, "noShareCount"),
        (UiComparisonData::NotCommonShare, "notCommonShare"),
    ] {
        let row = UiQuantComparisonRow {
            symbol: String::from("105560"),
            display_name: String::from("KB금융"),
            role: super::UiQuantRole::Candidate,
            detail: super::ResearchDetail::Available,
            data,
            scores: None,
        };
        let wire = serde_json::to_value(&row).expect("json");
        assert_eq!(
            wire.get("data").and_then(serde_json::Value::as_str),
            Some(wire_name)
        );
    }
}
