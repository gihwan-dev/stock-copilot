use super::{
    BuyConditionKind, BuyRuleInputs, BuyRuleVerdict, ConditionOutcome, HoldingEntry,
    RiskDisclosureFact, RuleShortfall, TrailingStopOutcome, VolumeOutcome, assess_buy_rule,
    assess_trailing_stop, holding_entry,
};
use crate::candle::tests::{at, price};
use crate::{
    AdjustmentBasis, CalendarDate, CalendarYear, Cancellation, Candle, CandleObservation,
    CandlePeriod, CandleStatus, CandleTime, Currency, DayNumber, InstrumentId, Market, Money,
    MonthNumber, NumericInput, Ohlcv, PriceAdjustment, Quantity, Settlement, Symbol, Transaction,
    TransactionData, TransactionKind, UntrustedText,
};

#[derive(Debug, Clone, Copy)]
struct Bar {
    high: &'static str,
    low: &'static str,
    close: &'static str,
    volume: &'static str,
}

const fn flat(value: &'static str) -> Bar {
    Bar {
        high: value,
        low: value,
        close: value,
        volume: "1",
    }
}

fn quantity(text: &str) -> Quantity {
    Quantity::parse(&NumericInput::try_new(text).expect("입력")).expect("수량")
}

fn candle(day: usize, bar: Bar) -> Candle {
    let index = i64::try_from(day).expect("일");
    Candle::try_new(
        InstrumentId::try_new("sample").expect("종목"),
        CandleTime::try_new(at(index), CandlePeriod::Daily).expect("시각"),
        PriceAdjustment::Adjusted(AdjustmentBasis::new(at(900))),
        Ohlcv::try_new(
            price(bar.close, Currency::Krw),
            price(bar.high, Currency::Krw),
            price(bar.low, Currency::Krw),
            price(bar.close, Currency::Krw),
            quantity(bar.volume),
        )
        .expect("OHLC"),
        CandleObservation::new(at(900), CandleStatus::Finalized),
    )
    .expect("봉")
}

fn series(bars: &[Bar]) -> Vec<Candle> {
    bars.iter()
        .enumerate()
        .map(|(day, bar)| candle(day, *bar))
        .collect()
}

fn outcome(bars: &[Candle], kind: BuyConditionKind) -> ConditionOutcome {
    let report = assess_buy_rule(&BuyRuleInputs {
        bars,
        benchmark: bars,
        disclosures: &[],
        judged_at: at(900),
    });
    report
        .checks()
        .iter()
        .find(|check| check.kind() == kind)
        .expect("조건")
        .outcome()
}

fn year_then(last: &'static str) -> Vec<Candle> {
    let mut bars = vec![flat("100"); 199];
    bars.push(flat(last));
    series(&bars)
}

#[test]
fn close_exactly_nine_tenths_of_year_high_meets_near_high() {
    assert_eq!(
        outcome(&year_then("90"), BuyConditionKind::NearYearHigh),
        ConditionOutcome::Met
    );
    assert_eq!(
        outcome(&year_then("89.99"), BuyConditionKind::NearYearHigh),
        ConditionOutcome::Unmet
    );
}

#[test]
fn fewer_than_two_hundred_bars_leave_near_high_undetermined() {
    let bars = series(&vec![flat("100"); 199]);
    assert_eq!(
        outcome(&bars, BuyConditionKind::NearYearHigh),
        ConditionOutcome::Undetermined(RuleShortfall::InsufficientBars)
    );
}

fn volumes(last: &'static str) -> Vec<Candle> {
    let mut bars = vec![
        Bar {
            volume: "9",
            ..flat("100")
        };
        55
    ];
    bars.extend(vec![
        Bar {
            volume: last,
            ..flat("100")
        };
        5
    ]);
    series(&bars)
}

fn volume_of(bars: &[Candle]) -> VolumeOutcome {
    assess_buy_rule(&BuyRuleInputs {
        bars,
        benchmark: bars,
        disclosures: &[],
        judged_at: at(900),
    })
    .volume()
}

#[test]
fn five_day_volume_exactly_three_times_sixty_day_mean_is_not_a_spike() {
    assert_eq!(volume_of(&volumes("33")), VolumeOutcome::Normal);
    assert_eq!(volume_of(&volumes("34")), VolumeOutcome::Spike);
}

