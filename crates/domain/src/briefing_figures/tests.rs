use super::{
    BriefingPosition, DailyBasis, FigureGap, TotalScope, briefing_figures, daily_basis,
    within_a_day,
};
use crate::{
    AcquisitionPrice, Amount, BriefingRate, ConfirmedCause, Currency, DailyProfitLoss,
    ExRightsNotice, FxPair, FxRate, FxRateKind, FxSource, Holding, HoldingObservation,
    ImportanceInput, ImportanceReason, ImportanceThresholds, Market, MarketCalendar, MarketSession,
    Money, Nanosecond, NumericInput, OffsetSeconds, Quantity, Ratio, ReportConflict,
    ReportedHolding, ResolvedOrderInstrument, SessionData, SessionInformation, Symbol,
    TimeInterval, Timestamp, UnixSeconds, judge_importance,
};
use rust_decimal::Decimal;

fn input(raw: &str) -> NumericInput {
    NumericInput::try_new(raw).expect("입력")
}

fn ratio(raw: &str) -> Ratio {
    Ratio::parse(&input(raw)).expect("비율")
}

fn money(raw: &str, currency: Currency) -> Money {
    Money::parse(&input(raw), currency).expect("금액")
}

fn time(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn symbol(raw: &str) -> Symbol {
    Symbol::try_new(raw).expect("심볼")
}

struct Held<'a> {
    symbol: &'a str,
    currency: Currency,
    valuation: Option<Money>,
    daily: Option<(&'a str, &'a str)>,
}

fn holding(held: &Held<'_>) -> Holding {
    let instrument = ResolvedOrderInstrument::from_master_lookup_result(
        symbol(held.symbol),
        match held.currency {
            Currency::Krw => Market::Kr,
            Currency::Usd => Market::Us,
        },
    )
    .expect("종목");
    let report = held.valuation.map(|valuation| {
        let reported = ReportedHolding::new(valuation, money("0", held.currency), ratio("0"))
            .expect("보고 평가");
        match held.daily {
            Some((amount, rate)) => reported
                .with_daily_profit_loss(DailyProfitLoss::new(
                    money(amount, held.currency),
                    ratio(rate),
                ))
                .expect("일간"),
            None => reported,
        }
    });
    Holding::new(
        instrument,
        Quantity::parse(&input("1")).expect("수량"),
        AcquisitionPrice::try_new(money("0", held.currency)).expect("원가"),
        HoldingObservation::new(None, report, time(1000)),
    )
    .expect("보유")
}

fn krw(
    symbol: &'static str,
    valuation: &str,
    daily: Option<(&'static str, &'static str)>,
) -> Holding {
    holding(&Held {
        symbol,
        currency: Currency::Krw,
        valuation: Some(money(valuation, Currency::Krw)),
        daily,
    })
}

fn usd(
    symbol: &'static str,
    valuation: &str,
    daily: Option<(&'static str, &'static str)>,
) -> Holding {
    holding(&Held {
        symbol,
        currency: Currency::Usd,
        valuation: Some(money(valuation, Currency::Usd)),
        daily,
    })
}

fn fx(kind: FxRateKind) -> FxRate {
    FxRate::parse(
        &input("1000"),
        FxPair::UsdKrw,
        kind,
        TimeInterval::try_new(time(1000), time(1060)).expect("구간"),
        FxSource::TossOpenApi,
    )
    .expect("환율")
}

fn current<'a>(holdings: &[&'a Holding]) -> Vec<BriefingPosition<'a>> {
    holdings
        .iter()
        .map(|holding| BriefingPosition {
            holding,
            basis: DailyBasis::Current,
        })
        .collect()
}

fn known(raw: &str) -> BriefingRate {
    BriefingRate::from_ratio(ratio(raw))
}

