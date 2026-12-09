use std::sync::Arc;

use application::{GetScorecardError, ScorecardView};
use domain::{
    AdjustmentBasis, AiProbability, AiProbabilityInput, CalibrationEstimateId, CalibrationKey,
    CalibrationModel, CandlePeriod, EstimateOutcome, Horizon, HorizonSelection, InstrumentId,
    ModelIdentityPart, Nanosecond, NumericInput, OffsetSeconds, OutcomeReturnSummary, Ratio,
    SavedEstimateOutcome, SavedOutcomeAdjustment, SavedOutcomeEvidence, ScorecardObservation,
    ScorecardPromptId, Scorecards, TimeInterval, Timestamp, UnixSeconds,
};

use super::{ScorecardIpcState, ScorecardSource, UiScorecardVerdict, load_scorecard_view};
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

fn observations(count: i64, cluster_days: ClusterDays) -> Vec<ScorecardObservation> {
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
                ratio("0.042"),
                ratio("0.015"),
                ratio("0.027"),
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
fn ready_combination_with_thirty_days_exposes_all_four_return_fields() {
    let cards =
        Scorecards::calculate(&observations(30, ClusterDays::Distinct), ts(200)).expect("계산");
    let state = ScorecardIpcState(Arc::new(ReadySource(cards)));
    let view = tauri::async_runtime::block_on(load_scorecard_view(&state)).expect("로드");
    assert_eq!(view.combinations.len(), 1);
    let combo = &view.combinations[0];
    assert_eq!(combo.verdict, UiScorecardVerdict::Ready);
    assert_eq!(combo.signal_return.as_deref(), Some("4.2"));
    assert_eq!(combo.benchmark_return.as_deref(), Some("1.5"));
    assert_eq!(combo.interval_low.as_deref(), Some("2.7"));
    assert_eq!(combo.interval_high.as_deref(), Some("2.7"));
}

#[test]
fn pending_combination_below_thirty_omits_all_four_return_fields() {
    let cards =
        Scorecards::calculate(&observations(29, ClusterDays::Distinct), ts(200)).expect("계산");
    let state = ScorecardIpcState(Arc::new(ReadySource(cards)));
    let view = tauri::async_runtime::block_on(load_scorecard_view(&state)).expect("로드");
    assert_eq!(view.combinations.len(), 1);
    let combo = &view.combinations[0];
    assert_eq!(combo.verdict, UiScorecardVerdict::Pending);
    assert_eq!(combo.signal_return, None);
    assert_eq!(combo.benchmark_return, None);
    assert_eq!(combo.interval_low, None);
    assert_eq!(combo.interval_high, None);
    let serialized = serde_json::to_value(combo).expect("직렬화");
    assert!(serialized.get("signal_return").is_none());
    assert!(serialized.get("benchmark_return").is_none());
    assert!(serialized.get("interval_low").is_none());
    assert!(serialized.get("interval_high").is_none());
}

#[test]
fn ready_combination_with_single_cluster_day_exposes_means_but_omits_interval() {
    let cards =
        Scorecards::calculate(&observations(30, ClusterDays::Single), ts(200)).expect("계산");
    let state = ScorecardIpcState(Arc::new(ReadySource(cards)));
    let view = tauri::async_runtime::block_on(load_scorecard_view(&state)).expect("로드");
    let combo = &view.combinations[0];
    assert_eq!(combo.verdict, UiScorecardVerdict::Ready);
    assert_eq!(combo.signal_return.as_deref(), Some("4.2"));
    assert_eq!(combo.benchmark_return.as_deref(), Some("1.5"));
    assert_eq!(combo.interval_low, None);
    assert_eq!(combo.interval_high, None);
}
