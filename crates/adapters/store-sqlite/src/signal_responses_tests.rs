use crate::sql::signal_responses_tests as sql_tests;
use crate::{
    Database, DatabasePath, RuleSignalOutcomeStore, SharedDatabase, SignalResponseStore,
    SqliteRepositories,
    tests::{Fixture, clock, key, runtime},
};
use application::{RecordOutcome, RuleSignalSnapshotRepository, SignalResponseRepository};
use domain::{
    BuyRuleVerdict, BuySignalOccurrenceId, CalendarDate, CalendarYear, ClientOrderId, DayNumber,
    InstrumentId, KnownMarket, MonthNumber, Nanosecond, NumericInput, OffsetSeconds,
    OutcomeHorizon, ProposalId, Ratio, ResolvedRuleOutcome, ResolvedRuleOutcomeParts,
    RuleMeasurements, RuleOutcomeEntryBasis, RuleOutcomeExitKind, RuleOutcomeUnavailable,
    RuleScorecardEntry, RuleSignalDirection, RuleSignalOutcomeRecord, RuleSignalSnapshot,
    RuleSignalSnapshotId, RuleSignalSnapshotParts, RuleSnapshotHead, RuleStopState, RuleVersion,
    SignalResponse, SignalResponseKind, StoredRuleOutcomeState, Symbol, Timestamp, UnixSeconds,
    VolumeOutcome,
};

fn ts(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

fn day(number: u8) -> CalendarDate {
    CalendarDate::from_parts(
        CalendarYear::new(2026),
        MonthNumber::new(11),
        DayNumber::new(number),
    )
    .expect("날짜")
}

fn ratio(text: &str) -> Ratio {
    Ratio::parse(&NumericInput::try_new(text).expect("입력")).expect("비율")
}

fn snap_id(id: &str) -> RuleSignalSnapshotId {
    RuleSignalSnapshotId::try_new(id).expect("ID")
}

fn occurrence(id: &str) -> BuySignalOccurrenceId {
    BuySignalOccurrenceId::try_new(id).expect("발생")
}

struct Spec<'a> {
    id: &'a str,
    instrument: &'a str,
    occurrence: Option<&'a str>,
    direction: RuleSignalDirection,
    signal_day: u8,
}

fn snapshot(spec: &Spec<'_>) -> RuleSignalSnapshot {
    RuleSignalSnapshot::from_parts(RuleSignalSnapshotParts {
        snapshot_id: snap_id(spec.id),
        occurrence_id: spec.occurrence.map(occurrence),
        instrument: InstrumentId::try_new(spec.instrument).expect("종목"),
        market: KnownMarket::Kr,
        symbol: Symbol::try_new("005930").expect("코드"),
        direction: spec.direction,
        signal_date: day(spec.signal_day),
        raised_at: ts(1_793_577_600),
        rule_version: RuleVersion::current(),
        buy_verdict: BuyRuleVerdict::Met,
        checks: Vec::new(),
        volume: VolumeOutcome::Normal,
        stop_state: RuleStopState::Holding,
        measurements: RuleMeasurements::default(),
    })
}

fn resolved() -> StoredRuleOutcomeState {
    StoredRuleOutcomeState::Resolved(ResolvedRuleOutcome::from_parts(ResolvedRuleOutcomeParts {
        entry_date: day(3),
        exit_date: day(9),
        entry_basis: RuleOutcomeEntryBasis::NextTradingDayOpen,
        exit_kind: RuleOutcomeExitKind::Matured,
        net_return: ratio("0.05"),
        benchmark_return: ratio("0.01"),
        excess_return: ratio("0.04"),
        mae: ratio("0.02"),
    }))
}

fn proposal() -> ProposalId {
    ProposalId::new(ClientOrderId::try_new("p-005930-1").expect("제안"))
}

#[test]
fn heads_list_only_the_instruments_snapshots_in_recorded_order() {
    let fixture = Fixture::new();
    let db = Database::open(&DatabasePath::new(fixture.path()), &key(), &clock()).expect("열기");
    let heads = runtime().block_on(async {
        let outcomes = RuleSignalOutcomeStore::new(&db);
        for spec in [
            Spec {
                id: "snap-a",
                instrument: "kr:005930",
                occurrence: Some("occ-a"),
                direction: RuleSignalDirection::Buy,
                signal_day: 2,
            },
            Spec {
                id: "snap-other",
                instrument: "kr:000660",
                occurrence: None,
                direction: RuleSignalDirection::Buy,
                signal_day: 2,
            },
            Spec {
                id: "snap-b",
                instrument: "kr:005930",
                occurrence: None,
                direction: RuleSignalDirection::Sell,
                signal_day: 4,
            },
        ] {
            outcomes
                .record_snapshot(&snapshot(&spec))
                .await
                .expect("저장");
        }
        SignalResponseStore::new(&db)
            .snapshot_heads(&InstrumentId::try_new("kr:005930").expect("종목"))
            .await
            .expect("조회")
    });
    assert_eq!(
        heads,
        vec![
            RuleSnapshotHead {
                snapshot_id: snap_id("snap-a"),
                occurrence_id: Some(occurrence("occ-a")),
                direction: RuleSignalDirection::Buy,
            },
            RuleSnapshotHead {
                snapshot_id: snap_id("snap-b"),
                occurrence_id: None,
                direction: RuleSignalDirection::Sell,
            },
        ]
    );
}

