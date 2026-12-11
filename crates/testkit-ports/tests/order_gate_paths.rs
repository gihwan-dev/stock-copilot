#[cfg(test)]
mod tests {
    use application::{AccessDenial, ResponseMismatch, UnavailableCause};
    use application::{
        HttpStatus, IntentRecheckOutcome, MissingData, OrderGateError, OrderGateOutcome,
        OrderGatePolicyContext, PortError, PortErrorKind, QuoteObservation, ReadEndpoint,
        RetryDelay, SystemFailure, SystemPort, SystemPortError, ValidateOrderProposal,
    };
    use domain::{
        AccountId, AdjustmentBasis, BrokerAccountNumberInput, BrokerAccountRow, BrokerAccountRows,
        BrokerAccountTypeCode, BuyingPower, CalendarDate, CalendarYear, Candle, CandleObservation,
        CandlePeriod, CandleStatus, CandleTime, CheckResult, ClientOrderId, CommonShare, Currency,
        DayNumber, DisplayInstrumentName, EstimateContext, EstimateTask, Horizon, HoursPermission,
        InstrumentId, InvestorProfile, KnownMarket, KoreanMasterDetail, KrOrderPrice,
        LiquidationTrading, ListingStatus, MarketCalendar, MarketSession, MasterCode,
        MasterInstrument, MasterInstrumentError, MasterInstrumentFacts, MasterInstrumentRow,
        MasterSecurityType, Money, MonthNumber, Nanosecond, NumericInput, NxtTrading,
        OffsetSeconds, Ohlcv, OpenOrderCoverage, OrderFxRates, OrderIntent, OrderSide, OrderTerms,
        Policy, Portfolio, Price, PriceAdjustment, PriceLimits, PriceLimitsInput, Proposal,
        ProposalId, ProposalLifetime, ProposalPriceRange, Quantity, Quote, RiskAppetite,
        SectorAssignments, SectorCatalog, SellableQuantityFact, SessionData, SessionInformation,
        StockWarning, StockWarnings, Symbol, TimeInterval, Timestamp, TradingSuspension,
        UnixSeconds, UsOrderPrice, ValidationCheck, Volatility, WholeOrderQuantity,
        default_market_order_policy, sector_assignment_from_compositions,
    };
    use domain::{CommissionRateFact, CommissionValidity, CostRate, Market, Ratio};
    use domain::{FxPair, FxRate, FxRateKind, FxSource};
    use std::future::Future;
    use std::pin::Pin;
    use std::task::{Context, Poll, Waker};
    use testkit_ports::{
        SteppedClock,
        memory::MemoryReply,
        proposal_memory::MemoryValidationReportRepository,
        scripted::{BrokerReadCall, MarketInfoCall, ScriptedBrokerRead, ScriptedMarketInfo},
        system_fakes::MemoryAuditLog,
    };

