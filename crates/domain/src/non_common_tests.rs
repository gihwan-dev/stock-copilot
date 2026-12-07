use std::collections::BTreeMap;

use crate::{
    AcquisitionPrice, AdjustmentBasis, AiProbability, AiProbabilityInput, AllocationInstrument,
    BuyingPower, Calibration, CalibrationKey, CalibrationLedgerHead, CalibrationModel,
    CalibrationPosition, CalibrationSnapshot, Candle, CandleObservation, CandlePeriod,
    CandleStatus, CandleTime, CollectedItem, CommissionRateFact, CommissionValidity, CommonShare,
    CostEligibleTask, CostRate, Currency, DisplayInstrumentName, EstimateContext,
    EstimateCostPeriod, EstimateTask, Evidence, EvidenceRef, EvidenceUrl, ExcludedSecurityType,
    Exclusions, HistoricalClassifications, HistoricalSecurityType, Holding, HoldingObservation,
    Horizon, HorizonSelection, HourlyOrderLimit, HoursPermission, HoursPermissionState,
    InformationSource, InstrumentId, InvestorProfile, KnownMarket, KoreanMasterDetail,
    LiquidationTrading, ListingStatus, Margin, Market, MarketCalendar, MarketSession, MasterCode,
    MasterInstrument, MasterInstrumentFacts, MasterInstrumentRow, MasterSecurityType,
    ModelIdentityPart, Money, Nanosecond, NoSignalReason, NonCommonShareExclusion, NormalizedUrl,
    NumericInput, NxtTrading, OffsetSeconds, Ohlcv, OrderCount, OrderPermission, Policy,
    PolicyBuyDecision, PolicyCandidate, PolicySecurityFacts, PolicyViolation, Portfolio,
    PortfolioValuation, Price, PriceAdjustment, Quantity, Ratio, ReportedHolding,
    ResolvedOrderInstrument, RiskAppetite, RiskSettings, SavedMarketOrderSetting,
    SectorAssignments, SectorCatalog, SectorComposition, SectorDepth, SectorId, SectorMetadataRow,
    SectorStockRow, SessionData, SessionInformation, SignalAssessmentFacts, SignalContext,
    SignalDecision, SignalEstimate, SignalSourceLedger, SignalSubmission, SignalTaskKey,
    SignalTiming, Symbol, TimeInterval, Timestamp, TradeCost, TradeTaxFact, TradingSuspension,
    UnixSeconds, UntrustedText, Volatility, WeightCaps, calibrate_signal_submission,
    sector_assignment_from_compositions,
};

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

fn day(index: i64) -> Timestamp {
    at(index.checked_mul(86_400).expect("일"))
}

fn krw(text: &str) -> Money {
    Money::parse(&NumericInput::try_new(text).expect("입력"), Currency::Krw).expect("금액")
}

fn price(text: &str) -> Price {
    Price::try_new(krw(text)).expect("가격")
}

fn quantity(text: &str) -> Quantity {
    Quantity::parse(&NumericInput::try_new(text).expect("입력")).expect("수량")
}

fn ratio(text: &str) -> Ratio {
    Ratio::parse(&NumericInput::try_new(text).expect("입력")).expect("비율")
}

fn master_row(symbol: &str, common_share: CommonShare) -> MasterInstrument {
    MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new("KOSPI").expect("시장"),
        symbol: Symbol::try_new(symbol).expect("코드"),
        instrument_id: InstrumentId::try_new(&format!("kr-{symbol}")).expect("식별자"),
        name: DisplayInstrumentName::try_new("예시전자").expect("이름"),
        security_type: MasterSecurityType::from_code(MasterCode::try_new("STOCK").expect("유형")),
        currency: Currency::Krw,
        listing_status: ListingStatus::Active,
        common_share,
        korean_detail: Some(KoreanMasterDetail {
            liquidation: LiquidationTrading::Regular,
            krx: TradingSuspension::Clear,
            nxt: NxtTrading::Unsupported,
        }),
        observed_at: day(60),
    })
    .expect("마스터")
}

