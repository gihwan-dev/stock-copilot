use super::{
    UiCurrency, UiDirection, UiUnrealizedBasis, UiUnrealizedState, to_portfolio_view,
    unrealized::ui_unrealized,
};
use crate::holdings_link::InstrumentDirectory;
use domain::{
    AcquisitionPrice, BuyingPower, CommonShare, Currency, DisplayInstrumentName, FxPair, FxRate,
    FxRateKind, FxSource, Holding, HoldingObservation, InstrumentId, KoreanMasterDetail,
    LiquidationTrading, ListingStatus, MasterCode, MasterInstrument, MasterInstrumentRow,
    MasterSecurityType, Money, Nanosecond, NumericInput, NxtTrading, OffsetSeconds, Portfolio,
    Price, Quantity, ResolvedOrderInstrument, Symbol, TimeInterval, Timestamp, TradingSuspension,
    UnixSeconds, UnrealizedGap,
};

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn number(text: &str) -> NumericInput {
    NumericInput::try_new(text).expect("숫자")
}

fn money(text: &str, currency: Currency) -> Money {
    Money::parse(&number(text), currency).expect("금액")
}

fn mid(price: &str) -> FxRate {
    FxRate::parse(
        &number(price),
        FxPair::UsdKrw,
        FxRateKind::Mid,
        TimeInterval::try_new(at(60), at(180)).expect("구간"),
        FxSource::TossOpenApi,
    )
    .expect("환율")
}

fn instrument(symbol: &str, currency: Currency) -> ResolvedOrderInstrument {
    let (market, detail) = match currency {
        Currency::Krw => (
            "KOSPI",
            Some(KoreanMasterDetail {
                liquidation: LiquidationTrading::Regular,
                krx: TradingSuspension::Clear,
                nxt: NxtTrading::Unsupported,
            }),
        ),
        Currency::Usd => ("NASDAQ", None),
    };
    MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new(market).expect("시장"),
        symbol: Symbol::try_new(symbol).expect("심볼"),
        instrument_id: InstrumentId::try_new(&format!("inst-{symbol}")).expect("ID"),
        name: DisplayInstrumentName::try_new(symbol).expect("이름"),
        security_type: MasterSecurityType::from_code(MasterCode::try_new("STOCK").expect("유형")),
        currency,
        listing_status: ListingStatus::Active,
        common_share: CommonShare::Common,
        korean_detail: detail,
        observed_at: at(60),
    })
    .expect("마스터")
    .order_instrument()
    .expect("종목")
}

fn holding(symbol: &str, currency: Currency, average: &str, current: Option<&str>) -> Holding {
    Holding::new(
        instrument(symbol, currency),
        Quantity::parse(&number("2")).expect("수량"),
        AcquisitionPrice::try_new(money(average, currency)).expect("취득가"),
        HoldingObservation::new(
            current.map(|value| Price::parse(&number(value), currency).expect("현재가")),
            None,
            at(120),
        ),
    )
    .expect("보유")
}

fn portfolio(holdings: Vec<Holding>) -> Portfolio {
    Portfolio::new(
        holdings,
        BuyingPower::new(money("0", Currency::Krw), at(120)),
        BuyingPower::new(money("0", Currency::Usd), at(120)),
    )
    .expect("잔고")
}

#[test]
fn total_unrealized_profit_joins_usd_at_the_applied_rate() {
    let valued = portfolio(vec![
        holding("005930", Currency::Krw, "1000", Some("1500")),
        holding("AAPL", Currency::Usd, "100", Some("90")),
        holding("000660", Currency::Krw, "0", Some("700")),
    ])
    .evaluate(Some(mid("1300")));
    let view = to_portfolio_view(at(120), &valued, &InstrumentDirectory::default()).expect("화면");
    assert_eq!(view.unrealized.state, UiUnrealizedState::Ready);
    assert_eq!(view.unrealized.basis, Some(UiUnrealizedBasis::Approximate));
    let profit = view.unrealized.profit.as_ref().expect("손익");
    assert_eq!(profit.amount.amount, "-25000");
    assert_eq!(profit.direction, UiDirection::Down);
    assert_eq!(
        view.unrealized.purchase.as_ref().expect("원금").amount,
        "262000"
    );
    assert_eq!(view.holdings_without_cost.as_deref(), Some("1"));
    let domestic = &view.currencies[0].profit;
    assert_eq!(domestic.basis, Some(UiUnrealizedBasis::Exact));
    assert_eq!(
        domestic.profit.as_ref().expect("원화").amount.amount,
        "1000"
    );
    let foreign = &view.currencies[1].profit;
    let usd = foreign.profit.as_ref().expect("달러");
    assert_eq!(usd.amount.currency, UiCurrency::Usd);
    assert_eq!(usd.amount.amount, "-20.00");
    assert_eq!(usd.rate, "-10.00");
    let converted = view
        .usd_conversion
        .expect("환산")
        .profit_krw
        .expect("원화 환산 손익");
    assert_eq!(converted.amount.amount, "-26000");
    assert_eq!(converted.amount.currency, UiCurrency::Krw);
}

#[test]
fn unreadable_fx_or_price_is_named_instead_of_counted_as_zero() {
    let without_fx = portfolio(vec![
        holding("005930", Currency::Krw, "1000", Some("1500")),
        holding("AAPL", Currency::Usd, "100", Some("90")),
    ])
    .evaluate(None);
    let view =
        to_portfolio_view(at(120), &without_fx, &InstrumentDirectory::default()).expect("화면");
    assert_eq!(view.unrealized.state, UiUnrealizedState::MissingFx);
    assert_eq!(view.unrealized.profit, None);
    assert_eq!(view.holdings_without_cost, None);
    assert_eq!(view.currencies[1].profit.state, UiUnrealizedState::Ready);
    let without_price =
        portfolio(vec![holding("005930", Currency::Krw, "1000", None)]).evaluate(None);
    let priceless =
        to_portfolio_view(at(120), &without_price, &InstrumentDirectory::default()).expect("화면");
    assert_eq!(priceless.unrealized.state, UiUnrealizedState::MissingPrice);
    assert_eq!(
        priceless.currencies[0].profit.state,
        UiUnrealizedState::MissingPrice
    );
    assert_eq!(
        ui_unrealized(Err(UnrealizedGap::NotComputable)).state,
        UiUnrealizedState::NotComputable
    );
    assert_eq!(
        priceless.currencies[1].profit.state,
        UiUnrealizedState::Empty
    );
    assert_eq!(priceless.currencies[1].profit.profit, None);
}
