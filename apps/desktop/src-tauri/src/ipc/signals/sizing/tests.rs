use application::{SystemFailure, SystemPort, SystemPortError};
use domain::{
    AccountId, AdjustmentBasis, BuyingPower, Candle, CandleObservation, CandlePeriod, CandleStatus,
    CandleTime, ClientOrderId, CommissionRateFact, CommissionValidity, CommonShare, CostRate,
    Currency, DisplayInstrumentName, Draft, EstimateContext, EstimateTask, Horizon,
    HoursPermission, InstrumentId, KnownMarket, KoreanMasterDetail, KrOrderPrice,
    LiquidationTrading, ListingStatus, Market, MasterCode, MasterInstrument, MasterInstrumentRow,
    MasterSecurityType, Money, Nanosecond, NumericInput, NxtTrading, OffsetSeconds, Ohlcv,
    OrderIntent, OrderSide, OrderTerms, Portfolio, PortfolioValuation, Price, PriceAdjustment,
    Proposal, ProposalId, ProposalLifetime, ProposalPriceRange, Quantity, Ratio, RiskAppetite,
    SignalWeightGap, Symbol, Timestamp, TradingSuspension, UnixSeconds, Volatility,
    WholeOrderQuantity,
};

use super::{
    SizingInputs, UiAmountBasis, UiSignalSizing, UiSizingGap, UiSizingStatus, UiWeightGap,
    sizing_of, weight_gap,
};
use crate::ipc::portfolio::ui_money;
use crate::ipc::signals::CurrentProposals;
use crate::ipc::state::BoxFuture;

const DAY_BASE: i64 = 1_775_055_600;

fn at_kst(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

fn now() -> Timestamp {
    at_kst(DAY_BASE.saturating_add(36_000))
}

fn money(value: &str, currency: Currency) -> Money {
    Money::parse(&NumericInput::try_new(value).expect("숫자"), currency).expect("금액")
}

fn price(value: &str) -> Price {
    Price::try_new(money(value, Currency::Krw)).expect("가격")
}

fn quantity(value: &str) -> Quantity {
    Quantity::parse(&NumericInput::try_new(value).expect("숫자")).expect("수량")
}

fn master() -> MasterInstrument {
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
        observed_at: now(),
    })
    .expect("마스터")
}

