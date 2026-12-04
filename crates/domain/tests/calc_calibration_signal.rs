#[cfg(test)]
mod tests {
    use domain::{
        AdjustmentBasis, AiProbability, AiProbabilityInput, BaseProbability, BrierTally,
        CalibratedProbability, Calibration, CalibrationEstimateId, CalibrationFact,
        CalibrationInterval, CalibrationKey, CalibrationLedgerHead, CalibrationModel,
        CalibrationOutcome, CalibrationPosition, CalibrationPriorStrength, CalibrationSnapshot,
        Candle, CandleObservation, CandlePeriod, CandleStatus, CandleTime, CommonShare,
        CostEligibleTask, Currency, DisplayInstrumentName, EstimateContext, EstimateTask, Horizon,
        HorizonSelection, HoursPermission, InstrumentId, ListingStatus, MasterCode,
        MasterInstrument, MasterInstrumentRow, MasterSecurityType, ModelIdentityPart, Nanosecond,
        NumericInput, OffsetSeconds, Ohlcv, Price, PriceAdjustment, Probability, Quantity,
        RiskAppetite, SavedCalibrationFact, SignalOperation, Symbol, TimeInterval, Timestamp,
        UnixSeconds, Volatility, brier_comparison, shrunk_toward_base,
    };
    use rust_decimal::Decimal;

