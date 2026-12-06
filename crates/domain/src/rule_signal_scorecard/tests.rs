use rust_decimal::Decimal;

use super::{
    RuleInterval, RuleResponseGroup, RuleScorecardEntry, RuleSignalScorecard, RuleSnapshotHead,
    RuleSummary, RuleVersionMix, SignalResponse, SignalResponseKind, link_current_snapshot,
    rule_signal_scorecard,
};
use crate::{
    BootstrapSeed, BuySignalOccurrenceId, CalendarDate, CalendarYear, ClientOrderId, DayNumber,
    MonthNumber, Nanosecond, OffsetSeconds, OutcomeHorizon, PerformanceError, ProposalId, Ratio,
    ResolvedRuleOutcome, ResolvedRuleOutcomeParts, RuleOutcomeEntryBasis, RuleOutcomeExitKind,
    RuleOutcomeUnavailable, RuleSignalDirection, RuleSignalSnapshotId, RuleVersion,
    StoredRuleOutcomeState, Timestamp, UnixSeconds,
};

fn day(index: u8) -> CalendarDate {
    let (month, date) = if index < 28 {
        (1_u8, index.wrapping_add(1))
    } else {
        (2_u8, index.wrapping_sub(27))
    };
    CalendarDate::from_parts(
        CalendarYear::new(2026),
        MonthNumber::new(month),
        DayNumber::new(date),
    )
    .expect("날짜")
}

fn ratio(mantissa: i64, scale: u32) -> Ratio {
    Ratio::new(Decimal::new(mantissa, scale))
}

fn resolved(net: Ratio, benchmark: Ratio, excess: Ratio, mae: Ratio) -> StoredRuleOutcomeState {
    StoredRuleOutcomeState::Resolved(ResolvedRuleOutcome::from_parts(ResolvedRuleOutcomeParts {
        entry_date: day(0),
        exit_date: day(1),
        entry_basis: RuleOutcomeEntryBasis::NextTradingDayOpen,
        exit_kind: RuleOutcomeExitKind::Matured,
        net_return: net,
        benchmark_return: benchmark,
        excess_return: excess,
        mae,
    }))
}

fn other_version() -> RuleVersion {
    RuleVersion::try_new("0000000000000000").expect("버전")
}

fn entry(
    direction: RuleSignalDirection,
    signal_day: u8,
    response: Option<SignalResponseKind>,
    outcomes: Vec<(OutcomeHorizon, StoredRuleOutcomeState)>,
) -> RuleScorecardEntry {
    RuleScorecardEntry {
        direction,
        rule_version: RuleVersion::current(),
        signal_date: day(signal_day),
        response,
        outcomes,
    }
}

fn five_day(excess_mantissa: i64) -> Vec<(OutcomeHorizon, StoredRuleOutcomeState)> {
    vec![(
        OutcomeHorizon::Five,
        resolved(
            ratio(excess_mantissa.wrapping_add(10), 3),
            ratio(10, 3),
            ratio(excess_mantissa, 3),
            ratio(20, 3),
        ),
    )]
}

fn card(entries: &[RuleScorecardEntry]) -> RuleSignalScorecard {
    rule_signal_scorecard(entries, &RuleVersion::current(), BootstrapSeed::new(7)).expect("집계")
}

fn snap(id: &str) -> RuleSignalSnapshotId {
    RuleSignalSnapshotId::try_new(id).expect("스냅숏")
}

fn occ(id: &str) -> BuySignalOccurrenceId {
    BuySignalOccurrenceId::try_new(id).expect("발생")
}

fn head(id: &str, occurrence: Option<&str>, direction: RuleSignalDirection) -> RuleSnapshotHead {
    RuleSnapshotHead {
        snapshot_id: snap(id),
        occurrence_id: occurrence.map(occ),
        direction,
    }
}

