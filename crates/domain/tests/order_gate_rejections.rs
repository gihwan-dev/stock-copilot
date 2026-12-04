#[cfg(test)]
mod tests {
    use domain::{
        AccountId, AcquisitionPrice, BrokerAccountNumberInput, BrokerAccountRow, BrokerAccountRows,
        BrokerAccountTypeCode, BrokerOrderSet, BuyingPower, CalendarDate, CalendarYear,
        CheckResult, ClientOrderId, CommissionRateFact, CommissionValidity, CommonShare, CostRate,
        Currency, DayNumber, DisplayInstrumentName, FxPair, FxRate, FxRateKind, FxSource,
        GateCheckDecision, Holding, HoldingObservation, InstrumentId, InvestorProfile,
        KoreanMasterDetail, KrOrderPrice, LiquidationTrading, ListingStatus, Market,
        MarketCalendar, MarketOrderPolicy, MarketSession, MasterCode, MasterInstrument,
        MasterInstrumentFacts, MasterInstrumentRow, MasterSecurityType, Money, MonthNumber,
        Nanosecond, NumericInput, NxtTrading, OffsetSeconds, OpenOrderCoverage, OrderFxRates,
        OrderGateFacts, OrderIntent, OrderSide, OrderTerms, Policy, PolicySecurityFacts, Portfolio,
        PortfolioValuation, Price, PriceLimits, PriceLimitsInput, PriceObservation, Quantity,
        Ratio, SavedMarketOrderPolicy, SavedMarketOrderSetting, SectorAssignments, SectorCatalog,
        SectorComposition, SectorDepth, SectorId, SectorMetadataRow, SectorStockRow,
        SellOrderQuantity, SellableQuantityFact, SessionData, SessionInformation, SpanSeconds,
        StockWarnings, Symbol, TimeInterval, TimeSpan, Timestamp, TradingSuspension, UnixSeconds,
        UsOrderPrice, UsdOrderAmount, ValidationCheck, ValidationReport, ValidationReportResults,
        WholeOrderQuantity, recheck_intent_gate, restore_market_order_policy,
        sector_assignment_from_compositions,
    };

    const MAX_AMOUNT: &str = "79228162514264337593543950335";
    const KST: i32 = 32_400;
    const ET: i32 = -14_400;
    const KR_REGULAR: i64 = 1_775_091_600;
    const KR_AFTER: i64 = 1_775_115_000;
    const US_PRE: i64 = 1_775_040_000;
    const US_BEFORE_CUTOFF: i64 = 1_775_068_799;
    const US_CUTOFF: i64 = 1_775_068_800;

