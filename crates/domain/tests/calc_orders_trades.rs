#[cfg(test)]
mod tests {
    use domain::{
        AccountId, BrokerOrder, BrokerOrderCoverage, BrokerOrderId, BrokerOrderMoney,
        BrokerOrderPrice, BrokerOrderRow, BrokerOrderSize, BrokerOrderStatus, BrokerOrderTime,
        BrokerOrderType, BrokerTimeInForce, CalendarDate, CalendarYear, Cancellation,
        ClientOrderId, Currency, DayNumber, EstimatedTradeCost, KnownMarket, KrOrderPrice,
        LocalSubmission, LocalSubmissionResult, Market, Money, MonthNumber, Nanosecond,
        NumericInput, OffsetSeconds, OrderSide, OrderTerms, Price, Quantity, ReconciliationIssue,
        ReconciliationStatus, ResolvedOrderInstrument, SellOrderQuantity, Settlement, Symbol,
        Timestamp, TradeCostDisplay, Transaction, TransactionData, TransactionKind, UnixSeconds,
        UnknownOrderFacts, UnknownOrderResolution, UsOrderPrice, UsdOrderAmount,
        WholeOrderQuantity, reconcile_orders, resolve_unknown_order, trade_cost_display,
    };

    const MAX_AMOUNT: &str = "79228162514264337593543950335";
    const LAST_UTC_SECOND: i64 = 253_402_300_799;
    const FIRST_UTC_SECOND: i64 = -62_135_596_800;

    fn time(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각")
    }

    fn money(text: &str, currency: Currency) -> Money {
        Money::parse(&NumericInput::try_new(text).expect("입력"), currency).expect("금액")
    }

    fn price(text: &str, currency: Currency) -> Price {
        Price::parse(&NumericInput::try_new(text).expect("입력"), currency).expect("가격")
    }

    fn quantity(text: &str) -> Quantity {
        Quantity::parse(&NumericInput::try_new(text).expect("입력")).expect("수량")
    }

    fn whole(text: &str) -> WholeOrderQuantity {
        WholeOrderQuantity::try_new(quantity(text)).expect("정수 수량")
    }

    fn kr(symbol: &str) -> ResolvedOrderInstrument {
        ResolvedOrderInstrument::reported_by_broker(
            Symbol::try_new(symbol).expect("심볼"),
            KnownMarket::Kr,
        )
        .expect("국내 종목")
    }

    fn us(symbol: &str) -> ResolvedOrderInstrument {
        ResolvedOrderInstrument::reported_by_broker(
            Symbol::try_new(symbol).expect("심볼"),
            KnownMarket::Us,
        )
        .expect("미국 종목")
    }

    fn currency_of(instrument: &ResolvedOrderInstrument) -> Currency {
        match instrument.market() {
            Market::Kr => Currency::Krw,
            Market::Us | Market::Unknown(_) => Currency::Usd,
        }
    }

    fn row(id: &str, instrument: ResolvedOrderInstrument, side: OrderSide) -> BrokerOrderRow {
        let currency = currency_of(&instrument);
        BrokerOrderRow {
            account_id: AccountId::new(7),
            order_id: BrokerOrderId::try_new(id).expect("주문"),
            instrument,
            side,
            status: BrokerOrderStatus::Filled,
            size: BrokerOrderSize::Quantity(quantity("3")),
            filled_quantity: quantity("3"),
            average_filled_price: None,
            filled_amount: BrokerOrderMoney::Known(money("30", currency)),
            filled_at: Some(time(150)),
            ordered_at: time(110),
            canceled_at: BrokerOrderTime::Absent,
            price: BrokerOrderPrice::Absent,
            order_type: BrokerOrderType::Market,
            time_in_force: BrokerTimeInForce::Day,
            observed_at: time(300),
        }
    }

    fn order(input: BrokerOrderRow) -> BrokerOrder {
        BrokerOrder::from_lookup_result(input).expect("주문")
    }

    fn limit(mut input: BrokerOrderRow, value: &str) -> BrokerOrderRow {
        let currency = currency_of(&input.instrument);
        input.order_type = BrokerOrderType::Limit;
        input.price = BrokerOrderPrice::Known(price(value, currency));
        input
    }

    fn amount_row(id: &str, value: &str) -> BrokerOrderRow {
        let mut input = row(id, us("AAPL"), OrderSide::Buy);
        input.size = BrokerOrderSize::Amount {
            reported_quantity: quantity("0"),
            order_amount: money(value, Currency::Usd),
        };
        input
    }

    fn usd_amount(value: &str) -> UsdOrderAmount {
        UsdOrderAmount::try_new(money(value, Currency::Usd)).expect("주문 금액")
    }

