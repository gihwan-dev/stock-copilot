#[cfg(test)]
mod tests {
    use application::OrderConfirmation;
    use domain::{
        AccountDisplayFact, AccountId, AdjustmentBasis, BrokerAccountNumberInput, BrokerAccountRow,
        BrokerAccountRows, BrokerAccountTypeCode, BrokerOrderId, BrokerOrderSet, BuyingPower,
        CalendarDate, CalendarYear, Candle, CandleObservation, CandlePeriod, CandleStatus,
        CandleTime, ClientOrderId, CommonShare, Currency, DayNumber, DisplayInstrumentName,
        EstimateContext, EstimateTask, EstimatedOrderFee, Horizon, HoursPermission, InstrumentId,
        InvestorProfile, KoreanMasterDetail, KrOrderPrice, LargeOrderConfirmation,
        LiquidationTrading, ListingStatus, MarketCalendar, MarketOrderPolicy, MarketSession,
        MasterCode, MasterInstrument, MasterInstrumentFacts, MasterInstrumentRow,
        MasterSecurityType, Money, MonthNumber, Nanosecond, NumericInput, NxtTrading,
        OffsetSeconds, Ohlcv, OpenOrderCoverage, OrderFxRates, OrderGateFacts, OrderIntent,
        OrderSide, OrderTerms, PendingOrderConfirmation, Policy, PolicySecurityFacts, Portfolio,
        PortfolioValuation, Price, PriceAdjustment, PriceLimits, PriceLimitsInput,
        PriceObservation, Proposal, ProposalId, ProposalLifetime, ProposalPriceRange, Quantity,
        RiskAppetite, SectorAssignments, SectorCatalog, SessionData, SessionInformation,
        StockWarnings, Symbol, TimeInterval, Timestamp, TradingSuspension, UnixSeconds, Volatility,
        WholeOrderQuantity, default_market_order_policy, sector_assignment_from_compositions,
        validate_proposal,
    };
    use order_execution::{
        ApprovalSignatureSlot, ApproveAndSubmitOutcome, ApprovedOrder, BrokerTrade, OrderOutcome,
        OrderRejectionReason, OrderUnknownCause, PostApprovalGate, PostConfirmationRecheck,
        RetryEligibility, RetryUnknownOutcome, UnknownOrderOutcome, UnknownOrderRetry,
        UserApproval, approve_and_submit, retry_unknown_order,
    };
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::RwLock;
    use std::task::{Context, Poll, Waker};
    use testkit_ports::{RecordedOrderSummary, ScriptedPresence};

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

