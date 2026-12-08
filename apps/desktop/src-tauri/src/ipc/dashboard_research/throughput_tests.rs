use super::{
    BackfillClaim, Cached, DeferredBackfillTarget, DeferredBackfillTracker, ResearchDetail,
    ResearchEntry, ResearchSection, ResearchSource, ResearchStatus, UiComparisonData,
    UiQuantComparisonRow, UiQuantRole, already_discovered_today, backfill_deferred_with_store,
    current_section, deterministic, history, inputs,
};
use crate::holdings_link::InstrumentDirectory;
use crate::ports::Ports;
use crate::tests::support::{TestPorts, ports};
use application::{
    DashboardCache, DashboardCacheDocument, DashboardCacheKey, DataAvailability, FinancialFact,
    FinancialStatement, Fundamentals, InformationError, SystemPortError, WriteCompleted,
};
use domain::{
    CalendarDate, CommonShare, Currency, DisplayInstrumentName, InstrumentId, KoreanMasterDetail,
    LiquidationTrading, ListingStatus, MasterCode, MasterInstrument, MasterInstrumentRow,
    MasterSecurityType, Nanosecond, NxtTrading, OffsetSeconds, QuantPositionRole, Symbol,
    Timestamp, TradingSuspension, UnixSeconds,
};
use tauri::Manager;
use tauri::test::{mock_builder, mock_context, noop_assets};
use tokio::sync::Mutex;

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
fn deferred_comparison_rows_keep_six_hour_ttl_and_already_discovered_today() {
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
    assert!(current_section(Some(&deferred_doc), "scope-a", at(1_060)).is_some());
    assert!(current_section(Some(&deferred_doc), "scope-a", at(22_599)).is_some());
    assert!(current_section(Some(&deferred_doc), "scope-a", at(22_600)).is_none());
    assert!(already_discovered_today(
        Some(&deferred_doc),
        "scope-a",
        at(1_060)
    ));
    assert!(already_discovered_today(
        Some(&deferred_doc),
        "scope-a",
        at(22_600)
    ));
}

#[test]
fn deferred_backfill_tracker_enforces_single_flight_interval_and_attempt_cap() {
    let mut tracker = DeferredBackfillTracker::default();
    assert_eq!(
        tracker.try_claim("scope-a", 1_000, 1_059),
        BackfillClaim::Skipped
    );
    assert_eq!(
        tracker.try_claim("scope-a", 1_000, 1_060),
        BackfillClaim::Claimed
    );
    assert_eq!(
        tracker.try_claim("scope-a", 1_000, 1_200),
        BackfillClaim::Skipped
    );
    tracker.finish(1_080);
    assert_eq!(
        tracker.try_claim("scope-a", 1_000, 1_139),
        BackfillClaim::Skipped
    );
    assert_eq!(
        tracker.try_claim("scope-a", 1_000, 1_140),
        BackfillClaim::Claimed
    );
    tracker.finish(1_150);
    assert_eq!(
        tracker.try_claim("scope-a", 1_000, 1_210),
        BackfillClaim::Claimed
    );
    tracker.finish(1_220);
    assert_eq!(
        tracker.try_claim("scope-a", 1_000, 1_500),
        BackfillClaim::Skipped
    );
    assert_eq!(
        tracker.try_claim("scope-a", 2_000, 2_060),
        BackfillClaim::Claimed
    );
}

#[derive(Default)]
struct MemoryCandidateStore {
    payload: Mutex<Option<DashboardCacheDocument>>,
}

impl DashboardCache for MemoryCandidateStore {
    async fn dashboard_section(
        &self,
        key: DashboardCacheKey,
    ) -> Result<Option<DashboardCacheDocument>, SystemPortError> {
        assert_eq!(key, DashboardCacheKey::Candidates);
        Ok(self.payload.lock().await.clone())
    }

    async fn save_dashboard_section(
        &self,
        key: DashboardCacheKey,
        payload: DashboardCacheDocument,
    ) -> Result<WriteCompleted, SystemPortError> {
        assert_eq!(key, DashboardCacheKey::Candidates);
        *self.payload.lock().await = Some(payload);
        Ok(WriteCompleted)
    }
}

fn deferred_fixture_document() -> (String, Vec<history::Shown>, DeferredBackfillTarget) {
    let mut section = ResearchSection::status(ResearchStatus::Ready);
    section.as_of = Some(String::from("2026-12-08T09:00:00+09:00"));
    section.entries.push(ResearchEntry {
        symbol: Some(String::from("000660")),
        body: String::from("기존 AI 요약 본문 [1]"),
        display_name: Some(String::from("SK하이닉스")),
        detail: ResearchDetail::Available,
    });
    section.sources.push(ResearchSource {
        title: String::from("합성 기사"),
        url: Some(String::from("https://example.com/1")),
        observed_at: Some(String::from("2026-12-08T09:00:00+09:00")),
    });
    section
        .comparison_rows
        .push(comparison_row("000660", UiComparisonData::Deferred));
    let shown = vec![history::Shown {
        symbol: String::from("000660"),
        at: 30,
        routes: vec![inputs::Route::Gainers],
    }];
    let cached = Cached {
        scope: String::from("scope-candidates"),
        at: 30,
        section,
    };
    let doc = serde_json::to_string(&history::Stored {
        cached: &cached,
        shown: shown.clone(),
    })
    .expect("저장 문서");
    let target = DeferredBackfillTarget {
        scope: String::from("scope-candidates"),
        at: 30,
        candidate_pool: vec![Symbol::try_new("000660").expect("후보")],
    };
    (doc, shown, target)
}

