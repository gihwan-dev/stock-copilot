#[cfg(test)]
mod tests {
    use domain::{
        CalendarDate, CalendarYear, Cancellation, CorporateActionId, CostBasisMethod, Currency,
        DayNumber, DeliveryStatus, InstrumentId, IntegerText, LotAssumption, LotBook, LotCost,
        LotCostCurrency, LotError, LotIdentity, LotListing, LotTaxStatus, Market, Money,
        MonthNumber, NumericInput, Quantity, QuantityShape, SavedCorporateDelivery, SavedCostPool,
        SavedFractionalEntitlement, SavedLot, SavedLotBook, SavedLotRealization, Settlement,
        ShareQuantity, Symbol, Transaction, TransactionData, TransactionKind,
    };
    use std::collections::BTreeSet;

    fn date(day: u8) -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(2026),
            MonthNumber::new(3),
            DayNumber::new(day),
        )
        .expect("날짜")
    }
    fn money(text: &str, currency: Currency) -> Money {
        Money::parse(&NumericInput::try_new(text).expect("입력"), currency).expect("금액")
    }
    fn known(text: &str) -> LotCost {
        LotCost::Known(money(text, Currency::Krw))
    }
    fn shares(text: &str) -> ShareQuantity {
        ShareQuantity::from_quantity(
            Quantity::parse(&NumericInput::try_new(text).expect("입력")).expect("수량"),
        )
    }
    fn fraction(numerator: &str, denominator: &str) -> ShareQuantity {
        ShareQuantity::from_parts(
            &IntegerText::try_new(numerator).expect("분자"),
            &IntegerText::try_new(denominator).expect("분모"),
        )
        .expect("분수")
    }
    fn action(name: &str) -> CorporateActionId {
        CorporateActionId::new(InstrumentId::try_new(name).expect("식별자"))
    }
    fn identity() -> LotIdentity {
        LotIdentity::new(
            InstrumentId::try_new("sample").expect("식별자"),
            Symbol::try_new("005930").expect("심볼"),
            Market::Kr,
            Currency::Krw,
        )
    }
    fn transaction(kind: TransactionKind, day: u8) -> Transaction {
        Transaction::try_new(TransactionData {
            kind,
            market: Market::Kr,
            currency: Currency::Krw,
            symbol: Some(Symbol::try_new("005930").expect("심볼")),
            asset_class: None,
            isin: None,
            quantity: Some(
                Quantity::parse(&NumericInput::try_new("1").expect("입력")).expect("수량"),
            ),
            filled_price: None,
            amount: Some(money("100", Currency::Krw)),
            commission: money("0", Currency::Krw),
            tax: money("0", Currency::Krw),
            net_amount: None,
            exchange_rate: None,
            settlement_date: date(day),
            settlement: Settlement::Settled,
            transaction_time: None,
            cancellation: Cancellation::Regular,
        })
        .expect("거래")
    }
    fn saved_book() -> SavedLotBook {
        SavedLotBook {
            identity: identity(),
            method: CostBasisMethod::Fifo,
            lots: vec![
                SavedLot {
                    acquired: date(2),
                    quantity: shares("3"),
                    cost: known("300"),
                    tax_status: LotTaxStatus::Ordinary,
                },
                SavedLot {
                    acquired: date(3),
                    quantity: fraction("1", "2"),
                    cost: LotCost::Unknown,
                    tax_status: LotTaxStatus::NeedsConfirmation,
                },
            ],
            pool: SavedCostPool {
                quantity: shares("3"),
                cost: known("300"),
            },
            realized: known("20"),
            realizations: vec![SavedLotRealization {
                transaction: transaction(TransactionKind::Sell, 4),
                consumed: known("100"),
                gain: known("20"),
                assumptions: BTreeSet::from([LotAssumption::TransactionOrder]),
            }],
            listing: LotListing::Listed,
            applied: BTreeSet::from([action("split")]),
            fractional: vec![SavedFractionalEntitlement {
                action: action("split"),
                quantity: fraction("1", "3"),
                cost: known("10"),
            }],
            deliveries: vec![SavedCorporateDelivery {
                action: action("spin"),
                quantity: shares("2"),
                receipt: Some(transaction(TransactionKind::SecuritiesTransferIn, 5)),
                status: DeliveryStatus::Received,
            }],
            assumptions: BTreeSet::from([LotAssumption::ReceiptMatch]),
            reserved: BTreeSet::from([transaction(TransactionKind::Buy, 1)]),
        }
    }

    #[test]
    fn lot_book_round_trips_every_saved_part() {
        let saved = saved_book();
        let restored = LotBook::restore_from_saved_state(saved.clone()).expect("복원");
        assert_eq!(restored.saved_state(), saved);
        assert_eq!(restored.identity(), &identity());
        assert_eq!(
            restored.identity().cost_currency_kind(),
            LotCostCurrency::Trading
        );
        assert_eq!(restored.method(), CostBasisMethod::Fifo);
        assert_eq!(restored.lots().len(), 2);
        assert_eq!(restored.realizations().len(), 1);
        assert_eq!(restored.fractional_entitlements().len(), 1);
        assert_eq!(restored.deliveries().len(), 1);
        assert_eq!(restored.listing(), LotListing::Listed);
        assert_eq!(restored.realized_gain(), known("20"));
        assert_eq!(
            restored.applied_actions(),
            &BTreeSet::from([action("split")])
        );
        assert_eq!(
            restored.assumptions(),
            &BTreeSet::from([LotAssumption::ReceiptMatch])
        );
    }

    #[test]
    fn settlement_krw_book_round_trips_with_krw_costs() {
        let settlement = LotIdentity::new(
            InstrumentId::try_new("sample").expect("식별자"),
            Symbol::try_new("ABC").expect("심볼"),
            Market::Us,
            Currency::Usd,
        )
        .with_cost_currency(LotCostCurrency::SettlementKrw);
        assert_eq!(
            settlement.cost_currency_kind(),
            LotCostCurrency::SettlementKrw
        );
        let saved = SavedLotBook {
            identity: settlement,
            method: CostBasisMethod::MovingAverage,
            listing: LotListing::Delisted,
            ..saved_book()
        };
        let restored = LotBook::restore_from_saved_state(saved.clone()).expect("복원");
        assert_eq!(restored.saved_state(), saved);
    }

    #[test]
    fn lot_book_rejects_invalid_identity() {
        let wrong = LotIdentity::new(
            InstrumentId::try_new("sample").expect("식별자"),
            Symbol::try_new("005930").expect("심볼"),
            Market::Kr,
            Currency::Usd,
        );
        assert_eq!(
            LotBook::restore_from_saved_state(SavedLotBook {
                identity: wrong,
                ..saved_book()
            }),
            Err(LotError::InvalidIdentity)
        );
    }

    #[test]
    fn lot_book_rejects_cost_in_another_currency_at_every_saved_cost() {
        let usd = LotCost::Known(money("1", Currency::Usd));
        let mut pool = saved_book();
        pool.pool.cost = usd;
        let mut realized = saved_book();
        realized.realized = usd;
        let mut lot = saved_book();
        if let Some(first) = lot.lots.first_mut() {
            first.cost = usd;
        }
        let mut consumed = saved_book();
        if let Some(first) = consumed.realizations.first_mut() {
            first.consumed = usd;
        }
        let mut gain = saved_book();
        if let Some(first) = gain.realizations.first_mut() {
            first.gain = usd;
        }
        let mut fractional = saved_book();
        if let Some(first) = fractional.fractional.first_mut() {
            first.cost = usd;
        }
        let corrupted = [pool, realized, lot, consumed, gain, fractional];
        assert!(corrupted.iter().all(|saved| saved != &saved_book()));
        for saved in corrupted {
            assert_eq!(
                LotBook::restore_from_saved_state(saved),
                Err(LotError::CurrencyMismatch)
            );
        }
    }

    #[test]
    fn integer_text_accepts_canonical_digits_and_rejects_others() {
        assert_eq!(IntegerText::try_new("0").expect("영").as_str(), "0");
        assert_eq!(IntegerText::try_new("120").expect("정수").as_str(), "120");
        assert_eq!(
            IntegerText::try_new(&"9".repeat(256))
                .expect("최대 길이")
                .as_str()
                .len(),
            256
        );
        for text in ["", "012", "1.5", "-1", "1a", &"9".repeat(257)] {
            assert_eq!(IntegerText::try_new(text), Err(LotError::InvalidQuantity));
        }
    }

    #[test]
    fn share_quantity_from_parts_reduces_and_rejects_zero_denominator() {
        let half = fraction("2", "4");
        assert_eq!(half, fraction("1", "2"));
        assert_eq!(half.numerator().as_str(), "1");
        assert_eq!(half.denominator().as_str(), "2");
        assert_eq!(half.shape(), QuantityShape::Fractional);
        let whole = fraction("6", "3");
        assert_eq!(whole, shares("2"));
        assert_eq!(whole.shape(), QuantityShape::Whole);
        assert_eq!(fraction("0", "5"), ShareQuantity::zero());
        assert_eq!(
            ShareQuantity::from_parts(
                &IntegerText::try_new("1").expect("분자"),
                &IntegerText::try_new("0").expect("분모"),
            ),
            Err(LotError::InvalidRatio)
        );
    }
}
