use std::time::Duration;

use super::{
    UiCandidateMarket, UiComparisonData, UiQuantRole, UiRecommendationGrade, deterministic,
};
use crate::holdings_link::InstrumentDirectory;
use crate::unavailable::Unavailable;
use application::{
    DataAvailability, FinancialFact, FinancialLine, FinancialSource, FinancialStatement,
    FinancialUnit, Fundamentals, FundamentalsReading, InformationError, MetricValue,
};
use domain::{
    Amount, AmountInput, CalendarDate, CommonShare, ConsecutiveOperatingLoss, Currency,
    DisplayInstrumentName, InstrumentId, KnownMarket, KoreanMasterDetail, LiquidationTrading,
    ListingStatus, MarketWarningState, MasterCode, MasterInstrument, MasterInstrumentRow,
    MasterSecurityType, Nanosecond, NxtTrading, OffsetSeconds, QuantPositionRole,
    QuantSectorBucket, QuantStockInput, SecurityEligibility, SettledBarCount, Symbol, Timestamp,
    TradingSuspension, TrendHealth, UnixSeconds, UntrustedText,
};

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn amt(raw: &str) -> Amount {
    Amount::parse(&AmountInput::new(raw)).expect("금액")
}

fn kr_master(code: &str, name: &str, security_type: &str) -> MasterInstrument {
    MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new("KOSPI").expect("시장"),
        symbol: Symbol::try_new(code).expect("종목"),
        instrument_id: InstrumentId::try_new(&format!("kr-{code}")).expect("식별자"),
        name: DisplayInstrumentName::try_new(name).expect("이름"),
        security_type: MasterSecurityType::from_code(
            MasterCode::try_new(security_type).expect("증권유형"),
        ),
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

fn us_master(code: &str, name: &str, security_type: &str) -> MasterInstrument {
    MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new("NASDAQ").expect("시장"),
        symbol: Symbol::try_new(code).expect("종목"),
        instrument_id: InstrumentId::try_new(&format!("us-{code}")).expect("식별자"),
        name: DisplayInstrumentName::try_new(name).expect("이름"),
        security_type: MasterSecurityType::from_code(
            MasterCode::try_new(security_type).expect("증권유형"),
        ),
        currency: Currency::Usd,
        listing_status: ListingStatus::Active,
        common_share: CommonShare::Common,
        korean_detail: None,
        observed_at: at(1_796_000_000),
    })
    .expect("미국 마스터")
}

fn sample_quant_input(
    symbol: &str,
    market: KnownMarket,
    role: QuantPositionRole,
    ebit_mult: i64,
) -> QuantStockInput {
    let (scale, price, cap, turnover) = match market {
        KnownMarket::Kr => (1_000_000_000_i64, "50000", "2000000000000", "20000000000"),
        KnownMarket::Us => (1_000_000_i64, "150", "100000000000", "500000000"),
    };
    let rev = (500_i64.saturating_add(ebit_mult.saturating_mul(60))).saturating_mul(scale);
    let ebit = (80_i64.saturating_add(ebit_mult.saturating_mul(25))).saturating_mul(scale);
    let net = (65_i64.saturating_add(ebit_mult.saturating_mul(20))).saturating_mul(scale);
    let ocf = (90_i64.saturating_add(ebit_mult.saturating_mul(25))).saturating_mul(scale);
    let fcf = (60_i64.saturating_add(ebit_mult.saturating_mul(20))).saturating_mul(scale);
    QuantStockInput {
        symbol: Symbol::try_new(symbol).expect("심볼"),
        market,
        role,
        sector: QuantSectorBucket::InformationTech,
        eligibility: SecurityEligibility::CommonOrReit,
        warning: MarketWarningState::Clear,
        settled_bars: SettledBarCount::new(260),
        close_price: amt(price),
        market_cap: amt(cap),
        listed_shares: amt("100000000"),
        average_turnover_20d: amt(turnover),
        total_assets_curr: amt(&(800_i64.saturating_mul(scale)).to_string()),
        total_assets_prev: amt(&(750_i64.saturating_mul(scale)).to_string()),
        total_debt: amt(&(100_i64.saturating_mul(scale)).to_string()),
        cash_and_short_inv: amt(&(200_i64.saturating_mul(scale)).to_string()),
        equity: amt(&(550_i64.saturating_mul(scale)).to_string()),
        treasury_stock_abs: None,
        three_year_buyback_and_div: None,
        revenue_ttm: amt(&rev.to_string()),
        revenue_prev_fy: amt(&(480_i64.saturating_mul(scale)).to_string()),
        ebit_ttm: amt(&ebit.to_string()),
        ebit_prev_fy: amt(&(75_i64.saturating_mul(scale)).to_string()),
        net_income_ttm: amt(&net.to_string()),
        ocf_ttm: amt(&ocf.to_string()),
        fcf_ttm: amt(&fcf.to_string()),
        recent_quarter_growth: None,
        consecutive_loss: ConsecutiveOperatingLoss::Clear,
        share_growth_1y_pct: None,
        return_20d_pct: amt("6"),
        momentum_risk_adj: amt(&format!(
            "0.{}",
            50_i64.saturating_add(ebit_mult.saturating_mul(10)).max(10)
        )),
        near_52w_high_ratio: amt("0.92"),
        volume_flow_20d: amt("0.20"),
        trend: TrendHealth::Intact,
        kr_flow: None,
    }
}

