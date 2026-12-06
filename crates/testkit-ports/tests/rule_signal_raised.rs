#[cfg(test)]
mod tests {
    mod a27_fixtures;
    mod d56_evidence;
    use a27_fixtures as fixtures;
    use application::{
        EvaluateSignalInputs, EvaluateSignals, EventBusBuilder, SignalEvaluationData,
        SignalRepository, SubmitEstimate, SystemPortError, WriteCompleted,
    };
    use domain::{
        BuySignalOccurrenceId, BuySignalRecord, Calibration, CalibrationSnapshot,
        EstimateSubmissionRecord, InvestorProfile, Market, MasterInstrument, MasterInstrumentFacts,
        Policy, RaisedSignal, SectorAssignments, Timestamp,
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

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Side {
        Buy,
        Sell,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Raised {
        side: Side,
        occurrence: Option<BuySignalOccurrenceId>,
        at: Timestamp,
    }

    struct Hooked {
        input: EvaluateSignalInputs,
        raised: Arc<RwLock<Vec<Raised>>>,
    }

    impl SignalEvaluationData for Hooked {
        fn inputs(
            &self,
            record: &EstimateSubmissionRecord<application::AiRunId, application::ReasoningEffort>,
            _now: Timestamp,
        ) -> impl Future<Output = Result<EvaluateSignalInputs, SystemPortError>> + Send {
            std::future::ready(Ok(prepare_restore(self.input.clone(), record)))
        }

        fn raised(
            &self,
            _record: &EstimateSubmissionRecord<application::AiRunId, application::ReasoningEffort>,
            signal: &RaisedSignal,
            occurrence: Option<&BuySignalRecord>,
            now: Timestamp,
        ) -> impl Future<Output = WriteCompleted> + Send {
            let side = match signal {
                RaisedSignal::Buy(_) => Side::Buy,
                RaisedSignal::Sell(_) => Side::Sell,
            };
            self.raised.write().expect("기록").push(Raised {
                side,
                occurrence: occurrence.map(|record| record.id().clone()),
                at: now,
            });
            std::future::ready(WriteCompleted)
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

    fn hooked(input: EvaluateSignalInputs) -> (Hooked, Arc<RwLock<Vec<Raised>>>) {
        let raised = Arc::new(RwLock::new(Vec::new()));
        (
            Hooked {
                input,
                raised: Arc::clone(&raised),
            },
            raised,
        )
    }

    fn occurrence(name: &str) -> BuySignalOccurrenceId {
        BuySignalOccurrenceId::try_new(name).expect("발생 ID")
    }

    #[test]
    fn a_new_buy_signal_calls_the_hook_once_and_an_unchanged_one_does_not() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let bus = EventBusBuilder::default().build();
        let (data, raised) = hooked(setup(&source));
        let usecase = EvaluateSignals::new(&repository, &data, &bus);
        run(usecase.execute(
            &source.row().instrument_id,
            fixtures::day(60),
            occurrence("first"),
        ))
        .expect("평가");
        run(usecase.execute(
            &source.row().instrument_id,
            fixtures::day(60),
            occurrence("second"),
        ))
        .expect("재평가");
        assert_eq!(
            *raised.read().expect("기록"),
            vec![Raised {
                side: Side::Buy,
                occurrence: Some(occurrence("first")),
                at: fixtures::day(60),
            }]
        );
    }

    #[test]
    fn clearing_a_signal_does_not_call_the_hook() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let bus = EventBusBuilder::default().build();
        let (first, _first_raised) = hooked(setup(&source));
        run(EvaluateSignals::new(&repository, &first, &bus).execute(
            &source.row().instrument_id,
            fixtures::day(60),
            occurrence("first"),
        ))
        .expect("발생");
        let mut missing = setup(&source);
        missing.calibration = None;
        let (cleared, raised) = hooked(missing);
        run(EvaluateSignals::new(&repository, &cleared, &bus).execute(
            &source.row().instrument_id,
            fixtures::day(60),
            occurrence("other"),
        ))
        .expect("해제");
        assert_eq!(*raised.read().expect("기록"), Vec::new());
        assert_eq!(
            run(repository.current(&source.row().instrument_id)).expect("현재"),
            Vec::new()
        );
    }

    #[test]
    fn a_reversed_signal_calls_the_hook_with_the_new_direction() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let bus = EventBusBuilder::default().build();
        let (buy, _buy_raised) = hooked(setup(&source));
        run(EvaluateSignals::new(&repository, &buy, &bus).execute(
            &source.row().instrument_id,
            fixtures::day(60),
            occurrence("buy"),
        ))
        .expect("매수");
        submit(&repository, "task-new", "10", &source);
        let mut input = setup(&source);
        input.valuation = Some(portfolio_with_holding(&source));
        let (sell, raised) = hooked(input);
        run(EvaluateSignals::new(&repository, &sell, &bus).execute(
            &source.row().instrument_id,
            fixtures::day(60),
            occurrence("unused"),
        ))
        .expect("매도");
        let recorded = raised.read().expect("기록").clone();
        assert_eq!(
            recorded.iter().map(|item| item.side).collect::<Vec<_>>(),
            vec![Side::Sell]
        );
    }

    #[test]
    fn a_failed_commit_does_not_call_the_hook() {
        let source = fixtures::master();
        let repository = repository();
        submit(&repository, "task-old", "99", &source);
        let error = SystemPortError::new(
            application::SystemPort::Repository,
            application::SystemFailure::InvalidData,
        );
        repository.fail_next_commit(error);
        let bus = EventBusBuilder::default().build();
        let (data, raised) = hooked(setup(&source));
        let result = run(EvaluateSignals::new(&repository, &data, &bus).execute(
            &source.row().instrument_id,
            fixtures::day(60),
            occurrence("failed"),
        ));
        assert_eq!(
            result,
            Err(application::EvaluateSignalError::Storage(error))
        );
        assert_eq!(*raised.read().expect("기록"), Vec::new());
    }
}
