use std::sync::Arc;

use application::OrderHistoryRow;
use domain::{
    AccountId, BrokerOrder, BrokerOrderId, BrokerOrderMoney, BrokerOrderPrice, BrokerOrderRow,
    BrokerOrderSize, BrokerOrderStatus, BrokerOrderTime, BrokerOrderType, BrokerTimeInForce,
    CommonShare, Currency, DisplayInstrumentName, InstrumentId, KoreanMasterDetail,
    LiquidationTrading, ListingStatus, MasterCode, MasterInstrument, MasterInstrumentRow,
    MasterSecurityType, Money, Nanosecond, NumericInput, NxtTrading, OffsetSeconds, OrderSide,
    Price, Quantity, Symbol, Timestamp, TradingSuspension, UnixSeconds,
};
use tauri::test::{mock_builder, mock_context, noop_assets};

use super::{
    UiOrderProgress, UiOrderRefreshState, UiOrderSide, UiOrderStatus, to_order_history_view,
};
use crate::holdings_link::InstrumentDirectory;
use crate::ipc::error::IpcErrorKind;
use crate::ipc::state::BoxFuture;
use crate::ipc::transactions::{GetTransactionsRequest, TransactionsScope, get_transactions};
use crate::order_tracking::{
    LoadedOrderHistory, ObservedReconciliation, OrderTrackingBackend, OrderTrackingState,
    RefreshHealth, TrackingRefreshSummary,
};

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("ts")
}

fn master(symbol: &str, name: &str, id: &str) -> MasterInstrument {
    MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new("KOSPI").expect("m"),
        symbol: Symbol::try_new(symbol).expect("s"),
        instrument_id: InstrumentId::try_new(id).expect("id"),
        name: DisplayInstrumentName::try_new(name).expect("n"),
        security_type: MasterSecurityType::from_code(MasterCode::try_new("STOCK").expect("t")),
        currency: Currency::Krw,
        listing_status: ListingStatus::Active,
        common_share: CommonShare::Common,
        korean_detail: Some(KoreanMasterDetail {
            liquidation: LiquidationTrading::Regular,
            krx: TradingSuspension::Clear,
            nxt: NxtTrading::Supported(TradingSuspension::Clear),
        }),
        observed_at: at(1_795_566_000),
    })
    .expect("master")
}

fn sample_filled(instrument: &MasterInstrument) -> BrokerOrder {
    BrokerOrder::from_lookup_result(BrokerOrderRow {
        account_id: AccountId::new(1),
        order_id: BrokerOrderId::try_new("ord-20261125-001").expect("oid"),
        instrument: instrument.order_instrument().expect("inst"),
        side: OrderSide::Buy,
        status: BrokerOrderStatus::Filled,
        size: BrokerOrderSize::Quantity(
            Quantity::parse(&NumericInput::try_new("3").expect("q")).expect("qty"),
        ),
        filled_quantity: Quantity::parse(&NumericInput::try_new("3").expect("q")).expect("qty"),
        average_filled_price: Some(
            Price::parse(&NumericInput::try_new("71200").expect("p"), Currency::Krw).expect("p"),
        ),
        filled_amount: BrokerOrderMoney::Known(
            Money::parse(&NumericInput::try_new("213600").expect("a"), Currency::Krw).expect("a"),
        ),
        filled_at: Some(at(1_795_566_612)),
        ordered_at: at(1_795_566_600),
        canceled_at: BrokerOrderTime::Absent,
        price: BrokerOrderPrice::Known(
            Price::parse(&NumericInput::try_new("71200").expect("p"), Currency::Krw).expect("p"),
        ),
        order_type: BrokerOrderType::Limit,
        time_in_force: BrokerTimeInForce::Day,
        observed_at: at(1_795_569_300),
    })
    .expect("filled")
}

fn sample_pending(instrument: &MasterInstrument) -> BrokerOrder {
    BrokerOrder::from_lookup_result(BrokerOrderRow {
        account_id: AccountId::new(1),
        order_id: BrokerOrderId::try_new("ord-20261125-002").expect("oid"),
        instrument: instrument.order_instrument().expect("inst"),
        side: OrderSide::Sell,
        status: BrokerOrderStatus::Pending,
        size: BrokerOrderSize::Quantity(
            Quantity::parse(&NumericInput::try_new("1").expect("q")).expect("qty"),
        ),
        filled_quantity: Quantity::parse(&NumericInput::try_new("0").expect("q")).expect("qty"),
        average_filled_price: None,
        filled_amount: BrokerOrderMoney::Absent,
        filled_at: None,
        ordered_at: at(1_795_569_000),
        canceled_at: BrokerOrderTime::Absent,
        price: BrokerOrderPrice::Known(
            Price::parse(&NumericInput::try_new("800000").expect("p"), Currency::Krw).expect("p"),
        ),
        order_type: BrokerOrderType::Limit,
        time_in_force: BrokerTimeInForce::Day,
        observed_at: at(1_795_569_300),
    })
    .expect("pending")
}