    fn at(offset: i32, seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(offset),
        )
        .expect("시각")
    }

    fn money(text: &str, currency: Currency) -> Money {
        Money::parse(&NumericInput::try_new(text).expect("입력"), currency).expect("금액")
    }

    fn price(text: &str, currency: Currency) -> Price {
        Price::try_new(money(text, currency)).expect("가격")
    }

    fn qty(text: &str) -> Quantity {
        Quantity::parse(&NumericInput::try_new(text).expect("입력")).expect("수량")
    }

    fn whole(text: &str) -> WholeOrderQuantity {
        WholeOrderQuantity::try_new(qty(text)).expect("정수 수량")
    }

    fn ratio(text: &str) -> Ratio {
        Ratio::parse(&NumericInput::try_new(text).expect("입력")).expect("비율")
    }

    fn date(year: i32, day: u8) -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(year),
            MonthNumber::new(if year == 2026 { 4 } else { 1 }),
            DayNumber::new(day),
        )
        .expect("날짜")
    }

    fn kr_limit(side: OrderSide, quantity: &str, limit: &str) -> OrderTerms {
        OrderTerms::KrLimit {
            side,
            quantity: whole(quantity),
            price: KrOrderPrice::try_new(price(limit, Currency::Krw)).expect("원화 지정가"),
        }
    }

    fn us_limit(side: OrderSide, quantity: &str, limit: &str) -> OrderTerms {
        OrderTerms::UsLimit {
            side,
            quantity: whole(quantity),
            price: UsOrderPrice::try_new(price(limit, Currency::Usd)).expect("달러 지정가"),
        }
    }

    fn master(listing: &str, symbol: &str, currency: Currency) -> MasterInstrument {
        let korean_detail =
            (currency == Currency::Krw && listing != "TSE").then_some(KoreanMasterDetail {
                liquidation: LiquidationTrading::Regular,
                krx: TradingSuspension::Clear,
                nxt: NxtTrading::Unsupported,
            });
        MasterInstrument::try_new(MasterInstrumentRow {
            listing_market: MasterCode::try_new(listing).expect("시장"),
            symbol: Symbol::try_new(symbol).expect("심볼"),
            instrument_id: InstrumentId::try_new(&format!("id-{symbol}")).expect("식별자"),
            name: DisplayInstrumentName::try_new("테스트 종목").expect("이름"),
            security_type: MasterSecurityType::from_code(
                MasterCode::try_new("STOCK").expect("유형"),
            ),
            currency,
            listing_status: ListingStatus::Active,
            common_share: CommonShare::Common,
            korean_detail,
            observed_at: at(0, 1_775_000_000),
        })
        .expect("마스터")
    }

    fn session(offset: i32, start: i64, end: i64) -> SessionData {
        SessionData::try_new(
            TimeInterval::try_new(at(offset, start), at(offset, end)).expect("구간"),
            None,
        )
        .expect("세션")
    }

    fn kr_day(day: u8, regular: (i64, i64), after: Option<(i64, i64)>) -> MarketSession {
        MarketSession::try_new(
            date(2026, day),
            SessionInformation::Kr {
                pre_market: None,
                regular_market: Some(session(KST, regular.0, regular.1)),
                after_market: after.map(|(start, end)| session(KST, start, end)),
            },
        )
        .expect("국내 일별")
    }

    fn kr_calendar() -> MarketCalendar {
        MarketCalendar::try_new(
            kr_day(1, (1_775_001_600, 1_775_025_000), None),
            kr_day(
                2,
                (1_775_088_000, 1_775_111_400),
                Some((1_775_111_400, 1_775_127_600)),
            ),
            kr_day(3, (1_775_174_400, 1_775_197_800), None),
        )
        .expect("국내 달력")
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Extended {
        Included,
        Omitted,
    }

    fn us_day(
        year: i32,
        day: u8,
        regular: Option<(i64, i64)>,
        extended: Extended,
    ) -> MarketSession {
        let after_start = regular.map_or(1_775_072_400, |(_, end)| end);
        let (pre, after) = match extended {
            Extended::Included => (
                Some(session(ET, 1_775_030_400, 1_775_049_000)),
                Some(session(ET, after_start, 1_775_086_800)),
            ),
            Extended::Omitted => (None, None),
        };
        MarketSession::try_new(
            date(year, day),
            SessionInformation::Us {
                day_market: None,
                pre_market: pre,
                regular_market: regular.map(|(start, end)| session(ET, start, end)),
                after_market: after,
            },
        )
        .expect("미국 일별")
    }

    fn us_calendar_closing_at(close: i64) -> MarketCalendar {
        MarketCalendar::try_new(
            us_day(
                2026,
                1,
                Some((1_774_962_600, 1_774_986_000)),
                Extended::Omitted,
            ),
            us_day(2026, 2, Some((1_775_049_000, close)), Extended::Included),
            us_day(
                2026,
                3,
                Some((1_775_135_400, 1_775_158_800)),
                Extended::Omitted,
            ),
        )
        .expect("미국 달력")
    }

    struct Fixture {
        master: MasterInstrument,
        account: AccountId,
        accounts: BrokerAccountRows,
        calendars: Vec<MarketCalendar>,
        policy: MarketOrderPolicy,
        valuation: PortfolioValuation,
        assignments: SectorAssignments,
        security_facts: PolicySecurityFacts,
        open_orders: BrokerOrderSet,
        warnings: StockWarnings,
        limits: PriceLimits,
        buying_power: BuyingPower,
        fx: OrderFxRates,
        now: Timestamp,
    }

    fn fx_rate(value: &str, kind: FxRateKind, now: Timestamp) -> FxRate {
        let start = now
            .checked_sub(TimeSpan::try_new(SpanSeconds::new(60), Nanosecond::new(0)).expect("구간"))
            .expect("시작");
        let end = now
            .checked_add(
                TimeSpan::try_new(SpanSeconds::new(600), Nanosecond::new(0)).expect("구간"),
            )
            .expect("끝");
        FxRate::parse(
            &NumericInput::try_new(value).expect("입력"),
            FxPair::UsdKrw,
            kind,
            TimeInterval::try_new(start, end).expect("유효 구간"),
            FxSource::TossOpenApi,
        )
        .expect("환율")
    }

    fn valuation(
        holdings: Vec<Holding>,
        krw: &str,
        usd: &str,
        now: Timestamp,
    ) -> PortfolioValuation {
        let mid = fx_rate("1390", FxRateKind::Mid, now);
        Portfolio::new(
            holdings,
            BuyingPower::new(money(krw, Currency::Krw), now),
            BuyingPower::new(money(usd, Currency::Usd), now),
        )
        .expect("포트폴리오")
        .evaluate(Some(mid))
    }

    fn limits(
        master: &MasterInstrument,
        range: Option<(&str, &str)>,
        now: Timestamp,
    ) -> PriceLimits {
        let currency = master.row().currency;
        PriceLimits::try_new(PriceLimitsInput {
            instrument: master.quote_instrument().expect("시세 종목"),
            currency,
            lower: range.map(|(low, _)| price(low, currency)),
            upper: range.map(|(_, high)| price(high, currency)),
            timestamp: now,
            collected_at: now,
        })
        .expect("가격 제한")
    }

    fn sector_facts(master: &MasterInstrument) -> (SectorAssignments, PolicySecurityFacts) {
        let now = at(0, 1_775_000_000);
        let sector = SectorId::try_new("tech").expect("분류");
        let catalog = SectorCatalog::from_response(
            vec![SectorMetadataRow {
                id: sector.clone(),
                name: DisplayInstrumentName::try_new("기술").expect("이름"),
                depth: SectorDepth::Major,
                parent: None,
            }],
            now,
        )
        .expect("목록");
        let composition = SectorComposition::from_stocks_response(
            sector,
            *master.quote_instrument().expect("시세 종목").market(),
            vec![SectorStockRow {
                symbol: master.row().symbol.clone(),
                currency: Currency::Krw,
                market_capitalization: Some(NumericInput::try_new("100000").expect("입력")),
                trading_amount: None,
            }],
            now,
        )
        .expect("구성");
        let assignment =
            sector_assignment_from_compositions(master, &catalog, &[composition]).expect("배정");
        let facts = MasterInstrumentFacts::try_new(vec![master.clone()]).expect("목록");
        (
            SectorAssignments::try_new(vec![assignment]).expect("분류"),
            facts.policy_security_facts(),
        )
    }

    fn open_orders(
        account: &AccountId,
        coverage: OpenOrderCoverage,
        now: Timestamp,
    ) -> BrokerOrderSet {
        BrokerOrderSet::from_open_lookup_result(account.clone(), Vec::new(), coverage, now)
            .expect("미체결")
    }

    impl Fixture {
        fn build(
            master: MasterInstrument,
            account: AccountId,
            calendars: Vec<MarketCalendar>,
            now: Timestamp,
        ) -> Self {
            let accounts = BrokerAccountRows::try_new(vec![
                BrokerAccountRow::from_broker_account_result(
                    account.clone(),
                    BrokerAccountTypeCode::new("BROKERAGE"),
                    BrokerAccountNumberInput::new("123456781234".to_owned()),
                    at(0, 1_775_005_200),
                )
                .expect("계좌 행"),
            ])
            .expect("계좌 목록");
            let (assignments, security_facts) = sector_facts(&master);
            let warnings = StockWarnings::from_lookup_result(
                master.order_instrument().expect("종목"),
                Vec::new(),
                now,
            );
            Self {
                accounts,
                calendars,
                policy: restore_market_order_policy(SavedMarketOrderPolicy {
                    policy: Policy::new(InvestorProfile::default()),
                    market_orders: SavedMarketOrderSetting::Enabled,
                }),
                valuation: valuation(Vec::new(), "10000000", "0", now),
                assignments,
                security_facts,
                open_orders: open_orders(&account, OpenOrderCoverage::Complete, now),
                warnings,
                limits: limits(
                    &master,
                    (master.row().currency == Currency::Krw).then_some(("50000", "90000")),
                    now,
                ),
                buying_power: BuyingPower::new(money("10000000", Currency::Krw), now),
                fx: OrderFxRates::missing(),
                master,
                account,
                now,
            }
        }

        fn kr() -> Self {
            let now = at(KST, KR_REGULAR);
            let master = master("KOSPI", "005930", Currency::Krw);
            Self::build(master, AccountId::new(1001), vec![kr_calendar()], now)
        }

        fn us() -> Self {
            let now = at(ET, US_BEFORE_CUTOFF);
            let master = master("NASDAQ", "AAPL", Currency::Usd);
            let mut fixture = Self::build(
                master,
                AccountId::new(2002),
                vec![us_calendar_closing_at(1_775_072_400)],
                now,
            );
            fixture.valuation = valuation(Vec::new(), "100000000", "10000", now);
            fixture.buying_power = BuyingPower::new(money("500", Currency::Usd), now);
            fixture.fx = OrderFxRates::from_broker_fx_result(
                fx_rate("1400", FxRateKind::Buy, now),
                fx_rate("1390", FxRateKind::Mid, now),
            );
            fixture
        }

        fn facts(&self) -> OrderGateFacts<'_> {
            OrderGateFacts {
                master: &self.master,
                accounts: &self.accounts,
                calendars: &self.calendars,
                market_order_policy: &self.policy,
                valuation: &self.valuation,
                assignments: &self.assignments,
                security_facts: &self.security_facts,
                buying_power: Some(self.buying_power),
                sellable_quantity: None,
                open_orders: Some(&self.open_orders),
                stock_warnings: Some(&self.warnings),
                price_limits: Some(&self.limits),
                commission_rate: None,
                order_fx_rates: self.fx,
            }
        }

        fn intent(&self, terms: OrderTerms) -> OrderIntent {
            let instrument = self
                .master
                .order_gate_facts()
                .expect("게이트")
                .instrument_for(terms.side())
                .expect("종목");
            OrderIntent::new(
                self.account.clone(),
                instrument,
                ClientOrderId::try_new("gate-recheck-1").expect("키"),
                terms,
            )
            .expect("의도")
        }

        fn observation(&self, text: &str, now: Timestamp) -> PriceObservation {
            self.master
                .price_observation(price(text, self.master.row().currency), now)
                .expect("관측")
        }

        fn quote(&self) -> &'static str {
            if self.master.row().currency == Currency::Krw {
                "70000"
            } else {
                "200"
            }
        }

        fn recheck_at(
            &self,
            terms: OrderTerms,
            now: Timestamp,
            facts: &OrderGateFacts<'_>,
        ) -> (GateCheckDecision, ValidationReport) {
            recheck_intent_gate(
                &self.intent(terms),
                now,
                &self.observation(self.quote(), now),
                facts,
            )
        }

        fn result(
            &self,
            terms: OrderTerms,
            facts: &OrderGateFacts<'_>,
            check: ValidationCheck,
        ) -> CheckResult {
            self.recheck_at(terms, self.now, facts).1.result(check)
        }
    }

    fn all_passed() -> ValidationReport {
        ValidationReport::from_results(ValidationReportResults {
            instrument: CheckResult::Passed,
            market_hours: CheckResult::Passed,
            available_funds_or_quantity: CheckResult::Passed,
            opposite_pending_order: CheckResult::Passed,
            buy_warnings: CheckResult::Passed,
            principles: CheckResult::Passed,
            order_price: CheckResult::Passed,
            market_order_permission: CheckResult::Passed,
            account_match: CheckResult::Passed,
            price_observation: CheckResult::Passed,
            expiry: CheckResult::Passed,
            price_range: CheckResult::Passed,
        })
    }

    fn commission(market: Market, rate: &str, validity: CommissionValidity) -> CommissionRateFact {
        CommissionRateFact::from_commissions_result(
            market,
            CostRate::try_new(ratio(rate)).expect("수수료율"),
            validity,
        )
    }

    fn always() -> CommissionValidity {
        CommissionValidity::try_new(None, None).expect("기간")
    }

    #[test]
    fn recheck_of_a_clean_kr_limit_buy_passes_every_check() {
        let fixture = Fixture::kr();
        let terms = kr_limit(OrderSide::Buy, "10", "70000");
        assert_eq!(
            fixture.recheck_at(terms, fixture.now, &fixture.facts()),
            (GateCheckDecision::Passed, all_passed())
        );
    }

    #[test]
    fn recheck_rejects_an_observation_of_another_or_stale_instrument_price() {
        let fixture = Fixture::kr();
        let terms = kr_limit(OrderSide::Buy, "10", "70000");
        let intent = fixture.intent(terms);
        let other = master("KOSPI", "000660", Currency::Krw)
            .price_observation(price("70000", Currency::Krw), fixture.now)
            .expect("다른 종목 관측");
        let (decision, report) =
            recheck_intent_gate(&intent, fixture.now, &other, &fixture.facts());
        assert_eq!(decision, GateCheckDecision::Rejected);
        assert_eq!(
            report.result(ValidationCheck::PriceObservation),
            CheckResult::Failed
        );
        assert_eq!(
            report.result(ValidationCheck::Instrument),
            CheckResult::Passed
        );
        let stale = fixture.observation("70000", at(KST, 1_775_088_000));
        let (stale_decision, stale_report) =
            recheck_intent_gate(&intent, fixture.now, &stale, &fixture.facts());
        assert_eq!(stale_decision, GateCheckDecision::Rejected);
        assert_eq!(
            stale_report.result(ValidationCheck::PriceObservation),
            CheckResult::Failed
        );
    }

    #[test]
    fn master_of_an_unknown_market_fails_instrument_and_order_price() {
        let fixture = Fixture::kr();
        let unknown = master("TSE", "005930", Currency::Krw);
        let facts = OrderGateFacts {
            master: &unknown,
            ..fixture.facts()
        };
        let report = fixture
            .recheck_at(kr_limit(OrderSide::Buy, "10", "70000"), fixture.now, &facts)
            .1;
        assert_eq!(
            report.result(ValidationCheck::Instrument),
            CheckResult::Failed
        );
        assert_eq!(
            report.result(ValidationCheck::OrderPrice),
            CheckResult::Failed
        );
        assert_eq!(
            report.result(ValidationCheck::AccountMatch),
            CheckResult::Passed
        );
    }

    #[test]
    fn intent_for_another_symbol_than_the_master_fails_instrument() {
        let fixture = Fixture::kr();
        let other = master("KOSPI", "000660", Currency::Krw);
        let facts = OrderGateFacts {
            master: &other,
            ..fixture.facts()
        };
        let report = fixture
            .recheck_at(kr_limit(OrderSide::Buy, "10", "70000"), fixture.now, &facts)
            .1;
        assert_eq!(
            report.result(ValidationCheck::Instrument),
            CheckResult::Failed
        );
        assert_eq!(
            report.result(ValidationCheck::PriceObservation),
            CheckResult::Failed
        );
    }

    #[test]
    fn whole_us_market_sell_needs_the_regular_session_but_not_the_one_hour_cutoff() {
        let fixture = Fixture::us();
        let terms = OrderTerms::UsMarketSell {
            quantity: SellOrderQuantity::try_new(qty("1")).expect("정수 매도"),
        };
        let hours = |now: i64| {
            fixture
                .recheck_at(terms, at(ET, now), &fixture.facts())
                .1
                .result(ValidationCheck::MarketHours)
        };
        assert_eq!(hours(US_PRE), CheckResult::Failed);
        assert_eq!(hours(US_CUTOFF), CheckResult::Passed);
        assert_eq!(hours(1_775_072_399), CheckResult::Passed);
    }

    #[test]
    fn kr_market_buy_outside_the_regular_session_fails() {
        let fixture = Fixture::kr();
        let terms = OrderTerms::KrMarket {
            side: OrderSide::Buy,
            quantity: whole("1"),
        };
        let hours = |now: i64| {
            fixture
                .recheck_at(terms, at(KST, now), &fixture.facts())
                .1
                .result(ValidationCheck::MarketHours)
        };
        assert_eq!(hours(KR_AFTER), CheckResult::Failed);
        assert_eq!(hours(KR_REGULAR), CheckResult::Passed);
        let limit_hours = fixture
            .recheck_at(
                kr_limit(OrderSide::Buy, "1", "70000"),
                at(KST, KR_AFTER),
                &fixture.facts(),
            )
            .1
            .result(ValidationCheck::MarketHours);
        assert_eq!(limit_hours, CheckResult::Passed);
    }

    fn amount_buy(amount: &str) -> OrderTerms {
        OrderTerms::UsMarketAmountBuy {
            amount: UsdOrderAmount::try_new(money(amount, Currency::Usd)).expect("금액"),
        }
    }

    #[test]
    fn us_amount_buy_outside_the_regular_session_fails() {
        let fixture = Fixture::us();
        let report = fixture
            .recheck_at(amount_buy("100"), at(ET, US_PRE), &fixture.facts())
            .1;
        assert_eq!(
            report.result(ValidationCheck::MarketHours),
            CheckResult::Failed
        );
    }

    #[test]
    fn us_cutoff_skips_calendars_of_other_markets() {
        let fixture = Fixture::us();
        let calendars = [kr_calendar(), us_calendar_closing_at(1_775_072_400)];
        let facts = OrderGateFacts {
            calendars: &calendars,
            ..fixture.facts()
        };
        let hours = |now: i64| {
            fixture
                .recheck_at(amount_buy("100"), at(ET, now), &facts)
                .1
                .result(ValidationCheck::MarketHours)
        };
        assert_eq!(hours(US_BEFORE_CUTOFF), CheckResult::Passed);
        assert_eq!(hours(US_CUTOFF), CheckResult::Failed);
    }

    #[test]
    fn us_calendars_that_disagree_on_the_regular_close_make_the_cutoff_unknown() {
        let fixture = Fixture::us();
        let calendars = [
            us_calendar_closing_at(1_775_072_400),
            us_calendar_closing_at(1_775_076_000),
        ];
        let facts = OrderGateFacts {
            calendars: &calendars,
            ..fixture.facts()
        };
        assert_eq!(
            fixture.result(amount_buy("100"), &facts, ValidationCheck::MarketHours),
            CheckResult::Unknown
        );
    }

    #[test]
    fn regular_session_closing_within_an_hour_of_the_earliest_time_fails_closed() {
        let fixture = Fixture::us();
        let first = -62_135_582_400;
        let close = -62_135_580_600;
        let now = -62_135_581_800;
        let calendar = MarketCalendar::try_new(
            us_day(1, 1, Some((first, close)), Extended::Omitted),
            us_day(1, 2, None, Extended::Omitted),
            us_day(1, 3, None, Extended::Omitted),
        )
        .expect("첫해 달력");
        let calendars = [calendar];
        let facts = OrderGateFacts {
            calendars: &calendars,
            ..fixture.facts()
        };
        let report = fixture.recheck_at(amount_buy("100"), at(ET, now), &facts).1;
        assert_eq!(
            report.result(ValidationCheck::MarketHours),
            CheckResult::Failed
        );
    }

    #[test]
    fn buying_power_in_another_currency_or_below_zero_fails_funds() {
        let fixture = Fixture::kr();
        let terms = kr_limit(OrderSide::Buy, "10", "70000");
        for cash in [
            BuyingPower::new(money("100000000", Currency::Usd), fixture.now),
            BuyingPower::new(money("-1", Currency::Krw), fixture.now),
        ] {
            let facts = OrderGateFacts {
                buying_power: Some(cash),
                ..fixture.facts()
            };
            assert_eq!(
                fixture.result(terms, &facts, ValidationCheck::AvailableFundsOrQuantity),
                CheckResult::Failed
            );
        }
    }

    #[test]
    fn kr_notional_overflow_fails_funds_and_principles() {
        let fixture = Fixture::kr();
        let rich = BuyingPower::new(money(MAX_AMOUNT, Currency::Krw), fixture.now);
        let facts = OrderGateFacts {
            buying_power: Some(rich),
            ..fixture.facts()
        };
        let maximum = fixture.observation(MAX_AMOUNT, fixture.now);
        for terms in [
            kr_limit(OrderSide::Buy, "2", MAX_AMOUNT),
            OrderTerms::KrMarket {
                side: OrderSide::Buy,
                quantity: whole("2"),
            },
        ] {
            let report =
                recheck_intent_gate(&fixture.intent(terms), fixture.now, &maximum, &facts).1;
            assert_eq!(
                report.result(ValidationCheck::AvailableFundsOrQuantity),
                CheckResult::Failed
            );
            assert_eq!(
                report.result(ValidationCheck::Principles),
                CheckResult::Failed
            );
        }
    }

    #[test]
    fn us_limit_notional_overflow_fails_funds_and_principles() {
        let fixture = Fixture::us();
        let rich = BuyingPower::new(money(MAX_AMOUNT, Currency::Usd), fixture.now);
        let facts = OrderGateFacts {
            buying_power: Some(rich),
            ..fixture.facts()
        };
        let report = fixture
            .recheck_at(
                us_limit(OrderSide::Buy, "2", MAX_AMOUNT),
                fixture.now,
                &facts,
            )
            .1;
        assert_eq!(
            report.result(ValidationCheck::AvailableFundsOrQuantity),
            CheckResult::Failed
        );
        assert_eq!(
            report.result(ValidationCheck::Principles),
            CheckResult::Failed
        );
    }

    #[test]
    fn fee_that_overflows_the_maximum_notional_fails_funds() {
        let fixture = Fixture::kr();
        let rich = BuyingPower::new(money(MAX_AMOUNT, Currency::Krw), fixture.now);
        let fee = commission(Market::Kr, "0.01", always());
        let terms = kr_limit(OrderSide::Buy, "1", MAX_AMOUNT);
        let without_fee = OrderGateFacts {
            buying_power: Some(rich),
            ..fixture.facts()
        };
        assert_eq!(
            fixture.result(
                terms,
                &without_fee,
                ValidationCheck::AvailableFundsOrQuantity
            ),
            CheckResult::Passed
        );
        let with_fee = OrderGateFacts {
            commission_rate: Some(&fee),
            ..without_fee
        };
        assert_eq!(
            fixture.result(terms, &with_fee, ValidationCheck::AvailableFundsOrQuantity),
            CheckResult::Failed
        );
    }

    #[test]
    fn commission_of_another_market_or_period_is_not_added_to_the_exact_funds() {
        let fixture = Fixture::kr();
        let exact = BuyingPower::new(money("700000", Currency::Krw), fixture.now);
        let expired = CommissionValidity::try_new(Some(date(2026, 1)), Some(date(2026, 1)))
            .expect("지난 기간");
        let terms = kr_limit(OrderSide::Buy, "10", "70000");
        for (fee, expected) in [
            (
                commission(Market::Us, "0.01", always()),
                CheckResult::Passed,
            ),
            (commission(Market::Kr, "0.01", expired), CheckResult::Passed),
            (
                commission(Market::Kr, "0.01", always()),
                CheckResult::Failed,
            ),
        ] {
            let facts = OrderGateFacts {
                buying_power: Some(exact),
                commission_rate: Some(&fee),
                ..fixture.facts()
            };
            assert_eq!(
                fixture.result(terms, &facts, ValidationCheck::AvailableFundsOrQuantity),
                expected
            );
        }
    }

    #[test]
    fn fee_that_cannot_be_computed_exactly_fails_funds() {
        let fixture = Fixture::us();
        let fee = commission(Market::Us, "0.01", always());
        let terms = OrderTerms::UsMarketBuy {
            quantity: whole("1"),
        };
        let intent = fixture.intent(terms);
        let fine = fixture.observation("1.0000000000000000000000000001", fixture.now);
        let check = |facts: &OrderGateFacts<'_>| {
            recheck_intent_gate(&intent, fixture.now, &fine, facts)
                .1
                .result(ValidationCheck::AvailableFundsOrQuantity)
        };
        assert_eq!(check(&fixture.facts()), CheckResult::Passed);
        let with_fee = OrderGateFacts {
            commission_rate: Some(&fee),
            ..fixture.facts()
        };
        assert_eq!(check(&with_fee), CheckResult::Failed);
    }

    fn holding(fixture: &Fixture, quantity: &str) -> Holding {
        let currency = fixture.master.row().currency;
        Holding::new(
            fixture.master.order_instrument().expect("종목"),
            qty(quantity),
            AcquisitionPrice::try_new(money(fixture.quote(), currency)).expect("평균가"),
            HoldingObservation::new(Some(price(fixture.quote(), currency)), None, fixture.now),
        )
        .expect("보유")
    }

    fn sellable(fixture: &Fixture, quantity: &str) -> SellableQuantityFact {
        SellableQuantityFact::from_lookup_result(
            fixture.account.clone(),
            fixture.master.order_instrument().expect("종목"),
            qty(quantity),
            fixture.now,
        )
        .expect("매도가능")
    }

    #[test]
    fn sell_without_a_sellable_quantity_fact_is_unknown() {
        let fixture = Fixture::kr();
        assert_eq!(
            fixture.result(
                kr_limit(OrderSide::Sell, "1", "70000"),
                &fixture.facts(),
                ValidationCheck::AvailableFundsOrQuantity
            ),
            CheckResult::Unknown
        );
    }

    #[test]
    fn kr_market_sell_beyond_the_held_quantity_fails_even_when_the_broker_allows_it() {
        let fixture = Fixture::kr();
        let held = valuation(vec![holding(&fixture, "1")], "0", "0", fixture.now);
        let broker = sellable(&fixture, "5");
        let facts = OrderGateFacts {
            valuation: &held,
            sellable_quantity: Some(&broker),
            ..fixture.facts()
        };
        let sell = |quantity: &str| OrderTerms::KrMarket {
            side: OrderSide::Sell,
            quantity: whole(quantity),
        };
        assert_eq!(
            fixture.result(sell("1"), &facts, ValidationCheck::AvailableFundsOrQuantity),
            CheckResult::Passed
        );
        assert_eq!(
            fixture.result(sell("2"), &facts, ValidationCheck::AvailableFundsOrQuantity),
            CheckResult::Failed
        );
    }

    #[test]
    fn us_limit_sell_is_bounded_by_the_sellable_quantity() {
        let fixture = Fixture::us();
        let held = valuation(vec![holding(&fixture, "1.5")], "0", "0", fixture.now);
        let broker = sellable(&fixture, "1.5");
        let facts = OrderGateFacts {
            valuation: &held,
            sellable_quantity: Some(&broker),
            ..fixture.facts()
        };
        let sell = |quantity: &str| us_limit(OrderSide::Sell, quantity, "200");
        assert_eq!(
            fixture.result(sell("1"), &facts, ValidationCheck::AvailableFundsOrQuantity),
            CheckResult::Passed
        );
        assert_eq!(
            fixture.result(sell("2"), &facts, ValidationCheck::AvailableFundsOrQuantity),
            CheckResult::Failed
        );
    }

    #[test]
    fn incomplete_kr_open_order_lookup_is_unknown() {
        let fixture = Fixture::kr();
        let partial = open_orders(&fixture.account, OpenOrderCoverage::Incomplete, fixture.now);
        let facts = OrderGateFacts {
            open_orders: Some(&partial),
            ..fixture.facts()
        };
        assert_eq!(
            fixture.result(
                kr_limit(OrderSide::Buy, "10", "70000"),
                &facts,
                ValidationCheck::OppositePendingOrder
            ),
            CheckResult::Unknown
        );
    }

    #[test]
    fn us_buy_without_exchange_rates_leaves_principles_unknown() {
        let fixture = Fixture::us();
        let facts = OrderGateFacts {
            order_fx_rates: OrderFxRates::missing(),
            ..fixture.facts()
        };
        let terms = us_limit(OrderSide::Buy, "1", "200");
        assert_eq!(
            fixture.result(terms, &fixture.facts(), ValidationCheck::Principles),
            CheckResult::Passed
        );
        assert_eq!(
            fixture.result(terms, &facts, ValidationCheck::Principles),
            CheckResult::Unknown
        );
    }

    #[test]
    fn us_limit_price_is_checked_on_tick_and_against_unlimited_limits() {
        let fixture = Fixture::us();
        assert_eq!(
            fixture.recheck_at(
                us_limit(OrderSide::Buy, "1", "200.01"),
                fixture.now,
                &fixture.facts()
            ),
            (GateCheckDecision::Passed, all_passed())
        );
    }

    #[test]
    fn listing_without_a_tick_table_fails_the_limit_price() {
        let fixture = Fixture::kr();
        let other_board = master("KR_ETC", "005930", Currency::Krw);
        let facts = OrderGateFacts {
            master: &other_board,
            ..fixture.facts()
        };
        assert_eq!(
            fixture.result(
                kr_limit(OrderSide::Buy, "1", "70000"),
                &facts,
                ValidationCheck::OrderPrice
            ),
            CheckResult::Failed
        );
    }

    #[test]
    fn missing_price_limits_pass_only_us_market_orders() {
        let kr = Fixture::kr();
        let us = Fixture::us();
        let without = |fixture: &Fixture, terms: OrderTerms| {
            let facts = OrderGateFacts {
                price_limits: None,
                ..fixture.facts()
            };
            fixture.result(terms, &facts, ValidationCheck::OrderPrice)
        };
        assert_eq!(
            without(
                &us,
                OrderTerms::UsMarketBuy {
                    quantity: whole("1")
                }
            ),
            CheckResult::Passed
        );
        assert_eq!(
            without(&us, us_limit(OrderSide::Buy, "1", "200")),
            CheckResult::Unknown
        );
        assert_eq!(
            without(&kr, kr_limit(OrderSide::Buy, "1", "70000")),
            CheckResult::Unknown
        );
    }
}