#[test]
fn multi_market_targets_include_us_stocks_and_exclude_etfs() {
    let directory = InstrumentDirectory::default();
    directory.replace(&[
        kr_master("005930", "삼성전자", "STOCK"),
        kr_master("069500", "KODEX 200", "ETF"),
        us_master("NVDA", "NVIDIA", "STOCK"),
        us_master("TSM", "TSMC", "DEPOSITARY_RECEIPT"),
        us_master("QQQ", "Invesco QQQ", "FOREIGN_ETF"),
    ]);
    let held = vec![
        Symbol::try_new("005930").expect("KR"),
        Symbol::try_new("QQQ").expect("ETF"),
    ];
    let pool = vec![
        Symbol::try_new("069500").expect("KR ETF"),
        Symbol::try_new("NVDA").expect("US"),
        Symbol::try_new("TSM").expect("ADR"),
    ];
    let targets = deterministic::select_multi_market_comparison_targets(&directory, &held, &pool);
    let syms: Vec<&str> = targets
        .iter()
        .map(|(entry, _)| entry.master.row().symbol.as_str())
        .collect();
    assert_eq!(syms, vec!["NVDA", "TSM", "005930"]);
}

#[test]
fn market_gap_reports_sec_contact_missing_for_us_and_key_missing_for_kr() {
    assert_eq!(
        deterministic::fundamentals_gap_for_market(
            &FundamentalsReading::NotConfigured,
            KnownMarket::Us,
        ),
        Some(UiComparisonData::SecContactMissing)
    );
    assert_eq!(
        deterministic::fundamentals_gap_for_market(
            &FundamentalsReading::NotConfigured,
            KnownMarket::Kr,
        ),
        Some(UiComparisonData::KeyMissing)
    );
}

#[test]
fn concurrent_gather_completes_fast_tasks_while_slow_task_defers() {
    type BoxedTask = std::pin::Pin<Box<dyn Future<Output = Result<u8, UiComparisonData>>>>;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("런타임");
    let tasks: Vec<BoxedTask> = vec![
        Box::pin(async {
            tokio::time::sleep(Duration::from_secs(30)).await;
            Ok(1_u8)
        }),
        Box::pin(async {
            tokio::time::sleep(Duration::from_millis(10)).await;
            Ok(2_u8)
        }),
        Box::pin(async { Err(UiComparisonData::SecContactMissing) }),
    ];
    let results = rt.block_on(deterministic::gather_concurrent_within(
        tasks,
        Duration::from_millis(150),
        4_usize,
    ));
    assert_eq!(
        results,
        vec![
            Err(UiComparisonData::Deferred),
            Ok(2_u8),
            Err(UiComparisonData::SecContactMissing),
        ]
    );
}

