use super::deterministic::{ComparisonMemory, ReportKey, RowsRequest, rows_with_memory};
use super::inputs::Route;
use super::{
    BackfillJob, BackfillOutcome, BackfillRound, Cached, DeferredBackfillTarget, Refreshed,
    ResearchDetail, ResearchSection, ResearchStatus, UiComparisonData, UiQuantComparisonRow,
    UiQuantRole, forget_when_failed, history, persist_backfilled_rows, settle_refreshed,
};
use crate::holdings_link::InstrumentDirectory;
use crate::unavailable::Unavailable;
use application::{
    DashboardCache, DashboardCacheDocument, DashboardCacheKey, DataAvailability, FinancialFact,
    FinancialStatement, Fundamentals, InformationError, ResetTime, SystemPortError, WriteCompleted,
};
use domain::{
    CalendarDate, CommonShare, Currency, DisplayInstrumentName, InstrumentId, KoreanMasterDetail,
    LiquidationTrading, ListingStatus, MasterCode, MasterInstrument, MasterInstrumentRow,
    MasterSecurityType, Nanosecond, NxtTrading, OffsetSeconds, Symbol, Timestamp,
    TradingSuspension, UnixSeconds,
};
use scheduler::JobError;
use std::sync::RwLock;
use tauri::Manager;
use tokio::sync::Mutex;

const REPORT_AT: i64 = 1_796_000_000;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn symbol(code: &str) -> Symbol {
    Symbol::try_new(code).expect("종목")
}

fn kr_master(code: &str, name: &str) -> MasterInstrument {
    MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new("KOSPI").expect("시장"),
        symbol: symbol(code),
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
        observed_at: at(REPORT_AT),
    })
    .expect("국내 마스터")
}

fn directory() -> InstrumentDirectory {
    let directory = InstrumentDirectory::default();
    directory.replace(&[
        kr_master("000660", "SK하이닉스"),
        kr_master("089890", "코세스"),
    ]);
    directory
}

#[derive(Clone, Copy)]
enum Limit {
    Everyone,
    OnlySkHynix,
}

struct LimitedStatements {
    limit: Limit,
    asked: RwLock<Vec<String>>,
}

impl LimitedStatements {
    const fn new(limit: Limit) -> Self {
        Self {
            limit,
            asked: RwLock::new(Vec::new()),
        }
    }

    fn asked_for(&self, code: &str) -> usize {
        self.asked
            .read()
            .expect("잠금")
            .iter()
            .filter(|one| one.as_str() == code)
            .count()
    }
}

