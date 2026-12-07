use application::{
    ExecutionLink, RecordSignalExecution, RuleSignalSnapshotRepository, SignalRepository,
};
use domain::{
    AccountId, BuyRuleVerdict, BuySignalOccurrenceId, CalendarDate, CalendarYear, ClientOrderId,
    DayNumber, InstrumentId, KnownMarket, MonthNumber, OrderSide, ProposalId, RuleMeasurements,
    RuleSignalDirection, RuleSignalSnapshot, RuleSignalSnapshotId, RuleSignalSnapshotParts,
    RuleStopState, RuleVersion, Symbol, VolumeOutcome,
};

use super::fixtures::{build_buy_signal, build_task_bundle, seed_submission, shifted_us};
use super::{buy_raise_mutation, is_applied};
use crate::sql::signal_responses_tests::RESPONSE_ROWS;
use crate::tests::{Fixture, clock, key, runtime};
use crate::{
    Database, DatabasePath, EstimateStore, RuleSignalOutcomeStore, SharedDatabase, SignalStore,
    SqliteRepositories,
};

fn snapshot(id: &str, occurrence: &str) -> RuleSignalSnapshot {
    RuleSignalSnapshot::from_parts(RuleSignalSnapshotParts {
        snapshot_id: RuleSignalSnapshotId::try_new(id).expect("ID"),
        occurrence_id: Some(BuySignalOccurrenceId::try_new(occurrence).expect("발생")),
        instrument: InstrumentId::try_new("buy-1").expect("종목"),
        market: KnownMarket::Us,
        symbol: Symbol::try_new("BUYX").expect("코드"),
        direction: RuleSignalDirection::Buy,
        signal_date: CalendarDate::from_parts(
            CalendarYear::new(2026),
            MonthNumber::new(11),
            DayNumber::new(2),
        )
        .expect("날짜"),
        raised_at: shifted_us(61, 21_604),
        rule_version: RuleVersion::current(),
        buy_verdict: BuyRuleVerdict::Met,
        checks: Vec::new(),
        volume: VolumeOutcome::Normal,
        stop_state: RuleStopState::Holding,
        measurements: RuleMeasurements::default(),
    })
}

fn proposal(id: &str) -> ProposalId {
    ProposalId::new(ClientOrderId::try_new(id).expect("제안"))
}

type ResponseRow = (String, String, Option<String>);

async fn seed(db: &Database) {
    let bundle = build_task_bundle("buy-1", "BUYX", OrderSide::Buy);
    let buy = build_buy_signal(&bundle, "occ-1");
    let inst = InstrumentId::try_new("buy-1").expect("id");
    let estimates = EstimateStore::new(db);
    let store = SignalStore::new(db);
    let task_id = seed_submission(
        &estimates,
        &store,
        "buy-t1",
        &bundle,
        buy.submission.clone(),
    )
    .await;
    store
        .save_sources(&task_id, &buy.sources)
        .await
        .expect("근거");
    store
        .select_account(&AccountId::new(9))
        .await
        .expect("계좌");
    let before = store.snapshot(&inst).await.expect("이전");
    assert!(is_applied(
        &store
            .commit(&inst, &before, &buy_raise_mutation(task_id, &bundle, &buy))
            .await
            .expect("신호")
    ));
    let outcomes = RuleSignalOutcomeStore::new(db);
    for (id, occurrence) in [
        ("snap-old", "occ-0"),
        ("snap-now", "occ-1"),
        ("snap-next", "occ-2"),
    ] {
        outcomes
            .record_snapshot(&snapshot(id, occurrence))
            .await
            .expect("스냅숏");
    }
}

#[test]
fn a_submitted_order_marks_the_snapshot_of_the_shown_buy_occurrence_as_executed_once() {
    let fixture = Fixture::new();
    let path = DatabasePath::new(fixture.path());
    let inst = InstrumentId::try_new("buy-1").expect("id");
    let rows: Vec<ResponseRow> = runtime().block_on(async {
        let db = Database::open(&path, &key(), &clock()).expect("열기");
        Box::pin(seed(&db)).await;
        let shared = SharedDatabase::new();
        let _previous = shared.install(db).await;
        let repos = SqliteRepositories::new(shared.clone());
        let time = clock();
        let record = RecordSignalExecution::new(&repos, &time);
        assert_eq!(
            record
                .execute(&inst, proposal("p-buy-1"))
                .await
                .expect("첫 기록"),
            ExecutionLink::Recorded
        );
        assert_eq!(
            record
                .execute(&inst, proposal("p-buy-2"))
                .await
                .expect("두 번째"),
            ExecutionLink::AlreadyRecorded
        );
        let rows = {
            let guard = shared.read().await;
            guard
                .as_ref()
                .expect("열린 DB")
                .read(move |conn| {
                    let mut stmt = conn.prepare(RESPONSE_ROWS)?;
                    stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                        .collect::<rusqlite::Result<Vec<ResponseRow>>>()
                })
                .await
                .expect("반응")
        };
        shared.close().await.expect("닫기");
        rows
    });
    assert_eq!(
        rows,
        vec![(
            String::from("snap-now"),
            String::from("executed"),
            Some(String::from("p-buy-1")),
        )]
    );
}