    fn at(day: i64, offset: i32) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(
                1_767_225_600_i64
                    .checked_add(day.checked_mul(86_400).expect("일"))
                    .expect("시각"),
            ),
            Nanosecond::new(0),
            OffsetSeconds::new(offset),
        )
        .expect("시각")
    }

    fn price(text: &str) -> Price {
        Price::parse(&NumericInput::try_new(text).expect("입력"), Currency::Usd).expect("가격")
    }

    fn master() -> MasterInstrument {
        MasterInstrument::try_new(MasterInstrumentRow {
            listing_market: MasterCode::try_new("NASDAQ").expect("시장"),
            symbol: Symbol::try_new("EXAMPLE").expect("심볼"),
            instrument_id: InstrumentId::try_new("sample").expect("식별자"),
            name: DisplayInstrumentName::try_new("가상 회사").expect("이름"),
            security_type: MasterSecurityType::from_code(MasterCode::try_new("ETF").expect("유형")),
            currency: Currency::Usd,
            listing_status: ListingStatus::Active,
            common_share: CommonShare::Common,
            korean_detail: None,
            observed_at: at(61, -18_000),
        })
        .expect("종목")
    }

    fn candles() -> Vec<Candle> {
        (0_i64..61)
            .map(|day| {
                let value = if day.checked_rem(2) == Some(0) {
                    price("100")
                } else {
                    price("103")
                };
                Candle::try_new(
                    InstrumentId::try_new("sample").expect("식별자"),
                    CandleTime::try_new(at(day, 0), CandlePeriod::Daily).expect("일봉"),
                    PriceAdjustment::Adjusted(AdjustmentBasis::new(at(70, 0))),
                    Ohlcv::try_new(
                        value,
                        value,
                        value,
                        value,
                        Quantity::parse(&NumericInput::try_new("3").expect("입력")).expect("수량"),
                    )
                    .expect("봉 가격"),
                    CandleObservation::new(at(70, 0), CandleStatus::Finalized),
                )
                .expect("봉")
            })
            .collect()
    }

    fn task() -> EstimateTask {
        EstimateTask::create(
            EstimateContext::new(
                master()
                    .price_observation(price("104"), at(61, -18_000))
                    .expect("기준 시세"),
                at(61, -18_000),
            ),
            Volatility::calculate(&candles()).expect("변동성"),
            Horizon::new(HorizonSelection::FewDays),
            HoursPermission::default(),
            RiskAppetite::Neutral,
        )
        .expect("과제")
    }

    fn shifted(day: i64, seconds: u64) -> Timestamp {
        at(day, -18_000)
            .checked_add(
                domain::TimeSpan::try_new(domain::SpanSeconds::new(seconds), Nanosecond::new(0))
                    .expect("기간"),
            )
            .expect("시각")
    }

    fn eligible() -> CostEligibleTask {
        let estimate = task();
        let rate = domain::CostRate::try_new(
            domain::Ratio::parse(&NumericInput::try_new("0").expect("입력")).expect("비율"),
        )
        .expect("요율");
        let commission = domain::CommissionRateFact::from_commissions_result(
            domain::Market::Us,
            rate,
            domain::CommissionValidity::try_new(None, None).expect("기간"),
        );
        let tax = domain::TradeTaxFact::from_schedule_result(domain::Market::Us, rate, rate);
        let cost = domain::TradeCost::from_facts(
            Some(commission),
            Some(tax),
            domain::EstimateCostPeriod::from_calendar_result(&estimate, shifted(67, 25_200))
                .expect("기간"),
        )
        .expect("비용");
        CostEligibleTask::assess(estimate, &cost).expect("비용 적격")
    }

    fn key() -> CalibrationKey {
        let part = ModelIdentityPart::try_new("model").expect("모델");
        CalibrationKey::new(
            CalibrationModel::new(part.clone(), part.clone(), part),
            Horizon::new(HorizonSelection::FewDays),
        )
    }

    fn ai(percent: &str) -> AiProbability {
        AiProbability::parse(&AiProbabilityInput::try_new(percent).expect("입력")).expect("확률")
    }

    fn base() -> BaseProbability {
        task().base_probability()
    }

    fn fact(id: &str, percent: &str, outcome: CalibrationOutcome) -> CalibrationFact {
        CalibrationFact::restore_from_saved_state(SavedCalibrationFact {
            id: CalibrationEstimateId::try_new(id).expect("추정 ID"),
            instrument: InstrumentId::try_new(id).expect("종목"),
            key: key(),
            interval: CalibrationInterval::from_interval(
                TimeInterval::try_new(at(0, 0), at(10, 0)).expect("구간"),
            ),
            predicted_probability: ai(percent),
            outcome,
        })
    }

    fn facts(count: usize) -> Vec<CalibrationFact> {
        (0..count)
            .map(|index| {
                let outcome = if index.checked_rem(4) == Some(0) {
                    CalibrationOutcome::Hit
                } else {
                    CalibrationOutcome::Miss
                };
                let percent = if index.checked_rem(2) == Some(0) {
                    "40"
                } else {
                    "80"
                };
                fact(&format!("e{index:03}"), percent, outcome)
            })
            .collect()
    }

    fn decimal(text: &str) -> Decimal {
        text.parse().expect("십진수")
    }

    fn evidence_probability(value: &CalibratedProbability) -> (Probability, Probability) {
        match value {
            CalibratedProbability::InsufficientSamples(conservative) => (
                conservative.evidence().probability(),
                conservative.evidence().original_probability(),
            ),
            CalibratedProbability::EligibleBeforeE91(calibrated) => (
                calibrated.evidence().probability(),
                calibrated.evidence().original_probability(),
            ),
        }
    }

    #[test]
    fn calibration_exposes_its_key_and_prior_strength_reads_back() {
        let calibration = Calibration::try_new(key(), &facts(3)).expect("보정");
        assert_eq!(calibration.key(), &key());
        assert_eq!(CalibrationPriorStrength::DEFAULT.as_u32(), &30);
        assert_eq!(CalibrationPriorStrength::new(7).as_u32(), &7);
    }

    #[test]
    fn conservative_brier_scores_the_original_probability_twice() {
        let calibrated = Calibration::try_new(key(), &facts(29))
            .expect("보정")
            .calibrate(&key(), ai("70"), base())
            .expect("조합");
        let kind = match &calibrated {
            CalibratedProbability::InsufficientSamples(_) => "conservative",
            CalibratedProbability::EligibleBeforeE91(_) => "eligible",
        };
        assert_eq!(kind, "conservative");
        let hit = brier_comparison(&calibrated, CalibrationOutcome::Hit).expect("Brier");
        assert_eq!(hit.before.as_ratio().as_decimal(), decimal("0.09"));
        assert_eq!(hit.after.as_ratio().as_decimal(), decimal("0.09"));
        let miss = brier_comparison(&calibrated, CalibrationOutcome::Miss).expect("Brier");
        assert_eq!(miss.before.as_ratio().as_decimal(), decimal("0.49"));
        assert_eq!(miss.after, miss.before);
    }

    #[test]
    fn brier_tally_counts_and_averages_each_judgment() {
        let empty = BrierTally::default();
        assert_eq!(empty.mean(), None);
        assert_eq!(empty.judgment_count().as_usize(), 0);
        let calibrated = Calibration::try_new(key(), &facts(2))
            .expect("보정")
            .calibrate(&key(), ai("70"), base())
            .expect("조합");
        let hit = brier_comparison(&calibrated, CalibrationOutcome::Hit).expect("Brier");
        let miss = brier_comparison(&calibrated, CalibrationOutcome::Miss).expect("Brier");
        let tally = empty
            .with(hit)
            .and_then(|value| value.with(miss))
            .expect("누적");
        assert_eq!(tally.judgment_count().as_usize(), 2);
        let mean = tally.mean().expect("평균");
        assert_eq!(mean.before.as_ratio().as_decimal(), decimal("0.29"));
        assert_eq!(mean.after.as_ratio().as_decimal(), decimal("0.29"));
    }

    #[test]
    fn shrinkage_returns_base_without_samples_and_blends_flat_samples_toward_base() {
        let prior = base();
        let probability = ai("70").into_probability();
        let none = shrunk_toward_base(&[], probability, prior, CalibrationPriorStrength::DEFAULT)
            .expect("표본 없음");
        assert_eq!(prior.to_string(), "≈0.2768");
        assert_eq!(none.as_decimal(), decimal("0.2768080815343626624114698682"));
        let flat = [
            fact("f1", "60", CalibrationOutcome::Hit),
            fact("f2", "60", CalibrationOutcome::Hit),
            fact("f3", "60", CalibrationOutcome::Hit),
            fact("f4", "60", CalibrationOutcome::Miss),
        ];
        let blended =
            shrunk_toward_base(&flat, probability, prior, CalibrationPriorStrength::new(30))
                .expect("평탄 표본");
        assert_eq!(blended.as_decimal(), decimal("0.332478"));
        let unweighted =
            shrunk_toward_base(&flat, probability, prior, CalibrationPriorStrength::new(0))
                .expect("사전 없음");
        assert_eq!(unweighted.as_decimal(), decimal("0.75"));
    }

    #[test]
    fn steep_samples_clamp_to_the_unit_interval_without_a_prior() {
        let steep = [
            fact("s1", "10", CalibrationOutcome::Miss),
            fact("s2", "90", CalibrationOutcome::Hit),
        ];
        let zero = CalibrationPriorStrength::new(0);
        let high =
            shrunk_toward_base(&steep, ai("99").into_probability(), base(), zero).expect("상한");
        assert_eq!(high.as_decimal(), Decimal::ONE);
        let low =
            shrunk_toward_base(&steep, ai("1").into_probability(), base(), zero).expect("하한");
        assert_eq!(low.as_decimal(), Decimal::ZERO);
        let middle =
            shrunk_toward_base(&steep, ai("50").into_probability(), base(), zero).expect("가운데");
        assert_eq!(middle.as_decimal(), decimal("0.5"));
        let near =
            shrunk_toward_base(&steep, ai("60").into_probability(), base(), zero).expect("기울기");
        assert_eq!(near.as_decimal(), decimal("0.625"));
    }

    #[test]
    fn eligible_signal_displays_the_calibrated_probability() {
        let work = eligible();
        let calibration = Calibration::try_new(key(), &facts(40)).expect("보정");
        let head = CalibrationLedgerHead::new(key(), CalibrationPosition::new(40));
        let snapshot = CalibrationSnapshot::try_new(calibration, head.clone()).expect("스냅숏");
        let submission = domain::SignalSubmission::create(
            domain::SignalTaskKey::from_task(&work),
            key(),
            ai("60"),
            None,
            at(61, -18_000),
        )
        .expect("제출");
        let submitted =
            domain::calibrate_signal_submission(Some(&snapshot), &head, submission).expect("보정");
        let estimate = domain::SignalEstimate::create(
            &work,
            &submitted,
            domain::Margin::for_appetite(RiskAppetite::Neutral),
        )
        .expect("판정 입력");
        assert_eq!(estimate.operation(), SignalOperation::EligibleBeforeE91);
        let (used, original) = evidence_probability(estimate.calibration());
        assert_eq!(original.as_decimal(), decimal("0.6"));
        assert_ne!(used, original);
        assert_eq!(used.as_decimal(), decimal("0.261489"));
        assert_eq!(
            estimate.display_probability().expect("표시").as_str(),
            "≈26.1%"
        );
    }
}
