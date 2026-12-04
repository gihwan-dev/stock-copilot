use super::{BenchmarkFreshness, benchmark_freshness, estimated_entry, latest_settled_date};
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
    candle_with(day, bar, CandleStatus::Finalized)
}

fn candle_with(day: usize, bar: Bar, status: CandleStatus) -> Candle {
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
        CandleObservation::new(at(900), status),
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

fn index_check(bars: &[Candle], benchmark: &[Candle]) -> ConditionOutcome {
    assess_buy_rule(&BuyRuleInputs {
        bars,
        benchmark,
        disclosures: &[],
        judged_at: at(900),
    })
    .checks()
    .iter()
    .find(|check| check.kind() == BuyConditionKind::IndexOutperformance)
    .expect("조건")
    .outcome()
}

#[test]
fn index_series_cached_before_the_close_is_refetched_after_the_close_settles() {
    let mut closed = vec![flat("100"); 20];
    closed.push(flat("111"));
    let stock = series(&closed);
    let mut index_rows = vec![flat("100"); 21];
    index_rows.push(flat("110"));
    let before_close: Vec<Candle> = series(&index_rows[..21]);
    let fetched_for = latest_settled_date(&before_close).expect("지수 마지막 봉");
    assert_eq!(
        benchmark_freshness(fetched_for, &stock),
        BenchmarkFreshness::Current
    );
    let mut today = closed.clone();
    today.push(flat("111"));
    let stock_after_close = series(&today);
    assert_eq!(
        benchmark_freshness(fetched_for, &stock_after_close),
        BenchmarkFreshness::Outdated
    );
    assert_eq!(
        index_check(&stock_after_close, &before_close),
        ConditionOutcome::Undetermined(RuleShortfall::StaleBenchmark)
    );
    let after_close = series(&index_rows);
    let refetched_for = latest_settled_date(&after_close).expect("지수 마지막 봉");
    assert_eq!(
        benchmark_freshness(refetched_for, &stock_after_close),
        BenchmarkFreshness::Current
    );
    assert_ne!(
        index_check(&stock_after_close, &after_close),
        ConditionOutcome::Undetermined(RuleShortfall::StaleBenchmark)
    );
}

#[test]
fn index_window_counts_index_trading_days_across_a_stock_halt() {
    let mut index_rows = vec![flat("100"); 20];
    index_rows.push(flat("110"));
    let index_bars = series(&index_rows);
    let halted: Vec<Candle> = (0_usize..21_usize)
        .filter(|day| !(5_usize..10_usize).contains(day))
        .map(|day| {
            if day == 20_usize {
                candle(day, flat("111"))
            } else {
                candle(day, flat("100"))
            }
        })
        .collect();
    assert_eq!(index_check(&halted, &index_bars), ConditionOutcome::Met);
}

#[test]
fn in_progress_bar_is_left_out_of_every_condition() {
    let mut bars = year_then("89.99");
    bars.push(candle_with(200, flat("200"), CandleStatus::InProgress));
    assert_eq!(
        outcome(&bars, BuyConditionKind::NearYearHigh),
        ConditionOutcome::Unmet
    );
    let mut held = vec![flat("100"); 15];
    held.push(flat("100"));
    let mut candles = series(&held);
    candles.push(candle_with(16, flat("1"), CandleStatus::InProgress));
    let entry = HoldingEntry {
        date: candles.first().expect("첫 봉").time().date(),
        price: price("100", Currency::Krw),
    };
    let TrailingStopOutcome::Holding(_) = assess_trailing_stop(&candles, &entry) else {
        panic!("진행 중 봉으로 매도했다");
    };
}

#[test]
fn disclosure_filed_after_the_judgment_is_ignored() {
    let bars = series(&vec![flat("100"); 60]);
    let report = assess_buy_rule(&BuyRuleInputs {
        bars: &bars,
        benchmark: &bars,
        disclosures: &[disclosure("투자경고 지정", 901)],
        judged_at: at(900),
    });
    let found = report
        .checks()
        .iter()
        .find(|check| check.kind() == BuyConditionKind::NoRiskDisclosure)
        .expect("조건")
        .outcome();
    assert_eq!(found, ConditionOutcome::Met);
}

#[test]
fn estimated_entry_is_the_last_day_trading_through_the_average_price() {
    let mut bars = vec![flat("90"); 5];
    bars.push(Bar {
        high: "101",
        low: "99",
        close: "100",
        volume: "1",
    });
    bars.extend(vec![flat("130"); 5]);
    let candles = series(&bars);
    let found = estimated_entry(&candles, price("100", Currency::Krw)).expect("추정 진입");
    assert_eq!(
        found.date,
        candles.get(5).expect("가로지른 봉").time().date()
    );
    let above = series(&vec![flat("130"); 5]);
    let earliest = estimated_entry(&above, price("100", Currency::Krw)).expect("추정 진입");
    assert_eq!(earliest.date, above.first().expect("첫 봉").time().date());
}

fn local_bar(day: i64, offset: i32) -> Candle {
    let midnight = at(day);
    let local = crate::Timestamp::from_parts(
        crate::UnixSeconds::new(
            midnight
                .utc_seconds()
                .as_i64()
                .checked_sub(i64::from(offset))
                .expect("시각"),
        ),
        crate::Nanosecond::new(0),
        crate::OffsetSeconds::new(offset),
    )
    .expect("현지 자정");
    Candle::try_new(
        InstrumentId::try_new("sample").expect("종목"),
        CandleTime::try_new(local, CandlePeriod::Daily).expect("시각"),
        PriceAdjustment::Adjusted(AdjustmentBasis::new(at(900))),
        Ohlcv::try_new(
            price("100", Currency::Krw),
            price("100", Currency::Krw),
            price("100", Currency::Krw),
            price("100", Currency::Krw),
            quantity("1"),
        )
        .expect("OHLC"),
        CandleObservation::new(at(900), CandleStatus::Finalized),
    )
    .expect("봉")
}

fn utc_at(day: i64, seconds: i64) -> crate::Timestamp {
    crate::Timestamp::from_parts(
        crate::UnixSeconds::new(
            at(day)
                .utc_seconds()
                .as_i64()
                .checked_add(seconds)
                .expect("시각"),
        ),
        crate::Nanosecond::new(0),
        crate::OffsetSeconds::new(0),
    )
    .expect("시각")
}

#[test]
fn after_close_judgments_see_the_local_trading_day_bar_that_a_utc_key_would_hide() {
    let kr = 32_400_i32;
    let us = -18_000_i32;
    let cases = [
        (kr, utc_at(10, 3_600), utc_at(10, 26_100)),
        (us, utc_at(9, 57_600), utc_at(9, 77_700)),
    ];
    for (offset, filled_at, judged_at) in cases {
        assert_eq!(
            filled_at.offset_calendar_date(),
            judged_at.offset_calendar_date()
        );
        let cached: Vec<Candle> = (0_i64..10_i64).map(|day| local_bar(day, offset)).collect();
        let fetched_for = latest_settled_date(&cached).expect("채울 때 마지막 봉");
        let stock: Vec<Candle> = (0_i64..11_i64).map(|day| local_bar(day, offset)).collect();
        assert_eq!(
            benchmark_freshness(fetched_for, &stock),
            BenchmarkFreshness::Outdated
        );
        assert_eq!(
            index_check(&stock, &cached),
            ConditionOutcome::Undetermined(RuleShortfall::StaleBenchmark)
        );
    }
}

fn candle_in(day: usize, close: &str, currency: Currency) -> Candle {
    let index = i64::try_from(day).expect("일");
    Candle::try_new(
        InstrumentId::try_new("sample").expect("종목"),
        CandleTime::try_new(at(index), CandlePeriod::Daily).expect("시각"),
        PriceAdjustment::Adjusted(AdjustmentBasis::new(at(900))),
        Ohlcv::try_new(
            price(close, currency),
            price(close, currency),
            price(close, currency),
            price(close, currency),
            quantity("1"),
        )
        .expect("OHLC"),
        CandleObservation::new(at(900), CandleStatus::Finalized),
    )
    .expect("봉")
}

fn report_of(bars: &[Candle], benchmark: &[Candle]) -> super::BuyRuleReport {
    assess_buy_rule(&BuyRuleInputs {
        bars,
        benchmark,
        disclosures: &[],
        judged_at: at(900),
    })
}

fn every_condition(bars: &[Candle], shortfall: RuleShortfall) {
    let report = report_of(bars, bars);
    assert!(
        report
            .checks()
            .iter()
            .all(|check| check.outcome() == ConditionOutcome::Undetermined(shortfall))
    );
    assert_eq!(report.volume(), VolumeOutcome::Undetermined(shortfall));
    assert_eq!(report.verdict(), BuyRuleVerdict::Unmet);
}

#[test]
fn unusable_bars_leave_every_condition_undetermined() {
    every_condition(
        &[candle(1, flat("100")), candle(0, flat("100"))],
        RuleShortfall::UnorderedBars,
    );
    every_condition(
        &[candle(0, flat("100")), candle(0, flat("100"))],
        RuleShortfall::UnorderedBars,
    );
    every_condition(
        &[
            candle_in(0, "100", Currency::Krw),
            candle_in(1, "100", Currency::Usd),
        ],
        RuleShortfall::CurrencyMismatch,
    );
    every_condition(
        &series(&[flat("100"), flat("2000000000000")]),
        RuleShortfall::ImplausibleBars,
    );
    every_condition(
        &series(&[
            flat("100"),
            Bar {
                volume: "2000000000000000",
                ..flat("100")
            },
        ]),
        RuleShortfall::ImplausibleBars,
    );
    let split = series(&[flat("1"), flat("150")]);
    assert_eq!(
        report_of(&split, &split).volume(),
        VolumeOutcome::Undetermined(RuleShortfall::InsufficientBars)
    );
    let at_ceiling = series(&[
        flat("100"),
        Bar {
            high: "1000000000000",
            volume: "1000000000000000",
            ..flat("100")
        },
    ]);
    assert_eq!(
        report_of(&at_ceiling, &at_ceiling).volume(),
        VolumeOutcome::Undetermined(RuleShortfall::InsufficientBars)
    );
    assert_eq!(
        report_of(&[], &[]).volume(),
        VolumeOutcome::Undetermined(RuleShortfall::InsufficientBars)
    );
}

#[test]
fn unusable_index_series_leaves_only_the_index_condition_undetermined() {
    let stock = series(&vec![flat("100"); 21]);
    let unordered = [candle(1, flat("100")), candle(0, flat("100"))];
    assert_eq!(
        index_check(&stock, &unordered),
        ConditionOutcome::Undetermined(RuleShortfall::MissingBenchmark)
    );
    assert_eq!(
        index_check(&stock, &[]),
        ConditionOutcome::Undetermined(RuleShortfall::MissingBenchmark)
    );
    let short_index: Vec<Candle> = (1_usize..21_usize)
        .map(|day| candle(day, flat("100")))
        .collect();
    assert_eq!(
        index_check(&stock, &short_index),
        ConditionOutcome::Undetermined(RuleShortfall::MissingBenchmark)
    );
    let late_stock: Vec<Candle> = (5_usize..21_usize)
        .map(|day| candle(day, flat("100")))
        .collect();
    assert_eq!(
        index_check(&late_stock, &stock),
        ConditionOutcome::Undetermined(RuleShortfall::InsufficientBars)
    );
    assert_eq!(
        report_of(&stock, &unordered)
            .checks()
            .iter()
            .find(|check| check.kind() == BuyConditionKind::CloseAboveLongAverage)
            .expect("조건")
            .outcome(),
        ConditionOutcome::Undetermined(RuleShortfall::InsufficientBars)
    );
}

#[test]
fn every_met_condition_without_a_volume_spike_is_met() {
    let checks = |outcome: ConditionOutcome| {
        BuyConditionKind::ALL
            .iter()
            .map(|kind| super::ConditionCheck {
                kind: *kind,
                outcome,
            })
            .collect::<Vec<_>>()
    };
    let met = super::BuyRuleReport {
        checks: checks(ConditionOutcome::Met),
        volume: VolumeOutcome::Normal,
    };
    assert_eq!(met.verdict(), BuyRuleVerdict::Met);
    assert_eq!(met.met_conditions(), BuyConditionKind::ALL.to_vec());
    let spiked = super::BuyRuleReport {
        checks: checks(ConditionOutcome::Met),
        volume: VolumeOutcome::Spike,
    };
    assert_eq!(spiked.verdict(), BuyRuleVerdict::Unmet);
    let unmet = super::BuyRuleReport {
        checks: checks(ConditionOutcome::Unmet),
        volume: VolumeOutcome::Normal,
    };
    assert_eq!(unmet.verdict(), BuyRuleVerdict::Unmet);
    assert_eq!(unmet.met_conditions(), Vec::<BuyConditionKind>::new());
}

#[test]
fn stop_judgement_follows_each_trailing_outcome() {
    let report = super::BuyRuleReport {
        checks: vec![],
        volume: VolumeOutcome::Normal,
    };
    let cases = [
        (
            Some(TrailingStopOutcome::Breached(line("90"))),
            super::StopJudgement::Breached(line("90")),
        ),
        (
            Some(TrailingStopOutcome::Holding(line("95"))),
            super::StopJudgement::Holding(line("95")),
        ),
        (
            Some(TrailingStopOutcome::Undetermined(
                RuleShortfall::InsufficientBars,
            )),
            super::StopJudgement::Unavailable,
        ),
        (None, super::StopJudgement::Unavailable),
    ];
    for (stop, expected) in cases {
        assert_eq!(
            super::RuleJudgement::from_reports(&report, stop).stop(),
            &expected
        );
    }
}

#[test]
fn stop_line_in_another_currency_is_undetermined() {
    let candles = series(&vec![flat("100"); 15]);
    let entry = HoldingEntry {
        date: candles.first().expect("첫 봉").time().date(),
        price: price("100", Currency::Usd),
    };
    assert_eq!(
        assess_trailing_stop(&candles, &entry),
        TrailingStopOutcome::Undetermined(RuleShortfall::CurrencyMismatch)
    );
    assert_eq!(
        assess_trailing_stop(&[candle(1, flat("100")), candle(0, flat("100"))], &entry),
        TrailingStopOutcome::Undetermined(RuleShortfall::UnorderedBars)
    );
}

fn us_row(kind: TransactionKind, day: u8, traded_at: Option<crate::Timestamp>) -> Transaction {
    let mut data = row(kind, day, "1").data().clone();
    data.market = Market::Us;
    data.transaction_time = traded_at;
    Transaction::try_new(data).expect("거래")
}

#[test]
fn us_entry_date_uses_the_new_york_trading_day_of_the_fill() {
    let symbol = Symbol::try_new("005930").expect("종목");
    let filled_at = utc_at(400, 3_600);
    let rows = [
        us_row(TransactionKind::Dividend, 1, None),
        us_row(TransactionKind::Sell, 1, None),
        us_row(TransactionKind::Buy, 20, Some(filled_at)),
    ];
    let entry = holding_entry(
        rows.iter(),
        (&Market::Us, &symbol),
        price("100", Currency::Usd),
    )
    .expect("보유");
    assert_eq!(entry.date, utc_at(399, 0).offset_calendar_date());
    assert_ne!(entry.date, filled_at.offset_calendar_date());
    assert_eq!(
        holding_entry(
            rows.iter(),
            (&Market::Kr, &symbol),
            price("100", Currency::Usd)
        ),
        None
    );
}

#[test]
fn unordered_bars_give_no_estimated_entry() {
    assert_eq!(
        estimated_entry(
            &[candle(1, flat("100")), candle(0, flat("100"))],
            price("100", Currency::Krw)
        ),
        None
    );
}

fn split_series(before: &'static str, after: &'static str) -> Vec<Candle> {
    let mut bars = vec![flat(before); 30];
    bars.extend(vec![flat(after); 36]);
    series(&bars)
}

#[test]
fn a_reverse_split_leaves_only_the_squeeze_condition_undetermined() {
    for (before, after) in [("1", "150"), ("150", "1")] {
        let bars = split_series(before, after);
        let report = report_of(&bars, &bars);
        let outcomes: Vec<(BuyConditionKind, ConditionOutcome)> = report
            .checks()
            .iter()
            .map(|check| (check.kind(), check.outcome()))
            .filter(|(kind, _outcome)| *kind == BuyConditionKind::SqueezeBreakout)
            .collect();
        assert_eq!(
            outcomes,
            vec![(
                BuyConditionKind::SqueezeBreakout,
                ConditionOutcome::Undetermined(RuleShortfall::ImplausibleBars)
            )]
        );
        assert!(
            report
                .checks()
                .iter()
                .filter(|check| check.kind() != BuyConditionKind::SqueezeBreakout)
                .all(|check| check.outcome()
                    != ConditionOutcome::Undetermined(RuleShortfall::ImplausibleBars))
        );
        assert_eq!(report.volume(), VolumeOutcome::Normal);
    }
    let up = split_series("1", "150");
    let report = report_of(&up, &up);
    assert_eq!(
        report.met_conditions(),
        vec![
            BuyConditionKind::CloseAboveLongAverage,
            BuyConditionKind::ShortAverageAboveLong,
            BuyConditionKind::NoRiskDisclosure,
        ]
    );
}

#[test]
fn a_reverse_split_keeps_the_stop_line() {
    let bars = split_series("1", "150");
    let entry = HoldingEntry {
        date: bars.first().expect("첫 봉").time().date(),
        price: price("1", Currency::Krw),
    };
    assert_eq!(
        assess_trailing_stop(&bars, &entry),
        TrailingStopOutcome::Holding(line("150"))
    );
    let mut fallen = vec![flat("1"); 30];
    fallen.extend(vec![flat("150"); 20]);
    fallen.push(flat("136"));
    let found = assess_trailing_stop(&series(&fallen), &entry);
    assert_eq!(found, TrailingStopOutcome::Breached(line("147")));
}

#[test]
fn constant_returns_have_exactly_zero_sample_variance() {
    let third = crate::volatility_arithmetic::quotient_or(
        crate::Amount::new(rust_decimal::Decimal::ONE),
        crate::Amount::new(rust_decimal::Decimal::new(3, 0)),
        crate::Amount::new(rust_decimal::Decimal::ZERO),
    );
    for count in [10_usize, 60_usize] {
        assert_eq!(
            super::sample_variance(&vec![third; count]),
            crate::Amount::new(rust_decimal::Decimal::ZERO)
        );
    }
    let mut near_flat: Vec<Bar> = (0_usize..55_usize)
        .map(|day| {
            if day % 2_usize == 0_usize {
                flat("100")
            } else {
                flat("100.0001")
            }
        })
        .collect();
    near_flat.extend(vec![flat("100"); 10]);
    near_flat.push(flat("111"));
    assert_eq!(
        outcome(&series(&near_flat), BuyConditionKind::SqueezeBreakout),
        ConditionOutcome::Met
    );
}
