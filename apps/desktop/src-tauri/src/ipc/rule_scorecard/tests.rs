use std::fs;
use std::path::Path;
use std::sync::Arc;

use application::{RetryDelay, RuleScorecardError, RuleScorecardView, SystemFailure, SystemPort};
use domain::{
    BootstrapSeed, CalendarDate, CalendarYear, DayNumber, MonthNumber, NumericInput,
    OutcomeHorizon, Ratio, ResolvedRuleOutcome, ResolvedRuleOutcomeParts, RuleOutcomeEntryBasis,
    RuleOutcomeExitKind, RuleOutcomeUnavailable, RuleScorecardEntry, RuleSignalDirection,
    RuleVersion, SignalResponseKind, StoredRuleOutcomeState, rule_signal_scorecard,
};
use tauri::test::{mock_builder, mock_context, noop_assets};

use super::{
    GetRuleSignalScorecardRequest, RuleScorecardIpcState, RuleScorecardScope, RuleScorecardSource,
    UiRuleReadiness, UiRuleScorecardStatus, get_rule_signal_scorecard, to_rule_scorecard,
};
use crate::ipc::error::IpcErrorKind;
use crate::ipc::state::BoxFuture;

fn day(number: u8) -> CalendarDate {
    let (month, date) = if number < 28 {
        (10_u8, number.wrapping_add(1))
    } else {
        (11_u8, number.wrapping_sub(27))
    };
    CalendarDate::from_parts(
        CalendarYear::new(2026),
        MonthNumber::new(month),
        DayNumber::new(date),
    )
    .expect("날짜")
}

fn ratio(text: &str) -> Ratio {
    Ratio::parse(&NumericInput::try_new(text).expect("입력")).expect("비율")
}

fn resolved(excess: &str) -> StoredRuleOutcomeState {
    StoredRuleOutcomeState::Resolved(ResolvedRuleOutcome::from_parts(ResolvedRuleOutcomeParts {
        entry_date: day(0),
        exit_date: day(1),
        entry_basis: RuleOutcomeEntryBasis::NextTradingDayOpen,
        exit_kind: RuleOutcomeExitKind::Matured,
        net_return: ratio("0.02"),
        benchmark_return: ratio("0.005"),
        excess_return: ratio(excess),
        mae: ratio("0.031"),
    }))
}

fn entries() -> Vec<RuleScorecardEntry> {
    let mut list: Vec<RuleScorecardEntry> = (0_u8..20)
        .map(|index| RuleScorecardEntry {
            direction: RuleSignalDirection::Buy,
            rule_version: RuleVersion::current(),
            signal_date: day(index),
            response: match index % 3 {
                0 => Some(SignalResponseKind::Executed),
                1 => Some(SignalResponseKind::Skipped),
                _ => None,
            },
            outcomes: vec![(
                OutcomeHorizon::Five,
                resolved(if index % 2 == 0 { "0.025" } else { "0.005" }),
            )],
        })
        .collect();
    list.push(RuleScorecardEntry {
        direction: RuleSignalDirection::Sell,
        rule_version: RuleVersion::current(),
        signal_date: day(21),
        response: None,
        outcomes: vec![(
            OutcomeHorizon::Five,
            StoredRuleOutcomeState::Unavailable(RuleOutcomeUnavailable::MissingBars),
        )],
    });
    list.push(RuleScorecardEntry {
        direction: RuleSignalDirection::Buy,
        rule_version: RuleVersion::try_new("0123456789abcdef").expect("버전"),
        signal_date: day(22),
        response: None,
        outcomes: Vec::new(),
    });
    list
}

fn ready_view() -> RuleScorecardView {
    RuleScorecardView::Ready(
        rule_signal_scorecard(&entries(), &RuleVersion::current(), BootstrapSeed::new(1))
            .expect("집계"),
    )
}