#[test]
fn contribution_and_weight_are_shares_of_the_total_holdings_valuation() {
    let first = krw("005930", "600000", Some(("-6000", "-0.01")));
    let second = krw("000660", "400000", Some(("8000", "0.02")));
    let figures = briefing_figures(&current(&[&first, &second]), None);
    let samsung = figures.of(&symbol("005930")).expect("삼성전자");
    assert_eq!(samsung.symbol(), &symbol("005930"));
    assert_eq!(samsung.change(), Ok(known("-0.01")));
    assert_eq!(samsung.contribution(), Ok(known("-0.006")));
    assert_eq!(samsung.weight(), Ok(known("0.6")));
    let hynix = figures.of(&symbol("000660")).expect("하이닉스");
    assert_eq!(hynix.change(), Ok(known("0.02")));
    assert_eq!(hynix.contribution(), Ok(known("0.008")));
    assert_eq!(hynix.weight(), Ok(known("0.4")));
    assert_eq!(figures.total_daily(), Ok(money("2000", Currency::Krw)));
    assert_eq!(figures.holdings().len(), 2);
    assert_eq!(figures.of(&symbol("AAPL")), None);
}

#[test]
fn dollar_holdings_are_converted_at_the_mid_rate() {
    let domestic = krw("005930", "900000", Some(("9000", "0.01")));
    let foreign = usd("AAPL", "100", Some(("-5", "-0.05")));
    let figures = briefing_figures(&current(&[&domestic, &foreign]), Some(fx(FxRateKind::Mid)));
    let apple = figures.of(&symbol("AAPL")).expect("애플");
    assert_eq!(apple.change(), Ok(known("-0.05")));
    assert_eq!(apple.contribution(), Ok(known("-0.005")));
    assert_eq!(apple.weight(), Ok(known("0.1")));
    assert_eq!(figures.total_daily(), Ok(money("4000", Currency::Krw)));
}

#[test]
fn missing_exchange_rate_empties_only_the_dollar_holding_and_marks_a_partial_total() {
    let domestic = krw("005930", "900000", Some(("9000", "0.01")));
    let foreign = usd("AAPL", "100", Some(("-5", "-0.05")));
    for rate in [None, Some(fx(FxRateKind::Buy))] {
        let figures = briefing_figures(&current(&[&domestic, &foreign]), rate);
        let apple = figures.of(&symbol("AAPL")).expect("애플");
        assert_eq!(apple.change(), Ok(known("-0.05")));
        assert_eq!(apple.contribution(), Err(FigureGap::ExchangeRate));
        assert_eq!(apple.weight(), Err(FigureGap::ExchangeRate));
        let samsung = figures.of(&symbol("005930")).expect("삼성전자");
        assert_eq!(samsung.change(), Ok(known("0.01")));
        assert_eq!(samsung.contribution(), Ok(known("0.01")));
        assert_eq!(samsung.weight(), Ok(known("1")));
        assert_eq!(figures.total_daily(), Err(FigureGap::ExchangeRate));
        assert_eq!(figures.scope(), TotalScope::Partial);
    }
}

#[test]
fn a_complete_total_is_marked_whole() {
    let domestic = krw("005930", "900000", Some(("9000", "0.01")));
    let foreign = usd("AAPL", "100", Some(("-5", "-0.05")));
    let figures = briefing_figures(&current(&[&domestic, &foreign]), Some(fx(FxRateKind::Mid)));
    assert_eq!(figures.scope(), TotalScope::Whole);
    assert_eq!(
        briefing_figures(&current(&[]), None).scope(),
        TotalScope::Whole
    );
}

fn reason_of(
    figures: &super::BriefingFigures,
    code: &str,
    confirmed: ConfirmedCause,
) -> ImportanceReason {
    let found = figures.of(&symbol(code)).expect("종목");
    judge_importance(
        &ImportanceInput {
            risk_disclosure: None,
            change: found.change().ok(),
            contribution: found.contribution().ok(),
            weight: found.weight().ok(),
            confirmed_cause: confirmed,
            ex_rights: ExRightsNotice::Absent,
            conflict: ReportConflict::Absent,
        },
        &ImportanceThresholds::standard(),
    )
    .reason()
}

