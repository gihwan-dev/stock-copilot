use std::sync::Arc;

use application::{GetScorecardError, ScorecardView};
use domain::{
    AdjustmentBasis, AiProbability, AiProbabilityInput, CalibrationEstimateId, CalibrationKey,
    CalibrationModel, CandlePeriod, EstimateOutcome, Horizon, HorizonSelection, InstrumentId,
    ModelIdentityPart, Nanosecond, NumericInput, OffsetSeconds, OutcomeReturnSummary, Ratio,
    SavedEstimateOutcome, SavedOutcomeAdjustment, SavedOutcomeEvidence, ScorecardObservation,
    ScorecardPromptId, Scorecards, TimeInterval, Timestamp, UnixSeconds,
};

use super::{
    ScorecardIpcState, ScorecardSource, UiScorecardEdge, UiScorecardVerdict, load_scorecard_view,
};
use crate::ipc::state::BoxFuture;

fn ts(day: i64) -> Timestamp {
    let seconds = 1_767_225_600_i64
        .checked_add(day.checked_mul(86_400).expect("일"))
        .expect("초");
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

fn ratio(raw: &str) -> Ratio {
    Ratio::parse(&NumericInput::try_new(raw).expect("입력")).expect("비율")
}

#[derive(Clone, Copy)]
enum ClusterDays {
    Distinct,
    Single,
}

#[derive(Clone, Copy)]
enum ReturnProfile {
    Positive,
    Negative,
    Unconfirmed,
}

fn profile_returns(
    profile: ReturnProfile,
    index: i64,
) -> (&'static str, &'static str, &'static str) {
    match profile {
        ReturnProfile::Positive => ("0.042", "0.015", "0.027"),
        ReturnProfile::Negative => ("-0.025", "0.015", "-0.040"),
        ReturnProfile::Unconfirmed => {
            if index.rem_euclid(2) == 0 {
                ("0.060", "0.010", "0.050")
            } else {
                ("-0.020", "0.010", "-0.030")
            }
        }
    }
}

fn observations(
    count: i64,
    cluster_days: ClusterDays,
    profile: ReturnProfile,
) -> Vec<ScorecardObservation> {
    let key = CalibrationKey::new(
        CalibrationModel::new(
            ModelIdentityPart::try_new("anthropic").expect("제공자"),
            ModelIdentityPart::try_new("claude-opus").expect("모델"),
            ModelIdentityPart::try_new("4").expect("버전"),
        ),
        Horizon::new(HorizonSelection::FewDays),
    );
    let prompt = ScorecardPromptId::try_new("p1").expect("프롬프트");
    let prob =
        AiProbability::parse(&AiProbabilityInput::try_new("65").expect("확률 입력")).expect("확률");
    (0_i64..count)
        .map(|index| {
            let start = ts(10_i64.checked_add(index).expect("시작"));
            let end = ts(11_i64.checked_add(index).expect("끝"));
            let cluster_day = match cluster_days {
                ClusterDays::Distinct => start.offset_calendar_date(),
                ClusterDays::Single => ts(10).offset_calendar_date(),
            };
            let (signal_str, bench_str, excess_str) = profile_returns(profile, index);
            let outcome = EstimateOutcome::restore_from_saved_state(SavedEstimateOutcome::Success(
                SavedOutcomeEvidence {
                    instrument: InstrumentId::try_new(&format!("kr-{index}")).expect("종목"),
                    interval: TimeInterval::try_new(start, end).expect("구간"),
                    horizon: Horizon::new(HorizonSelection::FewDays),
                    at: end,
                    period: Some(CandlePeriod::Daily),
                    adjustment: SavedOutcomeAdjustment {
                        instrument: InstrumentId::try_new(&format!("kr-{index}")).expect("종목"),
                        reference_at: start,
                        basis: AdjustmentBasis::new(end),
                        ratios: Vec::new(),
                    },
                },
            ))
            .expect("복원")
            .with_return_summary(OutcomeReturnSummary::new(
                ratio(signal_str),
                ratio(bench_str),
                ratio(excess_str),
                cluster_day,
            ))
            .expect("수익 첨부");
            ScorecardObservation::try_new(
                CalibrationEstimateId::try_new(&format!("est-{index}")).expect("ID"),
                key.clone(),
                prompt.clone(),
                prob,
                outcome,
            )
            .expect("관측")
        })
        .collect()
}

struct ReadySource(Scorecards);

impl ScorecardSource for ReadySource {
    fn load(&self) -> BoxFuture<'_, Result<ScorecardView, GetScorecardError>> {
        let cards = self.0.clone();
        Box::pin(async move { Ok(ScorecardView::Cards(cards)) })
    }
}

