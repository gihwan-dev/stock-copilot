use std::sync::Arc;

use application::SubmissionLedger;
use approval_command::ports::{
    PreparedSubmissionRecord, SubmissionResponseRecord, SubmissionResponseStatus,
};
use domain::{
    AccountId, BrokerOrderId, ClientOrderId, CommonShare, Currency, DisplayInstrumentName,
    InstrumentId, KoreanMasterDetail, LargeOrderConfirmation, LiquidationTrading, ListingStatus,
    LocalSubmissionResult, MasterCode, MasterInstrument, MasterInstrumentRow, MasterSecurityType,
    Nanosecond, NumericInput, NxtTrading, OffsetSeconds, OrderSide, OrderTerms, Price, ProposalId,
    Quantity, Symbol, TimeInterval, Timestamp, TradingSuspension, UnixSeconds, WholeOrderQuantity,
};

use super::{
    EmptyPreparedReader, HybridSubmissionLedger, OrderSubmissionJournal, PreparedSubmission,
    PreparedSubmissionReader,
};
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

fn prepared(client_id: &str, qty: &str, prepared_at: Timestamp) -> PreparedSubmissionRecord {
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
        account_id: AccountId::new(7),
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
    fn load_prepared(
        &self,
        _window: TimeInterval,
    ) -> BoxFuture<'_, Result<Vec<PreparedSubmission>, application::SystemPortError>> {
        let rows = self.0.clone();
        Box::pin(std::future::ready(Ok(rows)))
    }
}

#[test]
fn hybrid_ledger_merges_stored_prepared_rows_with_live_journal_outcomes() {
    tauri::async_runtime::block_on(async {
        let journal = Arc::new(OrderSubmissionJournal::new());
        let live_record = prepared("cli-live", "3", at(1_795_566_500));
        journal.record_prepared(&live_record);
        let tracked = journal.record_outcome(&SubmissionResponseRecord {
            client_order_id: ClientOrderId::try_new("cli-live").expect("cid"),
            recorded_at: at(1_795_566_510),
            status: SubmissionResponseStatus::Accepted {
                broker_order_id: BrokerOrderId::try_new("ord-live").expect("bid"),
            },
        });
        assert_eq!(
            tracked,
            Some((
                AccountId::new(7),
                BrokerOrderId::try_new("ord-live").expect("bid")
            ))
        );
        let stored_record = prepared("cli-stored", "2", at(1_795_566_400));
        let stored = StoredReader(vec![PreparedSubmission {
            client_order_id: stored_record.client_order_id,
            account_id: stored_record.account_id,
            instrument: stored_record.instrument,
            terms: stored_record.terms,
            prepared_at: stored_record.prepared_at,
        }]);
        let ledger = HybridSubmissionLedger::new(Arc::new(stored), Arc::clone(&journal));
        let window = TimeInterval::try_new(at(1_795_566_000), at(1_795_567_000)).expect("window");
        let rows = ledger.submissions_between(window).await.expect("rows");
        assert_eq!(rows.len(), 2);
        let live = rows
            .iter()
            .find(|row| row.client_order_id.as_str() == "cli-live")
            .expect("live");
        assert_eq!(
            live.result,
            LocalSubmissionResult::Accepted(BrokerOrderId::try_new("ord-live").expect("bid"))
        );
        let persisted = rows
            .iter()
            .find(|row| row.client_order_id.as_str() == "cli-stored")
            .expect("stored");
        assert_eq!(persisted.result, LocalSubmissionResult::Unknown);

        let empty = HybridSubmissionLedger::new(Arc::new(EmptyPreparedReader), journal);
        let live_only = empty.submissions_between(window).await.expect("live only");
        assert_eq!(live_only.len(), 1);
    });
}