#[test]
fn contribution_rules_still_fire_for_other_holdings_when_the_rate_is_missing() {
    let fallen = krw("005930", "300000", Some(("-30000", "-0.1")));
    let steady = krw("000660", "700000", Some(("2100", "0.003")));
    let foreign = usd("AAPL", "100", Some(("-5", "-0.05")));
    let figures = briefing_figures(&current(&[&fallen, &steady, &foreign]), None);
    assert_eq!(
        reason_of(&figures, "005930", ConfirmedCause::Present),
        ImportanceReason::LargeContribution
    );
    assert_eq!(
        reason_of(&figures, "000660", ConfirmedCause::Present),
        ImportanceReason::NotableContribution
    );
    assert_eq!(
        reason_of(&figures, "AAPL", ConfirmedCause::Absent),
        ImportanceReason::UnconfirmedMove
    );
}

#[test]
fn the_move_and_weight_rule_still_fires_when_the_rate_is_missing() {
    let heavy = krw("005930", "300000", Some(("-1200", "-0.08")));
    let rest = krw("000660", "700000", None);
    let foreign = usd("AAPL", "100", Some(("-5", "-0.05")));
    let figures = briefing_figures(&current(&[&heavy, &rest, &foreign]), None);
    let found = figures.of(&symbol("005930")).expect("삼성전자");
    assert_eq!(found.weight(), Ok(known("0.3")));
    assert_eq!(
        reason_of(&figures, "005930", ConfirmedCause::Present),
        ImportanceReason::LargeMoveAndWeight
    );
}

#[test]
fn missing_daily_change_is_reported_as_its_own_gap() {
    let moved = krw("005930", "500000", Some(("5000", "0.01")));
    let silent = krw("000660", "500000", None);
    let figures = briefing_figures(&current(&[&moved, &silent]), None);
    let hynix = figures.of(&symbol("000660")).expect("하이닉스");
    assert_eq!(hynix.change(), Err(FigureGap::DailyChange));
    assert_eq!(hynix.contribution(), Err(FigureGap::DailyChange));
    assert_eq!(hynix.weight(), Ok(known("0.5")));
    let samsung = figures.of(&symbol("005930")).expect("삼성전자");
    assert_eq!(samsung.contribution(), Ok(known("0.005")));
    assert_eq!(figures.total_daily(), Err(FigureGap::DailyChange));
}

#[test]
fn missing_valuation_empties_only_that_holding() {
    let valued = krw("005930", "500000", Some(("5000", "0.01")));
    let unvalued = holding(&Held {
        symbol: "000660",
        currency: Currency::Krw,
        valuation: None,
        daily: None,
    });
    let figures = briefing_figures(&current(&[&valued, &unvalued]), None);
    let samsung = figures.of(&symbol("005930")).expect("삼성전자");
    assert_eq!(samsung.change(), Ok(known("0.01")));
    assert_eq!(samsung.contribution(), Ok(known("0.01")));
    assert_eq!(samsung.weight(), Ok(known("1")));
    let hynix = figures.of(&symbol("000660")).expect("하이닉스");
    assert_eq!(hynix.weight(), Err(FigureGap::Valuation));
    assert_eq!(hynix.contribution(), Err(FigureGap::DailyChange));
    assert_eq!(figures.scope(), TotalScope::Partial);
}

#[test]
fn the_same_symbol_in_two_accounts_is_added_up() {
    let first = krw("005930", "300000", Some(("3000", "0.01")));
    let second = krw("005930", "200000", Some(("2000", "0.01")));
    let other = krw("000660", "500000", Some(("-1000", "-0.002")));
    let figures = briefing_figures(&current(&[&first, &second, &other]), None);
    assert_eq!(figures.holdings().len(), 2);
    let samsung = figures.of(&symbol("005930")).expect("삼성전자");
    assert_eq!(samsung.change(), Ok(known("0.01")));
    assert_eq!(samsung.contribution(), Ok(known("0.005")));
    assert_eq!(samsung.weight(), Ok(known("0.5")));
    assert_eq!(figures.total_daily(), Ok(money("4000", Currency::Krw)));
}

