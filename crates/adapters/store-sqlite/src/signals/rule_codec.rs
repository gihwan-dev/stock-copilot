use crate::estimates::codec::{Decoder, Encoder, invalid, put_money, take_money};
use domain::{
    BuyConditionKind, BuyRuleVerdict, RuleJudgement, SignalRule, StopJudgement, TrailingStopLine,
};

const RULE_TAG: &str = "rule_v1";

const fn condition_code(kind: BuyConditionKind) -> &'static str {
    match kind {
        BuyConditionKind::CloseAboveLongAverage => "close_above_long_average",
        BuyConditionKind::ShortAverageAboveLong => "short_average_above_long",
        BuyConditionKind::NearYearHigh => "near_year_high",
        BuyConditionKind::IndexOutperformance => "index_outperformance",
        BuyConditionKind::SqueezeBreakout => "squeeze_breakout",
        BuyConditionKind::NoRiskDisclosure => "no_risk_disclosure",
    }
}

fn condition_of(code: &str) -> rusqlite::Result<BuyConditionKind> {
    BuyConditionKind::ALL
        .into_iter()
        .find(|kind| condition_code(*kind) == code)
        .ok_or_else(|| invalid(()))
}

pub(super) fn put_rule(out: &mut Encoder, rule: &SignalRule) {
    let SignalRule::Conditions(judgement) = rule else {
        return;
    };
    out.push(RULE_TAG);
    out.push(match judgement.buy() {
        BuyRuleVerdict::Met => "met",
        BuyRuleVerdict::Unmet => "unmet",
    });
    out.push_usize(judgement.met().len());
    for kind in judgement.met() {
        out.push(condition_code(*kind));
    }
    match judgement.stop() {
        StopJudgement::Breached(line) => {
            out.push("breached");
            put_money(out, line.as_money());
        }
        StopJudgement::Holding(line) => {
            out.push("holding");
            put_money(out, line.as_money());
        }
        StopJudgement::Unavailable => out.push("unavailable"),
    }
}

pub(super) fn take_rule(input: &mut Decoder<'_>) -> rusqlite::Result<SignalRule> {
    if !input.take_tag(RULE_TAG)? {
        return Ok(SignalRule::Probability);
    }
    let buy = match input.next()? {
        "met" => BuyRuleVerdict::Met,
        "unmet" => BuyRuleVerdict::Unmet,
        _ => return Err(invalid(())),
    };
    let count = input.next_usize()?;
    let mut met = Vec::with_capacity(count.min(BuyConditionKind::ALL.len()));
    for _ in 0..count {
        met.push(condition_of(input.next()?)?);
    }
    let stop = match input.next()? {
        "breached" => StopJudgement::Breached(TrailingStopLine::new(take_money(input)?)),
        "holding" => StopJudgement::Holding(TrailingStopLine::new(take_money(input)?)),
        "unavailable" => StopJudgement::Unavailable,
        _ => return Err(invalid(())),
    };
    Ok(SignalRule::Conditions(RuleJudgement::from_parts(
        buy, met, stop,
    )))
}

#[cfg(test)]
mod tests {
    use super::{put_rule, take_rule};
    use crate::estimates::codec::{Decoder, Encoder};
    use domain::{
        BuyConditionKind, BuyRuleVerdict, Currency, Money, NumericInput, RuleJudgement, SignalRule,
        StopJudgement, TrailingStopLine,
    };

    fn round_trip(rule: &SignalRule) -> (SignalRule, String) {
        let mut out = Encoder::new();
        put_rule(&mut out, rule);
        out.push("after");
        let raw = out.finish();
        let mut input = Decoder::new(&raw);
        let decoded = take_rule(&mut input).expect("규칙");
        assert_eq!(input.next().expect("뒤 값"), "after");
        (decoded, raw)
    }

    #[test]
    fn rule_judgements_round_trip_and_probability_stays_untagged() {
        let line = TrailingStopLine::new(
            Money::parse(&NumericInput::try_new("92.2").expect("입력"), Currency::Krw)
                .expect("금액"),
        );
        for rule in [
            SignalRule::Probability,
            SignalRule::Conditions(RuleJudgement::from_parts(
                BuyRuleVerdict::Met,
                BuyConditionKind::ALL.to_vec(),
                StopJudgement::Unavailable,
            )),
            SignalRule::Conditions(RuleJudgement::from_parts(
                BuyRuleVerdict::Unmet,
                vec![BuyConditionKind::NearYearHigh],
                StopJudgement::Breached(line),
            )),
            SignalRule::Conditions(RuleJudgement::from_parts(
                BuyRuleVerdict::Unmet,
                Vec::new(),
                StopJudgement::Holding(line),
            )),
        ] {
            let (decoded, raw) = round_trip(&rule);
            assert_eq!(decoded, rule);
            if rule == SignalRule::Probability {
                assert!(!raw.contains("rule_v1"));
            }
        }
    }

    #[test]
    fn untagged_rows_written_before_rules_decode_as_probability_and_keep_the_next_field() {
        for following in ["some", "none", "task-1"] {
            let mut out = Encoder::new();
            out.push(following);
            let raw = out.finish();
            let mut input = Decoder::new(&raw);
            assert_eq!(
                take_rule(&mut input).expect("규칙"),
                SignalRule::Probability
            );
            assert_eq!(input.next().expect("다음 값"), following);
        }
    }
}
