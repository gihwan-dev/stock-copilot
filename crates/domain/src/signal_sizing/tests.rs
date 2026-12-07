use super::{
    SignalSizingFacts, SignalSizingGap, SignalWeightGap, allocation_gap, signal_sizing,
    simulation_gap,
};
use crate::{
    AccountId, AcquisitionPrice, AllocationDisplayRange, AllocationError, BuyingPower,
    ClientOrderId, CommissionRateFact, CommissionValidity, CostRate, Currency, Draft,
    EstimateRangeFacts, Holding, HoldingObservation, KrOrderPrice, Market, Money, Nanosecond,
    NumericInput, OffsetSeconds, OrderAmountBasis, OrderIntent, OrderSide, OrderTerms, Portfolio,
    PortfolioValuation, Price, PriceObservation, Proposal, ProposalId, ProposalLifetime,
    ProposalPriceRange, ProposalVolatility, Quantity, Ratio, ResolvedOrderInstrument,
    SellOrderQuantity, Symbol, Timestamp, TradeSimulationError, TradeTaxFact, TradingDayHorizon,
    UnixSeconds, UsOrderPrice, UsdOrderAmount, WholeOrderQuantity,
};

fn input(text: &str) -> NumericInput {
    NumericInput::try_new(text).expect("입력")
}

fn krw(text: &str) -> Money {
    Money::parse(&input(text), Currency::Krw).expect("금액")
}

fn usd(text: &str) -> Money {
    Money::parse(&input(text), Currency::Usd).expect("금액")
}

fn at() -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(1_000),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn instrument(symbol: &str, market: Market) -> ResolvedOrderInstrument {
    ResolvedOrderInstrument::from_master_lookup_result(
        Symbol::try_new(symbol).expect("심볼"),
        market,
    )
    .expect("종목")
}

fn quantity(text: &str) -> WholeOrderQuantity {
    WholeOrderQuantity::try_new(Quantity::parse(&input(text)).expect("수량")).expect("정수")
}

fn rate(text: &str) -> CostRate {
    CostRate::try_new(Ratio::parse(&input(text)).expect("비율")).expect("비용률")
}

fn draft(terms: OrderTerms, symbol: &str, reference: Money) -> Proposal<Draft> {
    let market = terms.market();
    let target = instrument(symbol, market);
    let id = ProposalId::new(ClientOrderId::try_new("sizing-1").expect("키"));
    let intent = OrderIntent::new(
        AccountId::new(987_654_321),
        target.clone(),
        id.as_client_order_id().clone(),
        terms,
    )
    .expect("주문");
    let price = Price::try_new(reference).expect("기준가");
    let one = Ratio::parse(&input("1")).expect("비율");
    let range = ProposalPriceRange::from_estimate_task(
        EstimateRangeFacts {
            instrument: target.clone(),
            reference: price,
            volatility: ProposalVolatility::try_new(one).expect("변동성"),
            horizon: TradingDayHorizon::try_new(one).expect("기간"),
        },
        PriceObservation::from_quote_parts(target, price, at()).expect("관측"),
    )
    .expect("범위");
    Proposal::new(id, intent, at(), range, ProposalLifetime::default()).expect("제안")
}

fn holding(symbol: &str, count: &str, price: &str) -> Holding {
    Holding::new(
        instrument(symbol, Market::Kr),
        Quantity::parse(&input(count)).expect("수량"),
        AcquisitionPrice::try_new(krw(price)).expect("원가"),
        HoldingObservation::new(Some(Price::try_new(krw(price)).expect("가격")), None, at()),
    )
    .expect("보유")
}

fn valuation() -> PortfolioValuation {
    Portfolio::new(
        vec![holding("AAA", "10", "1000"), holding("BBB", "5", "2000")],
        BuyingPower::new(krw("10000"), at()),
        BuyingPower::new(usd("0"), at()),
    )
    .expect("포트폴리오")
    .evaluate(None)
}

fn commission(market: Market) -> CommissionRateFact {
    CommissionRateFact::from_commissions_result(
        market,
        rate("0.00015"),
        CommissionValidity::try_new(None, None).expect("기간"),
    )
}

fn tax(market: Market) -> TradeTaxFact {
    TradeTaxFact::from_schedule_result(market, rate("0"), rate("0.002"))
}

fn kr_limit_buy(count: &str) -> Proposal<Draft> {
    draft(
        OrderTerms::KrLimit {
            side: OrderSide::Buy,
            quantity: quantity(count),
            price: KrOrderPrice::try_new(Price::try_new(krw("1000")).expect("가격")).expect("호가"),
        },
        "AAA",
        krw("1000"),
    )
}

fn kr_market_sell() -> Proposal<Draft> {
    draft(
        OrderTerms::KrMarket {
            side: OrderSide::Sell,
            quantity: quantity("10"),
        },
        "AAA",
        krw("1100"),
    )
}

