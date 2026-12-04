#[cfg(test)]
mod tests {
    use domain::{
        AccountId, AssetClass, AssetClassCode, BuyingPower, CalendarDate, Cancellation, Candle,
        CandleObservation, CandlePeriod, CandleStatus, CandleTime, CashAnchor, CashUnavailable,
        CompleteTransactionResponse, CompletionAttestation, Currency, DayFx, FxPair, FxRate,
        FxRateKind, FxSource, InstrumentId, LedgerEvidence, LotIdentity, Market, MarketCalendar,
        MarketSession, Money, Nanosecond, NumericInput, OffsetSeconds, Ohlcv, PerformanceSpan,
        Price, PriceAdjustment, Quantity, SessionData, SessionInformation, SettledRowSet,
        Settlement, SettlementWindow, SnapshotCalendar, SnapshotError, SnapshotInstrumentHistory,
        SpanSeconds, StoredTransaction, Symbol, TimeInterval, TimeSpan, Timestamp, Transaction,
        TransactionBatch, TransactionData, TransactionFilter, TransactionKind, UnixSeconds,
        ValuationPriceEvidence, WindowDay, WindowLedger, anchored_window_ledger,
        day_price_evidence, derived_window_ledger, last_valuation_date, performance_window,
        recompute_window_day, recompute_window_day_with_fallback,
    };

    const MAX_AMOUNT: &str = "79228162514264337593543950335";
    const LAST_UTC_SECOND: i64 = 253_402_300_799;

    fn at(day: i64, hour: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(
                day.checked_sub(1)
                    .and_then(|value| value.checked_mul(86_400))
                    .and_then(|value| value.checked_add(hour.checked_mul(3_600)?))
                    .expect("시각"),
            ),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각")
    }

    fn date(day: i64) -> CalendarDate {
        at(day, 0).offset_calendar_date()
    }

    fn money(text: &str, currency: Currency) -> Money {
        Money::parse(&NumericInput::try_new(text).expect("입력"), currency).expect("금액")
    }

    fn regular(day: i64) -> SessionData {
        SessionData::try_new(
            TimeInterval::try_new(at(day, 0), at(day, 1)).expect("구간"),
            None,
        )
        .expect("장")
    }

    fn session(
        day: i64,
        market: &Market,
        regular: Option<SessionData>,
        after: Option<SessionData>,
    ) -> MarketSession {
        let info = match market {
            Market::Kr => SessionInformation::Kr {
                pre_market: None,
                regular_market: regular,
                after_market: after,
            },
            Market::Us | Market::Unknown(_) => SessionInformation::Us {
                day_market: None,
                pre_market: None,
                regular_market: regular,
                after_market: after,
            },
        };
        MarketSession::try_new(date(day), info).expect("세션")
    }

    fn market_calendar(day: i64, market: &Market, today: MarketSession) -> MarketCalendar {
        MarketCalendar::try_new(
            session(
                day.checked_sub(1).expect("전일"),
                market,
                Some(regular(day.checked_sub(1).expect("전일"))),
                None,
            ),
            today,
            session(
                day.checked_add(1).expect("후일"),
                market,
                Some(regular(day.checked_add(1).expect("후일"))),
                None,
            ),
        )
        .expect("달력")
    }

    fn calendar_with(day: i64, kr_today: MarketSession) -> SnapshotCalendar {
        SnapshotCalendar::new(
            &market_calendar(day, &Market::Kr, kr_today),
            &market_calendar(
                day,
                &Market::Us,
                session(day, &Market::Us, Some(regular(day)), None),
            ),
        )
        .expect("평가 달력")
    }

    fn calendar(day: i64) -> SnapshotCalendar {
        calendar_with(day, session(day, &Market::Kr, Some(regular(day)), None))
    }

    fn tx(kind: TransactionKind, currency: Currency, day: i64, amount: &str) -> Transaction {
        Transaction::try_new(TransactionData {
            kind,
            market: match currency {
                Currency::Krw => Market::Kr,
                Currency::Usd => Market::Us,
            },
            currency,
            symbol: None,
            asset_class: None,
            isin: None,
            quantity: None,
            filled_price: None,
            amount: Some(money(amount, currency)),
            commission: money("0", currency),
            tax: money("0", currency),
            net_amount: Some(money(amount, currency)),
            exchange_rate: None,
            settlement_date: date(day),
            settlement: Settlement::Settled,
            transaction_time: Some(at(day, 1)),
            cancellation: Cancellation::Regular,
        })
        .expect("거래")
    }

    fn set(rows: Vec<Transaction>) -> SettledRowSet {
        SettledRowSet::try_restore(
            AccountId::new(1),
            rows.into_iter()
                .map(|value| {
                    StoredTransaction::try_restore(value, at(900_000, 0), None).expect("저장")
                })
                .collect(),
            TransactionBatch::try_new(vec![]).expect("목록"),
            Some(at(900_000, 0)),
        )
        .expect("행 집합")
    }