fn valuation(rows: Vec<Holding>, cash: &str) -> PortfolioValuation {
    Portfolio::new(
        rows,
        BuyingPower::new(krw(cash), day(60)),
        BuyingPower::new(
            Money::parse(&NumericInput::try_new("0").expect("입력"), Currency::Usd).expect("달러"),
            day(60),
        ),
    )
    .expect("포트폴리오")
    .evaluate(None)
}

fn assignments_for(masters: &[MasterInstrument]) -> SectorAssignments {
    let now = day(60);
    let sector = SectorId::try_new("tech").expect("섹터");
    let catalog = SectorCatalog::from_response(
        vec![SectorMetadataRow {
            id: sector.clone(),
            name: DisplayInstrumentName::try_new("기술").expect("이름"),
            depth: SectorDepth::Major,
            parent: None,
        }],
        now,
    )
    .expect("카탈로그");
    let rows = masters
        .iter()
        .map(|master| SectorStockRow {
            symbol: master.row().symbol.clone(),
            currency: Currency::Krw,
            market_capitalization: Some(NumericInput::try_new("100000").expect("시총")),
            trading_amount: None,
        })
        .collect();
    let composition =
        SectorComposition::from_stocks_response(sector, KnownMarket::Kr, rows, now).expect("구성");
    let assigned = masters
        .iter()
        .map(|master| {
            sector_assignment_from_compositions(
                master,
                &catalog,
                std::slice::from_ref(&composition),
            )
            .expect("배정")
        })
        .collect();
    SectorAssignments::try_new(assigned).expect("배정 목록")
}

fn holding(instrument: ResolvedOrderInstrument, value: &str) -> Holding {
    Holding::new(
        instrument,
        quantity("1"),
        AcquisitionPrice::try_new(krw("50000")).expect("원가"),
        HoldingObservation::new(
            None,
            Some(ReportedHolding::new(krw(value), krw("0"), ratio("0")).expect("평가")),
            day(60),
        ),
    )
    .expect("보유")
}

#[test]
fn non_common_exclusion_fails_closed_when_common_share_fact_is_missing() {
    let stock = master_row("005935", CommonShare::Other);
    let resolved = stock.order_instrument().expect("주문 종목");
    let assignments = assignments_for(std::slice::from_ref(&stock));
    let mut types = BTreeMap::new();
    types.insert(
        AllocationInstrument {
            market: Market::Kr,
            symbol: Symbol::try_new("005935").expect("심볼"),
        },
        ExcludedSecurityType::Stock,
    );
    let missing_share = PolicySecurityFacts::from_master_lookup_results(types);
    let cash_only = valuation(Vec::new(), "10000000");
    let candidate = PolicyCandidate::new(&resolved, krw("1000000")).expect("후보");

    let excluding = Policy::new(
        InvestorProfile::default().with_exclusions(
            Exclusions::try_new(Vec::new(), Vec::new())
                .expect("제외")
                .with_non_common_shares(NonCommonShareExclusion::Exclude),
        ),
    );
    assert_eq!(
        excluding.check_buy(&cash_only, &assignments, &missing_share, &candidate),
        PolicyBuyDecision::Block(PolicyViolation::UnknownSecurityType)
    );
    let held = valuation(vec![holding(resolved, "50000")], "10000000");
    assert_eq!(
        excluding.check_current(&held, &assignments, &missing_share),
        Err(PolicyViolation::UnknownSecurityType)
    );

    let including = Policy::new(InvestorProfile::default());
    assert_eq!(
        including.check_buy(&cash_only, &assignments, &missing_share, &candidate),
        PolicyBuyDecision::Pass
    );
}

#[test]
fn historical_classifications_capture_and_replay_preserve_common_share() {
    let common = master_row("005930", CommonShare::Common);
    let preferred = master_row("005935", CommonShare::Other);
    let masters = vec![common, preferred];
    let assignments = assignments_for(&masters);
    let facts = MasterInstrumentFacts::try_new(masters)
        .expect("마스터")
        .policy_security_facts();
    let captured = HistoricalClassifications::capture(&assignments, &facts);
    let (_, replayed) = captured.replay().expect("재생");
    let id_common = AllocationInstrument {
        market: Market::Kr,
        symbol: Symbol::try_new("005930").expect("심볼"),
    };
    let id_pref = AllocationInstrument {
        market: Market::Kr,
        symbol: Symbol::try_new("005935").expect("심볼"),
    };
    assert_eq!(replayed.common_share(&id_common), Some(CommonShare::Common));
    assert_eq!(replayed.common_share(&id_pref), Some(CommonShare::Other));

    let legacy = HistoricalClassifications {
        sectors: Vec::new(),
        security: vec![HistoricalSecurityType {
            market: Market::Kr,
            symbol: Symbol::try_new("000660").expect("심볼"),
            security_type: ExcludedSecurityType::Stock,
            common_share: None,
        }],
    };
    let (_, replayed_legacy) = legacy.replay().expect("구버전 재생");
    let id_legacy = AllocationInstrument {
        market: Market::Kr,
        symbol: Symbol::try_new("000660").expect("심볼"),
    };
    assert_eq!(replayed_legacy.common_share(&id_legacy), None);
}