#[test]
fn buy_signal_links_only_to_the_snapshot_of_its_own_occurrence() {
    let heads = [
        head("s-1", Some("occ-1"), RuleSignalDirection::Buy),
        head("s-2", Some("occ-2"), RuleSignalDirection::Buy),
        head("s-3", None, RuleSignalDirection::Sell),
    ];
    assert_eq!(
        link_current_snapshot(&heads, RuleSignalDirection::Buy, Some(&occ("occ-1"))),
        Some(snap("s-1"))
    );
    assert_eq!(
        link_current_snapshot(&heads, RuleSignalDirection::Buy, Some(&occ("occ-9"))),
        None
    );
    assert_eq!(
        link_current_snapshot(&heads, RuleSignalDirection::Sell, Some(&occ("occ-2"))),
        None
    );
}

#[test]
fn signal_without_occurrence_links_to_the_latest_snapshot_only_when_direction_matches() {
    let heads = [
        head("s-1", None, RuleSignalDirection::Sell),
        head("s-2", Some("occ-2"), RuleSignalDirection::Buy),
    ];
    assert_eq!(
        link_current_snapshot(&heads, RuleSignalDirection::Sell, None),
        None
    );
    assert_eq!(
        link_current_snapshot(&heads, RuleSignalDirection::Buy, None),
        Some(snap("s-2"))
    );
    assert_eq!(
        link_current_snapshot(&[], RuleSignalDirection::Buy, None),
        None
    );
}

#[test]
fn fewer_than_twenty_resolved_signals_hide_the_numbers_but_keep_every_count() {
    let mut entries: Vec<RuleScorecardEntry> = (0_u8..19)
        .map(|index| entry(RuleSignalDirection::Buy, index, None, five_day(30)))
        .collect();
    entries.push(entry(
        RuleSignalDirection::Buy,
        30,
        None,
        vec![(
            OutcomeHorizon::Five,
            StoredRuleOutcomeState::Unavailable(RuleOutcomeUnavailable::TradingHalt),
        )],
    ));
    entries.push(entry(RuleSignalDirection::Buy, 31, None, Vec::new()));
    let scorecard = card(&entries);
    let buy = scorecard.directions().first().expect("매수");
    assert_eq!(buy.direction(), RuleSignalDirection::Buy);
    assert_eq!(*buy.signals().as_usize(), 21);
    let five = buy.horizons().first().expect("5일");
    assert_eq!(five.horizon(), OutcomeHorizon::Five);
    assert_eq!(*five.resolved().as_usize(), 19);
    assert_eq!(*five.unavailable().as_usize(), 1);
    assert_eq!(*five.pending().as_usize(), 1);
    assert_eq!(five.summary(), RuleSummary::TooFew);
    let twenty = buy.horizons().get(1).expect("20일");
    assert_eq!(twenty.horizon(), OutcomeHorizon::Twenty);
    assert_eq!(*twenty.pending().as_usize(), 21);
    assert_eq!(*twenty.resolved().as_usize(), 0);
    let sell = scorecard.directions().get(1).expect("매도");
    assert_eq!(sell.direction(), RuleSignalDirection::Sell);
    assert_eq!(*sell.signals().as_usize(), 0);
    assert_eq!(scorecard.version_mix(), RuleVersionMix::CurrentOnly);
}

#[test]
fn twenty_resolved_signals_show_exact_means_but_no_interval_before_thirty_signal_days() {
    let entries: Vec<RuleScorecardEntry> = (0_u8..20)
        .map(|index| {
            let excess = if index % 2 == 0 { 40 } else { -20 };
            entry(RuleSignalDirection::Buy, index, None, five_day(excess))
        })
        .collect();
    let scorecard = card(&entries);
    let five = scorecard
        .directions()
        .first()
        .and_then(|buy| buy.horizons().first())
        .expect("5일");
    let RuleSummary::Ready(summary) = five.summary() else {
        panic!("20건이면 수치를 보인다");
    };
    assert_eq!(summary.excess().as_decimal(), Decimal::new(10, 3));
    assert_eq!(summary.stock().as_decimal(), Decimal::new(20, 3));
    assert_eq!(summary.benchmark().as_decimal(), Decimal::new(10, 3));
    assert_eq!(summary.mae().as_decimal(), Decimal::new(20, 3));
    assert_eq!(summary.interval(), RuleInterval::NeedsMoreDays);
}