#[test]
fn ready_combination_with_thirty_days_exposes_return_fields_and_edge_direction() {
    let positive_cards = Scorecards::calculate(
        &observations(30, ClusterDays::Distinct, ReturnProfile::Positive),
        ts(200),
    )
    .expect("우위 계산");
    let positive_view = tauri::async_runtime::block_on(load_scorecard_view(&ScorecardIpcState(
        Arc::new(ReadySource(positive_cards)),
    )))
    .expect("우위 로드");
    assert_eq!(positive_view.combinations.len(), 1);
    let combo = &positive_view.combinations[0];
    assert_eq!(combo.verdict, UiScorecardVerdict::Ready);
    assert_eq!(combo.signal_return.as_deref(), Some("4.2"));
    assert_eq!(combo.benchmark_return.as_deref(), Some("1.5"));
    assert_eq!(combo.interval_low.as_deref(), Some("2.7"));
    assert_eq!(combo.interval_high.as_deref(), Some("2.7"));
    assert_eq!(combo.interval_edge, Some(UiScorecardEdge::Positive));

    let unconfirmed_cards = Scorecards::calculate(
        &observations(30, ClusterDays::Distinct, ReturnProfile::Unconfirmed),
        ts(200),
    )
    .expect("미확인 계산");
    let unconfirmed_view = tauri::async_runtime::block_on(load_scorecard_view(&ScorecardIpcState(
        Arc::new(ReadySource(unconfirmed_cards)),
    )))
    .expect("미확인 로드");
    assert_eq!(
        unconfirmed_view.combinations[0].interval_edge,
        Some(UiScorecardEdge::Unconfirmed)
    );

    let negative_cards = Scorecards::calculate(
        &observations(30, ClusterDays::Distinct, ReturnProfile::Negative),
        ts(200),
    )
    .expect("열위 계산");
    let negative_view = tauri::async_runtime::block_on(load_scorecard_view(&ScorecardIpcState(
        Arc::new(ReadySource(negative_cards)),
    )))
    .expect("열위 로드");
    assert_eq!(
        negative_view.combinations[0].interval_edge,
        Some(UiScorecardEdge::Negative)
    );
}

#[test]
fn pending_combination_below_thirty_omits_all_return_and_edge_fields() {
    let cards = Scorecards::calculate(
        &observations(29, ClusterDays::Distinct, ReturnProfile::Positive),
        ts(200),
    )
    .expect("계산");
    let state = ScorecardIpcState(Arc::new(ReadySource(cards)));
    let view = tauri::async_runtime::block_on(load_scorecard_view(&state)).expect("로드");
    assert_eq!(view.combinations.len(), 1);
    let combo = &view.combinations[0];
    assert_eq!(combo.verdict, UiScorecardVerdict::Pending);
    assert_eq!(combo.signal_return, None);
    assert_eq!(combo.benchmark_return, None);
    assert_eq!(combo.interval_low, None);
    assert_eq!(combo.interval_high, None);
    assert_eq!(combo.interval_edge, None);
    let serialized = serde_json::to_value(combo).expect("직렬화");
    assert!(serialized.get("signal_return").is_none());
    assert!(serialized.get("benchmark_return").is_none());
    assert!(serialized.get("interval_low").is_none());
    assert!(serialized.get("interval_high").is_none());
    assert!(serialized.get("interval_edge").is_none());
}

#[test]
fn ready_combination_with_single_cluster_day_exposes_means_but_omits_interval_and_edge() {
    let cards = Scorecards::calculate(
        &observations(30, ClusterDays::Single, ReturnProfile::Positive),
        ts(200),
    )
    .expect("계산");
    let state = ScorecardIpcState(Arc::new(ReadySource(cards)));
    let view = tauri::async_runtime::block_on(load_scorecard_view(&state)).expect("로드");
    let combo = &view.combinations[0];
    assert_eq!(combo.verdict, UiScorecardVerdict::Ready);
    assert_eq!(combo.signal_return.as_deref(), Some("4.2"));
    assert_eq!(combo.benchmark_return.as_deref(), Some("1.5"));
    assert_eq!(combo.interval_low, None);
    assert_eq!(combo.interval_high, None);
    assert_eq!(combo.interval_edge, None);
}