fn trailing(last_close: &'static str) -> TrailingStopOutcome {
    let mut bars = vec![
        Bar {
            high: "101.1",
            low: "98.9",
            close: "100",
            volume: "1",
        };
        14
    ];
    bars.push(flat(last_close));
    let candles = series(&bars);
    let entry = HoldingEntry {
        date: candles.first().expect("첫 봉").time().date(),
        price: price("100", Currency::Krw),
    };
    assess_trailing_stop(&candles, &entry)
}

fn line(text: &str) -> super::TrailingStopLine {
    super::TrailingStopLine::new(Money::new(
        price(text, Currency::Krw).as_money().amount(),
        Currency::Krw,
    ))
}

#[test]
fn close_equal_to_stop_line_keeps_holding_and_one_tick_below_breaches() {
    assert_eq!(trailing("92.2"), TrailingStopOutcome::Holding(line("92.2")));
    let breached = trailing("92.1");
    let TrailingStopOutcome::Breached(_) = breached else {
        panic!("매도가 아니다: {breached:?}");
    };
}

#[test]
fn stop_line_follows_highest_close_since_entry() {
    let mut bars = vec![flat("100"); 10];
    bars.push(flat("120"));
    bars.extend(vec![flat("118"); 5]);
    let candles = series(&bars);
    let entry = HoldingEntry {
        date: candles.first().expect("첫 봉").time().date(),
        price: price("100", Currency::Krw),
    };
    let found = assess_trailing_stop(&candles, &entry);
    let TrailingStopOutcome::Holding(found_line) = found else {
        panic!("보유 유지가 아니다: {found:?}");
    };
    let expected = assess_trailing_stop(
        &candles,
        &HoldingEntry {
            date: candles.get(12).expect("진입 이후 봉").time().date(),
            price: price("118", Currency::Krw),
        },
    );
    assert_ne!(found, expected);
    assert!(
        found_line.as_money().amount().as_decimal()
            > price("110", Currency::Krw).as_money().amount().as_decimal()
    );
}

#[test]
fn fourteen_ranges_are_required_for_the_stop_line() {
    let candles = series(&vec![flat("100"); 14]);
    let entry = HoldingEntry {
        date: candles.first().expect("첫 봉").time().date(),
        price: price("100", Currency::Krw),
    };
    assert_eq!(
        assess_trailing_stop(&candles, &entry),
        TrailingStopOutcome::Undetermined(RuleShortfall::InsufficientBars)
    );
}

#[test]
fn trend_conditions_compare_with_sixty_and_twenty_day_averages() {
    let mut rising: Vec<Bar> = vec![flat("100"); 40];
    rising.extend(vec![flat("110"); 20]);
    let up = series(&rising);
    assert_eq!(
        outcome(&up, BuyConditionKind::CloseAboveLongAverage),
        ConditionOutcome::Met
    );
    assert_eq!(
        outcome(&up, BuyConditionKind::ShortAverageAboveLong),
        ConditionOutcome::Met
    );
    let level = series(&vec![flat("100"); 60]);
    assert_eq!(
        outcome(&level, BuyConditionKind::CloseAboveLongAverage),
        ConditionOutcome::Unmet
    );
    assert_eq!(
        outcome(&level, BuyConditionKind::ShortAverageAboveLong),
        ConditionOutcome::Unmet
    );
}

#[test]
fn index_outperformance_compares_twenty_day_returns() {
    let mut stock = vec![flat("100"); 20];
    stock.push(flat("111"));
    let mut index = vec![flat("100"); 20];
    index.push(flat("110"));
    let bars = series(&stock);
    let index_bars = series(&index);
    let report = |benchmark: &[Candle]| {
        assess_buy_rule(&BuyRuleInputs {
            bars: &bars,
            benchmark,
            disclosures: &[],
            judged_at: at(900),
        })
        .checks()
        .iter()
        .find(|check| check.kind() == BuyConditionKind::IndexOutperformance)
        .expect("조건")
        .outcome()
    };
    assert_eq!(report(&index_bars), ConditionOutcome::Met);
    let mut tied = vec![flat("100"); 20];
    tied.push(flat("111"));
    assert_eq!(report(&series(&tied)), ConditionOutcome::Unmet);
    assert_eq!(
        report(&[]),
        ConditionOutcome::Undetermined(RuleShortfall::MissingBenchmark)
    );
}