    fn at_kst(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(32_400),
        )
        .expect("시각")
    }

    fn money(text: &str, currency: Currency) -> Money {
        Money::parse(&NumericInput::try_new(text).expect("입력"), currency).expect("금액")
    }

    fn price(text: &str, currency: Currency) -> Price {
        Price::try_new(money(text, currency)).expect("가격")
    }

    fn date(day: u8) -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(2026),
            MonthNumber::new(4),
            DayNumber::new(day),
        )
        .expect("날짜")
    }

    fn kr_etf_master(now: Timestamp) -> MasterInstrument {
        MasterInstrument::try_new(MasterInstrumentRow {
            listing_market: MasterCode::try_new("KOSPI").expect("시장"),
            symbol: Symbol::try_new("069500").expect("심볼"),
            instrument_id: InstrumentId::try_new("kr-069500").expect("ID"),
            name: DisplayInstrumentName::try_new("테스트 ETF").expect("이름"),
            security_type: MasterSecurityType::from_code(MasterCode::try_new("ETF").expect("유형")),
            currency: Currency::Krw,
            listing_status: ListingStatus::Active,
            common_share: CommonShare::Common,
            korean_detail: Some(KoreanMasterDetail {
                liquidation: LiquidationTrading::Regular,
                krx: TradingSuspension::Clear,
                nxt: NxtTrading::Unsupported,
            }),
            observed_at: now,
        })
        .expect("마스터")
    }

    fn kr_calendar() -> MarketCalendar {
        let day = |number: u8, start: i64, end: i64| {
            MarketSession::try_new(
                date(number),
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
            day(1, 1_775_001_600, 1_775_025_000),
            day(2, 1_775_088_000, 1_775_111_400),
            day(3, 1_775_174_400, 1_775_197_800),
        )
        .expect("달력")
    }

    fn build_volatility(master: &MasterInstrument, now: Timestamp) -> Volatility {
        let midnight_kst = 1_775_055_600_i64;
        let adjustment = PriceAdjustment::Adjusted(AdjustmentBasis::new(now));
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
                let values = Ohlcv::try_new(close, close, close, close, volume).expect("봉");
                Candle::try_new(
                    master.row().instrument_id.clone(),
                    CandleTime::try_new(stamp, CandlePeriod::Daily).expect("일봉 시각"),
                    adjustment,
                    values,
                    CandleObservation::new(now, CandleStatus::Finalized),
                )
                .expect("일봉")
            })
            .collect();
        Volatility::calculate(&candles).expect("변동성")
    }

    fn build_draft(
        master: &MasterInstrument,
        account: AccountId,
        now: Timestamp,
        order_key: &str,
    ) -> (Proposal<domain::Draft>, PriceObservation) {
        let resolved = master.order_instrument().expect("종목");
        let obs = master
            .price_observation(price("35000", Currency::Krw), now)
            .expect("관측");
        let task = EstimateTask::create(
            EstimateContext::new(obs.clone(), now),
            build_volatility(master, now),
            Horizon::default(),
            HoursPermission::default(),
            RiskAppetite::Neutral,
        )
        .expect("과제");
        let id = ProposalId::new(ClientOrderId::try_new(order_key).expect("키"));
        let intent = OrderIntent::new(
            account,
            resolved,
            id.as_client_order_id().clone(),
            OrderTerms::KrLimit {
                side: OrderSide::Buy,
                quantity: WholeOrderQuantity::try_new(
                    Quantity::parse(&NumericInput::try_new("10").expect("입력")).expect("수량"),
                )
                .expect("정수"),
                price: KrOrderPrice::try_new(price("35000", Currency::Krw)).expect("지정가"),
            },
        )
        .expect("의도");
        let range =
            ProposalPriceRange::from_estimate_task(task.range_facts(), obs.clone()).expect("범위");
        let draft =
            Proposal::new(id, intent, now, range, ProposalLifetime::default()).expect("초안");
        (draft, obs)
    }

    struct GateEnv {
        display_fact: AccountDisplayFact,
        accounts: BrokerAccountRows,
        calendars: Vec<MarketCalendar>,
        policy: MarketOrderPolicy,
        valuation: PortfolioValuation,
        assignments: SectorAssignments,
        security_facts: PolicySecurityFacts,
        open_orders: BrokerOrderSet,
        warnings: StockWarnings,
        limits: PriceLimits,
    }

    impl GateEnv {
        fn new(master: &MasterInstrument, account: &AccountId, now: Timestamp) -> Self {
            let resolved = master.order_instrument().expect("종목");
            let row = BrokerAccountRow::from_broker_account_result(
                account.clone(),
                BrokerAccountTypeCode::new("BROKERAGE"),
                BrokerAccountNumberInput::new("123456789012".to_owned()),
                now,
            )
            .expect("계좌");
            let display_fact = row.display_fact();
            let accounts = BrokerAccountRows::try_new(vec![row]).expect("계좌 목록");
            let valuation = Portfolio::new(
                Vec::new(),
                BuyingPower::new(money("10000000", Currency::Krw), now),
                BuyingPower::new(money("0", Currency::Usd), now),
            )
            .expect("포트폴리오")
            .evaluate(None);
            let facts_list = MasterInstrumentFacts::try_new(vec![master.clone()]).expect("목록");
            let catalog = SectorCatalog::from_response(Vec::new(), now).expect("카탈로그");
            let assignment =
                sector_assignment_from_compositions(master, &catalog, &[]).expect("섹터");
            let assignments = SectorAssignments::try_new(vec![assignment]).expect("섹터 목록");
            let open_orders = BrokerOrderSet::from_open_lookup_result(
                account.clone(),
                Vec::new(),
                OpenOrderCoverage::Complete,
                now,
            )
            .expect("미체결");
            let limits = PriceLimits::try_new(PriceLimitsInput {
                instrument: master.quote_instrument().expect("시세 종목"),
                currency: Currency::Krw,
                lower: Some(price("25000", Currency::Krw)),
                upper: Some(price("45000", Currency::Krw)),
                timestamp: now,
                collected_at: now,
            })
            .expect("제한");
            Self {
                display_fact,
                accounts,
                calendars: vec![kr_calendar()],
                policy: default_market_order_policy(Policy::new(InvestorProfile::default())),
                valuation,
                assignments,
                security_facts: facts_list.policy_security_facts(),
                open_orders,
                warnings: StockWarnings::from_lookup_result(resolved, Vec::new(), now),
                limits,
            }
        }
    }

    fn build_pending(
        now: Timestamp,
        order_key: &str,
    ) -> (MasterInstrument, PendingOrderConfirmation) {
        let master = kr_etf_master(now);
        let account = AccountId::new(1001);
        let (draft, obs) = build_draft(&master, account.clone(), now, order_key);
        let env = GateEnv::new(&master, &account, now);
        let gate_facts = OrderGateFacts {
            master: &master,
            accounts: &env.accounts,
            calendars: &env.calendars,
            market_order_policy: &env.policy,
            valuation: &env.valuation,
            assignments: &env.assignments,
            security_facts: &env.security_facts,
            buying_power: Some(BuyingPower::new(money("10000000", Currency::Krw), now)),
            sellable_quantity: None,
            open_orders: Some(&env.open_orders),
            stock_warnings: Some(&env.warnings),
            price_limits: Some(&env.limits),
            commission_rate: None,
            order_fx_rates: OrderFxRates::missing(),
        };
        let token = validate_proposal(draft, now, obs.clone(), &gate_facts)
            .expect("검증 통과")
            .into_execution(now, obs)
            .expect("토큰");
        let pending = PendingOrderConfirmation::from_execution(
            token,
            master.name_fact().expect("이름 사실"),
            env.display_fact,
            EstimatedOrderFee::Unknown,
            OrderFxRates::missing(),
        )
        .expect("요약");
        (master, pending)
    }

    const VALIDATED: i64 = 1_775_091_600;
    const RECHECKED: i64 = 1_775_091_601;
    const COMMITTED: i64 = 1_775_091_602;
    const LAST_ALLOWED_UTC: i64 = 253_402_300_500;

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ApprovalView {
        id: ProposalId,
        intent: OrderIntent,
        summary: RecordedOrderSummary,
        validated_at: Timestamp,
        checked_at: Timestamp,
        expires_at: Timestamp,
        validation_observation: PriceObservation,
        execution_observation: PriceObservation,
        large: LargeOrderConfirmation,
        signature: ApprovalSignatureSlot,
        debug: String,
    }

    fn approval_view(approval: &UserApproval) -> ApprovalView {
        ApprovalView {
            id: approval.id().clone(),
            intent: approval.intent().clone(),
            summary: RecordedOrderSummary::from_summary(approval.summary()),
            validated_at: approval.validated_at(),
            checked_at: approval.checked_at(),
            expires_at: approval.expires_at(),
            validation_observation: approval.validation_observation().clone(),
            execution_observation: approval.execution_observation().clone(),
            large: approval.large_order_confirmation(),
            signature: approval.signature(),
            debug: format!("{approval:?}"),
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct OrderView {
        proposal_id: ProposalId,
        client_order_id: ClientOrderId,
        intent: OrderIntent,
        summary: RecordedOrderSummary,
        checked_at: Timestamp,
        large: LargeOrderConfirmation,
        signature: ApprovalSignatureSlot,
        debug: String,
    }

    fn order_view(order: &ApprovedOrder) -> OrderView {
        OrderView {
            proposal_id: order.proposal_id().clone(),
            client_order_id: order.client_order_id().clone(),
            intent: order.intent().clone(),
            summary: RecordedOrderSummary::from_summary(order.summary()),
            checked_at: order.checked_at(),
            large: order.large_order_confirmation(),
            signature: order.signature(),
            debug: format!("{order:?}"),
        }
    }

    fn read_all<T: Clone>(lock: &RwLock<Vec<T>>) -> Vec<T> {
        match lock.read() {
            Ok(guard) => guard.clone(),
            Err(poison) => poison.into_inner().clone(),
        }
    }

    fn push<T>(lock: &RwLock<Vec<T>>, value: T) {
        match lock.write() {
            Ok(mut guard) => guard.push(value),
            Err(poison) => poison.into_inner().push(value),
        }
    }

    struct ObservingGate {
        recheck: PostConfirmationRecheck,
        commit_at: Timestamp,
        verified: RwLock<Vec<ApprovalView>>,
        committed: RwLock<Vec<ApprovalView>>,
    }

    impl ObservingGate {
        fn new(master: &MasterInstrument, commit_at: Timestamp) -> Self {
            Self {
                recheck: PostConfirmationRecheck {
                    now: at_kst(RECHECKED),
                    observation: observation(master, "35100", RECHECKED),
                },
                commit_at,
                verified: RwLock::new(Vec::new()),
                committed: RwLock::new(Vec::new()),
            }
        }
    }

    impl PostApprovalGate for ObservingGate {
        type Error = std::convert::Infallible;

        fn verify_after_presence(
            &self,
            approval: &UserApproval,
        ) -> impl Future<Output = Result<PostConfirmationRecheck, Self::Error>> + Send {
            push(&self.verified, approval_view(approval));
            std::future::ready(Ok(self.recheck.clone()))
        }

        fn commit_before_submit(
            &self,
            approval: &UserApproval,
        ) -> impl Future<Output = Result<Timestamp, Self::Error>> + Send {
            push(&self.committed, approval_view(approval));
            std::future::ready(Ok(self.commit_at))
        }
    }

    #[derive(Clone, Copy)]
    enum Reply {
        Accept,
        Reject(OrderRejectionReason),
        Unknown(OrderUnknownCause),
    }

    struct ObservingBroker {
        reply: Reply,
        seen: RwLock<Vec<OrderView>>,
    }

    impl ObservingBroker {
        fn new(reply: Reply) -> Self {
            Self {
                reply,
                seen: RwLock::new(Vec::new()),
            }
        }
    }

    impl BrokerTrade for ObservingBroker {
        fn submit(&self, order: ApprovedOrder) -> impl Future<Output = OrderOutcome> + Send {
            push(&self.seen, order_view(&order));
            std::future::ready(match self.reply {
                Reply::Accept => {
                    order.into_accepted(BrokerOrderId::try_new("toss-ord-9").expect("주문번호"))
                }
                Reply::Reject(reason) => order.into_rejected(reason),
                Reply::Unknown(cause) => order.into_unknown(cause),
            })
        }
    }

    fn observation(master: &MasterInstrument, value: &str, seconds: i64) -> PriceObservation {
        master
            .price_observation(price(value, Currency::Krw), at_kst(seconds))
            .expect("관측")
    }

    fn submitted(outcome: ApproveAndSubmitOutcome<std::convert::Infallible>) -> OrderOutcome {
        match outcome {
            ApproveAndSubmitOutcome::Submitted(order) => order,
            ApproveAndSubmitOutcome::PresenceDenied
            | ApproveAndSubmitOutcome::PresenceUnavailable
            | ApproveAndSubmitOutcome::PostPresenceRejected(_)
            | ApproveAndSubmitOutcome::RecheckFailed(_)
            | ApproveAndSubmitOutcome::CommitFailed(_)
            | ApproveAndSubmitOutcome::ClockRollbackBeforeSubmit => panic!("전송 결과가 기대됨"),
        }
    }

    fn unknown(outcome: OrderOutcome) -> UnknownOrderOutcome {
        match outcome {
            OrderOutcome::Unknown(value) => value,
            OrderOutcome::Accepted(_) | OrderOutcome::Rejected(_) => panic!("결과 모름이 기대됨"),
        }
    }

    fn submit_once(
        key: &str,
        reply: Reply,
        commit_at: Timestamp,
    ) -> (
        MasterInstrument,
        ObservingGate,
        ObservingBroker,
        OrderOutcome,
    ) {
        let (master, pending) = build_pending(at_kst(VALIDATED), key);
        let gate = ObservingGate::new(&master, commit_at);
        let broker = ObservingBroker::new(reply);
        let presence = ScriptedPresence::new([OrderConfirmation::Confirmed], []);
        let outcome = submitted(block_on(approve_and_submit(
            pending, &presence, &gate, &broker,
        )));
        (master, gate, broker, outcome)
    }

    fn key_of(raw: &str) -> ClientOrderId {
        ClientOrderId::try_new(raw).expect("키")
    }

    fn retry_permit(
        key: &str,
        cause: OrderUnknownCause,
        commit_at: Timestamp,
    ) -> (ObservingBroker, UnknownOrderRetry) {
        let (_, _, broker, outcome) = submit_once(key, Reply::Unknown(cause), commit_at);
        let permit = unknown(outcome).into_retry().expect("재시도 허가");
        (broker, permit)
    }

    #[test]
    fn user_approval_shows_the_confirmed_order_before_and_after_recheck() {
        let key = "surface-approve-01";
        let (master, gate, broker, outcome) = submit_once(key, Reply::Accept, at_kst(COMMITTED));
        let first_seen = observation(&master, "35000", VALIDATED);
        let rechecked = observation(&master, "35100", RECHECKED);
        let verified = read_all(&gate.verified);
        let committed = read_all(&gate.committed);
        assert_eq!(verified.len(), 1, "본인 확인 뒤 검증 1회");
        assert_eq!(committed.len(), 1, "전송 전 기록 1회");
        let before = &verified[0];
        let after = &committed[0];
        assert_before_recheck(before, key, &first_seen);
        assert_after_recheck(after, before, &first_seen, &rechecked);
        let orders = read_all(&broker.seen);
        assert_eq!(orders.len(), 1, "정확히 1건 전송");
        assert_sent_order(&orders[0], before, key);
        assert_accepted(outcome, key);
    }

    fn assert_before_recheck(before: &ApprovalView, key: &str, first_seen: &PriceObservation) {
        assert_eq!(before.id, ProposalId::new(key_of(key)), "제안 ID");
        assert_eq!(before.intent.client_order_id(), &key_of(key), "주문 키");
        assert_eq!(before.validated_at, at_kst(VALIDATED), "검증 시각");
        assert_eq!(before.checked_at, at_kst(VALIDATED), "재확인 전 확인 시각");
        assert_eq!(
            before.expires_at,
            at_kst(VALIDATED + 600),
            "기본 유효 시간 600초"
        );
        assert_eq!(before.validation_observation, *first_seen, "검증 시 관측");
        assert_eq!(
            before.execution_observation, *first_seen,
            "재확인 전 실행 관측"
        );
        assert_eq!(
            before.large,
            LargeOrderConfirmation::NotRequired,
            "35만 원은 대규모 확인 대상이 아니다"
        );
        assert_eq!(
            before.signature,
            ApprovalSignatureSlot::PendingSecureEnclave,
            "서명 자리"
        );
        assert_eq!(
            before.summary.instrument_name.as_str(),
            "테스트 ETF",
            "요약 종목명"
        );
        assert_eq!(
            before.summary.expected_amount.money(),
            money("350000", Currency::Krw),
            "요약 예상 금액"
        );
        assert!(
            before.debug.starts_with("UserApproval"),
            "승인 디버그 이름: {}",
            before.debug
        );
        assert!(
            before.debug.contains(key),
            "승인 디버그에 제안 ID: {}",
            before.debug
        );
        assert!(
            before.debug.contains("PendingSecureEnclave"),
            "승인 디버그에 서명 자리: {}",
            before.debug
        );
        assert!(
            before.debug.ends_with(".. }"),
            "승인 디버그는 나머지 필드를 숨긴다: {}",
            before.debug
        );
    }

    fn assert_after_recheck(
        after: &ApprovalView,
        before: &ApprovalView,
        first_seen: &PriceObservation,
        rechecked: &PriceObservation,
    ) {
        assert_eq!(
            after.checked_at,
            at_kst(RECHECKED),
            "재확인 시각으로 바뀐다"
        );
        assert_eq!(
            after.execution_observation, *rechecked,
            "재확인 관측으로 바뀐다"
        );
        assert_eq!(
            after.validation_observation, *first_seen,
            "검증 관측은 그대로다"
        );
        assert_eq!(
            after.validated_at, before.validated_at,
            "검증 시각은 그대로다"
        );
        assert_eq!(after.expires_at, before.expires_at, "만료 시각은 그대로다");
        assert_eq!(after.id, before.id, "제안 ID는 그대로다");
        assert_eq!(after.intent, before.intent, "주문 의도는 그대로다");
        assert_eq!(after.summary, before.summary, "요약은 그대로다");
    }

    fn assert_sent_order(order: &OrderView, before: &ApprovalView, key: &str) {
        assert_eq!(order.proposal_id, before.id, "전송 주문의 제안 ID");
        assert_eq!(order.client_order_id, key_of(key), "전송 주문 키");
        assert_eq!(order.intent, before.intent, "전송 주문 의도");
        assert_eq!(order.summary, before.summary, "전송 주문 요약");
        assert_eq!(
            order.checked_at,
            at_kst(RECHECKED),
            "전송 주문은 재확인 시각을 갖는다"
        );
        assert_eq!(
            order.large,
            LargeOrderConfirmation::NotRequired,
            "전송 주문 대규모 확인"
        );
        assert_eq!(
            order.signature,
            ApprovalSignatureSlot::PendingSecureEnclave,
            "전송 주문 서명 자리"
        );
        assert!(
            order.debug.starts_with("ApprovedOrder"),
            "주문 디버그 이름: {}",
            order.debug
        );
        assert!(
            order.debug.contains(key),
            "주문 디버그에 제안 ID: {}",
            order.debug
        );
        assert!(
            order.debug.ends_with(".. }"),
            "주문 디버그는 나머지 필드를 숨긴다: {}",
            order.debug
        );
    }

    fn assert_accepted(outcome: OrderOutcome, key: &str) {
        assert_eq!(
            outcome.client_order_id(),
            &key_of(key),
            "접수 결과의 주문 키"
        );
        let OrderOutcome::Accepted(accepted) = outcome else {
            panic!("접수가 기대됨");
        };
        assert_eq!(accepted.client_order_id(), &key_of(key), "접수 주문 키");
        assert_eq!(
            accepted.broker_order_id().as_str(),
            "toss-ord-9",
            "브로커 주문번호"
        );
    }

    #[test]
    fn rejected_outcome_keeps_the_order_key_and_each_reason() {
        let reasons = [
            OrderRejectionReason::InsufficientBuyingPower,
            OrderRejectionReason::MaxOrderAmountExceeded,
            OrderRejectionReason::PriceOutOfRange,
            OrderRejectionReason::IdempotencyKeyConflict,
        ];
        for (index, reason) in reasons.into_iter().enumerate() {
            let key = format!("surface-reject-{index}");
            let (_, _, broker, outcome) =
                submit_once(&key, Reply::Reject(reason), at_kst(COMMITTED));
            assert_eq!(
                outcome.client_order_id(),
                &key_of(&key),
                "거절 결과의 주문 키"
            );
            let OrderOutcome::Rejected(rejection) = outcome else {
                panic!("거절이 기대됨");
            };
            assert_eq!(rejection.client_order_id(), &key_of(&key), "거절 주문 키");
            assert_eq!(rejection.reason(), reason, "거절 사유 보존");
            assert_eq!(read_all(&broker.seen).len(), 1, "거절도 전송은 1건");
        }
    }

    #[test]
    fn unknown_outcome_exposes_cause_and_a_permit_for_the_same_order() {
        let causes = [
            OrderUnknownCause::ServerError,
            OrderUnknownCause::RequestInProgress,
            OrderUnknownCause::Transport,
            OrderUnknownCause::InvalidResponse,
        ];
        for (index, cause) in causes.into_iter().enumerate() {
            let key = format!("surface-unknown-{index}");
            let (_, _, _, outcome) = submit_once(&key, Reply::Unknown(cause), at_kst(COMMITTED));
            assert_eq!(
                outcome.client_order_id(),
                &key_of(&key),
                "결과 모름의 주문 키"
            );
            let pending = unknown(outcome);
            assert_eq!(
                pending.client_order_id(),
                &key_of(&key),
                "결과 모름 주문 키"
            );
            assert_eq!(pending.cause(), cause, "결과 모름 원인 보존");
            assert_eq!(
                pending.retry_eligibility(),
                RetryEligibility::Eligible,
                "재시도 가능"
            );
            let permit = pending.into_retry().expect("재시도 허가");
            assert_eq!(permit.client_order_id(), &key_of(&key), "허가의 주문 키");
            assert_eq!(
                permit.intent().client_order_id(),
                &key_of(&key),
                "허가의 주문 의도"
            );
            assert_eq!(
                permit.first_sent_at(),
                at_kst(COMMITTED),
                "최초 전송 시각은 기록 시각이다"
            );
            let debug = format!("{permit:?}");
            assert!(
                debug.starts_with("UnknownOrderRetry"),
                "허가 디버그 이름: {debug}"
            );
            assert!(
                debug.contains("ApprovedOrder"),
                "허가 디버그에 주문: {debug}"
            );
            assert!(
                debug.contains("first_sent_at"),
                "허가 디버그에 최초 시각: {debug}"
            );
        }
    }

    #[test]
    fn maintenance_outcome_reports_cause_without_permit() {
        let key = "surface-maint-01";
        let (_, _, _, outcome) = submit_once(
            key,
            Reply::Unknown(OrderUnknownCause::Maintenance),
            at_kst(COMMITTED),
        );
        let pending = unknown(outcome);
        assert_eq!(pending.client_order_id(), &key_of(key), "점검 주문 키");
        assert_eq!(pending.cause(), OrderUnknownCause::Maintenance, "점검 원인");
        assert_eq!(
            pending.retry_eligibility(),
            RetryEligibility::Forbidden,
            "점검은 재시도 불가"
        );
    }

    #[test]
    fn retry_before_the_first_send_is_a_clock_rollback_and_sends_nothing() {
        let (broker, permit) = retry_permit(
            "surface-rollback-01",
            OrderUnknownCause::Transport,
            at_kst(COMMITTED),
        );
        let outcome = block_on(retry_unknown_order(permit, at_kst(COMMITTED - 1), &broker));
        let RetryUnknownOutcome::ClockRollback = outcome else {
            panic!("최초 전송 1초 전은 시계 역행: {outcome:?}");
        };
        assert_eq!(read_all(&broker.seen).len(), 1, "역행 시 추가 전송 없음");
    }

    #[test]
    fn retry_at_the_first_send_instant_is_still_allowed() {
        let (broker, permit) = retry_permit(
            "surface-same-01",
            OrderUnknownCause::ServerError,
            at_kst(COMMITTED),
        );
        let outcome = block_on(retry_unknown_order(permit, at_kst(COMMITTED), &broker));
        let RetryUnknownOutcome::Retried(retried) = outcome else {
            panic!("같은 시각 재시도는 허용");
        };
        let again = unknown(retried).into_retry().expect("다시 허가");
        assert_eq!(again.first_sent_at(), at_kst(COMMITTED), "최초 시각 유지");
        assert_eq!(read_all(&broker.seen).len(), 2, "재시도 1건 추가 전송");
    }

    #[test]
    fn retry_window_past_the_last_representable_time_expires_without_sending() {
        let edge = Timestamp::from_parts(
            UnixSeconds::new(LAST_ALLOWED_UTC),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("9999-12-31 23:55 UTC");
        let (broker, permit) = retry_permit("surface-edge-01", OrderUnknownCause::Transport, edge);
        assert_eq!(permit.first_sent_at(), edge, "최초 시각은 기록 시각");
        let outcome = block_on(retry_unknown_order(permit, edge, &broker));
        let RetryUnknownOutcome::WindowExpired = outcome else {
            panic!("10분 뒤가 표현 범위를 넘으면 창이 닫힌 것으로 본다: {outcome:?}");
        };
        assert_eq!(read_all(&broker.seen).len(), 1, "만료 시 추가 전송 없음");
    }
}