#[test]
fn the_second_account_fills_a_change_the_first_did_not_have() {
    let first = krw("005930", "300000", None);
    let second = krw("005930", "200000", Some(("2000", "0.01")));
    let figures = briefing_figures(&current(&[&first, &second]), None);
    let samsung = figures.of(&symbol("005930")).expect("삼성전자");
    assert_eq!(samsung.change(), Ok(known("0.01")));
    assert_eq!(samsung.contribution(), Err(FigureGap::DailyChange));
    assert_eq!(samsung.weight(), Ok(known("1")));
}

#[test]
fn zero_total_valuation_gives_no_share() {
    let empty = krw("005930", "0", Some(("0", "0")));
    let figures = briefing_figures(&current(&[&empty]), None);
    let samsung = figures.of(&symbol("005930")).expect("삼성전자");
    assert_eq!(samsung.contribution(), Err(FigureGap::Valuation));
    assert_eq!(samsung.weight(), Err(FigureGap::Valuation));
    assert_eq!(figures.total_daily(), Ok(money("0", Currency::Krw)));
}

#[test]
fn overflowing_totals_are_a_valuation_gap() {
    let huge = Money::new(Amount::new(Decimal::MAX), Currency::Krw);
    let first = holding(&Held {
        symbol: "005930",
        currency: Currency::Krw,
        valuation: Some(huge),
        daily: Some(("1", "0")),
    });
    let second = holding(&Held {
        symbol: "000660",
        currency: Currency::Krw,
        valuation: Some(huge),
        daily: Some(("1", "0")),
    });
    let figures = briefing_figures(&current(&[&first, &second]), None);
    let samsung = figures.of(&symbol("005930")).expect("삼성전자");
    assert_eq!(samsung.weight(), Err(FigureGap::Valuation));
    assert_eq!(samsung.contribution(), Err(FigureGap::Valuation));
    assert_eq!(figures.total_daily(), Ok(money("2", Currency::Krw)));
}

#[test]
fn no_holdings_means_no_rows_and_a_zero_total() {
    let figures = briefing_figures(&current(&[]), None);
    assert_eq!(figures.holdings().len(), 0);
    assert_eq!(figures.total_daily(), Ok(money("0", Currency::Krw)));
}

#[test]
fn restored_figures_expose_what_was_stored() {
    let restored = super::HoldingFigures::restore(
        symbol("005930"),
        Ok(known("0.01")),
        Err(FigureGap::ExchangeRate),
        Err(FigureGap::Valuation),
    );
    assert_eq!(restored.symbol(), &symbol("005930"));
    assert_eq!(restored.change(), Ok(known("0.01")));
    assert_eq!(restored.contribution(), Err(FigureGap::ExchangeRate));
    assert_eq!(restored.weight(), Err(FigureGap::Valuation));
}

