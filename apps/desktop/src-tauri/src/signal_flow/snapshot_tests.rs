use super::{CapturedRule, SnapshotTarget, rule_snapshot};
use domain::{
    BuyRuleInputs, CalibrationEstimateId, EstimateAssignments, InstrumentId, IssuedEstimateTaskId,
    KnownMarket, Nanosecond, OffsetSeconds, RuleSignalDirection, RuleVersion, Symbol, Timestamp,
    UnixSeconds, measure_rule_signal,
};
use testkit_ports::estimate_fixtures::{sample_cost_eligible_task, sample_daily_candles};

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

fn task_id(name: &str) -> IssuedEstimateTaskId {
    let issued = EstimateAssignments::default()
        .issue(
            CalibrationEstimateId::try_new(name).expect("ID"),
            String::from("run"),
            sample_cost_eligible_task().expect("과제"),
        )
        .expect("발급");
    issued.entries().first().expect("과제").id().clone()
}

fn captured(task: &IssuedEstimateTaskId) -> CapturedRule {
    let bars = sample_daily_candles(80).expect("일봉");
    CapturedRule {
        task_id: task.clone(),
        market: KnownMarket::Kr,
        symbol: Symbol::try_new("005930").expect("코드"),
        assessment: measure_rule_signal(
            &BuyRuleInputs {
                bars: &bars,
                benchmark: &bars,
                disclosures: &[],
                judged_at: at(1_781_000_000),
            },
            None,
        ),
    }
}

fn target(
    instrument: &InstrumentId,
    direction: RuleSignalDirection,
    now: Timestamp,
) -> SnapshotTarget<'_> {
    SnapshotTarget {
        instrument,
        direction,
        occurrence: None,
        now,
    }
}

#[test]
fn captured_rule_becomes_a_snapshot_only_for_the_same_task() {
    let task = task_id("task-a");
    let instrument = InstrumentId::try_new("kr:005930").expect("종목");
    let now = at(1_781_000_000);
    let snapshot = rule_snapshot(
        Some(captured(&task)),
        &task,
        &target(&instrument, RuleSignalDirection::Sell, now),
    )
    .expect("스냅숏");
    assert_eq!(snapshot.direction(), RuleSignalDirection::Sell);
    assert_eq!(snapshot.market(), KnownMarket::Kr);
    assert_eq!(snapshot.symbol(), &Symbol::try_new("005930").expect("코드"));
    assert_eq!(snapshot.instrument(), &instrument);
    assert_eq!(snapshot.raised_at(), now);
    assert_eq!(snapshot.occurrence_id(), None);
    assert_eq!(snapshot.rule_version(), &RuleVersion::current());
    assert!(snapshot.snapshot_id().as_str().ends_with("-sell"));
    let buy = rule_snapshot(
        Some(captured(&task)),
        &task,
        &target(&instrument, RuleSignalDirection::Buy, now),
    )
    .expect("매수 스냅숏");
    assert!(buy.snapshot_id().as_str().ends_with("-buy"));
    assert_ne!(buy.snapshot_id(), snapshot.snapshot_id());
    assert_eq!(
        rule_snapshot(
            Some(captured(&task_id("task-other"))),
            &task,
            &target(&instrument, RuleSignalDirection::Buy, now),
        ),
        None
    );
    assert_eq!(
        rule_snapshot(
            None,
            &task,
            &target(&instrument, RuleSignalDirection::Buy, now),
        ),
        None
    );
}