impl Fundamentals for LimitedStatements {
    fn statements(
        &self,
        symbol: &Symbol,
        _period_end: CalendarDate,
    ) -> impl Future<Output = Result<DataAvailability<Vec<FinancialStatement>>, InformationError>> + Send
    {
        self.asked
            .write()
            .expect("잠금")
            .push(symbol.as_str().to_owned());
        let limited = match self.limit {
            Limit::Everyone => true,
            Limit::OnlySkHynix => symbol.as_str() == "000660",
        };
        std::future::ready(if limited {
            Err(InformationError::Unavailable(ResetTime::NotProvided))
        } else {
            Ok(DataAvailability::NoData)
        })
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

#[derive(Default)]
struct OneDocumentStore {
    payload: Mutex<Option<DashboardCacheDocument>>,
}

impl DashboardCache for OneDocumentStore {
    async fn dashboard_section(
        &self,
        _key: DashboardCacheKey,
    ) -> Result<Option<DashboardCacheDocument>, SystemPortError> {
        Ok(self.payload.lock().await.clone())
    }

    async fn save_dashboard_section(
        &self,
        _key: DashboardCacheKey,
        payload: DashboardCacheDocument,
    ) -> Result<WriteCompleted, SystemPortError> {
        *self.payload.lock().await = Some(payload);
        Ok(WriteCompleted)
    }
}

fn row(code: &str, data: UiComparisonData) -> UiQuantComparisonRow {
    UiQuantComparisonRow {
        symbol: code.to_owned(),
        display_name: code.to_owned(),
        role: UiQuantRole::Candidate,
        detail: ResearchDetail::Available,
        data,
        scores: None,
    }
}

fn cached(status: ResearchStatus, rows: Vec<UiQuantComparisonRow>) -> Cached {
    let mut section = ResearchSection::status(status);
    section.comparison_rows = rows;
    Cached {
        scope: String::from("scope-candidates"),
        at: REPORT_AT,
        section,
    }
}

fn stored_report() -> OneDocumentStore {
    let report = cached(
        ResearchStatus::Ready,
        vec![
            row("000660", UiComparisonData::Scored),
            row("089890", UiComparisonData::Deferred),
        ],
    );
    let document = serde_json::to_string(&history::Stored {
        cached: &report,
        shown: Vec::new(),
    })
    .expect("문서");
    OneDocumentStore {
        payload: Mutex::new(Some(DashboardCacheDocument::new(document))),
    }
}

fn saved_rows(store: &OneDocumentStore) -> Vec<(String, UiComparisonData)> {
    let saved =
        tauri::async_runtime::block_on(store.dashboard_section(DashboardCacheKey::Candidates))
            .expect("읽기")
            .expect("문서");
    let parsed: Cached = serde_json::from_str(saved.as_str()).expect("파싱");
    parsed
        .section
        .comparison_rows
        .into_iter()
        .map(|kept| (kept.symbol, kept.data))
        .collect()
}

fn report_key() -> ReportKey {
    ReportKey {
        scope: String::from("scope-candidates"),
        at: REPORT_AT,
    }
}

fn rebuild(
    memory: &ComparisonMemory,
    statements: &LimitedStatements,
    directory: &InstrumentDirectory,
    report: Option<&ReportKey>,
) -> Vec<UiQuantComparisonRow> {
    tauri::async_runtime::block_on(rows_with_memory(
        Some(memory),
        statements,
        &Unavailable,
        directory,
        RowsRequest {
            held: &[],
            candidate_pool: &[symbol("000660"), symbol("089890")],
            now: at(REPORT_AT.saturating_add(60)),
            report,
        },
    ))
}

#[test]
fn a_scored_row_survives_three_rate_limited_backfills_without_memory() {
    let directory = directory();
    let statements = LimitedStatements::new(Limit::Everyone);
    let memory = ComparisonMemory::default();
    let store = stored_report();
    let target = DeferredBackfillTarget {
        scope: String::from("scope-candidates"),
        at: REPORT_AT,
        candidate_pool: vec![symbol("000660"), symbol("089890")],
    };
    let lock = Mutex::new(None);
    let key = report_key();
    for (round, waiting) in [
        (BackfillRound::Retry, UiComparisonData::Deferred),
        (BackfillRound::Retry, UiComparisonData::Deferred),
        (BackfillRound::Final, UiComparisonData::FetchFailed),
    ] {
        let rebuilt = rebuild(&memory, &statements, &directory, Some(&key));
        assert!(
            rebuilt
                .iter()
                .all(|one| one.data == UiComparisonData::Deferred)
        );
        tauri::async_runtime::block_on(persist_backfilled_rows(
            &store,
            &lock,
            BackfillJob {
                target: &target,
                round,
            },
            BackfillOutcome::Rows(rebuilt),
            at(REPORT_AT.saturating_add(120)),
        ));
        assert_eq!(
            saved_rows(&store),
            vec![
                (String::from("000660"), UiComparisonData::Scored),
                (String::from("089890"), waiting),
            ]
        );
    }
}

fn memory_app() -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(ComparisonMemory::default())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("시험 앱")
}

fn older_report() -> ReportKey {
    ReportKey {
        scope: String::from("scope-candidates"),
        at: REPORT_AT.saturating_sub(3_600),
    }
}

fn old_backfill_asks(
    memory: &ComparisonMemory,
    statements: &LimitedStatements,
    directory: &InstrumentDirectory,
) -> (usize, usize) {
    let older = older_report();
    let _first = rebuild(memory, statements, directory, Some(&older));
    let after_first = statements.asked_for("089890");
    let _second = rebuild(memory, statements, directory, Some(&older));
    (after_first, statements.asked_for("089890"))
}

fn refreshed(status: ResearchStatus) -> Refreshed {
    Refreshed {
        key: DashboardCacheKey::Candidates,
        kept: Vec::new(),
        routes: Vec::new(),
        cached: cached(status, Vec::new()),
    }
}

#[test]
fn a_failed_refresh_forgets_its_unsealed_gather_before_returning_the_failure() {
    let app = memory_app();
    let memory = app.state::<ComparisonMemory>();
    let directory = directory();
    let statements = LimitedStatements::new(Limit::OnlySkHynix);
    let store = OneDocumentStore::default();
    let _fresh = rebuild(memory.inner(), &statements, &directory, None);
    let settled = tauri::async_runtime::block_on(settle_refreshed(
        app.handle(),
        &store,
        refreshed(ResearchStatus::Failed),
    ));
    assert_eq!(
        settled.map(|failed| failed.section.status),
        Some(ResearchStatus::Failed)
    );
    assert!(tauri::async_runtime::block_on(store.payload.lock()).is_none());
    let (after_first, after_second) = old_backfill_asks(memory.inner(), &statements, &directory);
    assert_eq!(after_second, after_first);
}

#[test]
fn a_saved_refresh_seals_its_gather_for_its_own_backfill() {
    let app = memory_app();
    let memory = app.state::<ComparisonMemory>();
    let directory = directory();
    let statements = LimitedStatements::new(Limit::OnlySkHynix);
    let store = OneDocumentStore::default();
    let _fresh = rebuild(memory.inner(), &statements, &directory, None);
    let settled_once = statements.asked_for("089890");
    let settled = tauri::async_runtime::block_on(settle_refreshed(
        app.handle(),
        &store,
        refreshed(ResearchStatus::Ready),
    ));
    assert!(settled.is_none());
    assert!(tauri::async_runtime::block_on(store.payload.lock()).is_some());
    let _retry = rebuild(memory.inner(), &statements, &directory, Some(&report_key()));
    assert_eq!(statements.asked_for("089890"), settled_once);
}

fn scheduled_generation_asks(
    generated: Result<(ResearchSection, Vec<Route>), JobError>,
) -> (usize, usize) {
    let app = memory_app();
    let memory = app.state::<ComparisonMemory>();
    let directory = directory();
    let statements = LimitedStatements::new(Limit::OnlySkHynix);
    let _fresh = rebuild(memory.inner(), &statements, &directory, None);
    let _returned = tauri::async_runtime::block_on(forget_when_failed(app.handle(), generated));
    old_backfill_asks(memory.inner(), &statements, &directory)
}

#[test]
fn a_scheduled_generation_that_times_out_forgets_its_unsealed_gather() {
    let (after_first, after_second) = scheduled_generation_asks(Err(JobError::ExecutionFailed(
        String::from("candidate_discovery_timeout"),
    )));
    assert_eq!(after_second, after_first);
}

#[test]
fn a_scheduled_generation_that_fails_forgets_its_unsealed_gather() {
    let (after_first, after_second) = scheduled_generation_asks(Ok((
        ResearchSection::status(ResearchStatus::Failed),
        Vec::new(),
    )));
    assert_eq!(after_second, after_first);
}

#[test]
fn a_scheduled_generation_that_succeeds_keeps_its_gather_for_sealing() {
    let (after_first, after_second) = scheduled_generation_asks(Ok((
        ResearchSection::status(ResearchStatus::Ready),
        Vec::new(),
    )));
    assert!(after_second > after_first);
}

#[test]
fn forgetting_leaves_a_memory_already_sealed_to_a_report() {
    let directory = directory();
    let statements = LimitedStatements::new(Limit::OnlySkHynix);
    let memory = ComparisonMemory::default();
    let _fresh = rebuild(&memory, &statements, &directory, None);
    tauri::async_runtime::block_on(memory.seal(report_key()));
    tauri::async_runtime::block_on(memory.forget_unsealed());
    let settled_once = statements.asked_for("089890");
    let _retry = rebuild(&memory, &statements, &directory, Some(&report_key()));
    assert_eq!(statements.asked_for("089890"), settled_once);
}