#[test]
fn limit_buy_uses_the_draft_quantity_price_costs_and_simulated_weight() {
    let held = valuation();
    let fee = commission(Market::Kr);
    let levy = tax(Market::Kr);
    let sized = signal_sizing(
        &kr_limit_buy("5"),
        &SignalSizingFacts {
            current: None,
            commission: Some(&fee),
            tax: Some(&levy),
            valuation: Some(&held),
            at: at(),
        },
    )
    .expect("사이징");
    assert_eq!(
        sized.quantity(),
        Quantity::parse(&input("5")).expect("수량")
    );
    assert_eq!(sized.amount(), krw("5000"));
    assert_eq!(sized.costs(), Some(krw("1")));
    assert_eq!(sized.basis(), OrderAmountBasis::Fixed);
    let weight = sized.weight_after().expect("비중");
    assert_eq!(weight.units().as_u32(), 5000);
    assert_eq!(weight.range(), AllocationDisplayRange::AtLeastUnit);
}

#[test]
fn market_sell_prices_at_the_current_quote_and_selling_out_leaves_zero_weight() {
    let held = valuation();
    let fee = commission(Market::Kr);
    let levy = tax(Market::Kr);
    let sized = signal_sizing(
        &kr_market_sell(),
        &SignalSizingFacts {
            current: Some(Price::try_new(krw("1100")).expect("현재가")),
            commission: Some(&fee),
            tax: Some(&levy),
            valuation: Some(&held),
            at: at(),
        },
    )
    .expect("사이징");
    assert_eq!(sized.amount(), krw("11000"));
    assert_eq!(sized.costs(), Some(krw("24")));
    assert_eq!(sized.basis(), OrderAmountBasis::Estimated);
    let weight = sized.weight_after().expect("비중");
    assert_eq!(weight.units().as_u32(), 0);
    assert_eq!(weight.range(), AllocationDisplayRange::Zero);
}

#[test]
fn market_orders_without_a_matching_current_price_are_not_sized() {
    let facts = |current| SignalSizingFacts {
        current,
        commission: None,
        tax: None,
        valuation: None,
        at: at(),
    };
    assert_eq!(
        signal_sizing(&kr_market_sell(), &facts(None)),
        Err(SignalSizingGap::PriceUnknown)
    );
    assert_eq!(
        signal_sizing(
            &kr_market_sell(),
            &facts(Some(Price::try_new(usd("1100")).expect("달러")))
        ),
        Err(SignalSizingGap::PriceUnknown)
    );
    let amount_buy = draft(
        OrderTerms::UsMarketAmountBuy {
            amount: UsdOrderAmount::try_new(usd("100")).expect("금액"),
        },
        "TEST",
        usd("10"),
    );
    assert_eq!(
        signal_sizing(
            &amount_buy,
            &facts(Some(Price::try_new(usd("10")).expect("달러")))
        ),
        Err(SignalSizingGap::QuantityUnknown)
    );
}

#[test]
fn missing_or_mismatched_cost_facts_and_unaffordable_weights_stay_empty() {
    let held = valuation();
    let fee = commission(Market::Kr);
    let foreign_tax = tax(Market::Us);
    let without_tax = signal_sizing(
        &kr_limit_buy("5"),
        &SignalSizingFacts {
            current: None,
            commission: Some(&fee),
            tax: Some(&foreign_tax),
            valuation: None,
            at: at(),
        },
    )
    .expect("사이징");
    assert_eq!(without_tax.amount(), krw("5000"));
    assert_eq!(without_tax.costs(), None);
    assert_eq!(
        without_tax.weight_after(),
        Err(SignalWeightGap::AccountUnreadable)
    );
    let levy = tax(Market::Kr);
    let unaffordable = signal_sizing(
        &kr_limit_buy("11"),
        &SignalSizingFacts {
            current: None,
            commission: None,
            tax: Some(&levy),
            valuation: Some(&held),
            at: at(),
        },
    )
    .expect("사이징");
    assert_eq!(unaffordable.amount(), krw("11000"));
    assert_eq!(unaffordable.costs(), None);
    assert_eq!(
        unaffordable.weight_after(),
        Err(SignalWeightGap::InsufficientCash)
    );
}

fn us_price(text: &str) -> Price {
    Price::try_new(usd(text)).expect("달러 가격")
}

fn price_krw(text: &str) -> Price {
    Price::try_new(krw(text)).expect("원화 가격")
}

fn no_facts(
    current: Option<Price>,
    valuation: Option<&PortfolioValuation>,
) -> SignalSizingFacts<'_> {
    SignalSizingFacts {
        current,
        commission: None,
        tax: None,
        valuation,
        at: at(),
    }
}