    fn evidence(rows: &SettledRowSet, period: SettlementWindow) -> LedgerEvidence {
        let selected = rows
            .active_settled_rows()
            .map(StoredTransaction::transaction)
            .filter(|value| {
                value.data().settlement_date >= period.from()
                    && value.data().settlement_date <= period.to()
            })
            .cloned()
            .collect();
        LedgerEvidence::from_complete_response(
            CompleteTransactionResponse::after_last_page_without_quarantine(
                rows.account_id().clone(),
                period,
                TransactionFilter::all(),
                TransactionBatch::try_new(selected).expect("목록"),
                CompletionAttestation::AllPagesAndAllMatchingPendingReceived,
            )
            .expect("완전 응답"),
        )
        .expect("증거")
    }

    fn window(from: i64, to: i64) -> SettlementWindow {
        SettlementWindow::try_new(date(from), date(to)).expect("기간")
    }

    fn fx(time: Timestamp, value: &str) -> FxRate {
        quoted(time, value, FxRateKind::Mid)
    }

    fn quoted(time: Timestamp, value: &str, kind: FxRateKind) -> FxRate {
        FxRate::parse(
            &NumericInput::try_new(value).expect("입력"),
            FxPair::UsdKrw,
            kind,
            TimeInterval::try_new(
                time,
                time.checked_add(
                    TimeSpan::try_new(SpanSeconds::new(3_600), Nanosecond::new(0)).expect("기간"),
                )
                .expect("끝"),
            )
            .expect("구간"),
            FxSource::TossOpenApi,
        )
        .expect("환율")
    }

    fn candle(day: i64, value: &str, status: CandleStatus) -> Candle {
        let item = Price::try_new(money(value, Currency::Krw)).expect("가격");
        Candle::try_new(
            InstrumentId::try_new("A").expect("ID"),
            CandleTime::try_new(at(day, 0), CandlePeriod::Daily).expect("봉 시각"),
            PriceAdjustment::Raw,
            Ohlcv::try_new(
                item,
                item,
                item,
                item,
                Quantity::parse(&NumericInput::try_new("0").expect("입력")).expect("거래량"),
            )
            .expect("OHLC"),
            CandleObservation::new(at(20, 0), status),
        )
        .expect("봉")
    }

    fn history(candles: Vec<Candle>) -> SnapshotInstrumentHistory {
        SnapshotInstrumentHistory::new(
            LotIdentity::new(
                InstrumentId::try_new("A").expect("ID"),
                Symbol::try_new("A").expect("심볼"),
                Market::Kr,
                Currency::Krw,
            ),
            Vec::new(),
            candles,
        )
        .expect("이력")
    }

    fn krw_price(value: &str) -> Price {
        Price::try_new(money(value, Currency::Krw)).expect("가격")
    }

