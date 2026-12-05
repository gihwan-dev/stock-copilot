use super::{
    JudgmentRoute, PlanSignalJudgment, SignalJudgmentData, SignalJudgmentPlan, SignalRuleFacts,
    judge_signal_rule, judgment_route,
};
use crate::{RetryDelay, SystemFailure, SystemPort, SystemPortError};
use domain::{
    BuyConditionKind, BuyRuleVerdict, Currency, InstrumentId, KnownMarket, Nanosecond,
    NumericInput, OffsetSeconds, Price, RuleJudgement, StopJudgement, Timestamp, TrailingStopLine,
    UnixSeconds,
};
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

fn block_on<F: Future>(future: F) -> F::Output {
    let mut context = Context::from_waker(Waker::noop());
    let mut pinned = Box::pin(future);
    loop {
        match Pin::as_mut(&mut pinned).poll(&mut context) {
            Poll::Ready(value) => return value,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}

fn now() -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(1_796_108_400),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn line() -> TrailingStopLine {
    TrailingStopLine::new(
        Price::parse(&NumericInput::try_new("100").expect("입력"), Currency::Krw)
            .expect("가격")
            .as_money(),
    )
}

fn instrument(text: &str) -> InstrumentId {
    InstrumentId::try_new(text).expect("종목")
}

#[test]
fn breached_stop_routes_to_stop_and_met_buy_to_estimate() {
    let breached = RuleJudgement::from_parts(
        BuyRuleVerdict::Unmet,
        Vec::new(),
        StopJudgement::Breached(line()),
    );
    let bought = RuleJudgement::from_parts(
        BuyRuleVerdict::Met,
        BuyConditionKind::ALL.to_vec(),
        StopJudgement::Unavailable,
    );
    let quiet = RuleJudgement::from_parts(
        BuyRuleVerdict::Unmet,
        Vec::new(),
        StopJudgement::Holding(line()),
    );
    assert_eq!(judgment_route(&breached), JudgmentRoute::Stop);
    assert_eq!(judgment_route(&bought), JudgmentRoute::Estimate);
    assert_eq!(judgment_route(&quiet), JudgmentRoute::Reevaluate);
}

#[test]
fn empty_facts_leave_buy_unmet_and_stop_unavailable() {
    let judged = judge_signal_rule(
        &SignalRuleFacts {
            bars: Vec::new(),
            benchmark: Vec::new(),
            disclosures: Vec::new(),
            entry: None,
        },
        now(),
    );
    assert_eq!(judged.buy(), BuyRuleVerdict::Unmet);
    assert_eq!(judged.stop(), &StopJudgement::Unavailable);
}

struct Fixed;

impl SignalJudgmentData for Fixed {
    fn targets(
        &self,
        _market: KnownMarket,
        _now: Timestamp,
    ) -> impl Future<Output = Result<Vec<InstrumentId>, SystemPortError>> + Send {
        std::future::ready(Ok(vec![instrument("quiet"), instrument("broken")]))
    }

    fn facts(
        &self,
        instrument: &InstrumentId,
        _now: Timestamp,
    ) -> impl Future<Output = Result<SignalRuleFacts, SystemPortError>> + Send {
        std::future::ready(if instrument.as_str() == "broken" {
            Err(SystemPortError::new(
                SystemPort::Repository,
                SystemFailure::Unavailable(RetryDelay::Unknown),
            ))
        } else {
            Ok(SignalRuleFacts {
                bars: Vec::new(),
                benchmark: Vec::new(),
                disclosures: Vec::new(),
                entry: None,
            })
        })
    }
}

#[test]
fn targets_without_a_trigger_are_reevaluated_and_missing_facts_stay_unjudged() {
    let plan = block_on(PlanSignalJudgment { data: &Fixed }.execute(KnownMarket::Kr, now()))
        .expect("계획");
    assert_eq!(
        plan,
        SignalJudgmentPlan {
            stops: Vec::new(),
            estimate: Vec::new(),
            reevaluate: vec![instrument("quiet")],
            unjudged: vec![instrument("broken")],
        }
    );
}
