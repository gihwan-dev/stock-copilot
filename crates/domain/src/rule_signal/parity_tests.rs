use rust_decimal::Decimal;

use super::{
    BuyConditionKind, BuyRuleInputs, BuyRuleVerdict, ConditionOutcome, HoldingEntry,
    TrailingStopOutcome, VolumeOutcome, assess_buy_rule, assess_trailing_stop, distance, larger,
    times,
};
use crate::candle::tests::{at, price};
use crate::{
    AdjustmentBasis, Amount, Candle, CandleObservation, CandlePeriod, CandleStatus, CandleTime,
    Currency, InstrumentId, NumericInput, Ohlcv, PriceAdjustment, Quantity,
};

mod cases;

pub(super) struct ParityCase {
    name: &'static str,
    market: &'static str,
    open: &'static str,
    high: &'static str,
    low: &'static str,
    close: &'static str,
    volume: &'static str,
    index: &'static str,
    halted: &'static [usize],
    entry: Option<usize>,
    trend_close: &'static str,
    trend_ma: &'static str,
    near_high: &'static str,
    relative: &'static str,
    breakout: &'static str,
    volume_state: &'static str,
    verdict: &'static str,
    stop: &'static str,
    stop_line: &'static str,
}

const KNOWN: &[(&str, &str, &str, &str)] = &[
    (
        "kr_halted_recent",
        "stop_line",
        "5118.7142857143",
        "4989.7142857142857142857142857",
    ),
    ("kr_reverse_split", "breakout", "met", "none"),
    ("kr_reverse_split", "verdict", "met", "unmet"),
    (
        "us_halted_recent",
        "stop_line",
        "178.1092857143",
        "174.27785714285714285714285714",
    ),
    ("us_reverse_split", "breakout", "met", "none"),
    ("us_reverse_split", "verdict", "met", "unmet"),
    ("us_relative_tie_cents", "relative", "met", "unmet"),
];

fn currency_of(case: &ParityCase) -> Currency {
    match case.market {
        "us" => Currency::Usd,
        _ => Currency::Krw,
    }
}

fn values(text: &'static str) -> Vec<&'static str> {
    text.split_whitespace().collect()
}

fn quantity(text: &str) -> Quantity {
    Quantity::parse(&NumericInput::try_new(text).expect("입력")).expect("수량")
}

struct Row {
    open: &'static str,
    high: &'static str,
    low: &'static str,
    close: &'static str,
    volume: &'static str,
}

fn candle(day: usize, row: &Row, currency: Currency) -> Candle {
    let index = i64::try_from(day).expect("일");
    Candle::try_new(
        InstrumentId::try_new("parity").expect("종목"),
        CandleTime::try_new(at(index), CandlePeriod::Daily).expect("시각"),
        PriceAdjustment::Adjusted(AdjustmentBasis::new(at(900))),
        Ohlcv::try_new(
            price(row.open, currency),
            price(row.high, currency),
            price(row.low, currency),
            price(row.close, currency),
            quantity(row.volume),
        )
        .expect("OHLC"),
        CandleObservation::new(at(900), CandleStatus::Finalized),
    )
    .expect("봉")
}

fn rows(case: &ParityCase) -> Vec<Row> {
    let opens = values(case.open);
    let highs = values(case.high);
    let lows = values(case.low);
    let closes = values(case.close);
    let volumes = values(case.volume);
    assert_eq!(opens.len(), closes.len(), "{}", case.name);
    opens
        .iter()
        .zip(highs)
        .zip(lows)
        .zip(&closes)
        .zip(volumes)
        .map(|((((open, high), low), close), volume)| Row {
            open,
            high,
            low,
            close,
            volume,
        })
        .collect()
}

fn stock(case: &ParityCase, all: &[Row]) -> Vec<Candle> {
    all.iter()
        .enumerate()
        .filter(|(day, _row)| !case.halted.contains(day))
        .map(|(day, row)| candle(day, row, currency_of(case)))
        .collect()
}

fn benchmark(case: &ParityCase) -> Vec<Candle> {
    values(case.index)
        .into_iter()
        .enumerate()
        .map(|(day, close)| {
            candle(
                day,
                &Row {
                    open: close,
                    high: close,
                    low: close,
                    close,
                    volume: "0",
                },
                currency_of(case),
            )
        })
        .collect()
}

const fn condition_text(outcome: ConditionOutcome) -> &'static str {
    match outcome {
        ConditionOutcome::Met => "met",
        ConditionOutcome::Unmet => "unmet",
        ConditionOutcome::Undetermined(_) => "none",
    }
}

const fn volume_text(outcome: VolumeOutcome) -> &'static str {
    match outcome {
        VolumeOutcome::Normal => "normal",
        VolumeOutcome::Spike => "spike",
        VolumeOutcome::Undetermined(_) => "none",
    }
}

const fn verdict_text(verdict: BuyRuleVerdict) -> &'static str {
    match verdict {
        BuyRuleVerdict::Met => "met",
        BuyRuleVerdict::Unmet => "unmet",
    }
}

