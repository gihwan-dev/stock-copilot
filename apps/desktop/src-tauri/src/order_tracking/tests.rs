use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use application::EventBusBuilder;
use approval_command::ports::{
    PreparedSubmissionRecord, SubmissionResponseRecord, SubmissionResponseStatus,
};
use domain::{
    AccountId, BrokerOrderId, ClientOrderId, ClosedOrderCompleteness, ClosedOrderIncomplete,
    CommonShare, Currency, DisplayInstrumentName, DomainEvent, DomainEventKind, InstrumentId,
    KoreanMasterDetail, LargeOrderConfirmation, LiquidationTrading, ListingStatus,
    LocalSubmissionResult, MasterCode, MasterInstrument, MasterInstrumentRow, MasterSecurityType,
    Nanosecond, NumericInput, NxtTrading, OffsetSeconds, OpenOrderCoverage, OrderSide, OrderTerms,
    Price, ProposalId, Quantity, Symbol, TimeInterval, Timestamp, TradingSuspension, UnixSeconds,
    WholeOrderQuantity,
};

use super::{
    AccountSubmissionLedger, EmptyPreparedReader, HoldingsSyncSlot, HybridSubmissionLedger,
    LoadedOrderHistory, ObservedReconciliation, OrderSubmissionJournal, OrderTrackingBackend,
    OrderTrackingSlot, OrderTrackingSubscriber, PreparedSubmission, PreparedSubmissionReader,
    RefreshHealth, TrackingRefreshSummary, combine_refresh_health, order_tracking_event_kinds,
};
use crate::holdings_link::HoldingsSync;
use crate::ipc::error::{IpcError, IpcErrorKind};
use crate::ipc::state::BoxFuture;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("timestamp")
}

fn samsung_master() -> MasterInstrument {
    MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new("KOSPI").expect("market"),
        symbol: Symbol::try_new("005930").expect("sym"),
        instrument_id: InstrumentId::try_new("kr-005930").expect("id"),
        name: DisplayInstrumentName::try_new("예시전자").expect("name"),
        security_type: MasterSecurityType::from_code(MasterCode::try_new("STOCK").expect("type")),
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

fn prepared_for(
    account_id: i64,
    client_id: &str,
    qty: &str,
    prepared_at: Timestamp,
) -> PreparedSubmissionRecord {
    let client_order_id = ClientOrderId::try_new(client_id).expect("cid");
    let quantity = WholeOrderQuantity::try_new(
        Quantity::parse(&NumericInput::try_new(qty).expect("q")).expect("qty"),
    )
    .expect("whole");
    let price = domain::KrOrderPrice::try_new(
        Price::parse(&NumericInput::try_new("71200").expect("p"), Currency::Krw).expect("price"),
    )
    .expect("kr price");
    PreparedSubmissionRecord {
        proposal_id: ProposalId::new(client_order_id.clone()),
        client_order_id,
        account_id: AccountId::new(account_id),
        instrument: samsung_master().order_instrument().expect("inst"),
        terms: OrderTerms::KrLimit {
            side: OrderSide::Buy,
            quantity,
            price,
        },
        large_order: LargeOrderConfirmation::NotRequired,
        prepared_at,
    }
}

struct StoredReader(Vec<PreparedSubmission>);

impl PreparedSubmissionReader for StoredReader {
    fn load_prepared<'a>(
        &'a self,
        account: &'a AccountId,
        _window: TimeInterval,
    ) -> BoxFuture<'a, Result<Vec<PreparedSubmission>, application::SystemPortError>> {
        let rows = self
            .0
            .iter()
            .filter(|row| &row.account_id == account)
            .cloned()
            .collect();
        Box::pin(std::future::ready(Ok(rows)))
    }
}

struct CountingHoldingsSync(AtomicUsize);

impl HoldingsSync for CountingHoldingsSync {
    fn sync(&self) -> BoxFuture<'_, ()> {
        let _prev = self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(std::future::ready(()))
    }
}

struct StubTracking;

impl OrderTrackingBackend for StubTracking {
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

    fn load_order_history(&self) -> BoxFuture<'_, Result<LoadedOrderHistory, IpcError>> {
        Box::pin(std::future::ready(Err(IpcError {
            kind: IpcErrorKind::NoData,
        })))
    }

    fn shutdown(&self) {}
}

fn stored_submission(
    account_id: i64,
    client_id: &str,
    result: LocalSubmissionResult,
) -> PreparedSubmission {
    let record = prepared_for(account_id, client_id, "2", at(1_795_566_400));
    PreparedSubmission {
        client_order_id: record.client_order_id,
        account_id: record.account_id,
        instrument: record.instrument,
        terms: record.terms,
        prepared_at: record.prepared_at,
        result,
    }
}

