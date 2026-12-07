#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::{Arc, RwLock};
    use std::task::{Context, Poll, Waker};

    use application::{
        AiRunId, AuditKind, ChangeRiskSettings, DeliveryReport, DraftProposal, DraftProposalData,
        DraftProposalInputs, DraftProposalOutcome, EstimateSubmissionInput, EvaluateSignalInputs,
        EvaluateSignals, EventBusBuilder, EventSubscriber, InvestorProfileRequest,
        ProposalRepository, ReestimateScheduler, RiskAudit, RiskChangeConfirmation,
        RiskSettingsChangeOutcome, SettingsRepository, SignalEvaluationData, SignalQuantityCosts,
        SignalRepository, StoredSignal, SubmitEstimate, SubscriberFailure, SystemPortError,
        UpdateInvestorProfile,
    };
    use domain::{
        AccountId, AcquisitionPrice, AiProbability, AiProbabilityInput, BuySignalOccurrenceId,
        BuyingPower, Calibration, CalibrationEstimateId, CalibrationKey, CalibrationLedgerHead,
        CalibrationPosition, CalibrationSnapshot, ClientOrderId, CollectedItem, CommissionRateFact,
        CommissionValidity, CostRate, Currency, DomainEvent, DomainEventKind, EstimateAssignments,
        EstimateNarrative, EstimateRestoreEvidence, Evidence, EvidenceRef, EvidenceUrl,
        ExcludedSecurityType, Exclusions, Holding, HoldingObservation, HorizonSelection,
        HourlyOrderLimit, HoursPermissionState, InstrumentId, InvestorProfile,
        IssuedEstimateTaskId, KnownMarket, Market, MasterInstrument, MasterInstrumentFacts, Money,
        Nanosecond, NonCommonShareExclusion, NormalizedUrl, NumericInput, OffsetSeconds,
        OrderCount, OrderFxRates, OrderPermission, OrderSide, Orderbook, OrderbookInput,
        OrderbookLevelInput, Policy, Portfolio, Price, PriceLimits, PriceLimitsInput, ProposalId,
        ProposalLifetime, Quantity, Ratio, RiskAppetite, RiskChange, RiskSettings,
        SavedMarketOrderSetting, SectorAssignments, SectorCatalog, SectorComposition, SectorDepth,
        SectorId, SectorMetadataRow, SectorStockRow, SellableQuantityFact, SignalSubmission,
        SignalTaskKey, SpanSeconds, StoredEstimateEvidence, Timestamp, TradeTaxFact, UnixSeconds,
        UntrustedText, WeightCaps, sector_assignment_from_compositions,
    };
    use testkit_ports::estimate_fixtures::{
        sample_cost_eligible_task, sample_daily_candles, sample_day, sample_estimate_run_context,
        sample_kr_calendars, sample_local, sample_master,
    };
    use testkit_ports::memory::{
        MemoryReply, MemorySettingsRepository, MemorySignalEvaluationRepository,
    };
    use testkit_ports::system_fakes::MemoryAuditLog;
    use testkit_ports::{ScriptedPresence, SteppedClock};

    fn block_on<F: Future>(future: F) -> F::Output {
        let mut context = Context::from_waker(Waker::noop());
        let mut pinned = Box::pin(future);
        loop {
            match Pin::as_mut(&mut pinned).poll(&mut context) {
                Poll::Ready(value) => return value,
                Poll::Pending => std::thread::yield_now(),
            }
        }
    }

    fn memory_settings() -> MemorySettingsRepository {
        let repository = MemorySettingsRepository::default();
        for _ in 0_u8..16_u8 {
            repository.script_profile().push(MemoryReply::Memory);
            repository.script_risk_settings().push(MemoryReply::Memory);
            repository.script_store_profile().push(MemoryReply::Memory);
            repository
                .script_store_risk_settings()
                .push(MemoryReply::Memory);
        }
        repository
    }

    fn limit(count: u32) -> HourlyOrderLimit {
        HourlyOrderLimit::try_new(OrderCount::new(count)).expect("상한")
    }

    fn krw(text: &str) -> Money {
        Money::parse(&NumericInput::try_new(text).expect("입력"), Currency::Krw).expect("원화")
    }

    fn usd(text: &str) -> Money {
        Money::parse(&NumericInput::try_new(text).expect("입력"), Currency::Usd).expect("달러")
    }

    fn price(text: &str) -> Price {
        Price::try_new(krw(text)).expect("가격")
    }

    fn quantity(text: &str) -> Quantity {
        Quantity::parse(&NumericInput::try_new(text).expect("입력")).expect("수량")
    }

    fn risk_with(seconds: u64, hourly: u32) -> RiskSettings {
        let lifetime = ProposalLifetime::try_new(SpanSeconds::new(seconds)).expect("유효 시간");
        RiskSettings::new(
            OrderPermission::Disabled,
            SavedMarketOrderSetting::Disabled,
            HoursPermissionState::Disabled,
            WeightCaps::default(),
            RiskAppetite::Neutral,
        )
        .with_proposal_lifetime(lifetime)
        .with_hourly_order_limit(limit(hourly))
    }

    struct EventCollector(Arc<RwLock<Vec<DomainEvent>>>);

    impl EventSubscriber for EventCollector {
        fn on_event(&self, event: &DomainEvent) -> Result<(), SubscriberFailure> {
            self.0
                .write()
                .map_err(|_error| SubscriberFailure::Unavailable)?
                .push(event.clone());
            Ok(())
        }
    }

    struct StaticData(DraftProposalInputs);

    impl DraftProposalData for StaticData {
        fn inputs(
            &self,
            _instrument: &InstrumentId,
            _account: &AccountId,
            _current: &StoredSignal,
            _now: Timestamp,
        ) -> impl Future<Output = Result<DraftProposalInputs, SystemPortError>> + Send {
            std::future::ready(Ok(self.0.clone()))
        }
    }

    impl SignalEvaluationData for StaticData {
        fn inputs(
            &self,
            _record: &domain::EstimateSubmissionRecord<AiRunId, application::ReasoningEffort>,
            _now: Timestamp,
        ) -> impl Future<Output = Result<EvaluateSignalInputs, SystemPortError>> + Send {
            std::future::ready(Ok(self.0.evaluation.clone()))
        }
    }

    struct NoopScheduler;

    impl ReestimateScheduler for NoopScheduler {
        fn schedule(
            &self,
            _instrument: &InstrumentId,
            _task: &IssuedEstimateTaskId,
        ) -> impl Future<Output = Result<application::WriteCompleted, SystemPortError>> + Send
        {
            std::future::ready(Ok(application::WriteCompleted))
        }
    }

    fn sectors(source: &MasterInstrument, now: Timestamp) -> SectorAssignments {
        let sector = SectorId::try_new("tech").expect("분류");
        let catalog = SectorCatalog::from_response(
            vec![SectorMetadataRow {
                id: sector.clone(),
                name: domain::DisplayInstrumentName::try_new("기술").expect("이름"),
                depth: SectorDepth::Major,
                parent: None,
            }],
            now,
        )
        .expect("목록");
        let composition = SectorComposition::from_stocks_response(
            sector,
            KnownMarket::Kr,
            vec![SectorStockRow {
                symbol: source.row().symbol.clone(),
                currency: Currency::Krw,
                market_capitalization: Some(NumericInput::try_new("100000").expect("입력")),
                trading_amount: None,
            }],
            now,
        )
        .expect("구성");
        let assignment =
            sector_assignment_from_compositions(source, &catalog, &[composition]).expect("배정");
        SectorAssignments::try_new(vec![assignment]).expect("분류")
    }

    fn stored_estimate(source: &MasterInstrument) -> StoredEstimateEvidence {
        let eligible = sample_cost_eligible_task().expect("적격 과제");
        let saved = eligible.task().saved_state();
        EstimateRestoreEvidence {
            master: source.row().clone(),
            side: OrderSide::Buy,
            candles: sample_daily_candles(61).expect("일봉"),
            reference_price: saved.reference_price,
            reference_at: saved.reference_at,
            task_at: saved.created_at,
            horizon: saved.horizon,
            permission: HoursPermissionState::Disabled,
            appetite: saved.appetite,
        }
        .capture(eligible.task(), source)
        .expect("과제 근거")
    }

    fn evaluation_inputs(
        source: &MasterInstrument,
        now: Timestamp,
        raw_portfolio: Portfolio,
    ) -> EvaluateSignalInputs {
        let run_ctx = sample_estimate_run_context("run-lifetime").expect("문맥");
        let cal_key = CalibrationKey::new(run_ctx.model, run_ctx.horizon);
        let head = CalibrationLedgerHead::new(cal_key.clone(), CalibrationPosition::new(0));
        let table = Calibration::try_new(cal_key, &[]).expect("표");
        let zero = Ratio::parse(&NumericInput::try_new("0").expect("0")).expect("비율");
        let rate = CostRate::try_new(zero).expect("수수료율");
        let commission = CommissionRateFact::from_commissions_result(
            Market::Kr,
            rate,
            CommissionValidity::try_new(None, None).expect("유효"),
        );
        let maturity = Timestamp::from_parts(
            UnixSeconds::new(
                sample_day(65)
                    .expect("날")
                    .utc_seconds()
                    .as_i64()
                    .checked_add(3_600)
                    .expect("만기"),
            ),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("만기 시각");
        EvaluateSignalInputs {
            calibration: Some(CalibrationSnapshot::try_new(table, head.clone()).expect("스냅숏")),
            calibration_head: Some(head),
            valuation: Some(raw_portfolio.evaluate(None)),
            policy: Policy::new(InvestorProfile::default()),
            assignments: sectors(source, now),
            security: MasterInstrumentFacts::try_new(vec![source.clone()])
                .expect("마스터")
                .policy_security_facts(),
            target_price: Some(
                source
                    .price_observation(price("100"), sample_local(now).expect("현지"))
                    .expect("시세"),
            ),
            calendars: sample_kr_calendars(60, 66).expect("달력"),
            quantity_costs: Some(SignalQuantityCosts {
                fx: OrderFxRates::missing(),
                commission: commission.clone(),
            }),
            restoration: Some(application::SignalRestorationBasis {
                master: source.clone(),
                holding_masters: Vec::new(),
                estimate: stored_estimate(source),
                commission,
                tax: TradeTaxFact::from_schedule_result(Market::Kr, rate, rate),
                maturity,
                portfolio: Some(raw_portfolio),
                rate: None,
            }),
        }
    }

    fn draft_inputs(
        source: &MasterInstrument,
        now: Timestamp,
        holding: Option<(Holding, SellableQuantityFact)>,
    ) -> DraftProposalInputs {
        let (rows, sellable) = match holding {
            Some((row, fact)) => (vec![row], Some(fact)),
            None => (Vec::new(), None),
        };
        let raw_portfolio = Portfolio::new(
            rows,
            BuyingPower::new(krw("10000"), now),
            BuyingPower::new(usd("0"), now),
        )
        .expect("포트");
        let quote_instrument = source.quote_instrument().expect("시세 종목");
        DraftProposalInputs {
            evaluation: evaluation_inputs(source, now, raw_portfolio),
            master: source.clone(),
            book: Orderbook::try_new(OrderbookInput {
                instrument: quote_instrument.clone(),
                currency: Currency::Krw,
                asks: vec![OrderbookLevelInput {
                    price: price("100"),
                    volume: quantity("23"),
                }],
                bids: vec![OrderbookLevelInput {
                    price: price("99"),
                    volume: quantity("17"),
                }],
                timestamp: Some(now),
                collected_at: now,
            })
            .expect("호가"),
            limits: PriceLimits::try_new(PriceLimitsInput {
                instrument: quote_instrument,
                currency: Currency::Krw,
                lower: Some(price("50")),
                upper: Some(price("200")),
                timestamp: now,
                collected_at: now,
            })
            .expect("가격 제한"),
            sellable_quantity: sellable,
        }
    }

    fn submission_input(
        cal_key: CalibrationKey,
        probability: &str,
        url: NormalizedUrl,
        now: Timestamp,
        metadata: domain::EstimateMetadata<application::ReasoningEffort>,
    ) -> EstimateSubmissionInput {
        let eligible = sample_cost_eligible_task().expect("적격 과제");
        let submission = SignalSubmission::create(
            SignalTaskKey::from_task(&eligible),
            cal_key,
            AiProbability::parse(&AiProbabilityInput::try_new(probability).expect("입력"))
                .expect("확률"),
            Some(
                Evidence::try_new(vec![EvidenceRef::Web(
                    EvidenceUrl::try_new(url).expect("근거 URL"),
                )])
                .expect("근거"),
            ),
            now,
        )
        .expect("제출 생성");
        EstimateSubmissionInput {
            task_id: CalibrationEstimateId::try_new("task-old").expect("과제 ID"),
            submission,
            narrative: EstimateNarrative {
                rationale: UntrustedText::try_new("근거").expect("근거"),
                counterargument: UntrustedText::try_new("반론").expect("반론"),
            },
            metadata,
        }
    }

    fn seeded_signal_repo(
        source: &MasterInstrument,
        data: &StaticData,
        probability: &str,
        now: Timestamp,
        account: &AccountId,
    ) -> MemorySignalEvaluationRepository {
        let run_ctx = sample_estimate_run_context("run-lifetime").expect("문맥");
        let cal_key = CalibrationKey::new(run_ctx.model.clone(), run_ctx.horizon);
        let assignments = EstimateAssignments::default()
            .issue(
                CalibrationEstimateId::try_new("task-old").expect("과제 ID"),
                run_ctx.run.clone(),
                sample_cost_eligible_task().expect("적격 과제"),
            )
            .expect("발급");
        let repository = MemorySignalEvaluationRepository::new(assignments);
        repository.select_account(account.clone());
        repository
            .advance_calibration_head(CalibrationLedgerHead::new(
                cal_key.clone(),
                CalibrationPosition::new(0),
            ))
            .expect("위치");
        let bus = EventBusBuilder::default().build();
        let url = NormalizedUrl::try_new("https://example.com/evidence").expect("URL");
        let submission = submission_input(cal_key, probability, url.clone(), now, run_ctx.metadata);
        block_on(SubmitEstimate::new(&repository, &bus).execute(
            &AiRunId::try_new("run-lifetime").expect("실행"),
            vec![submission],
        ))
        .expect("제출");
        let snapshot = block_on(repository.snapshot(&source.row().instrument_id)).expect("상태");
        repository.save_sources(
            snapshot.submission.expect("과제"),
            application::SignalSourceFacts {
                items: vec![CollectedItem::from_web(
                    url,
                    UntrustedText::try_new("source").expect("제목"),
                    None,
                )],
                disclosures: Vec::new(),
                tools: Vec::new(),
            },
        );
        block_on(EvaluateSignals::new(&repository, data, &bus).execute(
            &source.row().instrument_id,
            now,
            BuySignalOccurrenceId::try_new("occ-lifetime").expect("발생"),
        ))
        .expect("평가");
        repository
    }

    fn run_draft_with_lifetime(
        source: &MasterInstrument,
        data: &StaticData,
        probability: &str,
        id_raw: &str,
        lifetime: ProposalLifetime,
    ) -> (
        domain::Proposal<domain::Draft>,
        domain::Proposal<domain::Draft>,
    ) {
        let now = sample_day(60).expect("날");
        let account = AccountId::new(4321);
        let repository = seeded_signal_repo(source, data, probability, now, &account);
        let bus = EventBusBuilder::default().build();
        let id = ProposalId::new(ClientOrderId::try_new(id_raw).expect("제안 ID"));
        let outcome = block_on(
            DraftProposal::new(
                &repository,
                data,
                &NoopScheduler,
                &SteppedClock::new(now),
                &bus,
            )
            .with_lifetime(lifetime)
            .execute(&source.row().instrument_id, &account, id.clone()),
        )
        .expect("초안 작성");
        let DraftProposalOutcome::Created { proposal, .. } = outcome else {
            panic!("초안이 생성되어야 한다");
        };
        let replayed = block_on(repository.draft(&id, source))
            .expect("저장 조회")
            .expect("복원된 초안");
        (*proposal, replayed)
    }

    #[test]
    fn update_investor_profile_and_risk_settings_preserve_non_common_and_lifetime() {
        let repository = memory_settings();
        let presence = ScriptedPresence::new([], [RiskChangeConfirmation::Confirmed]);
        let events = EventBusBuilder::default().build();
        let exclusions = Exclusions::try_new(Vec::new(), vec![ExcludedSecurityType::Etf])
            .expect("제외")
            .with_non_common_shares(NonCommonShareExclusion::Exclude);
        let request = InvestorProfileRequest {
            horizon: HorizonSelection::WeeksToMonths,
            risk_appetite: RiskAppetite::Neutral,
            exclusions,
            weight_caps: WeightCaps::default(),
        };
        let profile_outcome =
            block_on(UpdateInvestorProfile::new(&repository, &presence, &events).execute(request))
                .expect("프로필 저장");
        assert_eq!(
            profile_outcome,
            RiskSettingsChangeOutcome::Changed(DeliveryReport::default())
        );

        let five_min = ProposalLifetime::try_new(SpanSeconds::new(300)).expect("5분");
        let risk_outcome = block_on(
            ChangeRiskSettings::new(&repository, &presence, &events).execute(risk_with(300, 10)),
        )
        .expect("위험 설정 저장");
        assert_eq!(
            risk_outcome,
            RiskSettingsChangeOutcome::Changed(DeliveryReport::default())
        );

        let stored_profile = block_on(repository.profile())
            .expect("조회")
            .expect("저장됨");
        assert_eq!(
            stored_profile.exclusions().non_common_shares(),
            NonCommonShareExclusion::Exclude
        );
        let stored_risk = block_on(repository.risk_settings())
            .expect("위험 조회")
            .expect("저장됨");
        assert_eq!(stored_risk.proposal_lifetime(), five_min);
        assert_eq!(
            stored_profile.horizon().selection(),
            InvestorProfile::default().horizon().selection()
        );
    }

    fn audit_harness() -> (
        MemorySettingsRepository,
        MemoryAuditLog,
        SteppedClock,
        application::EventBus,
        Arc<RwLock<Vec<DomainEvent>>>,
    ) {
        let audit = MemoryAuditLog::default();
        for _ in 0_u8..8_u8 {
            audit.script_append().push(MemoryReply::Memory);
        }
        let now = Timestamp::from_parts(
            UnixSeconds::new(1_760_000_000),
            Nanosecond::new(0),
            OffsetSeconds::new(32_400),
        )
        .expect("시각");
        let received = Arc::new(RwLock::new(Vec::new()));
        let mut bus_builder = EventBusBuilder::default();
        bus_builder.subscribe(
            std::iter::once(DomainEventKind::SettingsChanged).collect(),
            EventCollector(Arc::clone(&received)),
        );
        (
            memory_settings(),
            audit,
            SteppedClock::new(now),
            bus_builder.build(),
            received,
        )
    }

    #[test]
    fn change_risk_settings_confirms_audits_and_publishes_on_hourly_limit_changes() {
        let (repository, audit, clock, events, received) = audit_harness();
        let presence = ScriptedPresence::new(
            [],
            [
                RiskChangeConfirmation::Denied,
                RiskChangeConfirmation::Confirmed,
                RiskChangeConfirmation::Confirmed,
            ],
        );
        let use_case = ChangeRiskSettings::with_audit(
            &repository,
            &presence,
            &events,
            RiskAudit::new(&audit, &clock),
        );

        assert_eq!(
            block_on(use_case.execute(risk_with(600, 3))).expect("축소"),
            RiskSettingsChangeOutcome::Changed(DeliveryReport::default())
        );
        assert_eq!(
            block_on(use_case.execute(risk_with(600, 5))).expect("완화 거부"),
            RiskSettingsChangeOutcome::Denied
        );
        assert_eq!(
            block_on(repository.risk_settings())
                .expect("조회")
                .expect("유지")
                .hourly_order_limit(),
            limit(3)
        );
        assert_eq!(
            block_on(use_case.execute(risk_with(600, 5))).expect("완화 5건"),
            RiskSettingsChangeOutcome::Changed(DeliveryReport::default())
        );
        assert_eq!(
            block_on(use_case.execute(risk_with(600, 10))).expect("완화 10건"),
            RiskSettingsChangeOutcome::Changed(DeliveryReport::default())
        );
        assert_eq!(received.read().expect("이벤트").len(), 3_usize);
        let entries = audit.entries();
        assert!(entries.iter().any(|entry| {
            entry.kind()
                == &AuditKind::RiskChangeConfirmationRecorded {
                    change: RiskChange::EnableOrders,
                    outcome: RiskChangeConfirmation::Denied,
                }
        }));
        assert!(entries.iter().any(|entry| {
            entry.kind()
                == &AuditKind::RiskChangeConfirmationRecorded {
                    change: RiskChange::EnableOrders,
                    outcome: RiskChangeConfirmation::Confirmed,
                }
        }));
    }

    #[test]
    fn draft_proposal_with_five_minute_lifetime_sets_expiry_for_buy_and_sell() {
        let source = sample_master().expect("마스터");
        let now = sample_day(60).expect("날");
        let five_min = ProposalLifetime::try_new(SpanSeconds::new(300)).expect("5분");
        let expected_expiry = Timestamp::from_parts(
            UnixSeconds::new(
                now.utc_seconds()
                    .as_i64()
                    .checked_add(300)
                    .expect("300초 뒤"),
            ),
            now.nanosecond(),
            now.offset_seconds(),
        )
        .expect("만료 시각");

        let buy_data = StaticData(draft_inputs(&source, now, None));
        let (buy_draft, buy_replayed) =
            run_draft_with_lifetime(&source, &buy_data, "99", "p-buy-300", five_min);
        assert_eq!(buy_draft.expires_at(), expected_expiry);
        assert_eq!(buy_replayed.expires_at(), expected_expiry);

        let account = AccountId::new(4321);
        let holding = Holding::new(
            source.order_instrument().expect("종목"),
            quantity("10"),
            AcquisitionPrice::try_new(krw("87")).expect("매입가"),
            HoldingObservation::new(Some(price("100")), None, now),
        )
        .expect("보유");
        let sell_instrument = source
            .order_gate_facts()
            .and_then(|facts| facts.instrument_for(OrderSide::Sell))
            .expect("매도 종목");
        let sellable =
            SellableQuantityFact::from_lookup_result(account, sell_instrument, quantity("10"), now)
                .expect("매도가능수량");
        let sell_data = StaticData(draft_inputs(&source, now, Some((holding, sellable))));
        let (sell_draft, sell_replayed) =
            run_draft_with_lifetime(&source, &sell_data, "1", "p-sell-300", five_min);
        assert_eq!(sell_draft.expires_at(), expected_expiry);
        assert_eq!(sell_replayed.expires_at(), expected_expiry);
    }
}