fn line_matches(expected: &str, found: Decimal) -> bool {
    let wanted = NumericInput::try_new(expected)
        .expect("입력")
        .parse_amount()
        .expect("손절선");
    let gap = distance(wanted, Amount::new(found));
    let scale = larger(
        Amount::new(wanted.as_decimal().abs()),
        Amount::new(Decimal::ONE),
    );
    gap.as_decimal() <= times(scale, Amount::new(Decimal::new(1, 9))).as_decimal()
}

struct Mismatch {
    case: &'static str,
    field: &'static str,
    expected: String,
    found: String,
}

fn compare(found: &mut Vec<Mismatch>, case: &ParityCase, field: &'static str, pair: (&str, &str)) {
    let (expected, actual) = pair;
    if expected != actual {
        found.push(Mismatch {
            case: case.name,
            field,
            expected: expected.to_owned(),
            found: actual.to_owned(),
        });
    }
}

fn stop_of(case: &ParityCase, all: &[Row], bars: &[Candle]) -> (&'static str, Option<Decimal>) {
    let Some(signal) = case.entry else {
        return ("none", None);
    };
    let day = signal.checked_add(1).expect("진입일");
    let row = all.get(day).expect("진입 봉");
    let entry = HoldingEntry {
        date: candle(day, row, currency_of(case)).time().date(),
        price: price(row.open, currency_of(case)),
    };
    match assess_trailing_stop(bars, &entry) {
        TrailingStopOutcome::Breached(line) => {
            ("breached", Some(line.as_money().amount().as_decimal()))
        }
        TrailingStopOutcome::Holding(line) => {
            ("holding", Some(line.as_money().amount().as_decimal()))
        }
        TrailingStopOutcome::Undetermined(_) => ("none", None),
    }
}

fn check(case: &ParityCase, found: &mut Vec<Mismatch>) {
    let all = rows(case);
    let bars = stock(case, &all);
    let index = benchmark(case);
    let report = assess_buy_rule(&BuyRuleInputs {
        bars: &bars,
        benchmark: &index,
        disclosures: &[],
        judged_at: at(i64::try_from(all.len()).expect("일")),
    });
    let outcome = |kind: BuyConditionKind| {
        report
            .checks()
            .iter()
            .find(|check| check.kind() == kind)
            .map_or("missing", |check| condition_text(check.outcome()))
    };
    for (field, expected, kind) in [
        (
            "trend_close",
            case.trend_close,
            BuyConditionKind::CloseAboveLongAverage,
        ),
        (
            "trend_ma",
            case.trend_ma,
            BuyConditionKind::ShortAverageAboveLong,
        ),
        ("near_high", case.near_high, BuyConditionKind::NearYearHigh),
        (
            "relative",
            case.relative,
            BuyConditionKind::IndexOutperformance,
        ),
        ("breakout", case.breakout, BuyConditionKind::SqueezeBreakout),
    ] {
        compare(found, case, field, (expected, outcome(kind)));
    }
    compare(
        found,
        case,
        "no_risk_disclosure",
        ("met", outcome(BuyConditionKind::NoRiskDisclosure)),
    );
    compare(
        found,
        case,
        "volume",
        (case.volume_state, volume_text(report.volume())),
    );
    compare(
        found,
        case,
        "verdict",
        (case.verdict, verdict_text(report.verdict())),
    );
    check_stop(case, &all, &bars, found);
}

fn check_stop(case: &ParityCase, all: &[Row], bars: &[Candle], found: &mut Vec<Mismatch>) {
    let (state, line) = stop_of(case, all, bars);
    compare(found, case, "stop", (case.stop, state));
    if let Some(value) = line
        && !line_matches(case.stop_line, value)
    {
        found.push(Mismatch {
            case: case.name,
            field: "stop_line",
            expected: case.stop_line.to_owned(),
            found: value.to_string(),
        });
    }
}

#[test]
fn rule_functions_match_signal_eval_definitions_on_synthetic_cases() {
    let mut found = Vec::new();
    for case in cases::CASES {
        check(case, &mut found);
    }
    let listed: Vec<(&str, &str, &str, &str)> = found
        .iter()
        .map(|mismatch| {
            (
                mismatch.case,
                mismatch.field,
                mismatch.expected.as_str(),
                mismatch.found.as_str(),
            )
        })
        .collect();
    assert_eq!(listed, KNOWN);
}

#[test]
fn parity_cases_cover_both_markets_and_every_outcome() {
    let markets: Vec<&str> = cases::CASES.iter().map(|case| case.market).collect();
    assert!(markets.contains(&"kr") && markets.contains(&"us"));
    assert!(cases::CASES.len() >= 40);
    for wanted in ["met", "unmet", "none"] {
        assert!(
            cases::CASES.iter().any(|case| case.breakout == wanted),
            "{wanted}"
        );
    }
    for wanted in ["breached", "holding"] {
        assert!(
            cases::CASES.iter().any(|case| case.stop == wanted),
            "{wanted}"
        );
    }
    assert!(cases::CASES.iter().any(|case| case.verdict == "met"));
    assert!(cases::CASES.iter().any(|case| case.volume_state == "spike"));
}