#[test]
fn hybrid_ledger_filters_by_account_and_preserves_persisted_outcomes() {
    tauri::async_runtime::block_on(async {
        let journal = Arc::new(OrderSubmissionJournal::new());
        journal.record_prepared(&prepared_for(7, "cli-live-7", "3", at(1_795_566_500)));
        journal.record_prepared(&prepared_for(99, "cli-live-99", "4", at(1_795_566_500)));
        let live_bid = BrokerOrderId::try_new("ord-live").expect("bid");
        let tracked = journal.record_outcome(&SubmissionResponseRecord {
            client_order_id: ClientOrderId::try_new("cli-live-7").expect("cid"),
            recorded_at: at(1_795_566_510),
            status: SubmissionResponseStatus::Accepted {
                broker_order_id: live_bid.clone(),
            },
        });
        assert_eq!(tracked, Some((AccountId::new(7), live_bid.clone())));
        let stored = StoredReader(vec![
            stored_submission(7, "cli-stored-rej", LocalSubmissionResult::Rejected),
            stored_submission(99, "cli-stored-99", LocalSubmissionResult::Unknown),
        ]);
        let ledger = HybridSubmissionLedger::new(Arc::new(stored), Arc::clone(&journal));
        let window = TimeInterval::try_new(at(1_795_566_000), at(1_795_567_000)).expect("window");
        let rows7 = ledger
            .submissions_for_account(&AccountId::new(7), window)
            .await
            .expect("rows7");
        assert_eq!(rows7.len(), 2);
        assert_eq!(
            rows7
                .iter()
                .find(|row| row.client_order_id.as_str() == "cli-live-7")
                .expect("live")
                .result,
            LocalSubmissionResult::Accepted(live_bid)
        );
        assert_eq!(
            rows7
                .iter()
                .find(|row| row.client_order_id.as_str() == "cli-stored-rej")
                .expect("rejected")
                .result,
            LocalSubmissionResult::Rejected
        );
        let rows99 = ledger
            .submissions_for_account(&AccountId::new(99), window)
            .await
            .expect("rows99");
        assert_eq!(rows99.len(), 2);
        assert!(
            rows99
                .iter()
                .all(|row| row.client_order_id.as_str().ends_with("99"))
        );
        let empty = HybridSubmissionLedger::new(Arc::new(EmptyPreparedReader), journal);
        assert_eq!(
            empty
                .submissions_for_account(&AccountId::new(7), window)
                .await
                .expect("live only")
                .len(),
            1
        );
    });
}

#[test]
fn combine_refresh_health_exposes_incomplete_open_or_closed_coverage() {
    let incomplete_closed =
        ClosedOrderCompleteness::Incomplete(ClosedOrderIncomplete::MissingPages);
    assert_eq!(
        combine_refresh_health(
            OpenOrderCoverage::Complete,
            ClosedOrderCompleteness::Complete,
            RefreshHealth::Complete,
        ),
        RefreshHealth::Complete
    );
    assert_eq!(
        combine_refresh_health(
            OpenOrderCoverage::Incomplete,
            ClosedOrderCompleteness::Complete,
            RefreshHealth::Complete,
        ),
        RefreshHealth::PartialFailure
    );
    assert_eq!(
        combine_refresh_health(
            OpenOrderCoverage::Complete,
            incomplete_closed,
            RefreshHealth::Complete,
        ),
        RefreshHealth::PartialFailure
    );
    assert_eq!(
        combine_refresh_health(
            OpenOrderCoverage::Complete,
            ClosedOrderCompleteness::Complete,
            RefreshHealth::PartialFailure,
        ),
        RefreshHealth::PartialFailure
    );
}

#[test]
fn order_tracking_subscriber_triggers_holdings_sync_on_order_filled() {
    tauri::async_runtime::block_on(async {
        let tracking_slot = OrderTrackingSlot::default();
        tracking_slot.bind(Arc::new(StubTracking));
        let sync_slot = HoldingsSyncSlot::default();
        let sync = Arc::new(CountingHoldingsSync(AtomicUsize::new(0)));
        sync_slot.bind(Arc::<CountingHoldingsSync>::clone(&sync));

        let mut builder = EventBusBuilder::default();
        builder.subscribe(
            order_tracking_event_kinds(),
            OrderTrackingSubscriber::new(tracking_slot).with_holdings_sync(Arc::new(sync_slot)),
        );
        let bus = builder.build();

        let _delivered = bus.publish(DomainEvent::OrderFilled(AccountId::new(7)));
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while sync.0.load(Ordering::SeqCst) == 0 {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("holdings sync");
        assert!(sync.0.load(Ordering::SeqCst) >= 1);
        let _kinds: BTreeSet<DomainEventKind> = order_tracking_event_kinds();
    });
}
