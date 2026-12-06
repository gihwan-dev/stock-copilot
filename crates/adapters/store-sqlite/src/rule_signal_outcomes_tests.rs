use crate::sql::rule_signal_outcomes_tests as sql_tests;
use crate::{
    Database, DatabasePath, RuleSignalOutcomeStore, SharedDatabase, SqliteRepositories,
    tests::{Fixture, clock, key, runtime},
};
use application::{RecordOutcome, RuleSignalSnapshotRepository};
use domain::{
    BuyConditionKind, BuyRuleVerdict, BuySignalOccurrenceId, CalendarDate, CalendarYear,
    ConditionCheck, ConditionOutcome, DayNumber, InstrumentId, KnownMarket, MonthNumber,
    Nanosecond, NumericInput, OffsetSeconds, OutcomeHorizon, Ratio, ResolvedRuleOutcome,
    ResolvedRuleOutcomeParts, RuleMeasurements, RuleOutcomeEntryBasis, RuleOutcomeExitKind,
    RuleOutcomeUnavailable, RuleShortfall, RuleSignalDirection, RuleSignalOutcomeRecord,
    RuleSignalSnapshot, RuleSignalSnapshotId, RuleSignalSnapshotParts, RuleStopState, RuleVersion,
    StoredRuleOutcomeState, Symbol, Timestamp, UnixSeconds, VolumeOutcome,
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

fn sample_snapshot(id: &str, market: KnownMarket) -> RuleSignalSnapshot {
    RuleSignalSnapshot::from_parts(RuleSignalSnapshotParts {
        snapshot_id: RuleSignalSnapshotId::try_new(id).expect("ID"),
        occurrence_id: Some(BuySignalOccurrenceId::try_new("occ-1").expect("발생")),
        instrument: InstrumentId::try_new("kr:005930").expect("종목"),
        market,
        symbol: Symbol::try_new("005930").expect("코드"),
        direction: RuleSignalDirection::Buy,
        signal_date: day(2),
        raised_at: ts(1_793_577_600),
        rule_version: RuleVersion::current(),
        buy_verdict: BuyRuleVerdict::Met,
        checks: vec![
            ConditionCheck::new(
                BuyConditionKind::CloseAboveLongAverage,
                ConditionOutcome::Met,
            ),
            ConditionCheck::new(
                BuyConditionKind::SqueezeBreakout,
                ConditionOutcome::Undetermined(RuleShortfall::InsufficientBars),
            ),
        ],
        volume: VolumeOutcome::Normal,
        stop_state: RuleStopState::Holding,
        measurements: RuleMeasurements {
            close_to_ma60: Some(ratio("1.05")),
            ma20_to_ma60: Some(ratio("1.02")),
            close_to_year_high: Some(ratio("0.94")),
            relative_strength_20d: Some(ratio("0.04")),
            close_to_prior_20d_high: Some(ratio("1.01")),
            volume_ratio_5_to_60: Some(ratio("1.5")),
            stop_to_close: Some(ratio("0.92")),
        },
    })
}

fn sample_resolved() -> ResolvedRuleOutcome {
    ResolvedRuleOutcome::from_parts(ResolvedRuleOutcomeParts {
        entry_date: day(3),
        exit_date: day(9),
        entry_basis: RuleOutcomeEntryBasis::NextTradingDayOpen,
        exit_kind: RuleOutcomeExitKind::Matured,
        net_return: ratio("0.05"),
        benchmark_return: ratio("0.01"),
        excess_return: ratio("0.04"),
        mae: ratio("0.02"),
    })
}

async fn assert_pending_horizons(
    repos: &SqliteRepositories,
    market: KnownMarket,
    expected: &[OutcomeHorizon],
    expected_snapshot: Option<&RuleSignalSnapshot>,
) {
    let pending = repos.snapshots_needing_outcome(market).await.expect("대기");
    if expected.is_empty() {
        assert_eq!(pending, Vec::new());
    } else {
        assert_eq!(pending.len(), 1);
        let first = pending.first().expect("첫 건");
        assert_eq!(first.missing_horizons, expected);
        if let Some(snap) = expected_snapshot {
            assert_eq!(&first.snapshot, snap);
        }
    }
}

async fn record_remaining_horizons(repos: &SqliteRepositories, snapshot_id: &RuleSignalSnapshotId) {
    for horizon in [OutcomeHorizon::Twenty, OutcomeHorizon::Sixty] {
        let record = RuleSignalOutcomeRecord::new(
            snapshot_id.clone(),
            horizon,
            ts(1_795_000_000),
            StoredRuleOutcomeState::Unavailable(RuleOutcomeUnavailable::TradingHalt),
        );
        assert_eq!(
            repos.record_outcome(&record).await.expect("불가 저장"),
            RecordOutcome::Recorded
        );
    }
}

#[test]
fn snapshots_and_outcomes_round_trip_and_track_missing_horizons() {
    let fixture = Fixture::new();
    let path = DatabasePath::new(fixture.path());
    let kr_snap = sample_snapshot("snap-kr-1", KnownMarket::Kr);
    let us_snap = sample_snapshot("snap-us-1", KnownMarket::Us);
    let five = RuleSignalOutcomeRecord::new(
        kr_snap.snapshot_id().clone(),
        OutcomeHorizon::Five,
        ts(1_794_000_000),
        StoredRuleOutcomeState::Resolved(sample_resolved()),
    );
    runtime().block_on(async {
        let shared = SharedDatabase::new();
        let repos = SqliteRepositories::new(shared.clone());
        shared
            .install(Database::open(&path, &key(), &clock()).expect("열기"))
            .await;
        assert_eq!(
            repos.record_snapshot(&kr_snap).await.expect("저장"),
            RecordOutcome::Recorded
        );
        assert_eq!(
            repos.record_snapshot(&kr_snap).await.expect("중복"),
            RecordOutcome::AlreadyRecorded
        );
        assert_eq!(
            repos.record_snapshot(&us_snap).await.expect("미국 저장"),
            RecordOutcome::Recorded
        );
        assert_pending_horizons(
            &repos,
            KnownMarket::Kr,
            &OutcomeHorizon::ALL,
            Some(&kr_snap),
        )
        .await;
        assert_eq!(
            repos.record_outcome(&five).await.expect("5일 저장"),
            RecordOutcome::Recorded
        );
        assert_eq!(
            repos.record_outcome(&five).await.expect("5일 중복"),
            RecordOutcome::AlreadyRecorded
        );
        assert_pending_horizons(
            &repos,
            KnownMarket::Kr,
            &[OutcomeHorizon::Twenty, OutcomeHorizon::Sixty],
            None,
        )
        .await;
        record_remaining_horizons(&repos, kr_snap.snapshot_id()).await;
        assert_pending_horizons(&repos, KnownMarket::Kr, &[], None).await;
        shared.close().await.expect("닫기");
    });
    let reopened = Database::open(&path, &key(), &clock()).expect("재열기");
    let outcomes = runtime()
        .block_on(RuleSignalOutcomeStore::new(&reopened).outcomes_for(kr_snap.snapshot_id()))
        .expect("조회");
    assert_eq!(outcomes.len(), 3);
    assert_eq!(outcomes.first().expect("5일"), &five);
}

#[test]
fn tables_reject_updates_deletes_and_invalid_horizons() {
    let fixture = Fixture::new();
    let db = Database::open(&DatabasePath::new(fixture.path()), &key(), &clock()).expect("열기");
    let snap = sample_snapshot("snap-immutable", KnownMarket::Kr);
    runtime().block_on(async {
        RuleSignalOutcomeStore::new(&db)
            .record_snapshot(&snap)
            .await
            .expect("저장");
        let outcome = RuleSignalOutcomeRecord::new(
            snap.snapshot_id().clone(),
            OutcomeHorizon::Five,
            ts(1_794_000_000),
            StoredRuleOutcomeState::Unavailable(RuleOutcomeUnavailable::MissingBars),
        );
        RuleSignalOutcomeStore::new(&db)
            .record_outcome(&outcome)
            .await
            .expect("성과 저장");
        for statement in [
            sql_tests::UPDATE_SNAPSHOT,
            sql_tests::DELETE_SNAPSHOT,
            sql_tests::UPDATE_OUTCOME,
            sql_tests::DELETE_OUTCOME,
            sql_tests::BAD_HORIZON,
        ] {
            db.write(move |tx| tx.execute(statement, []))
                .await
                .expect_err("거부");
        }
    });
}

#[test]
fn intraday_entry_basis_and_delisted_exit_round_trip() {
    let fixture = Fixture::new();
    let db = Database::open(&DatabasePath::new(fixture.path()), &key(), &clock()).expect("열기");
    let snap = sample_snapshot("snap-intraday", KnownMarket::Kr);
    let outcome = RuleSignalOutcomeRecord::new(
        snap.snapshot_id().clone(),
        OutcomeHorizon::Twenty,
        ts(1_795_000_000),
        StoredRuleOutcomeState::Resolved(ResolvedRuleOutcome::from_parts(
            ResolvedRuleOutcomeParts {
                entry_date: day(4),
                exit_date: day(20),
                entry_basis: RuleOutcomeEntryBasis::OpenAfterRaisedDay,
                exit_kind: RuleOutcomeExitKind::Delisted,
                net_return: ratio("-0.6"),
                benchmark_return: ratio("0.01"),
                excess_return: ratio("-0.61"),
                mae: ratio("0.7"),
            },
        )),
    );
    let stored = runtime().block_on(async {
        let store = RuleSignalOutcomeStore::new(&db);
        store.record_snapshot(&snap).await.expect("저장");
        store.record_outcome(&outcome).await.expect("성과 저장");
        store.outcomes_for(snap.snapshot_id()).await.expect("조회")
    });
    assert_eq!(stored, vec![outcome]);
}