    const NOW_SECONDS: i64 = 1_775_091_600;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Fault {
        Clean,
        Warned,
        Accounts,
        Calendar,
        Quotes,
        QuoteResult,
        NoMatchingQuote,
        NoLastPrice,
        PriceLimits,
        OpenOrders,
        BuyingPower,
        StockWarnings,
        SellableQuantity,
        OrderFxRates,
        CommissionFailed(PortError),
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum QuoteTime {
        Stamped,
        CollectedOnly,
    }

    struct Ports {
        broker: ScriptedBrokerRead,
        market: ScriptedMarketInfo,
        reports: MemoryValidationReportRepository,
        audit: MemoryAuditLog,
        clock: SteppedClock,
    }

    fn block_on<F: Future>(future: F) -> F::Output {
        let mut context = Context::from_waker(Waker::noop());
        let mut pinned = Box::pin(future);
        loop {
            match Pin::as_mut(&mut pinned).poll(&mut context) {
                Poll::Ready(value) => return value,
                Poll::Pending => std::thread::yield_now(),
            }
        }
    }

    fn at_offset(seconds: i64, offset: i32) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(offset),
        )
        .expect("시각")
    }

    fn at_kst(seconds: i64) -> Timestamp {
        at_offset(seconds, 32_400)
    }

    fn now() -> Timestamp {
        at_kst(NOW_SECONDS)
    }

    fn us_now() -> Timestamp {
        at_offset(NOW_SECONDS, -14_400)
    }

    fn money(text: &str, currency: Currency) -> Money {
        Money::parse(&NumericInput::try_new(text).expect("입력"), currency).expect("금액")
    }

    fn price(text: &str, currency: Currency) -> Price {
        Price::try_new(money(text, currency)).expect("가격")
    }

    fn whole(text: &str) -> WholeOrderQuantity {
        WholeOrderQuantity::try_new(
            Quantity::parse(&NumericInput::try_new(text).expect("입력")).expect("수량"),
        )
        .expect("정수")
    }

    fn port_error(endpoint: ReadEndpoint) -> PortError {
        PortError::new(
            endpoint,
            HttpStatus::NotFound,
            PortErrorKind::NotFound(MissingData::Order),
        )
    }

    fn date(day: u8) -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(2026),
            MonthNumber::new(4),
            DayNumber::new(day),
        )
        .expect("날짜")
    }

    fn master(
        listing: &str,
        symbol: &str,
        currency: Currency,
        krx: TradingSuspension,
    ) -> MasterInstrument {
        let korean_detail = match currency {
            Currency::Krw => Some(KoreanMasterDetail {
                liquidation: LiquidationTrading::Regular,
                krx,
                nxt: NxtTrading::Unsupported,
            }),
            Currency::Usd => None,
        };
        MasterInstrument::try_new(MasterInstrumentRow {
            listing_market: MasterCode::try_new(listing).expect("시장"),
            symbol: Symbol::try_new(symbol).expect("심볼"),
            instrument_id: InstrumentId::try_new(&format!("id-{symbol}")).expect("ID"),
            name: DisplayInstrumentName::try_new("테스트 ETF").expect("이름"),
            security_type: MasterSecurityType::from_code(MasterCode::try_new("ETF").expect("유형")),
            currency,
            listing_status: ListingStatus::Active,
            common_share: CommonShare::Common,
            korean_detail,
            observed_at: now(),
        })
        .expect("마스터")
    }

    fn named_master(
        listing: &str,
        symbol: &str,
        currency: Currency,
        krx: TradingSuspension,
        name: &str,
    ) -> MasterInstrument {
        let korean_detail = match currency {
            Currency::Krw => Some(KoreanMasterDetail {
                liquidation: LiquidationTrading::Regular,
                krx,
                nxt: NxtTrading::Unsupported,
            }),
            Currency::Usd => None,
        };
        MasterInstrument::try_new(MasterInstrumentRow {
            listing_market: MasterCode::try_new(listing).expect("시장"),
            symbol: Symbol::try_new(symbol).expect("심볼"),
            instrument_id: InstrumentId::try_new(&format!("id-{symbol}")).expect("ID"),
            name: DisplayInstrumentName::try_new(name).expect("이름"),
            security_type: MasterSecurityType::from_code(MasterCode::try_new("ETF").expect("유형")),
            currency,
            listing_status: ListingStatus::Active,
            common_share: CommonShare::Common,
            korean_detail,
            observed_at: now(),
        })
        .expect("마스터")
    }

    fn kr_master() -> MasterInstrument {
        master("KOSPI", "069500", Currency::Krw, TradingSuspension::Clear)
    }

    fn us_master() -> MasterInstrument {
        master("NASDAQ", "QQQ", Currency::Usd, TradingSuspension::Clear)
    }

    fn kr_calendar() -> MarketCalendar {
        let make_day = |day: u8, start: i64, end: i64| {
            MarketSession::try_new(
                date(day),
                SessionInformation::Kr {
                    pre_market: None,
                    regular_market: Some(
                        SessionData::try_new(
                            TimeInterval::try_new(at_kst(start), at_kst(end)).expect("구간"),
                            None,
                        )
                        .expect("세션"),
                    ),
                    after_market: None,
                },
            )
            .expect("일별")
        };
        MarketCalendar::try_new(
            make_day(1, 1_775_001_600, 1_775_025_000),
            make_day(2, 1_775_088_000, 1_775_111_400),
            make_day(3, 1_775_174_400, 1_775_197_800),
        )
        .expect("달력")
    }

    fn us_calendar() -> MarketCalendar {
        let make_day = |day: u8, start: i64, end: i64| {
            MarketSession::try_new(
                date(day),
                SessionInformation::Us {
                    day_market: Some(
                        SessionData::try_new(
                            TimeInterval::try_new(at_kst(start), at_kst(end)).expect("구간"),
                            None,
                        )
                        .expect("세션"),
                    ),
                    pre_market: None,
                    regular_market: None,
                    after_market: None,
                },
            )
            .expect("일별")
        };
        MarketCalendar::try_new(
            make_day(1, 1_775_001_600, 1_775_030_400),
            make_day(2, 1_775_088_000, 1_775_116_800),
            make_day(3, 1_775_174_400, 1_775_203_200),
        )
        .expect("달력")
    }

    fn usd_krw(text: &str, kind: FxRateKind) -> FxRate {
        FxRate::parse(
            &NumericInput::try_new(text).expect("입력"),
            FxPair::UsdKrw,
            kind,
            TimeInterval::try_new(at_kst(NOW_SECONDS - 600), at_kst(NOW_SECONDS + 600))
                .expect("유효 구간"),
            FxSource::TossOpenApi,
        )
        .expect("환율")
    }

    fn observed_order_fx_rates() -> OrderFxRates {
        OrderFxRates::from_broker_fx_result(
            usd_krw("1400", FxRateKind::Buy),
            usd_krw("1390", FxRateKind::Mid),
        )
    }

    fn us_ports(fault: Fault) -> Ports {
        ports_with(
            &us_master(),
            fault,
            QuoteTime::Stamped,
            us_calendar(),
            observed_order_fx_rates(),
        )
    }

    fn account() -> AccountId {
        AccountId::new(1001)
    }

    fn context(gate_master: &MasterInstrument) -> OrderGatePolicyContext {
        let sector_master = kr_master();
        let catalog = SectorCatalog::from_response(Vec::new(), now()).expect("카탈로그");
        let assignment =
            sector_assignment_from_compositions(&sector_master, &catalog, &[]).expect("ETF 섹터");
        let facts = MasterInstrumentFacts::try_new(vec![sector_master]).expect("목록");
        OrderGatePolicyContext {
            master: gate_master.clone(),
            market_order_policy: default_market_order_policy(Policy::new(
                InvestorProfile::default(),
            )),
            valuation: Portfolio::new(
                Vec::new(),
                BuyingPower::new(money("10000000", Currency::Krw), now()),
                BuyingPower::new(money("0", Currency::Usd), now()),
            )
            .expect("포트폴리오")
            .evaluate(None),
            assignments: SectorAssignments::try_new(vec![assignment]).expect("섹터"),
            security_facts: facts.policy_security_facts(),
        }
    }

    fn context_with(
        gate_master: &MasterInstrument,
        sector_master: MasterInstrument,
    ) -> OrderGatePolicyContext {
        let catalog = SectorCatalog::from_response(Vec::new(), now()).expect("카탈로그");
        let assignment =
            sector_assignment_from_compositions(&sector_master, &catalog, &[]).expect("ETF 섹터");
        let facts = MasterInstrumentFacts::try_new(vec![sector_master]).expect("목록");
        OrderGatePolicyContext {
            master: gate_master.clone(),
            market_order_policy: default_market_order_policy(Policy::new(
                InvestorProfile::default(),
            )),
            valuation: Portfolio::new(
                Vec::new(),
                BuyingPower::new(money("10000000", Currency::Krw), now()),
                BuyingPower::new(money("0", Currency::Usd), now()),
            )
            .expect("포트폴리오")
            .evaluate(None),
            assignments: SectorAssignments::try_new(vec![assignment]).expect("섹터"),
            security_facts: facts.policy_security_facts(),
        }
    }

    fn intent(market_master: &MasterInstrument, side: OrderSide) -> OrderIntent {
        let terms = match market_master.row().currency {
            Currency::Krw => OrderTerms::KrLimit {
                side,
                quantity: whole("10"),
                price: KrOrderPrice::try_new(price("35000", Currency::Krw)).expect("가격"),
            },
            Currency::Usd => OrderTerms::UsLimit {
                side,
                quantity: whole("1"),
                price: UsOrderPrice::try_new(price("190", Currency::Usd)).expect("가격"),
            },
        };
        OrderIntent::new(
            account(),
            market_master.order_instrument().expect("주문 종목"),
            ClientOrderId::try_new("o01-app-1").expect("키"),
            terms,
        )
        .expect("의도")
    }

    fn quote(gate_master: &MasterInstrument, fault: Fault, time: QuoteTime) -> Quote {
        let currency = gate_master.row().currency;
        let (last, stamp) = match currency {
            Currency::Krw => (price("35000", currency), now()),
            Currency::Usd => (price("190", currency), us_now()),
        };
        let last_price = (fault != Fault::NoLastPrice).then_some(last);
        let timestamp = match time {
            QuoteTime::Stamped => Some(stamp),
            QuoteTime::CollectedOnly => None,
        };
        Quote::try_new(
            gate_master.row().symbol.clone(),
            currency,
            last_price,
            timestamp,
            stamp,
        )
        .expect("시세")
    }

    fn reply<T>(
        fault: Fault,
        failing: Fault,
        endpoint: ReadEndpoint,
        value: T,
    ) -> Result<T, PortError> {
        if fault == failing {
            Err(port_error(endpoint))
        } else {
            Ok(value)
        }
    }

    fn kr_bound(currency: Currency, text: &str) -> Option<Price> {
        match currency {
            Currency::Krw => Some(price(text, currency)),
            Currency::Usd => None,
        }
    }

    fn script_market_reads(
        broker: &ScriptedBrokerRead,
        gate_master: &MasterInstrument,
        fault: Fault,
        time: QuoteTime,
    ) {
        let Ok(quote_instrument) = gate_master.quote_instrument() else {
            return;
        };
        let currency = gate_master.row().currency;
        let observations = vec![QuoteObservation {
            instrument: quote_instrument.clone(),
            result: reply(
                fault,
                Fault::QuoteResult,
                ReadEndpoint::Quotes,
                quote(gate_master, fault, time),
            ),
        }]
        .into_iter()
        .filter(|_| fault != Fault::NoMatchingQuote)
        .collect();
        broker.script_quotes().push(reply(
            fault,
            Fault::Quotes,
            ReadEndpoint::Quotes,
            observations,
        ));
        broker.script_price_limits().push(reply(
            fault,
            Fault::PriceLimits,
            ReadEndpoint::PriceLimits,
            PriceLimits::try_new(PriceLimitsInput {
                instrument: quote_instrument,
                currency,
                lower: kr_bound(currency, "25000"),
                upper: kr_bound(currency, "45000"),
                timestamp: now(),
                collected_at: now(),
            })
            .expect("가격 제한"),
        ));
    }

    fn script_instrument_reads(
        broker: &ScriptedBrokerRead,
        gate_master: &MasterInstrument,
        fault: Fault,
    ) {
        let Ok(resolved) = gate_master.order_instrument() else {
            return;
        };
        let warnings = vec![StockWarning::Overheated]
            .into_iter()
            .filter(|_| fault == Fault::Warned)
            .collect();
        broker.script_stock_warnings().push(reply(
            fault,
            Fault::StockWarnings,
            ReadEndpoint::StockWarnings,
            StockWarnings::from_lookup_result(resolved.clone(), warnings, now()),
        ));
        broker.script_sellable_quantity().push(reply(
            fault,
            Fault::SellableQuantity,
            ReadEndpoint::SellableQuantity,
            SellableQuantityFact::from_lookup_result(
                account(),
                resolved,
                Quantity::parse(&NumericInput::try_new("10").expect("입력")).expect("수량"),
                now(),
            )
            .expect("매도가능수량"),
        ));
    }

    fn script_account_reads(broker: &ScriptedBrokerRead, currency: Currency, fault: Fault) {
        broker.script_accounts().push(reply(
            fault,
            Fault::Accounts,
            ReadEndpoint::Accounts,
            BrokerAccountRows::try_new(vec![
                BrokerAccountRow::from_broker_account_result(
                    account(),
                    BrokerAccountTypeCode::new("BROKERAGE"),
                    BrokerAccountNumberInput::new("123456789012".to_owned()),
                    now(),
                )
                .expect("계좌"),
            ])
            .expect("목록"),
        ));
        broker.script_open_orders().push(reply(
            fault,
            Fault::OpenOrders,
            ReadEndpoint::OpenOrders,
            domain::BrokerOrderSet::from_open_lookup_result(
                account(),
                Vec::new(),
                OpenOrderCoverage::Complete,
                now(),
            )
            .expect("미체결"),
        ));
        broker
            .script_commission_rate()
            .push(commission_reply(fault, currency));
        broker.script_buying_power().push(reply(
            fault,
            Fault::BuyingPower,
            ReadEndpoint::BuyingPower,
            BuyingPower::new(money("10000000", currency), now()),
        ));
    }

    fn held(endpoint: ReadEndpoint) -> PortError {
        PortError::new(
            endpoint,
            HttpStatus::NotReceived,
            PortErrorKind::Unavailable {
                cause: UnavailableCause::Network,
                retry: RetryDelay::Unknown,
            },
        )
    }

    fn commission_reply(fault: Fault, currency: Currency) -> Result<CommissionRateFact, PortError> {
        match fault {
            Fault::CommissionFailed(error) => Err(error),
            Fault::Clean
            | Fault::Warned
            | Fault::Accounts
            | Fault::Calendar
            | Fault::Quotes
            | Fault::QuoteResult
            | Fault::NoMatchingQuote
            | Fault::NoLastPrice
            | Fault::PriceLimits
            | Fault::OpenOrders
            | Fault::BuyingPower
            | Fault::StockWarnings
            | Fault::SellableQuantity
            | Fault::OrderFxRates => Ok(commission_fact(currency)),
        }
    }

    fn commission_unavailable(status: HttpStatus, cause: UnavailableCause) -> PortError {
        PortError::new(
            ReadEndpoint::CommissionRate,
            status,
            PortErrorKind::Unavailable {
                cause,
                retry: RetryDelay::Unknown,
            },
        )
    }

    fn passing_commission_failures() -> [PortError; 4] {
        [
            PortError::new(
                ReadEndpoint::CommissionRate,
                HttpStatus::Success,
                PortErrorKind::InvalidResponse(ResponseMismatch::Schema),
            ),
            PortError::new(
                ReadEndpoint::CommissionRate,
                HttpStatus::Success,
                PortErrorKind::InvalidResponse(ResponseMismatch::Validation),
            ),
            port_error(ReadEndpoint::CommissionRate),
            PortError::new(
                ReadEndpoint::CommissionRate,
                HttpStatus::NotFound,
                PortErrorKind::AccessDenied(AccessDenial::AccountNotFound),
            ),
        ]
    }

    fn commission_fact(currency: Currency) -> CommissionRateFact {
        let (market, rate) = match currency {
            Currency::Krw => (Market::Kr, "0.00015"),
            Currency::Usd => (Market::Us, "0.001"),
        };
        CommissionRateFact::from_commissions_result(
            market,
            CostRate::try_new(
                Ratio::parse(&NumericInput::try_new(rate).expect("수치")).expect("비율"),
            )
            .expect("요율"),
            CommissionValidity::try_new(None, None).expect("기간"),
        )
    }

    fn ports(gate_master: &MasterInstrument, fault: Fault, time: QuoteTime) -> Ports {
        let broker = ScriptedBrokerRead::default();
        let market = ScriptedMarketInfo::default();
        script_account_reads(&broker, gate_master.row().currency, fault);
        script_market_reads(&broker, gate_master, fault, time);
        script_instrument_reads(&broker, gate_master, fault);
        market.script_calendar().push(reply(
            fault,
            Fault::Calendar,
            ReadEndpoint::Calendar,
            kr_calendar(),
        ));
        market.script_order_fx_rates().push(reply(
            fault,
            Fault::OrderFxRates,
            ReadEndpoint::OrderFxRates,
            OrderFxRates::missing(),
        ));
        let reports = MemoryValidationReportRepository::default();
        reports.script_append().push(MemoryReply::Memory);
        let audit = MemoryAuditLog::default();
        audit.script_append().push(MemoryReply::Memory);
        Ports {
            broker,
            market,
            reports,
            audit,
            clock: SteppedClock::new(now()),
        }
    }

    fn ports_with(
        gate_master: &MasterInstrument,
        fault: Fault,
        time: QuoteTime,
        calendar: MarketCalendar,
        order_fx_rates: OrderFxRates,
    ) -> Ports {
        let broker = ScriptedBrokerRead::default();
        let market = ScriptedMarketInfo::default();
        script_account_reads(&broker, gate_master.row().currency, fault);
        script_market_reads(&broker, gate_master, fault, time);
        script_instrument_reads(&broker, gate_master, fault);
        market.script_calendar().push(reply(
            fault,
            Fault::Calendar,
            ReadEndpoint::Calendar,
            calendar,
        ));
        market.script_order_fx_rates().push(reply(
            fault,
            Fault::OrderFxRates,
            ReadEndpoint::OrderFxRates,
            order_fx_rates,
        ));
        let reports = MemoryValidationReportRepository::default();
        reports.script_append().push(MemoryReply::Memory);
        let audit = MemoryAuditLog::default();
        audit.script_append().push(MemoryReply::Memory);
        Ports {
            broker,
            market,
            reports,
            audit,
            clock: SteppedClock::new(now()),
        }
    }

    fn recheck(
        ports: &Ports,
        order: &OrderIntent,
        gate_master: &MasterInstrument,
    ) -> Result<IntentRecheckOutcome, OrderGateError> {
        let use_case = ValidateOrderProposal::new(
            &ports.broker,
            &ports.market,
            &ports.reports,
            &ports.audit,
            &ports.clock,
        );
        block_on(use_case.recheck_intent(order, &context(gate_master)))
    }

    fn us_recheck(ports: &Ports) -> Result<IntentRecheckOutcome, OrderGateError> {
        let gate_master = us_master();
        let use_case = ValidateOrderProposal::new(
            &ports.broker,
            &ports.market,
            &ports.reports,
            &ports.audit,
            &ports.clock,
        );
        block_on(use_case.recheck_intent(
            &intent(&gate_master, OrderSide::Buy),
            &context_with(&gate_master, us_master()),
        ))
    }

    fn volatility(gate_master: &MasterInstrument) -> Volatility {
        let midnight_kst = 1_775_055_600_i64;
        let adjustment = PriceAdjustment::Adjusted(AdjustmentBasis::new(now()));
        let volume =
            Quantity::parse(&NumericInput::try_new("1000").expect("입력")).expect("거래량");
        let candles: Vec<Candle> = (0_i64..=60_i64)
            .map(|index| {
                let offset_days = 60_i64.saturating_sub(index);
                let stamp = at_kst(midnight_kst.saturating_sub(offset_days.saturating_mul(86_400)));
                let close = if index.rem_euclid(2) == 0 {
                    price("34500", Currency::Krw)
                } else {
                    price("35500", Currency::Krw)
                };
                let values = Ohlcv::try_new(close, close, close, close, volume).expect("봉 값");
                Candle::try_new(
                    gate_master.row().instrument_id.clone(),
                    CandleTime::try_new(stamp, CandlePeriod::Daily).expect("일봉 시각"),
                    adjustment,
                    values,
                    CandleObservation::new(now(), CandleStatus::Finalized),
                )
                .expect("일봉")
            })
            .collect();
        Volatility::calculate(&candles).expect("변동성")
    }

    fn draft(gate_master: &MasterInstrument) -> Proposal<domain::Draft> {
        let observation = gate_master
            .price_observation(price("35000", Currency::Krw), now())
            .expect("관측");
        let task = EstimateTask::create(
            EstimateContext::new(observation.clone(), now()),
            volatility(gate_master),
            Horizon::default(),
            HoursPermission::default(),
            RiskAppetite::Neutral,
        )
        .expect("추정 과제");
        let order = intent(gate_master, OrderSide::Buy);
        let id = ProposalId::new(order.client_order_id().clone());
        let range =
            ProposalPriceRange::from_estimate_task(task.range_facts(), observation).expect("범위");
        Proposal::new(id, order, now(), range, ProposalLifetime::default()).expect("초안")
    }

    fn execute(
        ports: &Ports,
        gate_master: &MasterInstrument,
    ) -> Result<OrderGateOutcome, OrderGateError> {
        let use_case = ValidateOrderProposal::new(
            &ports.broker,
            &ports.market,
            &ports.reports,
            &ports.audit,
            &ports.clock,
        );
        block_on(use_case.execute(draft(gate_master), &context(gate_master)))
    }

    fn kr_buy_calls(gate_master: &MasterInstrument) -> Vec<BrokerReadCall> {
        let quote_instrument = gate_master.quote_instrument().expect("시세 종목");
        let resolved = gate_master.order_instrument().expect("주문 종목");
        vec![
            BrokerReadCall::Accounts(),
            BrokerReadCall::Quotes(vec![quote_instrument.clone()]),
            BrokerReadCall::PriceLimits(quote_instrument),
            BrokerReadCall::OpenOrders(account()),
            BrokerReadCall::CommissionRate(account(), KnownMarket::Kr),
            BrokerReadCall::BuyingPower(account(), Currency::Krw),
            BrokerReadCall::StockWarnings(resolved),
        ]
    }

    #[test]
    fn recheck_of_a_clean_kr_buy_passes_with_the_fresh_quote() {
        let gate_master = kr_master();
        let ports = ports(&gate_master, Fault::Clean, QuoteTime::Stamped);
        let outcome =
            recheck(&ports, &intent(&gate_master, OrderSide::Buy), &gate_master).expect("재검사");
        let IntentRecheckOutcome::Passed {
            checked_at,
            observation,
        } = outcome
        else {
            panic!("깨끗한 국내 매수 재검사는 통과해야 한다: {outcome:?}");
        };
        assert_eq!(checked_at, now());
        assert_eq!(observation.price(), price("35000", Currency::Krw));
        assert_eq!(observation.observed_at(), now());
        assert_eq!(ports.broker.calls(), kr_buy_calls(&gate_master));
        assert_eq!(
            ports.market.calls(),
            vec![MarketInfoCall::Calendar(KnownMarket::Kr)]
        );
    }

    #[test]
    fn recheck_returns_the_gate_report_when_a_check_fails() {
        let gate_master = kr_master();
        let ports = ports(&gate_master, Fault::Warned, QuoteTime::Stamped);
        let outcome =
            recheck(&ports, &intent(&gate_master, OrderSide::Buy), &gate_master).expect("재검사");
        let IntentRecheckOutcome::Rejected { report } = outcome else {
            panic!("투자 유의 종목 재검사는 거부되어야 한다: {outcome:?}");
        };
        assert_eq!(
            report.result(ValidationCheck::BuyWarnings),
            CheckResult::Failed
        );
        assert_eq!(
            report.result(ValidationCheck::AccountMatch),
            CheckResult::Passed
        );
    }

    #[test]
    fn quote_without_an_exchange_time_is_observed_at_its_collection_time() {
        let gate_master = kr_master();
        let ports = ports(&gate_master, Fault::Clean, QuoteTime::CollectedOnly);
        let outcome =
            recheck(&ports, &intent(&gate_master, OrderSide::Buy), &gate_master).expect("재검사");
        let IntentRecheckOutcome::Passed { observation, .. } = outcome else {
            panic!("수집 시각만 있는 시세도 통과해야 한다: {outcome:?}");
        };
        assert_eq!(observation.observed_at(), now());
    }

    #[test]
    fn kr_sell_reads_the_sellable_quantity_instead_of_buying_power_and_warnings() {
        let gate_master = kr_master();
        let ports = ports(&gate_master, Fault::Clean, QuoteTime::Stamped);
        let outcome =
            recheck(&ports, &intent(&gate_master, OrderSide::Sell), &gate_master).expect("재검사");
        let IntentRecheckOutcome::Rejected { report } = outcome else {
            panic!("보유가 없는 국내 매도는 거부되어야 한다: {outcome:?}");
        };
        assert_eq!(
            report.result(ValidationCheck::AvailableFundsOrQuantity),
            CheckResult::Failed
        );
        assert_eq!(
            report.result(ValidationCheck::BuyWarnings),
            CheckResult::Passed
        );
        let quote_instrument = gate_master.quote_instrument().expect("시세 종목");
        let resolved = gate_master.order_instrument().expect("주문 종목");
        assert_eq!(
            ports.broker.calls(),
            vec![
                BrokerReadCall::Accounts(),
                BrokerReadCall::Quotes(vec![quote_instrument.clone()]),
                BrokerReadCall::PriceLimits(quote_instrument),
                BrokerReadCall::OpenOrders(account()),
                BrokerReadCall::CommissionRate(account(), KnownMarket::Kr),
                BrokerReadCall::SellableQuantity(account(), resolved),
            ]
        );
    }

    #[test]
    fn us_buy_reads_dollar_buying_power_and_order_rates_without_open_orders() {
        let gate_master = us_master();
        for fault in [Fault::Clean, Fault::OrderFxRates] {
            let ports = ports(&gate_master, fault, QuoteTime::Stamped);
            let outcome = recheck(&ports, &intent(&gate_master, OrderSide::Buy), &gate_master);
            assert!(
                outcome.is_ok(),
                "{fault:?}: 환율 조회 실패는 환율 없음으로 본다"
            );
            let quote_instrument = gate_master.quote_instrument().expect("시세 종목");
            let resolved = gate_master.order_instrument().expect("주문 종목");
            assert_eq!(
                ports.broker.calls(),
                vec![
                    BrokerReadCall::Accounts(),
                    BrokerReadCall::Quotes(vec![quote_instrument.clone()]),
                    BrokerReadCall::PriceLimits(quote_instrument),
                    BrokerReadCall::CommissionRate(account(), KnownMarket::Us),
                    BrokerReadCall::BuyingPower(account(), Currency::Usd),
                    BrokerReadCall::StockWarnings(resolved),
                ],
                "{fault:?}"
            );
            assert_eq!(
                ports.market.calls(),
                vec![
                    MarketInfoCall::Calendar(KnownMarket::Us),
                    MarketInfoCall::OrderFxRates(),
                ],
                "{fault:?}"
            );
        }
    }

    #[test]
    fn a_failing_read_stops_the_gate_with_that_error() {
        let gate_master = kr_master();
        let cases = [
            (
                Fault::Accounts,
                OrderGateError::Broker(port_error(ReadEndpoint::Accounts)),
                1,
            ),
            (
                Fault::Calendar,
                OrderGateError::Broker(port_error(ReadEndpoint::Calendar)),
                1,
            ),
            (
                Fault::Quotes,
                OrderGateError::Broker(port_error(ReadEndpoint::Quotes)),
                2,
            ),
            (
                Fault::QuoteResult,
                OrderGateError::Broker(port_error(ReadEndpoint::Quotes)),
                2,
            ),
            (Fault::NoMatchingQuote, OrderGateError::MissingQuote, 2),
            (Fault::NoLastPrice, OrderGateError::MissingQuote, 2),
            (
                Fault::PriceLimits,
                OrderGateError::Broker(port_error(ReadEndpoint::PriceLimits)),
                3,
            ),
            (
                Fault::OpenOrders,
                OrderGateError::Broker(port_error(ReadEndpoint::OpenOrders)),
                4,
            ),
            (
                Fault::BuyingPower,
                OrderGateError::Broker(port_error(ReadEndpoint::BuyingPower)),
                6,
            ),
            (
                Fault::StockWarnings,
                OrderGateError::Broker(port_error(ReadEndpoint::StockWarnings)),
                7,
            ),
        ];
        let full = kr_buy_calls(&gate_master);
        for (fault, expected, reads) in cases {
            let ports = ports(&gate_master, fault, QuoteTime::Stamped);
            assert_eq!(
                recheck(&ports, &intent(&gate_master, OrderSide::Buy), &gate_master),
                Err(expected),
                "{fault:?}"
            );
            assert_eq!(ports.broker.calls(), full[..reads].to_vec(), "{fault:?}");
        }
    }

    #[test]
    fn a_failing_sellable_quantity_read_stops_a_sell_recheck() {
        let gate_master = kr_master();
        let ports = ports(&gate_master, Fault::SellableQuantity, QuoteTime::Stamped);
        assert_eq!(
            recheck(&ports, &intent(&gate_master, OrderSide::Sell), &gate_master),
            Err(OrderGateError::Broker(port_error(
                ReadEndpoint::SellableQuantity
            )))
        );
    }

    #[test]
    fn a_gate_master_outside_known_markets_or_suspended_stops_before_or_at_the_quote() {
        let order = intent(&kr_master(), OrderSide::Buy);
        let unknown = master("OTC", "ZZZZ", Currency::Usd, TradingSuspension::Clear);
        let ports_unknown = ports(&unknown, Fault::Clean, QuoteTime::Stamped);
        assert_eq!(
            recheck(&ports_unknown, &order, &unknown),
            Err(OrderGateError::Master(MasterInstrumentError::UnknownMarket))
        );
        assert_eq!(ports_unknown.broker.calls(), Vec::new());
        let suspended = master(
            "KOSPI",
            "069500",
            Currency::Krw,
            TradingSuspension::Suspended,
        );
        let ports_suspended = ports(&suspended, Fault::Clean, QuoteTime::Stamped);
        assert_eq!(
            recheck(&ports_suspended, &order, &suspended),
            Err(OrderGateError::InvalidObservation)
        );
    }

    #[test]
    fn validation_returns_read_and_storage_errors_instead_of_an_outcome() {
        let gate_master = kr_master();
        let failing_read = ports(&gate_master, Fault::Accounts, QuoteTime::Stamped);
        assert_eq!(
            execute(&failing_read, &gate_master).expect_err("계좌 조회 실패"),
            OrderGateError::Broker(port_error(ReadEndpoint::Accounts))
        );
        assert_eq!(failing_read.audit.entries().len(), 0);
        let failing_store = ports(&gate_master, Fault::Clean, QuoteTime::Stamped);
        let store_error = SystemPortError::new(
            SystemPort::Repository,
            SystemFailure::Unavailable(RetryDelay::Unknown),
        );
        let reports = MemoryValidationReportRepository::default();
        reports
            .script_append()
            .push(MemoryReply::Return(Err(store_error)));
        let use_case = ValidateOrderProposal::new(
            &failing_store.broker,
            &failing_store.market,
            &reports,
            &failing_store.audit,
            &failing_store.clock,
        );
        assert_eq!(
            block_on(use_case.execute(draft(&gate_master), &context(&gate_master)))
                .expect_err("보고서 저장 실패"),
            OrderGateError::Storage(store_error)
        );
        assert_eq!(failing_store.audit.entries().len(), 0);
    }

    #[test]
    fn us_buy_recheck_in_the_day_session_with_order_rates_passes_with_the_dollar_quote() {
        let gate_master = us_master();
        let ports = us_ports(Fault::Clean);
        let outcome = us_recheck(&ports).expect("재검사");
        let IntentRecheckOutcome::Passed {
            checked_at,
            observation,
        } = outcome
        else {
            panic!("미국 주간 거래 중 환율이 오는 미국 매수 재검사는 통과해야 한다: {outcome:?}");
        };
        assert_eq!(checked_at, now());
        assert_eq!(
            observation.instrument(),
            &gate_master.order_instrument().expect("주문 종목")
        );
        assert_eq!(observation.price(), price("190", Currency::Usd));
        assert_eq!(observation.observed_at(), us_now());
        assert_eq!(
            ports.market.calls(),
            vec![
                MarketInfoCall::Calendar(KnownMarket::Us),
                MarketInfoCall::OrderFxRates(),
            ]
        );
    }

    #[test]
    fn us_buy_recheck_in_the_day_session_without_order_rates_rejects_on_unknown_principles() {
        let ports = us_ports(Fault::OrderFxRates);
        let outcome = us_recheck(&ports).expect("재검사");
        let IntentRecheckOutcome::Rejected { report } = outcome else {
            panic!(
                "환율 조회가 실패한 미국 매수 재검사는 원칙을 몰라 거부되어야 한다: {outcome:?}"
            );
        };
        let expected = [
            (ValidationCheck::Instrument, CheckResult::Passed),
            (ValidationCheck::MarketHours, CheckResult::Passed),
            (
                ValidationCheck::AvailableFundsOrQuantity,
                CheckResult::Passed,
            ),
            (ValidationCheck::OppositePendingOrder, CheckResult::Passed),
            (ValidationCheck::BuyWarnings, CheckResult::Passed),
            (ValidationCheck::Principles, CheckResult::Unknown),
            (ValidationCheck::OrderPrice, CheckResult::Passed),
            (ValidationCheck::MarketOrderPermission, CheckResult::Passed),
            (ValidationCheck::AccountMatch, CheckResult::Passed),
            (ValidationCheck::PriceObservation, CheckResult::Passed),
            (ValidationCheck::Expiry, CheckResult::Passed),
            (ValidationCheck::PriceRange, CheckResult::Passed),
        ];
        for (check, result) in expected {
            assert_eq!(report.result(check), result, "{check:?}");
        }
    }

    #[test]
    fn passed_validation_names_the_instrument_from_the_gate_master() {
        let gate_master = named_master(
            "KOSPI",
            "069500",
            Currency::Krw,
            TradingSuspension::Clear,
            "게이트 종목",
        );
        let ports = ports(&gate_master, Fault::Clean, QuoteTime::Stamped);
        let outcome = execute(&ports, &gate_master).expect("검증");
        let OrderGateOutcome::Passed { collected, .. } = outcome else {
            panic!("깨끗한 국내 매수 검증은 통과해야 한다: {outcome:?}");
        };
        assert_eq!(
            collected.instrument_name,
            gate_master
                .name_fact_for(OrderSide::Buy)
                .expect("종목 이름")
        );
        assert_ne!(
            collected.instrument_name,
            kr_master()
                .name_fact_for(OrderSide::Buy)
                .expect("섹터 종목 이름")
        );
        assert_eq!(collected.observation.price(), price("35000", Currency::Krw));
        assert_eq!(collected.validated_at, now());
    }

    #[test]
    fn a_failing_commission_read_stops_the_gate_instead_of_checking_without_fees() {
        let gate_master = kr_master();
        let full = kr_buy_calls(&gate_master);
        for expected in [
            held(ReadEndpoint::CommissionRate),
            commission_unavailable(HttpStatus::RateLimited, UnavailableCause::RateLimited),
            commission_unavailable(HttpStatus::ServerError, UnavailableCause::ServerError),
            commission_unavailable(HttpStatus::ServerError, UnavailableCause::Maintenance),
            commission_unavailable(HttpStatus::Unauthorized, UnavailableCause::ExpiredToken),
        ] {
            let ports = ports(
                &gate_master,
                Fault::CommissionFailed(expected),
                QuoteTime::Stamped,
            );
            assert_eq!(
                recheck(&ports, &intent(&gate_master, OrderSide::Buy), &gate_master),
                Err(OrderGateError::Broker(expected)),
                "{expected:?}"
            );
            assert_eq!(ports.broker.calls(), full[..5].to_vec(), "{expected:?}");
        }
    }

    #[test]
    fn a_failing_commission_read_stops_a_sell_recheck_before_the_sellable_quantity() {
        let gate_master = kr_master();
        let ports = ports(
            &gate_master,
            Fault::CommissionFailed(held(ReadEndpoint::CommissionRate)),
            QuoteTime::Stamped,
        );
        assert_eq!(
            recheck(&ports, &intent(&gate_master, OrderSide::Sell), &gate_master),
            Err(OrderGateError::Broker(held(ReadEndpoint::CommissionRate)))
        );
        assert_eq!(
            ports.broker.calls(),
            kr_buy_calls(&gate_master)[..5].to_vec()
        );
    }

    fn us_large_buy_recheck(fault: Fault) -> IntentRecheckOutcome {
        let gate_master = us_master();
        let order = OrderIntent::new(
            account(),
            gate_master.order_instrument().expect("주문 종목"),
            ClientOrderId::try_new("o01-app-1").expect("키"),
            OrderTerms::UsLimit {
                side: OrderSide::Buy,
                quantity: whole("52600"),
                price: UsOrderPrice::try_new(price("190", Currency::Usd)).expect("가격"),
            },
        )
        .expect("의도");
        let ports = us_ports(fault);
        let use_case = ValidateOrderProposal::new(
            &ports.broker,
            &ports.market,
            &ports.reports,
            &ports.audit,
            &ports.clock,
        );
        block_on(use_case.recheck_intent(&order, &context_with(&gate_master, us_master())))
            .expect("재검사")
    }

    #[test]
    fn a_us_buy_counts_the_us_commission_against_the_dollar_buying_power() {
        let outcome = us_large_buy_recheck(Fault::Clean);
        let IntentRecheckOutcome::Rejected { report } = outcome else {
            panic!(
                "주문 금액 9,994,000달러에 수수료를 더하면 매수 가능 금액 10,000,000달러를 넘는다: {outcome:?}"
            );
        };
        assert_eq!(
            report.result(ValidationCheck::AvailableFundsOrQuantity),
            CheckResult::Failed
        );
    }

    #[test]
    fn a_lasting_commission_failure_checks_the_buy_without_fees_as_before() {
        let gate_master = kr_master();
        let clean = execute(
            &ports(&gate_master, Fault::Clean, QuoteTime::Stamped),
            &gate_master,
        )
        .expect("검증");
        let OrderGateOutcome::Passed {
            report: clean_report,
            ..
        } = clean
        else {
            panic!("깨끗한 국내 매수 검증은 통과해야 한다: {clean:?}");
        };
        for failure in passing_commission_failures() {
            let ports = ports(
                &gate_master,
                Fault::CommissionFailed(failure),
                QuoteTime::Stamped,
            );
            let outcome = execute(&ports, &gate_master).expect("검증");
            let OrderGateOutcome::Passed {
                report, collected, ..
            } = outcome
            else {
                panic!("{failure:?}: 수수료를 모르는 국내 매수는 예전처럼 통과한다: {outcome:?}");
            };
            assert_eq!(report, clean_report, "{failure:?}");
            assert_eq!(collected.commission_rate, None, "{failure:?}");
            assert_eq!(
                ports.broker.calls(),
                kr_buy_calls(&gate_master),
                "{failure:?}"
            );
        }
    }

    #[test]
    fn a_lasting_commission_failure_leaves_the_us_buy_total_without_fees() {
        for failure in passing_commission_failures() {
            let outcome = us_large_buy_recheck(Fault::CommissionFailed(failure));
            let IntentRecheckOutcome::Rejected { report } = outcome else {
                panic!("{failure:?}: 원칙 비중 초과로 거부되어야 한다: {outcome:?}");
            };
            assert_eq!(
                report.result(ValidationCheck::AvailableFundsOrQuantity),
                CheckResult::Passed,
                "{failure:?}: 수수료를 모르면 9,994,000달러만 매수 가능 금액과 비교한다"
            );
        }
    }
}