#[test]
fn thirty_signal_days_produce_an_interval_around_the_mean_excess() {
    let entries: Vec<RuleScorecardEntry> = (0_u8..40)
        .map(|index| {
            let excess = if index % 2 == 0 { 50 } else { -10 };
            entry(RuleSignalDirection::Buy, index, None, five_day(excess))
        })
        .collect();
    let scorecard = card(&entries);
    let five = scorecard
        .directions()
        .first()
        .and_then(|buy| buy.horizons().first())
        .expect("5일");
    let RuleSummary::Ready(summary) = five.summary() else {
        panic!("수치");
    };
    assert_eq!(summary.excess().as_decimal(), Decimal::new(20, 3));
    let RuleInterval::Ready { lower, upper } = summary.interval() else {
        panic!("30일 이상이면 구간");
    };
    assert!(lower.as_decimal() < summary.excess().as_decimal());
    assert!(upper.as_decimal() > summary.excess().as_decimal());
    assert!(lower.as_decimal() >= Decimal::new(-10, 3));
    assert!(upper.as_decimal() <= Decimal::new(50, 3));
}

#[test]
fn constant_excess_gives_a_degenerate_interval_at_that_value() {
    let entries: Vec<RuleScorecardEntry> = (0_u8..30)
        .map(|index| entry(RuleSignalDirection::Sell, index, None, five_day(15)))
        .collect();
    let scorecard = card(&entries);
    let five = scorecard
        .directions()
        .get(1)
        .and_then(|sell| sell.horizons().first())
        .expect("5일");
    let RuleSummary::Ready(summary) = five.summary() else {
        panic!("수치");
    };
    assert_eq!(
        summary.interval(),
        RuleInterval::Ready {
            lower: ratio(15, 3),
            upper: ratio(15, 3),
        }
    );
}

#[test]
fn older_rule_versions_are_counted_but_left_out_of_the_numbers() {
    let mut entries: Vec<RuleScorecardEntry> = (0_u8..20)
        .map(|index| entry(RuleSignalDirection::Buy, index, None, five_day(30)))
        .collect();
    let mut old = entry(RuleSignalDirection::Buy, 25, None, five_day(900));
    old.rule_version = other_version();
    entries.push(old.clone());
    entries.push(old);
    let scorecard = card(&entries);
    let buy = scorecard.directions().first().expect("매수");
    assert_eq!(*buy.signals().as_usize(), 20);
    let five = buy.horizons().first().expect("5일");
    assert_eq!(*five.resolved().as_usize(), 20);
    let RuleSummary::Ready(summary) = five.summary() else {
        panic!("수치");
    };
    assert_eq!(summary.excess().as_decimal(), Decimal::new(30, 3));
    let RuleVersionMix::OlderExcluded(older) = scorecard.version_mix() else {
        panic!("이전 버전 표시");
    };
    assert_eq!(*older.as_usize(), 2);
}

#[test]
fn responses_split_into_executed_skipped_and_unanswered_groups() {
    let mut entries: Vec<RuleScorecardEntry> = (0_u8..20)
        .map(|index| {
            entry(
                RuleSignalDirection::Buy,
                index,
                Some(SignalResponseKind::Executed),
                five_day(60),
            )
        })
        .collect();
    entries.push(entry(
        RuleSignalDirection::Buy,
        21,
        Some(SignalResponseKind::Skipped),
        five_day(-40),
    ));
    entries.push(entry(RuleSignalDirection::Buy, 22, None, five_day(0)));
    entries.push(entry(RuleSignalDirection::Buy, 23, None, five_day(0)));
    let scorecard = card(&entries);
    let five = scorecard
        .directions()
        .first()
        .and_then(|buy| buy.horizons().first())
        .expect("5일");
    let groups: Vec<(RuleResponseGroup, usize)> = five
        .responses()
        .iter()
        .map(|score| (score.group(), *score.resolved().as_usize()))
        .collect();
    assert_eq!(
        groups,
        vec![
            (RuleResponseGroup::Executed, 20),
            (RuleResponseGroup::Skipped, 1),
            (RuleResponseGroup::Unanswered, 2),
        ]
    );
    let executed = five.responses().first().expect("실행");
    let RuleSummary::Ready(summary) = executed.summary() else {
        panic!("실행 20건은 수치");
    };
    assert_eq!(summary.excess().as_decimal(), Decimal::new(60, 3));
    assert_eq!(
        five.responses().get(1).expect("건너뜀").summary(),
        RuleSummary::TooFew
    );
    let RuleSummary::Ready(all) = five.summary() else {
        panic!("전체 23건");
    };
    assert_eq!(
        all.excess().as_decimal(),
        Decimal::new(1160, 3)
            .checked_div(Decimal::from(23_u8))
            .expect("나눗셈")
    );
}