fn broken() -> RuleScorecardError {
    RuleScorecardError::Storage(application::SystemPortError::new(
        SystemPort::Repository,
        SystemFailure::Unavailable(RetryDelay::Unknown),
    ))
}

struct Fixed(fn() -> Result<RuleScorecardView, RuleScorecardError>);

impl RuleScorecardSource for Fixed {
    fn load(&self) -> BoxFuture<'_, Result<RuleScorecardView, RuleScorecardError>> {
        Box::pin(std::future::ready((self.0)()))
    }
}

fn request() -> GetRuleSignalScorecardRequest {
    GetRuleSignalScorecardRequest {
        scope: RuleScorecardScope::All,
    }
}

#[test]
fn ready_scorecard_matches_the_recorded_response() {
    let shown = to_rule_scorecard(Ok(ready_view())).expect("성적표");
    let mut actual = serde_json::to_string_pretty(&shown).expect("직렬화");
    actual.push('\n');
    let recorded = fs::read_to_string(Path::new("ipc/responses/get_rule_signal_scorecard.json"))
        .expect("기록된 응답");
    assert_eq!(recorded, actual);
}

#[test]
fn twenty_resolved_signals_show_numbers_but_small_groups_do_not() {
    let shown = to_rule_scorecard(Ok(ready_view())).expect("성적표");
    let buy = shown.rules.first().expect("매수");
    let five = buy.horizons.first().expect("5일");
    assert_eq!(five.resolved, "20");
    assert_eq!(five.summary.readiness, UiRuleReadiness::Ready);
    assert_eq!(five.summary.excess.as_deref(), Some("1.5"));
    assert_eq!(five.summary.interval, None);
    assert!(
        five.responses
            .iter()
            .all(|group| group.summary.readiness == UiRuleReadiness::TooFew
                && group.summary.excess.is_none())
    );
    let twenty = buy.horizons.get(1).expect("20일");
    assert_eq!(twenty.pending, "20");
    assert_eq!(twenty.summary.readiness, UiRuleReadiness::TooFew);
    assert_eq!(twenty.summary.stock, None);
    assert_eq!(shown.older, "1");
}

#[test]
fn no_snapshots_is_an_empty_view_and_read_failures_are_errors() {
    let empty = to_rule_scorecard(Ok(RuleScorecardView::NoSignals)).expect("빈 성적표");
    assert_eq!(empty.status, UiRuleScorecardStatus::Empty);
    assert_eq!(empty.rules, Vec::new());
    assert_eq!(empty.minimum, "20");
    let failed = to_rule_scorecard(Err(broken())).expect_err("읽기 실패");
    assert_eq!(failed.kind, IpcErrorKind::Retryable);
    let bug = to_rule_scorecard(Err(RuleScorecardError::Arithmetic(
        domain::PerformanceError::Arithmetic,
    )))
    .expect_err("계산 실패");
    assert_eq!(bug.kind, IpcErrorKind::Bug);
}

#[test]
fn command_reads_the_managed_source_and_refuses_without_it() {
    let app = mock_builder()
        .build(mock_context(noop_assets()))
        .expect("mock app");
    let missing =
        tauri::async_runtime::block_on(get_rule_signal_scorecard(app.handle().clone(), request()))
            .expect_err("상태 없음");
    assert_eq!(missing.kind, IpcErrorKind::NoData);
    let _managed = tauri::Manager::manage(
        &app,
        RuleScorecardIpcState::from_source(Arc::new(Fixed(|| Ok(RuleScorecardView::NoSignals)))),
    );
    let shown =
        tauri::async_runtime::block_on(get_rule_signal_scorecard(app.handle().clone(), request()))
            .expect("성적표");
    assert_eq!(shown.status, UiRuleScorecardStatus::Empty);
    let _refused =
        serde_json::from_str::<GetRuleSignalScorecardRequest>(r#"{"scope":"all","extra":1}"#)
            .expect_err("모르는 필드");
}
