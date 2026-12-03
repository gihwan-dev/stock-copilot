#[cfg(test)]
mod tests {
    use domain::{
        AcquisitionPrice, BuyingPower, Currency, DisplayDirection, DisplayInstrumentName,
        DisplayPrecision, Holding, HoldingObservation, KnownMarket, Money, Nanosecond,
        NumericInput, OffsetSeconds, Portfolio, PortfolioValuation, Price, ProfileWeight, Quantity,
        Ratio, ResolvedOrderInstrument, SimulatedTrade, Symbol, Timestamp, TotalCompleteness,
        TradeSide, TradeSimulationError, UnixSeconds, WholeOrderQuantity, display_number,
        display_percent, display_quotient_percent, krw_exposures, room_to_cap, simulate_trades,
        valuation_fx_rate,
    };

    const MAX_AMOUNT: &str = "79228162514264337593543950335";

    fn input(text: &str) -> NumericInput {
        NumericInput::try_new(text).expect("입력")
    }

    fn money(text: &str, currency: Currency) -> Money {
        Money::parse(&input(text), currency).expect("금액")
    }

    fn precision(places: u8) -> DisplayPrecision {
        DisplayPrecision::try_new(places).expect("자리수")
    }

    fn ratio(text: &str) -> Ratio {
        Ratio::parse(&input(text)).expect("비율")
    }

    fn quotient(left: &str, right: &str, places: u8) -> (domain::DisplayDigits, DisplayDirection) {
        let value = money(left, Currency::Krw)
            .checked_ratio(&money(right, Currency::Krw))
            .expect("비율");
        display_quotient_percent(&value, precision(places))
    }

    #[test]
    fn numbers_and_quotients_are_shown_with_fixed_places_and_direction() {
        assert_eq!(display_number(&ratio("1.5"), precision(2)).as_str(), "1.50");
        assert_eq!(
            display_number(&ratio("-0.004"), precision(2)).as_str(),
            "0.00"
        );
        let (up, up_direction) = quotient("1", "4", 1);
        assert_eq!((up.as_str(), up_direction), ("25.0", DisplayDirection::Up));
        let (down, down_direction) = quotient("-1", "4", 1);
        assert_eq!(
            (down.as_str(), down_direction),
            ("-25.0", DisplayDirection::Down)
        );
        let (flat, flat_direction) = quotient("0", "4", 1);
        assert_eq!(
            (flat.as_str(), flat_direction),
            ("0.0", DisplayDirection::Flat)
        );
        let (third, third_direction) = quotient("1", "3", 2);
        assert_eq!(
            (third.as_str(), third_direction),
            ("33.33", DisplayDirection::Up)
        );
        let (negative_third, negative_direction) = quotient("-2", "3", 1);
        assert_eq!(
            (negative_third.as_str(), negative_direction),
            ("-66.7", DisplayDirection::Down)
        );
    }

    #[test]
    fn a_percent_too_large_to_scale_is_shown_as_zero() {
        assert_eq!(
            display_percent(&ratio(MAX_AMOUNT), precision(1)).as_str(),
            "0.0"
        );
        assert_eq!(
            display_percent(&ratio("792281625142643375935439503.35"), precision(1)).as_str(),
            "79228162514264337593543950335.0"
        );
    }