#[test]
fn comparison_rows_score_markets_separately_serialize_market_and_compute_vs_weakest_holding() {
    let directory = InstrumentDirectory::default();
    directory.replace(&[
        kr_master("005930", "삼성전자", "STOCK"),
        kr_master("000660", "SK하이닉스", "STOCK"),
        us_master("NVDA", "NVIDIA", "STOCK"),
        us_master("AAPL", "Apple", "STOCK"),
    ]);
    let inputs = vec![
        (
            sample_quant_input("005930", KnownMarket::Kr, QuantPositionRole::Held, 0),
            String::from("2025"),
        ),
        (
            sample_quant_input("000660", KnownMarket::Kr, QuantPositionRole::Candidate, 3),
            String::from("2025"),
        ),
        (
            sample_quant_input("NVDA", KnownMarket::Us, QuantPositionRole::Candidate, 4),
            String::from("2025"),
        ),
        (
            sample_quant_input("AAPL", KnownMarket::Us, QuantPositionRole::Candidate, 1),
            String::from("2025"),
        ),
    ];
    let rows = deterministic::comparison_rows(&directory, &inputs, Vec::new());
    assert_eq!(rows.len(), 4_usize);
    let samsung = rows
        .iter()
        .find(|row| row.symbol == "005930")
        .expect("005930 row");
    assert_eq!(samsung.role, UiQuantRole::Held);
    assert_eq!(
        samsung
            .scores
            .as_ref()
            .expect("005930 scores")
            .vs_weakest_holding,
        None
    );
    let nvda = rows
        .iter()
        .find(|row| row.symbol == "NVDA")
        .expect("NVDA row");
    assert_eq!(nvda.role, UiQuantRole::Candidate);
    let nvda_scores = nvda.scores.as_ref().expect("NVDA scores");
    assert!(nvda_scores.vs_weakest_holding.is_some());
    let positive_or_strong = nvda_scores.grade == UiRecommendationGrade::StrongRecommend
        || nvda_scores.grade == UiRecommendationGrade::PositiveReview;
    assert!(positive_or_strong);
    let wire = serde_json::to_value(nvda).expect("json");
    assert_eq!(
        wire.get("market").and_then(serde_json::Value::as_str),
        Some("us")
    );
    assert_eq!(UiCandidateMarket::infer("NVDA"), UiCandidateMarket::Us);
    assert_eq!(UiCandidateMarket::infer("005930"), UiCandidateMarket::Kr);
}

struct FixedCurrencyFundamentals(Currency);

impl Fundamentals for FixedCurrencyFundamentals {
    fn statements(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> impl Future<Output = Result<DataAvailability<Vec<FinancialStatement>>, InformationError>> + Send
    {
        let lines = [
            ("BS: 자산총계", "900"),
            ("BS: 자본총계", "500"),
            ("BS: 현금및현금성자산", "100"),
            ("IS: 매출액", "1000"),
            ("IS: 영업이익", "120"),
            ("IS: 당기순이익", "90"),
            ("CF: 영업활동현금흐름", "150"),
        ]
        .into_iter()
        .map(|(label, value)| {
            FinancialLine::new(
                UntrustedText::try_new(label).expect("계정"),
                FinancialFact::new(
                    MetricValue::new(amt(value)),
                    FinancialUnit::Currency(self.0),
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
            MetricValue::new(amt("1000")),
            FinancialUnit::Count,
            period_end,
            FinancialSource::Dart,
        ))))
    }
}

#[test]
fn gather_target_parts_rejects_currency_mismatched_with_market() {
    let directory = InstrumentDirectory::default();
    directory.replace(&[
        kr_master("005930", "삼성전자", "STOCK"),
        us_master("NVDA", "NVIDIA", "STOCK"),
    ]);
    let kr_entry = directory
        .entry(&Symbol::try_new("005930").expect("KR"))
        .expect("KR entry");
    let us_entry = directory
        .entry(&Symbol::try_new("NVDA").expect("US"))
        .expect("US entry");
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("런타임");
    let broker = Unavailable;
    let kr_with_usd = rt.block_on(deterministic::gather_target_parts(
        &FixedCurrencyFundamentals(Currency::Usd),
        &broker,
        &kr_entry,
        QuantPositionRole::Candidate,
        at(1_796_000_000),
    ));
    assert_eq!(kr_with_usd.err(), Some(UiComparisonData::NoFinancials));
    let us_with_krw = rt.block_on(deterministic::gather_target_parts(
        &FixedCurrencyFundamentals(Currency::Krw),
        &broker,
        &us_entry,
        QuantPositionRole::Candidate,
        at(1_796_000_000),
    ));
    assert_eq!(us_with_krw.err(), Some(UiComparisonData::NoFinancials));
}
