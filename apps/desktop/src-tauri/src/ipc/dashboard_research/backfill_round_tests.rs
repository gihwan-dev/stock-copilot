use super::{
    BackfillJob, BackfillOutcome, BackfillRound, Cached, DeferredBackfillTarget, ResearchDetail,
    ResearchSection, ResearchStatus, UiComparisonData, UiQuantComparisonRow, UiQuantRole, history,
    persist_backfilled_rows,
};
use application::{
    DashboardCache, DashboardCacheDocument, DashboardCacheKey, SystemPortError, WriteCompleted,
};
use domain::{Nanosecond, OffsetSeconds, Symbol, Timestamp, UnixSeconds};
use tokio::sync::Mutex;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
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

fn row(symbol: &str, data: UiComparisonData) -> UiQuantComparisonRow {
    UiQuantComparisonRow {
        symbol: symbol.to_owned(),
        display_name: symbol.to_owned(),
        role: UiQuantRole::Candidate,
        detail: ResearchDetail::Available,
        data,
        scores: None,
    }
}

fn shown_report() -> (OneDocumentStore, DeferredBackfillTarget) {
    let mut section = ResearchSection::status(ResearchStatus::Ready);
    section.comparison_rows = vec![
        row("000660", UiComparisonData::Scored),
        row("089890", UiComparisonData::Deferred),
    ];
    let cached = Cached {
        scope: String::from("scope-candidates"),
        at: 30,
        section,
    };
    let document = serde_json::to_string(&history::Stored {
        cached: &cached,
        shown: Vec::new(),
    })
    .expect("문서");
    let store = OneDocumentStore {
        payload: Mutex::new(Some(DashboardCacheDocument::new(document))),
    };
    let target = DeferredBackfillTarget {
        scope: String::from("scope-candidates"),
        at: 30,
        candidate_pool: vec![
            Symbol::try_new("000660").expect("후보"),
            Symbol::try_new("089890").expect("후보"),
        ],
    };
    (store, target)
}

fn saved_rows(store: &OneDocumentStore) -> Vec<(String, UiComparisonData)> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("런타임");
    runtime.block_on(async {
        let saved = store
            .dashboard_section(DashboardCacheKey::Candidates)
            .await
            .expect("읽기")
            .expect("문서");
        let parsed: Cached = serde_json::from_str(saved.as_str()).expect("파싱");
        parsed
            .section
            .comparison_rows
            .into_iter()
            .map(|kept| (kept.symbol, kept.data))
            .collect()
    })
}

fn persist(
    store: &OneDocumentStore,
    target: &DeferredBackfillTarget,
    outcome: BackfillOutcome,
    round: BackfillRound,
) {
    let lock = Mutex::new(None);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("런타임");
    runtime.block_on(persist_backfilled_rows(
        store,
        &lock,
        BackfillJob { target, round },
        outcome,
        at(120),
    ));
}

#[test]
fn a_retry_round_saves_the_rescored_table_instead_of_mixing_it_with_the_shown_one() {
    let (store, target) = shown_report();
    persist(
        &store,
        &target,
        BackfillOutcome::Rows(vec![
            row("000660", UiComparisonData::ShortHistory),
            row("089890", UiComparisonData::Scored),
        ]),
        BackfillRound::Retry,
    );
    assert_eq!(
        saved_rows(&store),
        vec![
            (String::from("000660"), UiComparisonData::ShortHistory),
            (String::from("089890"), UiComparisonData::Scored),
        ]
    );
}

#[test]
fn a_timed_out_retry_round_keeps_the_saved_table() {
    let (store, target) = shown_report();
    persist(
        &store,
        &target,
        BackfillOutcome::TimedOut,
        BackfillRound::Retry,
    );
    assert_eq!(
        saved_rows(&store),
        vec![
            (String::from("000660"), UiComparisonData::Scored),
            (String::from("089890"), UiComparisonData::Deferred),
        ]
    );
}

#[test]
fn a_timed_out_final_round_settles_waiting_rows_as_fetch_failures() {
    let (store, target) = shown_report();
    persist(
        &store,
        &target,
        BackfillOutcome::TimedOut,
        BackfillRound::Final,
    );
    assert_eq!(
        saved_rows(&store),
        vec![
            (String::from("000660"), UiComparisonData::Scored),
            (String::from("089890"), UiComparisonData::FetchFailed),
        ]
    );
}

#[test]
fn a_final_round_that_still_defers_saves_a_fetch_failure() {
    let (store, target) = shown_report();
    persist(
        &store,
        &target,
        BackfillOutcome::Rows(vec![
            row("000660", UiComparisonData::Scored),
            row("089890", UiComparisonData::Deferred),
        ]),
        BackfillRound::Final,
    );
    assert_eq!(
        saved_rows(&store),
        vec![
            (String::from("000660"), UiComparisonData::Scored),
            (String::from("089890"), UiComparisonData::FetchFailed),
        ]
    );
}
