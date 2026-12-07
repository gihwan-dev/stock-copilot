use super::{UnrealizedGap, UnrealizedPnl, combined, evaluation_gap, in_krw, unrealized_summary};
use crate::{
    AcquisitionPrice, BuyingPower, Currency, EvaluationError, FxConversionError, FxPair, FxRate,
    FxRateKind, FxSource, Holding, HoldingObservation, HoldingReturn, Market, Money, MoneyError,
    Nanosecond, NumericInput, OffsetSeconds, Portfolio, PortfolioError, Price, Quantity,
    ResolvedOrderInstrument, Symbol, TimeInterval, Timestamp, UnixSeconds, ValuationAccuracy,
};

fn input(value: &str) -> NumericInput {
    NumericInput::try_new(value).expect("입력")
}
fn money(value: &str, currency: Currency) -> Money {
    Money::parse(&input(value), currency).expect("금액")
}
fn krw(value: &str) -> Money {
    money(value, Currency::Krw)
}
fn usd(value: &str) -> Money {
    money(value, Currency::Usd)
}
fn time() -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(1000),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}
fn rate(value: &str) -> FxRate {
    FxRate::parse(
        &input(value),
        FxPair::UsdKrw,
        FxRateKind::Mid,
        TimeInterval::try_new(
            time(),
            Timestamp::from_parts(
                UnixSeconds::new(1060),
                Nanosecond::new(0),
                OffsetSeconds::new(0),
            )
            .expect("끝"),
        )
        .expect("구간"),
        FxSource::TossOpenApi,
    )
    .expect("환율")
}
fn holding(
    symbol: &str,
    currency: Currency,
    quantity: &str,
    average: &str,
    current: Option<&str>,
) -> Holding {
    let market = match currency {
        Currency::Krw => Market::Kr,
        Currency::Usd => Market::Us,
    };
    Holding::new(
        ResolvedOrderInstrument::from_master_lookup_result(
            Symbol::try_new(symbol).expect("심볼"),
            market,
        )
        .expect("종목"),
        Quantity::parse(&input(quantity)).expect("수량"),
        AcquisitionPrice::try_new(money(average, currency)).expect("취득가"),
        HoldingObservation::new(
            current.map(|value| Price::parse(&input(value), currency).expect("현재가")),
            None,
            time(),
        ),
    )
    .expect("보유")
}
fn portfolio(holdings: Vec<Holding>) -> Portfolio {
    Portfolio::new(
        holdings,
        BuyingPower::new(krw("0"), time()),
        BuyingPower::new(usd("0"), time()),
    )
    .expect("포트폴리오")
}
fn ratio(profit: Money, purchase: Money) -> HoldingReturn {
    HoldingReturn::Defined(profit.checked_ratio(&purchase).expect("비율"))
}

#[test]
fn krw_only_portfolio_is_exact_and_usd_has_no_cost() {
    let summary = unrealized_summary(
        &portfolio(vec![holding(
            "A",
            Currency::Krw,
            "10",
            "1000",
            Some("1200"),
        )])
        .evaluate(None),
    );
    let domestic = summary.currency(Currency::Krw).expect("원화");
    assert_eq!(domestic.profit(), krw("2000"));
    assert_eq!(domestic.purchase(), krw("10000"));
    assert_eq!(domestic.rate(), ratio(krw("2000"), krw("10000")));
    assert_eq!(domestic.accuracy(), ValuationAccuracy::Exact);
    let foreign = summary.currency(Currency::Usd).expect("달러");
    assert_eq!(foreign.profit(), usd("0"));
    assert_eq!(foreign.rate(), HoldingReturn::ZeroCost);
    assert_eq!(summary.usd_profit_krw(), Ok(krw("0")));
    let total = summary.total().expect("합계");
    assert_eq!(total.profit(), krw("2000"));
    assert_eq!(total.purchase(), krw("10000"));
    assert_eq!(total.accuracy(), ValuationAccuracy::Exact);
    assert_eq!(summary.zero_cost().as_usize(), 0);
}

