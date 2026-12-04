use domain::{
    BrokerOrderId, ClientOrderId, LargeOrderConfirmation, OrderIntent, OrderSummary,
    PendingOrderConfirmation, PriceObservation, ProposalExecutionError, ProposalId, Timestamp,
};
use std::{fmt, future::Future};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalSignatureSlot {
    PendingSecureEnclave,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetryEligibility {
    Eligible,
    Forbidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderRejectionReason {
    InvalidRequest,
    ConfirmHighValueRequired,
    AccountHeaderRequired,
    AuthenticationRequired,
    AccessForbidden,
    OppositePendingOrderExists,
    InsufficientBuyingPower,
    InsufficientSellableQuantity,
    OrderHoursClosed,
    StockRestricted,
    PriceOutOfRange,
    OrderTypeNotAllowed,
    PrerequisiteRequired,
    MarketNotSupportedForStock,
    InvestorExchangeNotIntegrated,
    AmountOrderOutsideRegularHours,
    FractionalQuantityOutsideRegularHours,
    AccountRestricted,
    MaxOrderAmountExceeded,
    IdempotencyKeyConflict,
    RateLimited,
    OtherRejected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderUnknownCause {
    Maintenance,
    ServerError,
    RequestInProgress,
    Transport,
    InvalidResponse,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmittedOrder {
    client_order_id: ClientOrderId,
    broker_order_id: BrokerOrderId,
}

impl SubmittedOrder {
    #[must_use]
    pub fn client_order_id(&self) -> &ClientOrderId {
        &self.client_order_id
    }

    #[must_use]
    pub fn broker_order_id(&self) -> &BrokerOrderId {
        &self.broker_order_id
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderRejection {
    client_order_id: ClientOrderId,
    reason: OrderRejectionReason,
}

impl OrderRejection {
    #[must_use]
    pub fn client_order_id(&self) -> &ClientOrderId {
        &self.client_order_id
    }

    #[must_use]
    pub fn reason(&self) -> OrderRejectionReason {
        self.reason
    }
}

pub struct UserApproval {
    confirmation: PendingOrderConfirmation,
    signature: ApprovalSignatureSlot,
}

impl fmt::Debug for UserApproval {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UserApproval")
            .field("proposal_id", self.confirmation.id())
            .field("summary", self.confirmation.summary())
            .field("signature", &self.signature)
            .finish_non_exhaustive()
    }
}

impl UserApproval {
    pub(crate) fn from_confirmed(
        confirmation: PendingOrderConfirmation,
        signature: ApprovalSignatureSlot,
    ) -> Self {
        Self::new_internal(confirmation, signature)
    }

    fn new_internal(
        confirmation: PendingOrderConfirmation,
        signature: ApprovalSignatureSlot,
    ) -> Self {
        Self {
            confirmation,
            signature,
        }
    }

    #[must_use]
    pub fn id(&self) -> &ProposalId {
        self.confirmation.id()
    }

    #[must_use]
    pub fn intent(&self) -> &OrderIntent {
        self.confirmation.intent()
    }

    #[must_use]
    pub fn summary(&self) -> &OrderSummary {
        self.confirmation.summary()
    }

    #[must_use]
    pub fn validated_at(&self) -> Timestamp {
        self.confirmation.validated_at()
    }

    #[must_use]
    pub fn checked_at(&self) -> Timestamp {
        self.confirmation.checked_at()
    }

    #[must_use]
    pub fn expires_at(&self) -> Timestamp {
        self.confirmation.expires_at()
    }

    #[must_use]
    pub fn validation_observation(&self) -> &PriceObservation {
        self.confirmation.validation_observation()
    }

    #[must_use]
    pub fn execution_observation(&self) -> &PriceObservation {
        self.confirmation.execution_observation()
    }

    #[must_use]
    pub fn large_order_confirmation(&self) -> LargeOrderConfirmation {
        self.confirmation.summary().expected_amount().confirmation()
    }

    #[must_use]
    pub fn signature(&self) -> ApprovalSignatureSlot {
        self.signature
    }

    pub fn recheck(
        self,
        now: Timestamp,
        observation: PriceObservation,
    ) -> Result<Self, ProposalExecutionError> {
        let checked = self.confirmation.recheck(now, observation)?;
        Ok(Self::new_internal(checked, self.signature))
    }

    #[must_use]
    pub fn into_order(self) -> ApprovedOrder {
        ApprovedOrder {
            confirmation: self.confirmation,
            signature: self.signature,
        }
    }
}

pub struct ApprovedOrder {
    confirmation: PendingOrderConfirmation,
    signature: ApprovalSignatureSlot,
}

impl fmt::Debug for ApprovedOrder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApprovedOrder")
            .field("proposal_id", self.confirmation.id())
            .field("summary", self.confirmation.summary())
            .field("signature", &self.signature)
            .finish_non_exhaustive()
    }
}

impl ApprovedOrder {
    #[must_use]
    pub fn proposal_id(&self) -> &ProposalId {
        self.confirmation.id()
    }

    #[must_use]
    pub fn client_order_id(&self) -> &ClientOrderId {
        self.confirmation.intent().client_order_id()
    }

    #[must_use]
    pub fn intent(&self) -> &OrderIntent {
        self.confirmation.intent()
    }

    #[must_use]
    pub fn summary(&self) -> &OrderSummary {
        self.confirmation.summary()
    }

    #[must_use]
    pub fn checked_at(&self) -> Timestamp {
        self.confirmation.checked_at()
    }

    #[must_use]
    pub fn large_order_confirmation(&self) -> LargeOrderConfirmation {
        self.confirmation.summary().expected_amount().confirmation()
    }

    #[must_use]
    pub fn signature(&self) -> ApprovalSignatureSlot {
        self.signature
    }

    #[must_use]
    pub fn into_accepted(self, broker_order_id: BrokerOrderId) -> OrderOutcome {
        let client_order_id = self.confirmation.intent().client_order_id().clone();
        OrderOutcome::Accepted(SubmittedOrder {
            client_order_id,
            broker_order_id,
        })
    }

    #[must_use]
    pub fn into_rejected(self, reason: OrderRejectionReason) -> OrderOutcome {
        let client_order_id = self.confirmation.intent().client_order_id().clone();
        OrderOutcome::Rejected(OrderRejection {
            client_order_id,
            reason,
        })
    }

    #[must_use]
    pub fn into_unknown(self, cause: OrderUnknownCause) -> OrderOutcome {
        let client_order_id = self.confirmation.intent().client_order_id().clone();
        let first_sent_at = self.confirmation.checked_at();
        let retry = match cause {
            OrderUnknownCause::Maintenance => None,
            OrderUnknownCause::ServerError
            | OrderUnknownCause::RequestInProgress
            | OrderUnknownCause::Transport
            | OrderUnknownCause::InvalidResponse => Some(Box::new(UnknownOrderRetry {
                order: self,
                first_sent_at,
            })),
        };
        OrderOutcome::Unknown(UnknownOrderOutcome {
            client_order_id,
            cause,
            retry,
        })
    }
}

pub struct UnknownOrderRetry {
    order: ApprovedOrder,
    first_sent_at: Timestamp,
}

impl fmt::Debug for UnknownOrderRetry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UnknownOrderRetry")
            .field("order", &self.order)
            .field("first_sent_at", &self.first_sent_at)
            .finish_non_exhaustive()
    }
}

impl UnknownOrderRetry {
    #[must_use]
    pub fn client_order_id(&self) -> &ClientOrderId {
        self.order.client_order_id()
    }

    #[must_use]
    pub fn intent(&self) -> &OrderIntent {
        self.order.intent()
    }

    #[must_use]
    pub fn first_sent_at(&self) -> Timestamp {
        self.first_sent_at
    }

    pub(crate) fn into_parts(self) -> (ApprovedOrder, Timestamp) {
        (self.order, self.first_sent_at)
    }

    pub(crate) fn with_first_sent_at(self, first_sent_at: Timestamp) -> Self {
        Self {
            order: self.order,
            first_sent_at,
        }
    }
}

#[derive(Debug)]
pub struct UnknownOrderOutcome {
    client_order_id: ClientOrderId,
    cause: OrderUnknownCause,
    retry: Option<Box<UnknownOrderRetry>>,
}

impl UnknownOrderOutcome {
    #[must_use]
    pub fn client_order_id(&self) -> &ClientOrderId {
        &self.client_order_id
    }

    #[must_use]
    pub fn cause(&self) -> OrderUnknownCause {
        self.cause
    }

    #[must_use]
    pub fn retry_eligibility(&self) -> RetryEligibility {
        match self.retry {
            Some(_) => RetryEligibility::Eligible,
            None => RetryEligibility::Forbidden,
        }
    }

    #[must_use]
    pub fn into_retry(self) -> Option<UnknownOrderRetry> {
        self.retry.map(|permit| *permit)
    }

    pub(crate) fn with_first_sent_at(self, first_sent_at: Timestamp) -> Self {
        Self {
            client_order_id: self.client_order_id,
            cause: self.cause,
            retry: self
                .retry
                .map(|permit| Box::new(permit.with_first_sent_at(first_sent_at))),
        }
    }
}

#[derive(Debug)]
pub enum OrderOutcome {
    Accepted(SubmittedOrder),
    Rejected(OrderRejection),
    Unknown(UnknownOrderOutcome),
}

impl OrderOutcome {
    #[must_use]
    pub fn client_order_id(&self) -> &ClientOrderId {
        match self {
            Self::Accepted(submitted) => submitted.client_order_id(),
            Self::Rejected(rejection) => rejection.client_order_id(),
            Self::Unknown(unknown) => unknown.client_order_id(),
        }
    }

    pub(crate) fn stamp_first_sent_at(self, first_sent_at: Timestamp) -> Self {
        match self {
            Self::Accepted(submitted) => Self::Accepted(submitted),
            Self::Rejected(rejection) => Self::Rejected(rejection),
            Self::Unknown(unknown) => Self::Unknown(unknown.with_first_sent_at(first_sent_at)),
        }
    }
}

pub trait BrokerTrade: Send + Sync {
    fn submit(&self, order: ApprovedOrder) -> impl Future<Output = OrderOutcome> + Send;
}

#[cfg(test)]
mod tests {
    use super::{
        ApprovalSignatureSlot, ApprovedOrder, BrokerTrade, OrderOutcome, OrderRejectionReason,
        OrderUnknownCause, RetryEligibility, UserApproval,
    };
    use domain::{
        AccountDisplayFact, AccountId, AdjustmentBasis, BrokerAccountNumberInput, BrokerAccountRow,
        BrokerAccountRows, BrokerAccountTypeCode, BrokerOrderSet, BuyingPower, CalendarDate,
        CalendarYear, Candle, CandleObservation, CandlePeriod, CandleStatus, CandleTime,
        ClientOrderId, CommonShare, Currency, DayNumber, DisplayInstrumentName, EstimateContext,
        EstimateTask, EstimatedOrderFee, Horizon, HoursPermission, InstrumentId, InvestorProfile,
        KoreanMasterDetail, KrOrderPrice, LiquidationTrading, ListingStatus, MarketCalendar,
        MarketOrderPolicy, MarketSession, MasterCode, MasterInstrument, MasterInstrumentFacts,
        MasterInstrumentRow, MasterSecurityType, Money, MonthNumber, Nanosecond, NumericInput,
        NxtTrading, OffsetSeconds, Ohlcv, OpenOrderCoverage, OrderFxRates, OrderGateFacts,
        OrderIntent, OrderSide, OrderTerms, PendingOrderConfirmation, Policy, PolicySecurityFacts,
        Portfolio, PortfolioValuation, Price, PriceAdjustment, PriceLimits, PriceLimitsInput,
        Proposal, ProposalId, ProposalLifetime, ProposalPriceRange, Quantity, RiskAppetite,
        SectorAssignments, SectorCatalog, SessionData, SessionInformation, StockWarnings, Symbol,
        TimeInterval, Timestamp, TradingSuspension, UnixSeconds, Volatility, WholeOrderQuantity,
        default_market_order_policy, sector_assignment_from_compositions, validate_proposal,
    };
    use std::task::{Context, Poll, Waker};

    #[test]
    fn types_expose_sealed_surface_and_trait_bounds() {
        fn assert_send_sync<T: Send + Sync>() {}

        assert_send_sync::<UserApproval>();
        assert_send_sync::<ApprovedOrder>();
        assert_send_sync::<OrderOutcome>();
        assert_eq!(
            ApprovalSignatureSlot::PendingSecureEnclave,
            ApprovalSignatureSlot::PendingSecureEnclave,
            "서명 자리는 닫힌 값이다"
        );
        assert_eq!(
            RetryEligibility::Eligible,
            RetryEligibility::Eligible,
            "재시도 가능 여부는 닫힌 값이다"
        );
        assert_ne!(
            OrderRejectionReason::ConfirmHighValueRequired,
            OrderRejectionReason::InvalidRequest,
            "거절 사유는 구분된다"
        );
        assert_ne!(
            OrderUnknownCause::Maintenance,
            OrderUnknownCause::Transport,
            "점검 원인은 전송 오류와 구분된다"
        );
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
    ) -> (Proposal<domain::Draft>, domain::PriceObservation) {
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
        let id = ProposalId::new(ClientOrderId::try_new("noop-broker-order").expect("키"));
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

    fn build_pending(now: Timestamp) -> PendingOrderConfirmation {
        let master = kr_etf_master(now);
        let account = AccountId::new(1001);
        let (draft, obs) = build_draft(&master, account.clone(), now);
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
        PendingOrderConfirmation::from_execution(
            token,
            master.name_fact().expect("이름 사실"),
            env.display_fact,
            EstimatedOrderFee::Unknown,
            OrderFxRates::missing(),
        )
        .expect("요약")
    }

    fn unknown_parts(
        outcome: OrderOutcome,
    ) -> Option<(ClientOrderId, OrderUnknownCause, RetryEligibility)> {
        match outcome {
            OrderOutcome::Unknown(unknown) => Some((
                unknown.client_order_id().clone(),
                unknown.cause(),
                unknown.retry_eligibility(),
            )),
            OrderOutcome::Accepted(_) | OrderOutcome::Rejected(_) => None,
        }
    }

    #[test]
    fn noop_broker_answers_maintenance_unknown_without_retry() {
        let now = at_kst(1_775_090_000);
        let order = ApprovedOrder {
            confirmation: build_pending(now),
            signature: ApprovalSignatureSlot::PendingSecureEnclave,
        };
        let rejected = ApprovedOrder {
            confirmation: build_pending(now),
            signature: ApprovalSignatureSlot::PendingSecureEnclave,
        };
        assert_eq!(
            unknown_parts(rejected.into_rejected(OrderRejectionReason::OtherRejected)),
            None,
            "거절은 알 수 없음이 아니다"
        );
        let expected_id = order.client_order_id().clone();
        let mut context = Context::from_waker(Waker::noop());
        let mut pending = std::pin::pin!(NoopBroker.submit(order));
        assert_eq!(
            pending.as_mut().poll(&mut context).map(unknown_parts),
            Poll::Ready(Some((
                expected_id,
                OrderUnknownCause::Maintenance,
                RetryEligibility::Forbidden
            ))),
            "점검 응답은 같은 주문 키로 재시도할 수 없는 알 수 없음이다"
        );
    }

    struct NoopBroker;

    impl BrokerTrade for NoopBroker {
        fn submit(&self, order: ApprovedOrder) -> impl Future<Output = OrderOutcome> + Send {
            std::future::ready(order.into_unknown(OrderUnknownCause::Maintenance))
        }
    }
}
