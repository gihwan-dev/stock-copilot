use rust_decimal::Decimal;

use super::{
    DisclosureReading, HysteresisLatch, RiskDisclosureClearance, ShortfallMeasurement,
    WatchBuyInputs, WatchCardState, assess_unheld_watch, build_task_gauge_facts,
    evaluate_unheld_from_rule_inputs, step_unheld_watch_state,
};
use crate::candle::tests::{at, price};
use crate::{
    AdjustmentBasis, BuyConditionKind, BuyRuleInputs, Candle, CandleObservation, CandlePeriod,
    CandleStatus, CandleTime, Currency, InstrumentId, MarketTradingStatus, NumericInput, Ohlcv,
    PriceAdjustment, Probability, Quantity, RiskDisclosureFact, UntrustedText,
};

fn daily(day: i64, close: i64) -> Candle {
    let px = price(&close.to_string(), Currency::Krw);
    Candle::try_new(
        InstrumentId::try_new("watched").expect("종목"),
        CandleTime::try_new(at(day), CandlePeriod::Daily).expect("시각"),
        PriceAdjustment::Adjusted(AdjustmentBasis::new(at(900))),
        Ohlcv::try_new(
            px,
            px,
            px,
            px,
            Quantity::parse(&NumericInput::try_new("1").expect("입력")).expect("수량"),
        )
        .expect("OHLC"),
        CandleObservation::new(at(900), CandleStatus::Finalized),
    )
    .expect("봉")
}

fn closes(values: impl Iterator<Item = i64>) -> Vec<Candle> {
    values
        .zip(0_i64..)
        .map(|(close, day)| daily(day, close))
        .collect()
}

fn watch<'facts>(
    bars: &'facts [Candle],
    benchmark: &'facts [Candle],
    disclosures: DisclosureReading<'facts>,
) -> WatchBuyInputs<'facts> {
    WatchBuyInputs {
        bars,
        benchmark,
        disclosures,
        judged_at: at(900),
    }
}

#[test]
fn unreadable_disclosures_are_not_counted_as_a_clear_record() {
    let stock = closes(100_i64..360);
    let index = closes(std::iter::repeat_n(100_i64, 260));
    let read = assess_unheld_watch(&watch(&stock, &index, DisclosureReading::Read(&[])));
    assert_eq!(read.met_conditions().len(), 6);
    assert_eq!(*read.inputs().met_strict_count.as_u8(), 6);
    assert_eq!(
        step_unheld_watch_state(
            HysteresisLatch::Calm,
            MarketTradingStatus::Open,
            read.inputs()
        )
        .state(),
        WatchCardState::SignalActive
    );
    let unread = assess_unheld_watch(&watch(&stock, &index, DisclosureReading::Unreadable));
    assert!(
        !unread
            .met_conditions()
            .contains(&BuyConditionKind::NoRiskDisclosure)
    );
    assert_eq!(unread.met_conditions().len(), 5);
    assert_eq!(*unread.inputs().met_strict_count.as_u8(), 5);
    assert_eq!(
        unread.inputs().no_risk_disclosure,
        RiskDisclosureClearance::FlaggedOrUnknown
    );
    assert_eq!(
        unread.inputs().single_unmet_shortfall,
        Some(ShortfallMeasurement::DiscreteUnmet)
    );
    assert_eq!(
        step_unheld_watch_state(
            HysteresisLatch::Armed,
            MarketTradingStatus::Open,
            unread.inputs()
        )
        .state(),
        WatchCardState::WatchNeutral
    );
}

#[test]
fn read_disclosures_match_the_rule_signal_inputs() {
    let stock = closes(100_i64..360);
    let index = closes(std::iter::repeat_n(100_i64, 260));
    let warned = [RiskDisclosureFact {
        title: UntrustedText::try_new("투자경고 지정").expect("제목"),
        filed_at: at(899),
    }];
    let flagged = assess_unheld_watch(&watch(&stock, &index, DisclosureReading::Read(&warned)));
    assert_eq!(
        *flagged.inputs(),
        evaluate_unheld_from_rule_inputs(&BuyRuleInputs {
            bars: &stock,
            benchmark: &index,
            disclosures: &warned,
            judged_at: at(900),
        })
    );
    assert!(
        !flagged
            .met_conditions()
            .contains(&BuyConditionKind::NoRiskDisclosure)
    );
    assert_eq!(
        flagged.inputs().no_risk_disclosure,
        RiskDisclosureClearance::FlaggedOrUnknown
    );
}

#[test]
fn gauge_compares_against_the_task_base_probability() {
    let tracked = Probability::try_new(Decimal::new(42, 2)).expect("확률");
    let low_base = crate::base_probability::tests::base_value(Decimal::new(28, 2));
    assert_eq!(
        build_task_gauge_facts(tracked, low_base)
            .delta_vs_base_pp()
            .as_decimal(),
        Decimal::from(14_u32)
    );
    let fine_base = crate::base_probability::tests::base_value(Decimal::new(4125, 4));
    assert_eq!(
        build_task_gauge_facts(tracked, fine_base)
            .delta_vs_base_pp()
            .as_decimal(),
        Decimal::new(75, 2)
    );
}