#[derive(Clone, Copy)]
enum Huge {
    Net,
    Benchmark,
    Excess,
    Mae,
    BeyondInterval,
}

#[derive(Clone, Copy)]
enum Spread {
    AllExecuted,
    AcrossGroups,
}

fn overflowing(huge: Huge, spread: Spread) -> Vec<RuleScorecardEntry> {
    let normal = ratio(10, 3);
    let big = Ratio::new(Decimal::MAX);
    let pick = |field: Huge| match (huge, field) {
        (Huge::Net, Huge::Net)
        | (Huge::Benchmark, Huge::Benchmark)
        | (Huge::Excess, Huge::Excess)
        | (Huge::Mae, Huge::Mae) => big,
        (Huge::BeyondInterval, Huge::Excess) => Ratio::new(Decimal::new(2_000_000_000_000, 0)),
        _ => normal,
    };
    (0_u8..20)
        .map(|index| {
            let response = match (spread, index % 3) {
                (Spread::AllExecuted, _) | (Spread::AcrossGroups, 0) => {
                    Some(SignalResponseKind::Executed)
                }
                (Spread::AcrossGroups, 1) => Some(SignalResponseKind::Skipped),
                (Spread::AcrossGroups, _) => None,
            };
            entry(
                RuleSignalDirection::Buy,
                index,
                response,
                vec![(
                    OutcomeHorizon::Five,
                    resolved(
                        pick(Huge::Net),
                        pick(Huge::Benchmark),
                        pick(Huge::Excess),
                        pick(Huge::Mae),
                    ),
                )],
            )
        })
        .collect()
}

#[test]
fn an_overflowing_mean_or_interval_is_an_arithmetic_error_not_a_number() {
    for huge in [
        Huge::Net,
        Huge::Benchmark,
        Huge::Excess,
        Huge::Mae,
        Huge::BeyondInterval,
    ] {
        for spread in [Spread::AllExecuted, Spread::AcrossGroups] {
            assert_eq!(
                rule_signal_scorecard(
                    &overflowing(huge, spread),
                    &RuleVersion::current(),
                    BootstrapSeed::new(7),
                ),
                Err(PerformanceError::Arithmetic)
            );
        }
    }
}

#[test]
fn a_recorded_response_keeps_its_kind_proposal_and_time() {
    let at = Timestamp::from_parts(
        UnixSeconds::new(1_795_564_800),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각");
    let proposal = ProposalId::new(ClientOrderId::try_new("p-005930-1").expect("제안"));
    let executed = SignalResponse::new(
        snap("s-1"),
        SignalResponseKind::Executed,
        Some(proposal.clone()),
        at,
    );
    assert_eq!(executed.snapshot_id(), &snap("s-1"));
    assert_eq!(executed.kind(), SignalResponseKind::Executed);
    assert_eq!(executed.proposal(), Some(&proposal));
    assert_eq!(executed.responded_at(), at);
    let skipped = SignalResponse::new(snap("s-2"), SignalResponseKind::Skipped, None, at);
    assert_eq!(skipped.kind(), SignalResponseKind::Skipped);
    assert_eq!(skipped.proposal(), None);
}