#[test]
fn usd_profit_joins_the_total_at_the_valuation_rate() {
    let summary = unrealized_summary(
        &portfolio(vec![
            holding("A", Currency::Krw, "10", "1000", Some("1200")),
            holding("B", Currency::Usd, "2", "100", Some("150")),
        ])
        .evaluate(Some(rate("1300"))),
    );
    let foreign = summary.currency(Currency::Usd).expect("달러");
    assert_eq!(foreign.profit(), usd("100"));
    assert_eq!(foreign.purchase(), usd("200"));
    assert_eq!(foreign.rate(), ratio(usd("100"), usd("200")));
    assert_eq!(summary.usd_profit_krw(), Ok(krw("130000")));
    let total = summary.total().expect("합계");
    assert_eq!(total.profit(), krw("132000"));
    assert_eq!(total.purchase(), krw("270000"));
    assert_eq!(total.accuracy(), ValuationAccuracy::Approximate);
}

#[test]
fn missing_fx_keeps_each_currency_but_not_the_total() {
    let summary = unrealized_summary(
        &portfolio(vec![
            holding("A", Currency::Krw, "10", "1000", Some("1200")),
            holding("B", Currency::Usd, "2", "100", Some("150")),
        ])
        .evaluate(None),
    );
    assert_eq!(
        summary.currency(Currency::Krw).expect("원화").profit(),
        krw("2000")
    );
    assert_eq!(
        summary.currency(Currency::Usd).expect("달러").profit(),
        usd("100")
    );
    assert_eq!(summary.usd_profit_krw(), Err(UnrealizedGap::MissingFx));
    assert_eq!(summary.total(), Err(UnrealizedGap::MissingFx));
}

#[test]
fn missing_price_blocks_that_currency_and_the_total() {
    let summary = unrealized_summary(
        &portfolio(vec![
            holding("A", Currency::Krw, "10", "1000", None),
            holding("B", Currency::Usd, "2", "100", Some("150")),
        ])
        .evaluate(Some(rate("1300"))),
    );
    assert_eq!(
        summary.currency(Currency::Krw),
        Err(UnrealizedGap::MissingPrice)
    );
    assert_eq!(
        summary.currency(Currency::Usd).expect("달러").profit(),
        usd("100")
    );
    assert_eq!(summary.total(), Err(UnrealizedGap::MissingPrice));
}

#[test]
fn holdings_without_cost_are_left_out_and_counted() {
    let summary = unrealized_summary(
        &portfolio(vec![
            holding("A", Currency::Krw, "10", "1000", Some("1200")),
            holding("C", Currency::Krw, "5", "0", Some("3000")),
        ])
        .evaluate(None),
    );
    let domestic = summary.currency(Currency::Krw).expect("원화");
    assert_eq!(domestic.profit(), krw("2000"));
    assert_eq!(domestic.purchase(), krw("10000"));
    assert_eq!(summary.zero_cost().as_usize(), 1);
}

#[test]
fn a_priceless_holding_without_cost_blocks_its_currency() {
    let summary = unrealized_summary(
        &portfolio(vec![holding("C", Currency::Krw, "5", "0", None)])
            .with_reported(crate::ReportedPortfolio::new(
                crate::CurrencyAmounts::new(krw("15000"), None).expect("평가"),
                crate::CurrencyAmounts::new(krw("0"), None).expect("원금"),
                crate::CurrencyAmounts::new(krw("15000"), None).expect("손익"),
                time(),
            ))
            .evaluate(None),
    );
    assert_eq!(
        summary.currency(Currency::Krw),
        Err(UnrealizedGap::MissingPrice)
    );
    assert_eq!(summary.zero_cost().as_usize(), 1);
}

#[test]
fn reported_sums_are_used_when_a_quote_is_missing() {
    let summary = unrealized_summary(
        &portfolio(vec![holding("A", Currency::Krw, "100", "65000", None)])
            .with_reported(crate::ReportedPortfolio::new(
                crate::CurrencyAmounts::new(krw("7200000"), None).expect("평가"),
                crate::CurrencyAmounts::new(krw("6500000"), None).expect("원금"),
                crate::CurrencyAmounts::new(krw("700000"), None).expect("손익"),
                time(),
            ))
            .evaluate(None),
    );
    let total = summary.total().expect("합계");
    assert_eq!(total.profit(), krw("700000"));
    assert_eq!(total.purchase(), krw("6500000"));
}

