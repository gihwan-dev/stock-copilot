#[cfg(test)]
mod tests {
    use domain::{
        BuyingPower, CalendarDate, CalendarYear, ConfirmedFlowPeriod, CostBasisMethod, Currency,
        DayNumber, FlowDirection, InstrumentId, LotCost, LotError, LotIdentity, LotListing, Market,
        MarketCalendar, MarketSession, Money, MonthNumber, Nanosecond, NumericInput, OffsetSeconds,
        Portfolio, Ratio, SavedConfirmedFlowPeriod, SavedCostPool, SavedExternalFlow, SavedLotBook,
        SavedSnapshotPosition, SavedValuationSnapshot, SessionData, SessionInformation,
        SettlementWindow, ShareQuantity, SnapshotCalendar, SnapshotError, Symbol, TimeInterval,
        Timestamp, UnixSeconds, ValuationDayResult, ValuationSnapshot,
    };
    use std::collections::BTreeSet;

    const BASE_SECONDS: i64 = 1_772_323_200;

    fn money(text: &str, currency: Currency) -> Money {
        Money::parse(&NumericInput::try_new(text).expect("입력"), currency).expect("금액")
    }
    fn march(day: u8) -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(2026),
            MonthNumber::new(3),
            DayNumber::new(day),
        )
        .expect("날짜")
    }
    fn seoul(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(32_400),
        )
        .expect("시각")
    }
    fn day_seconds(day: u8) -> i64 {
        BASE_SECONDS
            .checked_add(
                i64::from(day)
                    .checked_sub(1)
                    .expect("일")
                    .checked_mul(86_400)
                    .expect("초"),
            )
            .expect("시각")
    }
    fn session(day: u8, market: &Market) -> MarketSession {
        let start = seoul(day_seconds(day));
        let end = seoul(day_seconds(day).checked_add(3600).expect("끝"));
        let regular = Some(
            SessionData::try_new(TimeInterval::try_new(start, end).expect("구간"), None)
                .expect("세션"),
        );
        let information = match market {
            Market::Kr => SessionInformation::Kr {
                pre_market: None,
                regular_market: regular,
                after_market: None,
            },
            Market::Us | Market::Unknown(_) => SessionInformation::Us {
                day_market: None,
                pre_market: None,
                regular_market: regular,
                after_market: None,
            },
        };
        MarketSession::try_new(march(day), information).expect("시장 세션")
    }
    fn calendar(day: u8, market: &Market) -> MarketCalendar {
        MarketCalendar::try_new(
            session(day.checked_sub(1).expect("전날"), market),
            session(day, market),
            session(day.checked_add(1).expect("다음날"), market),
        )
        .expect("달력")
    }
    fn snapshot(day: u8) -> ValuationSnapshot {
        let kr = calendar(day, &Market::Kr);
        let us = calendar(day, &Market::Us);
        let calendar = SnapshotCalendar::new(&kr, &us).expect("스냅숏 달력");
        let at = seoul(day_seconds(day).checked_add(7200).expect("평가 시각"));
        let portfolio = Portfolio::new(
            Vec::new(),
            BuyingPower::new(money("1000", Currency::Krw), at),
            BuyingPower::new(money("0", Currency::Usd), at),
        )
        .expect("포트폴리오");
        ValuationSnapshot::observe(&calendar, &portfolio.evaluate(None), at, None).expect("스냅숏")
    }
    fn window() -> SettlementWindow {
        SettlementWindow::try_new(march(2), march(9)).expect("기간")
    }
    fn flow(day: u8, currency: Currency) -> SavedExternalFlow {
        SavedExternalFlow {
            date: march(day),
            transaction_time: Some(seoul(day_seconds(day))),
            exchange_rate: Some(
                Ratio::parse(&NumericInput::try_new("1300").expect("입력")).expect("환율"),
            ),
            direction: FlowDirection::Inflow,
            amount: money("10", currency),
        }
    }
    fn period(currency: Currency) -> SavedConfirmedFlowPeriod {
        SavedConfirmedFlowPeriod {
            window: window(),
            currency,
            flows: vec![
                flow(3, currency),
                SavedExternalFlow {
                    direction: FlowDirection::Outflow,
                    ..flow(4, currency)
                },
            ],
        }
    }
    fn book() -> SavedLotBook {
        SavedLotBook {
            identity: LotIdentity::new(
                InstrumentId::try_new("sample").expect("식별자"),
                Symbol::try_new("005930").expect("심볼"),
                Market::Kr,
                Currency::Krw,
            ),
            method: CostBasisMethod::Fifo,
            lots: Vec::new(),
            pool: SavedCostPool {
                quantity: ShareQuantity::zero(),
                cost: LotCost::Known(money("0", Currency::Krw)),
            },
            realized: LotCost::Known(money("0", Currency::Krw)),
            realizations: Vec::new(),
            listing: LotListing::Listed,
            applied: BTreeSet::new(),
            fractional: Vec::new(),
            deliveries: Vec::new(),
            assumptions: BTreeSet::new(),
            reserved: BTreeSet::new(),
        }
    }
    fn full_saved() -> SavedValuationSnapshot {
        let at = seoul(day_seconds(5));
        SavedValuationSnapshot {
            buying_power: Some((
                BuyingPower::new(money("1000", Currency::Krw), at),
                BuyingPower::new(money("5", Currency::Usd), at),
            )),
            periods: Some((period(Currency::Krw), period(Currency::Usd))),
            reported_krw: Ok(money("1000", Currency::Krw)),
            reported_usd: Ok(money("0", Currency::Usd)),
            positions: vec![
                SavedSnapshotPosition {
                    instrument: InstrumentId::try_new("sample").expect("식별자"),
                    book: Ok(book()),
                    candle: None,
                    value: Ok(money("0", Currency::Krw)),
                },
                SavedSnapshotPosition {
                    instrument: InstrumentId::try_new("other").expect("식별자"),
                    book: Err(LotError::MissingData),
                    candle: None,
                    value: Err(SnapshotError::MissingPrice),
                },
            ],
            ..snapshot(5).saved_state()
        }
    }

    #[test]
    fn observed_snapshot_round_trips_through_saved_state() {
        let original = snapshot(5);
        let saved = original.saved_state();
        let restored = ValuationSnapshot::restore_from_saved_state(saved.clone()).expect("복원");
        assert_eq!(restored, original);
        assert_eq!(restored.saved_state(), saved);
    }

    #[test]
    fn snapshot_with_periods_positions_and_buying_power_round_trips() {
        let saved = full_saved();
        let restored = ValuationSnapshot::restore_from_saved_state(saved.clone()).expect("복원");
        assert_eq!(restored.saved_state(), saved);
    }

    #[test]
    fn snapshot_rejects_record_before_valuation() {
        let saved = snapshot(5).saved_state();
        assert_eq!(
            ValuationSnapshot::restore_from_saved_state(SavedValuationSnapshot {
                recorded_at: seoul(day_seconds(5)),
                ..saved
            }),
            Err(SnapshotError::WrongPeriod)
        );
    }

    #[test]
    fn snapshot_rejects_each_amount_in_the_wrong_currency() {
        let saved = full_saved();
        let krw = Ok(money("1", Currency::Krw));
        let usd = Ok(money("1", Currency::Usd));
        let at = seoul(day_seconds(5));
        let cases = [
            SavedValuationSnapshot {
                stock_krw: usd,
                ..saved.clone()
            },
            SavedValuationSnapshot {
                stock_usd: krw,
                ..saved.clone()
            },
            SavedValuationSnapshot {
                cash_krw: usd,
                ..saved.clone()
            },
            SavedValuationSnapshot {
                cash_usd: krw,
                ..saved.clone()
            },
            SavedValuationSnapshot {
                reported_krw: usd,
                ..saved.clone()
            },
            SavedValuationSnapshot {
                reported_usd: krw,
                ..saved.clone()
            },
            SavedValuationSnapshot {
                buying_power: Some((
                    BuyingPower::new(money("1", Currency::Usd), at),
                    BuyingPower::new(money("1", Currency::Usd), at),
                )),
                ..saved.clone()
            },
            SavedValuationSnapshot {
                buying_power: Some((
                    BuyingPower::new(money("1", Currency::Krw), at),
                    BuyingPower::new(money("1", Currency::Krw), at),
                )),
                ..saved.clone()
            },
            SavedValuationSnapshot {
                periods: Some((period(Currency::Usd), period(Currency::Usd))),
                ..saved.clone()
            },
            SavedValuationSnapshot {
                periods: Some((period(Currency::Krw), period(Currency::Krw))),
                ..saved
            },
        ];
        for input in cases {
            assert_eq!(
                ValuationSnapshot::restore_from_saved_state(input),
                Err(SnapshotError::CalendarMismatch)
            );
        }
    }

    #[test]
    fn snapshot_rejects_corrupt_flow_periods_and_position_books() {
        let saved = full_saved();
        let mut foreign_flow = period(Currency::Krw);
        foreign_flow.flows.push(flow(5, Currency::Usd));
        let mut outside_flow = period(Currency::Usd);
        outside_flow.flows.push(flow(10, Currency::Usd));
        assert_eq!(
            ValuationSnapshot::restore_from_saved_state(SavedValuationSnapshot {
                periods: Some((foreign_flow, period(Currency::Usd))),
                ..saved.clone()
            }),
            Err(SnapshotError::CalendarMismatch)
        );
        assert_eq!(
            ValuationSnapshot::restore_from_saved_state(SavedValuationSnapshot {
                periods: Some((period(Currency::Krw), outside_flow)),
                ..saved.clone()
            }),
            Err(SnapshotError::OutsideConfirmedPeriod)
        );
        let mut wrong_book = book();
        wrong_book.realized = LotCost::Known(money("1", Currency::Usd));
        assert_eq!(
            ValuationSnapshot::restore_from_saved_state(SavedValuationSnapshot {
                positions: vec![SavedSnapshotPosition {
                    instrument: InstrumentId::try_new("sample").expect("식별자"),
                    book: Ok(wrong_book),
                    candle: None,
                    value: Ok(money("0", Currency::Krw)),
                }],
                ..saved
            }),
            Err(SnapshotError::Lot(LotError::CurrencyMismatch))
        );
    }

    #[test]
    fn confirmed_flow_period_round_trips_and_rejects_each_saved_mismatch() {
        let saved = period(Currency::Krw);
        let restored = ConfirmedFlowPeriod::restore_from_saved_state(saved.clone()).expect("복원");
        assert_eq!(restored.saved_state(), saved);
        assert_eq!(restored.window(), window());
        assert_eq!(restored.currency(), Currency::Krw);
        let edges = SavedConfirmedFlowPeriod {
            flows: vec![flow(2, Currency::Krw), flow(9, Currency::Krw)],
            ..saved
        };
        assert_eq!(
            ConfirmedFlowPeriod::restore_from_saved_state(edges.clone())
                .expect("경계 복원")
                .saved_state(),
            edges
        );
        let rejected = [
            (flow(3, Currency::Usd), SnapshotError::CalendarMismatch),
            (
                flow(1, Currency::Krw),
                SnapshotError::OutsideConfirmedPeriod,
            ),
            (
                flow(10, Currency::Krw),
                SnapshotError::OutsideConfirmedPeriod,
            ),
        ];
        for (item, error) in rejected {
            assert_eq!(
                ConfirmedFlowPeriod::restore_from_saved_state(SavedConfirmedFlowPeriod {
                    flows: vec![item],
                    ..saved
                }),
                Err(error)
            );
        }
    }

    #[test]
    fn valuation_day_result_keeps_matching_or_failed_days_and_rejects_other_dates() {
        let snapshot = snapshot(5);
        let date = snapshot.settlement_date();
        let kept = ValuationDayResult::restore_from_saved_state(date, Ok(snapshot.clone()))
            .expect("같은 날");
        assert_eq!(kept.date(), date);
        assert_eq!(kept.result(), Ok(&snapshot));
        let failed =
            ValuationDayResult::restore_from_saved_state(march(20), Err(SnapshotError::ClosedDay))
                .expect("실패한 날");
        assert_eq!(failed.date(), march(20));
        assert_eq!(failed.result(), Err(&SnapshotError::ClosedDay));
        assert_eq!(
            ValuationDayResult::restore_from_saved_state(march(20), Ok(snapshot)),
            Err(SnapshotError::WrongPeriod)
        );
    }
}