#[test]
fn deferred_backfill_updates_only_comparison_rows_without_ai_or_shown_consumption() {
    let app = mock_builder()
        .manage(ports())
        .manage(InstrumentDirectory::default())
        .build(mock_context(noop_assets()))
        .expect("시험 앱");
    app.state::<InstrumentDirectory>().replace(&[kr_master(
        "000660",
        "SK하이닉스",
        "STOCK",
        CommonShare::Common,
    )]);
    let store = MemoryCandidateStore::default();
    let (initial_doc, initial_shown, target) = deferred_fixture_document();
    let candidate_lock = Mutex::new(None);
    tauri::async_runtime::block_on(async {
        let _saved = store
            .save_dashboard_section(
                DashboardCacheKey::Candidates,
                DashboardCacheDocument::new(initial_doc),
            )
            .await
            .expect("초기 저장");
        backfill_deferred_with_store::<_, TestPorts, _>(
            app.handle(),
            &store,
            None,
            &candidate_lock,
            &target,
        )
        .await;
        assert_eq!(
            app.state::<Ports<TestPorts>>().ai_provider.calls(),
            Vec::new()
        );
        let saved_doc = store
            .dashboard_section(DashboardCacheKey::Candidates)
            .await
            .expect("읽기")
            .expect("문서");
        let parsed: Cached = serde_json::from_str(saved_doc.as_str()).expect("파싱");
        assert_eq!(parsed.scope, "scope-candidates");
        assert_eq!(parsed.at, 30);
        assert_eq!(
            parsed.section.as_of.as_deref(),
            Some("2026-12-08T09:00:00+09:00")
        );
        assert_eq!(parsed.section.entries[0].body, "기존 AI 요약 본문 [1]");
        let source_count = parsed.section.sources.len();
        assert_eq!(source_count, 1_usize);
        assert_eq!(
            parsed.section.comparison_rows[0].data,
            UiComparisonData::KeyMissing
        );
        assert_eq!(
            history::trail(Some(saved_doc.as_str()), at(91)),
            initial_shown
        );
    });
}

#[test]
fn stale_deferred_backfill_never_overwrites_newer_candidate_report() {
    let app = mock_builder()
        .manage(ports())
        .manage(InstrumentDirectory::default())
        .build(mock_context(noop_assets()))
        .expect("시험 앱");
    app.state::<InstrumentDirectory>().replace(&[kr_master(
        "000660",
        "SK하이닉스",
        "STOCK",
        CommonShare::Common,
    )]);
    let store = MemoryCandidateStore::default();
    let (_, _, target) = deferred_fixture_document();
    let candidate_lock = Mutex::new(None);
    let newer_doc = serde_json::to_string(&Cached {
        scope: String::from("scope-candidates"),
        at: 90,
        section: ResearchSection::status(ResearchStatus::Ready),
    })
    .expect("신규 문서");
    tauri::async_runtime::block_on(async {
        let _replaced = store
            .save_dashboard_section(
                DashboardCacheKey::Candidates,
                DashboardCacheDocument::new(newer_doc),
            )
            .await
            .expect("신규 저장");
        backfill_deferred_with_store::<_, TestPorts, _>(
            app.handle(),
            &store,
            None,
            &candidate_lock,
            &target,
        )
        .await;
        let after_stale = store
            .dashboard_section(DashboardCacheKey::Candidates)
            .await
            .expect("재읽기")
            .expect("문서");
        let latest: Cached = serde_json::from_str(after_stale.as_str()).expect("파싱");
        assert_eq!(latest.at, 90);
        assert!(latest.section.comparison_rows.is_empty());
    });
}

#[derive(Debug)]
struct YieldingFundamentals {
    outcome: DataAvailability<()>,
}

impl Fundamentals for YieldingFundamentals {
    async fn statements(
        &self,
        _symbol: &Symbol,
        _period_end: CalendarDate,
    ) -> Result<DataAvailability<Vec<FinancialStatement>>, InformationError> {
        tokio::task::yield_now().await;
        Ok(match self.outcome {
            DataAvailability::NotConfigured => DataAvailability::NotConfigured,
            DataAvailability::NoData | DataAvailability::Available(()) => DataAvailability::NoData,
        })
    }

    async fn share_count(
        &self,
        _symbol: &Symbol,
        _period_end: CalendarDate,
    ) -> Result<DataAvailability<FinancialFact>, InformationError> {
        tokio::task::yield_now().await;
        Ok(match self.outcome {
            DataAvailability::NotConfigured => DataAvailability::NotConfigured,
            DataAvailability::NoData | DataAvailability::Available(()) => DataAvailability::NoData,
        })
    }
}

#[test]
fn gather_target_skips_broker_candles_when_async_fundamentals_not_configured_or_no_data() {
    let directory = InstrumentDirectory::default();
    directory.replace(&[kr_master(
        "000660",
        "SK하이닉스",
        "STOCK",
        CommonShare::Common,
    )]);
    let symbol = Symbol::try_new("000660").expect("종목");
    let entry = directory.entry(&symbol).expect("종목 항목");
    for (outcome, expected_data) in [
        (
            DataAvailability::NotConfigured,
            UiComparisonData::KeyMissing,
        ),
        (DataAvailability::NoData, UiComparisonData::NoFinancials),
    ] {
        let fundamentals = YieldingFundamentals { outcome };
        let broker_read = testkit_ports::scripted::ScriptedBrokerRead::default();
        tauri::async_runtime::block_on(async {
            let result = deterministic::gather_target_parts(
                &fundamentals,
                &broker_read,
                &entry,
                QuantPositionRole::Candidate,
                at(1_796_000_000),
            )
            .await;
            assert_eq!(result.err(), Some(expected_data));
            assert_eq!(broker_read.calls(), Vec::new());
        });
    }
}