#[test]
fn squeeze_then_breakout_above_twenty_day_high_meets_breakout() {
    let mut bars: Vec<Bar> = (0_usize..55_usize)
        .map(|day| {
            if day % 2_usize == 0_usize {
                flat("100")
            } else {
                flat("110")
            }
        })
        .collect();
    bars.extend(vec![flat("105"); 10]);
    bars.push(flat("111"));
    let candles = series(&bars);
    assert_eq!(
        outcome(&candles, BuyConditionKind::SqueezeBreakout),
        ConditionOutcome::Met
    );
    let mut wide: Vec<Bar> = (0_usize..65_usize)
        .map(|day| {
            if day % 2_usize == 0_usize {
                flat("100")
            } else {
                flat("110")
            }
        })
        .collect();
    wide.push(flat("111"));
    assert_eq!(
        outcome(&series(&wide), BuyConditionKind::SqueezeBreakout),
        ConditionOutcome::Unmet
    );
}

fn disclosure(title: &str, day: i64) -> RiskDisclosureFact {
    RiskDisclosureFact {
        title: UntrustedText::try_new(title).expect("제목"),
        filed_at: at(day),
    }
}

#[test]
fn urgent_disclosure_within_thirty_days_fails_the_disclosure_condition() {
    let bars = series(&vec![flat("100"); 60]);
    let check = |disclosures: &[RiskDisclosureFact]| {
        assess_buy_rule(&BuyRuleInputs {
            bars: &bars,
            benchmark: &bars,
            disclosures,
            judged_at: at(900),
        })
        .checks()
        .iter()
        .find(|check| check.kind() == BuyConditionKind::NoRiskDisclosure)
        .expect("조건")
        .outcome()
    };
    assert_eq!(
        check(&[disclosure("투자경고 지정", 870)]),
        ConditionOutcome::Unmet
    );
    assert_eq!(
        check(&[disclosure("투자경고 지정", 869)]),
        ConditionOutcome::Met
    );
    assert_eq!(
        check(&[disclosure("단일판매 공급계약", 899)]),
        ConditionOutcome::Met
    );
}

#[test]
fn verdict_needs_every_condition_and_no_volume_spike() {
    let bars = series(&vec![flat("100"); 60]);
    let report = assess_buy_rule(&BuyRuleInputs {
        bars: &bars,
        benchmark: &bars,
        disclosures: &[],
        judged_at: at(900),
    });
    assert_eq!(report.verdict(), BuyRuleVerdict::Unmet);
    assert_eq!(
        report.met_conditions(),
        vec![BuyConditionKind::NoRiskDisclosure]
    );
}

fn date(day: u8) -> CalendarDate {
    CalendarDate::from_parts(
        CalendarYear::new(2026),
        MonthNumber::new(11),
        DayNumber::new(day),
    )
    .expect("날짜")
}

fn row(kind: TransactionKind, day: u8, amount: &str) -> Transaction {
    let zero = Money::new(
        crate::Amount::parse(&crate::AmountInput::new("0")).expect("금액"),
        Currency::Krw,
    );
    Transaction::try_new(TransactionData {
        kind,
        market: Market::Kr,
        currency: Currency::Krw,
        symbol: Some(Symbol::try_new("005930").expect("종목")),
        asset_class: None,
        isin: None,
        quantity: Some(quantity(amount)),
        filled_price: None,
        amount: None,
        commission: zero,
        tax: zero,
        net_amount: None,
        exchange_rate: None,
        settlement_date: date(day),
        settlement: Settlement::Settled,
        transaction_time: None,
        cancellation: Cancellation::Regular,
    })
    .expect("거래")
}

#[test]
fn entry_date_restarts_after_position_is_closed() {
    let symbol = Symbol::try_new("005930").expect("종목");
    let rows = [
        row(TransactionKind::Buy, 2, "5"),
        row(TransactionKind::Sell, 5, "5"),
        row(TransactionKind::Buy, 9, "3"),
        row(TransactionKind::Buy, 12, "2"),
        row(TransactionKind::Sell, 13, "1"),
    ];
    let entry = holding_entry(
        rows.iter(),
        (&Market::Kr, &symbol),
        price("100", Currency::Krw),
    )
    .expect("보유");
    assert_eq!(entry.date, date(9));
    let closed = [
        row(TransactionKind::Buy, 2, "5"),
        row(TransactionKind::Sell, 5, "5"),
    ];
    assert_eq!(
        holding_entry(
            closed.iter(),
            (&Market::Kr, &symbol),
            price("100", Currency::Krw)
        ),
        None
    );
}