fn sample_history() -> (LoadedOrderHistory, InstrumentDirectory) {
    let m1 = master("005930", "예시전자", "kr-005930");
    let m2 = master("207940", "예시바이오", "kr-207940");
    let directory = InstrumentDirectory::default();
    directory.replace(&[m1.clone(), m2.clone()]);
    (
        LoadedOrderHistory {
            recorded_at: at(1_795_569_300),
            rows: vec![
                OrderHistoryRow::from_order(sample_filled(&m1)),
                OrderHistoryRow::from_order(sample_pending(&m2)),
            ],
            refresh: RefreshHealth::Complete,
        },
        directory,
    )
}

struct FakeTracking(LoadedOrderHistory);

impl OrderTrackingBackend for FakeTracking {
    fn track_order(&self, _account: AccountId, _order_id: BrokerOrderId) -> BoxFuture<'_, ()> {
        Box::pin(std::future::ready(()))
    }

    fn refresh_tracked(&self) -> BoxFuture<'_, TrackingRefreshSummary> {
        Box::pin(std::future::ready(TrackingRefreshSummary::default()))
    }

    fn reconcile_now(&self) -> BoxFuture<'_, Option<ObservedReconciliation>> {
        Box::pin(std::future::ready(None))
    }

    fn latest_reconciliation(&self) -> BoxFuture<'_, Option<ObservedReconciliation>> {
        Box::pin(std::future::ready(None))
    }

    fn load_order_history(
        &self,
    ) -> BoxFuture<'_, Result<LoadedOrderHistory, crate::ipc::error::IpcError>> {
        Box::pin(std::future::ready(Ok(self.0.clone())))
    }

    fn shutdown(&self) {}
}

#[test]
fn order_history_view_and_orders_scope_command_require_state() {
    let (loaded, directory) = sample_history();
    let view = to_order_history_view(&loaded, &directory).expect("view");
    assert_eq!(view.rows.len(), 2);
    assert_eq!(view.rows[0].side, UiOrderSide::Buy);
    assert_eq!(view.rows[0].status, UiOrderStatus::Filled);
    assert_eq!(view.rows[0].progress, UiOrderProgress::Filled);
    assert_eq!(view.rows[1].side, UiOrderSide::Sell);
    assert_eq!(view.rows[1].status, UiOrderStatus::Pending);
    assert_eq!(view.rows[1].progress, UiOrderProgress::Unfilled);
    assert_eq!(view.refresh, UiOrderRefreshState::Complete);

    let app = mock_builder()
        .manage(OrderTrackingState::new(Arc::new(FakeTracking(loaded))))
        .manage(directory)
        .build(mock_context(noop_assets()))
        .expect("app");
    let result = tauri::async_runtime::block_on(get_transactions(
        app.handle().clone(),
        GetTransactionsRequest {
            scope: TransactionsScope::Orders,
        },
    ))
    .expect("ipc");
    assert_eq!(result.order_history, Some(view));
    assert_eq!(result.rows, []);

    let bare = mock_builder()
        .build(mock_context(noop_assets()))
        .expect("bare");
    let err = tauri::async_runtime::block_on(get_transactions(
        bare.handle().clone(),
        GetTransactionsRequest {
            scope: TransactionsScope::Orders,
        },
    ))
    .expect_err("no data");
    assert_eq!(err.kind, IpcErrorKind::NoData);
}

#[test]
fn transactions_orders_scope_request_rejects_unknown_fields() {
    let parsed: GetTransactionsRequest =
        serde_json::from_str(r#"{"scope":"orders"}"#).expect("valid");
    assert_eq!(parsed.scope, TransactionsScope::Orders);
    let _err = serde_json::from_str::<GetTransactionsRequest>(r#"{"scope":"orders","extra":1}"#)
        .expect_err("unknown field rejected");
}
