use rust_decimal::Decimal;

use super::{
    RuleMeasurements, RuleParameters, RuleSignalDirection, RuleSignalSnapshot,
    RuleSignalSnapshotId, RuleSignalSnapshotIdError, RuleSignalSnapshotIdentity,
    RuleSignalSnapshotParts, RuleStopState, RuleVersion, RuleVersionError, Seconds, VolumeOutcome,
    Whole, Window, compute_version, measure_rule_signal,
};
use crate::rule_signal::{
    BuyConditionKind, BuyRuleInputs, BuyRuleVerdict, ConditionCheck, ConditionOutcome, HoldingEntry,
};
use crate::{
    AdjustmentBasis, Amount, BuySignalOccurrenceId, CalendarDate, CalendarYear, Candle,
    CandleObservation, CandlePeriod, CandleStatus, Currency, DayNumber, InstrumentId, KnownMarket,
    Money, MonthNumber, Nanosecond, OffsetSeconds, Ohlcv, Price, PriceAdjustment, Quantity, Ratio,
    Symbol, Timestamp, UnixSeconds,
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

fn candle(day: i64, high: i64, low: i64, close: i64, volume: i64) -> Candle {
    let ts = at(day);
    let mk = |value: i64| {
        Price::try_new(Money::new(Amount::new(Decimal::from(value)), Currency::Krw)).expect("가격")
    };
    Candle::try_new(
        InstrumentId::try_new("kr:005930").expect("종목"),
        crate::CandleTime::try_new(ts, CandlePeriod::Daily).expect("봉 시각"),
        PriceAdjustment::Adjusted(AdjustmentBasis::new(ts)),
        Ohlcv::try_new(
            mk(close),
            mk(high),
            mk(low),
            mk(close),
            Quantity::try_new(Decimal::from(volume)).expect("거래량"),
        )
        .expect("봉"),
        CandleObservation::new(ts, CandleStatus::Finalized),
    )
    .expect("일봉")
}

#[test]
fn rule_version_validates_hex_format_and_display() {
    let current = RuleVersion::current();
    assert_eq!(current.as_str().len(), 16);
    assert_eq!(current.to_string(), current.as_str());
    assert_eq!(RuleVersion::try_new(current.as_str()), Ok(current));
    assert_eq!(
        RuleVersion::try_new("0123456789abcdef"),
        Ok(RuleVersion(String::from("0123456789abcdef")))
    );
    for bad in ["", "short", "0123456789ABCDEF", "0123456789abcdeg"] {
        assert_eq!(
            RuleVersion::try_new(bad),
            Err(RuleVersionError::InvalidFormat)
        );
    }
}

#[test]
fn rule_version_changes_when_window_constants_change() {
    let current = RuleVersion::current();
    let base = RuleParameters::current();
    for params in [
        RuleParameters {
            trend: Window(61),
            ..base
        },
        RuleParameters {
            short_trend: Window(21),
            ..base
        },
        RuleParameters {
            year: Window(250),
            ..base
        },
        RuleParameters {
            year_minimum: Window(199),
            ..base
        },
        RuleParameters {
            squeeze_days: Window(6),
            ..base
        },
        RuleParameters {
            breakout: Window(19),
            ..base
        },
        RuleParameters {
            volume_short: Window(6),
            ..base
        },
        RuleParameters {
            volume_long: Window(59),
            ..base
        },
        RuleParameters {
            atr: Window(15),
            ..base
        },
    ] {
        assert_ne!(compute_version(&params), current);
    }
}

#[test]
fn rule_version_changes_when_threshold_constants_change() {
    let current = RuleVersion::current();
    let base = RuleParameters::current();
    for params in [
        RuleParameters {
            risk_seconds: Seconds(1_000),
            ..base
        },
        RuleParameters {
            price_ceiling: Whole(999),
            ..base
        },
        RuleParameters {
            volume_ceiling: Whole(999),
            ..base
        },
        RuleParameters {
            daily_jump: Whole(99),
            ..base
        },
        RuleParameters {
            squeeze_variance_percent: Whole(65),
            ..base
        },
        RuleParameters {
            near_high_floor: Amount::new(Decimal::new(85, 2)),
            ..base
        },
        RuleParameters {
            volume_spike_multiple: Amount::new(Decimal::new(4, 0)),
            ..base
        },
    ] {
        assert_ne!(compute_version(&params), current);
    }
}

#[test]
fn snapshot_id_validates_non_empty_ascii_graphic_bounds() {
    let valid = RuleSignalSnapshotId::try_new("snap-kr005930-1").expect("ID");
    assert_eq!(valid.as_str(), "snap-kr005930-1");
    assert_eq!(valid.to_string(), "snap-kr005930-1");
    for bad in ["", "has space", "line\nbreak", &"a".repeat(129)] {
        assert_eq!(
            RuleSignalSnapshotId::try_new(bad),
            Err(RuleSignalSnapshotIdError::Invalid)
        );
    }
}

fn sample_series() -> (Vec<Candle>, Vec<Candle>, HoldingEntry) {
    let mut bars = Vec::new();
    let mut bench = Vec::new();
    for index in 0_i64..200_i64 {
        let price = if index == 199 { 120 } else { 100 };
        let high = if index == 100 { 150 } else { price };
        let vol = if index >= 195 { 200 } else { 100 };
        bars.push(candle(index, high, price, price, vol));
        let bench_price = if index == 199 { 110 } else { 100 };
        bench.push(candle(index, bench_price, bench_price, bench_price, 100));
    }
    let entry = HoldingEntry {
        date: bars.first().expect("첫 봉").time().date(),
        price: Price::try_new(Money::new(
            Amount::new(Decimal::from(100_i32)),
            Currency::Krw,
        ))
        .expect("진입가"),
    };
    (bars, bench, entry)
}

#[test]
fn measurements_compute_exact_ratios_for_full_series() {
    let (bars, bench, entry) = sample_series();
    let inputs = BuyRuleInputs {
        bars: &bars,
        benchmark: &bench,
        disclosures: &[],
        judged_at: at(199),
    };
    let assessment = measure_rule_signal(&inputs, Some(&entry));
    let measured = assessment.measurements();
    assert_eq!(
        measured.close_to_year_high,
        Some(Ratio::new(Decimal::new(8, 1)))
    );
    assert_eq!(
        measured.relative_strength_20d,
        Some(Ratio::new(Decimal::new(1, 1)))
    );
    assert_eq!(
        measured.close_to_prior_20d_high,
        Some(Ratio::new(Decimal::new(12, 1)))
    );
    let expected_vol = crate::performance_arithmetic::Number::new(Decimal::from(60_000_i64))
        .div(crate::performance_arithmetic::Number::new(Decimal::from(
            32_500_i64,
        )))
        .expect("비율")
        .as_decimal();
    assert_eq!(
        measured.volume_ratio_5_to_60,
        Some(Ratio::new(expected_vol))
    );
    assert!(measured.close_to_ma60.is_some());
    assert!(measured.ma20_to_ma60.is_some());
    assert!(measured.stop_to_close.is_some());
    assert_eq!(assessment.stop_state(), RuleStopState::Holding);
    assert!(assessment.stop_outcome().is_some());
    assert_eq!(assessment.buy_report().verdict(), BuyRuleVerdict::Unmet);
    assert_eq!(
        assessment.signal_date(),
        Some(bars.last().expect("끝 봉").time().date())
    );
    assert_eq!(assessment.rule_version(), &RuleVersion::current());
}

fn rebuild_snapshot(snapshot: &RuleSignalSnapshot) -> RuleSignalSnapshot {
    RuleSignalSnapshot::from_parts(RuleSignalSnapshotParts {
        snapshot_id: snapshot.snapshot_id().clone(),
        occurrence_id: snapshot.occurrence_id().cloned(),
        instrument: snapshot.instrument().clone(),
        market: snapshot.market(),
        symbol: snapshot.symbol().clone(),
        direction: snapshot.direction(),
        signal_date: snapshot.signal_date(),
        raised_at: snapshot.raised_at(),
        rule_version: snapshot.rule_version().clone(),
        buy_verdict: snapshot.buy_verdict(),
        checks: snapshot.checks().to_vec(),
        volume: snapshot.volume(),
        stop_state: snapshot.stop_state(),
        measurements: snapshot.measurements(),
    })
}

#[test]
fn snapshot_from_assessment_and_from_parts_round_trip() {
    let (bars, bench, entry) = sample_series();
    let assessment = measure_rule_signal(
        &BuyRuleInputs {
            bars: &bars,
            benchmark: &bench,
            disclosures: &[],
            judged_at: at(199),
        },
        Some(&entry),
    );
    let check = ConditionCheck::new(
        BuyConditionKind::CloseAboveLongAverage,
        ConditionOutcome::Met,
    );
    assert_eq!(check.kind(), BuyConditionKind::CloseAboveLongAverage);
    assert_eq!(check.outcome(), ConditionOutcome::Met);
    let snapshot = RuleSignalSnapshot::from_assessment(
        RuleSignalSnapshotIdentity {
            snapshot_id: RuleSignalSnapshotId::try_new("snap-1").expect("ID"),
            occurrence_id: Some(BuySignalOccurrenceId::try_new("occ-1").expect("발생")),
            instrument: InstrumentId::try_new("kr:005930").expect("종목"),
            market: KnownMarket::Kr,
            symbol: Symbol::try_new("005930").expect("코드"),
            direction: RuleSignalDirection::Buy,
            raised_at: at(199),
        },
        &assessment,
    );
    assert_eq!(snapshot.snapshot_id().as_str(), "snap-1");
    assert_eq!(
        snapshot.occurrence_id().map(BuySignalOccurrenceId::as_str),
        Some("occ-1")
    );
    assert_eq!(snapshot.instrument().as_str(), "kr:005930");
    assert_eq!(snapshot.market(), KnownMarket::Kr);
    assert_eq!(snapshot.symbol().as_str(), "005930");
    assert_eq!(snapshot.direction(), RuleSignalDirection::Buy);
    assert_eq!(
        snapshot.signal_date(),
        bars.last().expect("끝 봉").time().date()
    );
    assert_eq!(snapshot.raised_at(), at(199));
    assert_eq!(snapshot.rule_version(), &RuleVersion::current());
    assert_eq!(snapshot.buy_verdict(), BuyRuleVerdict::Unmet);
    assert_eq!(snapshot.checks().len(), BuyConditionKind::ALL.len());
    assert_eq!(snapshot.volume(), VolumeOutcome::Normal);
    assert_eq!(snapshot.stop_state(), RuleStopState::Holding);
    assert_eq!(snapshot.measurements(), assessment.measurements());
    assert!(
        snapshot
            .met_conditions()
            .contains(&BuyConditionKind::CloseAboveLongAverage)
    );
    assert_eq!(rebuild_snapshot(&snapshot), snapshot);
}

#[test]
fn empty_and_unordered_series_yield_default_measurements() {
    let empty = measure_rule_signal(
        &BuyRuleInputs {
            bars: &[],
            benchmark: &[],
            disclosures: &[],
            judged_at: at(10),
        },
        None,
    );
    assert_eq!(empty.measurements(), RuleMeasurements::default());
    assert_eq!(empty.signal_date(), None);
    assert_eq!(empty.stop_state(), RuleStopState::Unavailable);
    let fallback_snapshot = RuleSignalSnapshot::from_assessment(
        RuleSignalSnapshotIdentity {
            snapshot_id: RuleSignalSnapshotId::try_new("snap-empty").expect("ID"),
            occurrence_id: None,
            instrument: InstrumentId::try_new("us:AAPL").expect("종목"),
            market: KnownMarket::Us,
            symbol: Symbol::try_new("AAPL").expect("코드"),
            direction: RuleSignalDirection::Sell,
            raised_at: at(10),
        },
        &empty,
    );
    assert_eq!(
        fallback_snapshot.signal_date(),
        at(10).offset_calendar_date()
    );
    let unordered = [candle(5, 100, 100, 100, 10), candle(4, 100, 100, 100, 10)];
    let bad = measure_rule_signal(
        &BuyRuleInputs {
            bars: &unordered,
            benchmark: &[],
            disclosures: &[],
            judged_at: at(5),
        },
        None,
    );
    assert_eq!(bad.measurements(), RuleMeasurements::default());
    assert_eq!(bad.signal_date(), None);

    let ordered = [candle(4, 100, 100, 100, 10), candle(5, 100, 100, 100, 10)];
    let bad_bench = measure_rule_signal(
        &BuyRuleInputs {
            bars: &ordered,
            benchmark: &unordered,
            disclosures: &[],
            judged_at: at(5),
        },
        None,
    );
    assert_eq!(bad_bench.measurements().relative_strength_20d, None);
}

#[test]
fn breached_stop_stale_benchmark_short_bars_and_zero_volume_are_covered() {
    let drop_bars: Vec<Candle> = (0_i64..20_i64)
        .map(|index| {
            let price = if index == 19 { 50 } else { 100 };
            candle(index, price, price, price, 10)
        })
        .collect();
    let stale_bench = [candle(0, 100, 100, 100, 10)];
    let entry = HoldingEntry {
        date: CalendarDate::from_parts(
            CalendarYear::new(2025),
            MonthNumber::new(1),
            DayNumber::new(1),
        )
        .expect("날짜"),
        price: Price::try_new(Money::new(
            Amount::new(Decimal::from(100_i32)),
            Currency::Krw,
        ))
        .expect("진입가"),
    };
    let breached = measure_rule_signal(
        &BuyRuleInputs {
            bars: &drop_bars,
            benchmark: &stale_bench,
            disclosures: &[],
            judged_at: at(19),
        },
        Some(&entry),
    );
    assert_eq!(breached.stop_state(), RuleStopState::Breached);
    assert!(breached.measurements().stop_to_close.is_some());
    assert_eq!(breached.measurements().relative_strength_20d, None);
    assert_eq!(breached.judgement().buy(), BuyRuleVerdict::Unmet);

    let short_bars = [candle(0, 100, 100, 100, 0)];
    let undetermined = measure_rule_signal(
        &BuyRuleInputs {
            bars: &short_bars,
            benchmark: &[],
            disclosures: &[],
            judged_at: at(0),
        },
        Some(&entry),
    );
    assert_eq!(undetermined.stop_state(), RuleStopState::Unavailable);
    assert_eq!(undetermined.measurements().stop_to_close, None);

    let zero_vol_bars: Vec<Candle> = (0_i64..60_i64)
        .map(|day| candle(day, 100, 100, 100, 0))
        .collect();
    let zero_vol = measure_rule_signal(
        &BuyRuleInputs {
            bars: &zero_vol_bars,
            benchmark: &[],
            disclosures: &[],
            judged_at: at(59),
        },
        None,
    );
    assert_eq!(zero_vol.measurements().volume_ratio_5_to_60, None);
}

#[test]
fn relative_strength_returns_none_for_short_benchmark_or_late_listing() {
    let stock: Vec<Candle> = (20_i64..=30_i64)
        .map(|day| candle(day, 100, 100, 100, 10))
        .collect();
    let short_bench: Vec<Candle> = (20_i64..=30_i64)
        .map(|day| candle(day, 100, 100, 100, 10))
        .collect();
    let short_out = measure_rule_signal(
        &BuyRuleInputs {
            bars: &stock,
            benchmark: &short_bench,
            disclosures: &[],
            judged_at: at(30),
        },
        None,
    );
    assert_eq!(short_out.measurements().relative_strength_20d, None);

    let full_bench: Vec<Candle> = (0_i64..=30_i64)
        .map(|day| candle(day, 100, 100, 100, 10))
        .collect();
    let late_listing = measure_rule_signal(
        &BuyRuleInputs {
            bars: &stock,
            benchmark: &full_bench,
            disclosures: &[],
            judged_at: at(30),
        },
        None,
    );
    assert_eq!(late_listing.measurements().relative_strength_20d, None);
}