    #[test]
    fn every_span_ends_on_the_last_valued_day_and_the_last_instant_has_no_day() {
        let half = performance_window(at(400, 8), PerformanceSpan::SixMonths).expect("기간");
        assert_eq!((half.from(), half.to()), (date(218), date(400)));
        let quarter = performance_window(at(400, 8), PerformanceSpan::ThreeMonths).expect("기간");
        assert_eq!(quarter.from(), date(309));
        let last = Timestamp::from_parts(
            UnixSeconds::new(LAST_UTC_SECOND),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("상한");
        let Err(SnapshotError::Time(_date)) = last_valuation_date(last) else {
            panic!("마지막 시각은 날짜가 없다");
        };
        let Err(SnapshotError::Time(_window)) = performance_window(last, PerformanceSpan::OneMonth)
        else {
            panic!("마지막 시각은 기간이 없다");
        };
    }

    #[test]
    fn window_ledgers_expose_the_reconstructed_ledger() {
        let rows = set(vec![tx(TransactionKind::Deposit, Currency::Krw, 2, "1000")]);
        let span = window(2, 6);
        let ledger =
            derived_window_ledger(&rows, span, Currency::Krw, evidence(&rows, span), at(20, 0))
                .expect("원장");
        assert_eq!(ledger.ledger().currency(), Currency::Krw);
        assert_eq!(ledger.period().window(), span);
    }

    #[test]
    fn reported_cash_must_be_usable_and_in_the_ledger_currency() {
        let rows = set(vec![tx(TransactionKind::Deposit, Currency::Krw, 2, "1000")]);
        let span = window(2, 6);
        assert_eq!(
            anchored_window_ledger(
                &rows,
                span,
                Currency::Krw,
                evidence(&rows, span),
                BuyingPower::new(money("-1", Currency::Krw), at(20, 0)),
            ),
            Err(CashUnavailable::InvalidReportedCash)
        );
        assert_eq!(
            anchored_window_ledger(
                &rows,
                span,
                Currency::Krw,
                evidence(&rows, span),
                BuyingPower::new(money("1000", Currency::Usd), at(20, 0)),
            ),
            Err(CashUnavailable::CurrencyMismatch)
        );
    }

    #[test]
    fn price_evidence_carries_holidays_waits_for_the_close_and_skips_unfinished_candles() {
        let full = history(vec![
            candle(4, "50", CandleStatus::Finalized),
            candle(5, "55", CandleStatus::Finalized),
        ]);
        assert_eq!(
            day_price_evidence(calendar(5), &full, at(5, 0)),
            Ok(ValuationPriceEvidence::AwaitingSession {
                price: krw_price("50"),
                date: date(4),
            })
        );
        let holiday = calendar_with(5, session(5, &Market::Kr, None, None));
        assert_eq!(
            day_price_evidence(holiday, &full, at(5, 7)),
            Ok(ValuationPriceEvidence::HolidayCarry {
                price: krw_price("50"),
                date: date(4),
            })
        );
        let missing = calendar_with(5, session(5, &Market::Kr, None, Some(regular(5))));
        assert_eq!(
            day_price_evidence(missing, &full, at(5, 7)),
            Err(SnapshotError::MissingPrice)
        );
        let unfinished = history(vec![
            candle(4, "50", CandleStatus::Finalized),
            candle(5, "55", CandleStatus::InProgress),
        ]);
        assert_eq!(
            day_price_evidence(calendar(5), &unfinished, at(5, 7)),
            Err(SnapshotError::MissingPrice)
        );
    }

    fn changed(row: &Transaction, change: impl FnOnce(&mut TransactionData)) -> Transaction {
        let mut data = row.data().clone();
        change(&mut data);
        Transaction::try_new(data).expect("바뀐 거래")
    }

    fn unclassified(day: i64) -> Transaction {
        changed(
            &tx(TransactionKind::Deposit, Currency::Krw, day, "10"),
            |data| {
                data.asset_class = Some(AssetClass::new(
                    AssetClassCode::try_new("FUTURE").expect("코드"),
                ));
            },
        )
    }

    fn krw_cash(value: &str) -> BuyingPower {
        BuyingPower::new(money(value, Currency::Krw), at(20, 0))
    }

    #[test]
    fn an_unclassified_cash_row_blocks_both_ledgers_wherever_it_settles() {
        let deposit = tx(TransactionKind::Deposit, Currency::Krw, 2, "1000");
        let span = window(4, 6);
        for rows in [
            set(vec![deposit.clone(), unclassified(2)]),
            set(vec![deposit, unclassified(5)]),
        ] {
            assert_eq!(
                derived_window_ledger(&rows, span, Currency::Krw, evidence(&rows, span), at(20, 0)),
                Err(CashUnavailable::UnclassifiedRow)
            );
            assert_eq!(
                anchored_window_ledger(
                    &rows,
                    span,
                    Currency::Krw,
                    evidence(&rows, span),
                    krw_cash("1000")
                ),
                Err(CashUnavailable::UnclassifiedRow)
            );
        }
    }

    #[test]
    fn reported_cash_too_large_to_rebase_is_an_arithmetic_error() {
        let rows = set(vec![
            tx(TransactionKind::Deposit, Currency::Krw, 2, "1000"),
            tx(TransactionKind::Withdrawal, Currency::Krw, 10, "500"),
        ]);
        let span = window(2, 6);
        let Err(CashUnavailable::Arithmetic(_overflow)) = anchored_window_ledger(
            &rows,
            span,
            Currency::Krw,
            evidence(&rows, span),
            krw_cash(MAX_AMOUNT),
        ) else {
            panic!("넘침");
        };
        let (ledger, anchor) = anchored_window_ledger(
            &rows,
            span,
            Currency::Krw,
            evidence(&rows, span),
            krw_cash("700"),
        )
        .expect("원장");
        assert_eq!(anchor, CashAnchor::ReportedWithOtherFlows);
        assert_eq!(ledger.period().window(), span);
    }

    #[test]
    fn a_cancellation_inside_the_window_leaves_the_flows_uncertain() {
        let original = tx(TransactionKind::Deposit, Currency::Krw, 3, "1000");
        let cancelled = changed(&original, |data| {
            data.cancellation = Cancellation::Cancelled;
            data.settlement_date = date(5);
            data.transaction_time = Some(at(5, 2));
        });
        let rows = set(vec![original, cancelled]);
        let span = window(2, 6);
        assert_eq!(
            derived_window_ledger(&rows, span, Currency::Krw, evidence(&rows, span), at(20, 0)),
            Err(CashUnavailable::IncompleteResponse)
        );
    }

    fn stock(day: i64, symbol: &str, currency: Currency) -> Transaction {
        changed(&tx(TransactionKind::Buy, currency, day, "10"), |data| {
            data.symbol = Some(Symbol::try_new(symbol).expect("심볼"));
            data.asset_class = Some(AssetClass::Stock);
            data.quantity =
                Some(Quantity::parse(&NumericInput::try_new("1").expect("입력")).expect("수량"));
        })
    }

    fn ledgers(rows: &SettledRowSet, span: SettlementWindow) -> (WindowLedger, WindowLedger) {
        (
            derived_window_ledger(rows, span, Currency::Krw, evidence(rows, span), at(20, 0))
                .expect("원화"),
            derived_window_ledger(rows, span, Currency::Usd, evidence(rows, span), at(20, 0))
                .expect("달러"),
        )
    }

    fn day(rate: Option<FxRate>) -> WindowDay {
        WindowDay {
            calendar: calendar(5),
            fx: rate,
        }
    }

    fn finalized(days: &[(i64, &str)]) -> SnapshotInstrumentHistory {
        history(
            days.iter()
                .map(|(when, value)| candle(*when, value, CandleStatus::Finalized))
                .collect(),
        )
    }

    #[test]
    fn recomputing_a_day_skips_empty_positions_and_reports_bad_histories_or_prices() {
        let cash = set(vec![tx(TransactionKind::Deposit, Currency::Krw, 2, "1000")]);
        let (kr, us) = ledgers(&cash, window(4, 5));
        let rate = Some(fx(at(5, 7), "1300"));
        let empty = finalized(&[(4, "50"), (5, "55")]);
        let snapshot = recompute_window_day(
            &day(rate),
            &cash,
            std::slice::from_ref(&empty),
            (&kr, &us),
            at(20, 0),
        )
        .expect("빈 보유");
        assert_eq!(
            snapshot
                .account_krw_value()
                .map(|value| value.clone().into_parts().0),
            Ok(money("1000", Currency::Krw))
        );
        assert_eq!(
            recompute_window_day(
                &day(rate),
                &cash,
                &[empty.clone(), empty],
                (&kr, &us),
                at(20, 0)
            ),
            Err(SnapshotError::DuplicateInstrument)
        );
        let held = set(vec![
            tx(TransactionKind::Deposit, Currency::Krw, 2, "1000"),
            stock(3, "A", Currency::Krw),
        ]);
        let (held_kr, held_us) = ledgers(&held, window(4, 5));
        assert_eq!(
            recompute_window_day(
                &day(rate),
                &held,
                &[finalized(&[(4, "50")])],
                (&held_kr, &held_us),
                at(20, 0)
            ),
            Err(SnapshotError::MissingPrice)
        );
    }

    fn with_fallback(
        histories: &[SnapshotInstrumentHistory],
        rate: Option<FxRate>,
        fallback: Option<FxRate>,
    ) -> Result<DayFx, SnapshotError> {
        let rows = set(vec![
            tx(TransactionKind::Deposit, Currency::Krw, 2, "1000000"),
            tx(TransactionKind::Deposit, Currency::Usd, 2, "0.12"),
        ]);
        let (kr, us) = ledgers(&rows, window(4, 5));
        recompute_window_day_with_fallback(
            &day(rate),
            &rows,
            histories,
            (&kr, &us),
            (at(20, 0), fallback),
        )
        .map(|(_snapshot, used)| used)
    }

    #[test]
    fn the_fallback_rate_is_used_only_for_a_missing_rate_that_can_be_replaced() {
        let empty = finalized(&[(4, "50"), (5, "55")]);
        let earlier = Some(fx(at(4, 7), "1300"));
        assert_eq!(
            with_fallback(&[], Some(fx(at(5, 7), "1300")), None),
            Ok(DayFx::OfTheDay)
        );
        assert_eq!(
            with_fallback(&[empty.clone(), empty], None, earlier),
            Err(SnapshotError::DuplicateInstrument)
        );
        assert_eq!(
            with_fallback(&[], None, earlier),
            Ok(DayFx::StaleWithSmallDollarShare)
        );
        assert_eq!(
            with_fallback(&[], None, None),
            Err(SnapshotError::MissingFx)
        );
        assert_eq!(
            with_fallback(&[], None, Some(fx(at(6, 7), "1300"))),
            Err(SnapshotError::MissingFx)
        );
        assert_eq!(
            with_fallback(&[], None, Some(quoted(at(4, 7), "1300", FxRateKind::Buy))),
            Err(SnapshotError::InvalidFx)
        );
    }
}
