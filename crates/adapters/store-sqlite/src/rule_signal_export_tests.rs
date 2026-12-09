use application::{
    RecordOutcome, RuleSignalExportRepository, RuleSignalSnapshotRepository,
    SignalResponseRepository,
};
use domain::{
    BuyConditionKind, BuyRuleVerdict, BuySignalOccurrenceId, CalendarDate, CalendarYear,
    ClientOrderId, ConditionCheck, ConditionOutcome, DayNumber, ExportHorizonOutcome, InstrumentId,
    KnownMarket, MonthNumber, Nanosecond, NumericInput, OffsetSeconds, OutcomeHorizon, ProposalId,
    Ratio, ResolvedRuleOutcome, ResolvedRuleOutcomeParts, RuleMeasurements, RuleOutcomeEntryBasis,
    RuleOutcomeExitKind, RuleOutcomeUnavailable, RuleResponseGroup, RuleSignalDirection,
    RuleSignalExportBundle, RuleSignalExportEntry, RuleSignalKind, RuleSignalOutcomeRecord,
    RuleSignalSnapshot, RuleSignalSnapshotId, RuleSignalSnapshotParts, RuleStopState, RuleVersion,
    SignalResponse, SignalResponseKind, StoredRuleOutcomeState, Symbol, Timestamp, UnixSeconds,
    VolumeOutcome,
};

use crate::{
    Database, DatabasePath, SharedDatabase, SqliteRepositories,
    tests::{Fixture, clock, key, runtime},
};

fn ts(seconds: i64, offset: i32) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(offset),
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

fn ratio(raw: &str) -> Ratio {
    Ratio::parse(&NumericInput::try_new(raw).expect("입력")).expect("비율")
}

struct SnapshotSpec<'a> {
    id: &'a str,
    instrument: &'a str,
    market: KnownMarket,
    symbol: &'a str,
    direction: RuleSignalDirection,
    raised_at: Timestamp,
}

fn snapshot(spec: &SnapshotSpec<'_>) -> RuleSignalSnapshot {
    RuleSignalSnapshot::from_parts(RuleSignalSnapshotParts {
        snapshot_id: RuleSignalSnapshotId::try_new(spec.id).expect("스냅숏"),
        occurrence_id: Some(BuySignalOccurrenceId::try_new("occ-private-7").expect("발생")),
        instrument: InstrumentId::try_new(spec.instrument).expect("종목식별자"),
        market: spec.market,
        symbol: Symbol::try_new(spec.symbol).expect("심볼"),
        direction: spec.direction,
        signal_date: day(2),
        raised_at: spec.raised_at,
        rule_version: RuleVersion::current(),
        buy_verdict: BuyRuleVerdict::Met,
        checks: vec![ConditionCheck::new(
            BuyConditionKind::CloseAboveLongAverage,
            ConditionOutcome::Met,
        )],
        volume: VolumeOutcome::Normal,
        stop_state: RuleStopState::Holding,
        measurements: RuleMeasurements {
            close_to_ma60: Some(ratio("1.04")),
            ma20_to_ma60: Some(ratio("1.01")),
            close_to_year_high: Some(ratio("0.93")),
            relative_strength_20d: Some(ratio("0.03")),
            close_to_prior_20d_high: Some(ratio("1.00")),
            volume_ratio_5_to_60: Some(ratio("1.4")),
            stop_to_close: Some(ratio("0.90")),
        },
    })
}

fn resolved(excess: &str) -> ResolvedRuleOutcome {
    ResolvedRuleOutcome::from_parts(ResolvedRuleOutcomeParts {
        entry_date: day(3),
        exit_date: day(10),
        entry_basis: RuleOutcomeEntryBasis::NextTradingDayOpen,
        exit_kind: RuleOutcomeExitKind::Matured,
        net_return: ratio("0.035"),
        benchmark_return: ratio("0.010"),
        excess_return: ratio(excess),
        mae: ratio("0.012"),
    })
}

async fn seed_snapshots(
    repos: &SqliteRepositories,
) -> (RuleSignalSnapshotId, RuleSignalSnapshotId) {
    let later = snapshot(&SnapshotSpec {
        id: "snap-later-secret",
        instrument: "inst-kr-secret-1",
        market: KnownMarket::Kr,
        symbol: "005930",
        direction: RuleSignalDirection::Buy,
        raised_at: ts(1_793_664_000, 32_400),
    });
    let skipped = snapshot(&SnapshotSpec {
        id: "snap-skipped-secret",
        instrument: "inst-kr-secret-3",
        market: KnownMarket::Kr,
        symbol: "000660",
        direction: RuleSignalDirection::Buy,
        raised_at: ts(1_793_620_800, 32_400),
    });
    let earlier = snapshot(&SnapshotSpec {
        id: "snap-earlier-secret",
        instrument: "inst-us-secret-2",
        market: KnownMarket::Us,
        symbol: "AAPL",
        direction: RuleSignalDirection::Sell,
        raised_at: ts(1_793_577_600, -18_000),
    });
    assert_eq!(
        repos.record_snapshot(&later).await.expect("저장1"),
        RecordOutcome::Recorded
    );
    assert_eq!(
        repos.record_snapshot(&skipped).await.expect("저장2"),
        RecordOutcome::Recorded
    );
    assert_eq!(
        repos.record_snapshot(&earlier).await.expect("저장3"),
        RecordOutcome::Recorded
    );
    (later.snapshot_id().clone(), skipped.snapshot_id().clone())
}

