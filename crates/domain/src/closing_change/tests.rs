use super::{
    ClosingChangeDay, ClosingChangeHours, closing_change_breakdown, closing_change_day,
    closing_change_hours,
};
use crate::{
    AcquisitionPrice, CalendarDate, CalendarYear, CommonShare, Currency, DailyProfitLoss,
    DayNumber, DisplayInstrumentName, Holding, HoldingObservation, InstrumentId,
    KoreanMasterDetail, LiquidationTrading, ListingStatus, MarketCalendar, MarketSession,
    MasterCode, MasterInstrument, MasterInstrumentRow, MasterSecurityType, Money, MoneyError,
    MonthNumber, Nanosecond, NumericInput, NxtTrading, OffsetSeconds, Quantity, Ratio,
    ReportedHolding, SessionData, SessionInformation, Symbol, TimeInterval, Timestamp,
    TradingSuspension, UnixSeconds,
};

fn date(day: u8) -> CalendarDate {
    CalendarDate::from_parts(
        CalendarYear::new(2026),
        MonthNumber::new(12),
        DayNumber::new(day),
    )
    .expect("날짜")
}

fn at(day: u8, hour: i64, minute: i64, second: i64) -> Timestamp {
    let start = date(day)
        .start_at_offset(OffsetSeconds::new(32_400))
        .expect("자정");
    Timestamp::from_parts(
        UnixSeconds::new(
            start
                .utc_seconds()
                .as_i64()
                .saturating_add(hour.saturating_mul(3_600))
                .saturating_add(minute.saturating_mul(60))
                .saturating_add(second),
        ),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

fn session(start: Timestamp, end: Timestamp) -> SessionData {
    SessionData::try_new(TimeInterval::try_new(start, end).expect("구간"), None).expect("세션")
}

fn kr_row(day: u8) -> MarketSession {
    MarketSession::try_new(
        date(day),
        SessionInformation::Kr {
            pre_market: Some(session(at(day, 8, 0, 0), at(day, 8, 50, 0))),
            regular_market: Some(session(at(day, 9, 0, 0), at(day, 15, 30, 0))),
            after_market: Some(session(at(day, 15, 40, 0), at(day, 20, 0, 0))),
        },
    )
    .expect("국내 행")
}

fn kr_closed(day: u8, pre_market: Option<SessionData>) -> MarketSession {
    MarketSession::try_new(
        date(day),
        SessionInformation::Kr {
            pre_market,
            regular_market: None,
            after_market: None,
        },
    )
    .expect("휴장 행")
}

fn us_row(day: u8) -> MarketSession {
    MarketSession::try_new(
        date(day),
        SessionInformation::Us {
            day_market: None,
            pre_market: Some(session(at(day, 18, 0, 0), at(day, 23, 30, 0))),
            regular_market: Some(session(
                at(day, 23, 30, 0),
                at(day.saturating_add(1), 6, 0, 0),
            )),
            after_market: None,
        },
    )
    .expect("미국 행")
}

fn calendar(previous: MarketSession, today: MarketSession, next: MarketSession) -> MarketCalendar {
    MarketCalendar::try_new(previous, today, next).expect("달력")
}

#[test]
fn a_korean_trading_day_is_settled_only_from_the_regular_close() {
    let week = calendar(kr_row(1), kr_row(2), kr_row(3));
    assert_eq!(
        closing_change_day(&week, at(2, 15, 30, 0)),
        ClosingChangeDay::Settled(date(2))
    );
    assert_eq!(
        closing_change_day(&week, at(2, 15, 50, 0)),
        ClosingChangeDay::Settled(date(2))
    );
    assert_eq!(
        closing_change_day(&week, at(2, 15, 29, 59)),
        ClosingChangeDay::InSession(date(2))
    );
    assert_eq!(
        closing_change_day(&week, at(2, 9, 0, 0)),
        ClosingChangeDay::InSession(date(2))
    );
}

#[test]
fn before_the_open_the_value_belongs_to_the_previous_day_only_if_seen_after_its_close() {
    let week = calendar(kr_row(1), kr_row(2), kr_row(3));
    assert_eq!(
        closing_change_day(&week, at(2, 8, 59, 59)),
        ClosingChangeDay::BeforeOpen(Some(date(1)))
    );
    assert_eq!(
        closing_change_day(&week, at(2, 8, 30, 0)),
        ClosingChangeDay::BeforeOpen(Some(date(1)))
    );
    assert_eq!(
        closing_change_day(&week, at(1, 15, 30, 0)),
        ClosingChangeDay::BeforeOpen(Some(date(1)))
    );
    assert_eq!(
        closing_change_day(&week, at(1, 15, 29, 59)),
        ClosingChangeDay::BeforeOpen(None)
    );
}

#[test]
fn a_day_without_a_regular_session_is_never_a_trading_day() {
    let weekend = calendar(kr_row(4), kr_closed(5, None), kr_row(7));
    assert_eq!(
        closing_change_day(&weekend, at(5, 15, 50, 0)),
        ClosingChangeDay::NoSession(Some(date(4)))
    );
    assert_eq!(
        closing_change_day(&weekend, at(4, 15, 0, 0)),
        ClosingChangeDay::NoSession(None)
    );
    let pre_only = calendar(
        kr_row(1),
        kr_closed(2, Some(session(at(2, 8, 0, 0), at(2, 8, 50, 0)))),
        kr_row(3),
    );
    assert_eq!(
        closing_change_day(&pre_only, at(2, 8, 30, 0)),
        ClosingChangeDay::NoSession(Some(date(1)))
    );
    let after_holiday = calendar(kr_closed(1, None), kr_row(2), kr_row(3));
    assert_eq!(
        closing_change_day(&after_holiday, at(2, 8, 0, 0)),
        ClosingChangeDay::BeforeOpen(None)
    );
}

#[test]
fn a_us_value_seen_in_the_korean_afternoon_belongs_to_the_session_that_ended_that_morning() {
    let week = calendar(us_row(1), us_row(2), us_row(3));
    assert_eq!(
        closing_change_day(&week, at(2, 15, 50, 0)),
        ClosingChangeDay::BeforeOpen(Some(date(1)))
    );
    assert_eq!(
        closing_change_day(&week, at(2, 6, 0, 0)),
        ClosingChangeDay::BeforeOpen(Some(date(1)))
    );
    assert_eq!(
        closing_change_day(&week, at(2, 5, 59, 59)),
        ClosingChangeDay::BeforeOpen(None)
    );
    assert_eq!(
        closing_change_day(&week, at(3, 0, 0, 0)),
        ClosingChangeDay::InSession(date(2))
    );
    assert_eq!(
        closing_change_day(&week, at(3, 6, 0, 0)),
        ClosingChangeDay::Settled(date(2))
    );
}

fn money(value: &str, currency: Currency) -> Money {
    Money::parse(&NumericInput::try_new(value).expect("입력"), currency).expect("금액")
}

fn ratio(value: &str) -> Ratio {
    Ratio::parse(&NumericInput::try_new(value).expect("입력")).expect("비율")
}

fn holding(symbol: &str, currency: Currency, daily: Option<(&str, &str)>) -> Holding {
    let master = MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new(match currency {
            Currency::Krw => "KOSPI",
            Currency::Usd => "NASDAQ",
        })
        .expect("시장"),
        instrument_id: InstrumentId::try_new(symbol).expect("ID"),
        symbol: Symbol::try_new(symbol).expect("심볼"),
        name: DisplayInstrumentName::try_new("종목").expect("이름"),
        security_type: MasterSecurityType::from_code(MasterCode::try_new("STOCK").expect("종류")),
        currency,
        listing_status: ListingStatus::Active,
        common_share: CommonShare::Common,
        korean_detail: match currency {
            Currency::Krw => Some(KoreanMasterDetail {
                liquidation: LiquidationTrading::Regular,
                krx: TradingSuspension::Clear,
                nxt: NxtTrading::Unsupported,
            }),
            Currency::Usd => None,
        },
        observed_at: at(2, 9, 0, 0),
    })
    .expect("마스터");
    let reported = daily.map(|(amount, rate)| {
        ReportedHolding::new(
            money("1000", currency),
            money("10", currency),
            ratio("0.01"),
        )
        .expect("보고")
        .with_daily_profit_loss(DailyProfitLoss::new(money(amount, currency), ratio(rate)))
        .expect("일간")
    });
    Holding::new(
        master.order_instrument().expect("종목"),
        Quantity::parse(&NumericInput::try_new("3").expect("수량 입력")).expect("수량"),
        AcquisitionPrice::try_new(money("11", currency)).expect("원가"),
        HoldingObservation::new(None, reported, at(2, 9, 0, 0)),
    )
    .expect("보유")
}

