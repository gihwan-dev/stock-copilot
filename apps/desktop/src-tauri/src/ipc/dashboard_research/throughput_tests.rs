use super::{
    Cached, ResearchDetail, ResearchSection, ResearchStatus, UiComparisonData,
    UiQuantComparisonRow, UiQuantRole, already_discovered_today, current_section, deterministic,
};
use crate::holdings_link::InstrumentDirectory;
use domain::{
    CommonShare, Currency, DisplayInstrumentName, InstrumentId, KoreanMasterDetail,
    LiquidationTrading, ListingStatus, MasterCode, MasterInstrument, MasterInstrumentRow,
    MasterSecurityType, Nanosecond, NxtTrading, OffsetSeconds, QuantPositionRole, Symbol,
    Timestamp, TradingSuspension, UnixSeconds,
};

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn kr_master(
    code: &str,
    name: &str,
    security_type: &str,
    common_share: CommonShare,
) -> MasterInstrument {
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
        common_share,
        korean_detail: Some(KoreanMasterDetail {
            liquidation: LiquidationTrading::Regular,
            krx: TradingSuspension::Clear,
            nxt: NxtTrading::Unsupported,
        }),
        observed_at: at(1_796_000_000),
    })
    .expect("국내 마스터")
}

fn us_master(code: &str, name: &str) -> MasterInstrument {
    MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new("NASDAQ").expect("시장"),
        symbol: Symbol::try_new(code).expect("종목"),
        instrument_id: InstrumentId::try_new(&format!("us-{code}")).expect("식별자"),
        name: DisplayInstrumentName::try_new(name).expect("이름"),
        security_type: MasterSecurityType::from_code(
            MasterCode::try_new("STOCK").expect("증권유형"),
        ),
        currency: Currency::Usd,
        listing_status: ListingStatus::Active,
        common_share: CommonShare::Common,
        korean_detail: None,
        observed_at: at(1_796_000_000),
    })
    .expect("미국 마스터")
}

#[test]
fn comparison_targets_filter_out_etfs_and_us_stocks_and_prioritize_candidates_first() {
    let directory = InstrumentDirectory::default();
    directory.replace(&[
        kr_master("005930", "삼성전자", "STOCK", CommonShare::Common),
        kr_master("005935", "삼성전자우", "STOCK", CommonShare::Other),
        kr_master("360750", "TIGER 미국S&P500", "ETF", CommonShare::Common),
        us_master("NVDA", "NVIDIA"),
        kr_master("000660", "SK하이닉스", "STOCK", CommonShare::Common),
        kr_master("069500", "KODEX 200", "ETF", CommonShare::Common),
        us_master("AAPL", "Apple"),
    ]);
    let held = vec![
        Symbol::try_new("360750").expect("ETF"),
        Symbol::try_new("NVDA").expect("미국주"),
        Symbol::try_new("005930").expect("보통주"),
        Symbol::try_new("005935").expect("우선주"),
    ];
    let pool = vec![
        Symbol::try_new("069500").expect("후보 ETF"),
        Symbol::try_new("AAPL").expect("후보 미국주"),
        Symbol::try_new("000660").expect("후보 국내주"),
    ];

    let targets = deterministic::select_comparison_targets(&directory, &held, &pool);
    let summary: Vec<(String, QuantPositionRole)> = targets
        .iter()
        .map(|(entry, role)| (entry.master.row().symbol.as_str().to_owned(), *role))
        .collect();
    assert_eq!(
        summary,
        vec![
            (String::from("000660"), QuantPositionRole::Candidate),
            (String::from("005930"), QuantPositionRole::Held),
            (String::from("005935"), QuantPositionRole::Held),
        ]
    );
}

fn comparison_row(symbol: &str, data: UiComparisonData) -> UiQuantComparisonRow {
    UiQuantComparisonRow {
        symbol: symbol.to_owned(),
        display_name: symbol.to_owned(),
        role: UiQuantRole::Candidate,
        detail: ResearchDetail::Available,
        data,
        scores: None,
    }
}

#[test]
fn deferred_comparison_rows_shorten_ready_cache_ttl_to_sixty_seconds() {
    let mut deferred_section = ResearchSection::status(ResearchStatus::Ready);
    deferred_section
        .comparison_rows
        .push(comparison_row("000660", UiComparisonData::Deferred));
    let deferred_doc = serde_json::to_string(&Cached {
        scope: String::from("scope-a"),
        at: 1_000,
        section: deferred_section,
    })
    .expect("직렬화");
    assert!(current_section(Some(&deferred_doc), "scope-a", at(1_059)).is_some());
    assert!(current_section(Some(&deferred_doc), "scope-a", at(1_060)).is_none());
    assert!(already_discovered_today(
        Some(&deferred_doc),
        "scope-a",
        at(1_059)
    ));
    assert!(!already_discovered_today(
        Some(&deferred_doc),
        "scope-a",
        at(1_060)
    ));

    let mut settled_section = ResearchSection::status(ResearchStatus::Ready);
    settled_section
        .comparison_rows
        .push(comparison_row("000660", UiComparisonData::NoFinancials));
    let settled_doc = serde_json::to_string(&Cached {
        scope: String::from("scope-a"),
        at: 1_000,
        section: settled_section,
    })
    .expect("직렬화");
    assert!(current_section(Some(&settled_doc), "scope-a", at(1_060)).is_some());
    assert!(current_section(Some(&settled_doc), "scope-a", at(22_599)).is_some());
    assert!(current_section(Some(&settled_doc), "scope-a", at(22_600)).is_none());
    assert!(already_discovered_today(
        Some(&settled_doc),
        "scope-a",
        at(22_600)
    ));
}