#[test]
fn a_reported_holding_without_a_quote_waits_for_the_price() {
    let report = crate::ReportedHolding::new(
        krw("12000"),
        krw("2000"),
        crate::Ratio::parse(&input("0.2")).expect("율"),
    )
    .expect("제공값");
    let reported = Holding::new(
        ResolvedOrderInstrument::from_master_lookup_result(
            Symbol::try_new("A").expect("심볼"),
            Market::Kr,
        )
        .expect("종목"),
        Quantity::parse(&input("10")).expect("수량"),
        AcquisitionPrice::try_new(krw("1000")).expect("취득가"),
        HoldingObservation::new(None, Some(report), time()),
    )
    .expect("보유");
    let summary = unrealized_summary(
        &portfolio(vec![
            holding("B", Currency::Krw, "1", "500", Some("600")),
            reported,
        ])
        .evaluate(None),
    );
    assert_eq!(
        summary.currency(Currency::Krw),
        Err(UnrealizedGap::MissingPrice)
    );
    assert_eq!(summary.total(), Err(UnrealizedGap::MissingPrice));
}

#[test]
fn conversion_and_combination_edges() {
    assert_eq!(in_krw(krw("10"), None), Ok(krw("10")));
    assert_eq!(in_krw(usd("0"), None), Ok(krw("0")));
    assert_eq!(in_krw(usd("1"), None), Err(UnrealizedGap::MissingFx));
    assert_eq!(
        combined(
            Err(UnrealizedGap::MissingPrice),
            Err(UnrealizedGap::MissingFx),
            None
        ),
        Err(UnrealizedGap::MissingPrice)
    );
    let domestic = UnrealizedPnl::new(krw("10"), krw("100"), ValuationAccuracy::Exact);
    assert_eq!(
        combined(domestic, Err(UnrealizedGap::MissingPrice), None),
        Err(UnrealizedGap::MissingPrice)
    );
    let unpriced = UnrealizedPnl::new(usd("0"), usd("200"), ValuationAccuracy::Exact);
    assert_eq!(
        combined(domestic, unpriced, None),
        Err(UnrealizedGap::MissingFx)
    );
}

const LARGEST: &str = "79228162514264337593543950335";

#[test]
fn overflowing_arithmetic_is_not_computable() {
    assert_eq!(
        UnrealizedPnl::new(krw(LARGEST), krw("0.01"), ValuationAccuracy::Exact),
        Err(UnrealizedGap::NotComputable)
    );
    let usd_profit = UnrealizedPnl::new(usd("1"), usd("1"), ValuationAccuracy::Exact);
    assert_eq!(
        combined(
            UnrealizedPnl::new(krw(LARGEST), krw("1"), ValuationAccuracy::Exact),
            usd_profit,
            Some(rate("1300"))
        ),
        Err(UnrealizedGap::NotComputable)
    );
    assert_eq!(
        combined(
            UnrealizedPnl::new(krw("1"), krw(LARGEST), ValuationAccuracy::Exact),
            UnrealizedPnl::new(usd("0"), usd("1"), ValuationAccuracy::Exact),
            Some(rate("1300"))
        ),
        Err(UnrealizedGap::NotComputable)
    );
    let summary = unrealized_summary(
        &portfolio(vec![holding("C", Currency::Krw, "5", "0", Some("3000"))])
            .with_reported(crate::ReportedPortfolio::new(
                crate::CurrencyAmounts::new(krw("15000"), None).expect("평가"),
                crate::CurrencyAmounts::new(krw("0"), None).expect("원금"),
                crate::CurrencyAmounts::new(krw(&format!("-{LARGEST}")), None).expect("손익"),
                time(),
            ))
            .evaluate(None),
    );
    assert_eq!(
        summary.currency(Currency::Krw),
        Err(UnrealizedGap::NotComputable)
    );
}

#[test]
fn evaluation_errors_map_to_gaps() {
    for (error, expected) in [
        (EvaluationError::MissingPrice, UnrealizedGap::MissingPrice),
        (EvaluationError::MissingFx, UnrealizedGap::MissingFx),
        (
            EvaluationError::Arithmetic(MoneyError::Overflow),
            UnrealizedGap::NotComputable,
        ),
        (
            EvaluationError::Conversion(FxConversionError::Arithmetic(MoneyError::Overflow)),
            UnrealizedGap::NotComputable,
        ),
        (
            EvaluationError::BuyingPower(PortfolioError::CurrencyMismatch),
            UnrealizedGap::NotComputable,
        ),
    ] {
        assert_eq!(evaluation_gap(error), expected);
    }
}