#[test]
fn us_orders_are_sized_in_dollars_and_fractional_sells_have_no_simulated_weight() {
    let held = valuation();
    let limit = draft(
        OrderTerms::UsLimit {
            side: OrderSide::Buy,
            quantity: quantity("3"),
            price: UsOrderPrice::try_new(us_price("10.50")).expect("호가"),
        },
        "TEST",
        usd("10.50"),
    );
    let sized = signal_sizing(&limit, &no_facts(None, Some(&held))).expect("지정가");
    assert_eq!(sized.amount(), usd("31.50"));
    assert_eq!(sized.weight_after(), Err(SignalWeightGap::InsufficientCash));
    let market_buy = draft(
        OrderTerms::UsMarketBuy {
            quantity: quantity("2"),
        },
        "TEST",
        usd("10"),
    );
    assert_eq!(
        signal_sizing(&market_buy, &no_facts(Some(us_price("10")), None))
            .expect("시장가 매수")
            .amount(),
        usd("20")
    );
    let fractional = draft(
        OrderTerms::UsMarketSell {
            quantity: SellOrderQuantity::try_new(Quantity::parse(&input("2.5")).expect("수량"))
                .expect("소수 매도"),
        },
        "TEST",
        usd("10"),
    );
    let sold = signal_sizing(&fractional, &no_facts(Some(us_price("10")), Some(&held)))
        .expect("시장가 매도");
    assert_eq!(
        sold.quantity(),
        Quantity::parse(&input("2.5")).expect("수량")
    );
    assert_eq!(sold.amount(), usd("25"));
    assert_eq!(sold.weight_after(), Err(SignalWeightGap::NotComputable));
    assert_eq!(
        signal_sizing(&fractional, &no_facts(Some(price_krw("10")), None)),
        Err(SignalSizingGap::PriceUnknown)
    );
}

#[test]
fn costs_need_a_matching_commission_and_a_tax_fact() {
    let foreign_fee = commission(Market::Us);
    let fee = commission(Market::Kr);
    let levy = tax(Market::Kr);
    let with = |commission, tax| SignalSizingFacts {
        current: None,
        commission,
        tax,
        valuation: None,
        at: at(),
    };
    let proposal = kr_limit_buy("5");
    assert_eq!(
        signal_sizing(&proposal, &with(Some(&foreign_fee), Some(&levy)))
            .expect("사이징")
            .costs(),
        None
    );
    assert_eq!(
        signal_sizing(&proposal, &with(Some(&fee), None))
            .expect("사이징")
            .costs(),
        None
    );
    assert_eq!(
        signal_sizing(&proposal, &with(Some(&fee), Some(&levy)))
            .expect("사이징")
            .costs(),
        Some(krw("1"))
    );
}

#[test]
fn an_overflowing_amount_and_an_incomplete_portfolio_are_not_guessed() {
    let huge = draft(
        OrderTerms::KrLimit {
            side: OrderSide::Buy,
            quantity: quantity("79228162514264337593543950335"),
            price: KrOrderPrice::try_new(price_krw("1000")).expect("호가"),
        },
        "AAA",
        krw("1000"),
    );
    assert_eq!(
        signal_sizing(&huge, &no_facts(None, None)),
        Err(SignalSizingGap::Arithmetic)
    );
    let foreign = Holding::new(
        instrument("TEST", Market::Us),
        Quantity::parse(&input("1")).expect("수량"),
        AcquisitionPrice::try_new(usd("10")).expect("원가"),
        HoldingObservation::new(Some(us_price("10")), None, at()),
    )
    .expect("보유");
    let incomplete = Portfolio::new(
        vec![foreign],
        BuyingPower::new(krw("10000"), at()),
        BuyingPower::new(usd("0"), at()),
    )
    .expect("포트폴리오")
    .evaluate(None);
    let sized =
        signal_sizing(&kr_limit_buy("5"), &no_facts(None, Some(&incomplete))).expect("사이징");
    assert_eq!(sized.amount(), krw("5000"));
    assert_eq!(
        sized.weight_after(),
        Err(SignalWeightGap::AccountUnreadable)
    );
}

#[test]
fn selling_more_than_is_held_names_that_reason_for_the_empty_weight() {
    let held = valuation();
    let oversell = draft(
        OrderTerms::KrLimit {
            side: OrderSide::Sell,
            quantity: quantity("11"),
            price: KrOrderPrice::try_new(price_krw("1000")).expect("호가"),
        },
        "AAA",
        krw("1000"),
    );
    let sized = signal_sizing(&oversell, &no_facts(None, Some(&held))).expect("사이징");
    assert_eq!(sized.amount(), krw("11000"));
    assert_eq!(
        sized.weight_after(),
        Err(SignalWeightGap::SellExceedsHolding)
    );
}

#[test]
fn simulation_and_allocation_failures_map_to_the_reason_the_card_shows() {
    assert_eq!(
        simulation_gap(&TradeSimulationError::CashUnavailable(Currency::Krw)),
        SignalWeightGap::AccountUnreadable
    );
    assert_eq!(
        simulation_gap(&TradeSimulationError::Arithmetic),
        SignalWeightGap::NotComputable
    );
    assert_eq!(
        allocation_gap(&AllocationError::MissingFx),
        SignalWeightGap::AccountUnreadable
    );
    assert_eq!(
        allocation_gap(&AllocationError::ZeroTotal),
        SignalWeightGap::NotComputable
    );
}