async fn record_outcomes(repos: &SqliteRepositories) {
    for (horizon, state) in [
        (OutcomeHorizon::Five, resolved()),
        (
            OutcomeHorizon::Twenty,
            StoredRuleOutcomeState::Unavailable(RuleOutcomeUnavailable::TradingHalt),
        ),
    ] {
        repos
            .record_outcome(&RuleSignalOutcomeRecord::new(
                snap_id("snap-a"),
                horizon,
                ts(1_794_000_000),
                state,
            ))
            .await
            .expect("성과");
    }
}

fn expected_entries() -> Vec<RuleScorecardEntry> {
    vec![
        RuleScorecardEntry {
            direction: RuleSignalDirection::Buy,
            rule_version: RuleVersion::current(),
            signal_date: day(2),
            response: Some(SignalResponseKind::Executed),
            outcomes: vec![
                (OutcomeHorizon::Five, resolved()),
                (
                    OutcomeHorizon::Twenty,
                    StoredRuleOutcomeState::Unavailable(RuleOutcomeUnavailable::TradingHalt),
                ),
            ],
        },
        RuleScorecardEntry {
            direction: RuleSignalDirection::Sell,
            rule_version: RuleVersion::current(),
            signal_date: day(5),
            response: None,
            outcomes: Vec::new(),
        },
    ]
}

#[test]
fn responses_keep_the_first_answer_and_join_outcomes_into_scorecard_entries() {
    let fixture = Fixture::new();
    let path = DatabasePath::new(fixture.path());
    let executed = SignalResponse::new(
        snap_id("snap-a"),
        SignalResponseKind::Executed,
        Some(proposal()),
        ts(1_793_600_000),
    );
    let later_skip = SignalResponse::new(
        snap_id("snap-a"),
        SignalResponseKind::Skipped,
        None,
        ts(1_793_700_000),
    );
    runtime().block_on(async {
        let shared = SharedDatabase::new();
        let repos = SqliteRepositories::new(shared.clone());
        shared
            .install(Database::open(&path, &key(), &clock()).expect("열기"))
            .await;
        for spec in [
            Spec {
                id: "snap-a",
                instrument: "kr:005930",
                occurrence: Some("occ-a"),
                direction: RuleSignalDirection::Buy,
                signal_day: 2,
            },
            Spec {
                id: "snap-b",
                instrument: "kr:005930",
                occurrence: None,
                direction: RuleSignalDirection::Sell,
                signal_day: 5,
            },
        ] {
            repos.record_snapshot(&snapshot(&spec)).await.expect("저장");
        }
        assert_eq!(
            repos.record_response(&executed).await.expect("실행"),
            RecordOutcome::Recorded
        );
        assert_eq!(
            repos.record_response(&later_skip).await.expect("중복"),
            RecordOutcome::AlreadyRecorded
        );
        record_outcomes(&repos).await;
        assert_eq!(
            repos.scorecard_entries().await.expect("성적표"),
            expected_entries()
        );
        shared.close().await.expect("닫기");
    });
}

#[test]
fn response_table_is_append_only_and_checks_its_links() {
    let fixture = Fixture::new();
    let db = Database::open(&DatabasePath::new(fixture.path()), &key(), &clock()).expect("열기");
    runtime().block_on(async {
        let outcomes = RuleSignalOutcomeStore::new(&db);
        for id in ["snap-a", "snap-b"] {
            outcomes
                .record_snapshot(&snapshot(&Spec {
                    id,
                    instrument: "kr:005930",
                    occurrence: None,
                    direction: RuleSignalDirection::Buy,
                    signal_day: 2,
                }))
                .await
                .expect("저장");
        }
        SignalResponseStore::new(&db)
            .record_response(&SignalResponse::new(
                snap_id("snap-a"),
                SignalResponseKind::Skipped,
                None,
                ts(1_793_600_000),
            ))
            .await
            .expect("건너뜀");
        for statement in [
            sql_tests::UPDATE_RESPONSE,
            sql_tests::DELETE_RESPONSE,
            sql_tests::REPLACE_RESPONSE,
            sql_tests::SKIP_WITH_PROPOSAL,
            sql_tests::UNKNOWN_SNAPSHOT,
        ] {
            db.write(move |tx| tx.execute(statement, []))
                .await
                .expect_err("거부");
        }
    });
}
