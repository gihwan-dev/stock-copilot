#[cfg(test)]
mod tests {
    mod a27_fixtures;
    use a27_fixtures as fixtures;
    use application::{
        DraftProposal, DraftProposalData, DraftProposalError, DraftProposalInputs,
        DraftProposalOutcome, EvaluateSignalInputs, EvaluateSignals, EventBusBuilder,
        EventSubscriber, ProposalRepository, ReestimateScheduler, SignalEvaluationData,
        SignalQuantityCosts, SignalRepository, StoredSignal, SubmitEstimate, SubscriberFailure,
        SystemPortError,
    };
    use domain::{
        AccountId, BuySignalOccurrenceId, Calibration, CalibrationSnapshot, CheckResult,
        ClientOrderId, CommissionRateFact, CommissionValidity, CostRate, Currency, InstrumentId,
        InvestorProfile, IssuedEstimateTaskId, Market, MasterInstrument, MasterInstrumentFacts,
        OrderFxRates, Orderbook, OrderbookInput, OrderbookLevelInput, Policy, PriceLimits,
        PriceLimitsInput, ProposalId, SectorAssignments, SectorCatalog, SectorComposition,
        SectorDepth, SectorId, SectorMetadataRow, SectorStockRow, Timestamp, ValidationCheck,
    };
    use std::{
        future::Future,
        sync::{Arc, Barrier, RwLock},
        task::{Context, Poll, Waker},
    };
    use testkit_ports::memory::MemorySignalEvaluationRepository;

