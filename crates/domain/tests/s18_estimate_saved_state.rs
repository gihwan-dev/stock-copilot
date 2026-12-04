#[cfg(test)]
mod tests {
    use domain::{
        AdjustmentBasis, BacktestError, BacktestHorizon, BaseProbabilityBacktest,
        CalibrationEstimateId, Candle, CandleObservation, CandlePeriod, CandleStatus, CandleTime,
        CommissionRateFact, CommissionValidity, CommonShare, CostEligibleTask, CostRate, Currency,
        DailyVolatility, DisplayInstrumentName, EstimateAssignmentError, EstimateAssignments,
        EstimateConsumption, EstimateContext, EstimateCostPeriod, EstimateOutcome, EstimateTask,
        Horizon, HorizonSelection, HoursPermission, InstrumentId, KnownMarket, KoreanMasterDetail,
        LiquidationTrading, ListingStatus, Market, MasterCode, MasterInstrument,
        MasterInstrumentError, MasterInstrumentRow, MasterSecurityType, MasterTradingState,
        Nanosecond, NoEstimateTask, NoThresholds, NumericInput, NxtTrading, OffsetSeconds, Ohlcv,
        OutcomeFailure, OutcomeState, OutcomeUnavailable, Price, PriceAdjustment, Quantity, Ratio,
        RiskAppetite, SavedCostEligibleTask, SavedEstimateOutcome, SavedIssuedEstimateTask,
        SavedOutcomeAdjustment, SavedOutcomeEvidence, SavedQuoteInstrument, SavedVolatility,
        ShareCount, ShareRatio, SignalTaskKey, Symbol, TimeInterval, Timestamp, TradeCost,
        TradeTaxFact, TradingSuspension, UnixSeconds, Volatility, VolatilityError,
        VolatilitySamples,
    };

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum TestRun {
        First,
        Second,
    }

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각")
    }
    fn day(value: i64) -> Timestamp {
        at(value.checked_mul(86_400).expect("일"))
    }
    fn local(time: Timestamp) -> Timestamp {
        Timestamp::from_parts(
            time.utc_seconds(),
            time.nanosecond(),
            OffsetSeconds::new(32_400),
        )
        .expect("현지 시각")
    }
    fn local_midnight(value: i64) -> Timestamp {
        local(at(day(value)
            .utc_seconds()
            .as_i64()
            .checked_sub(32_400)
            .expect("자정")))
    }
    fn price(value: &str) -> Price {
        Price::parse(&NumericInput::try_new(value).expect("입력"), Currency::Krw).expect("가격")
    }
    fn quantity(value: &str) -> Quantity {
        Quantity::parse(&NumericInput::try_new(value).expect("입력")).expect("수량")
    }
    fn ratio(value: &str) -> Ratio {
        Ratio::parse(&NumericInput::try_new(value).expect("입력")).expect("비율")
    }
    fn kr_row(detail: Option<KoreanMasterDetail>, status: ListingStatus) -> MasterInstrumentRow {
        MasterInstrumentRow {
            listing_market: MasterCode::try_new("KOSPI").expect("시장"),
            instrument_id: InstrumentId::try_new("sample").expect("식별자"),
            symbol: Symbol::try_new("005930").expect("심볼"),
            name: DisplayInstrumentName::try_new("종목").expect("이름"),
            security_type: MasterSecurityType::from_code(
                MasterCode::try_new("STOCK").expect("유형"),
            ),
            currency: Currency::Krw,
            listing_status: status,
            common_share: CommonShare::Common,
            korean_detail: detail,
            observed_at: day(60),
        }
    }
    fn kr_detail(krx: TradingSuspension) -> KoreanMasterDetail {
        KoreanMasterDetail {
            liquidation: LiquidationTrading::Regular,
            krx,
            nxt: NxtTrading::Unsupported,
        }
    }
    fn master() -> MasterInstrument {
        MasterInstrument::try_new(kr_row(
            Some(kr_detail(TradingSuspension::Clear)),
            ListingStatus::Active,
        ))
        .expect("마스터")
    }
    fn candles() -> Vec<Candle> {
        (0_i64..61)
            .map(|index| {
                let value = price(if index % 2 == 0 { "100" } else { "103" });
                Candle::try_new(
                    InstrumentId::try_new("sample").expect("식별자"),
                    CandleTime::try_new(local_midnight(index), CandlePeriod::Daily).expect("일봉"),
                    PriceAdjustment::Adjusted(AdjustmentBasis::new(day(61))),
                    Ohlcv::try_new(value, value, value, value, quantity("10")).expect("봉 가격"),
                    CandleObservation::new(day(61), CandleStatus::Finalized),
                )
                .expect("봉")
            })
            .collect()
    }
    fn task() -> EstimateTask {
        EstimateTask::create(
            EstimateContext::new(
                master()
                    .price_observation(price("100"), local(day(60)))
                    .expect("관측"),
                day(60),
            ),
            Volatility::calculate(&candles()).expect("변동성"),
            Horizon::new(HorizonSelection::FewDays),
            HoursPermission::default(),
            RiskAppetite::Neutral,
        )
        .expect("과제")
    }
    fn eligible() -> CostEligibleTask {
        let task = task();
        let zero = CostRate::try_new(ratio("0")).expect("비율");
        let period = EstimateCostPeriod::from_calendar_result(
            &task,
            at(day(65)
                .utc_seconds()
                .as_i64()
                .checked_add(3600)
                .expect("끝")),
        )
        .expect("기간");
        let cost = TradeCost::from_facts(
            Some(CommissionRateFact::from_commissions_result(
                Market::Kr,
                zero,
                CommissionValidity::try_new(None, None).expect("유효"),
            )),
            Some(TradeTaxFact::from_schedule_result(Market::Kr, zero, zero)),
            period,
        )
        .expect("비용");
        CostEligibleTask::assess(task, &cost).expect("비용 반영")
    }
    fn estimate_id(text: &str) -> CalibrationEstimateId {
        CalibrationEstimateId::try_new(text).expect("추정 식별자")
    }

    #[test]
    fn cost_eligible_task_round_trips_and_rejects_corrupt_saved_values() {
        let original = eligible();
        let saved = original.saved_state();
        let restored = CostEligibleTask::restore_from_saved_state(saved.clone()).expect("복원");
        assert_eq!(restored, original);
        assert_eq!(restored.saved_state(), saved);
        assert_eq!(restored.task(), original.task());

        let mut broken_task = saved.task.clone();
        broken_task.target = ratio("0.5");
        assert_eq!(
            CostEligibleTask::restore_from_saved_state(SavedCostEligibleTask {
                task: broken_task,
                cost_delta: saved.cost_delta,
            }),
            Err(NoThresholds::NumericalDomain)
        );
        assert_eq!(
            CostEligibleTask::restore_from_saved_state(SavedCostEligibleTask {
                task: saved.task.clone(),
                cost_delta: ratio("-0.01"),
            }),
            Err(NoThresholds::NumericalDomain)
        );
        assert_eq!(
            CostEligibleTask::restore_from_saved_state(SavedCostEligibleTask {
                task: saved.task.clone(),
                cost_delta: ratio("0.0501"),
            }),
            Err(NoThresholds::ExcessiveCost)
        );
        let boundary = CostEligibleTask::restore_from_saved_state(SavedCostEligibleTask {
            task: saved.task,
            cost_delta: ratio("0.05"),
        })
        .expect("경계값 허용");
        assert_eq!(boundary.saved_state().cost_delta, ratio("0.05"));
    }

    #[test]
    fn estimate_assignments_restore_entries_and_reject_duplicate_ids() {
        let first = SavedIssuedEstimateTask {
            id: estimate_id("first"),
            run: TestRun::First,
            task: eligible(),
            consumption: EstimateConsumption::Available,
        };
        let second = SavedIssuedEstimateTask {
            id: estimate_id("second"),
            run: TestRun::Second,
            task: eligible(),
            consumption: EstimateConsumption::Consumed,
        };
        let restored =
            EstimateAssignments::restore_from_saved_state(vec![first.clone(), second.clone()])
                .expect("복원");
        assert_eq!(restored.entries().len(), 2);
        let entry = restored.entries().first().expect("첫 항목");
        assert_eq!(entry.id().as_estimate_id(), &first.id);
        assert_eq!(entry.run(), &TestRun::First);
        assert_eq!(entry.task(), &first.task);
        assert_eq!(entry.consumption(), EstimateConsumption::Available);
        let last = restored.entries().get(1).expect("둘째 항목");
        assert_eq!(last.run(), &TestRun::Second);
        assert_eq!(last.consumption(), EstimateConsumption::Consumed);

        let empty =
            EstimateAssignments::<TestRun>::restore_from_saved_state(Vec::new()).expect("빈 복원");
        assert_eq!(empty, EstimateAssignments::default());

        let duplicate = SavedIssuedEstimateTask {
            id: estimate_id("first"),
            ..second
        };
        assert_eq!(
            EstimateAssignments::restore_from_saved_state(vec![first, duplicate]),
            Err(EstimateAssignmentError::AlreadyIssued)
        );
    }

    #[test]
    fn signal_task_key_restores_saved_task_and_rejects_regressed_task() {
        let original = task();
        let saved = original.saved_state();
        let key = SignalTaskKey::restore_from_saved_state(saved.clone()).expect("복원");
        assert_eq!(key.task(), &original);
        let mut broken = saved;
        broken.stop = ratio("0.9");
        assert_eq!(
            SignalTaskKey::restore_from_saved_state(broken),
            Err(NoEstimateTask::CoefficientRegression)
        );
    }

    #[test]
    fn volatility_round_trips_and_rejects_invalid_counts_and_negative_values() {
        let original = Volatility::calculate(&candles()).expect("변동성");
        let saved = original.saved_state();
        let restored = Volatility::restore_from_saved_state(saved.clone()).expect("복원");
        assert_eq!(restored, original);
        assert_eq!(restored.saved_state(), saved);

        let daily = DailyVolatility::try_new(ratio("0.02")).expect("일간 변동성");
        assert_eq!(daily.as_ratio(), ratio("0.02"));
        assert_eq!(
            DailyVolatility::try_new(ratio("0"))
                .expect("0 허용")
                .as_ratio(),
            ratio("0")
        );
        assert_eq!(
            DailyVolatility::try_new(ratio("-0.01")),
            Err(VolatilityError::Arithmetic)
        );
        let restored_daily =
            Volatility::restore_from_saved_state(SavedVolatility { daily, ..saved })
                .expect("새 일간값 복원");
        assert_eq!(restored_daily.daily(), daily);

        assert_eq!(*VolatilitySamples::try_new(2).expect("하한").as_usize(), 2);
        assert_eq!(
            *VolatilitySamples::try_new(10_000).expect("상한").as_usize(),
            10_000
        );
        assert_eq!(
            VolatilitySamples::try_new(1),
            Err(VolatilityError::SampleCount)
        );
        assert_eq!(
            VolatilitySamples::try_new(10_001),
            Err(VolatilityError::SampleCount)
        );
        assert_eq!(
            BaseProbabilityBacktest::evaluate(&[], BacktestHorizon::FewDays, RiskAppetite::Neutral),
            Err(BacktestError::Series(VolatilityError::SampleCount))
        );
    }

    fn quote(market: KnownMarket, currency: Currency, symbol: &str) -> SavedQuoteInstrument {
        SavedQuoteInstrument {
            market,
            currency,
            symbol: Symbol::try_new(symbol).expect("심볼"),
            instrument_id: InstrumentId::try_new("sample").expect("식별자"),
        }
    }

    #[test]
    fn quote_instrument_round_trips_and_rejects_each_saved_mismatch() {
        let original = master().quote_instrument().expect("시세 종목");
        let saved = original.saved_state();
        let restored =
            domain::QuoteInstrument::restore_from_saved_state(saved.clone()).expect("복원");
        assert_eq!(restored, original);
        assert_eq!(restored.saved_state(), saved);

        let us = quote(KnownMarket::Us, Currency::Usd, "ABC");
        assert_eq!(
            domain::QuoteInstrument::restore_from_saved_state(us.clone())
                .expect("미국 복원")
                .saved_state(),
            us
        );
        let rejected = [
            (
                quote(KnownMarket::Kr, Currency::Krw, "00593a"),
                MasterInstrumentError::SymbolMismatch,
            ),
            (
                quote(KnownMarket::Us, Currency::Usd, "abc"),
                MasterInstrumentError::SymbolMismatch,
            ),
            (
                quote(KnownMarket::Kr, Currency::Usd, "005930"),
                MasterInstrumentError::CurrencyMismatch,
            ),
            (
                quote(KnownMarket::Kr, Currency::Krw, "05930"),
                MasterInstrumentError::SymbolMismatch,
            ),
            (
                quote(KnownMarket::Kr, Currency::Krw, "0059.0"),
                MasterInstrumentError::SymbolMismatch,
            ),
            (
                quote(KnownMarket::Us, Currency::Krw, "ABC"),
                MasterInstrumentError::CurrencyMismatch,
            ),
            (
                quote(KnownMarket::Us, Currency::Usd, "1ABC"),
                MasterInstrumentError::SymbolMismatch,
            ),
        ];
        for (input, error) in rejected {
            assert_eq!(
                domain::QuoteInstrument::restore_from_saved_state(input),
                Err(error)
            );
        }
    }

    #[test]
    fn master_reports_held_instrument_and_trading_state_for_each_listing() {
        let active = master();
        assert_eq!(
            active.held_instrument().expect("보유 종목"),
            active.order_instrument().expect("주문 종목")
        );
        assert_eq!(active.trading_state(), MasterTradingState::Trading);
        let suspended = MasterInstrument::try_new(kr_row(
            Some(kr_detail(TradingSuspension::Suspended)),
            ListingStatus::Active,
        ))
        .expect("정지 종목");
        assert_eq!(suspended.trading_state(), MasterTradingState::Suspended);
        let delisted = MasterInstrument::try_new(kr_row(
            Some(kr_detail(TradingSuspension::Clear)),
            ListingStatus::Delisted,
        ))
        .expect("폐지 종목");
        assert_eq!(delisted.trading_state(), MasterTradingState::Suspended);
        let us = MasterInstrument::try_new(MasterInstrumentRow {
            listing_market: MasterCode::try_new("NASDAQ").expect("시장"),
            symbol: Symbol::try_new("ABC").expect("심볼"),
            currency: Currency::Usd,
            korean_detail: None,
            ..kr_row(None, ListingStatus::Active)
        })
        .expect("미국 종목");
        assert_eq!(us.trading_state(), MasterTradingState::Trading);
    }

    fn evidence(instrument: &str, basis_day: i64) -> SavedOutcomeEvidence {
        SavedOutcomeEvidence {
            instrument: InstrumentId::try_new("sample").expect("식별자"),
            interval: TimeInterval::try_new(day(60), day(65)).expect("구간"),
            horizon: Horizon::new(HorizonSelection::FewDays),
            at: day(66),
            period: Some(CandlePeriod::Daily),
            adjustment: SavedOutcomeAdjustment {
                instrument: InstrumentId::try_new(instrument).expect("식별자"),
                reference_at: day(60),
                basis: AdjustmentBasis::new(day(basis_day)),
                ratios: vec![ShareRatio::new(
                    ShareCount::try_new(1).expect("이전"),
                    ShareCount::try_new(2).expect("이후"),
                )],
            },
        }
    }

    #[test]
    fn estimate_outcome_round_trips_every_saved_variant() {
        let cases = [
            (
                SavedEstimateOutcome::Success(evidence("sample", 70)),
                OutcomeState::Success,
            ),
            (
                SavedEstimateOutcome::Failure {
                    evidence: evidence("sample", 60),
                    reason: OutcomeFailure::Stop,
                },
                OutcomeState::Failure(OutcomeFailure::Stop),
            ),
            (
                SavedEstimateOutcome::Ongoing(evidence("sample", 70)),
                OutcomeState::Ongoing,
            ),
            (
                SavedEstimateOutcome::Unavailable(OutcomeUnavailable::MissingCandles),
                OutcomeState::Unavailable(OutcomeUnavailable::MissingCandles),
            ),
        ];
        for (saved, state) in cases {
            let restored = EstimateOutcome::restore_from_saved_state(saved.clone()).expect("복원");
            assert_eq!(restored.state(), state);
            assert_eq!(restored.saved_state(), saved);
        }
        let success = EstimateOutcome::restore_from_saved_state(SavedEstimateOutcome::Success(
            evidence("sample", 70),
        ))
        .expect("복원");
        let kept = success.evidence().expect("근거");
        assert_eq!(kept.horizon(), Horizon::new(HorizonSelection::FewDays));
        assert_eq!(
            kept.instrument(),
            &InstrumentId::try_new("sample").expect("식별자")
        );
    }

    #[test]
    fn estimate_outcome_rejects_mismatched_or_early_adjustment_in_every_variant() {
        let wrapped = |item: SavedOutcomeEvidence| {
            [
                SavedEstimateOutcome::Success(item.clone()),
                SavedEstimateOutcome::Failure {
                    evidence: item.clone(),
                    reason: OutcomeFailure::Expired,
                },
                SavedEstimateOutcome::Ongoing(item),
            ]
        };
        for saved in wrapped(evidence("other", 70))
            .into_iter()
            .chain(wrapped(evidence("sample", 59)))
        {
            assert_eq!(
                EstimateOutcome::restore_from_saved_state(saved),
                Err(OutcomeUnavailable::Adjustment)
            );
        }
    }
}
