use rust_decimal::Decimal;

use super::{RuleScorecardEntry, RuleSummary, rule_signal_scorecard};
use crate::{
    AdjustmentBasis, BootstrapSeed, CalendarDate, Candle, CandleObservation, CandlePeriod,
    CandleStatus, CandleTime, Currency, InstrumentId, KnownMarket, Nanosecond, NumericInput,
    OffsetSeconds, Ohlcv, OutcomeHorizon, Price, PriceAdjustment, Quantity, ResolvedRuleOutcome,
    RuleSignalDirection, RuleSignalOutcome, RuleSignalOutcomeInput, RuleVersion,
    StoredRuleOutcomeState, Timestamp, UnixSeconds, evaluate_rule_signal_outcome,
};

fn at(day: i64) -> Timestamp {
    let shifted = day
        .checked_mul(86_400)
        .and_then(|offset| 1_749_999_600_i64.checked_add(offset))
        .expect("시각");
    Timestamp::from_parts(
        UnixSeconds::new(shifted),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

fn date(day: i64) -> CalendarDate {
    at(day).offset_calendar_date()
}

fn bar(day: i64, ohlc: (&str, &str, &str, &str)) -> Candle {
    let ts = at(day);
    let price = |text: &str| {
        Price::parse(&NumericInput::try_new(text).expect("입력"), Currency::Krw).expect("가격")
    };
    Candle::try_new(
        InstrumentId::try_new("sample").expect("종목"),
        CandleTime::try_new(ts, CandlePeriod::Daily).expect("봉 시각"),
        PriceAdjustment::Adjusted(AdjustmentBasis::new(ts)),
        Ohlcv::try_new(
            price(ohlc.0),
            price(ohlc.1),
            price(ohlc.2),
            price(ohlc.3),
            Quantity::try_new(Decimal::from(1_000_u16)).expect("거래량"),
        )
        .expect("봉"),
        CandleObservation::new(ts, CandleStatus::Finalized),
    )
    .expect("일봉")
}

fn outcome(direction: RuleSignalDirection, close: &str) -> ResolvedRuleOutcome {
    let stock: Vec<Candle> = (0_i64..=5)
        .map(|day| match day {
            3 => bar(day, ("10000", "10400", "9600", "10000")),
            5 if close == "10500" => bar(day, ("10000", close, "10000", close)),
            5 => bar(day, ("10000", "10000", close, close)),
            _ => bar(day, ("10000", "10000", "10000", "10000")),
        })
        .collect();
    let benchmark: Vec<Candle> = (0_i64..=5)
        .map(|day| {
            if day == 5 {
                bar(day, ("100", "102", "100", "102"))
            } else {
                bar(day, ("100", "100", "100", "100"))
            }
        })
        .collect();
    let RuleSignalOutcome::Resolved(resolved) =
        evaluate_rule_signal_outcome(&RuleSignalOutcomeInput {
            market: KnownMarket::Kr,
            direction,
            signal_date: date(0),
            raised_at: at(0),
            horizon: OutcomeHorizon::Five,
            bars: &stock,
            benchmark: &benchmark,
        })
    else {
        panic!("판정 완료 기대");
    };
    resolved
}

fn summary(
    direction: RuleSignalDirection,
    resolved: ResolvedRuleOutcome,
) -> super::RuleReturnSummary {
    let entries: Vec<RuleScorecardEntry> = (1_u8..=20)
        .map(|index| RuleScorecardEntry {
            direction,
            rule_version: RuleVersion::current(),
            signal_date: date(i64::from(index)),
            response: None,
            outcomes: vec![(
                OutcomeHorizon::Five,
                StoredRuleOutcomeState::Resolved(resolved),
            )],
        })
        .collect();
    let scorecard = rule_signal_scorecard(&entries, &RuleVersion::current(), BootstrapSeed::new(3))
        .expect("집계");
    let index = match direction {
        RuleSignalDirection::Buy => 0,
        RuleSignalDirection::Sell => 1,
    };
    let five = scorecard
        .directions()
        .get(index)
        .and_then(|score| score.horizons().first())
        .expect("5일");
    let RuleSummary::Ready(ready) = five.summary() else {
        panic!("20건이면 수치");
    };
    ready
}

fn percent(hundredths: i64) -> Decimal {
    Decimal::new(hundredths, 2)
}

#[test]
fn sell_shows_the_stock_move_the_index_move_and_how_much_less_the_stock_rose() {
    let resolved = outcome(RuleSignalDirection::Sell, "9700");
    let shown = summary(RuleSignalDirection::Sell, resolved);
    assert_eq!(shown.stock().as_decimal(), percent(-3));
    assert_eq!(shown.benchmark().as_decimal(), percent(2));
    assert_eq!(shown.excess().as_decimal(), percent(5));
    assert_eq!(
        shown.excess().as_decimal(),
        shown
            .benchmark()
            .as_decimal()
            .checked_sub(shown.stock().as_decimal())
            .expect("지수 - 종목")
    );
    assert_eq!(shown.mae().as_decimal(), percent(4));
}

#[test]
fn a_sell_that_rose_with_the_index_shows_a_negative_gap() {
    let shown = summary(
        RuleSignalDirection::Sell,
        outcome(RuleSignalDirection::Sell, "10500"),
    );
    assert_eq!(shown.stock().as_decimal(), percent(5));
    assert_eq!(shown.excess().as_decimal(), percent(-3));
}

#[test]
fn buy_shows_the_after_cost_stock_return_and_its_lead_over_the_index() {
    let resolved = outcome(RuleSignalDirection::Buy, "10500");
    let shown = summary(RuleSignalDirection::Buy, resolved);
    assert_eq!(shown.stock(), resolved.net_return());
    assert!(shown.stock().as_decimal() < percent(5));
    assert!(shown.stock().as_decimal() > percent(4));
    assert_eq!(shown.benchmark().as_decimal(), percent(2));
    assert_eq!(
        shown.excess().as_decimal(),
        shown
            .stock()
            .as_decimal()
            .checked_sub(shown.benchmark().as_decimal())
            .expect("종목 - 지수")
    );
    assert_eq!(shown.mae().as_decimal(), percent(4));
}