fn kst(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

const DAY: i64 = 86_400;
const OPEN: i64 = 0;
const CLOSE: i64 = 23_400;

fn trading_day(day: i64) -> MarketSession {
    let open = kst(day.saturating_mul(DAY).saturating_add(OPEN));
    let close = kst(day.saturating_mul(DAY).saturating_add(CLOSE));
    MarketSession::try_new(
        open.offset_calendar_date(),
        SessionInformation::Kr {
            pre_market: None,
            regular_market: Some(
                SessionData::try_new(TimeInterval::try_new(open, close).expect("구간"), None)
                    .expect("세션"),
            ),
            after_market: None,
        },
    )
    .expect("거래일")
}

fn closed_day(day: i64) -> MarketSession {
    MarketSession::holiday(
        kst(day.saturating_mul(DAY)).offset_calendar_date(),
        &Market::Kr,
    )
}

fn calendar(previous: MarketSession, today: MarketSession, next: MarketSession) -> MarketCalendar {
    MarketCalendar::try_new(previous, today, next).expect("달력")
}

fn basis_at(received: i64, now: i64, found: Option<&MarketCalendar>) -> DailyBasis {
    daily_basis(found, kst(received), kst(now))
}

#[test]
fn daily_figures_count_only_for_a_regular_session_within_a_day() {
    let weekday = calendar(trading_day(9), trading_day(10), trading_day(11));
    let holiday = calendar(trading_day(7), closed_day(10), trading_day(11));
    let ten = 10_i64.saturating_mul(DAY);
    let cases = [
        (
            "장 중",
            ten + 3_600,
            ten + 7_200,
            Some(&weekday),
            DailyBasis::Current,
        ),
        (
            "마감 20분 뒤",
            ten + CLOSE,
            ten + CLOSE + 1_200,
            Some(&weekday),
            DailyBasis::Current,
        ),
        (
            "마감 직후 경계",
            ten + CLOSE,
            ten + CLOSE,
            Some(&weekday),
            DailyBasis::Current,
        ),
        (
            "다음 날 장 전, 24시간 안",
            ten - 1_800,
            ten - 600,
            Some(&weekday),
            DailyBasis::Current,
        ),
        (
            "어제 받은 계좌",
            ten - 40_000,
            ten + CLOSE + 1_200,
            Some(&weekday),
            DailyBasis::StaleAccount,
        ),
        (
            "휴장일, 직전 거래일이 사흘 전",
            ten + 3_600,
            ten + CLOSE + 1_200,
            Some(&holiday),
            DailyBasis::Current,
        ),
        (
            "달력 없음",
            ten + 3_600,
            ten + CLOSE + 1_200,
            None,
            DailyBasis::SessionUnknown,
        ),
    ];
    for (name, received, now, found, expected) in cases {
        assert_eq!(basis_at(received, now, found), expected, "{name}");
    }
}

#[test]
fn account_data_counts_only_when_received_after_the_session_it_stands_for() {
    let weekday = calendar(trading_day(9), trading_day(10), trading_day(11));
    let ten = 10_i64.saturating_mul(DAY);
    let cases = [
        (
            "장 시작 전에 받은 계좌로 마감 뒤",
            ten - 1_800,
            ten + CLOSE + 1_200,
            Some(&weekday),
            DailyBasis::StaleAccount,
        ),
        (
            "장 중에 받은 계좌로 마감 뒤",
            ten + 3_600,
            ten + CLOSE + 1_200,
            Some(&weekday),
            DailyBasis::StaleAccount,
        ),
        (
            "마감 1초 전에 받은 계좌로 마감 뒤",
            ten + CLOSE - 1,
            ten + CLOSE,
            Some(&weekday),
            DailyBasis::StaleAccount,
        ),
        (
            "장 시작 전에 받은 계좌로 장 중",
            ten - 1,
            ten + 7_200,
            Some(&weekday),
            DailyBasis::StaleAccount,
        ),
        (
            "전날 장 중에 받은 계좌로 오늘 장 전",
            ten - DAY + 3_600,
            ten - 600,
            Some(&weekday),
            DailyBasis::StaleAccount,
        ),
    ];
    for (name, received, now, found, expected) in cases {
        assert_eq!(basis_at(received, now, found), expected, "{name}");
    }
}

#[test]
fn the_previous_trading_day_counts_across_a_weekend_until_the_next_open() {
    let friday = 9_i64.saturating_mul(DAY);
    let monday = 12_i64.saturating_mul(DAY);
    let weekend = calendar(trading_day(9), closed_day(11), trading_day(12));
    let opening = calendar(trading_day(9), trading_day(12), trading_day(13));
    let cases = [
        (
            "토요일에 받은 계좌로 일요일",
            friday + CLOSE + 3_600,
            11_i64.saturating_mul(DAY) + 3_600,
            &weekend,
            DailyBasis::Current,
        ),
        (
            "금요일 마감 직후 받은 계좌로 월요일 장 시작 1초 전",
            friday + CLOSE,
            monday - 1,
            &opening,
            DailyBasis::Current,
        ),
        (
            "월요일 아침에 받은 계좌로 월요일 아침",
            monday - 3_600,
            monday - 1_800,
            &opening,
            DailyBasis::Current,
        ),
        (
            "금요일 장 중에 받은 계좌로 월요일 아침",
            friday + 3_600,
            monday - 1_800,
            &opening,
            DailyBasis::StaleAccount,
        ),
        (
            "월요일 장 시작 뒤에는 금요일 값이 아니다",
            monday - 1_800,
            monday,
            &opening,
            DailyBasis::StaleAccount,
        ),
    ];
    for (name, received, now, found, expected) in cases {
        assert_eq!(basis_at(received, now, Some(found)), expected, "{name}");
    }
}

#[test]
fn the_previous_trading_day_counts_across_a_long_holiday() {
    let before = 3_i64.saturating_mul(DAY);
    let resumed = 10_i64.saturating_mul(DAY);
    let holiday = calendar(trading_day(3), closed_day(7), trading_day(10));
    let reopening = calendar(trading_day(3), trading_day(10), trading_day(11));
    assert_eq!(
        basis_at(before + CLOSE, 7_i64.saturating_mul(DAY), Some(&holiday)),
        DailyBasis::Current
    );
    assert_eq!(
        basis_at(resumed - 7_200, resumed - 600, Some(&reopening)),
        DailyBasis::Current
    );
    assert_eq!(
        basis_at(before + CLOSE - 1, resumed - 600, Some(&reopening)),
        DailyBasis::StaleAccount
    );
}

#[test]
fn a_calendar_left_from_an_earlier_day_does_not_pass_its_close_as_current() {
    let kept = calendar(trading_day(9), trading_day(10), trading_day(11));
    let edge = 10_i64.saturating_mul(DAY) + CLOSE + DAY;
    assert_eq!(basis_at(edge, edge, Some(&kept)), DailyBasis::Current);
    assert_eq!(
        basis_at(edge + 1, edge + 1, Some(&kept)),
        DailyBasis::MarketClosed
    );
}

#[test]
fn a_calendar_without_any_started_regular_session_is_closed() {
    let future = calendar(closed_day(8), closed_day(10), trading_day(12));
    let now = 10_i64.saturating_mul(DAY) + 3_600;
    assert_eq!(basis_at(now, now, Some(&future)), DailyBasis::MarketClosed);
}

#[test]
fn stale_or_closed_positions_keep_weight_but_lose_daily_figures() {
    let fresh = krw("005930", "600000", Some(("-6000", "-0.01")));
    let old = krw("000660", "400000", Some(("8000", "0.02")));
    for (basis, gap) in [
        (DailyBasis::StaleAccount, FigureGap::StaleAccount),
        (DailyBasis::MarketClosed, FigureGap::MarketClosed),
        (DailyBasis::SessionUnknown, FigureGap::SessionUnknown),
    ] {
        let figures = briefing_figures(
            &[
                BriefingPosition {
                    holding: &fresh,
                    basis: DailyBasis::Current,
                },
                BriefingPosition {
                    holding: &old,
                    basis,
                },
            ],
            None,
        );
        let hynix = figures.of(&symbol("000660")).expect("하이닉스");
        assert_eq!(hynix.change(), Err(gap));
        assert_eq!(hynix.contribution(), Err(gap));
        assert_eq!(hynix.weight(), Ok(known("0.4")));
        let samsung = figures.of(&symbol("005930")).expect("삼성전자");
        assert_eq!(samsung.change(), Ok(known("-0.01")));
        assert_eq!(samsung.contribution(), Ok(known("-0.006")));
        assert_eq!(figures.total_daily(), Err(gap));
    }
}

#[test]
fn a_session_end_later_than_now_is_not_read_as_a_finished_session() {
    assert_eq!(
        within_a_day(time(100), time(99)),
        DailyBasis::SessionUnknown
    );
    assert_eq!(within_a_day(time(100), time(100)), DailyBasis::Current);
    assert_eq!(
        within_a_day(time(100), time(100 + 86_400)),
        DailyBasis::Current
    );
    assert_eq!(
        within_a_day(time(100), time(101 + 86_400)),
        DailyBasis::MarketClosed
    );
}