fn symbols(breakdown: &super::ClosingChangeBreakdown) -> Vec<&str> {
    breakdown
        .listed()
        .iter()
        .map(|line| line.symbol().as_str())
        .collect()
}

#[test]
fn a_currency_without_holdings_has_no_breakdown() {
    let held = [holding("AAPL", Currency::Usd, Some(("1", "0.01")))];
    assert_eq!(closing_change_breakdown(&held, Currency::Krw), Ok(None));
    assert_eq!(closing_change_breakdown(&[], Currency::Usd), Ok(None));
}

#[test]
fn lines_are_ordered_by_the_size_of_the_amount_within_one_currency() {
    let held = [
        holding("000020", Currency::Krw, Some(("300", "0.09"))),
        holding("000010", Currency::Krw, Some(("-5000", "-0.004"))),
        holding("000040", Currency::Krw, Some(("-300", "-0.01"))),
        holding("000030", Currency::Krw, None),
        holding("AAPL", Currency::Usd, Some(("90000", "0.5"))),
    ];
    let breakdown = closing_change_breakdown(&held, Currency::Krw)
        .expect("합산")
        .expect("국내");
    assert_eq!(symbols(&breakdown), vec!["000010", "000020", "000040"]);
    assert_eq!(breakdown.total(), money("-5000", Currency::Krw));
    assert_eq!(breakdown.reported().as_usize(), 3);
    assert_eq!(breakdown.unreported().as_usize(), 1);
    assert_eq!(breakdown.omitted().as_usize(), 0);
    assert_eq!(breakdown.omitted_total(), money("0", Currency::Krw));
    assert_eq!(
        breakdown.listed()[0].daily(),
        DailyProfitLoss::new(money("-5000", Currency::Krw), ratio("-0.004"))
    );
    let us = closing_change_breakdown(&held, Currency::Usd)
        .expect("합산")
        .expect("미국");
    assert_eq!(symbols(&us), vec!["AAPL"]);
    assert_eq!(us.total(), money("90000", Currency::Usd));
    assert_eq!(us.unreported().as_usize(), 0);
}