    fn facts(instrument: ResolvedOrderInstrument, terms: OrderTerms) -> UnknownOrderFacts {
        UnknownOrderFacts {
            instrument,
            terms,
            sent_at: time(100),
        }
    }

    fn matched(id: &str) -> UnknownOrderResolution {
        UnknownOrderResolution::Matched(BrokerOrderId::try_new(id).expect("주문"))
    }

    #[test]
    fn unknown_orders_match_every_kind_of_terms_by_price_and_size() {
        let us_limit = facts(
            us("AAPL"),
            OrderTerms::UsLimit {
                side: OrderSide::Buy,
                quantity: whole("3"),
                price: UsOrderPrice::try_new(price("150", Currency::Usd)).expect("지정가"),
            },
        );
        let us_limit_order = order(limit(row("u1", us("AAPL"), OrderSide::Buy), "150"));
        assert_eq!(
            resolve_unknown_order(&us_limit, &[us_limit_order]),
            matched("u1")
        );
        let kr_market = facts(
            kr("005930"),
            OrderTerms::KrMarket {
                side: OrderSide::Sell,
                quantity: whole("3"),
            },
        );
        let kr_order = order(row("k1", kr("005930"), OrderSide::Sell));
        assert_eq!(
            resolve_unknown_order(&kr_market, std::slice::from_ref(&kr_order)),
            matched("k1")
        );
        let us_buy = facts(
            us("AAPL"),
            OrderTerms::UsMarketBuy {
                quantity: whole("3"),
            },
        );
        assert_eq!(
            resolve_unknown_order(&us_buy, &[order(row("b1", us("AAPL"), OrderSide::Buy))]),
            matched("b1")
        );
        let us_sell = facts(
            us("AAPL"),
            OrderTerms::UsMarketSell {
                quantity: SellOrderQuantity::try_new(quantity("3")).expect("매도 수량"),
            },
        );
        assert_eq!(
            resolve_unknown_order(&us_sell, &[order(row("s1", us("AAPL"), OrderSide::Sell))]),
            matched("s1")
        );
    }

    #[test]
    fn unknown_amount_buys_match_only_the_same_amount() {
        let amount_buy = facts(
            us("AAPL"),
            OrderTerms::UsMarketAmountBuy {
                amount: usd_amount("100"),
            },
        );
        assert_eq!(
            resolve_unknown_order(&amount_buy, &[order(amount_row("a1", "100"))]),
            matched("a1")
        );
        assert_eq!(
            resolve_unknown_order(&amount_buy, &[order(amount_row("a2", "101"))]),
            UnknownOrderResolution::Unconfirmed
        );
        assert_eq!(
            resolve_unknown_order(&amount_buy, &[order(row("a3", us("AAPL"), OrderSide::Buy))]),
            UnknownOrderResolution::Unconfirmed
        );
    }

    #[test]
    fn unknown_orders_reject_a_different_quantity_instrument_or_side() {
        let terms = OrderTerms::KrMarket {
            side: OrderSide::Buy,
            quantity: whole("3"),
        };
        let base = facts(kr("005930"), terms);
        assert_eq!(
            resolve_unknown_order(&base, &[order(row("ok", kr("005930"), OrderSide::Buy))]),
            matched("ok")
        );
        let mut bigger = row("q", kr("005930"), OrderSide::Buy);
        bigger.size = BrokerOrderSize::Quantity(quantity("4"));
        assert_eq!(
            resolve_unknown_order(&base, &[order(bigger)]),
            UnknownOrderResolution::Unconfirmed
        );
        assert_eq!(
            resolve_unknown_order(&base, &[order(row("i", kr("000660"), OrderSide::Buy))]),
            UnknownOrderResolution::Unconfirmed
        );
        assert_eq!(
            resolve_unknown_order(&base, &[order(row("s", kr("005930"), OrderSide::Sell))]),
            UnknownOrderResolution::Unconfirmed
        );
        let kr_limit = facts(
            kr("005930"),
            OrderTerms::KrLimit {
                side: OrderSide::Buy,
                quantity: whole("3"),
                price: KrOrderPrice::try_new(price("1000", Currency::Krw)).expect("지정가"),
            },
        );
        assert_eq!(
            resolve_unknown_order(&kr_limit, &[order(row("m", kr("005930"), OrderSide::Buy))]),
            UnknownOrderResolution::Unconfirmed
        );
    }

    fn client(id: &str) -> ClientOrderId {
        ClientOrderId::try_new(id).expect("클라이언트 주문")
    }

    fn accepted(
        id: &str,
        instrument: ResolvedOrderInstrument,
        terms: OrderTerms,
    ) -> LocalSubmission {
        LocalSubmission {
            client_order_id: client(id),
            instrument,
            terms,
            prepared_at: time(100),
            result: LocalSubmissionResult::Accepted(BrokerOrderId::try_new(id).expect("주문")),
        }
    }