async fn seed_records(repos: &SqliteRepositories) {
    let (later_id, skipped_id) = seed_snapshots(repos).await;
    let proposal = ProposalId::new(ClientOrderId::try_new("prop-secret-999").expect("주문"));
    assert_eq!(
        repos
            .record_response(&SignalResponse::new(
                later_id.clone(),
                SignalResponseKind::Executed,
                Some(proposal),
                ts(1_793_664_100, 32_400),
            ))
            .await
            .expect("반응1"),
        RecordOutcome::Recorded
    );
    assert_eq!(
        repos
            .record_response(&SignalResponse::new(
                skipped_id,
                SignalResponseKind::Skipped,
                None,
                ts(1_793_620_900, 32_400),
            ))
            .await
            .expect("반응2"),
        RecordOutcome::Recorded
    );
    assert_eq!(
        repos
            .record_outcome(&RuleSignalOutcomeRecord::new(
                later_id.clone(),
                OutcomeHorizon::Five,
                ts(1_794_268_800, 32_400),
                StoredRuleOutcomeState::Resolved(resolved("0.025")),
            ))
            .await
            .expect("성과5"),
        RecordOutcome::Recorded
    );
    assert_eq!(
        repos
            .record_outcome(&RuleSignalOutcomeRecord::new(
                later_id,
                OutcomeHorizon::Twenty,
                ts(1_795_564_800, 32_400),
                StoredRuleOutcomeState::Unavailable(RuleOutcomeUnavailable::MissingBars),
            ))
            .await
            .expect("성과20"),
        RecordOutcome::Recorded
    );
}

fn assert_exported_entries(entries: Vec<RuleSignalExportEntry>) {
    assert_eq!(entries.len(), 3);
    let first = entries.first().expect("첫 번째");
    let second = entries.get(1).expect("두 번째");
    let third = entries.get(2).expect("세 번째");
    assert_eq!(first.symbol().as_str(), "AAPL");
    assert_eq!(first.market(), KnownMarket::Us);
    assert_eq!(first.signal_kind(), RuleSignalKind::S2);
    assert_eq!(first.response(), RuleResponseGroup::Unanswered);
    assert!(
        first
            .outcomes()
            .iter()
            .all(|item| item.outcome() == ExportHorizonOutcome::Pending)
    );

    assert_eq!(second.symbol().as_str(), "000660");
    assert_eq!(second.market(), KnownMarket::Kr);
    assert_eq!(second.signal_kind(), RuleSignalKind::B1);
    assert_eq!(second.response(), RuleResponseGroup::Skipped);
    assert!(
        second
            .outcomes()
            .iter()
            .all(|item| item.outcome() == ExportHorizonOutcome::Pending)
    );

    assert_eq!(third.symbol().as_str(), "005930");
    assert_eq!(third.market(), KnownMarket::Kr);
    assert_eq!(third.signal_kind(), RuleSignalKind::B1);
    assert_eq!(third.response(), RuleResponseGroup::Executed);
    let [five, twenty, sixty] = third.outcomes();
    assert_eq!(
        five.outcome(),
        ExportHorizonOutcome::Resolved(resolved("0.025"))
    );
    assert_eq!(
        twenty.outcome(),
        ExportHorizonOutcome::Unavailable(RuleOutcomeUnavailable::MissingBars)
    );
    assert_eq!(sixty.outcome(), ExportHorizonOutcome::Pending);

    let bundle = RuleSignalExportBundle::new(ts(1_795_600_000, 32_400), entries);
    let json = bundle.to_json();
    for forbidden in [
        "snap-later-secret",
        "snap-skipped-secret",
        "snap-earlier-secret",
        "inst-kr-secret-1",
        "inst-us-secret-2",
        "inst-kr-secret-3",
        "occ-private-7",
        "prop-secret-999",
        "proposal_id",
        "instrument_id",
    ] {
        assert!(!json.as_str().contains(forbidden), "forbidden: {forbidden}");
    }
}

#[test]
fn export_joins_snapshots_outcomes_and_responses_deterministically_without_sensitive_ids() {
    let fixture = Fixture::new();
    let path = DatabasePath::new(fixture.path());
    runtime().block_on(async {
        let shared = SharedDatabase::new();
        let repos = SqliteRepositories::new(shared.clone());
        shared
            .install(Database::open(&path, &key(), &clock()).expect("열기"))
            .await;
        seed_records(&repos).await;
        let entries = repos.export_entries().await.expect("내보내기 조회");
        assert_exported_entries(entries);
    });
}