fn small(count: u32) -> Vec<Holding> {
    (1..=count)
        .map(|index| holding(&format!("{index:06}"), Currency::Krw, Some(("1", "0.005"))))
        .collect()
}

#[test]
fn a_large_loss_with_a_small_rate_is_listed_and_the_rest_is_counted_with_its_sum() {
    let mut held = small(22);
    held.push(holding(
        "900000",
        Currency::Krw,
        Some(("-5000000", "-0.004")),
    ));
    held.push(holding("900001", Currency::Krw, Some(("-7", "-0.5"))));
    let breakdown = closing_change_breakdown(&held, Currency::Krw)
        .expect("합산")
        .expect("국내");
    assert_eq!(breakdown.listed().len(), 20);
    assert_eq!(symbols(&breakdown)[..3], ["900000", "900001", "000001"]);
    assert_eq!(symbols(&breakdown)[19], "000018");
    assert_eq!(breakdown.omitted().as_usize(), 4);
    assert_eq!(breakdown.omitted_total(), money("4", Currency::Krw));
    assert_eq!(breakdown.total(), money("-4999985", Currency::Krw));
    assert_eq!(breakdown.reported().as_usize(), 24);
}

#[test]
fn exactly_twenty_lines_leave_nothing_omitted() {
    let breakdown = closing_change_breakdown(&small(20), Currency::Krw)
        .expect("합산")
        .expect("국내");
    assert_eq!(breakdown.listed().len(), 20);
    assert_eq!(breakdown.omitted().as_usize(), 0);
    assert_eq!(breakdown.total(), money("20", Currency::Krw));
}