    fn every_term_submission() -> [LocalSubmission; 5] {
        [
            accepted(
                "km",
                kr("005930"),
                OrderTerms::KrMarket {
                    side: OrderSide::Buy,
                    quantity: whole("3"),
                },
            ),
            accepted(
                "ul",
                us("AAPL"),
                OrderTerms::UsLimit {
                    side: OrderSide::Buy,
                    quantity: whole("3"),
                    price: UsOrderPrice::try_new(price("150", Currency::Usd)).expect("지정가"),
                },
            ),
            accepted(
                "ub",
                us("AAPL"),
                OrderTerms::UsMarketBuy {
                    quantity: whole("3"),
                },
            ),
            accepted(
                "us",
                us("AAPL"),
                OrderTerms::UsMarketSell {
                    quantity: SellOrderQuantity::try_new(quantity("3")).expect("매도 수량"),
                },
            ),
            accepted(
                "ua",
                us("AAPL"),
                OrderTerms::UsMarketAmountBuy {
                    amount: usd_amount("100"),
                },
            ),
        ]
    }

    #[test]
    fn reconciliation_compares_quantity_for_every_term_and_skips_amount_orders() {
        let submissions = every_term_submission();
        let orders = [
            order(row("km", kr("005930"), OrderSide::Buy)),
            order(row("ul", us("AAPL"), OrderSide::Buy)),
            order(row("ub", us("AAPL"), OrderSide::Buy)),
            order(row("us", us("AAPL"), OrderSide::Sell)),
            order(amount_row("ua", "100")),
        ];
        let report = reconcile_orders(
            &submissions,
            &orders,
            BrokerOrderCoverage::Complete,
            time(400),
        );
        assert_eq!(report.coverage(), BrokerOrderCoverage::Complete);
        assert_eq!(report.issues(), &[]);
        assert_eq!(report.status(), ReconciliationStatus::Consistent);
        let mut sold_more = row("us", us("AAPL"), OrderSide::Sell);
        sold_more.size = BrokerOrderSize::Quantity(quantity("5"));
        let partial = reconcile_orders(
            &submissions,
            &[order(sold_more)],
            BrokerOrderCoverage::Incomplete,
            time(400),
        );
        assert_eq!(partial.coverage(), BrokerOrderCoverage::Incomplete);
        assert_eq!(
            partial.issues(),
            &[ReconciliationIssue::ContentMismatch {
                client_order_id: client("us"),
                broker_order_id: BrokerOrderId::try_new("us").expect("주문"),
            }]
        );
        assert_eq!(partial.status(), ReconciliationStatus::Mismatched);
    }

    fn unknown_at(prepared_at: Timestamp) -> LocalSubmission {
        LocalSubmission {
            client_order_id: client("unknown"),
            instrument: kr("005930"),
            terms: OrderTerms::KrMarket {
                side: OrderSide::Buy,
                quantity: whole("3"),
            },
            prepared_at,
            result: LocalSubmissionResult::Unknown,
        }
    }

    fn ordered_at(at: Timestamp) -> BrokerOrder {
        let mut input = row("seen", kr("005930"), OrderSide::Buy);
        input.ordered_at = at;
        input.filled_at = Some(at);
        input.observed_at = at;
        order(input)
    }

    fn unknown_issues(prepared_at: Timestamp, order_time: Timestamp) -> Vec<ReconciliationIssue> {
        reconcile_orders(
            &[unknown_at(prepared_at)],
            &[ordered_at(order_time)],
            BrokerOrderCoverage::Complete,
            time(400),
        )
        .issues()
        .to_vec()
    }

    #[test]
    fn an_unknown_window_that_leaves_the_time_range_never_matches() {
        let missing = vec![ReconciliationIssue::UnknownWithoutBrokerOrder {
            client_order_id: client("unknown"),
        }];
        assert_eq!(unknown_issues(time(1_000), time(1_000)), Vec::new());
        assert_eq!(unknown_issues(time(1_000), time(940)), Vec::new());
        assert_eq!(unknown_issues(time(1_000), time(939)), missing);
        assert_eq!(unknown_issues(time(1_000), time(1_600)), Vec::new());
        assert_eq!(unknown_issues(time(1_000), time(1_601)), missing);
        let late = LAST_UTC_SECOND.checked_sub(599).expect("상한 근처");
        assert_eq!(unknown_issues(time(late), time(late)), missing);
        let late_ok = LAST_UTC_SECOND.checked_sub(600).expect("상한 근처");
        assert_eq!(unknown_issues(time(late_ok), time(late_ok)), Vec::new());
        let early = FIRST_UTC_SECOND.checked_add(59).expect("하한 근처");
        assert_eq!(unknown_issues(time(early), time(early)), missing);
        let early_ok = FIRST_UTC_SECOND.checked_add(60).expect("하한 근처");
        assert_eq!(unknown_issues(time(early_ok), time(early_ok)), Vec::new());
    }

