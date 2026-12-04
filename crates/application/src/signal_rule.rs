use crate::SystemPortError;
use domain::{
    BuyRuleInputs, BuyRuleVerdict, Candle, HoldingEntry, InstrumentId, KnownMarket,
    RiskDisclosureFact, RuleJudgement, StopJudgement, Timestamp, assess_buy_rule,
    assess_trailing_stop,
};
use std::future::Future;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone)]
pub struct SignalRuleFacts {
    pub bars: Vec<Candle>,
    pub benchmark: Vec<Candle>,
    pub disclosures: Vec<RiskDisclosureFact>,
    pub entry: Option<HoldingEntry>,
}

#[must_use]
pub fn judge_signal_rule(facts: &SignalRuleFacts, now: Timestamp) -> RuleJudgement {
    let report = assess_buy_rule(&BuyRuleInputs {
        bars: &facts.bars,
        benchmark: &facts.benchmark,
        disclosures: &facts.disclosures,
        judged_at: now,
    });
    let stop = facts
        .entry
        .as_ref()
        .map(|entry| assess_trailing_stop(&facts.bars, entry));
    RuleJudgement::from_reports(&report, stop)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JudgmentRoute {
    Stop,
    Estimate,
    Reevaluate,
}

#[must_use]
pub const fn judgment_route(judgement: &RuleJudgement) -> JudgmentRoute {
    match (judgement.stop(), judgement.buy()) {
        (StopJudgement::Breached(_), _) => JudgmentRoute::Stop,
        (StopJudgement::Holding(_) | StopJudgement::Unavailable, BuyRuleVerdict::Met) => {
            JudgmentRoute::Estimate
        }
        (StopJudgement::Holding(_) | StopJudgement::Unavailable, BuyRuleVerdict::Unmet) => {
            JudgmentRoute::Reevaluate
        }
    }
}

pub trait SignalJudgmentData: Send + Sync {
    fn targets(
        &self,
        market: KnownMarket,
        now: Timestamp,
    ) -> impl Future<Output = Result<Vec<InstrumentId>, SystemPortError>> + Send;
    fn facts(
        &self,
        instrument: &InstrumentId,
        now: Timestamp,
    ) -> impl Future<Output = Result<SignalRuleFacts, SystemPortError>> + Send;
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SignalJudgmentPlan {
    pub stops: Vec<InstrumentId>,
    pub estimate: Vec<InstrumentId>,
    pub reevaluate: Vec<InstrumentId>,
    pub unjudged: Vec<InstrumentId>,
}

#[derive(Debug)]
pub struct PlanSignalJudgment<'a, D> {
    pub data: &'a D,
}

impl<D: SignalJudgmentData> PlanSignalJudgment<'_, D> {
    pub async fn execute(
        &self,
        market: KnownMarket,
        now: Timestamp,
    ) -> Result<SignalJudgmentPlan, SystemPortError> {
        let mut plan = SignalJudgmentPlan::default();
        for instrument in self.data.targets(market, now).await? {
            let Ok(facts) = self.data.facts(&instrument, now).await else {
                plan.unjudged.push(instrument);
                continue;
            };
            match judgment_route(&judge_signal_rule(&facts, now)) {
                JudgmentRoute::Stop => plan.stops.push(instrument),
                JudgmentRoute::Estimate => plan.estimate.push(instrument),
                JudgmentRoute::Reevaluate => plan.reevaluate.push(instrument),
            }
        }
        Ok(plan)
    }
}