    fn time() -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(1_000),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각")
    }

    fn instrument(symbol: &str, market: KnownMarket) -> ResolvedOrderInstrument {
        ResolvedOrderInstrument::reported_by_broker(Symbol::try_new(symbol).expect("심볼"), market)
            .expect("종목")
    }

    fn holding(symbol: &str, market: KnownMarket, size: &str, value: &str) -> Holding {
        let currency = match market {
            KnownMarket::Kr => Currency::Krw,
            KnownMarket::Us => Currency::Usd,
        };
        Holding::new(
            instrument(symbol, market),
            Quantity::parse(&input(size)).expect("수량"),
            AcquisitionPrice::try_new(money(value, currency)).expect("원가"),
            HoldingObservation::new(
                Some(Price::try_new(money(value, currency)).expect("가격")),
                None,
                time(),
            ),
        )
        .expect("보유")
    }

    fn valuation(holdings: Vec<Holding>, krw: &str, usd: &str) -> PortfolioValuation {
        Portfolio::new(
            holdings,
            BuyingPower::new(money(krw, Currency::Krw), time()),
            BuyingPower::new(money(usd, Currency::Usd), time()),
        )
        .expect("포트폴리오")
        .evaluate(None)
    }

    fn trade(
        symbol: &str,
        market: KnownMarket,
        side: TradeSide,
        count: &str,
        price: Option<Price>,
    ) -> SimulatedTrade {
        SimulatedTrade::new(
            instrument(symbol, market),
            side,
            WholeOrderQuantity::try_new(Quantity::parse(&input(count)).expect("수량"))
                .expect("정수 수량"),
            price,
        )
    }

    fn usd_price(value: &str) -> Price {
        Price::try_new(money(value, Currency::Usd)).expect("가격")
    }

    fn krw_price(value: &str) -> Price {
        Price::try_new(money(value, Currency::Krw)).expect("가격")
    }

    #[test]
    fn a_dollar_buy_reports_its_fill_and_spends_dollar_cash() {
        let before = valuation(vec![], "10000", "100");
        let result = simulate_trades(
            &before,
            &[trade(
                "AAPL",
                KnownMarket::Us,
                TradeSide::Buy,
                "2",
                Some(usd_price("30")),
            )],
        )
        .expect("모의 매매");
        let [fill] = result.fills() else {
            panic!("체결 하나");
        };
        assert_eq!(fill.instrument(), &instrument("AAPL", KnownMarket::Us));
        assert_eq!(fill.side(), TradeSide::Buy);
        assert_eq!(
            fill.quantity().quantity(),
            Quantity::parse(&input("2")).expect("수량")
        );
        assert_eq!(fill.price(), usd_price("30"));
        assert_eq!(fill.amount(), money("60", Currency::Usd));
        assert_eq!(
            result.valuation().buying_power(Currency::Usd).money(),
            Ok(money("40", Currency::Usd))
        );
        assert_eq!(
            result.valuation().buying_power(Currency::Krw).money(),
            Ok(money("10000", Currency::Krw))
        );
    }

    #[test]
    fn mismatched_currency_and_overflowing_amounts_are_errors() {
        let before = valuation(
            vec![holding("005930", KnownMarket::Kr, "10", "1000")],
            "10000",
            "0",
        );
        assert_eq!(
            simulate_trades(
                &before,
                &[trade(
                    "005930",
                    KnownMarket::Kr,
                    TradeSide::Buy,
                    "1",
                    Some(usd_price("1"))
                )]
            ),
            Err(TradeSimulationError::PriceCurrencyMismatch(instrument(
                "005930",
                KnownMarket::Kr
            )))
        );
        assert_eq!(
            simulate_trades(
                &before,
                &[trade(
                    "000660",
                    KnownMarket::Kr,
                    TradeSide::Buy,
                    "2",
                    Some(krw_price(MAX_AMOUNT))
                )]
            ),
            Err(TradeSimulationError::Arithmetic)
        );
    }

    #[test]
    fn overflowing_holdings_or_cash_are_arithmetic_errors() {
        let huge = valuation(
            vec![holding("005930", KnownMarket::Kr, MAX_AMOUNT, "1")],
            "10000",
            "0",
        );
        assert_eq!(
            simulate_trades(
                &huge,
                &[trade("005930", KnownMarket::Kr, TradeSide::Buy, "1", None)]
            ),
            Err(TradeSimulationError::Arithmetic)
        );
        let rich = valuation(
            vec![holding("005930", KnownMarket::Kr, "10", "1000")],
            MAX_AMOUNT,
            "0",
        );
        assert_eq!(
            simulate_trades(
                &rich,
                &[trade("005930", KnownMarket::Kr, TradeSide::Sell, "1", None)]
            ),
            Err(TradeSimulationError::Arithmetic)
        );
        assert_eq!(
            simulate_trades(
                &rich,
                &[trade("005930", KnownMarket::Kr, TradeSide::Buy, "1", None)]
            )
            .map(|result| result.fills().len()),
            Ok(1)
        );
    }

    #[test]
    fn buying_more_of_a_named_holding_keeps_the_reported_name() {
        let name = DisplayInstrumentName::try_new("삼성전자").expect("이름");
        let named =
            holding("005930", KnownMarket::Kr, "1", "1000").with_reported_name(name.clone());
        let before = valuation(vec![named], "10000", "0");
        let result = simulate_trades(
            &before,
            &[trade("005930", KnownMarket::Kr, TradeSide::Buy, "2", None)],
        )
        .expect("모의 매매");
        let [after] = result.valuation().holdings() else {
            panic!("보유 하나");
        };
        assert_eq!(after.holding().reported_name(), Some(&name));
        assert_eq!(
            after.holding().quantity(),
            Quantity::parse(&input("3")).expect("수량")
        );
    }

    #[test]
    fn unusable_cash_or_too_many_trades_are_reported() {
        let base = valuation(vec![], "10000", "100");
        let many: Vec<SimulatedTrade> = (0_u8..21)
            .map(|_index| {
                trade(
                    "AAPL",
                    KnownMarket::Us,
                    TradeSide::Buy,
                    "1",
                    Some(usd_price("1")),
                )
            })
            .collect();
        assert_eq!(
            simulate_trades(&base, &many),
            Err(TradeSimulationError::TooManyTrades)
        );
        assert_eq!(
            simulate_trades(&base, &many[..20]).map(|result| result.fills().len()),
            Ok(20)
        );
        let negative_krw = valuation(vec![], "-1", "100");
        assert_eq!(
            simulate_trades(&negative_krw, &[]),
            Err(TradeSimulationError::CashUnavailable(Currency::Krw))
        );
        let negative_usd = valuation(vec![], "10000", "-1");
        assert_eq!(
            simulate_trades(&negative_usd, &[]),
            Err(TradeSimulationError::CashUnavailable(Currency::Usd))
        );
    }

    #[test]
    fn a_new_holding_beyond_the_limit_makes_the_portfolio_invalid() {
        let full: Vec<Holding> = ('A'..='Z')
            .flat_map(|first| {
                ('A'..='Z').flat_map(move |second| {
                    ('A'..='Z').map(move |third| [first, second, third].iter().collect::<String>())
                })
            })
            .take(4096)
            .map(|symbol| holding(&symbol, KnownMarket::Us, "1", "1"))
            .collect();
        let crowded = valuation(full, "0", "100");
        assert_eq!(
            simulate_trades(
                &crowded,
                &[trade(
                    "ZZZZ",
                    KnownMarket::Us,
                    TradeSide::Buy,
                    "1",
                    Some(usd_price("1"))
                )]
            ),
            Err(TradeSimulationError::InvalidPortfolio)
        );
        assert_eq!(
            simulate_trades(
                &crowded,
                &[trade("AAA", KnownMarket::Us, TradeSide::Buy, "1", None)]
            )
            .map(|result| result.valuation().holdings().len()),
            Ok(4096)
        );
    }

    #[test]
    fn incomplete_valuations_still_give_rate_room_and_exposures() {
        let incomplete = valuation(
            vec![
                holding("005930", KnownMarket::Kr, "10", "1000"),
                holding("AAPL", KnownMarket::Us, "1", "100"),
            ],
            "10000",
            "0",
        );
        assert_eq!(
            incomplete.assets().completeness(),
            TotalCompleteness::Incomplete
        );
        assert_eq!(valuation_fx_rate(&incomplete), None);
        let cap = ProfileWeight::parse_percent(&input("50")).expect("한도");
        assert_eq!(
            room_to_cap(&incomplete, money("3000", Currency::Krw), cap),
            Ok(money("7000", Currency::Krw))
        );
        assert_eq!(
            krw_exposures(&incomplete),
            Err(domain::AllocationError::Incomplete)
        );
        let tiny = valuation(vec![], "0.0000000000000000000000000001", "0");
        let fifth = ProfileWeight::parse_percent(&input("20")).expect("한도");
        assert_eq!(
            room_to_cap(&tiny, money("0", Currency::Krw), fifth),
            Err(domain::MoneyError::PrecisionLoss)
        );
    }
}