    fn settlement_day() -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(2026),
            MonthNumber::new(11),
            DayNumber::new(3),
        )
        .expect("날짜")
    }

    fn fill(kind: TransactionKind, size: Option<&str>, costs: (&str, &str)) -> TransactionData {
        TransactionData {
            kind,
            market: Market::Kr,
            currency: Currency::Krw,
            symbol: Some(Symbol::try_new("005930").expect("종목")),
            asset_class: None,
            isin: None,
            quantity: size.map(quantity),
            filled_price: None,
            amount: None,
            commission: money(costs.0, Currency::Krw),
            tax: money(costs.1, Currency::Krw),
            net_amount: Some(money("1000", Currency::Krw)),
            exchange_rate: None,
            settlement_date: settlement_day(),
            settlement: Settlement::Settled,
            transaction_time: Some(time(160)),
            cancellation: Cancellation::Regular,
        }
    }

    fn tx(data: TransactionData) -> Transaction {
        Transaction::try_new(data).expect("거래")
    }

    fn estimate() -> EstimatedTradeCost {
        EstimatedTradeCost {
            commission: Some(money("20", Currency::Krw)),
            tax: None,
        }
    }

    fn filled(side: OrderSide, shares: &str) -> BrokerOrder {
        let mut input = row("cost", kr("005930"), side);
        input.size = BrokerOrderSize::Quantity(quantity(shares));
        input.filled_quantity = quantity(shares);
        order(input)
    }

    #[test]
    fn sell_fills_replace_the_estimate_and_a_missing_net_amount_stays_unknown() {
        let mut second = fill(TransactionKind::Sell, Some("2"), ("4", "1"));
        second.net_amount = None;
        let display = trade_cost_display(
            &filled(OrderSide::Sell, "3"),
            estimate(),
            &[
                tx(fill(TransactionKind::Sell, Some("1"), ("2", "3"))),
                tx(second),
            ],
        );
        let TradeCostDisplay::Confirmed(confirmed) = display else {
            panic!("확정이어야 함: {display:?}");
        };
        assert_eq!(confirmed.commission(), money("6", Currency::Krw));
        assert_eq!(confirmed.tax(), money("4", Currency::Krw));
        assert_eq!(confirmed.net_amount(), None);
    }

    #[test]
    fn fills_without_quantity_or_with_unrepresentable_totals_keep_the_estimate() {
        let buy = filled(OrderSide::Buy, "3");
        let estimated = TradeCostDisplay::Estimated(estimate());
        assert_eq!(
            trade_cost_display(
                &buy,
                estimate(),
                &[tx(fill(TransactionKind::Buy, None, ("1", "1")))]
            ),
            estimated
        );
        let mut huge_net = fill(TransactionKind::Buy, Some("1"), ("1", "1"));
        huge_net.net_amount = Some(money(MAX_AMOUNT, Currency::Krw));
        assert_eq!(
            trade_cost_display(&buy, estimate(), &[tx(huge_net.clone()), tx(huge_net)]),
            estimated
        );
        let huge_quantity = fill(TransactionKind::Buy, Some(MAX_AMOUNT), ("1", "1"));
        assert_eq!(
            trade_cost_display(
                &buy,
                estimate(),
                &[
                    tx(huge_quantity),
                    tx(fill(TransactionKind::Buy, Some("1"), ("1", "1")))
                ]
            ),
            estimated
        );
        let huge_commission = fill(TransactionKind::Buy, Some("1"), (MAX_AMOUNT, "1"));
        assert_eq!(
            trade_cost_display(
                &buy,
                estimate(),
                &[tx(huge_commission.clone()), tx(huge_commission)]
            ),
            estimated
        );
        let huge_tax = fill(TransactionKind::Buy, Some("1"), ("1", MAX_AMOUNT));
        assert_eq!(
            trade_cost_display(&buy, estimate(), &[tx(huge_tax.clone()), tx(huge_tax)]),
            estimated
        );
        let three = [
            tx(fill(TransactionKind::Buy, Some("1"), ("1", "1"))),
            tx(fill(TransactionKind::Buy, Some("2"), ("1", "1"))),
        ];
        let TradeCostDisplay::Confirmed(control) = trade_cost_display(&buy, estimate(), &three)
        else {
            panic!("대조군은 확정");
        };
        assert_eq!(control.net_amount(), Some(money("2000", Currency::Krw)));
    }
}