#[test]
fn holdings_without_a_daily_value_still_produce_a_breakdown_that_says_so() {
    let held = [holding("000010", Currency::Krw, None)];
    let breakdown = closing_change_breakdown(&held, Currency::Krw)
        .expect("합산")
        .expect("국내");
    assert_eq!(breakdown.reported().as_usize(), 0);
    assert_eq!(breakdown.unreported().as_usize(), 1);
    assert_eq!(breakdown.total(), money("0", Currency::Krw));
}

#[test]
fn a_sum_that_cannot_be_represented_is_an_error() {
    let huge = "70000000000000000000000000000";
    let held = [
        holding("000010", Currency::Krw, Some((huge, "0.01"))),
        holding("000020", Currency::Krw, Some((huge, "0.01"))),
    ];
    assert_eq!(
        closing_change_breakdown(&held, Currency::Krw),
        Err(MoneyError::Overflow)
    );
}

fn us_day_row(day: u8) -> MarketSession {
    MarketSession::try_new(
        date(day),
        SessionInformation::Us {
            day_market: Some(session(at(day, 10, 0, 0), at(day, 17, 0, 0))),
            pre_market: Some(session(at(day, 18, 0, 0), at(day, 23, 30, 0))),
            regular_market: Some(session(
                at(day, 23, 30, 0),
                at(day.saturating_add(1), 6, 0, 0),
            )),
            after_market: Some(session(
                at(day.saturating_add(1), 6, 0, 0),
                at(day.saturating_add(1), 9, 0, 0),
            )),
        },
    )
    .expect("미국 주간거래 행")
}

#[test]
fn korean_hours_are_extended_only_once_trading_after_the_close_has_started() {
    let week = calendar(kr_row(1), kr_row(2), kr_row(3));
    for (time, hours) in [
        (at(2, 9, 0, 0), ClosingChangeHours::RegularOnly),
        (at(2, 15, 29, 59), ClosingChangeHours::RegularOnly),
        (at(2, 15, 30, 0), ClosingChangeHours::RegularOnly),
        (at(2, 15, 39, 59), ClosingChangeHours::RegularOnly),
        (at(2, 15, 40, 0), ClosingChangeHours::ExtendedPossible),
        (at(2, 19, 0, 0), ClosingChangeHours::ExtendedPossible),
        (at(2, 21, 0, 0), ClosingChangeHours::ExtendedPossible),
        (at(3, 8, 30, 0), ClosingChangeHours::ExtendedPossible),
    ] {
        assert_eq!(closing_change_hours(&week, time), hours, "{time:?}");
    }
    let plain = calendar(kr_closed(1, None), kr_closed(2, None), kr_closed(3, None));
    assert_eq!(
        closing_change_hours(&plain, at(2, 15, 50, 0)),
        ClosingChangeHours::RegularOnly
    );
}

#[test]
fn us_hours_are_extended_once_after_hours_or_day_trading_follows_the_close() {
    let regular = calendar(us_row(1), us_row(2), us_row(3));
    assert_eq!(
        closing_change_hours(&regular, at(2, 15, 50, 0)),
        ClosingChangeHours::RegularOnly
    );
    assert_eq!(
        closing_change_hours(&regular, at(2, 19, 0, 0)),
        ClosingChangeHours::ExtendedPossible
    );
    let traded = calendar(us_day_row(1), us_day_row(2), us_day_row(3));
    for (time, hours) in [
        (at(2, 5, 59, 59), ClosingChangeHours::RegularOnly),
        (at(2, 6, 0, 0), ClosingChangeHours::ExtendedPossible),
        (at(2, 9, 30, 0), ClosingChangeHours::ExtendedPossible),
        (at(2, 15, 50, 0), ClosingChangeHours::ExtendedPossible),
        (at(2, 23, 0, 0), ClosingChangeHours::ExtendedPossible),
        (at(2, 23, 30, 0), ClosingChangeHours::RegularOnly),
    ] {
        assert_eq!(closing_change_hours(&traded, time), hours, "{time:?}");
    }
}
