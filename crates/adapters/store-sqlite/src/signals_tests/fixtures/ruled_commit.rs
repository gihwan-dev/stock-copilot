use super::{
    TaskBundle, build_buy_signal, build_sell_signal, build_task_bundle, master_classifications,
    money, qty, seed_submission, shifted_us, us_calendars, us_price, usd_krw_rate, web_sources,
    zero_cost_facts,
};
use crate::tests::{Fixture, clock, key, runtime};
use crate::{
    Database, DatabasePath, EstimateStore, SharedDatabase, SignalStore, SqliteRepositories,
};
use application::{
    AiRunId, EvaluateSignalInputs, EvaluateSignalOutcome, EvaluateSignals, EventBus,
    ReasoningEffort, SignalEvaluationData, SignalRepository, SignalRestorationBasis,
    SystemPortError,
};
use domain::{
    AcquisitionPrice, BuyConditionKind, BuyRuleVerdict, BuySignalOccurrenceId, BuyingPower,
    Currency, EstimateSubmissionRecord, HistoricalSignal, Holding, HoldingObservation,
    InvestorProfile, OrderSide, Policy, Portfolio, RuleJudgement, SignalRule, SignalSubmission,
    StopJudgement, Timestamp, TrailingStopLine,
};
use std::future::Future;

pub(super) struct RuledInputs {
    inputs: EvaluateSignalInputs,
    rule: SignalRule,
}

impl SignalEvaluationData for RuledInputs {
    fn inputs(
        &self,
        _record: &EstimateSubmissionRecord<AiRunId, ReasoningEffort>,
        _now: Timestamp,
    ) -> impl Future<Output = Result<EvaluateSignalInputs, SystemPortError>> + Send {
        std::future::ready(Ok(self.inputs.clone()))
    }

    fn rule(
        &self,
        _record: &EstimateSubmissionRecord<AiRunId, ReasoningEffort>,
        _now: Timestamp,
    ) -> impl Future<Output = Result<SignalRule, SystemPortError>> + Send {
        std::future::ready(Ok(self.rule.clone()))
    }
}

pub(super) fn held_portfolio(bundle: &TaskBundle) -> Portfolio {
    let holding = Holding::new(
        bundle.master.order_instrument().expect("주문 종목"),
        qty("5"),
        AcquisitionPrice::try_new(money("90", Currency::Usd)).expect("매입가"),
        HoldingObservation::new(Some(us_price("100")), None, shifted_us(61, 21_603)),
    )
    .expect("보유");
    Portfolio::new(
        vec![holding],
        BuyingPower::new(money("1000000", Currency::Krw), shifted_us(61, 21_603)),
        BuyingPower::new(money("0", Currency::Usd), shifted_us(61, 21_603)),
    )
    .expect("잔고")
}

fn cash_portfolio() -> Portfolio {
    Portfolio::new(
        Vec::new(),
        BuyingPower::new(money("10000000", Currency::Krw), shifted_us(61, 21_603)),
        BuyingPower::new(money("0", Currency::Usd), shifted_us(61, 21_603)),
    )
    .expect("잔고")
}

pub(super) fn ruled(
    bundle: &TaskBundle,
    portfolio: Portfolio,
    side: OrderSide,
    rule: SignalRule,
) -> RuledInputs {
    let rate = usd_krw_rate();
    let (assignments, security) = master_classifications(&bundle.master);
    let (commission, tax) = zero_cost_facts();
    RuledInputs {
        inputs: EvaluateSignalInputs {
            calibration: Some(bundle.calibration.clone()),
            calibration_head: Some(bundle.calibration.through().clone()),
            valuation: Some(portfolio.evaluate(Some(rate))),
            policy: Policy::new(InvestorProfile::default()),
            assignments,
            security,
            target_price: Some(
                bundle
                    .master
                    .price_observation_for(side, us_price("100"), shifted_us(61, 21_603))
                    .expect("시세"),
            ),
            calendars: us_calendars(),
            quantity_costs: None,
            restoration: Some(SignalRestorationBasis {
                master: bundle.master.clone(),
                holding_masters: Vec::new(),
                estimate: bundle.stored_estimate.clone(),
                commission,
                tax,
                maturity: super::at_us(70),
                portfolio: Some(portfolio),
                rate: Some(rate),
            }),
        },
        rule,
    }
}

fn evaluate_ruled(
    bundle: &TaskBundle,
    submission: SignalSubmission,
    data: &RuledInputs,
) -> (EvaluateSignalOutcome, Option<HistoricalSignal>) {
    let dir = Fixture::new();
    let database = Database::open(&DatabasePath::new(dir.path()), &key(), &clock()).expect("DB");
    runtime().block_on(async {
        let issued = seed_submission(
            &EstimateStore::new(&database),
            &SignalStore::new(&database),
            "ruled-task",
            bundle,
            submission,
        )
        .await;
        SignalStore::new(&database)
            .save_sources(&issued, &web_sources().1)
            .await
            .expect("출처");
        let shared = SharedDatabase::new();
        assert!(shared.install(database).await.is_none());
        let store = SqliteRepositories::new(shared);
        let instrument = &bundle.master.row().instrument_id;
        let outcome = EvaluateSignals::new(&store, data, &EventBus::default())
            .execute(
                instrument,
                shifted_us(61, 21_604),
                BuySignalOccurrenceId::try_new("occ-ruled").expect("카드"),
            )
            .await
            .expect("규칙 신호 평가");
        let current = store
            .snapshot(instrument)
            .await
            .expect("조회")
            .current
            .map(|entry| entry.signal);
        (outcome, current)
    })
}

#[test]
fn breached_trailing_stop_commits_a_sell_signal_through_sqlite() {
    let bundle = build_task_bundle("ruled-sell", "MSFT", OrderSide::Sell);
    let (submission, _, _) = build_sell_signal(&bundle, "10", "5");
    let rule = SignalRule::Conditions(RuleJudgement::from_parts(
        BuyRuleVerdict::Unmet,
        Vec::new(),
        StopJudgement::Breached(TrailingStopLine::new(money("95", Currency::Usd))),
    ));
    let data = ruled(&bundle, held_portfolio(&bundle), OrderSide::Sell, rule);
    let (outcome, current) = evaluate_ruled(&bundle, submission, &data);
    let EvaluateSignalOutcome::Applied { reason, .. } = outcome else {
        panic!("평가 결과 {outcome:?}");
    };
    assert_eq!(reason, None, "손절선 이탈 매도 신호");
    let Some(HistoricalSignal::Sell(_)) = current else {
        panic!("저장된 매도 신호 {current:?}");
    };
}

#[test]
fn met_buy_conditions_commit_a_buy_signal_through_sqlite() {
    let bundle = build_task_bundle("ruled-buy", "NVDA", OrderSide::Buy);
    let submission = build_buy_signal(&bundle, "occ-fixture").submission;
    let rule = SignalRule::Conditions(RuleJudgement::from_parts(
        BuyRuleVerdict::Met,
        vec![BuyConditionKind::CloseAboveLongAverage],
        StopJudgement::Unavailable,
    ));
    let data = ruled(&bundle, cash_portfolio(), OrderSide::Buy, rule);
    let (outcome, current) = evaluate_ruled(&bundle, submission, &data);
    let EvaluateSignalOutcome::Applied { reason, .. } = outcome else {
        panic!("평가 결과 {outcome:?}");
    };
    assert_eq!(reason, None, "조건 충족 매수 신호");
    let Some(HistoricalSignal::Buy(_)) = current else {
        panic!("저장된 매수 신호 {current:?}");
    };
}
