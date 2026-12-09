use super::OrderSubmissionJournal;
use approval_command::ports::{
    BrokerOrderRejectionReason, PreparedSubmissionRecord, SubmissionResponseRecord,
    SubmissionResponseStatus, SymbolFreezePort, SymbolFreezeStatus, UnknownOrderCause,
    UnknownOrderRetryStatus,
};
use domain::{
    AccountId, BrokerOrderId, ClientOrderId, KnownMarket, LargeOrderConfirmation, Nanosecond,
    NumericInput, OffsetSeconds, OrderSide, OrderTerms, ProposalId, Quantity,
    ResolvedOrderInstrument, Symbol, Timestamp, UnixSeconds, WholeOrderQuantity,
};

fn prepared() -> PreparedSubmissionRecord {
    let key = ClientOrderId::try_new("unknown-order").expect("주문 키");
    PreparedSubmissionRecord {
        client_order_id: key.clone(),
        proposal_id: ProposalId::new(key),
        account_id: AccountId::new(7),
        instrument: ResolvedOrderInstrument::reported_by_broker(
            Symbol::try_new("005930").expect("심볼"),
            KnownMarket::Kr,
        )
        .expect("종목"),
        terms: OrderTerms::KrMarket {
            side: OrderSide::Buy,
            quantity: WholeOrderQuantity::try_new(
                Quantity::parse(&NumericInput::try_new("1").expect("수량 입력")).expect("수량"),
            )
            .expect("정수 수량"),
        },
        large_order: LargeOrderConfirmation::NotRequired,
        prepared_at: Timestamp::from_parts(
            UnixSeconds::new(100),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각"),
    }
}

#[test]
fn only_unknown_responses_lock_the_account_symbol_until_settlement() {
    let order = prepared();
    let unknown = SubmissionResponseRecord {
        client_order_id: order.client_order_id.clone(),
        recorded_at: order.prepared_at,
        status: SubmissionResponseStatus::Unknown {
            cause: UnknownOrderCause::Transport,
            retry: UnknownOrderRetryStatus::Eligible,
        },
    };
    let broker_id = BrokerOrderId::try_new("received").expect("접수 번호");
    for status in [
        SubmissionResponseStatus::Accepted {
            broker_order_id: broker_id,
        },
        SubmissionResponseStatus::Rejected {
            reason: BrokerOrderRejectionReason::InvalidRequest,
        },
    ] {
        let journal = OrderSubmissionJournal::new();
        journal.record_prepared(&order);
        assert_eq!(journal.pending().len(), 0);
        assert_eq!(journal.record_outcome(&unknown), None);
        let freeze = |account| {
            tauri::async_runtime::block_on(
                journal.freeze().freeze_status(&account, &order.instrument),
            )
        };
        assert_eq!(
            freeze(order.account_id.clone()),
            Ok(SymbolFreezeStatus::Frozen)
        );
        assert_eq!(freeze(AccountId::new(8)), Ok(SymbolFreezeStatus::Unfrozen));
        let pending = journal.pending();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].2.sent_at, order.prepared_at);
        assert_eq!(pending[0].2.terms, order.terms);
        let tracked = journal.record_outcome(&SubmissionResponseRecord {
            status: status.clone(),
            ..unknown.clone()
        });
        let expected = match status {
            SubmissionResponseStatus::Accepted { broker_order_id } => {
                Some((order.account_id.clone(), broker_order_id))
            }
            SubmissionResponseStatus::Rejected { .. }
            | SubmissionResponseStatus::Unknown { .. } => None,
        };
        assert_eq!(tracked, expected);
        assert_eq!(journal.pending().len(), 0);
        assert_eq!(
            freeze(order.account_id.clone()),
            Ok(SymbolFreezeStatus::Unfrozen)
        );
    }
}

pub(crate) fn pending_order(journal: &OrderSubmissionJournal) -> PreparedSubmissionRecord {
    let order = prepared();
    journal.record_prepared(&order);
    let tracked = journal.record_outcome(&SubmissionResponseRecord {
        client_order_id: order.client_order_id.clone(),
        recorded_at: order.prepared_at,
        status: SubmissionResponseStatus::Unknown {
            cause: UnknownOrderCause::Transport,
            retry: UnknownOrderRetryStatus::Eligible,
        },
    });
    assert_eq!(tracked, None);
    order
}