#[test]
fn risk_settings_hourly_order_limit_defaults_and_updates() {
    let default_limit = HourlyOrderLimit::default_limit();
    assert_eq!(default_limit, HourlyOrderLimit::default());
    let base = RiskSettings::new(
        OrderPermission::Disabled,
        SavedMarketOrderSetting::Disabled,
        HoursPermissionState::Disabled,
        WeightCaps::default(),
        RiskAppetite::Neutral,
    );
    assert_eq!(base.orders(), OrderPermission::Disabled);
    assert_eq!(base.market_orders(), SavedMarketOrderSetting::Disabled);
    assert_eq!(base.hours(), HoursPermissionState::Disabled);
    assert_eq!(base.weight_caps(), WeightCaps::default());
    assert_eq!(base.risk_appetite(), RiskAppetite::Neutral);
    assert_eq!(base.hourly_order_limit(), default_limit);
    let tighter = HourlyOrderLimit::try_new(OrderCount::new(3)).expect("3건");
    let updated = base.with_hourly_order_limit(tighter);
    assert_eq!(updated.hourly_order_limit(), tighter);
    assert_ne!(base, updated);
}

fn eligible_task_for(master: &MasterInstrument) -> CostEligibleTask {
    let candles: Vec<Candle> = (0_i64..61_i64)
        .map(|index| {
            let quote = price(if index % 2 == 0 { "100" } else { "102" });
            let ts = Timestamp::from_parts(
                UnixSeconds::new(
                    day(index)
                        .utc_seconds()
                        .as_i64()
                        .checked_sub(32_400)
                        .expect("자정"),
                ),
                Nanosecond::new(0),
                OffsetSeconds::new(32_400),
            )
            .expect("시각");
            Candle::try_new(
                master.row().instrument_id.clone(),
                CandleTime::try_new(ts, CandlePeriod::Daily).expect("봉"),
                PriceAdjustment::Adjusted(AdjustmentBasis::new(day(61))),
                Ohlcv::try_new(quote, quote, quote, quote, quantity("13")).expect("OHLCV"),
                CandleObservation::new(day(61), CandleStatus::Finalized),
            )
            .expect("일봉")
        })
        .collect();
    let task = EstimateTask::create(
        EstimateContext::new(
            master
                .price_observation(price("100"), day(60))
                .expect("시세"),
            day(60),
        ),
        Volatility::calculate(&candles).expect("변동성"),
        Horizon::new(HorizonSelection::FewDays),
        HoursPermission::default(),
        RiskAppetite::Neutral,
    )
    .expect("과제");
    let zero = CostRate::try_new(ratio("0")).expect("비용");
    let period = EstimateCostPeriod::from_calendar_result(
        &task,
        at(day(65)
            .utc_seconds()
            .as_i64()
            .checked_add(3_600)
            .expect("만기")),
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
    .expect("거래 비용");
    CostEligibleTask::assess(task, &cost).expect("적격")
}

fn signal_estimate_for(master: &MasterInstrument) -> (SignalEstimate, CalibrationKey) {
    let eligible = eligible_task_for(master);
    let key = CalibrationKey::new(
        CalibrationModel::new(
            ModelIdentityPart::try_new("claude").expect("p"),
            ModelIdentityPart::try_new("m").expect("m"),
            ModelIdentityPart::try_new("v1").expect("v"),
        ),
        Horizon::new(HorizonSelection::FewDays),
    );
    let url = NormalizedUrl::try_new("https://example.com/item").expect("URL");
    let evidence = Evidence::try_new(vec![EvidenceRef::Web(
        EvidenceUrl::try_new(url).expect("검증 URL"),
    )])
    .expect("근거");
    let submission = SignalSubmission::create(
        SignalTaskKey::from_task(&eligible),
        key.clone(),
        AiProbability::parse(&AiProbabilityInput::try_new("99").expect("입력")).expect("확률"),
        Some(evidence),
        day(60),
    )
    .expect("제출");
    let head = CalibrationLedgerHead::new(key.clone(), CalibrationPosition::new(0));
    let snapshot = CalibrationSnapshot::try_new(
        Calibration::try_new(key.clone(), &[]).expect("보정표"),
        head.clone(),
    )
    .expect("스냅숏");
    let calibrated = calibrate_signal_submission(Some(&snapshot), &head, submission).expect("보정");
    let estimate = SignalEstimate::create(
        &eligible,
        &calibrated,
        Margin::try_new(ratio("0.10")).expect("여유"),
    )
    .expect("추정");
    (estimate, key)
}

fn session_row(index: i64) -> MarketSession {
    let start = day(index);
    let end = at(start
        .utc_seconds()
        .as_i64()
        .checked_add(3_600)
        .expect("종료"));
    MarketSession::try_new(
        start.offset_calendar_date(),
        SessionInformation::Kr {
            pre_market: None,
            regular_market: Some(
                SessionData::try_new(TimeInterval::try_new(start, end).expect("구간"), None)
                    .expect("세션"),
            ),
            after_market: None,
        },
    )
    .expect("장 세션")
}

fn calendars_for_day_60_to_66() -> Vec<MarketCalendar> {
    (60_i64..=66_i64)
        .map(|index| {
            MarketCalendar::try_new(
                session_row(index.checked_sub(1).expect("전일")),
                session_row(index),
                session_row(index.checked_add(1).expect("익일")),
            )
            .expect("달력")
        })
        .collect()
}

#[test]
fn signal_decision_assess_excludes_preferred_stock_when_option_is_enabled() {
    let preferred = master_row("005935", CommonShare::Other);
    let (estimate, cal_key) = signal_estimate_for(&preferred);
    let valuation = valuation(Vec::new(), "10000000");
    let assignments = assignments_for(std::slice::from_ref(&preferred));
    let facts = MasterInstrumentFacts::try_new(vec![preferred.clone()])
        .expect("마스터")
        .policy_security_facts();
    let items = [CollectedItem::from_saved_source(
        InformationSource::Web,
        NormalizedUrl::try_new("https://example.com/item").expect("URL"),
        UntrustedText::try_new("title").expect("제목"),
        None,
    )];
    let ledger = SignalSourceLedger::new(&items, &[], &[]);
    let calendars = calendars_for_day_60_to_66();
    let head = CalibrationLedgerHead::new(cal_key, CalibrationPosition::new(0));
    let target = preferred
        .price_observation(price("100"), day(60))
        .expect("시세");
    let build_facts = || {
        SignalAssessmentFacts::new(
            SignalTiming::new(day(60), &calendars),
            Some(target.clone()),
            Some(head.clone()),
        )
    };

    let excluding = Policy::new(
        InvestorProfile::default().with_exclusions(
            Exclusions::try_new(Vec::new(), Vec::new())
                .expect("제외")
                .with_non_common_shares(NonCommonShareExclusion::Exclude),
        ),
    );
    let excluded_ctx = SignalContext::new(
        Some(&valuation),
        &excluding,
        (&assignments, &facts),
        &ledger,
        build_facts(),
    );
    assert_eq!(
        SignalDecision::assess(&estimate, &excluded_ctx),
        SignalDecision::None(NoSignalReason::Excluded)
    );

    let including = Policy::new(InvestorProfile::default());
    let included_ctx = SignalContext::new(
        Some(&valuation),
        &including,
        (&assignments, &facts),
        &ledger,
        build_facts(),
    );
    let is_buy = match SignalDecision::assess(&estimate, &included_ctx) {
        SignalDecision::Buy(_) => true,
        SignalDecision::Sell(_) | SignalDecision::None(_) => false,
    };
    assert!(is_buy);
}
