use rust_decimal::Decimal;

use super::{
    OutcomeHorizon, OutcomeHorizonError, ResolvedRuleOutcome, ResolvedRuleOutcomeParts,
    RuleOutcomeEntryBasis, RuleOutcomeExitKind, RuleOutcomeUnavailable, RuleSignalOutcome,
    RuleSignalOutcomeInput, RuleSignalOutcomeRecord, StoredRuleOutcomeState, TradingDayCount,
    evaluate_rule_signal_outcome,
};
use crate::{
    AdjustmentBasis, CalendarDate, Candle, CandleObservation, CandlePeriod, CandleStatus,
    CandleTime, Currency, InstrumentId, KnownMarket, Nanosecond, OffsetSeconds, Ohlcv, Price,
    PriceAdjustment, Quantity, Ratio, RuleSignalDirection, RuleSignalSnapshotId, Timestamp,
    UnixSeconds,
};

fn at(day: i64) -> Timestamp {
    let base = 1_749_999_600_i64;
    let shifted = day
        .checked_mul(86_400)
        .and_then(|offset| base.checked_add(offset))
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

fn bar(day: i64, currency: Currency, ohlc: (&str, &str, &str, &str), volume: i64) -> Candle {
    let ts = at(day);
    let mk = |text: &str| {
        Price::parse(&crate::NumericInput::try_new(text).expect("입력"), currency).expect("가격")
    };
    Candle::try_new(
        InstrumentId::try_new("sample").expect("종목"),
        CandleTime::try_new(ts, CandlePeriod::Daily).expect("봉 시각"),
        PriceAdjustment::Adjusted(AdjustmentBasis::new(ts)),
        Ohlcv::try_new(
            mk(ohlc.0),
            mk(ohlc.1),
            mk(ohlc.2),
            mk(ohlc.3),
            Quantity::try_new(Decimal::from(volume)).expect("거래량"),
        )
        .expect("봉"),
        CandleObservation::new(ts, CandleStatus::Finalized),
    )
    .expect("일봉")
}

fn flat_series(
    days: std::ops::RangeInclusive<i64>,
    currency: Currency,
    price: &str,
) -> Vec<Candle> {
    days.map(|day| bar(day, currency, (price, price, price, price), 1_000))
        .collect()
}

#[test]
fn horizon_days_and_record_accessors_round_trip() {
    for (horizon, expected) in [
        (OutcomeHorizon::Five, 5_u16),
        (OutcomeHorizon::Twenty, 20_u16),
        (OutcomeHorizon::Sixty, 60_u16),
    ] {
        let count = horizon.days();
        assert_eq!(*count.as_u16(), expected);
        assert_eq!(TradingDayCount::try_new(expected), Ok(count));
        assert_eq!(OutcomeHorizon::from_days(count), Some(horizon));
    }
    assert_eq!(
        TradingDayCount::try_new(10),
        Err(OutcomeHorizonError::UnsupportedDays)
    );
    assert_eq!(OutcomeHorizon::from_days(TradingDayCount(10)), None);
    assert_eq!(OutcomeHorizon::ALL.len(), 3);

    let id = RuleSignalSnapshotId::try_new("snap-42").expect("ID");
    let resolved = ResolvedRuleOutcome::from_parts(ResolvedRuleOutcomeParts {
        entry_date: date(1),
        exit_date: date(5),
        entry_basis: RuleOutcomeEntryBasis::NextTradingDayOpen,
        exit_kind: RuleOutcomeExitKind::Matured,
        net_return: Ratio::new(Decimal::new(5, 2)),
        benchmark_return: Ratio::new(Decimal::new(1, 2)),
        excess_return: Ratio::new(Decimal::new(4, 2)),
        mae: Ratio::new(Decimal::new(2, 2)),
    });
    let record = RuleSignalOutcomeRecord::new(
        id.clone(),
        OutcomeHorizon::Five,
        at(5),
        StoredRuleOutcomeState::Resolved(resolved),
    );
    assert_eq!(record.snapshot_id(), &id);
    assert_eq!(record.horizon(), OutcomeHorizon::Five);
    assert_eq!(record.judged_at(), at(5));
    assert_eq!(record.state(), StoredRuleOutcomeState::Resolved(resolved));
}

fn kr_five_day_bars() -> (Vec<Candle>, Vec<Candle>) {
    let stock = vec![
        bar(0, Currency::Krw, ("10000", "10100", "9900", "10000"), 1_000),
        bar(1, Currency::Krw, ("10000", "10300", "9500", "10200"), 1_000),
        bar(
            2,
            Currency::Krw,
            ("10200", "10500", "10000", "10400"),
            1_000,
        ),
        bar(
            3,
            Currency::Krw,
            ("10400", "10700", "10200", "10600"),
            1_000,
        ),
        bar(
            4,
            Currency::Krw,
            ("10600", "10900", "10500", "10800"),
            1_000,
        ),
        bar(
            5,
            Currency::Krw,
            ("10800", "11100", "10700", "11000"),
            1_000,
        ),
    ];
    let bench = vec![
        bar(0, Currency::Krw, ("100", "100", "100", "100"), 10_000),
        bar(1, Currency::Krw, ("100", "101", "99", "101"), 10_000),
        bar(2, Currency::Krw, ("101", "102", "100", "102"), 10_000),
        bar(3, Currency::Krw, ("102", "103", "101", "103"), 10_000),
        bar(4, Currency::Krw, ("103", "104", "102", "104"), 10_000),
        bar(5, Currency::Krw, ("104", "105", "103", "105"), 10_000),
    ];
    (stock, bench)
}

#[test]
fn kr_buy_five_day_outcome_matches_hand_calculated_cost_excess_and_mae() {
    let (stock, bench) = kr_five_day_bars();
    let outcome = evaluate_rule_signal_outcome(&RuleSignalOutcomeInput {
        market: KnownMarket::Kr,
        direction: RuleSignalDirection::Buy,
        signal_date: date(0),
        raised_at: at(0),
        horizon: OutcomeHorizon::Five,
        bars: &stock,
        benchmark: &bench,
    });
    let RuleSignalOutcome::Resolved(resolved) = outcome else {
        panic!("판정 완료 기대");
    };
    assert_eq!(resolved.entry_date(), date(1));
    assert_eq!(resolved.exit_date(), date(5));
    assert_eq!(
        resolved.entry_basis(),
        RuleOutcomeEntryBasis::NextTradingDayOpen
    );
    assert_eq!(resolved.exit_kind(), RuleOutcomeExitKind::Matured);
    let expected_net = crate::performance_arithmetic::Number::new(Decimal::new(11, 1))
        .mul(crate::performance_arithmetic::Number::new(Decimal::new(
            99_785, 5,
        )))
        .expect("매도 후")
        .div(crate::performance_arithmetic::Number::new(Decimal::new(
            100_015, 5,
        )))
        .expect("매수 비용")
        .sub(crate::performance_arithmetic::Number::new(Decimal::ONE))
        .expect("순수익")
        .as_decimal();
    assert_eq!(resolved.net_return(), Ratio::new(expected_net));
    let expected_bench = Decimal::new(5, 2);
    assert_eq!(resolved.benchmark_return(), Ratio::new(expected_bench));
    assert_eq!(
        resolved.excess_return(),
        Ratio::new(expected_net.checked_sub(expected_bench).expect("초과"))
    );
    assert_eq!(resolved.mae(), Ratio::new(Decimal::new(5, 2)));
}

fn us_twenty_day_bars() -> (Vec<Candle>, Vec<Candle>) {
    let mut stock = vec![bar(0, Currency::Usd, ("100", "100", "100", "100"), 1_000)];
    let mut bench = vec![bar(0, Currency::Usd, ("200", "200", "200", "200"), 10_000)];
    for day in 1_i64..=20_i64 {
        let close = if day == 20 { "90" } else { "100" };
        let high = if day == 3 { "104" } else { "100" };
        let low = if day == 20 { "90" } else { "100" };
        stock.push(bar(day, Currency::Usd, ("100", high, low, close), 1_000));
        let bclose = if day == 20 { "202" } else { "200" };
        bench.push(bar(
            day,
            Currency::Usd,
            ("200", bclose, "200", bclose),
            10_000,
        ));
    }
    (stock, bench)
}

#[test]
fn us_buy_and_sell_outcomes_apply_us_costs_and_sell_sign_inversion() {
    let (stock, bench) = us_twenty_day_bars();
    let sell = evaluate_rule_signal_outcome(&RuleSignalOutcomeInput {
        market: KnownMarket::Us,
        direction: RuleSignalDirection::Sell,
        signal_date: date(0),
        raised_at: at(0),
        horizon: OutcomeHorizon::Twenty,
        bars: &stock,
        benchmark: &bench,
    });
    let RuleSignalOutcome::Resolved(sell_resolved) = sell else {
        panic!("매도 판정 기대");
    };
    assert_eq!(sell_resolved.net_return(), Ratio::new(Decimal::new(10, 2)));
    assert_eq!(
        sell_resolved.benchmark_return(),
        Ratio::new(Decimal::new(1, 2))
    );
    assert_eq!(
        sell_resolved.excess_return(),
        Ratio::new(Decimal::new(11, 2))
    );
    assert_eq!(sell_resolved.mae(), Ratio::new(Decimal::new(4, 2)));

    let buy = evaluate_rule_signal_outcome(&RuleSignalOutcomeInput {
        market: KnownMarket::Us,
        direction: RuleSignalDirection::Buy,
        signal_date: date(0),
        raised_at: at(0),
        horizon: OutcomeHorizon::Twenty,
        bars: &stock,
        benchmark: &bench,
    });
    let RuleSignalOutcome::Resolved(buy_resolved) = buy else {
        panic!("매수 판정 기대");
    };
    let expected_us_buy = crate::performance_arithmetic::Number::new(Decimal::new(9, 1))
        .mul(crate::performance_arithmetic::Number::new(Decimal::new(
            9_988, 4,
        )))
        .expect("매도 후")
        .div(crate::performance_arithmetic::Number::new(Decimal::new(
            1_001, 3,
        )))
        .expect("매수 비용")
        .sub(crate::performance_arithmetic::Number::new(Decimal::ONE))
        .expect("순수익")
        .as_decimal();
    assert_eq!(buy_resolved.net_return(), Ratio::new(expected_us_buy));
    assert_eq!(buy_resolved.mae(), Ratio::new(Decimal::new(10, 2)));
}

#[test]
fn missing_entry_bar_is_never_filled_with_a_price_from_before_the_signal() {
    let mut stock = vec![bar(
        0,
        Currency::Krw,
        ("1000", "1000", "1000", "1000"),
        1_000,
    )];
    for day in 2_i64..=60_i64 {
        stock.push(bar(
            day,
            Currency::Krw,
            ("1000", "1050", "1000", "1050"),
            1_000,
        ));
    }
    let bench = flat_series(0_i64..=60_i64, Currency::Krw, "100");
    let gapped = evaluate_rule_signal_outcome(&RuleSignalOutcomeInput {
        market: KnownMarket::Kr,
        direction: RuleSignalDirection::Buy,
        signal_date: date(0),
        raised_at: at(0),
        horizon: OutcomeHorizon::Sixty,
        bars: &stock,
        benchmark: &bench,
    });
    assert_eq!(
        gapped,
        RuleSignalOutcome::Unavailable(RuleOutcomeUnavailable::TradingHalt)
    );
    let full = flat_series(0_i64..=60_i64, Currency::Krw, "1000");
    let sixty = evaluate_rule_signal_outcome(&RuleSignalOutcomeInput {
        market: KnownMarket::Kr,
        direction: RuleSignalDirection::Buy,
        signal_date: date(0),
        raised_at: at(0),
        horizon: OutcomeHorizon::Sixty,
        bars: &full,
        benchmark: &bench,
    });
    let RuleSignalOutcome::Resolved(resolved) = sixty else {
        panic!("60일 판정 기대");
    };
    assert_eq!(resolved.entry_date(), date(1));
    assert_eq!(resolved.exit_date(), date(60));
    assert_eq!(resolved.mae(), Ratio::new(Decimal::ZERO));
}

fn intraday(hour: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(
            1_749_999_600_i64
                .checked_add(86_400)
                .and_then(|value| value.checked_add(hour.checked_mul(3_600)?))
                .expect("시각"),
        ),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

#[test]
fn signal_raised_after_the_next_session_opened_enters_on_the_following_open() {
    let stock: Vec<Candle> = (0_i64..=7_i64)
        .map(|day| {
            let open = (1_000_i64 + day * 10).to_string();
            let close = (1_005_i64 + day * 10).to_string();
            bar(
                day,
                Currency::Krw,
                (open.as_str(), close.as_str(), open.as_str(), close.as_str()),
                1_000,
            )
        })
        .collect();
    let bench = flat_series(0_i64..=7_i64, Currency::Krw, "100");
    let judge = |raised_at: Timestamp| {
        evaluate_rule_signal_outcome(&RuleSignalOutcomeInput {
            market: KnownMarket::Kr,
            direction: RuleSignalDirection::Buy,
            signal_date: date(0),
            raised_at,
            horizon: OutcomeHorizon::Five,
            bars: &stock,
            benchmark: &bench,
        })
    };
    let RuleSignalOutcome::Resolved(after_close) = judge(at(0)) else {
        panic!("장 마감 뒤 신호 판정 기대");
    };
    assert_eq!(after_close.entry_date(), date(1));
    assert_eq!(after_close.exit_date(), date(5));
    assert_eq!(
        after_close.entry_basis(),
        RuleOutcomeEntryBasis::NextTradingDayOpen
    );
    let RuleSignalOutcome::Resolved(during_session) = judge(intraday(11)) else {
        panic!("장중 신호 판정 기대");
    };
    assert_eq!(during_session.entry_date(), date(2));
    assert_eq!(during_session.exit_date(), date(6));
    assert_eq!(
        during_session.entry_basis(),
        RuleOutcomeEntryBasis::OpenAfterRaisedDay
    );
    assert_ne!(during_session.net_return(), after_close.net_return());
    let short_bench = flat_series(0_i64..=5_i64, Currency::Krw, "100");
    assert_eq!(
        evaluate_rule_signal_outcome(&RuleSignalOutcomeInput {
            market: KnownMarket::Kr,
            direction: RuleSignalDirection::Buy,
            signal_date: date(0),
            raised_at: intraday(11),
            horizon: OutcomeHorizon::Five,
            bars: &stock,
            benchmark: &short_bench,
        }),
        RuleSignalOutcome::Pending
    );
}

#[test]
fn raised_time_outside_the_eastern_rule_falls_back_to_its_own_calendar_day() {
    let usd = |day: i64| bar(day, Currency::Usd, ("100", "100", "100", "100"), 1_000);
    let stock: Vec<Candle> = (0_i64..=7_i64).map(usd).collect();
    let bench: Vec<Candle> = (0_i64..=7_i64).map(usd).collect();
    let early = Timestamp::from_parts(
        UnixSeconds::new(946_771_200),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("2000년");
    let judge = |raised_at: Timestamp| {
        evaluate_rule_signal_outcome(&RuleSignalOutcomeInput {
            market: KnownMarket::Us,
            direction: RuleSignalDirection::Buy,
            signal_date: date(0),
            raised_at,
            horizon: OutcomeHorizon::Five,
            bars: &stock,
            benchmark: &bench,
        })
    };
    let RuleSignalOutcome::Resolved(old) = judge(early) else {
        panic!("이른 시각 판정 기대");
    };
    assert_eq!(old.entry_date(), date(1));
    let RuleSignalOutcome::Resolved(kst_next_day) = judge(at(1)) else {
        panic!("미국 신호 판정 기대");
    };
    assert_eq!(kst_next_day.entry_date(), date(1));
}

#[test]
fn stock_that_stops_trading_is_pending_until_the_index_confirms_it_is_gone() {
    let stock = vec![
        bar(
            0,
            Currency::Krw,
            ("10000", "10000", "10000", "10000"),
            1_000,
        ),
        bar(1, Currency::Krw, ("10000", "10000", "5000", "5000"), 1_000),
        bar(2, Currency::Krw, ("5000", "5000", "1000", "1000"), 1_000),
    ];
    let judge = |bench: &[Candle]| {
        evaluate_rule_signal_outcome(&RuleSignalOutcomeInput {
            market: KnownMarket::Kr,
            direction: RuleSignalDirection::Buy,
            signal_date: date(0),
            raised_at: at(0),
            horizon: OutcomeHorizon::Five,
            bars: &stock,
            benchmark: bench,
        })
    };
    assert_eq!(
        judge(&flat_series(0_i64..=5_i64, Currency::Krw, "100")),
        RuleSignalOutcome::Pending
    );
    assert_eq!(
        judge(&flat_series(0_i64..=21_i64, Currency::Krw, "100")),
        RuleSignalOutcome::Pending
    );
    let RuleSignalOutcome::Resolved(resolved) =
        judge(&flat_series(0_i64..=22_i64, Currency::Krw, "100"))
    else {
        panic!("상장폐지 판정 기대");
    };
    assert_eq!(resolved.exit_kind(), RuleOutcomeExitKind::Delisted);
    assert_eq!(resolved.exit_date(), date(2));
    assert_eq!(resolved.mae(), Ratio::new(Decimal::new(9, 1)));
}

#[test]
fn delayed_exit_bar_stays_pending_and_resolves_once_it_arrives() {
    let bench = flat_series(0_i64..=5_i64, Currency::Krw, "100");
    let delayed = flat_series(0_i64..=4_i64, Currency::Krw, "1000");
    assert_eq!(eval_kr_five(&delayed, &bench), RuleSignalOutcome::Pending);
    let arrived = flat_series(0_i64..=5_i64, Currency::Krw, "1000");
    let RuleSignalOutcome::Resolved(resolved) = eval_kr_five(&arrived, &bench) else {
        panic!("만기 판정 기대");
    };
    assert_eq!(resolved.exit_kind(), RuleOutcomeExitKind::Matured);
}

fn eval_kr_five(bars: &[Candle], benchmark: &[Candle]) -> RuleSignalOutcome {
    evaluate_rule_signal_outcome(&RuleSignalOutcomeInput {
        market: KnownMarket::Kr,
        direction: RuleSignalDirection::Buy,
        signal_date: date(0),
        raised_at: at(0),
        horizon: OutcomeHorizon::Five,
        bars,
        benchmark,
    })
}

#[test]
fn pending_and_missing_bars_or_benchmark_are_classified() {
    let short_stock = flat_series(0_i64..=3_i64, Currency::Krw, "1000");
    let short_bench = flat_series(0_i64..=3_i64, Currency::Krw, "100");
    assert_eq!(
        eval_kr_five(&short_stock, &short_bench),
        RuleSignalOutcome::Pending
    );

    let full_stock = flat_series(0_i64..=5_i64, Currency::Krw, "1000");
    let bench_five = flat_series(0_i64..=5_i64, Currency::Krw, "100");
    assert_eq!(
        eval_kr_five(&full_stock, &short_bench),
        RuleSignalOutcome::Pending
    );
    assert_eq!(eval_kr_five(&full_stock, &[]), RuleSignalOutcome::Pending);
    let long_stock = flat_series(0_i64..=25_i64, Currency::Krw, "1000");
    assert_eq!(
        eval_kr_five(&long_stock, &short_bench),
        RuleSignalOutcome::Unavailable(RuleOutcomeUnavailable::MissingBenchmark)
    );
    assert_eq!(eval_kr_five(&[], &bench_five), RuleSignalOutcome::Pending);
    let long_bench = flat_series(0_i64..=25_i64, Currency::Krw, "100");
    assert_eq!(
        eval_kr_five(&[], &long_bench),
        RuleSignalOutcome::Unavailable(RuleOutcomeUnavailable::MissingBars)
    );
    let only_signal = vec![bar(0, Currency::Krw, ("1000", "1000", "1000", "1000"), 100)];
    assert_eq!(
        eval_kr_five(&only_signal, &bench_five),
        RuleSignalOutcome::Pending
    );
    assert_eq!(
        eval_kr_five(&only_signal, &long_bench),
        RuleSignalOutcome::Unavailable(RuleOutcomeUnavailable::MissingBars)
    );
    let missing_entry = vec![bar(2, Currency::Krw, ("1000", "1000", "1000", "1000"), 100)];
    assert_eq!(
        eval_kr_five(&missing_entry, &bench_five),
        RuleSignalOutcome::Unavailable(RuleOutcomeUnavailable::TradingHalt)
    );
}

#[test]
fn empty_series_stay_pending_until_the_other_series_reaches_the_horizon() {
    let short_stock = flat_series(0_i64..=3_i64, Currency::Krw, "1000");
    let short_bench = flat_series(0_i64..=3_i64, Currency::Krw, "100");
    assert_eq!(eval_kr_five(&[], &[]), RuleSignalOutcome::Pending);
    assert_eq!(eval_kr_five(&short_stock, &[]), RuleSignalOutcome::Pending);
    assert_eq!(eval_kr_five(&[], &short_bench), RuleSignalOutcome::Pending);
}

#[test]
fn malformed_series_are_unavailable_even_before_the_horizon() {
    let short_stock = flat_series(0_i64..=3_i64, Currency::Krw, "1000");
    let short_bench = flat_series(0_i64..=3_i64, Currency::Krw, "100");
    let usd_bench = flat_series(0_i64..=3_i64, Currency::Usd, "100");
    let usd_stock = flat_series(0_i64..=3_i64, Currency::Usd, "1000");
    let mut unordered = flat_series(0_i64..=3_i64, Currency::Krw, "1000");
    unordered.reverse();
    assert_eq!(
        eval_kr_five(&short_stock, &usd_bench),
        RuleSignalOutcome::Unavailable(RuleOutcomeUnavailable::MissingBenchmark)
    );
    assert_eq!(
        eval_kr_five(&usd_stock, &short_bench),
        RuleSignalOutcome::Unavailable(RuleOutcomeUnavailable::MissingBars)
    );
    assert_eq!(
        eval_kr_five(&unordered, &short_bench),
        RuleSignalOutcome::Unavailable(RuleOutcomeUnavailable::MissingBars)
    );
}

#[test]
fn trading_halts_on_entry_exit_or_window_are_classified() {
    let bench_five = flat_series(0_i64..=5_i64, Currency::Krw, "100");
    let halt_entry: Vec<Candle> = (0_i64..=5_i64)
        .map(|day| {
            bar(
                day,
                Currency::Krw,
                ("1000", "1000", "1000", "1000"),
                if day == 1 { 0 } else { 100 },
            )
        })
        .collect();
    assert_eq!(
        eval_kr_five(&halt_entry, &bench_five),
        RuleSignalOutcome::Unavailable(RuleOutcomeUnavailable::TradingHalt)
    );
    let halt_exit: Vec<Candle> = (0_i64..=5_i64)
        .map(|day| {
            bar(
                day,
                Currency::Krw,
                ("1000", "1000", "1000", "1000"),
                if day == 5 { 0 } else { 100 },
            )
        })
        .collect();
    assert_eq!(
        eval_kr_five(&halt_exit, &bench_five),
        RuleSignalOutcome::Unavailable(RuleOutcomeUnavailable::TradingHalt)
    );
    let resumed = vec![
        bar(0, Currency::Krw, ("1000", "1000", "1000", "1000"), 100),
        bar(1, Currency::Krw, ("1000", "1000", "1000", "1000"), 100),
        bar(7, Currency::Krw, ("1000", "1000", "1000", "1000"), 100),
    ];
    assert_eq!(
        eval_kr_five(&resumed, &bench_five),
        RuleSignalOutcome::Unavailable(RuleOutcomeUnavailable::TradingHalt)
    );
    let halted_all = vec![
        bar(0, Currency::Krw, ("1000", "1000", "1000", "1000"), 100),
        bar(7, Currency::Krw, ("1000", "1000", "1000", "1000"), 100),
    ];
    assert_eq!(
        eval_kr_five(&halted_all, &bench_five),
        RuleSignalOutcome::Unavailable(RuleOutcomeUnavailable::TradingHalt)
    );
}

#[test]
fn price_discontinuity_and_overflow_are_classified() {
    let bench_five = flat_series(0_i64..=5_i64, Currency::Krw, "100");
    let split_jump: Vec<Candle> = (0_i64..=5_i64)
        .map(|day| {
            let price = if day >= 2 { "2000" } else { "1000" };
            bar(day, Currency::Krw, (price, price, price, price), 100)
        })
        .collect();
    assert_eq!(
        eval_kr_five(&split_jump, &bench_five),
        RuleSignalOutcome::Unavailable(RuleOutcomeUnavailable::PriceDiscontinuity)
    );
    let tiny = "0.0000000000000000000000000001";
    let huge = "79228162514264337593543950335";
    let overflow_bars: Vec<Candle> = (0_i64..=5_i64)
        .map(|day| {
            let price = if day == 0 { tiny } else { huge };
            bar(day, Currency::Krw, (price, price, price, price), 100)
        })
        .collect();
    assert_eq!(
        eval_kr_five(&overflow_bars, &bench_five),
        RuleSignalOutcome::Unavailable(RuleOutcomeUnavailable::PriceDiscontinuity)
    );
    let full_stock = flat_series(0_i64..=5_i64, Currency::Krw, "1000");
    let bench_overflow: Vec<Candle> = (0_i64..=5_i64)
        .map(|day| {
            let price = match day {
                1 => tiny,
                5 => huge,
                _ => "100",
            };
            bar(day, Currency::Krw, (price, price, price, price), 100)
        })
        .collect();
    assert_eq!(
        eval_kr_five(&full_stock, &bench_overflow),
        RuleSignalOutcome::Unavailable(RuleOutcomeUnavailable::PriceDiscontinuity)
    );
}