fn volatility(master: &MasterInstrument) -> Volatility {
    let adjustment = PriceAdjustment::Adjusted(AdjustmentBasis::new(now()));
    let candles: Vec<Candle> = (0_i64..=60_i64)
        .map(|index| {
            let offset_days = 60_i64.saturating_sub(index);
            let stamp = at_kst(DAY_BASE.saturating_sub(offset_days.saturating_mul(86_400)));
            let close = if index.rem_euclid(2) == 0 {
                price("34500")
            } else {
                price("35500")
            };
            let values = Ohlcv::try_new(close, close, close, close, quantity("1000")).expect("봉");
            Candle::try_new(
                master.row().instrument_id.clone(),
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

fn draft(master: &MasterInstrument, terms: OrderTerms) -> Proposal<Draft> {
    let client_id = ClientOrderId::try_new("sizing-preview-1").expect("주문 키");
    let observation = master
        .price_observation(price("35000"), now())
        .expect("시세 관측");
    let task = EstimateTask::create(
        EstimateContext::new(observation.clone(), now()),
        volatility(master),
        Horizon::default(),
        HoursPermission::default(),
        RiskAppetite::Neutral,
    )
    .expect("추정 과제");
    let range =
        ProposalPriceRange::from_estimate_task(task.range_facts(), observation).expect("범위");
    let intent = OrderIntent::new(
        AccountId::new(42),
        master.order_instrument().expect("종목"),
        client_id.clone(),
        terms,
    )
    .expect("주문 의도");
    Proposal::new(
        ProposalId::new(client_id),
        intent,
        now(),
        range,
        ProposalLifetime::default(),
    )
    .expect("초안")
}

fn limit_buy() -> OrderTerms {
    OrderTerms::KrLimit {
        side: OrderSide::Buy,
        quantity: WholeOrderQuantity::try_new(quantity("2")).expect("정수 수량"),
        price: KrOrderPrice::try_new(price("35000")).expect("지정가"),
    }
}

fn market_buy() -> OrderTerms {
    OrderTerms::KrMarket {
        side: OrderSide::Buy,
        quantity: WholeOrderQuantity::try_new(quantity("2")).expect("정수 수량"),
    }
}

fn cash_only() -> PortfolioValuation {
    cash_of("100000")
}

fn cash_of(krw: &str) -> PortfolioValuation {
    Portfolio::new(
        Vec::new(),
        BuyingPower::new(money(krw, Currency::Krw), now()),
        BuyingPower::new(money("0", Currency::Usd), now()),
    )
    .expect("포트폴리오")
    .evaluate(None)
}

enum DraftReply {
    Found(Box<Proposal<Draft>>),
    Missing,
    Broken,
}

struct FakeProposals {
    reply: DraftReply,
}

impl CurrentProposals for FakeProposals {
    fn current(
        &self,
        _instrument: &InstrumentId,
    ) -> BoxFuture<'_, Result<Option<ProposalId>, SystemPortError>> {
        Box::pin(std::future::ready(Ok(None)))
    }

    fn draft(
        &self,
        _proposal: ProposalId,
        _master: MasterInstrument,
    ) -> BoxFuture<'_, Result<Option<Proposal<Draft>>, SystemPortError>> {
        let reply = match &self.reply {
            DraftReply::Found(found) => Ok(Some(found.as_ref().clone())),
            DraftReply::Missing => Ok(None),
            DraftReply::Broken => Err(SystemPortError::new(
                SystemPort::Repository,
                SystemFailure::Unavailable(application::RetryDelay::Unknown),
            )),
        };
        Box::pin(std::future::ready(reply))
    }

    fn commission(
        &self,
        _account: AccountId,
        market: KnownMarket,
    ) -> BoxFuture<'_, Option<CommissionRateFact>> {
        let rate = Ratio::parse(&NumericInput::try_new("0.00015").expect("입력")).expect("비율");
        Box::pin(std::future::ready(Some(
            CommissionRateFact::from_commissions_result(
                Market::from(market),
                CostRate::try_new(rate).expect("비용률"),
                CommissionValidity::try_new(None, None).expect("기간"),
            ),
        )))
    }
}

fn proposal_id() -> ProposalId {
    ProposalId::new(ClientOrderId::try_new("sizing-preview-1").expect("주문 키"))
}

fn sized_with(
    reply: DraftReply,
    proposal: Option<&ProposalId>,
    current: Option<Price>,
    valuation: Option<&PortfolioValuation>,
) -> UiSignalSizing {
    let target = master();
    let source = FakeProposals { reply };
    tauri::async_runtime::block_on(sizing_of(
        Some(&source),
        SizingInputs {
            proposal,
            master: &target,
            current,
            valuation,
            at: now(),
        },
    ))
}

#[test]
fn a_limit_draft_shows_its_quantity_amount_costs_and_weight_after_the_order() {
    let id = proposal_id();
    let held = cash_only();
    let sized = sized_with(
        DraftReply::Found(Box::new(draft(&master(), limit_buy()))),
        Some(&id),
        None,
        Some(&held),
    );
    assert_eq!(sized.status, UiSizingStatus::Sized);
    assert_eq!(sized.reason, None);
    assert_eq!(sized.quantity.as_deref(), Some("2"));
    assert_eq!(sized.amount, ui_money(&money("70000", Currency::Krw)));
    assert_eq!(sized.costs, ui_money(&money("11", Currency::Krw)));
    assert_eq!(sized.weight_after.as_deref(), Some("70.00"));
    assert_eq!(sized.amount_basis, Some(UiAmountBasis::Exact));
    assert_eq!(sized.weight_gap, None);
}

#[test]
fn a_draft_larger_than_the_buying_power_says_cash_is_short_not_that_the_account_is_unreadable() {
    let id = proposal_id();
    let held = cash_of("50000");
    let sized = sized_with(
        DraftReply::Found(Box::new(draft(&master(), limit_buy()))),
        Some(&id),
        None,
        Some(&held),
    );
    assert_eq!(sized.status, UiSizingStatus::Sized);
    assert_eq!(sized.amount, ui_money(&money("70000", Currency::Krw)));
    assert_eq!(sized.weight_after, None);
    assert_eq!(sized.weight_gap, Some(UiWeightGap::InsufficientCash));
    let json = serde_json::to_value(&sized).expect("직렬화");
    assert_eq!(json["weight_gap"], "insufficient-cash");
}

#[test]
fn every_domain_weight_gap_has_its_own_screen_reason() {
    assert_eq!(
        [
            SignalWeightGap::InsufficientCash,
            SignalWeightGap::SellExceedsHolding,
            SignalWeightGap::AccountUnreadable,
            SignalWeightGap::NotComputable,
        ]
        .map(weight_gap),
        [
            UiWeightGap::InsufficientCash,
            UiWeightGap::SellExceedsHolding,
            UiWeightGap::AccountUnreadable,
            UiWeightGap::NotComputable,
        ]
    );
}

#[test]
fn without_a_stored_draft_the_card_says_why_it_has_no_sizing() {
    let id = proposal_id();
    let expect_gap = |sized: UiSignalSizing, gap: UiSizingGap| {
        assert_eq!(sized.status, UiSizingStatus::Unavailable);
        assert_eq!(sized.reason, Some(gap));
        assert_eq!(sized.quantity, None);
        assert_eq!(sized.amount, None);
        assert_eq!(sized.costs, None);
        assert_eq!(sized.weight_after, None);
        assert_eq!(sized.amount_basis, None);
        assert_eq!(sized.weight_gap, None);
    };
    expect_gap(
        sized_with(DraftReply::Missing, None, None, None),
        UiSizingGap::NoProposal,
    );
    expect_gap(
        sized_with(DraftReply::Missing, Some(&id), None, None),
        UiSizingGap::NoProposal,
    );
    expect_gap(
        sized_with(DraftReply::Broken, Some(&id), None, None),
        UiSizingGap::Unreadable,
    );
    expect_gap(
        sized_with(
            DraftReply::Found(Box::new(draft(&master(), market_buy()))),
            Some(&id),
            None,
            None,
        ),
        UiSizingGap::PriceUnknown,
    );
}

#[test]
fn a_market_draft_is_priced_at_the_quote_and_weight_stays_empty_without_a_portfolio() {
    let id = proposal_id();
    let sized = sized_with(
        DraftReply::Found(Box::new(draft(&master(), market_buy()))),
        Some(&id),
        Some(price("36000")),
        None,
    );
    assert_eq!(sized.status, UiSizingStatus::Sized);
    assert_eq!(sized.amount, ui_money(&money("72000", Currency::Krw)));
    assert_eq!(sized.costs, ui_money(&money("11", Currency::Krw)));
    assert_eq!(sized.weight_after, None);
    assert_eq!(sized.amount_basis, Some(UiAmountBasis::Estimated));
    assert_eq!(sized.weight_gap, Some(UiWeightGap::AccountUnreadable));
    let json = serde_json::to_value(&sized).expect("직렬화");
    assert_eq!(json["status"], "sized");
    assert_eq!(json["reason"], serde_json::Value::Null);
    assert_eq!(json["weight_after"], serde_json::Value::Null);
    assert_eq!(json["amount_basis"], "estimated");
    assert_eq!(json["weight_gap"], "account-unreadable");
}
