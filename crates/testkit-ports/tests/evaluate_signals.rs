#[cfg(test)]
mod tests {
    mod a27_fixtures;
    mod d56_evidence;
    use a27_fixtures as fixtures;
    use application::{
        EstimateSubmissionRepository, EvaluateSignalInputs, EvaluateSignalOutcome, EvaluateSignals,
        EventBusBuilder, EventSubscriber, SignalEvaluationData, SignalRepository, SubmitEstimate,
        SubscriberFailure, SystemPortError,
    };
    use domain::{
        BuySignalOccurrenceId, Calibration, CalibrationSnapshot, DomainEvent, DomainEventKind,
        EstimateSubmissionRecord, InvestorProfile, Market, MasterInstrument, MasterInstrumentFacts,
        Policy, SectorAssignments, Timestamp,
    };
    use std::{
        future::Future,
        sync::{Arc, RwLock},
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
            Poll::Pending => panic!("즉시 완료"),
        }
    }

    struct Receiver(Arc<RwLock<Vec<DomainEvent>>>);
    impl EventSubscriber for Receiver {
        fn on_event(&self, event: &DomainEvent) -> Result<(), SubscriberFailure> {
            match self.0.write() {
                Ok(mut events) => events.push(event.clone()),
                Err(poison) => poison.into_inner().push(event.clone()),
            }
            Ok(())
        }
    }

    struct Inputs(EvaluateSignalInputs);
    impl SignalEvaluationData for Inputs {
        fn inputs(
            &self,
            record: &EstimateSubmissionRecord<application::AiRunId, application::ReasoningEffort>,
            _now: Timestamp,
        ) -> impl Future<Output = Result<EvaluateSignalInputs, SystemPortError>> + Send {
            std::future::ready(Ok(prepare_restore(self.0.clone(), record)))
        }
    }

    fn prepare_restore(
        mut input: EvaluateSignalInputs,
        record: &EstimateSubmissionRecord<application::AiRunId, application::ReasoningEffort>,
    ) -> EvaluateSignalInputs {
        let portfolio = input.valuation.as_ref().map(|value| {
            let holdings = value
                .holdings()
                .iter()
                .map(|row| row.holding().clone())
                .collect();
            let result = domain::Portfolio::new(
                holdings,
                value.buying_power(domain::Currency::Krw),
                value.buying_power(domain::Currency::Usd),
            )
            .expect("포트");
            match value.reported() {
                Some(reported) => result.with_reported(reported),
                None => result,
            }
        });
        if let Some(basis) = &mut input.restoration {
            if let Some(stored) = fixtures::candidate_stored_task(
                record.submission().task_key().task(),
                &basis.master,
                record.submission().calibration_key().horizon(),
            ) {
                basis.estimate = stored;
            }
            basis.portfolio = portfolio;
        }
        input
    }

    fn setup(source: &MasterInstrument) -> EvaluateSignalInputs {
        let now = fixtures::day(60);
        let head = fixtures::head(0);
        let table = Calibration::try_new(fixtures::calibration_key(), &[]).expect("표");
        let portfolio = domain::Portfolio::new(
            vec![],
            domain::BuyingPower::new(fixtures::money("10000", domain::Currency::Krw), now),
            domain::BuyingPower::new(fixtures::money("0", domain::Currency::Usd), now),
        )
        .expect("포트");
        let valuation = portfolio.evaluate(None);
        let sector = domain::SectorId::try_new("tech").expect("섹터");
        let catalog = domain::SectorCatalog::from_response(
            vec![domain::SectorMetadataRow {
                id: sector.clone(),
                name: domain::DisplayInstrumentName::try_new("기술").expect("이름"),
                depth: domain::SectorDepth::Major,
                parent: None,
            }],
            now,
        )
        .expect("목록");
        let composition = domain::SectorComposition::from_stocks_response(
            sector,
            domain::KnownMarket::Kr,
            vec![domain::SectorStockRow {
                symbol: source.row().symbol.clone(),
                currency: domain::Currency::Krw,
                market_capitalization: Some(domain::NumericInput::try_new("100000").expect("시총")),
                trading_amount: None,
            }],
            now,
        )
        .expect("구성");
        let assignment =
            domain::sector_assignment_from_compositions(source, &catalog, &[composition])
                .expect("배정");
        let target = fixtures::eligible_for_master("102", source)
            .task()
            .reference()
            .clone();
        let basis = restore_basis(source, portfolio);
        EvaluateSignalInputs {
            calibration: Some(CalibrationSnapshot::try_new(table, head.clone()).expect("스냅숏")),
            calibration_head: Some(head),
            valuation: Some(valuation),
            policy: Policy::new(InvestorProfile::default()),
            assignments: SectorAssignments::try_new(vec![assignment]).expect("분류"),
            security: MasterInstrumentFacts::try_new(vec![source.clone()])
                .expect("마스터")
                .policy_security_facts(),
            target_price: Some(target),
            calendars: (60..=66)
                .map(|day| fixtures::calendar(day, &Market::Kr))
                .collect(),
            quantity_costs: None,
            restoration: Some(basis),
        }
    }

    fn restore_basis(
        source: &MasterInstrument,
        portfolio: domain::Portfolio,
    ) -> application::SignalRestorationBasis {
        let decision = fixtures::decision(source, "99", None);
        let proof = d56_evidence::evidence_for_decision(&decision, None).expect("복원 근거");
        let restored = proof.signal.evidence;
        application::SignalRestorationBasis {
            master: proof.master,
            holding_masters: vec![],
            estimate: restored.estimate,
            commission: restored.commission,
            tax: restored.tax,
            maturity: restored.maturity,
            portfolio: Some(portfolio),
            rate: restored.assessment.rate,
        }
    }

    fn repository() -> MemorySignalEvaluationRepository {
        let repository = MemorySignalEvaluationRepository::new(fixtures::assignments());
        repository
            .advance_calibration_head(fixtures::head(0))
            .expect("보정 위치");
        repository
    }

    fn submit(
        repository: &MemorySignalEvaluationRepository,
        name: &str,
        probability: &str,
        source: &MasterInstrument,
    ) {
        let events = EventBusBuilder::default().build();
        run(SubmitEstimate::new(repository, &events).execute(
            &fixtures::run_id(),
            vec![fixtures::input(name, probability, source)],
        ))
        .expect("제출");
        let snapshot = run(repository.snapshot(&source.row().instrument_id)).expect("조회");
        repository.save_sources(
            snapshot.submission.expect("제출 ID"),
            application::SignalSourceFacts {
                items: vec![fixtures::item()],
                disclosures: vec![],
                tools: vec![],
            },
        );
    }

    fn occurrence(name: &str) -> BuySignalOccurrenceId {
        BuySignalOccurrenceId::try_new(name).expect("발생 ID")
    }

    #[test]
    fn raises_once_then_retains_without_another_event() {
        let source = fixtures::master();
        match fixtures::decision(&source, "99", None) {
            domain::SignalDecision::Buy(_) => (),
            domain::SignalDecision::Sell(_) | domain::SignalDecision::None(_) => {
                panic!("매수 필요")
            }
        }
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let observed = Arc::new(RwLock::new(vec![]));
        let mut builder = EventBusBuilder::default();
        builder.subscribe(
            [
                DomainEventKind::SignalRaised,
                DomainEventKind::SignalCleared,
            ]
            .into_iter()
            .collect(),
            Receiver(Arc::clone(&observed)),
        );
        let bus = builder.build();
        let inputs = Inputs(setup(&source));
        let usecase = EvaluateSignals::new(&repository, &inputs, &bus);
        let first = run(usecase.execute(
            &source.row().instrument_id,
            fixtures::day(60),
            occurrence("first"),
        ))
        .expect("평가");
        assert_eq!(reason(&first), None);
        run(usecase.execute(
            &source.row().instrument_id,
            fixtures::day(60),
            occurrence("second"),
        ))
        .expect("재평가");
        assert_eq!(
            *observed.read().expect("이벤트"),
            vec![DomainEvent::SignalRaised(
                source.row().instrument_id.clone()
            )]
        );
        assert_eq!(
            run(repository.current(&source.row().instrument_id))
                .expect("현재")
                .len(),
            1
        );
    }

    #[test]
    fn missing_calibration_clears_after_commit_and_keeps_the_reason() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let observed = Arc::new(RwLock::new(vec![]));
        let mut builder = EventBusBuilder::default();
        builder.subscribe(
            [
                DomainEventKind::SignalRaised,
                DomainEventKind::SignalCleared,
            ]
            .into_iter()
            .collect(),
            Receiver(Arc::clone(&observed)),
        );
        let bus = builder.build();
        run(
            EvaluateSignals::new(&repository, &Inputs(setup(&source)), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("first"),
            ),
        )
        .expect("발생");
        let mut missing = setup(&source);
        missing.calibration = None;
        let outcome = run(
            EvaluateSignals::new(&repository, &Inputs(missing), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("other"),
            ),
        )
        .expect("해제");
        assert_eq!(
            reason(&outcome),
            Some(domain::NoSignalReason::Unavailable(
                domain::SignalUnavailable::MissingCalibration
            ))
        );
        assert_eq!(
            *observed.read().expect("이벤트"),
            vec![
                DomainEvent::SignalRaised(source.row().instrument_id.clone()),
                DomainEvent::SignalCleared(source.row().instrument_id.clone())
            ]
        );
        assert_eq!(
            run(repository.current(&source.row().instrument_id)).expect("현재"),
            Vec::new()
        );
    }

    fn events() -> (application::EventBus, Arc<RwLock<Vec<DomainEvent>>>) {
        let recorded = Arc::new(RwLock::new(vec![]));
        let mut builder = EventBusBuilder::default();
        builder.subscribe(
            [
                DomainEventKind::SignalRaised,
                DomainEventKind::SignalCleared,
            ]
            .into_iter()
            .collect(),
            Receiver(Arc::clone(&recorded)),
        );
        (builder.build(), recorded)
    }

    fn reason(outcome: &EvaluateSignalOutcome) -> Option<domain::NoSignalReason> {
        match outcome {
            EvaluateSignalOutcome::Applied { reason, .. } => *reason,
            EvaluateSignalOutcome::NoSubmission
            | EvaluateSignalOutcome::SubmissionDiscarded
            | EvaluateSignalOutcome::Unavailable { .. } => {
                panic!("평가 결과 필요")
            }
        }
    }

    fn quantity(outcome: &EvaluateSignalOutcome) -> Option<&domain::BuyQuantityDecision> {
        match outcome {
            EvaluateSignalOutcome::Applied { quantity, .. } => quantity.as_ref(),
            EvaluateSignalOutcome::NoSubmission
            | EvaluateSignalOutcome::SubmissionDiscarded
            | EvaluateSignalOutcome::Unavailable { .. } => {
                panic!("평가 결과 필요")
            }
        }
    }

    #[test]
    fn new_submission_recomputes_and_preserves_older_record() {
        let source = fixtures::master();
        let repository = repository();
        let (bus, observed) = events();
        submit(&repository, "task-old", "99", &source);
        let inputs = Inputs(setup(&source));
        let evaluate = EvaluateSignals::new(&repository, &inputs, &bus);
        run(evaluate.execute(
            &source.row().instrument_id,
            fixtures::day(60),
            occurrence("first"),
        ))
        .expect("발생");
        submit(&repository, "task-new", "10", &source);
        let result = run(evaluate.execute(
            &source.row().instrument_id,
            fixtures::day(60),
            occurrence("next"),
        ))
        .expect("해제");
        assert_eq!(
            reason(&result),
            Some(domain::NoSignalReason::UnheldLowProbability)
        );
        let records =
            run(repository.submission_records(&source.row().instrument_id)).expect("제출");
        assert_eq!(records.len(), 2);
        assert_eq!(
            records[0].task_id().as_estimate_id(),
            &fixtures::task_id("task-old")
        );
        assert_eq!(
            records[1].task_id().as_estimate_id(),
            &fixtures::task_id("task-new")
        );
        assert_eq!(
            run(repository.current(&source.row().instrument_id)).expect("신호"),
            Vec::new()
        );
        assert_eq!(
            *observed.read().expect("이벤트"),
            vec![
                DomainEvent::SignalRaised(source.row().instrument_id.clone()),
                DomainEvent::SignalCleared(source.row().instrument_id.clone())
            ]
        );
    }

    fn configure_case(
        case: &str,
        input: &mut EvaluateSignalInputs,
        source: &MasterInstrument,
        repository: &MemorySignalEvaluationRepository,
    ) -> Timestamp {
        match case {
            "missing holdings" => {
                input.valuation = None;
                fixtures::day(60)
            }
            "missing price" => {
                input.target_price = None;
                fixtures::day(60)
            }
            "wrong price" => {
                input.target_price = Some(
                    fixtures::eligible_for_master("104", &fixtures::other_master())
                        .task()
                        .reference()
                        .clone(),
                );
                fixtures::day(60)
            }
            "future" => fixtures::day(59),
            "missing source" => {
                let snapshot = run(repository.snapshot(&source.row().instrument_id)).expect("조회");
                repository.save_sources(
                    snapshot.submission.expect("제출"),
                    application::SignalSourceFacts::default(),
                );
                fixtures::day(60)
            }
            _ => panic!("알 수 없는 테스트"),
        }
    }

    #[test]
    fn decision_failures_clear_the_old_signal_and_preserve_specific_reasons() {
        let source = fixtures::master();
        let cases = [
            (
                "missing holdings",
                domain::NoSignalReason::Unavailable(domain::SignalUnavailable::HoldingsQueryFailed),
            ),
            (
                "missing price",
                domain::NoSignalReason::Unavailable(domain::SignalUnavailable::MissingTargetPrice),
            ),
            (
                "wrong price",
                domain::NoSignalReason::Unavailable(domain::SignalUnavailable::InvalidTargetPrice),
            ),
            (
                "future",
                domain::NoSignalReason::Unavailable(
                    domain::SignalUnavailable::SubmissionFromFuture,
                ),
            ),
            ("missing source", domain::NoSignalReason::MissingSource),
        ];
        for (case, expected) in cases {
            let repository = repository();
            submit(&repository, "task-old", "99", &source);
            let (bus, observed) = events();
            run(
                EvaluateSignals::new(&repository, &Inputs(setup(&source)), &bus).execute(
                    &source.row().instrument_id,
                    fixtures::day(60),
                    occurrence("initial"),
                ),
            )
            .expect("발생");
            let mut input = setup(&source);
            let now = configure_case(case, &mut input, &source, &repository);
            let result = run(
                EvaluateSignals::new(&repository, &Inputs(input), &bus).execute(
                    &source.row().instrument_id,
                    now,
                    occurrence("next"),
                ),
            )
            .expect("재평가");
            assert_eq!(reason(&result), Some(expected), "{case}");
            assert_eq!(
                run(repository.current(&source.row().instrument_id)).expect("신호"),
                Vec::new(),
                "{case}"
            );
            assert_eq!(
                *observed.read().expect("이벤트"),
                vec![
                    DomainEvent::SignalRaised(source.row().instrument_id.clone()),
                    DomainEvent::SignalCleared(source.row().instrument_id.clone())
                ],
                "{case}"
            );
        }
    }

    #[test]
    fn stale_calibration_is_distinct_and_clears_a_signal() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let (bus, observed) = events();
        let mut input = setup(&source);
        run(
            EvaluateSignals::new(&repository, &Inputs(input.clone()), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("first"),
            ),
        )
        .expect("발생");
        repository
            .advance_calibration_head(fixtures::head(1))
            .expect("최신 원장");
        input.calibration_head = Some(fixtures::head(1));
        let result = run(
            EvaluateSignals::new(&repository, &Inputs(input), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("second"),
            ),
        )
        .expect("해제");
        assert_eq!(
            reason(&result),
            Some(domain::NoSignalReason::Unavailable(
                domain::SignalUnavailable::StaleCalibration
            ))
        );
        assert_eq!(observed.read().expect("이벤트").len(), 2);
    }

    #[test]
    fn storage_failure_never_publishes_or_persists_a_signal() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let error = SystemPortError::new(
            application::SystemPort::Repository,
            application::SystemFailure::InvalidData,
        );
        repository.fail_next_commit(error);
        let (bus, observed) = events();
        let result = run(
            EvaluateSignals::new(&repository, &Inputs(setup(&source)), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("failed"),
            ),
        );
        assert_eq!(
            result,
            Err(application::EvaluateSignalError::Storage(error))
        );
        assert_eq!(*observed.read().expect("이벤트"), Vec::new());
        assert_eq!(
            run(repository.current(&source.row().instrument_id)).expect("신호"),
            Vec::new()
        );
    }

    struct RacingInputs {
        input: EvaluateSignalInputs,
        barrier: std::sync::Barrier,
        calls: std::sync::atomic::AtomicUsize,
    }
    impl SignalEvaluationData for RacingInputs {
        fn inputs(
            &self,
            _record: &EstimateSubmissionRecord<application::AiRunId, application::ReasoningEffort>,
            _now: Timestamp,
        ) -> impl Future<Output = Result<EvaluateSignalInputs, SystemPortError>> + Send {
            if self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 2 {
                self.barrier.wait();
            }
            std::future::ready(Ok(self.input.clone()))
        }
    }

    #[test]
    fn simultaneous_evaluations_retry_without_duplicate_events() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let (bus, observed) = events();
        let inputs = RacingInputs {
            input: setup(&source),
            barrier: std::sync::Barrier::new(2),
            calls: std::sync::atomic::AtomicUsize::new(0),
        };
        std::thread::scope(|scope| {
            let one = scope.spawn(|| {
                run(EvaluateSignals::new(&repository, &inputs, &bus).execute(
                    &source.row().instrument_id,
                    fixtures::day(60),
                    occurrence("parallel-one"),
                ))
            });
            let two = scope.spawn(|| {
                run(EvaluateSignals::new(&repository, &inputs, &bus).execute(
                    &source.row().instrument_id,
                    fixtures::day(60),
                    occurrence("parallel-two"),
                ))
            });
            assert_eq!(reason(&one.join().expect("스레드").expect("평가")), None);
            assert_eq!(reason(&two.join().expect("스레드").expect("평가")), None);
        });
        assert_eq!(
            *observed.read().expect("이벤트"),
            vec![DomainEvent::SignalRaised(
                source.row().instrument_id.clone()
            )]
        );
        assert_eq!(
            run(repository.occurrences(
                &source.row().instrument_id,
                &source.order_instrument().expect("종목")
            ))
            .expect("이력")
            .len(),
            1
        );
    }

    #[test]
    fn other_instruments_have_independent_signals_and_events() {
        let first = fixtures::master();
        let other = fixtures::other_master();
        let repository = repository();
        submit(&repository, "task-old", "99", &first);
        submit(&repository, "task-other", "99", &other);
        let (bus, observed) = events();
        for (source, id) in [(&first, "one"), (&other, "two")] {
            run(
                EvaluateSignals::new(&repository, &Inputs(setup(source)), &bus).execute(
                    &source.row().instrument_id,
                    fixtures::day(60),
                    occurrence(id),
                ),
            )
            .expect("평가");
        }
        assert_eq!(
            run(repository.current(&first.row().instrument_id))
                .expect("첫 종목")
                .len(),
            1
        );
        assert_eq!(
            run(repository.current(&other.row().instrument_id))
                .expect("둘째 종목")
                .len(),
            1
        );
        assert_eq!(
            *observed.read().expect("이벤트"),
            vec![
                DomainEvent::SignalRaised(first.row().instrument_id.clone()),
                DomainEvent::SignalRaised(other.row().instrument_id.clone())
            ]
        );
    }

    #[test]
    fn absence_of_any_submission_has_no_event() {
        let repository = repository();
        let (bus, observed) = events();
        let source = fixtures::master();
        let outcome = run(
            EvaluateSignals::new(&repository, &Inputs(setup(&source)), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("unused"),
            ),
        )
        .expect("조회");
        assert_eq!(outcome, EvaluateSignalOutcome::NoSubmission);
        assert_eq!(*observed.read().expect("이벤트"), Vec::new());
    }

    fn with_costs(mut input: EvaluateSignalInputs) -> EvaluateSignalInputs {
        input.quantity_costs = Some(application::SignalQuantityCosts {
            fx: domain::OrderFxRates::missing(),
            commission: domain::CommissionRateFact::from_commissions_result(
                Market::Kr,
                domain::CostRate::try_new(fixtures::ratio("0")).expect("요율"),
                domain::CommissionValidity::try_new(None, None).expect("기간"),
            ),
        });
        input
    }

    #[test]
    fn old_buy_occurrence_is_passed_to_domain_quantity_after_clear_and_raise() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let (bus, _) = events();
        let inputs = Inputs(with_costs(setup(&source)));
        let usecase = EvaluateSignals::new(&repository, &inputs, &bus);
        let first = run(usecase.execute(
            &source.row().instrument_id,
            fixtures::day(60),
            occurrence("old"),
        ))
        .expect("발생");
        match quantity(&first) {
            Some(domain::BuyQuantityDecision::Plan(_)) => (),
            Some(domain::BuyQuantityDecision::None(_)) | None => panic!("수량 계획 필요"),
        }
        let mut missing = setup(&source);
        missing.calibration = None;
        run(
            EvaluateSignals::new(&repository, &Inputs(missing), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("unused"),
            ),
        )
        .expect("해제");
        let second = run(usecase.execute(
            &source.row().instrument_id,
            fixtures::day(60),
            occurrence("new"),
        ))
        .expect("재발생");
        assert_eq!(
            quantity(&second),
            Some(&domain::BuyQuantityDecision::None(
                domain::NoBuyQuantity::RepeatedSignal
            ))
        );
        assert_eq!(
            run(repository.occurrences(
                &source.row().instrument_id,
                &source.order_instrument().expect("종목")
            ))
            .expect("이력")
            .len(),
            2
        );
    }

    fn eligible_with_tax(
        source: &MasterInstrument,
        high: &str,
        tax: i128,
    ) -> domain::CostEligibleTask {
        let task = fixtures::eligible_for_master(high, source).task().clone();
        let rate =
            domain::CostRate::try_new(fixtures::ratio(&format!("0.{tax:028}"))).expect("세율");
        let zero = domain::CostRate::try_new(fixtures::ratio("0")).expect("비용");
        let period = domain::EstimateCostPeriod::from_calendar_result(&task, fixtures::day(66))
            .expect("기간");
        let cost = domain::TradeCost::from_facts(
            Some(domain::CommissionRateFact::from_commissions_result(
                Market::Kr,
                zero,
                domain::CommissionValidity::try_new(None, None).expect("기간"),
            )),
            Some(domain::TradeTaxFact::from_schedule_result(
                Market::Kr,
                rate,
                zero,
            )),
            period,
        )
        .expect("비용");
        domain::CostEligibleTask::assess(task, &cost).expect("적격")
    }

    fn boundary_for(
        source: &MasterInstrument,
        high: &str,
        percent: i32,
    ) -> Option<(domain::CostEligibleTask, domain::CostRate)> {
        use std::cmp::Ordering;
        let head = fixtures::head(0);
        let table = Calibration::try_new(fixtures::calibration_key(), &[]).expect("표");
        let snapshot = CalibrationSnapshot::try_new(table, head.clone()).expect("스냅숏");
        let mut lower = 0_i128;
        let mut upper = 30_000_000_000_000_000_000_000_000_i128;
        while lower <= upper {
            let middle = lower.checked_add(upper)?.checked_div(2)?;
            let task = eligible_with_tax(source, high, middle);
            let submitted = domain::calibrate_signal_submission(
                Some(&snapshot),
                &head,
                fixtures::submission(&task, &percent.to_string()),
            )
            .expect("보정");
            let margin = domain::Margin::for_appetite(domain::RiskAppetite::Neutral);
            let thresholds =
                domain::Thresholds::create(&task, submitted.calibration(), margin).expect("임계값");
            match thresholds
                .compare(submitted.calibration(), domain::ThresholdKind::Buy)
                .expect("비교")
            {
                Ordering::Equal => {
                    return Some((
                        task,
                        domain::CostRate::try_new(fixtures::ratio(&format!("0.{middle:028}")))
                            .expect("세율"),
                    ));
                }
                Ordering::Greater => lower = middle.checked_add(1)?,
                Ordering::Less => upper = middle.checked_sub(1)?,
            }
        }
        None
    }

    fn exact_boundary_task(
        source: &MasterInstrument,
    ) -> (domain::CostEligibleTask, i32, domain::CostRate) {
        ["102", "104", "106", "108", "110", "112", "114", "116"]
            .into_iter()
            .flat_map(|high| (43_i32..=47_i32).map(move |percent| (high, percent)))
            .find_map(|(high, percent)| {
                boundary_for(source, high, percent).map(|(task, rate)| (task, percent, rate))
            })
            .expect("정확히 일치하는 임계값 필요")
    }

    fn setup_with_tax(
        source: &MasterInstrument,
        tax_rate: domain::CostRate,
    ) -> EvaluateSignalInputs {
        let mut inputs = setup(source);
        let zero = domain::CostRate::try_new(fixtures::ratio("0")).expect("요율");
        let basis = inputs.restoration.as_mut().expect("복원 입력");
        basis.tax = domain::TradeTaxFact::from_schedule_result(Market::Kr, tax_rate, zero);
        basis.maturity = fixtures::day(66);
        inputs
    }

    #[test]
    fn buy_threshold_below_equal_and_above_follow_the_domain_decision() {
        let source = fixtures::master();
        let (task, boundary, tax_rate) = exact_boundary_task(&source);
        for (probability, should_buy) in [
            (boundary.checked_sub(1).expect("아래"), false),
            (boundary, true),
            (boundary.checked_add(1).expect("위"), true),
        ] {
            let assigned = domain::EstimateAssignments::default()
                .issue(
                    fixtures::task_id("task-old"),
                    fixtures::run_id(),
                    task.clone(),
                )
                .expect("과제");
            let repository = MemorySignalEvaluationRepository::new(assigned);
            repository
                .advance_calibration_head(fixtures::head(0))
                .expect("위치");
            let mut submission = fixtures::input("task-old", &probability.to_string(), &source);
            submission.submission = fixtures::submission(&task, &probability.to_string());
            let quiet = EventBusBuilder::default().build();
            run(SubmitEstimate::new(&repository, &quiet)
                .execute(&fixtures::run_id(), vec![submission]))
            .expect("제출");
            let snapshot = run(repository.snapshot(&source.row().instrument_id)).expect("조회");
            repository.save_sources(
                snapshot.submission.expect("제출"),
                application::SignalSourceFacts {
                    items: vec![fixtures::item()],
                    disclosures: vec![],
                    tools: vec![],
                },
            );
            let (bus, observed) = events();
            let inputs = setup_with_tax(&source, tax_rate);
            let result = run(
                EvaluateSignals::new(&repository, &Inputs(inputs), &bus).execute(
                    &source.row().instrument_id,
                    fixtures::day(60),
                    occurrence("boundary"),
                ),
            )
            .expect("평가");
            let actual = run(repository.current(&source.row().instrument_id)).expect("현재");
            assert_eq!(actual.len(), usize::from(should_buy), "{probability}");
            assert_eq!(
                observed.read().expect("이벤트").len(),
                usize::from(should_buy)
            );
            assert_eq!(
                reason(&result),
                if should_buy {
                    None
                } else {
                    Some(domain::NoSignalReason::ConditionsUnmet)
                }
            );
        }
    }

    #[derive(Clone, Copy)]
    enum CommitBehavior {
        AlwaysConflict,
        Discarded,
    }
    struct CommitOverride<'a> {
        inner: &'a MemorySignalEvaluationRepository,
        calls: std::sync::atomic::AtomicUsize,
        behavior: CommitBehavior,
    }
    impl EstimateSubmissionRepository for CommitOverride<'_> {
        async fn submission_records(
            &self,
            instrument: &domain::InstrumentId,
        ) -> Result<
            Vec<EstimateSubmissionRecord<application::AiRunId, application::ReasoningEffort>>,
            SystemPortError,
        > {
            self.inner.submission_records(instrument).await
        }
        async fn assignments(
            &self,
        ) -> Result<domain::EstimateAssignments<application::AiRunId>, SystemPortError> {
            self.inner.assignments().await
        }
        async fn commit_submission(
            &self,
            previous: &domain::EstimateAssignments<application::AiRunId>,
            next: &domain::EstimateAssignments<application::AiRunId>,
            records: &[EstimateSubmissionRecord<
                application::AiRunId,
                application::ReasoningEffort,
            >],
        ) -> Result<application::EstimateCommitOutcome, SystemPortError> {
            self.inner.commit_submission(previous, next, records).await
        }
    }
    impl SignalRepository for CommitOverride<'_> {
        async fn snapshot(
            &self,
            instrument: &domain::InstrumentId,
        ) -> Result<application::SignalSnapshot, SystemPortError> {
            self.inner.snapshot(instrument).await
        }
        fn commit(
            &self,
            _instrument: &domain::InstrumentId,
            _expected: &application::SignalSnapshot,
            _mutation: &application::SignalMutation,
        ) -> impl Future<Output = Result<application::SignalCommitOutcome, SystemPortError>> + Send
        {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            std::future::ready(Ok(match self.behavior {
                CommitBehavior::AlwaysConflict => application::SignalCommitOutcome::Conflict,
                CommitBehavior::Discarded => application::SignalCommitOutcome::SubmissionDiscarded,
            }))
        }
        async fn occurrences(
            &self,
            instrument: &domain::InstrumentId,
            identity: &domain::ResolvedOrderInstrument,
        ) -> Result<Vec<domain::HistoricalSignalOccurrence>, SystemPortError> {
            self.inner.occurrences(instrument, identity).await
        }
        async fn sources(
            &self,
            task: &domain::IssuedEstimateTaskId,
        ) -> Result<application::SignalSourceFacts, SystemPortError> {
            self.inner.sources(task).await
        }
        async fn current(
            &self,
            instrument: &domain::InstrumentId,
        ) -> Result<Vec<domain::HistoricalSignal>, SystemPortError> {
            self.inner.current(instrument).await
        }
    }

    impl application::SignalInvalidationRepository for CommitOverride<'_> {
        async fn invalidate(
            &self,
            instrument: &domain::InstrumentId,
            expected: &application::SignalSnapshot,
        ) -> Result<application::SignalInvalidationOutcome, SystemPortError> {
            application::SignalInvalidationRepository::invalidate(self.inner, instrument, expected)
                .await
        }
    }

    #[test]
    fn conflicts_are_bounded_and_discarded_submissions_do_not_retry() {
        let source = fixtures::master();
        for (behavior, count) in [
            (CommitBehavior::AlwaysConflict, 3),
            (CommitBehavior::Discarded, 1),
        ] {
            let repository = repository();
            submit(&repository, "task-old", "99", &source);
            let wrapper = CommitOverride {
                inner: &repository,
                calls: std::sync::atomic::AtomicUsize::new(0),
                behavior,
            };
            let (bus, observed) = events();
            let result = run(
                EvaluateSignals::new(&wrapper, &Inputs(setup(&source)), &bus).execute(
                    &source.row().instrument_id,
                    fixtures::day(60),
                    occurrence("retry"),
                ),
            );
            match behavior {
                CommitBehavior::AlwaysConflict => assert_eq!(
                    result,
                    Err(application::EvaluateSignalError::ConcurrentUpdate)
                ),
                CommitBehavior::Discarded => {
                    assert_eq!(result, Ok(EvaluateSignalOutcome::SubmissionDiscarded));
                }
            }
            assert_eq!(
                wrapper.calls.load(std::sync::atomic::Ordering::SeqCst),
                count
            );
            assert_eq!(*observed.read().expect("이벤트"), Vec::new());
        }
    }

    struct NewSubmissionInputs<'a> {
        repository: &'a MemorySignalEvaluationRepository,
        source: MasterInstrument,
        input: EvaluateSignalInputs,
        calls: std::sync::atomic::AtomicUsize,
    }
    impl SignalEvaluationData for NewSubmissionInputs<'_> {
        fn inputs(
            &self,
            _record: &EstimateSubmissionRecord<application::AiRunId, application::ReasoningEffort>,
            _now: Timestamp,
        ) -> impl Future<Output = Result<EvaluateSignalInputs, SystemPortError>> + Send {
            if self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                submit(self.repository, "task-new", "10", &self.source);
            }
            std::future::ready(Ok(self.input.clone()))
        }
    }

    #[test]
    fn concurrent_new_submission_forces_a_fresh_read_before_commit() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let (bus, observed) = events();
        let inputs = NewSubmissionInputs {
            repository: &repository,
            source: source.clone(),
            input: setup(&source),
            calls: std::sync::atomic::AtomicUsize::new(0),
        };
        let result = run(EvaluateSignals::new(&repository, &inputs, &bus).execute(
            &source.row().instrument_id,
            fixtures::day(60),
            occurrence("race"),
        ))
        .expect("평가");
        assert_eq!(
            reason(&result),
            Some(domain::NoSignalReason::UnheldLowProbability)
        );
        assert_eq!(inputs.calls.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert_eq!(
            run(repository.submission_records(&source.row().instrument_id))
                .expect("제출")
                .len(),
            2
        );
        assert_eq!(
            run(repository.current(&source.row().instrument_id)).expect("현재"),
            Vec::new()
        );
        assert_eq!(*observed.read().expect("이벤트"), Vec::new());
    }

    #[test]
    fn actual_discarded_submission_cannot_be_raised_again() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let (bus, observed) = events();
        let inputs = Inputs(setup(&source));
        let evaluate = EvaluateSignals::new(&repository, &inputs, &bus);
        run(evaluate.execute(
            &source.row().instrument_id,
            fixtures::day(60),
            occurrence("first"),
        ))
        .expect("발생");
        let snapshot = run(repository.snapshot(&source.row().instrument_id)).expect("조회");
        let mutation = application::SignalMutation::Discard(Box::new(
            domain::SignalTransition::Cleared(source.row().instrument_id.clone()),
        ));
        let outcome = run(repository.commit(&source.row().instrument_id, &snapshot, &mutation))
            .expect("폐기");
        match outcome {
            application::SignalCommitOutcome::Applied(_) => (),
            application::SignalCommitOutcome::Conflict
            | application::SignalCommitOutcome::SubmissionDiscarded => panic!("폐기 실패"),
        }
        let result = run(evaluate.execute(
            &source.row().instrument_id,
            fixtures::day(60),
            occurrence("second"),
        ))
        .expect("재평가");
        assert_eq!(result, EvaluateSignalOutcome::SubmissionDiscarded);
        assert_eq!(
            run(repository.current(&source.row().instrument_id)).expect("현재"),
            Vec::new()
        );
        assert_eq!(
            *observed.read().expect("이벤트"),
            vec![DomainEvent::SignalRaised(
                source.row().instrument_id.clone()
            )]
        );
    }

    #[test]
    fn cash_failure_is_preserved_from_domain_without_creating_a_buy() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let failure = domain::CashObservationFailure::Unavailable {
            cause: domain::CashUnavailableCause::Network,
            retry: domain::CashRetryDelay::Unknown,
        };
        let now = fixtures::day(60);
        let portfolio = domain::portfolio_from_cash_observations(
            vec![],
            domain::CashObservation::Observed(domain::BuyingPower::new(
                fixtures::money("10000", domain::Currency::Krw),
                now,
            )),
            domain::CashObservation::Failed {
                currency: domain::Currency::Usd,
                reason: failure,
                observed_at: now,
            },
        )
        .expect("포트")
        .evaluate(None);
        let mut inputs = setup(&source);
        inputs.valuation = Some(portfolio);
        let (bus, observed) = events();
        let result = run(
            EvaluateSignals::new(&repository, &Inputs(inputs), &bus).execute(
                &source.row().instrument_id,
                now,
                occurrence("cash"),
            ),
        )
        .expect("평가");
        assert_eq!(
            reason(&result),
            Some(domain::NoSignalReason::Unavailable(
                domain::SignalUnavailable::CashObservationFailed(
                    domain::CashObservationFailures::Usd(failure)
                )
            ))
        );
        assert_eq!(*observed.read().expect("이벤트"), Vec::new());
        assert_eq!(
            run(repository.current(&source.row().instrument_id)).expect("신호"),
            Vec::new()
        );
    }

    #[test]
    fn mismatched_calibration_is_reported_without_a_signal() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let mut input = setup(&source);
        let other_key = fixtures::calibration_key_for(domain::HorizonSelection::WeeksToMonths);
        let head = domain::CalibrationLedgerHead::new(
            other_key.clone(),
            domain::CalibrationPosition::new(0),
        );
        input.calibration = Some(
            CalibrationSnapshot::try_new(Calibration::try_new(other_key, &[]).expect("표"), head)
                .expect("스냅숏"),
        );
        let (bus, observed) = events();
        let result = run(
            EvaluateSignals::new(&repository, &Inputs(input), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("mismatch"),
            ),
        )
        .expect("평가");
        assert_eq!(
            reason(&result),
            Some(domain::NoSignalReason::Unavailable(
                domain::SignalUnavailable::CalibrationCombinationMismatch
            ))
        );
        assert_eq!(*observed.read().expect("이벤트"), Vec::new());
    }

    #[test]
    fn threshold_margin_follows_the_current_risk_appetite() {
        let source = fixtures::master();
        for (appetite, expected) in [
            (domain::RiskAppetite::Neutral, 1),
            (domain::RiskAppetite::Conservative, 0),
        ] {
            let repository = repository();
            submit(&repository, "task-old", "45", &source);
            let mut input = setup(&source);
            input.policy = Policy::new(InvestorProfile::default().with_risk_appetite(appetite));
            let (bus, _) = events();
            run(
                EvaluateSignals::new(&repository, &Inputs(input), &bus).execute(
                    &source.row().instrument_id,
                    fixtures::day(60),
                    occurrence("risk"),
                ),
            )
            .expect("평가");
            assert_eq!(
                run(repository.current(&source.row().instrument_id))
                    .expect("신호")
                    .len(),
                expected
            );
        }
    }

    type EventObservation = (DomainEvent, Result<usize, SystemPortError>);
    struct StoredEventObserver {
        repository: Arc<MemorySignalEvaluationRepository>,
        instrument: domain::InstrumentId,
        observations: Arc<RwLock<Vec<EventObservation>>>,
    }
    impl EventSubscriber for StoredEventObserver {
        fn on_event(&self, event: &DomainEvent) -> Result<(), SubscriberFailure> {
            let state = run(self.repository.current(&self.instrument)).map(|signals| signals.len());
            match self.observations.write() {
                Ok(mut rows) => rows.push((event.clone(), state)),
                Err(poison) => poison.into_inner().push((event.clone(), state)),
            }
            Ok(())
        }
    }

    #[test]
    fn subscribers_observe_the_committed_state_for_both_transitions() {
        let source = fixtures::master();
        let repository = Arc::new(repository());
        submit(&repository, "task-old", "99", &source);
        let observations = Arc::new(RwLock::new(Vec::new()));
        let mut builder = EventBusBuilder::default();
        builder.subscribe(
            [
                DomainEventKind::SignalRaised,
                DomainEventKind::SignalCleared,
            ]
            .into_iter()
            .collect(),
            StoredEventObserver {
                repository: Arc::clone(&repository),
                instrument: source.row().instrument_id.clone(),
                observations: Arc::clone(&observations),
            },
        );
        let bus = builder.build();
        run(
            EvaluateSignals::new(repository.as_ref(), &Inputs(setup(&source)), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("saved"),
            ),
        )
        .expect("발생");
        let error = SystemPortError::new(
            application::SystemPort::Repository,
            application::SystemFailure::InvalidData,
        );
        run(
            EvaluateSignals::new(repository.as_ref(), &FailingInputs(error), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("clear"),
            ),
        )
        .expect("해제");
        assert_eq!(
            *observations.read().expect("이벤트"),
            vec![
                (
                    DomainEvent::SignalRaised(source.row().instrument_id.clone()),
                    Ok(1)
                ),
                (
                    DomainEvent::SignalCleared(source.row().instrument_id.clone()),
                    Ok(0)
                ),
            ]
        );
    }

    fn portfolio_with_holding(source: &MasterInstrument) -> domain::PortfolioValuation {
        let now = fixtures::day(60);
        let holding = domain::Holding::new(
            source.order_instrument().expect("종목"),
            fixtures::quantity("7"),
            domain::AcquisitionPrice::try_new(fixtures::money("87", domain::Currency::Krw))
                .expect("원가"),
            domain::HoldingObservation::new(
                None,
                Some(
                    domain::ReportedHolding::new(
                        fixtures::money("113", domain::Currency::Krw),
                        fixtures::money("7", domain::Currency::Krw),
                        fixtures::ratio("0.07"),
                    )
                    .expect("평가"),
                ),
                now,
            ),
        )
        .expect("보유");
        domain::Portfolio::new(
            vec![holding],
            domain::BuyingPower::new(fixtures::money("10000", domain::Currency::Krw), now),
            domain::BuyingPower::new(fixtures::money("0", domain::Currency::Usd), now),
        )
        .expect("포트")
        .evaluate(None)
    }

    #[test]
    fn reverse_direction_clears_then_raises_and_keeps_the_buy_history() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let (bus, observed) = events();
        run(
            EvaluateSignals::new(&repository, &Inputs(setup(&source)), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("buy"),
            ),
        )
        .expect("매수");
        submit(&repository, "task-new", "10", &source);
        let mut input = setup(&source);
        input.valuation = Some(portfolio_with_holding(&source));
        run(
            EvaluateSignals::new(&repository, &Inputs(input), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("unused"),
            ),
        )
        .expect("매도");
        assert_eq!(
            *observed.read().expect("이벤트"),
            vec![
                DomainEvent::SignalRaised(source.row().instrument_id.clone()),
                DomainEvent::SignalCleared(source.row().instrument_id.clone()),
                DomainEvent::SignalRaised(source.row().instrument_id.clone()),
            ]
        );
        let current = run(repository.current(&source.row().instrument_id)).expect("신호");
        match current.as_slice() {
            [domain::HistoricalSignal::Sell(_)] => (),
            [] | [domain::HistoricalSignal::Buy(_)] | [_, _, ..] => panic!("매도 신호 필요"),
        }
        assert_eq!(
            run(repository.occurrences(
                &source.row().instrument_id,
                &source.order_instrument().expect("종목")
            ))
            .expect("이력")
            .len(),
            1
        );
    }

    #[test]
    fn price_without_internal_id_is_not_used_for_buy_quantity() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let mut input = with_costs(setup(&source));
        input.target_price = Some(
            domain::PriceObservation::from_quote_parts(
                source.order_instrument().expect("종목"),
                fixtures::price("100"),
                fixtures::day(60),
            )
            .expect("시세"),
        );
        let (bus, observed) = events();
        let result = run(
            EvaluateSignals::new(&repository, &Inputs(input), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("no-id"),
            ),
        )
        .expect("평가");
        assert_eq!(
            reason(&result),
            Some(domain::NoSignalReason::Unavailable(
                domain::SignalUnavailable::InvalidTargetPrice
            ))
        );
        assert_eq!(quantity(&result), None);
        assert_eq!(*observed.read().expect("이벤트"), Vec::new());
    }

    #[test]
    fn missing_future_occurrence_calendar_clears_the_old_sell_signal() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "10", &source);
        let (bus, observed) = events();
        let mut previous_input = setup(&source);
        previous_input.valuation = Some(portfolio_with_holding(&source));
        run(
            EvaluateSignals::new(&repository, &Inputs(previous_input), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("sell"),
            ),
        )
        .expect("이전 매도");
        submit(&repository, "task-new", "99", &source);
        let now = fixtures::day(62);
        let mut input = setup(&source);
        input.target_price = Some(
            source
                .price_observation(fixtures::price("100"), fixtures::local(now))
                .expect("최신 시세"),
        );
        let result = run(
            EvaluateSignals::new(&repository, &Inputs(input), &bus).execute(
                &source.row().instrument_id,
                now,
                occurrence("buy"),
            ),
        )
        .expect("달력 부족도 해제로 저장");
        assert_eq!(
            reason(&result),
            Some(domain::NoSignalReason::Unavailable(
                domain::SignalUnavailable::Calendar
            ))
        );
        assert_eq!(
            run(repository.current(&source.row().instrument_id)).expect("현재"),
            Vec::new()
        );
        assert_eq!(
            *observed.read().expect("이벤트"),
            vec![
                DomainEvent::SignalRaised(source.row().instrument_id.clone()),
                DomainEvent::SignalCleared(source.row().instrument_id.clone())
            ]
        );
    }

    #[test]
    fn existing_buy_occurrence_is_preserved_without_requiring_a_new_horizon() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let (bus, observed) = events();
        run(
            EvaluateSignals::new(&repository, &Inputs(setup(&source)), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("original"),
            ),
        )
        .expect("발생");
        let now = fixtures::day(62);
        let mut input = setup(&source);
        input.target_price = Some(
            source
                .price_observation(fixtures::price("100"), fixtures::local(now))
                .expect("현재가"),
        );
        let result = run(
            EvaluateSignals::new(&repository, &Inputs(input), &bus).execute(
                &source.row().instrument_id,
                now,
                occurrence("unused"),
            ),
        )
        .expect("유지");
        assert_eq!(reason(&result), None);
        assert_eq!(
            run(repository.current(&source.row().instrument_id))
                .expect("신호")
                .len(),
            1
        );
        assert_eq!(
            run(repository.occurrences(
                &source.row().instrument_id,
                &source.order_instrument().expect("종목")
            ))
            .expect("이력")
            .len(),
            1
        );
        assert_eq!(
            *observed.read().expect("이벤트"),
            vec![DomainEvent::SignalRaised(
                source.row().instrument_id.clone()
            )]
        );
    }

    struct FailingInputs(SystemPortError);
    impl SignalEvaluationData for FailingInputs {
        fn inputs(
            &self,
            _record: &EstimateSubmissionRecord<application::AiRunId, application::ReasoningEffort>,
            _now: Timestamp,
        ) -> impl Future<Output = Result<EvaluateSignalInputs, SystemPortError>> + Send {
            std::future::ready(Err(self.0))
        }
    }

    fn discard_current(repository: &MemorySignalEvaluationRepository, id: &domain::InstrumentId) {
        let snapshot = run(repository.snapshot(id)).expect("조회");
        let discard = application::SignalMutation::Discard(Box::new(
            domain::SignalTransition::Cleared(id.clone()),
        ));
        match run(repository.commit(id, &snapshot, &discard)).expect("폐기") {
            application::SignalCommitOutcome::Applied(_) => (),
            application::SignalCommitOutcome::Conflict
            | application::SignalCommitOutcome::SubmissionDiscarded => panic!("폐기 실패"),
        }
    }

    #[test]
    fn discarded_submission_is_not_retried_when_input_read_fails() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let (bus, observed) = events();
        run(
            EvaluateSignals::new(&repository, &Inputs(setup(&source)), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("before"),
            ),
        )
        .expect("발생");
        discard_current(&repository, &source.row().instrument_id);
        let error = SystemPortError::new(
            application::SystemPort::Repository,
            application::SystemFailure::InvalidData,
        );
        let result = run(
            EvaluateSignals::new(&repository, &FailingInputs(error), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("unused"),
            ),
        );
        assert_eq!(result, Ok(EvaluateSignalOutcome::SubmissionDiscarded));
        assert_eq!(
            run(repository.current(&source.row().instrument_id)).expect("신호"),
            Vec::new()
        );
        assert_eq!(
            *observed.read().expect("이벤트"),
            vec![DomainEvent::SignalRaised(
                source.row().instrument_id.clone()
            )]
        );
    }

    #[test]
    fn an_older_discard_does_not_mask_a_new_submissions_input_failure() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let (bus, _) = events();
        run(
            EvaluateSignals::new(&repository, &Inputs(setup(&source)), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("before"),
            ),
        )
        .expect("발생");
        submit(&repository, "task-new", "99", &source);
        discard_current(&repository, &source.row().instrument_id);
        let error = SystemPortError::new(
            application::SystemPort::Repository,
            application::SystemFailure::InvalidData,
        );
        let result = run(
            EvaluateSignals::new(&repository, &FailingInputs(error), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("unused"),
            ),
        );
        assert_eq!(
            result,
            Ok(EvaluateSignalOutcome::Unavailable {
                cause: Box::new(application::EvaluateSignalError::Inputs(error)),
                deliveries: Vec::new(),
            })
        );
        let recovered = run(
            EvaluateSignals::new(&repository, &Inputs(setup(&source)), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("after"),
            ),
        )
        .expect("새 제출 평가");
        assert_eq!(reason(&recovered), None);
        assert_eq!(
            run(repository.current(&source.row().instrument_id))
                .expect("신호")
                .len(),
            1
        );
    }

    #[test]
    fn failed_input_read_invalidates_old_signal_and_recovery_can_reassess_same_submission() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let (bus, observed) = events();
        run(
            EvaluateSignals::new(&repository, &Inputs(setup(&source)), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("before"),
            ),
        )
        .expect("이전 신호");
        let error = SystemPortError::new(
            application::SystemPort::Repository,
            application::SystemFailure::InvalidData,
        );
        let failed = run(
            EvaluateSignals::new(&repository, &FailingInputs(error), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("failed"),
            ),
        )
        .expect("비활성화");
        match failed {
            EvaluateSignalOutcome::Unavailable { cause, deliveries } => {
                assert_eq!(*cause, application::EvaluateSignalError::Inputs(error));
                assert_eq!(deliveries.len(), 1);
            }
            EvaluateSignalOutcome::Applied { .. }
            | EvaluateSignalOutcome::NoSubmission
            | EvaluateSignalOutcome::SubmissionDiscarded => panic!("조회 오류 필요"),
        }
        assert_eq!(
            run(repository.current(&source.row().instrument_id)).expect("신호"),
            Vec::new()
        );
        assert_eq!(
            *observed.read().expect("이벤트"),
            vec![
                DomainEvent::SignalRaised(source.row().instrument_id.clone()),
                DomainEvent::SignalCleared(source.row().instrument_id.clone())
            ]
        );
        let recovered = run(
            EvaluateSignals::new(&repository, &Inputs(setup(&source)), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("after"),
            ),
        )
        .expect("복구");
        assert_eq!(reason(&recovered), None);
        assert_eq!(
            run(repository.current(&source.row().instrument_id))
                .expect("신호")
                .len(),
            1
        );
    }

    fn assert_unavailable_input(outcome: EvaluateSignalOutcome, error: SystemPortError) {
        match outcome {
            EvaluateSignalOutcome::Unavailable { cause, .. } => {
                assert_eq!(*cause, application::EvaluateSignalError::Inputs(error));
            }
            EvaluateSignalOutcome::Applied { .. }
            | EvaluateSignalOutcome::NoSubmission
            | EvaluateSignalOutcome::SubmissionDiscarded => panic!("조회 오류 필요"),
        }
    }

    #[test]
    fn recovery_after_input_failure_preserves_the_buy_history_restriction() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let (bus, observed) = events();
        let inputs = Inputs(with_costs(setup(&source)));
        let usecase = EvaluateSignals::new(&repository, &inputs, &bus);
        let first = run(usecase.execute(
            &source.row().instrument_id,
            fixtures::day(60),
            occurrence("original"),
        ))
        .expect("발생");
        match quantity(&first) {
            Some(domain::BuyQuantityDecision::Plan(_)) => (),
            Some(domain::BuyQuantityDecision::None(_)) | None => panic!("수량 계획 필요"),
        }
        let error = SystemPortError::new(
            application::SystemPort::Repository,
            application::SystemFailure::InvalidData,
        );
        let failed = run(
            EvaluateSignals::new(&repository, &FailingInputs(error), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("unused"),
            ),
        )
        .expect("일시 해제");
        assert_unavailable_input(failed, error);
        let recovered = run(usecase.execute(
            &source.row().instrument_id,
            fixtures::day(60),
            occurrence("new"),
        ))
        .expect("재발생");
        assert_eq!(
            quantity(&recovered),
            Some(&domain::BuyQuantityDecision::None(
                domain::NoBuyQuantity::RepeatedSignal
            ))
        );
        assert_eq!(
            run(repository.occurrences(
                &source.row().instrument_id,
                &source.order_instrument().expect("종목")
            ))
            .expect("이력")
            .len(),
            2
        );
        assert_eq!(
            *observed.read().expect("이벤트"),
            vec![
                DomainEvent::SignalRaised(source.row().instrument_id.clone()),
                DomainEvent::SignalCleared(source.row().instrument_id.clone()),
                DomainEvent::SignalRaised(source.row().instrument_id.clone())
            ]
        );
    }

    #[derive(Clone, Copy)]
    enum ReadPoint {
        Sources,
        Occurrences,
        Records,
        Assignments,
        MissingAssignment,
        MismatchedAssignment,
    }
    struct ReadOverride<'a> {
        inner: &'a MemorySignalEvaluationRepository,
        point: ReadPoint,
        error: SystemPortError,
    }
    impl EstimateSubmissionRepository for ReadOverride<'_> {
        async fn submission_records(
            &self,
            instrument: &domain::InstrumentId,
        ) -> Result<
            Vec<EstimateSubmissionRecord<application::AiRunId, application::ReasoningEffort>>,
            SystemPortError,
        > {
            match self.point {
                ReadPoint::Records => Err(self.error),
                ReadPoint::Sources
                | ReadPoint::Occurrences
                | ReadPoint::Assignments
                | ReadPoint::MissingAssignment
                | ReadPoint::MismatchedAssignment => {
                    self.inner.submission_records(instrument).await
                }
            }
        }
        async fn assignments(
            &self,
        ) -> Result<domain::EstimateAssignments<application::AiRunId>, SystemPortError> {
            match self.point {
                ReadPoint::Assignments => Err(self.error),
                ReadPoint::MissingAssignment => Ok(domain::EstimateAssignments::default()),
                ReadPoint::MismatchedAssignment => Ok(domain::EstimateAssignments::default()
                    .issue(
                        fixtures::task_id("task-old"),
                        fixtures::run_id(),
                        fixtures::eligible_for_master("104", &fixtures::master()),
                    )
                    .expect("과제")),
                ReadPoint::Records | ReadPoint::Sources | ReadPoint::Occurrences => {
                    self.inner.assignments().await
                }
            }
        }
        async fn commit_submission(
            &self,
            previous: &domain::EstimateAssignments<application::AiRunId>,
            next: &domain::EstimateAssignments<application::AiRunId>,
            records: &[EstimateSubmissionRecord<
                application::AiRunId,
                application::ReasoningEffort,
            >],
        ) -> Result<application::EstimateCommitOutcome, SystemPortError> {
            self.inner.commit_submission(previous, next, records).await
        }
    }
    impl SignalRepository for ReadOverride<'_> {
        async fn snapshot(
            &self,
            instrument: &domain::InstrumentId,
        ) -> Result<application::SignalSnapshot, SystemPortError> {
            self.inner.snapshot(instrument).await
        }
        async fn commit(
            &self,
            instrument: &domain::InstrumentId,
            expected: &application::SignalSnapshot,
            mutation: &application::SignalMutation,
        ) -> Result<application::SignalCommitOutcome, SystemPortError> {
            self.inner.commit(instrument, expected, mutation).await
        }
        async fn sources(
            &self,
            task: &domain::IssuedEstimateTaskId,
        ) -> Result<application::SignalSourceFacts, SystemPortError> {
            match self.point {
                ReadPoint::Sources => Err(self.error),
                ReadPoint::Occurrences
                | ReadPoint::Records
                | ReadPoint::Assignments
                | ReadPoint::MissingAssignment
                | ReadPoint::MismatchedAssignment => self.inner.sources(task).await,
            }
        }
        async fn occurrences(
            &self,
            instrument: &domain::InstrumentId,
            identity: &domain::ResolvedOrderInstrument,
        ) -> Result<Vec<domain::HistoricalSignalOccurrence>, SystemPortError> {
            match self.point {
                ReadPoint::Occurrences => Err(self.error),
                ReadPoint::Sources
                | ReadPoint::Records
                | ReadPoint::Assignments
                | ReadPoint::MissingAssignment
                | ReadPoint::MismatchedAssignment => {
                    self.inner.occurrences(instrument, identity).await
                }
            }
        }
        async fn current(
            &self,
            instrument: &domain::InstrumentId,
        ) -> Result<Vec<domain::HistoricalSignal>, SystemPortError> {
            self.inner.current(instrument).await
        }
    }
    impl application::SignalInvalidationRepository for ReadOverride<'_> {
        async fn invalidate(
            &self,
            instrument: &domain::InstrumentId,
            expected: &application::SignalSnapshot,
        ) -> Result<application::SignalInvalidationOutcome, SystemPortError> {
            application::SignalInvalidationRepository::invalidate(self.inner, instrument, expected)
                .await
        }
    }

    #[test]
    fn failed_source_or_history_reads_clear_old_signal_and_preserve_the_failure() {
        let source = fixtures::master();
        for point in [ReadPoint::Sources, ReadPoint::Occurrences] {
            let repository = repository();
            submit(&repository, "task-old", "99", &source);
            let (bus, observed) = events();
            run(
                EvaluateSignals::new(&repository, &Inputs(setup(&source)), &bus).execute(
                    &source.row().instrument_id,
                    fixtures::day(60),
                    occurrence("before"),
                ),
            )
            .expect("이전 신호");
            let error = SystemPortError::new(
                application::SystemPort::Repository,
                application::SystemFailure::InvalidData,
            );
            let wrapper = ReadOverride {
                inner: &repository,
                point,
                error,
            };
            let outcome = run(
                EvaluateSignals::new(&wrapper, &Inputs(setup(&source)), &bus).execute(
                    &source.row().instrument_id,
                    fixtures::day(60),
                    occurrence("failed"),
                ),
            )
            .expect("비활성화");
            let expected = match point {
                ReadPoint::Sources => application::EvaluateSignalError::Sources(error),
                ReadPoint::Occurrences => application::EvaluateSignalError::Occurrences(error),
                ReadPoint::Records
                | ReadPoint::Assignments
                | ReadPoint::MissingAssignment
                | ReadPoint::MismatchedAssignment => panic!("조회 지점 불일치"),
            };
            match outcome {
                EvaluateSignalOutcome::Unavailable { cause, deliveries } => {
                    assert_eq!(*cause, expected);
                    assert_eq!(deliveries.len(), 1);
                }
                EvaluateSignalOutcome::Applied { .. }
                | EvaluateSignalOutcome::NoSubmission
                | EvaluateSignalOutcome::SubmissionDiscarded => panic!("조회 오류 필요"),
            }
            assert_eq!(
                run(repository.current(&source.row().instrument_id)).expect("신호"),
                Vec::new()
            );
            assert_eq!(
                *observed.read().expect("이벤트"),
                vec![
                    DomainEvent::SignalRaised(source.row().instrument_id.clone()),
                    DomainEvent::SignalCleared(source.row().instrument_id.clone())
                ]
            );
        }
    }

    fn expected_prerequisite_error(
        point: ReadPoint,
        error: SystemPortError,
    ) -> application::EvaluateSignalError {
        match point {
            ReadPoint::Records | ReadPoint::Assignments => {
                application::EvaluateSignalError::Storage(error)
            }
            ReadPoint::MissingAssignment => application::EvaluateSignalError::Assignment(
                domain::EstimateAssignmentError::UnknownTask,
            ),
            ReadPoint::MismatchedAssignment => application::EvaluateSignalError::Preparation(
                domain::SignalPreparationError::SubmissionMismatch,
            ),
            ReadPoint::Sources | ReadPoint::Occurrences => panic!("조회 지점 불일치"),
        }
    }

    #[test]
    fn prerequisite_read_and_preparation_failures_clear_the_old_signal() {
        let source = fixtures::master();
        for point in [
            ReadPoint::Records,
            ReadPoint::Assignments,
            ReadPoint::MissingAssignment,
            ReadPoint::MismatchedAssignment,
        ] {
            let repository = repository();
            submit(&repository, "task-old", "99", &source);
            let (bus, observed) = events();
            run(
                EvaluateSignals::new(&repository, &Inputs(setup(&source)), &bus).execute(
                    &source.row().instrument_id,
                    fixtures::day(60),
                    occurrence("before"),
                ),
            )
            .expect("이전 신호");
            let error = SystemPortError::new(
                application::SystemPort::Repository,
                application::SystemFailure::InvalidData,
            );
            let wrapper = ReadOverride {
                inner: &repository,
                point,
                error,
            };
            let outcome = run(
                EvaluateSignals::new(&wrapper, &Inputs(setup(&source)), &bus).execute(
                    &source.row().instrument_id,
                    fixtures::day(60),
                    occurrence("failed"),
                ),
            )
            .expect("비활성화");
            let expected = expected_prerequisite_error(point, error);
            match outcome {
                EvaluateSignalOutcome::Unavailable { cause, deliveries } => {
                    assert_eq!(*cause, expected);
                    assert_eq!(deliveries.len(), 1);
                }
                EvaluateSignalOutcome::Applied { .. }
                | EvaluateSignalOutcome::NoSubmission
                | EvaluateSignalOutcome::SubmissionDiscarded => panic!("조회 오류 필요"),
            }
            assert_eq!(
                run(repository.current(&source.row().instrument_id)).expect("신호"),
                Vec::new()
            );
            assert_eq!(
                *observed.read().expect("이벤트"),
                vec![
                    DomainEvent::SignalRaised(source.row().instrument_id.clone()),
                    DomainEvent::SignalCleared(source.row().instrument_id.clone())
                ]
            );
        }
    }

    #[test]
    fn failed_invalidation_preserves_both_errors_and_never_emits_a_clear_event() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let (bus, observed) = events();
        run(
            EvaluateSignals::new(&repository, &Inputs(setup(&source)), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("before"),
            ),
        )
        .expect("이전 신호");
        let read_error = SystemPortError::new(
            application::SystemPort::Repository,
            application::SystemFailure::InvalidData,
        );
        let write_error = SystemPortError::new(
            application::SystemPort::Repository,
            application::SystemFailure::RepositoryIntegrity,
        );
        repository.fail_next_commit(write_error);
        let result = run(
            EvaluateSignals::new(&repository, &FailingInputs(read_error), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("failed"),
            ),
        );
        assert_eq!(
            result,
            Err(application::EvaluateSignalError::Invalidation {
                cause: Box::new(application::EvaluateSignalError::Inputs(read_error)),
                error: write_error
            })
        );
        assert_eq!(
            run(repository.current(&source.row().instrument_id))
                .expect("신호")
                .len(),
            1
        );
        assert_eq!(
            *observed.read().expect("이벤트"),
            vec![DomainEvent::SignalRaised(
                source.row().instrument_id.clone()
            )]
        );
    }

    struct FailOldThenNew<'a> {
        repository: &'a MemorySignalEvaluationRepository,
        source: MasterInstrument,
        input: EvaluateSignalInputs,
        error: SystemPortError,
        calls: std::sync::atomic::AtomicUsize,
    }
    impl SignalEvaluationData for FailOldThenNew<'_> {
        fn inputs(
            &self,
            _record: &EstimateSubmissionRecord<application::AiRunId, application::ReasoningEffort>,
            _now: Timestamp,
        ) -> impl Future<Output = Result<EvaluateSignalInputs, SystemPortError>> + Send {
            let result = if self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                submit(self.repository, "task-new", "98", &self.source);
                Err(self.error)
            } else {
                Ok(self.input.clone())
            };
            std::future::ready(result)
        }
    }

    #[test]
    fn stale_read_failure_does_not_clear_a_newer_submission() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let (bus, observed) = events();
        run(
            EvaluateSignals::new(&repository, &Inputs(setup(&source)), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("before"),
            ),
        )
        .expect("이전 신호");
        let inputs = FailOldThenNew {
            repository: &repository,
            source: source.clone(),
            input: setup(&source),
            error: SystemPortError::new(
                application::SystemPort::Repository,
                application::SystemFailure::InvalidData,
            ),
            calls: std::sync::atomic::AtomicUsize::new(0),
        };
        let result = run(EvaluateSignals::new(&repository, &inputs, &bus).execute(
            &source.row().instrument_id,
            fixtures::day(60),
            occurrence("retry"),
        ))
        .expect("재평가");
        assert_eq!(reason(&result), None);
        assert_eq!(inputs.calls.load(std::sync::atomic::Ordering::SeqCst), 2);
        let snapshot = run(repository.snapshot(&source.row().instrument_id)).expect("현재");
        assert_eq!(
            snapshot.current.expect("신호").submission.as_estimate_id(),
            &fixtures::task_id("task-new")
        );
        assert_eq!(
            *observed.read().expect("이벤트"),
            vec![DomainEvent::SignalRaised(
                source.row().instrument_id.clone()
            )]
        );
    }

    struct DiscardOldThenNew<'a> {
        repository: &'a MemorySignalEvaluationRepository,
        source: MasterInstrument,
        input: EvaluateSignalInputs,
        error: SystemPortError,
        calls: std::sync::atomic::AtomicUsize,
    }
    impl SignalEvaluationData for DiscardOldThenNew<'_> {
        fn inputs(
            &self,
            _record: &EstimateSubmissionRecord<application::AiRunId, application::ReasoningEffort>,
            _now: Timestamp,
        ) -> impl Future<Output = Result<EvaluateSignalInputs, SystemPortError>> + Send {
            let result = if self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                discard_current(self.repository, &self.source.row().instrument_id);
                submit(self.repository, "task-new", "98", &self.source);
                Err(self.error)
            } else {
                Ok(self.input.clone())
            };
            std::future::ready(result)
        }
    }

    #[test]
    fn discarded_stale_submission_does_not_hide_a_concurrent_new_submission() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let (bus, _) = events();
        run(
            EvaluateSignals::new(&repository, &Inputs(setup(&source)), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("before"),
            ),
        )
        .expect("이전 신호");
        let inputs = DiscardOldThenNew {
            repository: &repository,
            source: source.clone(),
            input: setup(&source),
            error: SystemPortError::new(
                application::SystemPort::Repository,
                application::SystemFailure::InvalidData,
            ),
            calls: std::sync::atomic::AtomicUsize::new(0),
        };
        let result = run(EvaluateSignals::new(&repository, &inputs, &bus).execute(
            &source.row().instrument_id,
            fixtures::day(60),
            occurrence("retry"),
        ))
        .expect("새 제출 재평가");
        assert_eq!(reason(&result), None);
        assert_eq!(inputs.calls.load(std::sync::atomic::Ordering::SeqCst), 2);
        let snapshot = run(repository.snapshot(&source.row().instrument_id)).expect("현재");
        assert_eq!(
            snapshot.current.expect("신호").submission.as_estimate_id(),
            &fixtures::task_id("task-new")
        );
    }

    #[test]
    fn invalidation_with_no_current_signal_returns_the_read_failure_without_an_event() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let (bus, observed) = events();
        let error = SystemPortError::new(
            application::SystemPort::Repository,
            application::SystemFailure::InvalidData,
        );
        let result = run(
            EvaluateSignals::new(&repository, &FailingInputs(error), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("unused"),
            ),
        )
        .expect("실패 기록");
        match result {
            EvaluateSignalOutcome::Unavailable { cause, deliveries } => {
                assert_eq!(*cause, application::EvaluateSignalError::Inputs(error));
                assert_eq!(deliveries, Vec::new());
            }
            EvaluateSignalOutcome::Applied { .. }
            | EvaluateSignalOutcome::NoSubmission
            | EvaluateSignalOutcome::SubmissionDiscarded => panic!("조회 오류 필요"),
        }
        assert_eq!(*observed.read().expect("이벤트"), Vec::new());
        assert_eq!(
            run(repository.current(&source.row().instrument_id)).expect("신호"),
            Vec::new()
        );
    }

    struct RacingFailures {
        error: SystemPortError,
        barrier: std::sync::Barrier,
        calls: std::sync::atomic::AtomicUsize,
    }
    impl SignalEvaluationData for RacingFailures {
        fn inputs(
            &self,
            _record: &EstimateSubmissionRecord<application::AiRunId, application::ReasoningEffort>,
            _now: Timestamp,
        ) -> impl Future<Output = Result<EvaluateSignalInputs, SystemPortError>> + Send {
            if self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 2 {
                self.barrier.wait();
            }
            std::future::ready(Err(self.error))
        }
    }

    fn assert_unavailable(result: EvaluateSignalOutcome, error: SystemPortError) {
        match result {
            EvaluateSignalOutcome::Unavailable { cause, deliveries } => {
                assert_eq!(*cause, application::EvaluateSignalError::Inputs(error));
                assert!(deliveries.len() <= 1);
            }
            EvaluateSignalOutcome::Applied { .. }
            | EvaluateSignalOutcome::NoSubmission
            | EvaluateSignalOutcome::SubmissionDiscarded => panic!("조회 오류 필요"),
        }
    }

    #[test]
    fn concurrent_input_failures_clear_once() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let (bus, observed) = events();
        run(
            EvaluateSignals::new(&repository, &Inputs(setup(&source)), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("before"),
            ),
        )
        .expect("이전 신호");
        let error = SystemPortError::new(
            application::SystemPort::Repository,
            application::SystemFailure::InvalidData,
        );
        let failing = RacingFailures {
            error,
            barrier: std::sync::Barrier::new(2),
            calls: std::sync::atomic::AtomicUsize::new(0),
        };
        std::thread::scope(|scope| {
            let first = scope.spawn(|| {
                run(EvaluateSignals::new(&repository, &failing, &bus).execute(
                    &source.row().instrument_id,
                    fixtures::day(60),
                    occurrence("first"),
                ))
            });
            let second = scope.spawn(|| {
                run(EvaluateSignals::new(&repository, &failing, &bus).execute(
                    &source.row().instrument_id,
                    fixtures::day(60),
                    occurrence("second"),
                ))
            });
            assert_unavailable(first.join().expect("스레드").expect("비활성화"), error);
            assert_unavailable(second.join().expect("스레드").expect("비활성화"), error);
        });
        assert_eq!(
            *observed.read().expect("이벤트"),
            vec![
                DomainEvent::SignalRaised(source.row().instrument_id.clone()),
                DomainEvent::SignalCleared(source.row().instrument_id.clone())
            ]
        );
        assert_eq!(
            run(repository.current(&source.row().instrument_id)).expect("신호"),
            Vec::new()
        );
    }
    #[test]
    fn missing_restore_basis_never_commits_a_current_signal() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let (bus, observed) = events();
        let mut inputs = setup(&source);
        inputs.restoration = None;
        let result = run(
            EvaluateSignals::new(&repository, &Inputs(inputs), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("missing-restore"),
            ),
        )
        .expect("평가");
        match result {
            EvaluateSignalOutcome::Unavailable { cause, .. } => assert_eq!(
                *cause,
                application::EvaluateSignalError::RestorationUnavailable
            ),
            EvaluateSignalOutcome::Applied { .. }
            | EvaluateSignalOutcome::NoSubmission
            | EvaluateSignalOutcome::SubmissionDiscarded => panic!("복원 근거 실패 필요"),
        }
        assert_eq!(
            run(repository.current(&source.row().instrument_id)).expect("현재"),
            Vec::new()
        );
        assert_eq!(*observed.read().expect("이벤트"), Vec::new());
    }

    struct FailingRule {
        input: EvaluateSignalInputs,
        error: SystemPortError,
    }
    impl SignalEvaluationData for FailingRule {
        fn inputs(
            &self,
            record: &EstimateSubmissionRecord<application::AiRunId, application::ReasoningEffort>,
            _now: Timestamp,
        ) -> impl Future<Output = Result<EvaluateSignalInputs, SystemPortError>> + Send {
            std::future::ready(Ok(prepare_restore(self.input.clone(), record)))
        }
        fn rule(
            &self,
            _record: &EstimateSubmissionRecord<application::AiRunId, application::ReasoningEffort>,
            _now: Timestamp,
        ) -> impl Future<Output = Result<domain::SignalRule, SystemPortError>> + Send {
            std::future::ready(Err(self.error))
        }
    }

    #[test]
    fn failed_rule_data_read_keeps_the_current_signal_and_reports_the_error() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let (bus, observed) = events();
        run(
            EvaluateSignals::new(&repository, &Inputs(setup(&source)), &bus).execute(
                &source.row().instrument_id,
                fixtures::day(60),
                occurrence("before"),
            ),
        )
        .expect("이전 신호");
        let error = SystemPortError::new(
            application::SystemPort::Repository,
            application::SystemFailure::InvalidData,
        );
        let failed = run(EvaluateSignals::new(
            &repository,
            &FailingRule {
                input: setup(&source),
                error,
            },
            &bus,
        )
        .execute(
            &source.row().instrument_id,
            fixtures::day(60),
            occurrence("failed"),
        ));
        assert_eq!(failed, Err(application::EvaluateSignalError::Inputs(error)));
        assert_eq!(
            run(repository.current(&source.row().instrument_id))
                .expect("신호")
                .len(),
            1
        );
        assert_eq!(
            *observed.read().expect("이벤트"),
            vec![DomainEvent::SignalRaised(
                source.row().instrument_id.clone()
            )]
        );
    }
}
