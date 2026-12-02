use super::{FigureGap, briefing_figures};
use crate::{
    AcquisitionPrice, Amount, BriefingRate, Currency, DailyProfitLoss, FxPair, FxRate, FxRateKind,
    FxSource, Holding, HoldingObservation, Market, Money, Nanosecond, NumericInput, OffsetSeconds,
    Quantity, Ratio, ReportedHolding, ResolvedOrderInstrument, Symbol, TimeInterval, Timestamp,
    UnixSeconds,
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

fn known(raw: &str) -> BriefingRate {
    BriefingRate::from_ratio(ratio(raw))
}

#[test]
fn contribution_and_weight_are_shares_of_the_total_holdings_valuation() {
    let first = krw("005930", "600000", Some(("-6000", "-0.01")));
    let second = krw("000660", "400000", Some(("8000", "0.02")));
    let figures = briefing_figures(&[&first, &second], None);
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
    let figures = briefing_figures(&[&domestic, &foreign], Some(fx(FxRateKind::Mid)));
    let apple = figures.of(&symbol("AAPL")).expect("애플");
    assert_eq!(apple.change(), Ok(known("-0.05")));
    assert_eq!(apple.contribution(), Ok(known("-0.005")));
    assert_eq!(apple.weight(), Ok(known("0.1")));
    assert_eq!(figures.total_daily(), Ok(money("4000", Currency::Krw)));
}

#[test]
fn missing_exchange_rate_leaves_shares_unknown_with_the_reason() {
    let domestic = krw("005930", "900000", Some(("9000", "0.01")));
    let foreign = usd("AAPL", "100", Some(("-5", "-0.05")));
    for rate in [None, Some(fx(FxRateKind::Buy))] {
        let figures = briefing_figures(&[&domestic, &foreign], rate);
        let apple = figures.of(&symbol("AAPL")).expect("애플");
        assert_eq!(apple.change(), Ok(known("-0.05")));
        assert_eq!(apple.contribution(), Err(FigureGap::ExchangeRate));
        assert_eq!(apple.weight(), Err(FigureGap::ExchangeRate));
        let samsung = figures.of(&symbol("005930")).expect("삼성전자");
        assert_eq!(samsung.change(), Ok(known("0.01")));
        assert_eq!(samsung.contribution(), Err(FigureGap::ExchangeRate));
        assert_eq!(samsung.weight(), Err(FigureGap::ExchangeRate));
        assert_eq!(figures.total_daily(), Err(FigureGap::ExchangeRate));
    }
}

#[test]
fn missing_daily_change_is_reported_as_its_own_gap() {
    let moved = krw("005930", "500000", Some(("5000", "0.01")));
    let silent = krw("000660", "500000", None);
    let figures = briefing_figures(&[&moved, &silent], None);
    let hynix = figures.of(&symbol("000660")).expect("하이닉스");
    assert_eq!(hynix.change(), Err(FigureGap::DailyChange));
    assert_eq!(hynix.contribution(), Err(FigureGap::DailyChange));
    assert_eq!(hynix.weight(), Ok(known("0.5")));
    let samsung = figures.of(&symbol("005930")).expect("삼성전자");
    assert_eq!(samsung.contribution(), Ok(known("0.005")));
    assert_eq!(figures.total_daily(), Err(FigureGap::DailyChange));
}

#[test]
fn missing_valuation_leaves_every_share_unknown() {
    let valued = krw("005930", "500000", Some(("5000", "0.01")));
    let unvalued = holding(&Held {
        symbol: "000660",
        currency: Currency::Krw,
        valuation: None,
        daily: None,
    });
    let figures = briefing_figures(&[&valued, &unvalued], None);
    let samsung = figures.of(&symbol("005930")).expect("삼성전자");
    assert_eq!(samsung.change(), Ok(known("0.01")));
    assert_eq!(samsung.contribution(), Err(FigureGap::Valuation));
    assert_eq!(samsung.weight(), Err(FigureGap::Valuation));
    let hynix = figures.of(&symbol("000660")).expect("하이닉스");
    assert_eq!(hynix.weight(), Err(FigureGap::Valuation));
    assert_eq!(hynix.contribution(), Err(FigureGap::DailyChange));
}

#[test]
fn the_same_symbol_in_two_accounts_is_added_up() {
    let first = krw("005930", "300000", Some(("3000", "0.01")));
    let second = krw("005930", "200000", Some(("2000", "0.01")));
    let other = krw("000660", "500000", Some(("-1000", "-0.002")));
    let figures = briefing_figures(&[&first, &second, &other], None);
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
    let figures = briefing_figures(&[&first, &second], None);
    let samsung = figures.of(&symbol("005930")).expect("삼성전자");
    assert_eq!(samsung.change(), Ok(known("0.01")));
    assert_eq!(samsung.contribution(), Err(FigureGap::DailyChange));
    assert_eq!(samsung.weight(), Ok(known("1")));
}

#[test]
fn zero_total_valuation_gives_no_share() {
    let empty = krw("005930", "0", Some(("0", "0")));
    let figures = briefing_figures(&[&empty], None);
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
    let figures = briefing_figures(&[&first, &second], None);
    let samsung = figures.of(&symbol("005930")).expect("삼성전자");
    assert_eq!(samsung.weight(), Err(FigureGap::Valuation));
    assert_eq!(samsung.contribution(), Err(FigureGap::Valuation));
    assert_eq!(figures.total_daily(), Ok(money("2", Currency::Krw)));
}

#[test]
fn no_holdings_means_no_rows_and_a_zero_total() {
    let figures = briefing_figures(&[], None);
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