    fn run<F: Future>(future: F) -> F::Output {
        let mut pinned = std::pin::pin!(future);
        match pinned
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(value) => value,
            Poll::Pending => panic!("가짜는 즉시 완료"),
        }
    }

    fn kr_stored_estimate(source: &MasterInstrument) -> domain::StoredEstimateEvidence {
        let high = if source.row().instrument_id == fixtures::master().row().instrument_id {
            "102"
        } else {
            "104"
        };
        let eligible = fixtures::eligible_for_master(high, source);
        fixtures::candidate_stored_task(
            eligible.task(),
            source,
            domain::Horizon::new(domain::HorizonSelection::FewDays),
        )
        .expect("과제 근거")
    }

    fn draft_evidence(
        source: &MasterInstrument,
        proposal: &domain::Proposal<domain::Draft>,
    ) -> domain::DraftRestoreEvidence {
        let card = source
            .price_observation(
                fixtures::price("100"),
                fixtures::local(proposal.created_at()),
            )
            .expect("시세");
        domain::DraftRestoreEvidence::capture(
            proposal,
            kr_stored_estimate(source),
            source,
            domain::ProposalLifetime::default(),
            &card,
        )
        .expect("초안 근거")
    }

    fn inputs(source: &MasterInstrument, now: Timestamp) -> EvaluateSignalInputs {
        let head = fixtures::head(0);
        let table = Calibration::try_new(fixtures::calibration_key(), &[]).expect("표");
        let raw_portfolio = domain::Portfolio::new(
            vec![],
            domain::BuyingPower::new(fixtures::money("10000", Currency::Krw), now),
            domain::BuyingPower::new(fixtures::money("0", Currency::Usd), now),
        )
        .expect("포트");
        let portfolio = raw_portfolio.evaluate(None);
        let assignments = sectors(source, now);
        let rate = CostRate::try_new(fixtures::ratio("0")).expect("수수료율");
        let commission = CommissionRateFact::from_commissions_result(
            Market::Kr,
            rate,
            CommissionValidity::try_new(None, None).expect("유효"),
        );
        let maturity = fixtures::at(
            fixtures::day(65)
                .utc_seconds()
                .as_i64()
                .checked_add(3600)
                .expect("만기"),
        );
        EvaluateSignalInputs {
            calibration: Some(CalibrationSnapshot::try_new(table, head.clone()).expect("스냅숏")),
            calibration_head: Some(head),
            valuation: Some(portfolio),
            policy: Policy::new(InvestorProfile::default()),
            assignments,
            security: MasterInstrumentFacts::try_new(vec![source.clone()])
                .expect("마스터")
                .policy_security_facts(),
            target_price: Some(
                source
                    .price_observation(fixtures::price("100"), fixtures::local(now))
                    .expect("시세"),
            ),
            calendars: (60..=66)
                .map(|day| fixtures::calendar(day, &Market::Kr))
                .collect(),
            quantity_costs: Some(SignalQuantityCosts {
                fx: OrderFxRates::missing(),
                commission: commission.clone(),
            }),
            restoration: Some(application::SignalRestorationBasis {
                master: source.clone(),
                holding_masters: vec![],
                estimate: kr_stored_estimate(source),
                commission,
                tax: domain::TradeTaxFact::from_schedule_result(Market::Kr, rate, rate),
                maturity,
                portfolio: Some(raw_portfolio),
                rate: None,
            }),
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
            domain::KnownMarket::Kr,
            vec![SectorStockRow {
                symbol: source.row().symbol.clone(),
                currency: Currency::Krw,
                market_capitalization: Some(domain::NumericInput::try_new("100000").expect("입력")),
                trading_amount: None,
            }],
            now,
        )
        .expect("구성");
        let assignment =
            domain::sector_assignment_from_compositions(source, &catalog, &[composition])
                .expect("배정");
        SectorAssignments::try_new(vec![assignment]).expect("분류")
    }

    fn market(source: &MasterInstrument, now: Timestamp) -> DraftProposalInputs {
        let instrument = source.quote_instrument().expect("시세 종목");
        let book = Orderbook::try_new(OrderbookInput {
            instrument: instrument.clone(),
            currency: Currency::Krw,
            asks: vec![OrderbookLevelInput {
                price: fixtures::price("100"),
                volume: fixtures::quantity("23"),
            }],
            bids: vec![OrderbookLevelInput {
                price: fixtures::price("99"),
                volume: fixtures::quantity("17"),
            }],
            timestamp: Some(now),
            collected_at: now,
        })
        .expect("호가");
        let limits = PriceLimits::try_new(PriceLimitsInput {
            instrument,
            currency: Currency::Krw,
            lower: Some(fixtures::price("50")),
            upper: Some(fixtures::price("200")),
            timestamp: now,
            collected_at: now,
        })
        .expect("가격 제한");
        DraftProposalInputs {
            evaluation: inputs(source, now),
            master: source.clone(),
            book,
            limits,
            sellable_quantity: None,
        }
    }

    struct Data(RwLock<DraftProposalInputs>);
    impl Data {
        fn new(value: DraftProposalInputs) -> Self {
            Self(RwLock::new(value))
        }
    }
    impl DraftProposalData for Data {
        fn inputs(
            &self,
            _instrument: &InstrumentId,
            _account: &AccountId,
            _current: &StoredSignal,
            _now: Timestamp,
        ) -> impl Future<Output = Result<DraftProposalInputs, SystemPortError>> + Send {
            std::future::ready(Ok(self.0.read().expect("입력").clone()))
        }
    }
    struct PairedData<'a> {
        inputs: DraftProposalInputs,
        barrier: &'a Barrier,
    }
    impl<'a> PairedData<'a> {
        const fn new(inputs: DraftProposalInputs, barrier: &'a Barrier) -> Self {
            Self { inputs, barrier }
        }
    }
    impl DraftProposalData for PairedData<'_> {
        fn inputs(
            &self,
            _instrument: &InstrumentId,
            _account: &AccountId,
            _current: &StoredSignal,
            _now: Timestamp,
        ) -> impl Future<Output = Result<DraftProposalInputs, SystemPortError>> + Send {
            self.barrier.wait();
            std::future::ready(Ok(self.inputs.clone()))
        }
    }
    impl SignalEvaluationData for Data {
        fn inputs(
            &self,
            _record: &domain::EstimateSubmissionRecord<
                application::AiRunId,
                application::ReasoningEffort,
            >,
            _now: Timestamp,
        ) -> impl Future<Output = Result<EvaluateSignalInputs, SystemPortError>> + Send {
            std::future::ready(Ok(self.0.read().expect("입력").evaluation.clone()))
        }
    }
    struct AdvancingData<'a> {
        inputs: DraftProposalInputs,
        clock: &'a testkit_ports::SteppedClock,
        to: Timestamp,
    }
    impl DraftProposalData for AdvancingData<'_> {
        fn inputs(
            &self,
            _instrument: &InstrumentId,
            _account: &AccountId,
            _current: &StoredSignal,
            _now: Timestamp,
        ) -> impl Future<Output = Result<DraftProposalInputs, SystemPortError>> + Send {
            self.clock.advance_to(self.to).expect("시간 전진");
            std::future::ready(Ok(self.inputs.clone()))
        }
    }
    struct HeadAdvancingData<'a> {
        inputs: DraftProposalInputs,
        repository: &'a MemorySignalEvaluationRepository,
        next: RwLock<Option<domain::CalibrationLedgerHead>>,
    }
    impl DraftProposalData for HeadAdvancingData<'_> {
        fn inputs(
            &self,
            _instrument: &InstrumentId,
            _account: &AccountId,
            _current: &StoredSignal,
            _now: Timestamp,
        ) -> impl Future<Output = Result<DraftProposalInputs, SystemPortError>> + Send {
            let next = self.next.write().expect("원장").take();
            if let Some(head) = next {
                self.repository
                    .advance_calibration_head(head)
                    .expect("위치 전진");
            }
            std::future::ready(Ok(self.inputs.clone()))
        }
    }
    #[derive(Default)]
    struct Scheduler {
        calls: RwLock<Vec<(InstrumentId, IssuedEstimateTaskId)>>,
        error: Option<SystemPortError>,
    }
    impl ReestimateScheduler for Scheduler {
        fn schedule(
            &self,
            instrument: &InstrumentId,
            task: &IssuedEstimateTaskId,
        ) -> impl Future<Output = Result<application::WriteCompleted, SystemPortError>> + Send
        {
            self.calls
                .write()
                .expect("호출")
                .push((instrument.clone(), task.clone()));
            std::future::ready(self.error.map_or(Ok(application::WriteCompleted), Err))
        }
    }
    struct DraftHarness<'a> {
        repository: &'a MemorySignalEvaluationRepository,
        data: &'a Data,
        scheduler: &'a Scheduler,
        bus: &'a application::EventBus,
    }
    impl DraftHarness<'_> {
        fn execute(
            &self,
            instrument: &InstrumentId,
            at: Timestamp,
            id: ProposalId,
        ) -> Result<DraftProposalOutcome, DraftProposalError> {
            run(DraftProposal::new(
                self.repository,
                self.data,
                self.scheduler,
                &testkit_ports::SteppedClock::new(at),
                self.bus,
            )
            .execute(instrument, &AccountId::new(4321), id))
        }
    }
    struct Receiver(Arc<RwLock<Vec<domain::DomainEvent>>>);
    impl EventSubscriber for Receiver {
        fn on_event(&self, event: &domain::DomainEvent) -> Result<(), SubscriberFailure> {
            self.0
                .write()
                .map_err(|_error| SubscriberFailure::Unavailable)?
                .push(event.clone());
            Ok(())
        }
    }
    struct StoredObserver {
        repository: Arc<MemorySignalEvaluationRepository>,
        master: MasterInstrument,
        observed: Arc<RwLock<Vec<ProposalId>>>,
    }
    impl EventSubscriber for StoredObserver {
        fn on_event(&self, event: &domain::DomainEvent) -> Result<(), SubscriberFailure> {
            let domain::DomainEvent::ProposalCreated(id) = event else {
                return Err(SubscriberFailure::Unavailable);
            };
            let stored = run(self.repository.draft(id, &self.master))
                .map_err(|_error| SubscriberFailure::Unavailable)?;
            if stored.is_none() {
                return Err(SubscriberFailure::Unavailable);
            }
            self.observed
                .write()
                .map_err(|_error| SubscriberFailure::Unavailable)?
                .push(id.clone());
            Ok(())
        }
    }
    fn event_bus() -> (application::EventBus, Arc<RwLock<Vec<domain::DomainEvent>>>) {
        let events = Arc::new(RwLock::new(vec![]));
        let mut builder = EventBusBuilder::default();
        builder.subscribe(
            [
                domain::DomainEventKind::ProposalCreated,
                domain::DomainEventKind::SignalCleared,
            ]
            .into_iter()
            .collect(),
            Receiver(Arc::clone(&events)),
        );
        (builder.build(), events)
    }
    fn seeded(source: &MasterInstrument, data: &Data) -> MemorySignalEvaluationRepository {
        let repository = MemorySignalEvaluationRepository::new(fixtures::assignments());
        repository.select_account(AccountId::new(4321));
        repository
            .advance_calibration_head(fixtures::head(0))
            .expect("위치");
        let bus = EventBusBuilder::default().build();
        submit(&repository, &bus, "task-old", source);
        run(EvaluateSignals::new(&repository, data, &bus).execute(
            &source.row().instrument_id,
            fixtures::day(60),
            BuySignalOccurrenceId::try_new("first-occurrence").expect("발생"),
        ))
        .expect("평가");
        repository
    }
    fn submit(
        repository: &MemorySignalEvaluationRepository,
        bus: &application::EventBus,
        name: &str,
        source: &MasterInstrument,
    ) {
        run(SubmitEstimate::new(repository, bus).execute(
            &fixtures::run_id(),
            vec![fixtures::input(name, "99", source)],
        ))
        .expect("제출");
        let snapshot = run(repository.snapshot(&source.row().instrument_id)).expect("상태");
        repository.save_sources(
            snapshot.submission.expect("과제"),
            application::SignalSourceFacts {
                items: vec![fixtures::item()],
                disclosures: vec![],
                tools: vec![],
            },
        );
    }
    fn proposal_id(value: &str) -> ProposalId {
        ProposalId::new(ClientOrderId::try_new(value).expect("주문 ID"))
    }

    fn current_observation(data: &Data) -> domain::PriceObservation {
        data.0
            .read()
            .expect("입력")
            .evaluation
            .target_price
            .clone()
            .expect("시세")
    }

    fn independent_draft(
        source: &MasterInstrument,
        data: &Data,
        now: Timestamp,
        id: ProposalId,
    ) -> Box<domain::Proposal<domain::Draft>> {
        let repository = seeded(source, data);
        let bus = EventBusBuilder::default().build();
        let Ok(DraftProposalOutcome::Created { proposal, .. }) = run(DraftProposal::new(
            &repository,
            data,
            &Scheduler::default(),
            &testkit_ports::SteppedClock::new(now),
            &bus,
        )
        .execute(&source.row().instrument_id, &AccountId::new(4321), id)) else {
            panic!("독립 초안")
        };
        proposal
    }

    fn current_buy_plan(
        repository: &MemorySignalEvaluationRepository,
        source: &MasterInstrument,
        data: &Data,
        now: Timestamp,
    ) -> domain::BuyQuantityPlan {
        let bus = EventBusBuilder::default().build();
        let result = run(EvaluateSignals::new(repository, data, &bus).execute(
            &source.row().instrument_id,
            now,
            BuySignalOccurrenceId::try_new("later-occurrence").expect("ID"),
        ))
        .expect("재평가");
        let application::EvaluateSignalOutcome::Applied {
            quantity: Some(domain::BuyQuantityDecision::Plan(plan)),
            ..
        } = result
        else {
            panic!("매수 수량 계획 필요")
        };
        *plan
    }

    fn calculated_limit(
        source: &MasterInstrument,
        now: Timestamp,
        ask: &str,
        side: domain::OrderSide,
    ) -> domain::CalculatedLimitPrice {
        let mut facts = market(source, now);
        facts.book = Orderbook::try_new(OrderbookInput {
            instrument: source.quote_instrument().expect("종목"),
            currency: Currency::Krw,
            asks: vec![OrderbookLevelInput {
                price: fixtures::price(ask),
                volume: fixtures::quantity("23"),
            }],
            bids: vec![OrderbookLevelInput {
                price: fixtures::price("98"),
                volume: fixtures::quantity("17"),
            }],
            timestamp: Some(now),
            collected_at: now,
        })
        .expect("호가");
        let table = domain::TickTable::from_master(source).expect("호가 단위");
        domain::calculate_limit_price(&facts.book, Some(&table), &facts.limits, side, now)
            .expect("지정가")
    }

    #[test]
    fn buy_intent_rejects_wrong_direction_internal_id_and_higher_limit() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let plan = current_buy_plan(&repository, &source, &data, now);
        let key = ClientOrderId::try_new("limit-test").expect("ID");
        let sell = calculated_limit(&source, now, "100", domain::OrderSide::Sell);
        assert_eq!(
            application::buy_limit_intent(&plan, &sell, AccountId::new(4321), key.clone()),
            Err(application::BuyLimitIntentError::Direction)
        );
        let mut row = source.row().clone();
        row.instrument_id = fixtures::id("other-id");
        let foreign = MasterInstrument::try_new(row).expect("다른 ID");
        let other = calculated_limit(&foreign, now, "100", domain::OrderSide::Buy);
        assert_eq!(
            application::buy_limit_intent(&plan, &other, AccountId::new(4321), key.clone()),
            Err(application::BuyLimitIntentError::Instrument)
        );
        let too_high = calculated_limit(&source, now, "101", domain::OrderSide::Buy);
        assert_eq!(
            application::buy_limit_intent(&plan, &too_high, AccountId::new(4321), key),
            Err(application::BuyLimitIntentError::RecalculateRequired)
        );
    }

    #[test]
    fn no_current_signal_returns_without_a_draft() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = MemorySignalEvaluationRepository::new(fixtures::assignments());
        let scheduler = Scheduler::default();
        let (bus, events) = event_bus();
        let outcome = run(DraftProposal::new(
            &repository,
            &data,
            &scheduler,
            &testkit_ports::SteppedClock::new(now),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            proposal_id("no-signal"),
        ));
        let Ok(DraftProposalOutcome::NoSignal) = outcome else {
            panic!("신호 없음")
        };
        assert_eq!(repository.draft_attempts(), 0);
        assert!(events.read().expect("이벤트").is_empty());
    }

    #[test]
    fn proposal_created_subscriber_can_read_the_saved_draft() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = Arc::new(seeded(&source, &data));
        let observed = Arc::new(RwLock::new(Vec::new()));
        let mut builder = EventBusBuilder::default();
        builder.subscribe(
            std::iter::once(domain::DomainEventKind::ProposalCreated).collect(),
            StoredObserver {
                repository: Arc::clone(&repository),
                master: source.clone(),
                observed: Arc::clone(&observed),
            },
        );
        let result = run(DraftProposal::new(
            repository.as_ref(),
            &data,
            &Scheduler::default(),
            &testkit_ports::SteppedClock::new(now),
            &builder.build(),
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            proposal_id("event-order"),
        ))
        .expect("초안");
        let DraftProposalOutcome::Created { delivery, .. } = result else {
            panic!("초안")
        };
        assert_eq!(delivery.failures, []);
        assert_eq!(
            observed.read().expect("수신").as_slice(),
            &[proposal_id("event-order")]
        );
    }

    fn assert_open_fields(proposal: &domain::Proposal<domain::Draft>, now: Timestamp) {
        assert_eq!(proposal.id(), &proposal_id("draft-4321"));
        assert_eq!(proposal.intent().account_id(), &AccountId::new(4321));
        assert_eq!(proposal.created_at(), now);
        assert_eq!(
            proposal.expires_at(),
            fixtures::at(now.utc_seconds().as_i64().checked_add(600).expect("만료"))
        );
        assert_eq!(
            proposal.intent().symbol(),
            &domain::Symbol::try_new("005930").expect("코드")
        );
        assert_eq!(
            proposal.intent().terms(),
            domain::HistoricalOrderTerms::KrLimit {
                side: domain::OrderSide::Buy,
                quantity: domain::HistoricalWholeQuantity::try_new(fixtures::quantity("1"))
                    .expect("수량"),
                price: domain::KrOrderPrice::try_new(fixtures::price("100")).expect("가격"),
            }
        );
    }

    #[test]
    fn open_market_saves_draft_and_public_validation_remains_closed() {
        let source = fixtures::master();
        let domain::SignalDecision::Buy(_) = fixtures::decision(&source, "99", None) else {
            panic!("예상한 결과가 아님")
        };
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let bus = EventBusBuilder::default().build();
        let outcome = run(DraftProposal::new(
            &repository,
            &data,
            &Scheduler::default(),
            &testkit_ports::SteppedClock::new(now),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            proposal_id("draft-4321"),
        ))
        .expect("초안");
        let DraftProposalOutcome::Created { proposal, .. } = outcome else {
            panic!("초안 필요")
        };
        assert_open_fields(&proposal, now);
        let observation = data
            .0
            .read()
            .expect("입력")
            .evaluation
            .target_price
            .clone()
            .expect("시세");
        let report = proposal
            .validate(now, observation)
            .expect_err("게이트 미확인");
        assert_eq!(
            report.result(ValidationCheck::Instrument),
            CheckResult::Unknown
        );
        assert_eq!(
            report.result(ValidationCheck::MarketHours),
            CheckResult::Unknown
        );
        assert_eq!(
            report.result(ValidationCheck::AvailableFundsOrQuantity),
            CheckResult::Unknown
        );
    }

    #[test]
    fn same_instrument_and_account_reuses_unexpired_draft() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let scheduler = Scheduler::default();
        let clock = testkit_ports::SteppedClock::new(now);
        let (bus, events) = event_bus();
        let usecase = DraftProposal::new(&repository, &data, &scheduler, &clock, &bus);
        let first_id = proposal_id("active-first");
        let second_id = proposal_id("active-second");
        let Ok(DraftProposalOutcome::Created { proposal, .. }) = run(usecase.execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            first_id.clone(),
        )) else {
            panic!("첫 초안")
        };
        assert_eq!(proposal.id(), &first_id);
        data.0.write().expect("입력").evaluation.quantity_costs = None;
        let Ok(DraftProposalOutcome::Existing { proposal_id }) = run(usecase.execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            second_id.clone(),
        )) else {
            panic!("기존 초안")
        };
        assert_eq!(proposal_id, first_id);
        assert!(
            run(repository.draft(&second_id, &source))
                .expect("조회")
                .is_none()
        );
        assert_eq!(
            events.read().expect("이벤트").as_slice(),
            &[domain::DomainEvent::ProposalCreated(first_id)]
        );
    }

    fn two_sectors(
        source: &MasterInstrument,
        other: &MasterInstrument,
        now: Timestamp,
    ) -> SectorAssignments {
        let tech = SectorId::try_new("tech").expect("기술");
        let finance = SectorId::try_new("finance").expect("금융");
        let catalog = SectorCatalog::from_response(
            vec![
                SectorMetadataRow {
                    id: tech.clone(),
                    name: domain::DisplayInstrumentName::try_new("기술").expect("이름"),
                    depth: SectorDepth::Major,
                    parent: None,
                },
                SectorMetadataRow {
                    id: finance.clone(),
                    name: domain::DisplayInstrumentName::try_new("금융").expect("이름"),
                    depth: SectorDepth::Major,
                    parent: None,
                },
            ],
            now,
        )
        .expect("목록");
        let comp = |id, symbol: &domain::Symbol| {
            SectorComposition::from_stocks_response(
                id,
                domain::KnownMarket::Kr,
                vec![SectorStockRow {
                    symbol: symbol.clone(),
                    currency: Currency::Krw,
                    market_capitalization: Some(
                        domain::NumericInput::try_new("100000").expect("입력"),
                    ),
                    trading_amount: None,
                }],
                now,
            )
            .expect("구성")
        };
        let compositions = [
            comp(tech, &source.row().symbol),
            comp(finance, &other.row().symbol),
        ];
        SectorAssignments::try_new(vec![
            domain::sector_assignment_from_compositions(source, &catalog, &compositions)
                .expect("배정"),
            domain::sector_assignment_from_compositions(other, &catalog, &compositions)
                .expect("타 배정"),
        ])
        .expect("분류")
    }

    fn low_cash_same_total_market(
        source: &MasterInstrument,
        now: Timestamp,
    ) -> DraftProposalInputs {
        let mut facts = market(source, now);
        let mut other_row = source.row().clone();
        other_row.instrument_id = fixtures::id("other-holding");
        other_row.symbol = domain::Symbol::try_new("000660").expect("코드");
        let other = MasterInstrument::try_new(other_row).expect("다른 종목");
        facts.evaluation.assignments = two_sectors(source, &other, now);
        facts.evaluation.security =
            MasterInstrumentFacts::try_new(vec![source.clone(), other.clone()])
                .expect("마스터")
                .policy_security_facts();
        let holding = domain::Holding::new(
            other.order_instrument().expect("주문 종목"),
            fixtures::quantity("1"),
            domain::AcquisitionPrice::try_new(fixtures::money("9950", Currency::Krw))
                .expect("매입가"),
            domain::HoldingObservation::new(Some(fixtures::price("9950")), None, now),
        )
        .expect("보유");
        let raw_portfolio = domain::Portfolio::new(
            vec![holding],
            domain::BuyingPower::new(fixtures::money("50", Currency::Krw), now),
            domain::BuyingPower::new(fixtures::money("0", Currency::Usd), now),
        )
        .expect("포트");
        facts.evaluation.valuation = Some(raw_portfolio.evaluate(None));
        let restoration = facts.evaluation.restoration.as_mut().expect("복원");
        restoration.holding_masters = vec![other];
        restoration.portfolio = Some(raw_portfolio);
        facts
    }

    #[test]
    fn different_account_supersedes_old_draft_even_with_same_policy_limit() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let scheduler = Scheduler::default();
        let clock = testkit_ports::SteppedClock::new(now);
        let (bus, events) = event_bus();
        let usecase = DraftProposal::new(&repository, &data, &scheduler, &clock, &bus);
        let first_id = proposal_id("acct-4321");
        let Ok(DraftProposalOutcome::Created { proposal, .. }) = run(usecase.execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            first_id.clone(),
        )) else {
            panic!("첫 계좌 초안")
        };
        assert_eq!(proposal.intent().account_id(), &AccountId::new(4321));
        repository.select_account(AccountId::new(8765));
        *data.0.write().expect("입력") = low_cash_same_total_market(&source, now);
        let second_id = proposal_id("acct-8765-low-cash");
        let second = run(usecase.execute(
            &source.row().instrument_id,
            &AccountId::new(8765),
            second_id.clone(),
        ));
        let Err(DraftProposalError::Quantity(domain::NoBuyQuantity::InsufficientBuyingPower)) =
            second
        else {
            panic!("현금 부족 계좌는 이전 계좌 초안을 재사용하지 않아야 한다: {second:?}")
        };
        assert!(
            run(repository.draft(&first_id, &source))
                .expect("대체")
                .is_none()
        );
        repository.select_account(AccountId::new(4321));
        assert!(
            run(repository.draft(&first_id, &source))
                .expect("복귀")
                .is_none()
        );
        repository.select_account(AccountId::new(8765));
        assert!(
            run(repository.draft(&second_id, &source))
                .expect("조회")
                .is_none()
        );
        assert_eq!(
            events.read().expect("이벤트").as_slice(),
            &[domain::DomainEvent::ProposalCreated(first_id)]
        );
    }

    #[test]
    fn different_account_creates_new_draft_and_supersedes_previous_account() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let scheduler = Scheduler::default();
        let clock = testkit_ports::SteppedClock::new(now);
        let (bus, events) = event_bus();
        let usecase = DraftProposal::new(&repository, &data, &scheduler, &clock, &bus);
        let first_id = proposal_id("switch-4321");
        let second_id = proposal_id("switch-8765");
        let Ok(DraftProposalOutcome::Created { .. }) = run(usecase.execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            first_id.clone(),
        )) else {
            panic!("첫 계좌 초안")
        };
        repository.select_account(AccountId::new(8765));
        let Ok(DraftProposalOutcome::Created { proposal, .. }) = run(usecase.execute(
            &source.row().instrument_id,
            &AccountId::new(8765),
            second_id.clone(),
        )) else {
            panic!("전환 계좌 초안")
        };
        assert_eq!(proposal.id(), &second_id);
        assert_eq!(proposal.intent().account_id(), &AccountId::new(8765));
        assert!(
            run(repository.draft(&first_id, &source))
                .expect("이전")
                .is_none()
        );
        assert!(
            run(repository.draft(&second_id, &source))
                .expect("현재")
                .is_some()
        );
        assert_eq!(
            events.read().expect("이벤트").as_slice(),
            &[
                domain::DomainEvent::ProposalCreated(first_id),
                domain::DomainEvent::ProposalCreated(second_id),
            ]
        );
    }

    #[test]
    fn concurrent_drafts_for_one_instrument_create_and_emit_once() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let seed_data = Data::new(market(&source, now));
        let repository = seeded(&source, &seed_data);
        let barrier = Barrier::new(2);
        let data = PairedData::new(market(&source, now), &barrier);
        let (scheduler, clock) = (Scheduler::default(), testkit_ports::SteppedClock::new(now));
        let (bus, events) = event_bus();
        let (first_id, second_id) = (proposal_id("race-first"), proposal_id("race-second"));
        let results =
            std::thread::scope(|scope| {
                let run_one =
                    |id| {
                        run(
                            DraftProposal::new(&repository, &data, &scheduler, &clock, &bus)
                                .execute(&source.row().instrument_id, &AccountId::new(4321), id),
                        )
                        .expect("결과")
                    };
                let (first_key, second_key) = (first_id.clone(), second_id.clone());
                let first = scope.spawn(move || run_one(first_key));
                let second = scope.spawn(move || run_one(second_key));
                (
                    first.join().expect("첫 호출"),
                    second.join().expect("두 호출"),
                )
            });
        let (created, existing) = match &results {
            (
                DraftProposalOutcome::Created { proposal, .. },
                DraftProposalOutcome::Existing { proposal_id },
            )
            | (
                DraftProposalOutcome::Existing { proposal_id },
                DraftProposalOutcome::Created { proposal, .. },
            ) => (proposal.id(), proposal_id),
            _ => panic!("한 초안과 기존 ID가 필요하다"),
        };
        assert_eq!(created, existing);
        let other = if created == &first_id {
            &second_id
        } else {
            &first_id
        };
        assert!(
            run(repository.draft(created, &source))
                .expect("저장")
                .is_some()
        );
        assert!(
            run(repository.draft(other, &source))
                .expect("조회")
                .is_none()
        );
        assert_eq!(
            events.read().expect("이벤트").as_slice(),
            &[domain::DomainEvent::ProposalCreated(created.clone())]
        );
    }

    fn draft_candidate<'a>(
        proposal: &'a domain::Proposal<domain::Draft>,
        evidence: &'a domain::DraftRestoreEvidence,
    ) -> application::DraftStoreCandidate<'a> {
        application::DraftStoreCandidate { proposal, evidence }
    }

    fn draft_check<'a>(
        account: &'a AccountId,
        at: Timestamp,
        observation: &'a domain::PriceObservation,
        master: &'a MasterInstrument,
    ) -> application::DraftCheck<'a> {
        application::DraftCheck {
            account,
            at,
            observation,
            master,
        }
    }

    #[test]
    fn concurrent_conditional_stores_atomically_choose_one_draft() {
        let (source, now) = (fixtures::master(), fixtures::day(60));
        let data = Data::new(market(&source, now));
        let first = independent_draft(&source, &data, now, proposal_id("atomic-first"));
        let second = independent_draft(&source, &data, now, proposal_id("atomic-second"));
        let repository = seeded(&source, &data);
        let snapshot = run(repository.snapshot(&source.row().instrument_id)).expect("신호");
        let (observation, account) = (current_observation(&data), AccountId::new(4321));
        let check = draft_check(&account, now, &observation, &source);
        let barrier = Barrier::new(3);
        let attempt = |proposal: &domain::Proposal<domain::Draft>| {
            let evidence = draft_evidence(&source, proposal);
            barrier.wait();
            run(repository.store_current_draft(
                &source.row().instrument_id,
                &snapshot,
                draft_candidate(proposal, &evidence),
                check,
            ))
            .expect("저장")
        };
        let results = std::thread::scope(|scope| {
            let one = scope.spawn(|| attempt(&first));
            let two = scope.spawn(|| attempt(&second));
            barrier.wait();
            (one.join().expect("첫 호출"), two.join().expect("두 호출"))
        });
        let winner = match &results {
            (
                application::ConditionalDraftOutcome::Stored,
                application::ConditionalDraftOutcome::Existing(id),
            ) => {
                assert_eq!(id, first.id());
                first.id()
            }
            (
                application::ConditionalDraftOutcome::Existing(id),
                application::ConditionalDraftOutcome::Stored,
            ) => {
                assert_eq!(id, second.id());
                second.id()
            }
            _ => panic!("한 저장과 같은 초안 ID가 필요하다"),
        };
        let other = if winner == first.id() {
            second.id()
        } else {
            first.id()
        };
        assert!(
            run(repository.draft(winner, &source))
                .expect("저장")
                .is_some()
        );
        assert!(
            run(repository.draft(other, &source))
                .expect("조회")
                .is_none()
        );
        assert_eq!(repository.draft_attempts(), 2);
    }

    #[test]
    fn unkeyed_store_cannot_bypass_instrument_uniqueness() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let proposal = independent_draft(&source, &data, now, proposal_id("unkeyed"));
        let evidence = draft_evidence(&source, &proposal);
        let repository = seeded(&source, &data);
        let error = SystemPortError::new(
            application::SystemPort::Repository,
            application::SystemFailure::InvalidData,
        );
        assert_eq!(
            run(repository.store_draft(&proposal, &evidence, &source)),
            Err(error)
        );
        assert!(
            run(repository.draft(proposal.id(), &source))
                .expect("초안")
                .is_none()
        );
    }

    #[test]
    fn different_internal_instruments_can_have_separate_drafts() {
        let first = fixtures::master();
        let second = fixtures::other_master();
        let now = fixtures::day(60);
        let first_data = Data::new(market(&first, now));
        let repository = seeded(&first, &first_data);
        let scheduler = Scheduler::default();
        let clock = testkit_ports::SteppedClock::new(now);
        let (bus, events) = event_bus();
        let Ok(DraftProposalOutcome::Created { proposal: one, .. }) =
            run(
                DraftProposal::new(&repository, &first_data, &scheduler, &clock, &bus).execute(
                    &first.row().instrument_id,
                    &AccountId::new(4321),
                    proposal_id("instrument-first"),
                ),
            )
        else {
            panic!("첫 종목 초안")
        };
        let second_data = Data::new(market(&second, now));
        let evaluation_bus = EventBusBuilder::default().build();
        submit(&repository, &evaluation_bus, "task-other", &second);
        run(
            EvaluateSignals::new(&repository, &second_data, &evaluation_bus).execute(
                &second.row().instrument_id,
                now,
                BuySignalOccurrenceId::try_new("other-occurrence").expect("발생"),
            ),
        )
        .expect("두 번째 신호");
        let Ok(DraftProposalOutcome::Created { proposal: two, .. }) =
            run(
                DraftProposal::new(&repository, &second_data, &scheduler, &clock, &bus).execute(
                    &second.row().instrument_id,
                    &AccountId::new(4321),
                    proposal_id("instrument-second"),
                ),
            )
        else {
            panic!("다른 종목 초안")
        };
        assert_ne!(one.id(), two.id());
        assert!(
            run(repository.draft(one.id(), &first))
                .expect("첫 조회")
                .is_some()
        );
        assert!(
            run(repository.draft(two.id(), &second))
                .expect("두 번째 조회")
                .is_some()
        );
        assert_eq!(events.read().expect("이벤트").len(), 2);
    }

    #[test]
    fn new_signal_snapshot_cannot_reuse_the_previous_draft() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let scheduler = Scheduler::default();
        let clock = testkit_ports::SteppedClock::new(now);
        let (bus, events) = event_bus();
        let old_id = proposal_id("old-snapshot");
        let Ok(DraftProposalOutcome::Created { .. }) =
            run(
                DraftProposal::new(&repository, &data, &scheduler, &clock, &bus).execute(
                    &source.row().instrument_id,
                    &AccountId::new(4321),
                    old_id.clone(),
                ),
            )
        else {
            panic!("기존 초안")
        };
        let evaluation_bus = EventBusBuilder::default().build();
        submit(&repository, &evaluation_bus, "task-new", &source);
        assert!(
            run(repository.draft(&old_id, &source))
                .expect("오래된 초안")
                .is_none()
        );
        run(
            EvaluateSignals::new(&repository, &data, &evaluation_bus).execute(
                &source.row().instrument_id,
                now,
                BuySignalOccurrenceId::try_new("updated-occurrence").expect("발생"),
            ),
        )
        .expect("재평가");
        let new_id = proposal_id("new-snapshot");
        let Ok(DraftProposalOutcome::Created { proposal, .. }) =
            run(
                DraftProposal::new(&repository, &data, &scheduler, &clock, &bus).execute(
                    &source.row().instrument_id,
                    &AccountId::new(4321),
                    new_id.clone(),
                ),
            )
        else {
            panic!("새 신호의 초안")
        };
        assert_eq!(proposal.id(), &new_id);
        assert!(
            run(repository.draft(&old_id, &source))
                .expect("이전 초안")
                .is_none()
        );
        assert_eq!(events.read().expect("이벤트").len(), 2);
    }

    #[test]
    fn closed_and_unknown_market_never_write_or_discard() {
        let source = fixtures::master();
        let data = Data::new(market(&source, fixtures::day(60)));
        let repository = seeded(&source, &data);
        let before = run(repository.snapshot(&source.row().instrument_id)).expect("신호");
        let scheduler = Scheduler::default();
        let (bus, events) = event_bus();
        let closed = fixtures::at(*fixtures::day(60).utc_seconds().as_i64() + 3601);
        let Ok(DraftProposalOutcome::MarketClosed) = run(DraftProposal::new(
            &repository,
            &data,
            &scheduler,
            &testkit_ports::SteppedClock::new(closed),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            proposal_id("closed"),
        )) else {
            panic!("예상한 결과가 아님")
        };
        let Err(DraftProposalError::MarketUnknown) = run(DraftProposal::new(
            &repository,
            &data,
            &scheduler,
            &testkit_ports::SteppedClock::new(fixtures::day(80)),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            proposal_id("unknown"),
        )) else {
            panic!("예상한 결과가 아님")
        };
        assert_eq!(
            run(repository.snapshot(&source.row().instrument_id)).expect("상태"),
            before
        );
        assert_eq!(repository.draft_attempts(), 0);
        assert!(events.read().expect("이벤트").is_empty());
        assert!(scheduler.calls.read().expect("예약").is_empty());
    }

    #[test]
    fn conflicting_market_calendars_fail_closed_without_changing_signal() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let before = run(repository.snapshot(&source.row().instrument_id)).expect("신호");
        let closed = domain::MarketSession::try_new(
            now.offset_calendar_date(),
            domain::SessionInformation::Kr {
                pre_market: None,
                regular_market: None,
                after_market: None,
            },
        )
        .expect("휴장 세션");
        let conflicting = domain::MarketCalendar::try_new(
            fixtures::session(59, &Market::Kr),
            closed,
            fixtures::session(61, &Market::Kr),
        )
        .expect("달력");
        data.0
            .write()
            .expect("입력")
            .evaluation
            .calendars
            .push(conflicting);
        let scheduler = Scheduler::default();
        let (bus, events) = event_bus();
        let result = run(DraftProposal::new(
            &repository,
            &data,
            &scheduler,
            &testkit_ports::SteppedClock::new(now),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            proposal_id("conflicting-calendars"),
        ));
        let Err(DraftProposalError::MarketUnknown) = result else {
            panic!("불일치한 장 상태는 알 수 없어야 한다")
        };
        assert_eq!(
            run(repository.snapshot(&source.row().instrument_id)).expect("상태"),
            before
        );
        assert_eq!(repository.draft_attempts(), 0);
        assert!(events.read().expect("이벤트").is_empty());
        assert!(scheduler.calls.read().expect("예약").is_empty());
    }

    fn invalid_prices(
        source: &MasterInstrument,
        now: Timestamp,
    ) -> [(Option<domain::PriceObservation>, domain::SignalUnavailable); 4] {
        let old = fixtures::at(now.utc_seconds().as_i64().checked_sub(5).expect("시각"));
        let no_id = domain::PriceObservation::from_quote_parts(
            source.order_instrument().expect("종목"),
            fixtures::price("100"),
            now,
        )
        .expect("시세");
        let mut row = source.row().clone();
        row.instrument_id = fixtures::id("other-id");
        let foreign = MasterInstrument::try_new(row).expect("다른 ID");
        [
            (None, domain::SignalUnavailable::MissingTargetPrice),
            (
                Some(
                    source
                        .price_observation(fixtures::price("100"), fixtures::local(old))
                        .expect("오래된 시세"),
                ),
                domain::SignalUnavailable::StaleTargetPrice,
            ),
            (Some(no_id), domain::SignalUnavailable::InvalidTargetPrice),
            (
                Some(
                    foreign
                        .price_observation(fixtures::price("100"), fixtures::local(now))
                        .expect("다른 ID"),
                ),
                domain::SignalUnavailable::InvalidTargetPrice,
            ),
        ]
    }

    #[test]
    fn missing_stale_unidentified_and_foreign_prices_fail_closed() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let scheduler = Scheduler::default();
        let (bus, events) = event_bus();
        for (price, reason) in invalid_prices(&source, now) {
            data.0.write().expect("입력").evaluation.target_price = price;
            let result = run(DraftProposal::new(
                &repository,
                &data,
                &scheduler,
                &testkit_ports::SteppedClock::new(now),
                &bus,
            )
            .execute(
                &source.row().instrument_id,
                &AccountId::new(4321),
                proposal_id("bad-price"),
            ));
            let Err(DraftProposalError::Observation(actual)) = result else {
                panic!("예상한 결과가 아님")
            };
            assert_eq!(actual, reason);
        }
        assert_eq!(repository.draft_attempts(), 0);
        assert!(events.read().expect("이벤트").is_empty());
        assert!(scheduler.calls.read().expect("예약").is_empty());
        assert!(
            run(repository.snapshot(&source.row().instrument_id))
                .expect("상태")
                .current
                .is_some()
        );
    }

    #[test]
    fn outside_estimate_range_discards_signal_before_scheduling_and_emits_clear() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let snapshot = run(repository.snapshot(&source.row().instrument_id)).expect("상태");
        data.0.write().expect("입력").evaluation.target_price = Some(
            source
                .price_observation(fixtures::price("200"), fixtures::local(now))
                .expect("시세"),
        );
        let scheduler = Scheduler::default();
        let (bus, events) = event_bus();
        let Ok(DraftProposalOutcome::ReestimateScheduled { .. }) = run(DraftProposal::new(
            &repository,
            &data,
            &scheduler,
            &testkit_ports::SteppedClock::new(now),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            proposal_id("outside"),
        )) else {
            panic!("예상한 결과가 아님")
        };
        assert!(
            run(repository.snapshot(&source.row().instrument_id))
                .expect("상태")
                .current
                .is_none()
        );
        assert_eq!(
            scheduler.calls.read().expect("예약").as_slice(),
            &[(
                source.row().instrument_id.clone(),
                snapshot.current.expect("신호").submission
            )]
        );
        assert_eq!(
            events.read().expect("이벤트").as_slice(),
            &[domain::DomainEvent::SignalCleared(
                source.row().instrument_id.clone()
            )]
        );
        assert_eq!(repository.draft_attempts(), 0);
    }

    #[test]
    fn failed_draft_save_emits_no_event_and_keeps_signal() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let before = run(repository.snapshot(&source.row().instrument_id)).expect("상태");
        let error = SystemPortError::new(
            application::SystemPort::Repository,
            application::SystemFailure::InvalidData,
        );
        repository.fail_next_draft(error);
        let scheduler = Scheduler::default();
        let (bus, events) = event_bus();
        let Err(DraftProposalError::Storage(actual)) = run(DraftProposal::new(
            &repository,
            &data,
            &scheduler,
            &testkit_ports::SteppedClock::new(now),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            proposal_id("failure"),
        )) else {
            panic!("예상한 결과가 아님")
        };
        assert_eq!(actual, error);
        assert_eq!(
            run(repository.snapshot(&source.row().instrument_id)).expect("상태"),
            before
        );
        assert!(
            run(repository.draft(&proposal_id("failure"), &source))
                .expect("조회")
                .is_none()
        );
        assert!(events.read().expect("이벤트").is_empty());
    }

    #[test]
    fn clock_advancing_during_input_read_rejects_stale_price() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let initial = market(&source, now);
        let data = Data::new(initial.clone());
        let repository = seeded(&source, &data);
        let clock = testkit_ports::SteppedClock::new(now);
        let slow = AdvancingData {
            inputs: initial,
            clock: &clock,
            to: fixtures::at(*now.utc_seconds().as_i64() + 5),
        };
        let (bus, events) = event_bus();
        let result =
            run(
                DraftProposal::new(&repository, &slow, &Scheduler::default(), &clock, &bus)
                    .execute(
                        &source.row().instrument_id,
                        &AccountId::new(4321),
                        proposal_id("slow-read"),
                    ),
            );
        let Err(DraftProposalError::Observation(domain::SignalUnavailable::StaleTargetPrice)) =
            result
        else {
            panic!("오래된 시세를 거부해야 한다")
        };
        assert_eq!(repository.draft_attempts(), 0);
        assert!(events.read().expect("이벤트").is_empty());
    }

    #[test]
    fn calibration_head_advancing_without_signal_revision_never_saves_stale_draft() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let original = market(&source, now);
        let data = Data::new(original.clone());
        let repository = seeded(&source, &data);
        let before = run(repository.snapshot(&source.row().instrument_id)).expect("상태");
        let reads = repository.snapshot_reads();
        let changed = HeadAdvancingData {
            inputs: original,
            repository: &repository,
            next: RwLock::new(Some(fixtures::head(1))),
        };
        let (bus, events) = event_bus();
        let result = run(DraftProposal::new(
            &repository,
            &changed,
            &Scheduler::default(),
            &testkit_ports::SteppedClock::new(now),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            proposal_id("changed-head"),
        ));
        let Err(DraftProposalError::ConcurrentUpdate) = result else {
            panic!("변경된 원장에는 저장하면 안 된다")
        };
        assert_eq!(repository.snapshot_reads() - reads, 3);
        assert_eq!(
            run(repository.snapshot(&source.row().instrument_id)).expect("상태"),
            before
        );
        assert_eq!(repository.draft_attempts(), 0);
        assert!(
            run(repository.draft(&proposal_id("changed-head"), &source))
                .expect("초안")
                .is_none()
        );
        assert!(events.read().expect("이벤트").is_empty());
    }

    fn sell_fixture(
        source: &MasterInstrument,
        now: Timestamp,
    ) -> (Data, MemorySignalEvaluationRepository) {
        let mut facts = market(source, now);
        let holding = domain::Holding::new(
            source.order_instrument().expect("종목"),
            fixtures::quantity("17"),
            domain::AcquisitionPrice::try_new(fixtures::money("87", Currency::Krw))
                .expect("매입가"),
            domain::HoldingObservation::new(Some(fixtures::price("100")), None, now),
        )
        .expect("보유");
        let raw_portfolio = domain::Portfolio::new(
            vec![holding],
            domain::BuyingPower::new(fixtures::money("10000", Currency::Krw), now),
            domain::BuyingPower::new(fixtures::money("0", Currency::Usd), now),
        )
        .expect("포트");
        facts.evaluation.valuation = Some(raw_portfolio.evaluate(None));
        facts
            .evaluation
            .restoration
            .as_mut()
            .expect("복원")
            .portfolio = Some(raw_portfolio);
        let data = Data::new(facts);
        let repository = MemorySignalEvaluationRepository::new(fixtures::assignments());
        repository.select_account(AccountId::new(4321));
        repository
            .advance_calibration_head(fixtures::head(0))
            .expect("위치");
        let bus = EventBusBuilder::default().build();
        run(SubmitEstimate::new(&repository, &bus).execute(
            &fixtures::run_id(),
            vec![fixtures::input("task-old", "1", source)],
        ))
        .expect("제출");
        let before = run(repository.snapshot(&source.row().instrument_id)).expect("상태");
        repository.save_sources(
            before.submission.expect("과제"),
            application::SignalSourceFacts {
                items: vec![fixtures::item()],
                disclosures: vec![],
                tools: vec![],
            },
        );
        run(EvaluateSignals::new(&repository, &data, &bus).execute(
            &source.row().instrument_id,
            now,
            BuySignalOccurrenceId::try_new("unused").expect("ID"),
        ))
        .expect("매도 평가");
        (data, repository)
    }

    #[test]
    fn sell_signal_stays_without_draft_until_sell_path_is_implemented() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let (data, repository) = sell_fixture(&source, now);
        let signal = run(repository.snapshot(&source.row().instrument_id)).expect("상태");
        let Some(StoredSignal {
            signal: domain::HistoricalSignal::Sell(_),
            ..
        }) = &signal.current
        else {
            panic!("매도 신호가 필요하다")
        };
        let scheduler = Scheduler::default();
        let (draft_bus, events) = event_bus();
        let result = run(DraftProposal::new(
            &repository,
            &data,
            &scheduler,
            &testkit_ports::SteppedClock::new(now),
            &draft_bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            proposal_id("sell"),
        ));
        let Err(DraftProposalError::SellQuantity(
            domain::NoSellDraftQuantity::SellableQuantityUnknown,
        )) = result
        else {
            panic!("매도가능수량 미확인")
        };
        assert_eq!(
            run(repository.snapshot(&source.row().instrument_id)).expect("상태"),
            signal
        );
        assert_eq!(repository.draft_attempts(), 0);
        assert!(events.read().expect("이벤트").is_empty());
    }

    #[test]
    fn sell_reversal_does_not_return_a_previous_buy_draft() {
        use domain::NoSellDraftQuantity::SellableQuantityUnknown;
        let (source, now) = (fixtures::master(), fixtures::day(60));
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let scheduler = Scheduler::default();
        let clock = testkit_ports::SteppedClock::new(now);
        let (bus, events) = event_bus();
        let old_id = proposal_id("before-sell");
        let Ok(DraftProposalOutcome::Created { .. }) =
            run(
                DraftProposal::new(&repository, &data, &scheduler, &clock, &bus).execute(
                    &source.row().instrument_id,
                    &AccountId::new(4321),
                    old_id.clone(),
                ),
            )
        else {
            panic!("기존 매수 초안")
        };
        let (sell_data, _) = sell_fixture(&source, now);
        *data.0.write().expect("입력") = sell_data.0.read().expect("매도 입력").clone();
        let evaluation_bus = EventBusBuilder::default().build();
        run(SubmitEstimate::new(&repository, &evaluation_bus).execute(
            &fixtures::run_id(),
            vec![fixtures::input("task-new", "1", &source)],
        ))
        .expect("제출");
        let submitted = run(repository.snapshot(&source.row().instrument_id)).expect("신호");
        repository.save_sources(
            submitted.submission.expect("과제"),
            application::SignalSourceFacts {
                items: vec![fixtures::item()],
                disclosures: vec![],
                tools: vec![],
            },
        );
        run(
            EvaluateSignals::new(&repository, &data, &evaluation_bus).execute(
                &source.row().instrument_id,
                now,
                BuySignalOccurrenceId::try_new("sell-reversal").expect("발생"),
            ),
        )
        .expect("매도 평가");
        let result = run(
            DraftProposal::new(&repository, &data, &scheduler, &clock, &bus).execute(
                &source.row().instrument_id,
                &AccountId::new(4321),
                proposal_id("after-sell"),
            ),
        );
        let Err(DraftProposalError::SellQuantity(SellableQuantityUnknown)) = result else {
            panic!("매도가능수량 미확인")
        };
        assert!(
            run(repository.draft(&old_id, &source))
                .expect("이전 초안")
                .is_none()
        );
        assert_eq!(events.read().expect("이벤트").len(), 1);
    }

    #[test]
    fn conflicts_reread_entire_snapshot_and_stop_after_three_attempts() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let before_failure = repository.snapshot_reads();
        repository.conflict_next_drafts(2);
        let scheduler = Scheduler::default();
        let (bus, events) = event_bus();
        let Ok(DraftProposalOutcome::Created { .. }) = run(DraftProposal::new(
            &repository,
            &data,
            &scheduler,
            &testkit_ports::SteppedClock::new(now),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            proposal_id("retry-ok"),
        )) else {
            panic!("예상한 결과가 아님")
        };
        assert_eq!(repository.snapshot_reads() - before_failure, 3);
        assert_eq!(repository.draft_attempts(), 3);
        assert_eq!(
            events.read().expect("이벤트").as_slice(),
            &[domain::DomainEvent::ProposalCreated(proposal_id(
                "retry-ok"
            ))]
        );
        let conflicting_repository = seeded(&source, &data);
        conflicting_repository.conflict_next_drafts(3);
        let before = conflicting_repository.snapshot_reads();
        let Err(DraftProposalError::ConcurrentUpdate) = run(DraftProposal::new(
            &conflicting_repository,
            &data,
            &scheduler,
            &testkit_ports::SteppedClock::new(now),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            proposal_id("retry-stop"),
        )) else {
            panic!("예상한 결과가 아님")
        };
        assert_eq!(conflicting_repository.snapshot_reads() - before, 3);
        assert!(
            run(conflicting_repository.draft(&proposal_id("retry-stop"), &source))
                .expect("조회")
                .is_none()
        );
        assert_eq!(events.read().expect("이벤트").len(), 1);
    }

    #[test]
    fn changed_master_identity_does_not_turn_old_signal_into_draft() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let mut row = source.row().clone();
        row.symbol = domain::Symbol::try_new("000660").expect("새 코드");
        data.0.write().expect("입력").master = MasterInstrument::try_new(row).expect("새 마스터");
        let (bus, events) = event_bus();
        let Err(DraftProposalError::InstrumentMismatch) = run(DraftProposal::new(
            &repository,
            &data,
            &Scheduler::default(),
            &testkit_ports::SteppedClock::new(now),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            proposal_id("changed"),
        )) else {
            panic!("예상한 결과가 아님")
        };
        assert_eq!(repository.draft_attempts(), 0);
        assert!(
            run(repository.snapshot(&source.row().instrument_id))
                .expect("상태")
                .current
                .is_some()
        );
        assert!(events.read().expect("이벤트").is_empty());
    }

    fn identity_repository(
        old: &MasterInstrument,
        changed: &MasterInstrument,
    ) -> MemorySignalEvaluationRepository {
        let old_data = Data::new(market(old, fixtures::day(60)));
        let assignments = domain::EstimateAssignments::default()
            .issue(
                fixtures::task_id("task-old"),
                fixtures::run_id(),
                fixtures::eligible_for_master("102", old),
            )
            .expect("발급")
            .issue(
                fixtures::task_id("task-new"),
                fixtures::run_id(),
                fixtures::eligible_for_master("102", changed),
            )
            .expect("발급");
        let repository = MemorySignalEvaluationRepository::new(assignments);
        repository.select_account(AccountId::new(4321));
        repository
            .advance_calibration_head(fixtures::head(0))
            .expect("위치");
        let bus = EventBusBuilder::default().build();
        submit(&repository, &bus, "task-old", old);
        run(EvaluateSignals::new(&repository, &old_data, &bus).execute(
            &old.row().instrument_id,
            fixtures::day(60),
            BuySignalOccurrenceId::try_new("old-occurrence").expect("ID"),
        ))
        .expect("기존 신호");
        submit(&repository, &bus, "task-new", changed);
        repository
    }

    #[test]
    fn failed_a13_identity_transition_leaves_old_signal_unusable_for_drafting() {
        let old = fixtures::master();
        let now = fixtures::day(60);
        let mut row = old.row().clone();
        row.symbol = domain::Symbol::try_new("000660").expect("새 코드");
        let changed = MasterInstrument::try_new(row).expect("새 마스터");
        let repository = identity_repository(&old, &changed);
        let old_signal = run(repository.snapshot(&old.row().instrument_id))
            .expect("스냅숏")
            .current;
        let bus = EventBusBuilder::default().build();
        let changed_data = Data::new(market(&changed, now));
        let Err(application::EvaluateSignalError::Transition(
            domain::SignalTransitionError::InstrumentMismatch,
        )) = run(
            EvaluateSignals::new(&repository, &changed_data, &bus).execute(
                &old.row().instrument_id,
                now,
                BuySignalOccurrenceId::try_new("new-occurrence").expect("ID"),
            ),
        )
        else {
            panic!("예상한 결과가 아님")
        };
        assert_eq!(
            run(repository.snapshot(&old.row().instrument_id))
                .expect("스냅숏")
                .current,
            old_signal
        );
        let (draft_bus, events) = event_bus();
        let Err(DraftProposalError::SignalChanged) = run(DraftProposal::new(
            &repository,
            &changed_data,
            &Scheduler::default(),
            &testkit_ports::SteppedClock::new(now),
            &draft_bus,
        )
        .execute(
            &old.row().instrument_id,
            &AccountId::new(4321),
            proposal_id("stale-after-a13"),
        )) else {
            panic!("예상한 결과가 아님")
        };
        assert_eq!(repository.draft_attempts(), 0);
        assert!(events.read().expect("이벤트").is_empty());
    }

    #[test]
    fn closed_market_takes_precedence_over_buy_restriction() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let before = run(repository.snapshot(&source.row().instrument_id)).expect("신호");
        let mut row = source.row().clone();
        row.korean_detail.as_mut().expect("국내").liquidation =
            domain::LiquidationTrading::Liquidation;
        data.0.write().expect("입력").master = MasterInstrument::try_new(row).expect("마스터");
        let closed = fixtures::at(*now.utc_seconds().as_i64() + 3601);
        let scheduler = Scheduler::default();
        let (bus, events) = event_bus();
        let result = run(DraftProposal::new(
            &repository,
            &data,
            &scheduler,
            &testkit_ports::SteppedClock::new(closed),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            proposal_id("closed-liquidation"),
        ));
        let Ok(DraftProposalOutcome::MarketClosed) = result else {
            panic!("닫힌 장이어야 한다")
        };
        assert_eq!(
            run(repository.snapshot(&source.row().instrument_id)).expect("상태"),
            before
        );
        assert_eq!(repository.draft_attempts(), 0);
        assert!(events.read().expect("이벤트").is_empty());
        assert!(scheduler.calls.read().expect("예약").is_empty());
    }

    #[test]
    fn unevaluated_new_submission_is_distinguished_from_write_conflict() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let bus = EventBusBuilder::default().build();
        submit(&repository, &bus, "task-new", &source);
        let before = run(repository.snapshot(&source.row().instrument_id)).expect("신호");
        let reads = repository.snapshot_reads();
        let (draft_bus, events) = event_bus();
        let result = run(DraftProposal::new(
            &repository,
            &data,
            &Scheduler::default(),
            &testkit_ports::SteppedClock::new(now),
            &draft_bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            proposal_id("unevaluated"),
        ));
        let Err(DraftProposalError::SignalChanged) = result else {
            panic!("이전 신호와 새 제출의 불일치여야 한다")
        };
        assert_eq!(repository.snapshot_reads() - reads, 3);
        assert_eq!(
            run(repository.snapshot(&source.row().instrument_id)).expect("상태"),
            before
        );
        assert_eq!(repository.draft_attempts(), 0);
        assert!(events.read().expect("이벤트").is_empty());
    }

    #[test]
    fn stale_snapshot_cannot_commit_even_if_a_valid_draft_exists() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let stale = run(repository.snapshot(&source.row().instrument_id)).expect("상태");
        let bus = EventBusBuilder::default().build();
        let result = run(DraftProposal::new(
            &repository,
            &data,
            &Scheduler::default(),
            &testkit_ports::SteppedClock::new(now),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            proposal_id("stale-copy"),
        ))
        .expect("초안");
        let DraftProposalOutcome::Created { proposal, .. } = result else {
            panic!("초안")
        };
        run(application::SignalInvalidationRepository::invalidate(
            &repository,
            &source.row().instrument_id,
            &stale,
        ))
        .expect("비활성화");
        let observation = current_observation(&data);
        let evidence = draft_evidence(&source, &proposal);
        let account = AccountId::new(4321);
        let check = application::DraftCheck {
            account: &account,
            at: now,
            observation: &observation,
            master: &source,
        };
        let candidate = application::DraftStoreCandidate {
            proposal: &proposal,
            evidence: &evidence,
        };
        assert_eq!(
            run(repository.store_current_draft(
                &source.row().instrument_id,
                &stale,
                candidate,
                check,
            )),
            Ok(application::ConditionalDraftOutcome::Conflict)
        );
        assert_eq!(
            run(repository.current_draft(&source.row().instrument_id, &stale, check)),
            Ok(application::CurrentDraftOutcome::Conflict)
        );
        assert!(
            run(repository.snapshot(&source.row().instrument_id))
                .expect("상태")
                .current
                .is_none()
        );
    }

    #[test]
    fn current_draft_rejects_same_symbol_with_a_different_internal_id() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let snapshot = run(repository.snapshot(&source.row().instrument_id)).expect("상태");
        let mut row = source.row().clone();
        row.instrument_id = fixtures::id("different-internal-id");
        let other = MasterInstrument::try_new(row).expect("다른 내부 ID");
        let observation = other
            .price_observation(fixtures::price("100"), fixtures::local(now))
            .expect("관측");
        let result = run(repository.current_draft(
            &source.row().instrument_id,
            &snapshot,
            application::DraftCheck {
                account: &AccountId::new(4321),
                at: now,
                observation: &observation,
                master: &source,
            },
        ));
        assert_eq!(
            result,
            Ok(application::CurrentDraftOutcome::Invalid(
                domain::ProposalExecutionError::ObservationInvalid,
            ))
        );
        assert_eq!(repository.draft_attempts(), 0);
    }

    #[test]
    fn earlier_clock_never_replaces_a_future_draft() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let later = fixtures::at(*now.utc_seconds().as_i64() + 1);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        *data.0.write().expect("입력") = market(&source, later);
        let scheduler = Scheduler::default();
        let (bus, events) = event_bus();
        let harness = DraftHarness {
            repository: &repository,
            data: &data,
            scheduler: &scheduler,
            bus: &bus,
        };
        let id = proposal_id("future-draft");
        let Ok(DraftProposalOutcome::Created { .. }) =
            harness.execute(&source.row().instrument_id, later, id.clone())
        else {
            panic!("초안")
        };
        let snapshot = run(repository.snapshot(&source.row().instrument_id)).expect("상태");
        let observation = source
            .price_observation(fixtures::price("100"), fixtures::local(now))
            .expect("이전 관측");
        let result = run(repository.current_draft(
            &source.row().instrument_id,
            &snapshot,
            application::DraftCheck {
                account: &AccountId::new(4321),
                at: now,
                observation: &observation,
                master: &source,
            },
        ));
        assert_eq!(
            result,
            Ok(application::CurrentDraftOutcome::Invalid(
                domain::ProposalExecutionError::ClockRollback,
            ))
        );
        assert!(run(repository.draft(&id, &source)).expect("보존").is_some());
        assert_eq!(events.read().expect("이벤트").len(), 1);
    }

    #[test]
    fn scheduler_failure_is_returned_after_the_discard_without_creating_a_proposal() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        data.0.write().expect("입력").evaluation.target_price = Some(
            source
                .price_observation(fixtures::price("200"), fixtures::local(now))
                .expect("시세"),
        );
        let error = SystemPortError::new(
            application::SystemPort::Repository,
            application::SystemFailure::InvalidData,
        );
        let scheduler = Scheduler {
            error: Some(error),
            ..Scheduler::default()
        };
        let (bus, events) = event_bus();
        let Err(DraftProposalError::Schedule { error: actual, .. }) = run(DraftProposal::new(
            &repository,
            &data,
            &scheduler,
            &testkit_ports::SteppedClock::new(now),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            proposal_id("schedule-error"),
        )) else {
            panic!("예상한 결과가 아님")
        };
        assert_eq!(actual, error);
        assert!(
            run(repository.snapshot(&source.row().instrument_id))
                .expect("상태")
                .current
                .is_none()
        );
        assert_eq!(scheduler.calls.read().expect("예약").len(), 1);
        assert_eq!(
            events.read().expect("이벤트").as_slice(),
            &[domain::DomainEvent::SignalCleared(
                source.row().instrument_id.clone()
            )]
        );
        assert_eq!(repository.draft_attempts(), 0);
    }

    fn later_market(
        source: &MasterInstrument,
        later: Timestamp,
    ) -> (DraftProposalInputs, domain::PriceObservation) {
        let mut fresh = market(source, later);
        let observation = source
            .price_observation(fixtures::price("99.99"), fixtures::local(later))
            .expect("새 시세");
        fresh.evaluation.target_price = Some(observation.clone());
        fresh.book = Orderbook::try_new(OrderbookInput {
            instrument: source.quote_instrument().expect("종목"),
            currency: Currency::Krw,
            asks: vec![OrderbookLevelInput {
                price: fixtures::price("99"),
                volume: fixtures::quantity("23"),
            }],
            bids: vec![OrderbookLevelInput {
                price: fixtures::price("98"),
                volume: fixtures::quantity("17"),
            }],
            timestamp: Some(later),
            collected_at: later,
        })
        .expect("새 호가");
        (fresh, observation)
    }

    fn market_at_price(
        source: &MasterInstrument,
        now: Timestamp,
        ask: &str,
        bid: &str,
    ) -> DraftProposalInputs {
        let mut result = market(source, now);
        let raw_portfolio = domain::Portfolio::new(
            vec![],
            domain::BuyingPower::new(fixtures::money("100000", Currency::Krw), now),
            domain::BuyingPower::new(fixtures::money("0", Currency::Usd), now),
        )
        .expect("포트");
        result.evaluation.valuation = Some(raw_portfolio.evaluate(None));
        result
            .evaluation
            .restoration
            .as_mut()
            .expect("복원")
            .portfolio = Some(raw_portfolio);
        result.evaluation.target_price = Some(
            source
                .price_observation(fixtures::price(ask), fixtures::local(now))
                .expect("시세"),
        );
        result.book = Orderbook::try_new(OrderbookInput {
            instrument: source.quote_instrument().expect("종목"),
            currency: Currency::Krw,
            asks: vec![OrderbookLevelInput {
                price: fixtures::price(ask),
                volume: fixtures::quantity("23"),
            }],
            bids: vec![OrderbookLevelInput {
                price: fixtures::price(bid),
                volume: fixtures::quantity("17"),
            }],
            timestamp: Some(now),
            collected_at: now,
        })
        .expect("호가");
        result
    }

    #[test]
    fn price_expired_draft_is_replaced_and_cannot_reappear() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market_at_price(&source, now, "102", "101"));
        let repository = seeded(&source, &data);
        let scheduler = Scheduler::default();
        let (bus, events) = event_bus();
        let old_id = proposal_id("price-old");
        let first = run(DraftProposal::new(
            &repository,
            &data,
            &scheduler,
            &testkit_ports::SteppedClock::new(now),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            old_id.clone(),
        ));
        let Ok(DraftProposalOutcome::Created { proposal: old, .. }) = first else {
            panic!("기존 초안")
        };
        let later = fixtures::at(*now.utc_seconds().as_i64() + 1);
        let fresh = market_at_price(&source, later, "98", "97");
        let observation = fresh.evaluation.target_price.clone().expect("시세");
        assert_eq!(
            old.report(later, &observation)
                .result(ValidationCheck::PriceRange),
            CheckResult::Failed
        );
        *data.0.write().expect("입력") = fresh;
        let new_id = proposal_id("price-new");
        let Ok(DraftProposalOutcome::Created { proposal: new, .. }) = run(DraftProposal::new(
            &repository,
            &data,
            &scheduler,
            &testkit_ports::SteppedClock::new(later),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            new_id.clone(),
        )) else {
            panic!("새 초안")
        };
        assert_eq!(new.id(), &new_id);
        assert!(
            run(repository.draft(&old_id, &source))
                .expect("이전 초안")
                .is_none()
        );
        assert_eq!(events.read().expect("이벤트").len(), 2);
    }

    #[test]
    fn price_expiry_survives_failed_replacement_and_price_reversal() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market_at_price(&source, now, "102", "101"));
        let repository = seeded(&source, &data);
        let scheduler = Scheduler::default();
        let (bus, events) = event_bus();
        let harness = DraftHarness {
            repository: &repository,
            data: &data,
            scheduler: &scheduler,
            bus: &bus,
        };
        let old_id = proposal_id("expired-before-failure");
        let Ok(DraftProposalOutcome::Created { .. }) =
            harness.execute(&source.row().instrument_id, now, old_id.clone())
        else {
            panic!("첫 초안")
        };
        let moved = fixtures::at(*now.utc_seconds().as_i64() + 1);
        *data.0.write().expect("입력") = market_at_price(&source, moved, "98", "97");
        let error = SystemPortError::new(
            application::SystemPort::Repository,
            application::SystemFailure::InvalidData,
        );
        repository.fail_next_draft(error);
        let Err(DraftProposalError::Storage(actual)) = harness.execute(
            &source.row().instrument_id,
            moved,
            proposal_id("failed-replacement"),
        ) else {
            panic!("저장 실패")
        };
        assert_eq!(actual, error);
        assert!(
            run(repository.draft(&old_id, &source))
                .expect("만료 초안")
                .is_none()
        );
        let reverted = fixtures::at(*now.utc_seconds().as_i64() + 2);
        *data.0.write().expect("입력") = market_at_price(&source, reverted, "102", "101");
        let Ok(DraftProposalOutcome::Created { proposal, .. }) = harness.execute(
            &source.row().instrument_id,
            reverted,
            proposal_id("after-reversal"),
        ) else {
            panic!("되돌아온 가격의 새 초안")
        };
        assert_eq!(proposal.id(), &proposal_id("after-reversal"));
        assert_eq!(events.read().expect("이벤트").len(), 2);
    }

    #[test]
    fn expired_draft_keeps_signal_and_rebuilds_with_new_observation() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let scheduler = Scheduler::default();
        let (bus, events) = event_bus();
        let first = run(DraftProposal::new(
            &repository,
            &data,
            &scheduler,
            &testkit_ports::SteppedClock::new(now),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            proposal_id("old"),
        ))
        .expect("초안");
        let DraftProposalOutcome::Created { proposal: old, .. } = first else {
            panic!("초안")
        };
        let later = fixtures::at(*now.utc_seconds().as_i64() + 601);
        let (fresh, observation) = later_market(&source, later);
        *data.0.write().expect("입력") = fresh;
        let second = run(DraftProposal::new(
            &repository,
            &data,
            &scheduler,
            &testkit_ports::SteppedClock::new(later),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            proposal_id("new"),
        ))
        .expect("새 초안");
        let DraftProposalOutcome::Created { proposal: new, .. } = second else {
            panic!("초안")
        };
        assert_eq!(
            old.report(later, &observation)
                .result(ValidationCheck::Expiry),
            CheckResult::Failed
        );
        assert_eq!(
            new.report(later, &observation)
                .result(ValidationCheck::Expiry),
            CheckResult::Passed
        );
        assert_ne!(old.price_range(), new.price_range());
        assert_eq!(new.created_at(), later);
        let current = run(repository.snapshot(&source.row().instrument_id))
            .expect("상태")
            .current;
        assert!(current.is_some());
        assert!(scheduler.calls.read().expect("예약").is_empty());
        assert_eq!(events.read().expect("이벤트").len(), 2);
    }

    #[test]
    fn exact_expiry_allows_one_new_draft_with_latest_price() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let scheduler = Scheduler::default();
        let (bus, events) = event_bus();
        let harness = DraftHarness {
            repository: &repository,
            data: &data,
            scheduler: &scheduler,
            bus: &bus,
        };
        let first_id = proposal_id("boundary-old");
        let Ok(DraftProposalOutcome::Created { proposal: old, .. }) =
            harness.execute(&source.row().instrument_id, now, first_id.clone())
        else {
            panic!("첫 초안")
        };
        let before = fixtures::at(*now.utc_seconds().as_i64() + 599);
        let (before_input, _) = later_market(&source, before);
        *data.0.write().expect("입력") = before_input;
        let Ok(DraftProposalOutcome::Existing {
            proposal_id: existing_id,
        }) = harness.execute(
            &source.row().instrument_id,
            before,
            proposal_id("boundary-before"),
        )
        else {
            panic!("만료 전 기존 초안")
        };
        assert_eq!(existing_id, first_id);
        let expiry = old.expires_at();
        let (expiry_input, observation) = later_market(&source, expiry);
        *data.0.write().expect("입력") = expiry_input;
        let Ok(DraftProposalOutcome::Created { proposal: new, .. }) = harness.execute(
            &source.row().instrument_id,
            expiry,
            proposal_id("boundary-new"),
        ) else {
            panic!("만료 직후 새 초안")
        };
        assert_eq!(new.created_at(), expiry);
        assert_eq!(
            old.report(expiry, &observation)
                .result(ValidationCheck::Expiry),
            CheckResult::Failed
        );
        assert_eq!(
            new.report(expiry, &observation)
                .result(ValidationCheck::Expiry),
            CheckResult::Passed
        );
        assert_ne!(old.price_range(), new.price_range());
        assert_eq!(events.read().expect("이벤트").len(), 2);
    }

    #[test]
    fn store_current_draft_rejects_opposite_side_for_signal() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let buy_data = Data::new(market(&source, now));
        let buy_draft = independent_draft(&source, &buy_data, now, proposal_id("buy-for-sell"));
        let (sell_data, sell_repository) = sell_fixture(&source, now);
        let sell_snapshot =
            run(sell_repository.snapshot(&source.row().instrument_id)).expect("매도");
        let observation = current_observation(&sell_data);
        let error = SystemPortError::new(
            application::SystemPort::Repository,
            application::SystemFailure::InvalidData,
        );
        let buy_evidence = draft_evidence(&source, &buy_draft);
        assert_eq!(
            run(sell_repository.store_current_draft(
                &source.row().instrument_id,
                &sell_snapshot,
                application::DraftStoreCandidate {
                    proposal: &buy_draft,
                    evidence: &buy_evidence,
                },
                application::DraftCheck {
                    account: &AccountId::new(4321),
                    at: now,
                    observation: &observation,
                    master: &source,
                },
            )),
            Err(error)
        );
        assert!(
            run(sell_repository.draft(buy_draft.id(), &source))
                .expect("조회")
                .is_none()
        );
    }

    #[test]
    fn store_current_draft_rejects_mismatched_account() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let draft = independent_draft(&source, &data, now, proposal_id("wrong-account"));
        let evidence = draft_evidence(&source, &draft);
        let repository = seeded(&source, &data);
        let snapshot = run(repository.snapshot(&source.row().instrument_id)).expect("상태");
        let observation = current_observation(&data);
        let error = SystemPortError::new(
            application::SystemPort::Repository,
            application::SystemFailure::InvalidData,
        );
        assert_eq!(
            run(repository.store_current_draft(
                &source.row().instrument_id,
                &snapshot,
                application::DraftStoreCandidate {
                    proposal: &draft,
                    evidence: &evidence,
                },
                application::DraftCheck {
                    account: &AccountId::new(8765),
                    at: now,
                    observation: &observation,
                    master: &source,
                },
            )),
            Err(error)
        );
        assert!(
            run(repository.draft(draft.id(), &source))
                .expect("조회")
                .is_none()
        );
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum PreemptAt {
        Read,
        Store,
    }
    struct WinnerDraft {
        instrument: InstrumentId,
        master: MasterInstrument,
        snapshot: application::SignalSnapshot,
        proposal: domain::Proposal<domain::Draft>,
        evidence: domain::DraftRestoreEvidence,
        observation: domain::PriceObservation,
        at: Timestamp,
    }
    struct PreemptingRepository<'a> {
        inner: &'a MemorySignalEvaluationRepository,
        clock: &'a testkit_ports::SteppedClock,
        winner: RwLock<Option<WinnerDraft>>,
        preempt_at: PreemptAt,
        advance_to: Option<Timestamp>,
    }
    impl PreemptingRepository<'_> {
        async fn apply_pending(&self, pending: Option<WinnerDraft>) -> Result<(), SystemPortError> {
            let Some(item) = pending else {
                return Ok(());
            };
            let intent = item.proposal.intent();
            let check = application::DraftCheck {
                account: intent.account_id(),
                at: item.at,
                observation: &item.observation,
                master: &item.master,
            };
            let stored = self
                .inner
                .store_current_draft(
                    &item.instrument,
                    &item.snapshot,
                    application::DraftStoreCandidate {
                        proposal: &item.proposal,
                        evidence: &item.evidence,
                    },
                    check,
                )
                .await?;
            assert_eq!(stored, application::ConditionalDraftOutcome::Stored);
            if let Some(target) = self.advance_to {
                self.clock.advance_to(target).expect("시계 전진");
            }
            Ok(())
        }
        fn take_for(&self, stage: PreemptAt) -> Option<WinnerDraft> {
            if self.preempt_at == stage {
                self.winner.write().expect("선점").take()
            } else {
                None
            }
        }
    }
    impl SignalRepository for PreemptingRepository<'_> {
        fn snapshot(
            &self,
            instrument: &InstrumentId,
        ) -> impl Future<Output = Result<application::SignalSnapshot, SystemPortError>> + Send
        {
            self.inner.snapshot(instrument)
        }
        fn commit(
            &self,
            instrument: &InstrumentId,
            expected: &application::SignalSnapshot,
            mutation: &application::SignalMutation,
        ) -> impl Future<Output = Result<application::SignalCommitOutcome, SystemPortError>> + Send
        {
            self.inner.commit(instrument, expected, mutation)
        }
        fn occurrences(
            &self,
            instrument: &InstrumentId,
            identity: &domain::ResolvedOrderInstrument,
        ) -> impl Future<Output = Result<Vec<domain::HistoricalSignalOccurrence>, SystemPortError>> + Send
        {
            self.inner.occurrences(instrument, identity)
        }
        fn sources(
            &self,
            task: &IssuedEstimateTaskId,
        ) -> impl Future<Output = Result<application::SignalSourceFacts, SystemPortError>> + Send
        {
            self.inner.sources(task)
        }
        fn current(
            &self,
            instrument: &InstrumentId,
        ) -> impl Future<Output = Result<Vec<domain::HistoricalSignal>, SystemPortError>> + Send
        {
            self.inner.current(instrument)
        }
    }
    impl application::EstimateSubmissionRepository for PreemptingRepository<'_> {
        fn submission_records(
            &self,
            instrument: &InstrumentId,
        ) -> impl Future<
            Output = Result<
                Vec<
                    domain::EstimateSubmissionRecord<
                        application::AiRunId,
                        application::ReasoningEffort,
                    >,
                >,
                SystemPortError,
            >,
        > + Send {
            self.inner.submission_records(instrument)
        }
        fn assignments(
            &self,
        ) -> impl Future<
            Output = Result<domain::EstimateAssignments<application::AiRunId>, SystemPortError>,
        > + Send {
            self.inner.assignments()
        }
        fn commit_submission(
            &self,
            previous: &domain::EstimateAssignments<application::AiRunId>,
            next: &domain::EstimateAssignments<application::AiRunId>,
            records: &[domain::EstimateSubmissionRecord<
                application::AiRunId,
                application::ReasoningEffort,
            >],
        ) -> impl Future<Output = Result<application::EstimateCommitOutcome, SystemPortError>> + Send
        {
            self.inner.commit_submission(previous, next, records)
        }
    }
    impl ProposalRepository for PreemptingRepository<'_> {
        fn store_draft(
            &self,
            proposal: &domain::Proposal<domain::Draft>,
            evidence: &domain::DraftRestoreEvidence,
            master: &MasterInstrument,
        ) -> impl Future<Output = Result<application::WriteCompleted, SystemPortError>> + Send
        {
            self.inner.store_draft(proposal, evidence, master)
        }
        fn draft(
            &self,
            proposal: &ProposalId,
            master: &MasterInstrument,
        ) -> impl Future<Output = Result<Option<domain::Proposal<domain::Draft>>, SystemPortError>> + Send
        {
            self.inner.draft(proposal, master)
        }
        fn current_draft(
            &self,
            instrument: &InstrumentId,
            expected: &application::SignalSnapshot,
            check: application::DraftCheck<'_>,
        ) -> impl Future<Output = Result<application::CurrentDraftOutcome, SystemPortError>> + Send
        {
            let pending = self.take_for(PreemptAt::Read);
            async move {
                self.apply_pending(pending).await?;
                self.inner.current_draft(instrument, expected, check).await
            }
        }
        fn store_current_draft(
            &self,
            instrument: &InstrumentId,
            expected: &application::SignalSnapshot,
            candidate: application::DraftStoreCandidate<'_>,
            check: application::DraftCheck<'_>,
        ) -> impl Future<Output = Result<application::ConditionalDraftOutcome, SystemPortError>> + Send
        {
            let pending = self.take_for(PreemptAt::Store);
            async move {
                self.apply_pending(pending).await?;
                self.inner
                    .store_current_draft(instrument, expected, candidate, check)
                    .await
            }
        }
    }

    fn draft_at_later_time(
        source: &MasterInstrument,
        seed_data: &Data,
        later_data: &Data,
        later: Timestamp,
        id: ProposalId,
    ) -> domain::Proposal<domain::Draft> {
        let repository = seeded(source, seed_data);
        let bus = EventBusBuilder::default().build();
        let Ok(DraftProposalOutcome::Created { proposal, .. }) = run(DraftProposal::new(
            &repository,
            later_data,
            &Scheduler::default(),
            &testkit_ports::SteppedClock::new(later),
            &bus,
        )
        .execute(&source.row().instrument_id, &AccountId::new(4321), id)) else {
            panic!("선점 초안")
        };
        *proposal
    }

    fn winner_draft(
        source: &MasterInstrument,
        seed_data: &Data,
        winner_at: Timestamp,
        winner_id: ProposalId,
        snapshot: application::SignalSnapshot,
    ) -> WinnerDraft {
        let winner_data = Data::new(market(source, winner_at));
        let proposal = draft_at_later_time(source, seed_data, &winner_data, winner_at, winner_id);
        let evidence = draft_evidence(source, &proposal);
        WinnerDraft {
            instrument: source.row().instrument_id.clone(),
            master: source.clone(),
            snapshot,
            proposal,
            evidence,
            observation: current_observation(&winner_data),
            at: winner_at,
        }
    }

    fn preempting<'a>(
        inner: &'a MemorySignalEvaluationRepository,
        clock: &'a testkit_ports::SteppedClock,
        winner: WinnerDraft,
        preempt_at: PreemptAt,
        advance_to: Option<Timestamp>,
    ) -> PreemptingRepository<'a> {
        PreemptingRepository {
            inner,
            clock,
            winner: RwLock::new(Some(winner)),
            preempt_at,
            advance_to,
        }
    }

    #[test]
    fn concurrent_monotonic_clock_race_returns_existing_and_rollback_fails_closed() {
        let source = fixtures::master();
        let id = &source.row().instrument_id;
        let now = fixtures::day(60);
        let winner_at = fixtures::at(now.utc_seconds().as_i64().checked_add(1).expect("시각"));
        let retry_at = fixtures::at(now.utc_seconds().as_i64().checked_add(2).expect("시각"));
        let data = Data::new(market(&source, now));
        let winner_id = proposal_id("monotonic-winner");
        let repository = seeded(&source, &data);
        let snapshot = run(repository.snapshot(id)).expect("스냅숏");
        let clock = testkit_ports::SteppedClock::new(now);
        let winner = winner_draft(&source, &data, winner_at, winner_id.clone(), snapshot);
        let racing = preempting(
            &repository,
            &clock,
            winner,
            PreemptAt::Store,
            Some(retry_at),
        );
        let (bus, events) = event_bus();
        let scheduler = Scheduler::default();
        let loser = proposal_id("monotonic-loser");
        let outcome = run(
            DraftProposal::new(&racing, &data, &scheduler, &clock, &bus).execute(
                id,
                &AccountId::new(4321),
                loser.clone(),
            ),
        )
        .expect("재시도 뒤 기존 초안");
        let DraftProposalOutcome::Existing { proposal_id: seen } = outcome else {
            panic!("선점된 기존 초안 ID가 필요하다")
        };
        assert_eq!(seen, winner_id);
        assert!(events.read().expect("이벤트").is_empty());
        assert!(
            run(repository.draft(&loser, &source))
                .expect("조회")
                .is_none()
        );
        let reads_before = repository.snapshot_reads();
        let harness = DraftHarness {
            repository: &repository,
            data: &data,
            scheduler: &scheduler,
            bus: &bus,
        };
        let rollback = harness.execute(id, now, proposal_id("rollback-loser"));
        assert_eq!(
            rollback.expect_err("시계 역행 거부"),
            DraftProposalError::DraftStatus(domain::ProposalExecutionError::ClockRollback)
        );
        assert_eq!(
            repository.snapshot_reads().checked_sub(reads_before),
            Some(3)
        );
        assert!(
            run(repository.draft(&winner_id, &source))
                .expect("보존")
                .is_some()
        );
    }

    #[test]
    fn read_path_monotonic_clock_race_retries_to_existing() {
        let source = fixtures::master();
        let id = &source.row().instrument_id;
        let now = fixtures::day(60);
        let winner_at = fixtures::at(now.utc_seconds().as_i64().checked_add(1).expect("시각"));
        let retry_at = fixtures::at(now.utc_seconds().as_i64().checked_add(2).expect("시각"));
        let data = Data::new(market(&source, now));
        let winner_id = proposal_id("read-race-winner");
        let winner_data = Data::new(market(&source, winner_at));
        let winner =
            draft_at_later_time(&source, &data, &winner_data, winner_at, winner_id.clone());
        let winner_evidence = draft_evidence(&source, &winner);
        let repository = seeded(&source, &data);
        let snapshot = run(repository.snapshot(id)).expect("스냅숏");
        let reads_before = repository.snapshot_reads();
        let clock = testkit_ports::SteppedClock::new(now);
        let racing = PreemptingRepository {
            inner: &repository,
            clock: &clock,
            winner: RwLock::new(Some(WinnerDraft {
                instrument: id.clone(),
                master: source.clone(),
                snapshot,
                proposal: winner,
                evidence: winner_evidence,
                observation: current_observation(&winner_data),
                at: winner_at,
            })),
            preempt_at: PreemptAt::Read,
            advance_to: Some(retry_at),
        };
        let (bus, events) = event_bus();
        let loser = proposal_id("read-race-loser");
        let Ok(DraftProposalOutcome::Existing { proposal_id: seen }) = run(DraftProposal::new(
            &racing,
            &data,
            &Scheduler::default(),
            &clock,
            &bus,
        )
        .execute(id, &AccountId::new(4321), loser.clone())) else {
            panic!("조회 경로 재시도 뒤 기존 초안 ID가 필요하다")
        };
        assert_eq!(seen, winner_id);
        assert_eq!(
            repository.snapshot_reads().checked_sub(reads_before),
            Some(2)
        );
        assert_eq!(repository.draft_attempts(), 1);
        assert!(events.read().expect("이벤트").is_empty());
        assert!(
            run(repository.draft(&loser, &source))
                .expect("조회")
                .is_none()
        );
    }

    #[test]
    fn persistent_read_path_clock_rollback_retries_three_times() {
        let source = fixtures::master();
        let id = &source.row().instrument_id;
        let now = fixtures::day(60);
        let winner_at = fixtures::at(now.utc_seconds().as_i64().checked_add(1).expect("시각"));
        let data = Data::new(market(&source, now));
        let winner_id = proposal_id("read-stuck-winner");
        let winner_data = Data::new(market(&source, winner_at));
        let winner =
            draft_at_later_time(&source, &data, &winner_data, winner_at, winner_id.clone());
        let winner_evidence = draft_evidence(&source, &winner);
        let repository = seeded(&source, &data);
        let snapshot = run(repository.snapshot(id)).expect("스냅숏");
        let check = application::DraftCheck {
            account: &AccountId::new(4321),
            at: winner_at,
            observation: &current_observation(&winner_data),
            master: &source,
        };
        assert_eq!(
            run(repository.store_current_draft(
                id,
                &snapshot,
                application::DraftStoreCandidate {
                    proposal: &winner,
                    evidence: &winner_evidence,
                },
                check,
            )),
            Ok(application::ConditionalDraftOutcome::Stored)
        );
        let reads_before = repository.snapshot_reads();
        let (bus, events) = event_bus();
        let err = run(DraftProposal::new(
            &repository,
            &data,
            &Scheduler::default(),
            &testkit_ports::SteppedClock::new(now),
            &bus,
        )
        .execute(
            id,
            &AccountId::new(4321),
            proposal_id("read-rollback-stuck"),
        ))
        .expect_err("지속 시계 역행 거부");
        assert_eq!(
            err,
            DraftProposalError::DraftStatus(domain::ProposalExecutionError::ClockRollback)
        );
        assert_eq!(
            repository.snapshot_reads().checked_sub(reads_before),
            Some(3)
        );
        assert_eq!(repository.draft_attempts(), 1);
        assert!(
            run(repository.draft(&winner_id, &source))
                .expect("보존")
                .is_some()
        );
        assert!(events.read().expect("이벤트").is_empty());
    }

    struct ScriptedClock {
        ticks: RwLock<std::collections::VecDeque<Timestamp>>,
        fallback: Timestamp,
    }
    impl ScriptedClock {
        fn new(ticks: impl IntoIterator<Item = Timestamp>, fallback: Timestamp) -> Self {
            Self {
                ticks: RwLock::new(ticks.into_iter().collect()),
                fallback,
            }
        }
    }
    impl application::Clock for ScriptedClock {
        fn now(&self) -> Timestamp {
            self.ticks
                .write()
                .expect("시각")
                .pop_front()
                .unwrap_or(self.fallback)
        }
    }

    #[test]
    fn pre_store_recheck_rejects_late_market_close_and_stale_price() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let closed = fixtures::at(now.utc_seconds().as_i64().checked_add(3601).expect("마감"));
        let stale = fixtures::at(now.utc_seconds().as_i64().checked_add(5).expect("만료"));
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let scheduler = Scheduler::default();
        let (bus, events) = event_bus();
        let close_clock = ScriptedClock::new([now, now, now, closed], closed);
        let Ok(DraftProposalOutcome::MarketClosed) =
            run(
                DraftProposal::new(&repository, &data, &scheduler, &close_clock, &bus).execute(
                    &source.row().instrument_id,
                    &AccountId::new(4321),
                    proposal_id("late-close"),
                ),
            )
        else {
            panic!("저장 직전 장 마감은 닫힌 장이어야 한다")
        };
        assert_eq!(repository.draft_attempts(), 0);
        let stale_clock = ScriptedClock::new([now, now, now, stale], stale);
        assert_eq!(
            run(
                DraftProposal::new(&repository, &data, &scheduler, &stale_clock, &bus,).execute(
                    &source.row().instrument_id,
                    &AccountId::new(4321),
                    proposal_id("late-stale"),
                )
            )
            .expect_err("저장 직전 오래된 시세 거부"),
            DraftProposalError::Observation(domain::SignalUnavailable::StaleTargetPrice)
        );
        assert_eq!(repository.draft_attempts(), 0);
        assert!(events.read().expect("이벤트").is_empty());
    }

    #[test]
    fn pre_store_check_current_rejects_local_clock_rollback_without_storing() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let later = fixtures::at(now.utc_seconds().as_i64().checked_add(1).expect("시각"));
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let reads_before = repository.snapshot_reads();
        let scheduler = Scheduler::default();
        let (bus, events) = event_bus();
        let clock = ScriptedClock::new([now, now, later, now], now);
        assert_eq!(
            run(
                DraftProposal::new(&repository, &data, &scheduler, &clock, &bus).execute(
                    &source.row().instrument_id,
                    &AccountId::new(4321),
                    proposal_id("local-rollback"),
                )
            )
            .expect_err("저장 직전 로컬 시계 역행 거부"),
            DraftProposalError::DraftStatus(domain::ProposalExecutionError::ClockRollback)
        );
        assert_eq!(repository.draft_attempts(), 0);
        assert_eq!(
            repository.snapshot_reads().checked_sub(reads_before),
            Some(1)
        );
        assert!(events.read().expect("이벤트").is_empty());
    }

    fn calendars_with_day60(
        market_kind: &Market,
        custom: &domain::MarketSession,
        range: std::ops::RangeInclusive<i64>,
    ) -> Vec<domain::MarketCalendar> {
        let row = |day: i64| {
            if day == 60 {
                custom.clone()
            } else {
                fixtures::session(day, market_kind)
            }
        };
        range
            .map(|day| {
                let prev = day.checked_sub(1).expect("전일");
                let next = day.checked_add(1).expect("익일");
                domain::MarketCalendar::try_new(row(prev), row(day), row(next)).expect("달력")
            })
            .collect()
    }

    #[test]
    fn kr_extended_open_sessions_create_drafts() {
        let now = fixtures::day(60);
        let kr_source = fixtures::master();
        let base_kr = fixtures::session(60, &Market::Kr);
        let kr_data =
            domain::SessionData::try_new(base_kr.sessions()[0].session().interval(), None)
                .expect("국내 세션");
        let kr_cases = [
            (
                domain::MarketState::PreMarket,
                domain::SessionInformation::Kr {
                    pre_market: Some(kr_data),
                    regular_market: None,
                    after_market: None,
                },
                "kr-pre",
            ),
            (
                domain::MarketState::AfterMarket,
                domain::SessionInformation::Kr {
                    pre_market: None,
                    regular_market: None,
                    after_market: Some(kr_data),
                },
                "kr-after",
            ),
        ];
        for (expected_state, info, id_label) in kr_cases {
            let custom = domain::MarketSession::try_new(base_kr.date(), info).expect("세션");
            let mut inputs = market(&kr_source, now);
            inputs.evaluation.calendars = calendars_with_day60(&Market::Kr, &custom, 60..=66);
            assert_eq!(
                domain::market_state_at(&inputs.evaluation.calendars, &Market::Kr, now),
                expected_state
            );
            let data = Data::new(inputs);
            let repository = seeded(&kr_source, &data);
            let (bus, _) = event_bus();
            let Ok(DraftProposalOutcome::Created { .. }) = run(DraftProposal::new(
                &repository,
                &data,
                &Scheduler::default(),
                &testkit_ports::SteppedClock::new(now),
                &bus,
            )
            .execute(
                &kr_source.row().instrument_id,
                &AccountId::new(4321),
                proposal_id(id_label),
            )) else {
                panic!("확장 세션은 초안을 만들어야 한다: {id_label}")
            };
        }
    }

    #[test]
    fn us_day_market_creates_draft() {
        let now = fixtures::day(60);
        let us_source = us_master(now);
        let base_us = fixtures::session(60, &Market::Us);
        let us_data =
            domain::SessionData::try_new(base_us.sessions()[0].session().interval(), None)
                .expect("미국 세션");
        let us_day = domain::MarketSession::try_new(
            base_us.date(),
            domain::SessionInformation::Us {
                day_market: Some(us_data),
                pre_market: None,
                regular_market: None,
                after_market: None,
            },
        )
        .expect("데이마켓");
        let mut us_inputs = us_market(&us_source, now);
        us_inputs.evaluation.calendars = calendars_with_day60(&Market::Us, &us_day, 59..=67);
        assert_eq!(
            domain::market_state_at(&us_inputs.evaluation.calendars, &Market::Us, now),
            domain::MarketState::DayMarket
        );
        let data = Data::new(us_inputs);
        let repository = seed_us_repository(&us_source, &data, now);
        let (bus, _) = event_bus();
        let Ok(DraftProposalOutcome::Created { .. }) = run(DraftProposal::new(
            &repository,
            &data,
            &Scheduler::default(),
            &testkit_ports::SteppedClock::new(now),
            &bus,
        )
        .execute(
            &us_source.row().instrument_id,
            &AccountId::new(7777),
            proposal_id("us-day"),
        )) else {
            panic!("미국 데이마켓은 초안을 만들어야 한다")
        };
    }

    fn us_master(now: Timestamp) -> MasterInstrument {
        MasterInstrument::try_new(domain::MasterInstrumentRow {
            listing_market: domain::MasterCode::try_new("NASDAQ").expect("시장"),
            instrument_id: fixtures::id("sample-us"),
            symbol: domain::Symbol::try_new("AAPL").expect("코드"),
            name: domain::DisplayInstrumentName::try_new("미국 종목").expect("이름"),
            security_type: domain::MasterSecurityType::from_code(
                domain::MasterCode::try_new("STOCK").expect("유형"),
            ),
            currency: Currency::Usd,
            listing_status: domain::ListingStatus::Active,
            common_share: domain::CommonShare::Common,
            korean_detail: None,
            observed_at: now,
        })
        .expect("미국 마스터")
    }

    fn us_local(time: Timestamp) -> Timestamp {
        Timestamp::from_parts(
            time.utc_seconds(),
            time.nanosecond(),
            domain::OffsetSeconds::new(-18_000),
        )
        .expect("미국 시각")
    }

    fn us_price(value: &str) -> domain::Price {
        domain::Price::parse(
            &domain::NumericInput::try_new(value).expect("입력"),
            Currency::Usd,
        )
        .expect("달러 가격")
    }

    fn us_candles(source: &MasterInstrument) -> Vec<domain::Candle> {
        (-1_i64..60)
            .map(|index| {
                let fixture_price = us_price(if index % 2 == 0 { "100" } else { "102" });
                let midnight = us_local(fixtures::at(
                    fixtures::day(index)
                        .utc_seconds()
                        .as_i64()
                        .checked_add(18_000)
                        .expect("현지 자정"),
                ));
                domain::Candle::try_new(
                    source.row().instrument_id.clone(),
                    domain::CandleTime::try_new(midnight, domain::CandlePeriod::Daily)
                        .expect("일봉 시각"),
                    domain::PriceAdjustment::Adjusted(domain::AdjustmentBasis::new(fixtures::day(
                        61,
                    ))),
                    domain::Ohlcv::try_new(
                        fixture_price,
                        fixture_price,
                        fixture_price,
                        fixture_price,
                        fixtures::quantity("13"),
                    )
                    .expect("OHLCV"),
                    domain::CandleObservation::new(
                        fixtures::day(61),
                        domain::CandleStatus::Finalized,
                    ),
                )
                .expect("일봉")
            })
            .collect()
    }

    fn us_eligible(source: &MasterInstrument) -> domain::CostEligibleTask {
        let volatility = domain::Volatility::calculate(&us_candles(source)).expect("변동성");
        let task = domain::EstimateTask::create(
            domain::EstimateContext::new(
                source
                    .price_observation(us_price("100"), us_local(fixtures::day(60)))
                    .expect("관측"),
                fixtures::day(60),
            ),
            volatility,
            domain::Horizon::new(domain::HorizonSelection::FewDays),
            domain::HoursPermission::default(),
            domain::RiskAppetite::Neutral,
        )
        .expect("과제");
        let zero = CostRate::try_new(fixtures::ratio("0")).expect("비용");
        let end = fixtures::at(
            fixtures::day(65)
                .utc_seconds()
                .as_i64()
                .checked_add(3600)
                .expect("끝"),
        );
        let period = domain::EstimateCostPeriod::from_calendar_result(&task, end).expect("만기");
        let cost = domain::TradeCost::from_facts(
            Some(CommissionRateFact::from_commissions_result(
                Market::Us,
                zero,
                CommissionValidity::try_new(None, None).expect("유효"),
            )),
            Some(domain::TradeTaxFact::from_schedule_result(
                Market::Us,
                zero,
                zero,
            )),
            period,
        )
        .expect("비용");
        domain::CostEligibleTask::assess(task, &cost).expect("적격")
    }

    fn us_fx_rates(now: Timestamp) -> (domain::FxRate, domain::FxRate) {
        let valid = domain::TimeInterval::try_new(
            fixtures::at(now.utc_seconds().as_i64().checked_sub(60).expect("시작")),
            fixtures::at(now.utc_seconds().as_i64().checked_add(3600).expect("끝")),
        )
        .expect("환율 구간");
        let buy_fx = domain::FxRate::parse(
            &domain::NumericInput::try_new("1400").expect("입력"),
            domain::FxPair::UsdKrw,
            domain::FxRateKind::Buy,
            valid,
            domain::FxSource::TossOpenApi,
        )
        .expect("매수 환율");
        let mid_fx = domain::FxRate::parse(
            &domain::NumericInput::try_new("1390").expect("입력"),
            domain::FxPair::UsdKrw,
            domain::FxRateKind::Mid,
            valid,
            domain::FxSource::TossOpenApi,
        )
        .expect("기준 환율");
        (buy_fx, mid_fx)
    }

    fn us_sectors(source: &MasterInstrument, now: Timestamp) -> SectorAssignments {
        let sector = SectorId::try_new("us-tech").expect("분류");
        let catalog = SectorCatalog::from_response(
            vec![SectorMetadataRow {
                id: sector.clone(),
                name: domain::DisplayInstrumentName::try_new("미국 기술").expect("이름"),
                depth: SectorDepth::Major,
                parent: None,
            }],
            now,
        )
        .expect("목록");
        let composition = SectorComposition::from_stocks_response(
            sector,
            domain::KnownMarket::Us,
            vec![SectorStockRow {
                symbol: source.row().symbol.clone(),
                currency: Currency::Krw,
                market_capitalization: Some(domain::NumericInput::try_new("100000").expect("입력")),
                trading_amount: None,
            }],
            now,
        )
        .expect("구성");
        let assignment =
            domain::sector_assignment_from_compositions(source, &catalog, &[composition])
                .expect("배정");
        SectorAssignments::try_new(vec![assignment]).expect("분류")
    }

    fn us_book_and_limits(source: &MasterInstrument, now: Timestamp) -> (Orderbook, PriceLimits) {
        let instrument = source.quote_instrument().expect("시세 종목");
        let book = Orderbook::try_new(OrderbookInput {
            instrument: instrument.clone(),
            currency: Currency::Usd,
            asks: vec![OrderbookLevelInput {
                price: us_price("100"),
                volume: fixtures::quantity("23"),
            }],
            bids: vec![OrderbookLevelInput {
                price: us_price("99"),
                volume: fixtures::quantity("17"),
            }],
            timestamp: Some(now),
            collected_at: now,
        })
        .expect("호가");
        let limits = PriceLimits::try_new(PriceLimitsInput {
            instrument,
            currency: Currency::Usd,
            lower: None,
            upper: None,
            timestamp: now,
            collected_at: now,
        })
        .expect("가격 제한");
        (book, limits)
    }

    fn us_stored_estimate(source: &MasterInstrument) -> domain::StoredEstimateEvidence {
        let eligible = us_eligible(source);
        domain::EstimateRestoreEvidence {
            master: source.row().clone(),
            side: domain::OrderSide::Buy,
            candles: us_candles(source),
            reference_price: us_price("100"),
            reference_at: us_local(fixtures::day(60)),
            task_at: fixtures::day(60),
            horizon: domain::Horizon::new(domain::HorizonSelection::FewDays),
            permission: domain::HoursPermissionState::Disabled,
            appetite: domain::RiskAppetite::Neutral,
        }
        .capture(eligible.task(), source)
        .expect("미국 과제 근거")
    }

    fn us_restoration(
        source: &MasterInstrument,
        raw_portfolio: domain::Portfolio,
        mid_fx: domain::FxRate,
        commission: CommissionRateFact,
    ) -> application::SignalRestorationBasis {
        let zero = CostRate::try_new(fixtures::ratio("0")).expect("수수료율");
        let maturity = fixtures::at(
            fixtures::day(65)
                .utc_seconds()
                .as_i64()
                .checked_add(3600)
                .expect("만기"),
        );
        application::SignalRestorationBasis {
            master: source.clone(),
            holding_masters: vec![],
            estimate: us_stored_estimate(source),
            commission,
            tax: domain::TradeTaxFact::from_schedule_result(Market::Us, zero, zero),
            maturity,
            portfolio: Some(raw_portfolio),
            rate: Some(mid_fx),
        }
    }

    fn us_market(source: &MasterInstrument, now: Timestamp) -> DraftProposalInputs {
        let (buy_fx, mid_fx) = us_fx_rates(now);
        let head = fixtures::head(0);
        let table = Calibration::try_new(fixtures::calibration_key(), &[]).expect("표");
        let raw_portfolio = domain::Portfolio::new(
            vec![],
            domain::BuyingPower::new(fixtures::money("0", Currency::Krw), now),
            domain::BuyingPower::new(fixtures::money("11000", Currency::Usd), now),
        )
        .expect("포트");
        let portfolio = raw_portfolio.evaluate(Some(mid_fx));
        let (book, limits) = us_book_and_limits(source, now);
        let zero = CostRate::try_new(fixtures::ratio("0")).expect("수수료율");
        let commission = CommissionRateFact::from_commissions_result(
            Market::Us,
            zero,
            CommissionValidity::try_new(None, None).expect("유효"),
        );
        DraftProposalInputs {
            evaluation: EvaluateSignalInputs {
                calibration: Some(
                    CalibrationSnapshot::try_new(table, head.clone()).expect("스냅숏"),
                ),
                calibration_head: Some(head),
                valuation: Some(portfolio),
                policy: Policy::new(InvestorProfile::default()),
                assignments: us_sectors(source, now),
                security: MasterInstrumentFacts::try_new(vec![source.clone()])
                    .expect("마스터")
                    .policy_security_facts(),
                target_price: Some(
                    source
                        .price_observation(us_price("100"), us_local(now))
                        .expect("시세"),
                ),
                calendars: (59..=67)
                    .map(|day| fixtures::calendar(day, &Market::Us))
                    .collect(),
                quantity_costs: Some(SignalQuantityCosts {
                    fx: OrderFxRates::from_broker_fx_result(buy_fx, mid_fx),
                    commission: commission.clone(),
                }),
                restoration: Some(us_restoration(source, raw_portfolio, mid_fx, commission)),
            },
            master: source.clone(),
            book,
            limits,
            sellable_quantity: None,
        }
    }

    fn seed_us_repository(
        source: &MasterInstrument,
        data: &Data,
        now: Timestamp,
    ) -> MemorySignalEvaluationRepository {
        let eligible = us_eligible(source);
        let assignments = domain::EstimateAssignments::default()
            .issue(
                fixtures::task_id("task-us"),
                fixtures::run_id(),
                eligible.clone(),
            )
            .expect("발급");
        let repository = MemorySignalEvaluationRepository::new(assignments);
        repository.select_account(AccountId::new(7777));
        repository
            .advance_calibration_head(fixtures::head(0))
            .expect("위치");
        let bus = EventBusBuilder::default().build();
        let part = domain::ModelIdentityPart::try_new("model-v1").expect("모델");
        run(SubmitEstimate::new(&repository, &bus).execute(
            &fixtures::run_id(),
            vec![application::EstimateSubmissionInput {
                task_id: fixtures::task_id("task-us"),
                submission: fixtures::submission(&eligible, "99"),
                narrative: domain::EstimateNarrative {
                    rationale: domain::UntrustedText::try_new("근거").expect("근거"),
                    counterargument: domain::UntrustedText::try_new("반론").expect("반론"),
                },
                metadata: domain::EstimateMetadata {
                    effort: application::ReasoningEffort::High,
                    cli_version: part.clone(),
                    prompt: domain::EstimatePrompt {
                        id: domain::ScorecardPromptId::try_new("prompt").expect("ID"),
                        version: part,
                        hash: domain::PromptHash::try_new(
                            "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789",
                        )
                        .expect("해시"),
                    },
                    evidence_bundle: domain::EvidenceBundleId::try_new("bundle-us").expect("묶음"),
                },
            }],
        ))
        .expect("제출");
        let snapshot = run(repository.snapshot(&source.row().instrument_id)).expect("스냅숏");
        repository.save_sources(
            snapshot.submission.expect("과제"),
            application::SignalSourceFacts {
                items: vec![fixtures::item()],
                disclosures: vec![],
                tools: vec![],
            },
        );
        let evaluated = run(EvaluateSignals::new(&repository, data, &bus).execute(
            &source.row().instrument_id,
            now,
            BuySignalOccurrenceId::try_new("us-occurrence").expect("발생"),
        ))
        .expect("평가");
        let application::EvaluateSignalOutcome::Applied { reason: None, .. } = evaluated else {
            panic!("미국 신호 필요: {evaluated:?}")
        };
        repository
    }

    #[test]
    fn us_buy_signal_creates_us_limit_draft() {
        let now = fixtures::day(60);
        let source = us_master(now);
        let data = Data::new(us_market(&source, now));
        let repository = seed_us_repository(&source, &data, now);
        let (draft_bus, events) = event_bus();
        let id = proposal_id("us-draft-1");
        let outcome = run(DraftProposal::new(
            &repository,
            &data,
            &Scheduler::default(),
            &testkit_ports::SteppedClock::new(now),
            &draft_bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(7777),
            id.clone(),
        ))
        .expect("미국 초안");
        let DraftProposalOutcome::Created { proposal, .. } = outcome else {
            panic!("미국 매수 초안 필요")
        };
        assert_eq!(proposal.id(), &id);
        assert_eq!(proposal.intent().account_id(), &AccountId::new(7777));
        assert_eq!(
            proposal.intent().terms(),
            domain::HistoricalOrderTerms::UsLimit {
                side: domain::OrderSide::Buy,
                quantity: domain::HistoricalWholeQuantity::try_new(fixtures::quantity("1"))
                    .expect("수량"),
                price: domain::UsOrderPrice::try_new(us_price("100")).expect("가격"),
            }
        );
        assert_eq!(
            events.read().expect("이벤트").as_slice(),
            &[domain::DomainEvent::ProposalCreated(id)]
        );
    }

    struct InterleavingAccountData<'a> {
        base: DraftProposalInputs,
        repository: &'a MemorySignalEvaluationRepository,
        scheduler: &'a Scheduler,
        bus: &'a application::EventBus,
        now: Timestamp,
        instrument: InstrumentId,
        switched: RwLock<Option<Result<DraftProposalOutcome, DraftProposalError>>>,
    }
    impl DraftProposalData for InterleavingAccountData<'_> {
        fn inputs(
            &self,
            _instrument: &InstrumentId,
            account: &AccountId,
            _current: &StoredSignal,
            _now: Timestamp,
        ) -> impl Future<Output = Result<DraftProposalInputs, SystemPortError>> + Send {
            if account == &AccountId::new(4321) && self.switched.read().expect("전환").is_none() {
                self.repository.select_account(AccountId::new(8765));
                let newer = run(DraftProposal::new(
                    self.repository,
                    self,
                    self.scheduler,
                    &testkit_ports::SteppedClock::new(self.now),
                    self.bus,
                )
                .execute(
                    &self.instrument,
                    &AccountId::new(8765),
                    proposal_id("fresh-8765"),
                ));
                *self.switched.write().expect("결과") = Some(newer);
            }
            std::future::ready(Ok(self.base.clone()))
        }
    }

    #[test]
    fn stale_account_request_after_account_switch_never_supersedes_new_draft() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let seed_data = Data::new(market(&source, now));
        let repository = seeded(&source, &seed_data);
        let scheduler = Scheduler::default();
        let (bus, events) = event_bus();
        let interleaving = InterleavingAccountData {
            base: market(&source, now),
            repository: &repository,
            scheduler: &scheduler,
            bus: &bus,
            now,
            instrument: source.row().instrument_id.clone(),
            switched: RwLock::new(None),
        };
        let older = run(DraftProposal::new(
            &repository,
            &interleaving,
            &scheduler,
            &testkit_ports::SteppedClock::new(now),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            proposal_id("stale-4321"),
        ));
        assert_eq!(
            older.expect_err("옛 계좌"),
            DraftProposalError::AccountChanged
        );
        assert_eq!(repository.draft_attempts(), 1);
        let newer = interleaving
            .switched
            .write()
            .expect("결과")
            .take()
            .expect("새 계좌 실행");
        let Ok(DraftProposalOutcome::Created { proposal, .. }) = newer else {
            panic!("새 계좌 초안이 생성돼야 한다")
        };
        assert_eq!(proposal.id(), &proposal_id("fresh-8765"));
        assert_eq!(proposal.intent().account_id(), &AccountId::new(8765));
        assert!(
            run(repository.draft(&proposal_id("fresh-8765"), &source))
                .expect("새 초안")
                .is_some()
        );
        assert!(
            run(repository.draft(&proposal_id("stale-4321"), &source))
                .expect("옛 초안")
                .is_none()
        );
        assert_eq!(
            events.read().expect("이벤트").as_slice(),
            &[domain::DomainEvent::ProposalCreated(proposal_id(
                "fresh-8765"
            ))]
        );
    }

    struct SwitchBeforeStoreRepository<'a> {
        inner: &'a MemorySignalEvaluationRepository,
        switch_to: AccountId,
    }
    impl SignalRepository for SwitchBeforeStoreRepository<'_> {
        fn snapshot(
            &self,
            instrument: &InstrumentId,
        ) -> impl Future<Output = Result<application::SignalSnapshot, SystemPortError>> + Send
        {
            self.inner.snapshot(instrument)
        }
        fn commit(
            &self,
            instrument: &InstrumentId,
            expected: &application::SignalSnapshot,
            mutation: &application::SignalMutation,
        ) -> impl Future<Output = Result<application::SignalCommitOutcome, SystemPortError>> + Send
        {
            self.inner.commit(instrument, expected, mutation)
        }
        fn occurrences(
            &self,
            instrument: &InstrumentId,
            identity: &domain::ResolvedOrderInstrument,
        ) -> impl Future<Output = Result<Vec<domain::HistoricalSignalOccurrence>, SystemPortError>> + Send
        {
            self.inner.occurrences(instrument, identity)
        }
        fn sources(
            &self,
            task: &IssuedEstimateTaskId,
        ) -> impl Future<Output = Result<application::SignalSourceFacts, SystemPortError>> + Send
        {
            self.inner.sources(task)
        }
        fn current(
            &self,
            instrument: &InstrumentId,
        ) -> impl Future<Output = Result<Vec<domain::HistoricalSignal>, SystemPortError>> + Send
        {
            self.inner.current(instrument)
        }
    }
    impl application::EstimateSubmissionRepository for SwitchBeforeStoreRepository<'_> {
        fn submission_records(
            &self,
            instrument: &InstrumentId,
        ) -> impl Future<
            Output = Result<
                Vec<
                    domain::EstimateSubmissionRecord<
                        application::AiRunId,
                        application::ReasoningEffort,
                    >,
                >,
                SystemPortError,
            >,
        > + Send {
            self.inner.submission_records(instrument)
        }
        fn assignments(
            &self,
        ) -> impl Future<
            Output = Result<domain::EstimateAssignments<application::AiRunId>, SystemPortError>,
        > + Send {
            self.inner.assignments()
        }
        fn commit_submission(
            &self,
            previous: &domain::EstimateAssignments<application::AiRunId>,
            next: &domain::EstimateAssignments<application::AiRunId>,
            records: &[domain::EstimateSubmissionRecord<
                application::AiRunId,
                application::ReasoningEffort,
            >],
        ) -> impl Future<Output = Result<application::EstimateCommitOutcome, SystemPortError>> + Send
        {
            self.inner.commit_submission(previous, next, records)
        }
    }
    impl ProposalRepository for SwitchBeforeStoreRepository<'_> {
        fn store_draft(
            &self,
            proposal: &domain::Proposal<domain::Draft>,
            evidence: &domain::DraftRestoreEvidence,
            master: &MasterInstrument,
        ) -> impl Future<Output = Result<application::WriteCompleted, SystemPortError>> + Send
        {
            self.inner.store_draft(proposal, evidence, master)
        }
        fn draft(
            &self,
            proposal: &ProposalId,
            master: &MasterInstrument,
        ) -> impl Future<Output = Result<Option<domain::Proposal<domain::Draft>>, SystemPortError>> + Send
        {
            self.inner.draft(proposal, master)
        }
        fn current_draft(
            &self,
            instrument: &InstrumentId,
            expected: &application::SignalSnapshot,
            check: application::DraftCheck<'_>,
        ) -> impl Future<Output = Result<application::CurrentDraftOutcome, SystemPortError>> + Send
        {
            self.inner.current_draft(instrument, expected, check)
        }
        fn store_current_draft(
            &self,
            instrument: &InstrumentId,
            expected: &application::SignalSnapshot,
            candidate: application::DraftStoreCandidate<'_>,
            check: application::DraftCheck<'_>,
        ) -> impl Future<Output = Result<application::ConditionalDraftOutcome, SystemPortError>> + Send
        {
            self.inner.select_account(self.switch_to.clone());
            self.inner
                .store_current_draft(instrument, expected, candidate, check)
        }
    }

    #[test]
    fn account_switch_before_store_rejects_and_hides_old_draft() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let (bus, events) = event_bus();
        let before_reads = repository.snapshot_reads();
        let switching = SwitchBeforeStoreRepository {
            inner: &repository,
            switch_to: AccountId::new(8765),
        };
        let switched_err = run(DraftProposal::new(
            &switching,
            &data,
            &Scheduler::default(),
            &testkit_ports::SteppedClock::new(now),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            proposal_id("before-store-switch"),
        ))
        .expect_err("저장 직전 계좌 전환 거부");
        assert_eq!(switched_err, DraftProposalError::AccountChanged);
        assert_eq!(repository.snapshot_reads() - before_reads, 1);
        assert!(
            run(repository.draft(&proposal_id("before-store-switch"), &source))
                .expect("조회")
                .is_none()
        );
        assert!(events.read().expect("이벤트").is_empty());
        let saved_id = proposal_id("saved-8765");
        let Ok(DraftProposalOutcome::Created { .. }) = run(DraftProposal::new(
            &repository,
            &data,
            &Scheduler::default(),
            &testkit_ports::SteppedClock::new(now),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(8765),
            saved_id.clone(),
        )) else {
            panic!("선택 계좌 초안")
        };
        assert!(
            run(repository.draft(&saved_id, &source))
                .expect("조회")
                .is_some()
        );
        repository.select_account(AccountId::new(4321));
        assert!(
            run(repository.draft(&saved_id, &source))
                .expect("전환 은닉")
                .is_none()
        );
    }

    #[test]
    fn unselected_account_fails_closed() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let (bus, events) = event_bus();
        let unselected = MemorySignalEvaluationRepository::new(fixtures::assignments());
        unselected
            .advance_calibration_head(fixtures::head(0))
            .expect("위치");
        let seed_bus = EventBusBuilder::default().build();
        submit(&unselected, &seed_bus, "task-old", &source);
        run(EvaluateSignals::new(&unselected, &data, &seed_bus).execute(
            &source.row().instrument_id,
            now,
            BuySignalOccurrenceId::try_new("unselected-occ").expect("발생"),
        ))
        .expect("평가");
        let err = run(DraftProposal::new(
            &unselected,
            &data,
            &Scheduler::default(),
            &testkit_ports::SteppedClock::new(now),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            proposal_id("no-selected-account"),
        ))
        .expect_err("미선택 계좌 거부");
        assert_eq!(err, DraftProposalError::AccountChanged);
        assert_eq!(unselected.draft_attempts(), 0);
        assert!(events.read().expect("이벤트").is_empty());
    }

    fn extended_day65_calendars(
        day65_start: Timestamp,
        regular_end: Timestamp,
        after_end: Timestamp,
    ) -> Vec<domain::MarketCalendar> {
        let base_day65 = fixtures::session(65, &Market::Kr);
        let regular = domain::SessionData::try_new(
            domain::TimeInterval::try_new(day65_start, regular_end).expect("정규장 구간"),
            None,
        )
        .expect("정규장");
        let after = domain::SessionData::try_new(
            domain::TimeInterval::try_new(regular_end, after_end).expect("애프터 구간"),
            None,
        )
        .expect("애프터");
        let day65_extended = domain::MarketSession::try_new(
            base_day65.date(),
            domain::SessionInformation::Kr {
                pre_market: None,
                regular_market: Some(regular),
                after_market: Some(after),
            },
        )
        .expect("연장 세션");
        let row = |day: i64| {
            if day == 65 {
                day65_extended.clone()
            } else {
                fixtures::session(day, &Market::Kr)
            }
        };
        (60..=72_i64)
            .map(|day| {
                let prev = day.checked_sub(1).expect("전일");
                let next = day.checked_add(1).expect("익일");
                domain::MarketCalendar::try_new(row(prev), row(day), row(next)).expect("달력")
            })
            .collect()
    }

    #[test]
    fn pre_store_recheck_rejects_signal_expired_within_price_freshness() {
        let source = fixtures::master();
        let seed_data = Data::new(market(&source, fixtures::day(60)));
        let repository = seeded(&source, &seed_data);
        let day65_start = fixtures::day(65);
        let regular_end = fixtures::at(
            day65_start
                .utc_seconds()
                .as_i64()
                .checked_add(3600)
                .expect("정규장 종료"),
        );
        let after_end = fixtures::at(
            day65_start
                .utc_seconds()
                .as_i64()
                .checked_add(7200)
                .expect("애프터 종료"),
        );
        let t0 = fixtures::at(
            regular_end
                .utc_seconds()
                .as_i64()
                .checked_sub(2)
                .expect("종료 2초 전"),
        );
        let t1 = fixtures::at(
            regular_end
                .utc_seconds()
                .as_i64()
                .checked_sub(1)
                .expect("종료 1초 전"),
        );
        let mut facts = market(&source, t0);
        facts.evaluation.calendars = extended_day65_calendars(day65_start, regular_end, after_end);
        let data = Data::new(facts);
        let (bus, events) = event_bus();
        let clock = ScriptedClock::new([t0, t1, t1, regular_end], regular_end);
        let err = run(
            DraftProposal::new(&repository, &data, &Scheduler::default(), &clock, &bus).execute(
                &source.row().instrument_id,
                &AccountId::new(4321),
                proposal_id("late-expired-signal"),
            ),
        )
        .expect_err("저장 직전 만료 신호 거부");
        assert_eq!(
            err,
            DraftProposalError::SignalUnavailable(domain::NoSignalReason::Expired)
        );
        assert_eq!(repository.draft_attempts(), 0);
        assert!(events.read().expect("이벤트").is_empty());
    }

    #[test]
    fn sell_signal_outside_price_range_discards_and_schedules_reestimate() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let (data, repository) = sell_fixture(&source, now);
        data.0.write().expect("입력").evaluation.target_price = Some(
            source
                .price_observation(fixtures::price("200"), fixtures::local(now))
                .expect("이탈 시세"),
        );
        let scheduler = Scheduler::default();
        let (bus, events) = event_bus();
        let outcome = run(DraftProposal::new(
            &repository,
            &data,
            &scheduler,
            &testkit_ports::SteppedClock::new(now),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            proposal_id("sell-out-of-range"),
        ))
        .expect("범위 밖 매도 폐기");
        let DraftProposalOutcome::ReestimateScheduled { .. } = outcome else {
            panic!("재추정 예약이어야 한다")
        };
        assert!(
            run(repository.snapshot(&source.row().instrument_id))
                .expect("상태")
                .current
                .is_none()
        );
        assert_eq!(scheduler.calls.read().expect("예약").len(), 1);
        assert_eq!(
            events.read().expect("이벤트").as_slice(),
            &[domain::DomainEvent::SignalCleared(
                source.row().instrument_id.clone()
            )]
        );
    }

    struct DraftSpec {
        account: AccountId,
        side: domain::OrderSide,
        created_at: Timestamp,
        id: ProposalId,
    }

    fn custom_draft(
        source: &MasterInstrument,
        snapshot: &application::SignalSnapshot,
        spec: DraftSpec,
    ) -> domain::Proposal<domain::Draft> {
        let current = snapshot.current.as_ref().expect("신호");
        let observation = source
            .price_observation(fixtures::price("100"), fixtures::local(spec.created_at))
            .expect("시세");
        let range = domain::ProposalPriceRange::from_estimate_task(
            current.signal.range_facts(),
            observation,
        )
        .expect("범위");
        let terms = domain::OrderTerms::KrLimit {
            side: spec.side,
            quantity: domain::WholeOrderQuantity::try_new(fixtures::quantity("1")).expect("수량"),
            price: domain::KrOrderPrice::try_new(fixtures::price("100")).expect("가격"),
        };
        let intent = domain::OrderIntent::new(
            spec.account,
            source.order_instrument().expect("주문 종목"),
            spec.id.as_client_order_id().clone(),
            terms,
        )
        .expect("의도");
        domain::Proposal::new(
            spec.id,
            intent,
            spec.created_at,
            range,
            domain::ProposalLifetime::default(),
        )
        .expect("제안")
    }

    fn invalid_store_specs(
        check: application::DraftCheck<'_>,
        existing_id: &ProposalId,
    ) -> [DraftSpec; 3] {
        let mismatched = if check.account == &AccountId::new(8765) {
            AccountId::new(4321)
        } else {
            AccountId::new(8765)
        };
        [
            DraftSpec {
                account: mismatched,
                side: domain::OrderSide::Buy,
                created_at: check.at,
                id: proposal_id("bad-acct"),
            },
            DraftSpec {
                account: check.account.clone(),
                side: domain::OrderSide::Sell,
                created_at: check.at,
                id: proposal_id("bad-side"),
            },
            DraftSpec {
                account: check.account.clone(),
                side: domain::OrderSide::Buy,
                created_at: check.at,
                id: existing_id.clone(),
            },
        ]
    }

    fn assert_four_invalid_stores_rejected(
        source: &MasterInstrument,
        repository: &MemorySignalEvaluationRepository,
        snapshot: &application::SignalSnapshot,
        check: application::DraftCheck<'_>,
        existing_id: &ProposalId,
    ) {
        let invalid_err = SystemPortError::new(
            application::SystemPort::Repository,
            application::SystemFailure::InvalidData,
        );
        for spec in invalid_store_specs(check, existing_id) {
            let draft = custom_draft(source, snapshot, spec);
            let evidence = draft_evidence(source, &draft);
            assert_eq!(
                run(repository.store_current_draft(
                    &source.row().instrument_id,
                    snapshot,
                    application::DraftStoreCandidate {
                        proposal: &draft,
                        evidence: &evidence,
                    },
                    check,
                )),
                Err(invalid_err)
            );
        }
        let future_time = fixtures::at(
            check
                .at
                .utc_seconds()
                .as_i64()
                .checked_add(10)
                .expect("미래 시각"),
        );
        let future_draft = custom_draft(
            source,
            snapshot,
            DraftSpec {
                account: check.account.clone(),
                side: domain::OrderSide::Buy,
                created_at: future_time,
                id: proposal_id("future-rollback"),
            },
        );
        let future_evidence = draft_evidence(source, &future_draft);
        assert_eq!(
            run(repository.store_current_draft(
                &source.row().instrument_id,
                snapshot,
                application::DraftStoreCandidate {
                    proposal: &future_draft,
                    evidence: &future_evidence,
                },
                check,
            )),
            Ok(application::ConditionalDraftOutcome::Invalid(
                domain::ProposalExecutionError::ClockRollback,
            ))
        );
    }

    #[test]
    fn store_current_draft_preserves_existing_draft_on_validation_errors() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let (bus, _) = event_bus();
        let valid_id = proposal_id("atomic-valid-4321");
        let Ok(DraftProposalOutcome::Created { .. }) = run(DraftProposal::new(
            &repository,
            &data,
            &Scheduler::default(),
            &testkit_ports::SteppedClock::new(now),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            valid_id.clone(),
        )) else {
            panic!("유효 초안")
        };
        let snapshot = run(repository.snapshot(&source.row().instrument_id)).expect("스냅숏");
        let observation = current_observation(&data);
        repository.select_account(AccountId::new(8765));
        let check_8765 = application::DraftCheck {
            account: &AccountId::new(8765),
            at: now,
            observation: &observation,
            master: &source,
        };
        assert_four_invalid_stores_rejected(&source, &repository, &snapshot, check_8765, &valid_id);
        repository.select_account(AccountId::new(4321));
        assert!(
            run(repository.draft(&valid_id, &source))
                .expect("보존")
                .is_some()
        );
    }

    #[test]
    fn store_current_draft_rejects_invalid_proposal_even_when_same_account_draft_exists() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let (bus, _) = event_bus();
        let valid_id = proposal_id("same-acct-valid");
        let Ok(DraftProposalOutcome::Created { .. }) = run(DraftProposal::new(
            &repository,
            &data,
            &Scheduler::default(),
            &testkit_ports::SteppedClock::new(now),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            valid_id.clone(),
        )) else {
            panic!("유효 초안")
        };
        let snapshot = run(repository.snapshot(&source.row().instrument_id)).expect("스냅숏");
        let observation = current_observation(&data);
        let check = application::DraftCheck {
            account: &AccountId::new(4321),
            at: now,
            observation: &observation,
            master: &source,
        };
        assert_four_invalid_stores_rejected(&source, &repository, &snapshot, check, &valid_id);
        assert!(
            run(repository.draft(&valid_id, &source))
                .expect("보존")
                .is_some()
        );
    }

    #[test]
    fn recheck_unknown_market_fails_closed_instead_of_market_closed() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let scheduler = Scheduler::default();
        let (bus, events) = event_bus();
        let unknown_time = fixtures::day(80);
        let clock = ScriptedClock::new([now, unknown_time], unknown_time);
        let err = run(
            DraftProposal::new(&repository, &data, &scheduler, &clock, &bus).execute(
                &source.row().instrument_id,
                &AccountId::new(4321),
                proposal_id("recheck-unknown"),
            ),
        )
        .expect_err("재판정 불명 장 거부");
        assert_eq!(err, DraftProposalError::MarketUnknown);
        assert_eq!(repository.draft_attempts(), 0);
        assert!(
            run(repository.snapshot(&source.row().instrument_id))
                .expect("신호 보존")
                .current
                .is_some()
        );
        assert!(events.read().expect("이벤트").is_empty());
    }

    #[test]
    fn draft_lookup_hides_proposal_after_calibration_head_advances() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let (bus, _) = event_bus();
        let id = proposal_id("hide-after-head");
        let Ok(DraftProposalOutcome::Created { .. }) = run(DraftProposal::new(
            &repository,
            &data,
            &Scheduler::default(),
            &testkit_ports::SteppedClock::new(now),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            id.clone(),
        )) else {
            panic!("초안 생성")
        };
        assert!(run(repository.draft(&id, &source)).expect("조회").is_some());
        repository
            .advance_calibration_head(fixtures::head(1))
            .expect("보정 원장 전진");
        assert!(
            run(repository.draft(&id, &source))
                .expect("전진 후 은닉")
                .is_none()
        );
    }

    #[test]
    fn store_current_draft_rejects_expired_proposal_directly() {
        let source = fixtures::master();
        let created_at = fixtures::day(60);
        let later = fixtures::at(
            created_at
                .utc_seconds()
                .as_i64()
                .checked_add(601)
                .expect("만료 시각"),
        );
        let data = Data::new(market(&source, created_at));
        let repository = seeded(&source, &data);
        let snapshot = run(repository.snapshot(&source.row().instrument_id)).expect("스냅숏");
        let expired_id = proposal_id("direct-expired");
        let expired = custom_draft(
            &source,
            &snapshot,
            DraftSpec {
                account: AccountId::new(4321),
                side: domain::OrderSide::Buy,
                created_at,
                id: expired_id.clone(),
            },
        );
        let expired_evidence = draft_evidence(&source, &expired);
        let later_obs = source
            .price_observation(fixtures::price("100"), fixtures::local(later))
            .expect("이후 시세");
        assert_eq!(
            run(repository.store_current_draft(
                &source.row().instrument_id,
                &snapshot,
                application::DraftStoreCandidate {
                    proposal: &expired,
                    evidence: &expired_evidence,
                },
                application::DraftCheck {
                    account: &AccountId::new(4321),
                    at: later,
                    observation: &later_obs,
                    master: &source,
                },
            )),
            Ok(application::ConditionalDraftOutcome::Invalid(
                domain::ProposalExecutionError::Expired,
            ))
        );
        assert!(
            run(repository.draft(&expired_id, &source))
                .expect("조회")
                .is_none()
        );
    }

    #[test]
    fn reused_symbol_with_different_master_instrument_id_fails_closed() {
        let source = fixtures::master();
        let now = fixtures::day(60);
        let data = Data::new(market(&source, now));
        let repository = seeded(&source, &data);
        let mut row = source.row().clone();
        row.instrument_id = fixtures::id("kr-005930-reissued");
        data.0.write().expect("입력").master =
            MasterInstrument::try_new(row).expect("재발급 마스터");
        let (bus, events) = event_bus();
        let err = run(DraftProposal::new(
            &repository,
            &data,
            &Scheduler::default(),
            &testkit_ports::SteppedClock::new(now),
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            &AccountId::new(4321),
            proposal_id("reissued-master-id"),
        ))
        .expect_err("동일 심볼 다른 내부 ID 거부");
        assert_eq!(err, DraftProposalError::InstrumentMismatch);
        assert_eq!(repository.draft_attempts(), 0);
        assert!(
            run(repository.snapshot(&source.row().instrument_id))
                .expect("신호 보존")
                .current
                .is_some()
        );
        assert!(events.read().expect("이벤트").is_empty());
    }

    fn buy_plan_for(source: &MasterInstrument, now: Timestamp) -> domain::BuyQuantityPlan {
        let data = Data::new(market(source, now));
        let assignments = domain::EstimateAssignments::default()
            .issue(
                fixtures::task_id("task-old"),
                fixtures::run_id(),
                fixtures::eligible_for_master("102", source),
            )
            .expect("발급");
        let repository = MemorySignalEvaluationRepository::new(assignments);
        repository.select_account(AccountId::new(4321));
        repository
            .advance_calibration_head(fixtures::head(0))
            .expect("위치");
        let bus = EventBusBuilder::default().build();
        submit(&repository, &bus, "task-old", source);
        current_buy_plan(&repository, source, &data, now)
    }

    fn us_limit_for(source: &MasterInstrument, now: Timestamp) -> domain::CalculatedLimitPrice {
        let (book, limits) = us_book_and_limits(source, now);
        let table = domain::TickTable::from_master(source).expect("미국 호가 단위");
        domain::calculate_limit_price(&book, Some(&table), &limits, domain::OrderSide::Buy, now)
            .expect("미국 지정가")
    }

    #[test]
    fn buy_intent_rejects_each_single_instrument_field_mismatch() {
        let now = fixtures::day(60);
        let mut base_row = fixtures::master().row().clone();
        base_row.symbol = domain::Symbol::try_new("A00593").expect("공통 코드");
        let source = MasterInstrument::try_new(base_row).expect("기준 마스터");
        let plan = buy_plan_for(&source, now);
        let key = ClientOrderId::try_new("single-field-mismatch").expect("ID");
        let plan_id = plan.signal().facts().task().volatility().instrument();

        let mut id_row = source.row().clone();
        id_row.instrument_id = fixtures::id("different-internal-id");
        let id_only = MasterInstrument::try_new(id_row).expect("내부 ID만 다름");
        let id_limit = calculated_limit(&id_only, now, "100", domain::OrderSide::Buy);
        assert_ne!(id_limit.instrument().instrument_id(), plan_id);
        assert_eq!(id_limit.instrument().symbol(), plan.instrument().symbol());
        assert_eq!(
            Market::from(*id_limit.instrument().market()),
            plan.instrument().market()
        );
        assert_eq!(
            application::buy_limit_intent(&plan, &id_limit, AccountId::new(4321), key.clone()),
            Err(application::BuyLimitIntentError::Instrument)
        );

        let mut symbol_row = source.row().clone();
        symbol_row.symbol = domain::Symbol::try_new("B00593").expect("다른 코드");
        let symbol_only = MasterInstrument::try_new(symbol_row).expect("심볼만 다름");
        let symbol_limit = calculated_limit(&symbol_only, now, "100", domain::OrderSide::Buy);
        assert_eq!(symbol_limit.instrument().instrument_id(), plan_id);
        assert_ne!(
            symbol_limit.instrument().symbol(),
            plan.instrument().symbol()
        );
        assert_eq!(
            Market::from(*symbol_limit.instrument().market()),
            plan.instrument().market()
        );
        assert_eq!(
            application::buy_limit_intent(&plan, &symbol_limit, AccountId::new(4321), key.clone()),
            Err(application::BuyLimitIntentError::Instrument)
        );

        let mut market_row = source.row().clone();
        market_row.listing_market = domain::MasterCode::try_new("NASDAQ").expect("미국 시장");
        market_row.currency = Currency::Usd;
        market_row.korean_detail = None;
        let market_only = MasterInstrument::try_new(market_row).expect("시장만 다름");
        let market_limit = us_limit_for(&market_only, now);
        assert_eq!(market_limit.instrument().instrument_id(), plan_id);
        assert_eq!(
            market_limit.instrument().symbol(),
            plan.instrument().symbol()
        );
        assert_ne!(
            Market::from(*market_limit.instrument().market()),
            plan.instrument().market()
        );
        assert_eq!(
            application::buy_limit_intent(&plan, &market_limit, AccountId::new(4321), key),
            Err(application::BuyLimitIntentError::Instrument)
        );
    }

    mod sell_draft_tests {
        use super::{
            AccountId, Barrier, BuySignalOccurrenceId, ClientOrderId, Currency, Data,
            DraftProposal, DraftProposalError, DraftProposalInputs, DraftProposalOutcome,
            EvaluateSignals, EventBusBuilder, InstrumentId, Market, MasterInstrument,
            MemorySignalEvaluationRepository, PairedData, ProposalId, ProposalRepository,
            Scheduler, ScriptedClock, SignalRepository, SubmitEstimate, Timestamp,
            calculated_limit, calendars_with_day60, draft_evidence, event_bus, fixtures,
            kr_stored_estimate, market, proposal_id, run, seeded, us_book_and_limits, us_eligible,
            us_fx_rates, us_local, us_market, us_master, us_price,
        };

        fn kr_sell_fact(
            source: &MasterInstrument,
            account: AccountId,
            quantity: &str,
            observed_at: Timestamp,
        ) -> domain::SellableQuantityFact {
            let instrument = source
                .order_gate_facts()
                .and_then(|facts| facts.instrument_for(domain::OrderSide::Sell))
                .expect("매도 종목");
            domain::SellableQuantityFact::from_lookup_result(
                account,
                instrument,
                fixtures::quantity(quantity),
                observed_at,
            )
            .expect("매도가능수량")
        }

        fn kr_sell_inputs(
            source: &MasterInstrument,
            now: Timestamp,
            account: AccountId,
            held: &str,
            sellable: Option<&str>,
        ) -> DraftProposalInputs {
            let mut facts = market(source, now);
            let holding = domain::Holding::new(
                source.order_instrument().expect("종목"),
                fixtures::quantity(held),
                domain::AcquisitionPrice::try_new(fixtures::money("87", Currency::Krw))
                    .expect("매입가"),
                domain::HoldingObservation::new(Some(fixtures::price("100")), None, now),
            )
            .expect("보유");
            let raw_portfolio = domain::Portfolio::new(
                vec![holding],
                domain::BuyingPower::new(fixtures::money("10000", Currency::Krw), now),
                domain::BuyingPower::new(fixtures::money("0", Currency::Usd), now),
            )
            .expect("포트");
            facts.evaluation.valuation = Some(raw_portfolio.evaluate(None));
            facts
                .evaluation
                .restoration
                .as_mut()
                .expect("복원")
                .portfolio = Some(raw_portfolio);
            facts.sellable_quantity =
                sellable.map(|value| kr_sell_fact(source, account, value, now));
            facts
        }

        fn submit_kr(
            repository: &MemorySignalEvaluationRepository,
            bus: &application::EventBus,
            task: &str,
            probability: &str,
            source: &MasterInstrument,
        ) {
            run(SubmitEstimate::new(repository, bus).execute(
                &fixtures::run_id(),
                vec![fixtures::input(task, probability, source)],
            ))
            .expect("제출");
            let submitted = run(repository.snapshot(&source.row().instrument_id)).expect("스냅숏");
            repository.save_sources(
                submitted.submission.expect("과제"),
                application::SignalSourceFacts {
                    items: vec![fixtures::item()],
                    disclosures: vec![],
                    tools: vec![],
                },
            );
        }

        fn kr_sell_setup(
            source: &MasterInstrument,
            now: Timestamp,
            account: AccountId,
            held: &str,
            sellable: Option<&str>,
        ) -> (Data, MemorySignalEvaluationRepository) {
            let data = Data::new(kr_sell_inputs(source, now, account.clone(), held, sellable));
            let repository = MemorySignalEvaluationRepository::new(fixtures::assignments());
            repository.select_account(account);
            repository
                .advance_calibration_head(fixtures::head(0))
                .expect("위치");
            let bus = EventBusBuilder::default().build();
            submit_kr(&repository, &bus, "task-old", "1", source);
            run(EvaluateSignals::new(&repository, &data, &bus).execute(
                &source.row().instrument_id,
                now,
                BuySignalOccurrenceId::try_new("unused-sell").expect("ID"),
            ))
            .expect("매도 평가");
            (data, repository)
        }

        fn us_sell_inputs(
            source: &MasterInstrument,
            now: Timestamp,
            account: AccountId,
            held: &str,
            sellable: Option<&str>,
        ) -> DraftProposalInputs {
            let mut facts = us_market(source, now);
            let (_buy_fx, mid_fx) = us_fx_rates(now);
            let holding = domain::Holding::new(
                source.order_instrument().expect("종목"),
                fixtures::quantity(held),
                domain::AcquisitionPrice::try_new(fixtures::money("90", Currency::Usd))
                    .expect("매입가"),
                domain::HoldingObservation::new(Some(us_price("100")), None, us_local(now)),
            )
            .expect("미국 보유");
            let raw_portfolio = domain::Portfolio::new(
                vec![holding],
                domain::BuyingPower::new(fixtures::money("0", Currency::Krw), now),
                domain::BuyingPower::new(fixtures::money("11000", Currency::Usd), now),
            )
            .expect("포트");
            facts.evaluation.valuation = Some(raw_portfolio.evaluate(Some(mid_fx)));
            facts
                .evaluation
                .restoration
                .as_mut()
                .expect("복원")
                .portfolio = Some(raw_portfolio);
            facts.sellable_quantity = sellable.map(|value| {
                domain::SellableQuantityFact::from_lookup_result(
                    account,
                    source.order_instrument().expect("종목"),
                    fixtures::quantity(value),
                    us_local(now),
                )
                .expect("미국 매도가능수량")
            });
            facts
        }

        fn us_sell_setup(
            source: &MasterInstrument,
            now: Timestamp,
            account: AccountId,
            held: &str,
            sellable: Option<&str>,
        ) -> (Data, MemorySignalEvaluationRepository) {
            let data = Data::new(us_sell_inputs(source, now, account.clone(), held, sellable));
            let eligible = us_eligible(source);
            let assignments = domain::EstimateAssignments::default()
                .issue(
                    fixtures::task_id("task-us-sell"),
                    fixtures::run_id(),
                    eligible.clone(),
                )
                .expect("발급");
            let repository = MemorySignalEvaluationRepository::new(assignments);
            repository.select_account(account);
            repository
                .advance_calibration_head(fixtures::head(0))
                .expect("위치");
            let bus = EventBusBuilder::default().build();
            let part = domain::ModelIdentityPart::try_new("model-v1").expect("모델");
            let prompt_hash = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";
            run(SubmitEstimate::new(&repository, &bus).execute(
                &fixtures::run_id(),
                vec![application::EstimateSubmissionInput {
                    task_id: fixtures::task_id("task-us-sell"),
                    submission: fixtures::submission(&eligible, "1"),
                    narrative: domain::EstimateNarrative {
                        rationale: domain::UntrustedText::try_new("근거").expect("근거"),
                        counterargument: domain::UntrustedText::try_new("반론").expect("반론"),
                    },
                    metadata: domain::EstimateMetadata {
                        effort: application::ReasoningEffort::High,
                        cli_version: part.clone(),
                        prompt: domain::EstimatePrompt {
                            id: domain::ScorecardPromptId::try_new("prompt").expect("ID"),
                            version: part,
                            hash: domain::PromptHash::try_new(prompt_hash).expect("해시"),
                        },
                        evidence_bundle: domain::EvidenceBundleId::try_new("bundle-us-sell")
                            .expect("묶음"),
                    },
                }],
            ))
            .expect("제출");
            let snapshot = run(repository.snapshot(&source.row().instrument_id)).expect("스냅숏");
            repository.save_sources(
                snapshot.submission.expect("과제"),
                application::SignalSourceFacts {
                    items: vec![fixtures::item()],
                    disclosures: vec![],
                    tools: vec![],
                },
            );
            run(EvaluateSignals::new(&repository, &data, &bus).execute(
                &source.row().instrument_id,
                now,
                BuySignalOccurrenceId::try_new("unused-us-sell").expect("ID"),
            ))
            .expect("미국 매도 평가");
            (data, repository)
        }

        fn live_sell_plan(
            eligible: &domain::CostEligibleTask,
            data: &Data,
            account: &AccountId,
            now: Timestamp,
        ) -> domain::SellDraftQuantityPlan {
            let inputs = data.0.read().expect("입력").clone();
            let head = inputs.evaluation.calibration_head.as_ref().expect("위치");
            let calibrated = domain::calibrate_signal_submission(
                inputs.evaluation.calibration.as_ref(),
                head,
                fixtures::submission(eligible, "1"),
            )
            .expect("보정");
            let estimate =
                domain::SignalEstimate::create(eligible, &calibrated, domain::Margin::default())
                    .expect("추정");
            let items = [fixtures::item()];
            let ledger = domain::SignalSourceLedger::new(&items, &[], &[]);
            let valuation = inputs.evaluation.valuation.as_ref().expect("포트폴리오");
            let context = domain::SignalContext::new(
                Some(valuation),
                &inputs.evaluation.policy,
                (&inputs.evaluation.assignments, &inputs.evaluation.security),
                &ledger,
                domain::SignalAssessmentFacts::new(
                    domain::SignalTiming::new(now, &inputs.evaluation.calendars),
                    inputs.evaluation.target_price.clone(),
                    Some(head.clone()),
                ),
            );
            let domain::SignalDecision::Sell(signal) =
                domain::SignalDecision::assess(&estimate, &context)
            else {
                panic!("매도 신호 필요")
            };
            let facts = domain::SellDraftQuantityFacts::new(
                account,
                valuation,
                inputs.sellable_quantity.as_ref(),
            );
            domain::calculate_sell_draft_quantity(
                &signal,
                &facts,
                now,
                &inputs.evaluation.calendars,
            )
            .into_plan()
            .expect("매도 계획")
        }

        fn kr_sell_terms(quantity: &str, price: &str) -> domain::HistoricalOrderTerms {
            domain::HistoricalOrderTerms::KrLimit {
                side: domain::OrderSide::Sell,
                quantity: domain::HistoricalWholeQuantity::try_new(fixtures::quantity(quantity))
                    .expect("정수"),
                price: domain::KrOrderPrice::try_new(fixtures::price(price)).expect("가격"),
            }
        }

        fn us_sell_terms(quantity: &str, price: &str) -> domain::HistoricalOrderTerms {
            domain::HistoricalOrderTerms::UsLimit {
                side: domain::OrderSide::Sell,
                quantity: domain::HistoricalWholeQuantity::try_new(fixtures::quantity(quantity))
                    .expect("정수"),
                price: domain::UsOrderPrice::try_new(us_price(price)).expect("미국 가격"),
            }
        }

        fn kr_order_terms(quantity: &str, price: &str) -> domain::OrderTerms {
            domain::OrderTerms::KrLimit {
                side: domain::OrderSide::Sell,
                quantity: domain::WholeOrderQuantity::try_new(fixtures::quantity(quantity))
                    .expect("정수"),
                price: domain::KrOrderPrice::try_new(fixtures::price(price)).expect("가격"),
            }
        }

        fn us_order_terms(quantity: &str, price: &str) -> domain::OrderTerms {
            domain::OrderTerms::UsLimit {
                side: domain::OrderSide::Sell,
                quantity: domain::WholeOrderQuantity::try_new(fixtures::quantity(quantity))
                    .expect("정수"),
                price: domain::UsOrderPrice::try_new(us_price(price)).expect("미국 가격"),
            }
        }

        #[test]
        fn sell_limit_intent_validates_direction_account_and_instrument() {
            let source = fixtures::master();
            let now = fixtures::day(60);
            let account = AccountId::new(4321);
            let (data, _) = kr_sell_setup(&source, now, account.clone(), "17", Some("11"));
            let eligible = fixtures::eligible_for_master("102", &source);
            let plan = live_sell_plan(&eligible, &data, &account, now);
            let key = ClientOrderId::try_new("sell-limit-test").expect("ID");
            let buy_limit = calculated_limit(&source, now, "100", domain::OrderSide::Buy);
            assert_eq!(
                application::sell_limit_intent(&plan, &buy_limit, &account, key.clone()),
                Err(application::SellLimitIntentError::Direction)
            );
            let valid_limit = calculated_limit(&source, now, "100", domain::OrderSide::Sell);
            assert_eq!(
                application::sell_limit_intent(
                    &plan,
                    &valid_limit,
                    &AccountId::new(9999),
                    key.clone()
                ),
                Err(application::SellLimitIntentError::Account)
            );
            let mut other_id = source.row().clone();
            other_id.instrument_id = fixtures::id("other-sell-id");
            let foreign_limit = calculated_limit(
                &MasterInstrument::try_new(other_id).expect("다른 ID"),
                now,
                "100",
                domain::OrderSide::Sell,
            );
            assert_eq!(
                application::sell_limit_intent(&plan, &foreign_limit, &account, key.clone()),
                Err(application::SellLimitIntentError::Instrument)
            );
            let mut other_symbol = source.row().clone();
            other_symbol.symbol = domain::Symbol::try_new("000660").expect("다른 심볼");
            let symbol_limit = calculated_limit(
                &MasterInstrument::try_new(other_symbol).expect("다른 심볼"),
                now,
                "100",
                domain::OrderSide::Sell,
            );
            assert_eq!(
                application::sell_limit_intent(&plan, &symbol_limit, &account, key.clone()),
                Err(application::SellLimitIntentError::Instrument)
            );
            let reduced = plan.reduce_quantity(fixtures::quantity("5")).expect("축소");
            let intent = application::sell_limit_intent(&reduced, &valid_limit, &account, key)
                .expect("축소 의도");
            assert_eq!(intent.terms(), &kr_order_terms("5", "98"));
            assert_eq!(intent.account_id(), &account);
        }

        #[test]
        fn sell_limit_intent_rejects_market_mismatch_and_builds_us_reduced_order() {
            let now = fixtures::day(60);
            let mut us_row = us_master(now).row().clone();
            us_row.symbol = domain::Symbol::try_new("AAPL01").expect("공통 심볼");
            let us_source = MasterInstrument::try_new(us_row).expect("미국 마스터");
            let account = AccountId::new(7777);
            let (data, _) = us_sell_setup(&us_source, now, account.clone(), "12", Some("5"));
            let eligible = us_eligible(&us_source);
            let plan = live_sell_plan(&eligible, &data, &account, now);
            let key = ClientOrderId::try_new("us-sell-limit").expect("ID");

            let mut kr_same = fixtures::master().row().clone();
            kr_same.instrument_id = us_source.row().instrument_id.clone();
            kr_same.symbol = us_source.row().symbol.clone();
            let kr_limit = calculated_limit(
                &MasterInstrument::try_new(kr_same).expect("타 시장 마스터"),
                now,
                "100",
                domain::OrderSide::Sell,
            );
            assert_eq!(
                application::sell_limit_intent(&plan, &kr_limit, &account, key.clone()),
                Err(application::SellLimitIntentError::Instrument)
            );

            let (us_book, us_limits) = us_book_and_limits(&us_source, now);
            let us_table = domain::TickTable::from_master(&us_source).expect("표");
            let valid_us = domain::calculate_limit_price(
                &us_book,
                Some(&us_table),
                &us_limits,
                domain::OrderSide::Sell,
                now,
            )
            .expect("미국 지정가");
            let reduced = plan.reduce_quantity(fixtures::quantity("2")).expect("축소");
            let intent = application::sell_limit_intent(&reduced, &valid_us, &account, key)
                .expect("미국 매도 의도");
            assert_eq!(intent.terms(), &us_order_terms("2", "99"));
            assert_eq!(intent.account_id(), &account);
        }

        fn assert_kr_sell_case(
            source: &MasterInstrument,
            now: Timestamp,
            account: &AccountId,
            case: (&str, &str, &str, &str),
        ) {
            let (held, sellable, expected, label) = case;
            let (data, repository) =
                kr_sell_setup(source, now, account.clone(), held, Some(sellable));
            let scheduler = Scheduler::default();
            let (bus, events) = event_bus();
            let id = proposal_id(label);
            let outcome = run(DraftProposal::new(
                &repository,
                &data,
                &scheduler,
                &testkit_ports::SteppedClock::new(now),
                &bus,
            )
            .execute(&source.row().instrument_id, account, id.clone()))
            .expect("매도 초안 실행");
            let DraftProposalOutcome::Created { proposal, .. } = outcome else {
                panic!("매도 초안 생성 실패: {label}")
            };
            assert_eq!(proposal.id(), &id);
            assert_eq!(proposal.intent().account_id(), account);
            assert_eq!(proposal.intent().side(), domain::OrderSide::Sell);
            assert_eq!(proposal.intent().terms(), kr_sell_terms(expected, "99"));
            let stored = run(repository.draft(&id, source))
                .expect("조회")
                .expect("저장된 매도 초안");
            assert_eq!(stored.id(), proposal.id());
            assert_eq!(stored.intent(), proposal.intent());
            assert_eq!(
                events.read().expect("이벤트").as_slice(),
                &[domain::DomainEvent::ProposalCreated(id)]
            );
            assert!(scheduler.calls.read().expect("예약").is_empty());
        }

        #[test]
        fn open_market_kr_sell_draft_uses_full_holding_and_sellable_cap() {
            let source = fixtures::master();
            let now = fixtures::day(60);
            let account = AccountId::new(4321);
            for case in [
                ("17", "17", "17", "sell-full"),
                ("17", "11", "11", "sell-cap"),
                ("7", "19", "7", "sell-held-bound"),
            ] {
                assert_kr_sell_case(&source, now, &account, case);
            }
        }

        struct RuledData<'a> {
            data: &'a Data,
            rule: domain::SignalRule,
        }

        impl application::SignalEvaluationData for RuledData<'_> {
            fn inputs(
                &self,
                _record: &domain::EstimateSubmissionRecord<
                    application::AiRunId,
                    application::ReasoningEffort,
                >,
                _now: Timestamp,
            ) -> impl Future<
                Output = Result<application::EvaluateSignalInputs, application::SystemPortError>,
            > + Send {
                std::future::ready(Ok(self.data.0.read().expect("입력").evaluation.clone()))
            }

            fn rule(
                &self,
                _record: &domain::EstimateSubmissionRecord<
                    application::AiRunId,
                    application::ReasoningEffort,
                >,
                _now: Timestamp,
            ) -> impl Future<Output = Result<domain::SignalRule, application::SystemPortError>> + Send
            {
                std::future::ready(Ok(self.rule.clone()))
            }
        }

        fn stop_sell_setup(
            source: &MasterInstrument,
            now: Timestamp,
            account: &AccountId,
            line: domain::TrailingStopLine,
        ) -> (Data, MemorySignalEvaluationRepository) {
            let data = Data::new(kr_sell_inputs(
                source,
                now,
                account.clone(),
                "17",
                Some("17"),
            ));
            let repository = MemorySignalEvaluationRepository::new(fixtures::assignments());
            repository.select_account(account.clone());
            repository
                .advance_calibration_head(fixtures::head(0))
                .expect("위치");
            let evaluation_bus = EventBusBuilder::default().build();
            submit_kr(&repository, &evaluation_bus, "task-old", "99", source);
            let ruled = RuledData {
                data: &data,
                rule: domain::SignalRule::Conditions(domain::RuleJudgement::from_parts(
                    domain::BuyRuleVerdict::Unmet,
                    Vec::new(),
                    domain::StopJudgement::Breached(line),
                )),
            };
            let evaluated = run(EvaluateSignals::new(&repository, &ruled, &evaluation_bus)
                .execute(
                    &source.row().instrument_id,
                    now,
                    BuySignalOccurrenceId::try_new("unused-stop").expect("ID"),
                ))
            .expect("손절 매도 평가");
            let application::EvaluateSignalOutcome::Applied { reason: None, .. } = evaluated else {
                panic!("손절 매도 신호 저장: {evaluated:?}")
            };
            (data, repository)
        }

        #[test]
        fn breached_trailing_stop_sell_signal_is_stored_and_drafted_as_a_sell_order() {
            let source = fixtures::master();
            let now = fixtures::day(60);
            let account = AccountId::new(4321);
            let line = domain::TrailingStopLine::new(fixtures::money("95", Currency::Krw));
            let (data, repository) = stop_sell_setup(&source, now, &account, line);
            let snapshot = run(repository.snapshot(&source.row().instrument_id)).expect("상태");
            let Some(application::StoredSignal { signal, .. }) = &snapshot.current else {
                panic!("저장된 신호 필요")
            };
            let domain::HistoricalSignal::Sell(_) = signal else {
                panic!("저장된 매도 신호 필요: {signal:?}")
            };
            assert_eq!(signal.basis(), &domain::SignalBasis::TrailingStop(line));
            let scheduler = Scheduler::default();
            let (bus, events) = event_bus();
            let id = proposal_id("stop-sell");
            let outcome = run(DraftProposal::new(
                &repository,
                &data,
                &scheduler,
                &testkit_ports::SteppedClock::new(now),
                &bus,
            )
            .execute(&source.row().instrument_id, &account, id.clone()))
            .expect("손절 매도 초안 실행");
            let DraftProposalOutcome::Created { proposal, .. } = outcome else {
                panic!("손절 매도 초안 생성: {outcome:?}")
            };
            assert_eq!(proposal.intent().side(), domain::OrderSide::Sell);
            assert_eq!(proposal.intent().terms(), kr_sell_terms("17", "99"));
            assert_eq!(
                events.read().expect("이벤트").as_slice(),
                &[domain::DomainEvent::ProposalCreated(id)]
            );
        }

        #[test]
        fn open_market_us_sell_draft_supports_regular_and_day_market() {
            let now = fixtures::day(60);
            let source = us_master(now);
            let account = AccountId::new(7777);
            let (data, repository) = us_sell_setup(&source, now, account.clone(), "12", Some("5"));
            let (bus, events) = event_bus();
            let id = proposal_id("us-sell-regular");
            let Ok(DraftProposalOutcome::Created { proposal, .. }) = run(DraftProposal::new(
                &repository,
                &data,
                &Scheduler::default(),
                &testkit_ports::SteppedClock::new(now),
                &bus,
            )
            .execute(&source.row().instrument_id, &account, id.clone())) else {
                panic!("미국 정규장 매도 초안")
            };
            assert_eq!(proposal.intent().terms(), us_sell_terms("5", "99"));
            assert_eq!(
                events.read().expect("이벤트").as_slice(),
                &[domain::DomainEvent::ProposalCreated(id)]
            );

            let base_us = fixtures::session(60, &Market::Us);
            let us_data =
                domain::SessionData::try_new(base_us.sessions()[0].session().interval(), None)
                    .expect("세션");
            let day_session = domain::MarketSession::try_new(
                base_us.date(),
                domain::SessionInformation::Us {
                    day_market: Some(us_data),
                    pre_market: None,
                    regular_market: None,
                    after_market: None,
                },
            )
            .expect("데이마켓");
            let (day_data, day_repo) = us_sell_setup(&source, now, account.clone(), "8", Some("8"));
            day_data.0.write().expect("입력").evaluation.calendars =
                calendars_with_day60(&Market::Us, &day_session, 59..=67);
            let (day_bus, _) = event_bus();
            let Ok(DraftProposalOutcome::Created {
                proposal: day_prop, ..
            }) = run(DraftProposal::new(
                &day_repo,
                &day_data,
                &Scheduler::default(),
                &testkit_ports::SteppedClock::new(now),
                &day_bus,
            )
            .execute(
                &source.row().instrument_id,
                &account,
                proposal_id("us-sell-day"),
            ))
            else {
                panic!("미국 데이마켓 매도 초안")
            };
            assert_eq!(day_prop.intent().terms(), us_sell_terms("8", "99"));
        }

        #[test]
        fn us_sell_draft_rejects_fractional_holding_and_sellable() {
            let now = fixtures::day(60);
            let source = us_master(now);
            let account = AccountId::new(7777);
            for (held, sellable, label) in [("10.5", "10", "frac-held"), ("10", "5.5", "frac-sell")]
            {
                let (data, repo) =
                    us_sell_setup(&source, now, account.clone(), held, Some(sellable));
                let (bus, events) = event_bus();
                let err = run(DraftProposal::new(
                    &repo,
                    &data,
                    &Scheduler::default(),
                    &testkit_ports::SteppedClock::new(now),
                    &bus,
                )
                .execute(&source.row().instrument_id, &account, proposal_id(label)))
                .expect_err("소수점 매도 거부");
                assert_eq!(
                    err,
                    DraftProposalError::SellQuantity(
                        domain::NoSellDraftQuantity::FractionalQuantityUnsupported
                    )
                );
                assert_eq!(repo.draft_attempts(), 0);
                assert!(events.read().expect("이벤트").is_empty());
            }
        }

        #[test]
        fn sell_draft_rejects_zero_sellable_without_discarding_signal() {
            let source = fixtures::master();
            let now = fixtures::day(60);
            let account = AccountId::new(4321);
            let (data, repo) = kr_sell_setup(&source, now, account.clone(), "17", Some("0"));
            let before = run(repo.snapshot(&source.row().instrument_id)).expect("신호");
            let (bus, events) = event_bus();
            let err = run(DraftProposal::new(
                &repo,
                &data,
                &Scheduler::default(),
                &testkit_ports::SteppedClock::new(now),
                &bus,
            )
            .execute(
                &source.row().instrument_id,
                &account,
                proposal_id("sell-zero"),
            ))
            .expect_err("매도가능수량 0 거부");
            assert_eq!(
                err,
                DraftProposalError::SellQuantity(domain::NoSellDraftQuantity::ZeroSellableQuantity)
            );
            assert_eq!(
                run(repo.snapshot(&source.row().instrument_id)).expect("보존"),
                before
            );
            assert_eq!(repo.draft_attempts(), 0);
            assert!(events.read().expect("이벤트").is_empty());
        }

        #[test]
        fn sell_draft_rejects_mismatched_and_pre_task_sellable() {
            let source = fixtures::master();
            let now = fixtures::day(60);
            let account = AccountId::new(4321);
            let (data, repo) = kr_sell_setup(&source, now, account.clone(), "17", Some("10"));
            let (bus, events) = event_bus();
            data.0.write().expect("입력").sellable_quantity =
                Some(kr_sell_fact(&source, AccountId::new(9999), "10", now));
            assert_eq!(
                run(DraftProposal::new(
                    &repo,
                    &data,
                    &Scheduler::default(),
                    &testkit_ports::SteppedClock::new(now),
                    &bus,
                )
                .execute(
                    &source.row().instrument_id,
                    &account,
                    proposal_id("sell-other-account"),
                ))
                .expect_err("계좌 불일치 거부"),
                DraftProposalError::SellQuantity(domain::NoSellDraftQuantity::DifferentFact)
            );
            let stale_time = fixtures::at(now.utc_seconds().as_i64().checked_sub(1).expect("과거"));
            data.0.write().expect("입력").sellable_quantity =
                Some(kr_sell_fact(&source, account.clone(), "10", stale_time));
            assert_eq!(
                run(DraftProposal::new(
                    &repo,
                    &data,
                    &Scheduler::default(),
                    &testkit_ports::SteppedClock::new(now),
                    &bus,
                )
                .execute(
                    &source.row().instrument_id,
                    &account,
                    proposal_id("sell-pre-task"),
                ))
                .expect_err("과제 이전 매도가능수량 거부"),
                DraftProposalError::SellQuantity(
                    domain::NoSellDraftQuantity::StaleSellableQuantity
                )
            );
            assert_eq!(repo.draft_attempts(), 0);
            assert!(events.read().expect("이벤트").is_empty());
        }

        #[test]
        fn same_instrument_and_account_reuses_unexpired_sell_draft() {
            let source = fixtures::master();
            let now = fixtures::day(60);
            let account = AccountId::new(4321);
            let (data, repository) = kr_sell_setup(&source, now, account.clone(), "17", Some("11"));
            let (bus, events) = event_bus();
            let first = proposal_id("sell-first");
            let Ok(DraftProposalOutcome::Created { .. }) = run(DraftProposal::new(
                &repository,
                &data,
                &Scheduler::default(),
                &testkit_ports::SteppedClock::new(now),
                &bus,
            )
            .execute(&source.row().instrument_id, &account, first.clone())) else {
                panic!("첫 매도 초안")
            };
            let Ok(DraftProposalOutcome::Existing { proposal_id: seen }) = run(DraftProposal::new(
                &repository,
                &data,
                &Scheduler::default(),
                &testkit_ports::SteppedClock::new(now),
                &bus,
            )
            .execute(
                &source.row().instrument_id,
                &account,
                proposal_id("sell-second"),
            )) else {
                panic!("기존 매도 초안 재사용")
            };
            assert_eq!(seen, first);
            assert_eq!(repository.draft_attempts(), 1);
            assert_eq!(events.read().expect("이벤트").len(), 1);
        }

        fn create_draft_at(
            repository: &MemorySignalEvaluationRepository,
            data: &Data,
            clock: &testkit_ports::SteppedClock,
            bus: &application::EventBus,
            target: (&InstrumentId, &AccountId, ProposalId),
        ) -> domain::Proposal<domain::Draft> {
            let outcome =
                run(
                    DraftProposal::new(repository, data, &Scheduler::default(), clock, bus)
                        .execute(target.0, target.1, target.2),
                )
                .expect("초안 생성");
            let DraftProposalOutcome::Created { proposal, .. } = outcome else {
                panic!("초안 생성이어야 한다")
            };
            *proposal
        }

        fn evaluate_kr(
            repository: &MemorySignalEvaluationRepository,
            data: &Data,
            source: &MasterInstrument,
            params: (&str, &str, &str, Timestamp),
        ) {
            let eval_bus = EventBusBuilder::default().build();
            submit_kr(repository, &eval_bus, params.0, params.1, source);
            run(EvaluateSignals::new(repository, data, &eval_bus).execute(
                &source.row().instrument_id,
                params.3,
                BuySignalOccurrenceId::try_new(params.2).expect("ID"),
            ))
            .expect("신호 평가");
        }

        #[test]
        fn buy_to_sell_reversal_supersedes_buy_draft_and_creates_sell_draft() {
            let source = fixtures::master();
            let now = fixtures::day(60);
            let account = AccountId::new(4321);
            let id_ref = &source.row().instrument_id;
            let clock = testkit_ports::SteppedClock::new(now);
            let buy_data = Data::new(market(&source, now));
            let buy_repo = seeded(&source, &buy_data);
            let (bus, events) = event_bus();
            let buy_id = proposal_id("rev-buy-1");
            assert_eq!(
                create_draft_at(
                    &buy_repo,
                    &buy_data,
                    &clock,
                    &bus,
                    (id_ref, &account, buy_id.clone())
                )
                .id(),
                &buy_id
            );
            *buy_data.0.write().expect("입력") =
                kr_sell_inputs(&source, now, account.clone(), "17", Some("11"));
            evaluate_kr(
                &buy_repo,
                &buy_data,
                &source,
                ("task-new", "1", "rev-to-sell", now),
            );
            let sell_id = proposal_id("rev-sell-1");
            let sell_prop = create_draft_at(
                &buy_repo,
                &buy_data,
                &clock,
                &bus,
                (id_ref, &account, sell_id.clone()),
            );
            assert_eq!(sell_prop.intent().terms(), kr_sell_terms("11", "99"));
            assert!(
                run(buy_repo.draft(&buy_id, &source))
                    .expect("매수 은닉")
                    .is_none()
            );
            assert!(
                run(buy_repo.draft(&sell_id, &source))
                    .expect("매도 조회")
                    .is_some()
            );
            assert_eq!(events.read().expect("이벤트").len(), 2);
        }

        #[test]
        fn sell_to_buy_reversal_supersedes_sell_draft_and_creates_buy_draft() {
            let source = fixtures::master();
            let now = fixtures::day(60);
            let account = AccountId::new(4321);
            let id_ref = &source.row().instrument_id;
            let clock = testkit_ports::SteppedClock::new(now);
            let (bus, events) = event_bus();
            let (sell_data, sell_repo) =
                kr_sell_setup(&source, now, account.clone(), "17", Some("11"));
            let initial_sell = proposal_id("rev-sell-2");
            assert_eq!(
                create_draft_at(
                    &sell_repo,
                    &sell_data,
                    &clock,
                    &bus,
                    (id_ref, &account, initial_sell.clone()),
                )
                .id(),
                &initial_sell
            );
            *sell_data.0.write().expect("입력") = market(&source, now);
            evaluate_kr(
                &sell_repo,
                &sell_data,
                &source,
                ("task-new", "99", "rev-to-buy", now),
            );
            let buy_prop = create_draft_at(
                &sell_repo,
                &sell_data,
                &clock,
                &bus,
                (id_ref, &account, proposal_id("rev-buy-2")),
            );
            assert_eq!(buy_prop.intent().side(), domain::OrderSide::Buy);
            assert!(
                run(sell_repo.draft(&initial_sell, &source))
                    .expect("매도 은닉")
                    .is_none()
            );
            assert_eq!(events.read().expect("이벤트").len(), 2);
        }

        #[test]
        fn account_switch_supersedes_old_sell_draft_and_rejects_stale_request() {
            let source = fixtures::master();
            let now = fixtures::day(60);
            let account_a = AccountId::new(4321);
            let account_b = AccountId::new(8888);
            let (data, repository) =
                kr_sell_setup(&source, now, account_a.clone(), "17", Some("11"));
            let (bus, _) = event_bus();
            let clock = testkit_ports::SteppedClock::new(now);
            let id_ref = &source.row().instrument_id;
            let draft_a = proposal_id("sell-acct-a");
            assert_eq!(
                create_draft_at(
                    &repository,
                    &data,
                    &clock,
                    &bus,
                    (id_ref, &account_a, draft_a.clone()),
                )
                .id(),
                &draft_a
            );

            repository.select_account(account_b.clone());
            data.0.write().expect("입력").sellable_quantity =
                Some(kr_sell_fact(&source, account_b.clone(), "9", now));
            let draft_b = proposal_id("sell-acct-b");
            let prop_b = create_draft_at(
                &repository,
                &data,
                &clock,
                &bus,
                (id_ref, &account_b, draft_b.clone()),
            );
            assert_eq!(prop_b.intent().terms(), kr_sell_terms("9", "99"));
            assert!(
                run(repository.draft(&draft_a, &source))
                    .expect("구 계좌 은닉")
                    .is_none()
            );

            let stale_err =
                run(
                    DraftProposal::new(&repository, &data, &Scheduler::default(), &clock, &bus)
                        .execute(id_ref, &account_a, proposal_id("sell-acct-a-late")),
                )
                .expect_err("지연 구 계좌 거부");
            assert_eq!(stale_err, DraftProposalError::AccountChanged);
            assert!(
                run(repository.draft(&draft_b, &source))
                    .expect("계좌 B 유지")
                    .is_some()
            );
        }

        #[test]
        fn account_switch_supersedes_old_sell_draft_even_when_new_account_fails() {
            let source = fixtures::master();
            let now = fixtures::day(60);
            let account_a = AccountId::new(4321);
            let account_b = AccountId::new(8888);
            let (data, repository) =
                kr_sell_setup(&source, now, account_a.clone(), "17", Some("11"));
            let (bus, _) = event_bus();
            let clock = testkit_ports::SteppedClock::new(now);
            let id_ref = &source.row().instrument_id;
            let draft_a = proposal_id("sell-acct-old");
            assert_eq!(
                create_draft_at(
                    &repository,
                    &data,
                    &clock,
                    &bus,
                    (id_ref, &account_a, draft_a.clone()),
                )
                .id(),
                &draft_a
            );

            repository.select_account(account_b.clone());
            data.0.write().expect("입력").sellable_quantity = None;
            assert_eq!(
                run(
                    DraftProposal::new(&repository, &data, &Scheduler::default(), &clock, &bus)
                        .execute(id_ref, &account_b, proposal_id("sell-acct-fail")),
                )
                .expect_err("신규 계좌 매도가능수량 미확인"),
                DraftProposalError::SellQuantity(
                    domain::NoSellDraftQuantity::SellableQuantityUnknown
                )
            );
            repository.select_account(account_a);
            assert!(
                run(repository.draft(&draft_a, &source))
                    .expect("구 계좌 초안 대체 확인")
                    .is_none()
            );
        }

        fn run_paired_sell(
            deps: (
                &MemorySignalEvaluationRepository,
                &PairedData<'_>,
                &Scheduler,
                &application::EventBus,
            ),
            target: (&InstrumentId, &AccountId, Timestamp),
            label: &str,
        ) -> Result<DraftProposalOutcome, DraftProposalError> {
            run(DraftProposal::new(
                deps.0,
                deps.1,
                deps.2,
                &testkit_ports::SteppedClock::new(target.2),
                deps.3,
            )
            .execute(target.0, target.1, proposal_id(label)))
        }

        #[test]
        fn concurrent_sell_drafts_for_one_instrument_create_and_emit_once() {
            let source = fixtures::master();
            let now = fixtures::day(60);
            let account = AccountId::new(4321);
            let (data, repository) = kr_sell_setup(&source, now, account.clone(), "17", Some("11"));
            let barrier = Barrier::new(2);
            let paired = PairedData::new(data.0.read().expect("입력").clone(), &barrier);
            let scheduler = Scheduler::default();
            let (bus, events) = event_bus();
            let deps = (&repository, &paired, &scheduler, &bus);
            let target = (&source.row().instrument_id, &account, now);
            let (first, second) = std::thread::scope(|scope| {
                let left = scope.spawn(|| run_paired_sell(deps, target, "sell-race-a"));
                let right = scope.spawn(|| run_paired_sell(deps, target, "sell-race-b"));
                (left.join().expect("좌"), right.join().expect("우"))
            });
            let (created_id, existing_id) = match (first.expect("좌"), second.expect("우")) {
                (
                    DraftProposalOutcome::Created { proposal, .. },
                    DraftProposalOutcome::Existing { proposal_id },
                )
                | (
                    DraftProposalOutcome::Existing { proposal_id },
                    DraftProposalOutcome::Created { proposal, .. },
                ) => (proposal.id().clone(), proposal_id),
                other => panic!("하나만 생성돼야 한다: {other:?}"),
            };
            assert_eq!(created_id, existing_id);
            assert_eq!(
                events.read().expect("이벤트").as_slice(),
                &[domain::DomainEvent::ProposalCreated(created_id)]
            );
        }

        #[test]
        fn pre_store_recheck_rejects_stale_holding_and_local_clock_rollback() {
            let source = fixtures::master();
            let t0 = fixtures::day(60);
            let t1 = fixtures::at(t0.utc_seconds().as_i64().checked_add(1).expect("1초"));
            let t58 = fixtures::at(t0.utc_seconds().as_i64().checked_add(58).expect("58초"));
            let t59 = fixtures::at(t0.utc_seconds().as_i64().checked_add(59).expect("59초"));
            let t61 = fixtures::at(t0.utc_seconds().as_i64().checked_add(61).expect("61초"));
            let account = AccountId::new(4321);

            let (data_h, repo_h) = kr_sell_setup(&source, t0, account.clone(), "17", Some("11"));
            let mut inputs_h = kr_sell_inputs(&source, t58, account.clone(), "17", Some("11"));
            inputs_h.evaluation.valuation =
                data_h.0.read().expect("입력").evaluation.valuation.clone();
            inputs_h.sellable_quantity = Some(kr_sell_fact(&source, account.clone(), "11", t58));
            *data_h.0.write().expect("입력") = inputs_h;
            let (bus, events) = event_bus();
            let clock_h = ScriptedClock::new([t58, t59, t59, t61], t61);
            assert_eq!(
                run(
                    DraftProposal::new(&repo_h, &data_h, &Scheduler::default(), &clock_h, &bus)
                        .execute(
                            &source.row().instrument_id,
                            &account,
                            proposal_id("stale-holding-pre-store"),
                        )
                )
                .expect_err("저장 직전 보유 60초 초과 거부"),
                DraftProposalError::SellQuantity(domain::NoSellDraftQuantity::StaleHolding)
            );
            assert_eq!(repo_h.draft_attempts(), 0);

            let (data_r, repo_r) = kr_sell_setup(&source, t0, account.clone(), "17", Some("11"));
            let clock_r = ScriptedClock::new([t0, t0, t1, t0], t0);
            assert_eq!(
                run(
                    DraftProposal::new(&repo_r, &data_r, &Scheduler::default(), &clock_r, &bus)
                        .execute(
                            &source.row().instrument_id,
                            &account,
                            proposal_id("sell-rollback"),
                        )
                )
                .expect_err("로컬 시계 역행 거부"),
                DraftProposalError::DraftStatus(domain::ProposalExecutionError::ClockRollback)
            );
            assert_eq!(repo_r.draft_attempts(), 0);
            assert!(events.read().expect("이벤트").is_empty());
        }

        #[test]
        fn pre_store_recheck_rejects_stale_sellable_quantity() {
            let source = fixtures::master();
            let t0 = fixtures::day(60);
            let t30 = fixtures::at(t0.utc_seconds().as_i64().checked_add(30).expect("30초"));
            let t58 = fixtures::at(t0.utc_seconds().as_i64().checked_add(58).expect("58초"));
            let t59 = fixtures::at(t0.utc_seconds().as_i64().checked_add(59).expect("59초"));
            let t61 = fixtures::at(t0.utc_seconds().as_i64().checked_add(61).expect("61초"));
            let account = AccountId::new(4321);
            let (data_s, repo_s) = kr_sell_setup(&source, t0, account.clone(), "17", Some("11"));
            let mut inputs_s = kr_sell_inputs(&source, t58, account.clone(), "17", Some("11"));
            let holding_30 = domain::Holding::new(
                source.order_instrument().expect("종목"),
                fixtures::quantity("17"),
                domain::AcquisitionPrice::try_new(fixtures::money("87", Currency::Krw))
                    .expect("매입가"),
                domain::HoldingObservation::new(Some(fixtures::price("100")), None, t30),
            )
            .expect("보유");
            let raw_30 = domain::Portfolio::new(
                vec![holding_30],
                domain::BuyingPower::new(fixtures::money("10000", Currency::Krw), t30),
                domain::BuyingPower::new(fixtures::money("0", Currency::Usd), t30),
            )
            .expect("포트");
            inputs_s.evaluation.valuation = Some(raw_30.evaluate(None));
            inputs_s
                .evaluation
                .restoration
                .as_mut()
                .expect("복원")
                .portfolio = Some(raw_30);
            inputs_s.sellable_quantity = Some(kr_sell_fact(&source, account.clone(), "11", t0));
            *data_s.0.write().expect("입력") = inputs_s;
            let (bus, events) = event_bus();
            let clock_s = ScriptedClock::new([t58, t59, t59, t61], t61);
            assert_eq!(
                run(
                    DraftProposal::new(&repo_s, &data_s, &Scheduler::default(), &clock_s, &bus)
                        .execute(
                            &source.row().instrument_id,
                            &account,
                            proposal_id("stale-sellable-pre-store"),
                        )
                )
                .expect_err("저장 직전 매도가능수량 60초 초과 거부"),
                DraftProposalError::SellQuantity(
                    domain::NoSellDraftQuantity::StaleSellableQuantity
                )
            );
            assert_eq!(repo_s.draft_attempts(), 0);
            assert!(events.read().expect("이벤트").is_empty());
        }

        #[test]
        fn sell_draft_succeeds_after_fresh_holding_requery_and_rejects_drift_or_stale() {
            let source = fixtures::master();
            let t0 = fixtures::day(60);
            let t5 = fixtures::at(t0.utc_seconds().as_i64().checked_add(5).expect("5초"));
            let t61 = fixtures::at(t0.utc_seconds().as_i64().checked_add(61).expect("61초"));
            let account = AccountId::new(4321);
            let id_ref = &source.row().instrument_id;

            let (data, repo) = kr_sell_setup(&source, t0, account.clone(), "17", Some("11"));
            *data.0.write().expect("최신 잔고 재조회") =
                kr_sell_inputs(&source, t5, account.clone(), "17", Some("11"));
            let (bus, events) = event_bus();
            let created = create_draft_at(
                &repo,
                &data,
                &testkit_ports::SteppedClock::new(t5),
                &bus,
                (id_ref, &account, proposal_id("sell-requery-ok")),
            );
            assert_eq!(created.intent().terms(), kr_sell_terms("11", "99"));
            assert_eq!(events.read().expect("이벤트").len(), 1);

            let (drift_data, drift_repo) =
                kr_sell_setup(&source, t0, account.clone(), "17", Some("11"));
            *drift_data.0.write().expect("보유 변동") =
                kr_sell_inputs(&source, t5, account.clone(), "15", Some("11"));
            assert_eq!(
                run(DraftProposal::new(
                    &drift_repo,
                    &drift_data,
                    &Scheduler::default(),
                    &testkit_ports::SteppedClock::new(t5),
                    &bus,
                )
                .execute(id_ref, &account, proposal_id("sell-qty-drift")))
                .expect_err("보유 수량 변동 거부"),
                DraftProposalError::SignalChanged
            );

            let (stale_data, stale_repo) =
                kr_sell_setup(&source, t0, account.clone(), "17", Some("11"));
            let mut stale_inputs = kr_sell_inputs(&source, t61, account.clone(), "17", Some("11"));
            stale_inputs.evaluation.valuation = stale_data
                .0
                .read()
                .expect("기존 평가")
                .evaluation
                .valuation
                .clone();
            *stale_data.0.write().expect("오래된 보유 유지") = stale_inputs;
            assert_eq!(
                run(DraftProposal::new(
                    &stale_repo,
                    &stale_data,
                    &Scheduler::default(),
                    &testkit_ports::SteppedClock::new(t61),
                    &bus,
                )
                .execute(id_ref, &account, proposal_id("sell-stale-old-holding")))
                .expect_err("60초 초과 옛 보유 거부"),
                DraftProposalError::SignalUnavailable(domain::NoSignalReason::Unavailable(
                    domain::SignalUnavailable::StaleHolding
                ))
            );
        }

        #[test]
        fn expired_sell_draft_keeps_signal_and_rebuilds_with_fresh_holding() {
            let source = fixtures::master();
            let t0 = fixtures::day(60);
            let t601 = fixtures::at(t0.utc_seconds().as_i64().checked_add(601).expect("601초"));
            let account = AccountId::new(4321);
            let id_ref = &source.row().instrument_id;

            let (data, repo) = kr_sell_setup(&source, t0, account.clone(), "17", Some("11"));
            let (bus, events) = event_bus();
            let first = proposal_id("sell-exp-1");
            assert_eq!(
                create_draft_at(
                    &repo,
                    &data,
                    &testkit_ports::SteppedClock::new(t0),
                    &bus,
                    (id_ref, &account, first.clone()),
                )
                .id(),
                &first
            );
            *data.0.write().expect("만료 후 최신 입력") =
                kr_sell_inputs(&source, t601, account.clone(), "17", Some("9"));
            let second = proposal_id("sell-exp-2");
            let rebuilt = create_draft_at(
                &repo,
                &data,
                &testkit_ports::SteppedClock::new(t601),
                &bus,
                (id_ref, &account, second.clone()),
            );
            assert_eq!(rebuilt.intent().terms(), kr_sell_terms("9", "99"));
            assert!(
                run(repo.draft(&first, &source))
                    .expect("만료 초안 은닉")
                    .is_none()
            );
            assert!(
                run(repo.draft(&second, &source))
                    .expect("재생성 초안 조회")
                    .is_some()
            );
            assert_eq!(events.read().expect("이벤트").len(), 2);
        }

        fn kr_regular_opening_at(t_open: Timestamp) -> Vec<domain::MarketCalendar> {
            let t_end = fixtures::at(
                t_open
                    .utc_seconds()
                    .as_i64()
                    .checked_add(3600)
                    .expect("종료"),
            );
            let data = domain::SessionData::try_new(
                domain::TimeInterval::try_new(t_open, t_end).expect("구간"),
                None,
            )
            .expect("세션");
            let session = domain::MarketSession::try_new(
                fixtures::session(60, &Market::Kr).date(),
                domain::SessionInformation::Kr {
                    pre_market: None,
                    regular_market: Some(data),
                    after_market: None,
                },
            )
            .expect("개장 세션");
            calendars_with_day60(&Market::Kr, &session, 60..=66)
        }

        #[test]
        fn closed_to_open_market_sell_signal_creates_draft_with_fresh_holding() {
            let source = fixtures::master();
            let t0 = fixtures::day(60);
            let t_open = fixtures::at(t0.utc_seconds().as_i64().checked_add(120).expect("개장"));
            let account = AccountId::new(4321);
            let id_ref = &source.row().instrument_id;
            let open_calendars = kr_regular_opening_at(t_open);
            let (closed_data, closed_repo) =
                kr_sell_setup(&source, t0, account.clone(), "17", Some("11"));
            closed_data
                .0
                .write()
                .expect("닫힘 캘린더")
                .evaluation
                .calendars = open_calendars.clone();
            let (closed_bus, closed_events) = event_bus();
            let Ok(DraftProposalOutcome::MarketClosed) = run(DraftProposal::new(
                &closed_repo,
                &closed_data,
                &Scheduler::default(),
                &testkit_ports::SteppedClock::new(t0),
                &closed_bus,
            )
            .execute(id_ref, &account, proposal_id("sell-before-open"))) else {
                panic!("개장 전 닫힘")
            };
            let mut open_inputs =
                kr_sell_inputs(&source, t_open, account.clone(), "17", Some("11"));
            open_inputs.evaluation.calendars = open_calendars;
            *closed_data.0.write().expect("개장 후 최신 입력") = open_inputs;
            let opened = create_draft_at(
                &closed_repo,
                &closed_data,
                &testkit_ports::SteppedClock::new(t_open),
                &closed_bus,
                (id_ref, &account, proposal_id("sell-after-open")),
            );
            assert_eq!(opened.intent().terms(), kr_sell_terms("11", "99"));
            assert_eq!(closed_events.read().expect("이벤트").len(), 1);
        }

        fn kr_sell_setup_at(
            source: &MasterInstrument,
            at: Timestamp,
            account: AccountId,
            held: &str,
            sellable: Option<&str>,
        ) -> (Data, MemorySignalEvaluationRepository) {
            let data = Data::new(kr_sell_inputs(source, at, account.clone(), held, sellable));
            let repository = MemorySignalEvaluationRepository::new(fixtures::assignments());
            repository.select_account(account);
            repository
                .advance_calibration_head(fixtures::head(0))
                .expect("위치");
            let eval_bus = EventBusBuilder::default().build();
            submit_kr(&repository, &eval_bus, "task-old", "1", source);
            run(EvaluateSignals::new(&repository, &data, &eval_bus).execute(
                &source.row().instrument_id,
                at,
                BuySignalOccurrenceId::try_new("unused-at").expect("ID"),
            ))
            .expect("시각 매도 평가");
            (data, repository)
        }

        #[test]
        fn sell_draft_rejects_regressed_holding_observation_in_reassessment() {
            let source = fixtures::master();
            let t0 = fixtures::day(60);
            let t5 = fixtures::at(t0.utc_seconds().as_i64().checked_add(5).expect("5초"));
            let t10 = fixtures::at(t0.utc_seconds().as_i64().checked_add(10).expect("10초"));
            let account = AccountId::new(4321);
            let id_ref = &source.row().instrument_id;
            let (data, repository) =
                kr_sell_setup_at(&source, t10, account.clone(), "17", Some("11"));
            let mut older = kr_sell_inputs(&source, t10, account.clone(), "17", Some("11"));
            let old_holding = domain::Holding::new(
                source.order_instrument().expect("종목"),
                fixtures::quantity("17"),
                domain::AcquisitionPrice::try_new(fixtures::money("87", Currency::Krw))
                    .expect("매입가"),
                domain::HoldingObservation::new(Some(fixtures::price("100")), None, t5),
            )
            .expect("과거 보유");
            let old_portfolio = domain::Portfolio::new(
                vec![old_holding],
                domain::BuyingPower::new(fixtures::money("10000", Currency::Krw), t5),
                domain::BuyingPower::new(fixtures::money("0", Currency::Usd), t5),
            )
            .expect("포트");
            older.evaluation.valuation = Some(old_portfolio.evaluate(None));
            older
                .evaluation
                .restoration
                .as_mut()
                .expect("복원")
                .portfolio = Some(old_portfolio);
            *data.0.write().expect("과거 보유 주입") = older;
            let (bus, events) = event_bus();
            assert_eq!(
                run(DraftProposal::new(
                    &repository,
                    &data,
                    &Scheduler::default(),
                    &testkit_ports::SteppedClock::new(t10),
                    &bus,
                )
                .execute(id_ref, &account, proposal_id("sell-regressed-holding")))
                .expect_err("신호 관측 이전 보유 거부"),
                DraftProposalError::SignalChanged
            );
            assert_eq!(repository.draft_attempts(), 0);
            assert!(events.read().expect("이벤트").is_empty());
        }

        #[test]
        fn sell_draft_preserves_signal_in_closed_and_unknown_market() {
            let source = fixtures::master();
            let now = fixtures::day(60);
            let account = AccountId::new(4321);
            let (data, repository) = kr_sell_setup(&source, now, account.clone(), "17", Some("11"));
            let (bus, events) = event_bus();
            let closed = fixtures::at(now.utc_seconds().as_i64().checked_add(3601).expect("닫힘"));
            let Ok(DraftProposalOutcome::MarketClosed) = run(DraftProposal::new(
                &repository,
                &data,
                &Scheduler::default(),
                &testkit_ports::SteppedClock::new(closed),
                &bus,
            )
            .execute(
                &source.row().instrument_id,
                &account,
                proposal_id("sell-closed"),
            )) else {
                panic!("닫힌 장 매도")
            };
            data.0.write().expect("입력").evaluation.calendars.clear();
            assert_eq!(
                run(DraftProposal::new(
                    &repository,
                    &data,
                    &Scheduler::default(),
                    &testkit_ports::SteppedClock::new(now),
                    &bus,
                )
                .execute(
                    &source.row().instrument_id,
                    &account,
                    proposal_id("sell-unknown"),
                ))
                .expect_err("불명 장 거부"),
                DraftProposalError::MarketUnknown
            );
            assert_eq!(repository.draft_attempts(), 0);
            assert!(events.read().expect("이벤트").is_empty());
        }

        #[test]
        fn sell_draft_creates_in_kr_pre_market_and_hides_on_head_advance() {
            let source = fixtures::master();
            let now = fixtures::day(60);
            let account = AccountId::new(4321);
            let (data, repository) = kr_sell_setup(&source, now, account.clone(), "17", Some("11"));
            let base_kr = fixtures::session(60, &Market::Kr);
            let kr_data =
                domain::SessionData::try_new(base_kr.sessions()[0].session().interval(), None)
                    .expect("국내 세션");
            let pre = domain::MarketSession::try_new(
                base_kr.date(),
                domain::SessionInformation::Kr {
                    pre_market: Some(kr_data),
                    regular_market: None,
                    after_market: None,
                },
            )
            .expect("프리마켓");
            data.0.write().expect("입력").evaluation.calendars =
                calendars_with_day60(&Market::Kr, &pre, 60..=66);
            let (bus, events) = event_bus();
            let ext_id = proposal_id("sell-kr-pre");
            let Ok(DraftProposalOutcome::Created { .. }) = run(DraftProposal::new(
                &repository,
                &data,
                &Scheduler::default(),
                &testkit_ports::SteppedClock::new(now),
                &bus,
            )
            .execute(&source.row().instrument_id, &account, ext_id.clone())) else {
                panic!("프리마켓 매도 초안")
            };
            assert!(
                run(repository.draft(&ext_id, &source))
                    .expect("조회")
                    .is_some()
            );
            repository
                .advance_calibration_head(fixtures::head(1))
                .expect("보정 전진");
            assert!(
                run(repository.draft(&ext_id, &source))
                    .expect("전진 후 은닉")
                    .is_none()
            );
            assert_eq!(events.read().expect("이벤트").len(), 1);
        }

        fn liquidation_candle(instrument_id: &InstrumentId, day_idx: i64) -> domain::Candle {
            let text = if day_idx % 2 == 0 { "100" } else { "102" };
            let px = fixtures::price(text);
            let midnight = fixtures::local(fixtures::at(
                fixtures::day(day_idx)
                    .utc_seconds()
                    .as_i64()
                    .checked_sub(32_400)
                    .expect("자정"),
            ));
            domain::Candle::try_new(
                instrument_id.clone(),
                domain::CandleTime::try_new(midnight, domain::CandlePeriod::Daily)
                    .expect("일봉 시각"),
                domain::PriceAdjustment::Adjusted(domain::AdjustmentBasis::new(fixtures::day(61))),
                domain::Ohlcv::try_new(px, px, px, px, fixtures::quantity("13")).expect("OHLCV"),
                domain::CandleObservation::new(fixtures::day(61), domain::CandleStatus::Finalized),
            )
            .expect("봉")
        }

        fn liquidation_task_and_evidence(
            liq: &MasterInstrument,
            now: Timestamp,
        ) -> (domain::CostEligibleTask, domain::StoredEstimateEvidence) {
            let candles: Vec<_> = (0_i64..61)
                .map(|day_idx| liquidation_candle(&liq.row().instrument_id, day_idx))
                .collect();
            let sell_ref = liq
                .price_observation_for(
                    domain::OrderSide::Sell,
                    fixtures::price("100"),
                    fixtures::local(now),
                )
                .expect("매도 시세");
            let task = domain::EstimateTask::create(
                domain::EstimateContext::new(sell_ref, now),
                domain::Volatility::calculate(&candles).expect("변동성"),
                domain::Horizon::new(domain::HorizonSelection::FewDays),
                domain::HoursPermission::default(),
                domain::RiskAppetite::Neutral,
            )
            .expect("과제");
            let zero = domain::CostRate::try_new(fixtures::ratio("0")).expect("비용");
            let maturity = fixtures::at(
                fixtures::day(65)
                    .utc_seconds()
                    .as_i64()
                    .checked_add(3600)
                    .expect("만기"),
            );
            let period =
                domain::EstimateCostPeriod::from_calendar_result(&task, maturity).expect("기간");
            let cost = domain::TradeCost::from_facts(
                Some(domain::CommissionRateFact::from_commissions_result(
                    Market::Kr,
                    zero,
                    domain::CommissionValidity::try_new(None, None).expect("유효"),
                )),
                Some(domain::TradeTaxFact::from_schedule_result(
                    Market::Kr,
                    zero,
                    zero,
                )),
                period,
            )
            .expect("비용");
            let eligible = domain::CostEligibleTask::assess(task.clone(), &cost).expect("적격");
            let stored_est = domain::EstimateRestoreEvidence {
                master: liq.row().clone(),
                side: domain::OrderSide::Sell,
                candles,
                reference_price: fixtures::price("100"),
                reference_at: fixtures::local(now),
                task_at: now,
                horizon: domain::Horizon::new(domain::HorizonSelection::FewDays),
                permission: domain::HoursPermissionState::Disabled,
                appetite: domain::RiskAppetite::Neutral,
            }
            .capture(&task, liq)
            .expect("정리매매 과제 근거");
            (eligible, stored_est)
        }

        fn submit_eligible_sell(
            repo: &MemorySignalEvaluationRepository,
            bus: &application::EventBus,
            instrument_id: &InstrumentId,
            eligible: &domain::CostEligibleTask,
            task_label: &str,
        ) {
            let part = domain::ModelIdentityPart::try_new("model-v1").expect("모델");
            let prompt_hash = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";
            run(SubmitEstimate::new(repo, bus).execute(
                &fixtures::run_id(),
                vec![application::EstimateSubmissionInput {
                    task_id: fixtures::task_id(task_label),
                    submission: fixtures::submission(eligible, "1"),
                    narrative: domain::EstimateNarrative {
                        rationale: domain::UntrustedText::try_new("근거").expect("근거"),
                        counterargument: domain::UntrustedText::try_new("반론").expect("반론"),
                    },
                    metadata: domain::EstimateMetadata {
                        effort: application::ReasoningEffort::High,
                        cli_version: part.clone(),
                        prompt: domain::EstimatePrompt {
                            id: domain::ScorecardPromptId::try_new("prompt").expect("ID"),
                            version: part,
                            hash: domain::PromptHash::try_new(prompt_hash).expect("해시"),
                        },
                        evidence_bundle: domain::EvidenceBundleId::try_new("bundle-liq")
                            .expect("묶음"),
                    },
                }],
            ))
            .expect("제출");
            let snap = run(repo.snapshot(instrument_id)).expect("스냅숏");
            repo.save_sources(
                snap.submission.expect("과제"),
                application::SignalSourceFacts {
                    items: vec![fixtures::item()],
                    disclosures: vec![],
                    tools: vec![],
                },
            );
        }

        fn kr_liquidation_setup(
            now: Timestamp,
            account: AccountId,
        ) -> (MasterInstrument, Data, MemorySignalEvaluationRepository) {
            let base = fixtures::master();
            let mut liq_row = base.row().clone();
            liq_row.korean_detail.as_mut().expect("국내").liquidation =
                domain::LiquidationTrading::Liquidation;
            let liq = MasterInstrument::try_new(liq_row).expect("정리매매");
            let (eligible, stored_est) = liquidation_task_and_evidence(&liq, now);
            let mut facts = kr_sell_inputs(&base, now, account.clone(), "17", Some("11"));
            facts.master = liq.clone();
            facts.evaluation.target_price = Some(
                liq.price_observation_for(
                    domain::OrderSide::Sell,
                    fixtures::price("100"),
                    fixtures::local(now),
                )
                .expect("정리매매 시세"),
            );
            facts.evaluation.security = domain::MasterInstrumentFacts::try_new(vec![liq.clone()])
                .expect("마스터")
                .policy_security_facts();
            let basis = facts.evaluation.restoration.as_mut().expect("복원");
            basis.master = liq.clone();
            basis.estimate = stored_est;
            let data = Data::new(facts);
            let assignments = domain::EstimateAssignments::default()
                .issue(
                    fixtures::task_id("task-liq"),
                    fixtures::run_id(),
                    eligible.clone(),
                )
                .expect("발급");
            let repo = MemorySignalEvaluationRepository::new(assignments);
            repo.select_account(account);
            repo.advance_calibration_head(fixtures::head(0))
                .expect("위치");
            let bus = EventBusBuilder::default().build();
            submit_eligible_sell(&repo, &bus, &liq.row().instrument_id, &eligible, "task-liq");
            run(EvaluateSignals::new(&repo, &data, &bus).execute(
                &liq.row().instrument_id,
                now,
                BuySignalOccurrenceId::try_new("unused-liq").expect("ID"),
            ))
            .expect("정리매매 매도 평가");
            (liq, data, repo)
        }

        #[test]
        fn sell_draft_allows_liquidation_trading_and_rejects_suspended_master() {
            let source = fixtures::master();
            let now = fixtures::day(60);
            let account = AccountId::new(4321);
            let (liq, data, repository) = kr_liquidation_setup(now, account.clone());
            let (bus, _) = event_bus();
            let liq_id = proposal_id("sell-liquidation");
            let Ok(DraftProposalOutcome::Created { proposal, .. }) = run(DraftProposal::new(
                &repository,
                &data,
                &Scheduler::default(),
                &testkit_ports::SteppedClock::new(now),
                &bus,
            )
            .execute(&liq.row().instrument_id, &account, liq_id.clone())) else {
                panic!("정리매매 매도 허용")
            };
            assert_eq!(proposal.intent().terms(), kr_sell_terms("11", "99"));
            assert!(
                run(repository.draft(&liq_id, &liq))
                    .expect("정리매매 복원 조회")
                    .is_some()
            );

            let (sus_data, sus_repo) =
                kr_sell_setup(&source, now, account.clone(), "17", Some("11"));
            let mut sus_row = source.row().clone();
            sus_row.korean_detail.as_mut().expect("국내").krx =
                domain::TradingSuspension::Suspended;
            sus_data.0.write().expect("입력").master =
                MasterInstrument::try_new(sus_row).expect("거래정지");
            let err = run(DraftProposal::new(
                &sus_repo,
                &sus_data,
                &Scheduler::default(),
                &testkit_ports::SteppedClock::new(now),
                &bus,
            )
            .execute(
                &source.row().instrument_id,
                &account,
                proposal_id("sell-suspended"),
            ))
            .expect_err("거래정지 매도 거부");
            let DraftProposalError::Master(_) = err else {
                panic!("마스터 오류여야 한다: {err:?}")
            };
            assert_eq!(sus_repo.draft_attempts(), 0);
        }

        #[test]
        fn buy_signal_reassessment_rejects_changed_buy_limit() {
            let source = fixtures::master();
            let now = fixtures::day(60);
            let data = Data::new(market(&source, now));
            let repository = seeded(&source, &data);
            let updated_portfolio = domain::Portfolio::new(
                vec![],
                domain::BuyingPower::new(fixtures::money("20000", Currency::Krw), now),
                domain::BuyingPower::new(fixtures::money("0", Currency::Usd), now),
            )
            .expect("포트")
            .evaluate(None);
            data.0.write().expect("입력").evaluation.valuation = Some(updated_portfolio);
            let (bus, events) = event_bus();
            let err = run(DraftProposal::new(
                &repository,
                &data,
                &Scheduler::default(),
                &testkit_ports::SteppedClock::new(now),
                &bus,
            )
            .execute(
                &source.row().instrument_id,
                &AccountId::new(4321),
                proposal_id("buy-limit-changed"),
            ))
            .expect_err("매수 한도 변경 거부");
            let DraftProposalError::SignalChanged = err else {
                panic!("SignalChanged여야 한다: {err:?}")
            };
            assert_eq!(repository.draft_attempts(), 0);
            assert!(events.read().expect("이벤트").is_empty());
        }

        #[test]
        fn sell_draft_allows_parallel_sellable_after_stored_signal_and_rejects_pre_stored() {
            let source = fixtures::master();
            let t0 = fixtures::day(60);
            let t_prev = fixtures::at(t0.utc_seconds().as_i64().checked_add(9).expect("9초"));
            let t_sig = fixtures::at(t0.utc_seconds().as_i64().checked_add(10).expect("10초"));
            let t_eval = fixtures::at(t0.utc_seconds().as_i64().checked_add(15).expect("15초"));
            let t_sellable =
                fixtures::at(t0.utc_seconds().as_i64().checked_add(119).expect("119초"));
            let t_open = fixtures::at(t0.utc_seconds().as_i64().checked_add(120).expect("120초"));
            let account = AccountId::new(4321);
            let id_ref = &source.row().instrument_id;

            let (data, repo) = kr_sell_setup(&source, t0, account.clone(), "17", Some("11"));
            let mut parallel = kr_sell_inputs(&source, t_open, account.clone(), "17", Some("11"));
            parallel.sellable_quantity =
                Some(kr_sell_fact(&source, account.clone(), "11", t_sellable));
            *data.0.write().expect("병렬 조회 입력") = parallel;
            let (bus, _) = event_bus();
            let created = create_draft_at(
                &repo,
                &data,
                &testkit_ports::SteppedClock::new(t_open),
                &bus,
                (id_ref, &account, proposal_id("sell-parallel-ok")),
            );
            assert_eq!(created.intent().terms(), kr_sell_terms("11", "99"));

            let (data_pre, repo_pre) =
                kr_sell_setup_at(&source, t_sig, account.clone(), "17", Some("11"));
            let mut stale_pre = kr_sell_inputs(&source, t_eval, account.clone(), "17", Some("11"));
            stale_pre.sellable_quantity =
                Some(kr_sell_fact(&source, account.clone(), "11", t_prev));
            *data_pre.0.write().expect("저장 신호 이전 매도가능") = stale_pre;
            assert_eq!(
                run(DraftProposal::new(
                    &repo_pre,
                    &data_pre,
                    &Scheduler::default(),
                    &testkit_ports::SteppedClock::new(t_eval),
                    &bus,
                )
                .execute(id_ref, &account, proposal_id("sell-pre-stored")))
                .expect_err("저장 신호 이전 매도가능 거부"),
                DraftProposalError::SellQuantity(
                    domain::NoSellDraftQuantity::StaleSellableQuantity
                )
            );
            assert_eq!(repo_pre.draft_attempts(), 0);
        }

        fn sell_non_tradable_masters(base: &MasterInstrument) -> Vec<MasterInstrument> {
            let mut suspended = base.row().clone();
            suspended.korean_detail.as_mut().expect("국내").krx =
                domain::TradingSuspension::Suspended;
            let mut delisted = base.row().clone();
            delisted.listing_status = domain::ListingStatus::Delisted;
            let mut scheduled = base.row().clone();
            scheduled.listing_status = domain::ListingStatus::Scheduled;
            let mut unknown_type = base.row().clone();
            unknown_type.security_type = domain::MasterSecurityType::from_code(
                domain::MasterCode::try_new("UNKNOWN_SEC").expect("유형"),
            );
            let mut missing_detail = base.row().clone();
            missing_detail.korean_detail = None;
            [suspended, delisted, scheduled, unknown_type, missing_detail]
                .into_iter()
                .map(|row| MasterInstrument::try_new(row).expect("비거래 마스터"))
                .collect()
        }

        fn assert_blocked_sell_master_rejected(
            source: &MasterInstrument,
            blocked: &MasterInstrument,
            stale_check: application::DraftCheck<'_>,
            valid: (
                &domain::Proposal<domain::Draft>,
                &domain::DraftRestoreEvidence,
            ),
        ) {
            let now = stale_check.at;
            let account = stale_check.account;
            let inst = &source.row().instrument_id;
            let integrity = application::SystemPortError::new(
                application::SystemPort::Repository,
                application::SystemFailure::RepositoryIntegrity,
            );
            let (data, repo) = kr_sell_setup(source, now, account.clone(), "17", Some("11"));
            let snap = run(repo.snapshot(inst)).expect("스냅숏");
            repo.save_master(blocked.clone());
            assert_eq!(
                run(repo.current_draft(inst, &snap, stale_check)),
                Err(integrity)
            );
            assert_eq!(
                run(repo.store_current_draft(
                    inst,
                    &snap,
                    application::DraftStoreCandidate {
                        proposal: valid.0,
                        evidence: valid.1,
                    },
                    stale_check,
                )),
                Err(integrity)
            );
            let (bus, _) = event_bus();
            let err = run(DraftProposal::new(
                &repo,
                &data,
                &Scheduler::default(),
                &testkit_ports::SteppedClock::new(now),
                &bus,
            )
            .execute(inst, account, proposal_id("sell-stale-master")))
            .expect_err("저장소 비거래 전환 거부");
            assert_eq!(err, DraftProposalError::Storage(integrity));
        }

        #[test]
        fn sell_draft_fails_closed_when_stored_master_becomes_non_tradable() {
            let source = fixtures::master();
            let now = fixtures::day(60);
            let account = AccountId::new(4321);
            let inst = &source.row().instrument_id;
            let integrity = application::SystemPortError::new(
                application::SystemPort::Repository,
                application::SystemFailure::RepositoryIntegrity,
            );
            let obs = source
                .price_observation(fixtures::price("100"), fixtures::local(now))
                .expect("시세");
            let stale_check = application::DraftCheck {
                account: &account,
                at: now,
                observation: &obs,
                master: &source,
            };
            let (cand_data, cand_repo) =
                kr_sell_setup(&source, now, account.clone(), "17", Some("11"));
            let (bus, _) = event_bus();
            let valid_id = proposal_id("sell-master-valid");
            let valid_prop = create_draft_at(
                &cand_repo,
                &cand_data,
                &testkit_ports::SteppedClock::new(now),
                &bus,
                (inst, &account, valid_id.clone()),
            );
            let valid_ev = draft_evidence(&source, &valid_prop);
            let active_snap = run(cand_repo.snapshot(inst)).expect("스냅숏");
            for blocked in sell_non_tradable_masters(&source) {
                assert_blocked_sell_master_rejected(
                    &source,
                    &blocked,
                    stale_check,
                    (&valid_prop, &valid_ev),
                );
                cand_repo.save_master(blocked);
                assert_eq!(
                    run(cand_repo.draft(&valid_id, &source)).expect_err("낡은 조회 거부"),
                    integrity
                );
                assert_eq!(
                    run(cand_repo.current_draft(inst, &active_snap, stale_check)),
                    Err(integrity)
                );
            }
        }

        #[test]
        fn sell_absent_read_fails_closed_for_caller_blocked_or_other_master() {
            let source = fixtures::master();
            let now = fixtures::day(60);
            let account = AccountId::new(4321);
            let inst = &source.row().instrument_id;
            let integrity = application::SystemPortError::new(
                application::SystemPort::Repository,
                application::SystemFailure::RepositoryIntegrity,
            );
            let obs = source
                .price_observation(fixtures::price("100"), fixtures::local(now))
                .expect("시세");
            let (_, absent_repo) = kr_sell_setup(&source, now, account.clone(), "17", Some("11"));
            let absent_snap = run(absent_repo.snapshot(inst)).expect("스냅숏");
            for blocked in sell_non_tradable_masters(&source)
                .into_iter()
                .chain(std::iter::once(fixtures::other_master()))
            {
                let blocked_check = application::DraftCheck {
                    account: &account,
                    at: now,
                    observation: &obs,
                    master: &blocked,
                };
                assert_eq!(
                    run(absent_repo.current_draft(inst, &absent_snap, blocked_check)),
                    Err(integrity)
                );
            }
        }

        #[test]
        fn sell_draft_rejects_missing_and_mismatched_restoration_evidence() {
            let source = fixtures::master();
            let now = fixtures::day(60);
            let account = AccountId::new(4321);
            let inst = &source.row().instrument_id;
            let (bus, events) = event_bus();

            let (missing_data, missing_repo) =
                kr_sell_setup(&source, now, account.clone(), "17", Some("11"));
            missing_data
                .0
                .write()
                .expect("근거 제거")
                .evaluation
                .restoration = None;
            assert_eq!(
                run(DraftProposal::new(
                    &missing_repo,
                    &missing_data,
                    &Scheduler::default(),
                    &testkit_ports::SteppedClock::new(now),
                    &bus,
                )
                .execute(inst, &account, proposal_id("sell-no-restoration")))
                .expect_err("복원 근거 누락 거부"),
                DraftProposalError::Evaluation(
                    application::EvaluateSignalError::RestorationUnavailable
                )
            );
            assert_eq!(missing_repo.draft_attempts(), 0);

            let (bad_data, bad_repo) =
                kr_sell_setup(&source, now, account.clone(), "17", Some("11"));
            bad_data
                .0
                .write()
                .expect("타 종목 근거")
                .evaluation
                .restoration
                .as_mut()
                .expect("복원")
                .estimate = kr_stored_estimate(&fixtures::other_master());
            let err = run(DraftProposal::new(
                &bad_repo,
                &bad_data,
                &Scheduler::default(),
                &testkit_ports::SteppedClock::new(now),
                &bus,
            )
            .execute(inst, &account, proposal_id("sell-wrong-estimate")))
            .expect_err("추정 근거 불일치 거부");
            let DraftProposalError::Restoration(domain::DraftRestoreError::Estimate(_)) = err
            else {
                panic!("추정 근거 오류여야 한다: {err:?}")
            };
            assert_eq!(bad_repo.draft_attempts(), 0);
            assert!(events.read().expect("이벤트").is_empty());
        }

        #[test]
        fn sell_store_rejects_tampered_draft_evidence_and_preserves_existing_draft() {
            let source = fixtures::master();
            let now = fixtures::day(60);
            let account = AccountId::new(4321);
            let inst = &source.row().instrument_id;
            let integrity = application::SystemPortError::new(
                application::SystemPort::Repository,
                application::SystemFailure::RepositoryIntegrity,
            );
            let (bus, _) = event_bus();
            let (ok_data, ok_repo) = kr_sell_setup(&source, now, account.clone(), "17", Some("11"));
            let valid_id = proposal_id("sell-ev-keep");
            assert_eq!(
                create_draft_at(
                    &ok_repo,
                    &ok_data,
                    &testkit_ports::SteppedClock::new(now),
                    &bus,
                    (inst, &account, valid_id.clone()),
                )
                .id(),
                &valid_id
            );
            let (cand_data, cand_repo) =
                kr_sell_setup(&source, now, account.clone(), "17", Some("11"));
            let second_prop = create_draft_at(
                &cand_repo,
                &cand_data,
                &testkit_ports::SteppedClock::new(now),
                &bus,
                (inst, &account, proposal_id("sell-ev-tampered")),
            );
            let snap = run(ok_repo.snapshot(inst)).expect("스냅숏");
            let mut tampered_ev = draft_evidence(&source, &second_prop);
            tampered_ev.terms = kr_sell_terms("5", "99");
            let obs = source
                .price_observation(fixtures::price("100"), fixtures::local(now))
                .expect("시세");
            assert_eq!(
                run(ok_repo.store_current_draft(
                    inst,
                    &snap,
                    application::DraftStoreCandidate {
                        proposal: &second_prop,
                        evidence: &tampered_ev,
                    },
                    application::DraftCheck {
                        account: &account,
                        at: now,
                        observation: &obs,
                        master: &source,
                    },
                )),
                Err(integrity)
            );
            assert!(
                run(ok_repo.draft(&valid_id, &source))
                    .expect("기존 매도 초안 보존")
                    .is_some()
            );
        }

        #[test]
        fn existing_sell_draft_is_reused_before_sellable_recalculation_until_expiry() {
            let source = fixtures::master();
            let now = fixtures::day(60);
            let account = AccountId::new(4321);
            let inst = &source.row().instrument_id;
            let (data, repo) = kr_sell_setup(&source, now, account.clone(), "17", Some("11"));
            let (bus, events) = event_bus();
            let first_id = proposal_id("sell-existing-card");
            let created = create_draft_at(
                &repo,
                &data,
                &testkit_ports::SteppedClock::new(now),
                &bus,
                (inst, &account, first_id.clone()),
            );
            assert_eq!(created.id(), &first_id);
            let later = fixtures::at(now.utc_seconds().as_i64().checked_add(30).expect("30초"));
            let mut zero_sellable =
                kr_sell_inputs(&source, later, account.clone(), "17", Some("0"));
            zero_sellable.sellable_quantity =
                Some(kr_sell_fact(&source, account.clone(), "0", later));
            *data.0.write().expect("매도가능 0") = zero_sellable;
            let reuse_zero = run(DraftProposal::new(
                &repo,
                &data,
                &Scheduler::default(),
                &testkit_ports::SteppedClock::new(later),
                &bus,
            )
            .execute(inst, &account, proposal_id("sell-retry-zero")))
            .expect("만료 전 기존 초안 유지(0)");
            let DraftProposalOutcome::Existing { proposal_id: id_z } = reuse_zero else {
                panic!("기존 초안 재사용이어야 한다: {reuse_zero:?}")
            };
            assert_eq!(id_z, first_id);

            let none_sellable = kr_sell_inputs(&source, later, account.clone(), "17", None);
            *data.0.write().expect("매도가능 미확인") = none_sellable;
            let reuse_none = run(DraftProposal::new(
                &repo,
                &data,
                &Scheduler::default(),
                &testkit_ports::SteppedClock::new(later),
                &bus,
            )
            .execute(inst, &account, proposal_id("sell-retry-none")))
            .expect("만료 전 기존 초안 유지(None)");
            let DraftProposalOutcome::Existing { proposal_id: id_n } = reuse_none else {
                panic!("기존 초안 재사용이어야 한다: {reuse_none:?}")
            };
            assert_eq!(id_n, first_id);
            assert_eq!(events.read().expect("이벤트").len(), 1);
        }
    }
}
