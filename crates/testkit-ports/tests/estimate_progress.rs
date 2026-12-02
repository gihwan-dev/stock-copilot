#[cfg(test)]
mod tests {
    use application::{
        BackgroundBudget, CycleAdmission, CycleProgress, EstimateProgress, EstimateStep,
        RunEstimateCycle, SingleEstimateOutcome, SingleEstimateRunner, SystemFailure, SystemPort,
        SystemPortError, TrackedUniverse, TrackingTarget, Watchlist, WatchlistEntry,
    };
    use domain::{InstrumentId, Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
    use std::{
        collections::VecDeque,
        future::Future,
        sync::RwLock,
        task::{Context, Poll, Waker},
    };
    use testkit_ports::SteppedClock;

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
    fn at(value: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(value),
            Nanosecond::new(0),
            OffsetSeconds::new(32400),
        )
        .expect("시각")
    }
    fn id(value: &str) -> InstrumentId {
        InstrumentId::try_new(value).expect("종목")
    }
    fn universe() -> TrackedUniverse {
        TrackedUniverse::compose(
            &[id("held-a"), id("both")],
            &Watchlist::try_from_entries(vec![
                WatchlistEntry::new(id("both"), at(1)),
                WatchlistEntry::new(id("watch-b"), at(1)),
            ])
            .expect("관심"),
            &[id("candidate-c")],
        )
    }

    #[derive(Debug, Default)]
    struct Runner {
        calls: RwLock<Vec<InstrumentId>>,
        failing: Option<InstrumentId>,
        skipping: Option<InstrumentId>,
    }
    impl SingleEstimateRunner for Runner {
        fn estimate(
            &self,
            target: &TrackingTarget,
        ) -> impl Future<Output = Result<SingleEstimateOutcome, SystemPortError>> + Send {
            self.calls
                .write()
                .expect("잠금")
                .push(target.instrument().clone());
            let result = if self.failing.as_ref() == Some(target.instrument()) {
                Err(SystemPortError::new(
                    SystemPort::Repository,
                    SystemFailure::InvalidData,
                ))
            } else if self.skipping.as_ref() == Some(target.instrument()) {
                Ok(SingleEstimateOutcome::NoTask)
            } else {
                Ok(SingleEstimateOutcome::Submitted)
            };
            std::future::ready(result)
        }
    }

    #[derive(Debug)]
    struct Budget {
        replies: RwLock<VecDeque<Result<CycleAdmission, SystemPortError>>>,
    }
    impl Budget {
        fn new(replies: Vec<Result<CycleAdmission, SystemPortError>>) -> Self {
            Self {
                replies: RwLock::new(replies.into_iter().collect()),
            }
        }
    }
    impl BackgroundBudget for Budget {
        fn admit(
            &self,
            _now: Timestamp,
        ) -> impl Future<Output = Result<CycleAdmission, SystemPortError>> + Send {
            let reply = self
                .replies
                .write()
                .expect("잠금")
                .pop_front()
                .unwrap_or(Ok(CycleAdmission::Admitted));
            std::future::ready(reply)
        }
        fn release(
            &self,
            _now: Timestamp,
        ) -> impl Future<Output = Result<(), SystemPortError>> + Send {
            std::future::ready(Ok(()))
        }
    }

    #[derive(Debug, Default)]
    struct Recorder(RwLock<Vec<(InstrumentId, EstimateStep)>>);
    impl EstimateProgress for Recorder {
        fn mark(&self, instrument: &InstrumentId, step: EstimateStep) {
            self.0
                .write()
                .expect("잠금")
                .push((instrument.clone(), step));
        }
    }
    impl Recorder {
        fn steps(&self) -> Vec<(InstrumentId, EstimateStep)> {
            self.0.read().expect("잠금").clone()
        }
    }

    const SUBMITTED: EstimateStep = EstimateStep::Finished(SingleEstimateOutcome::Submitted);

    #[test]
    fn every_target_is_queued_first_then_runs_and_finishes_in_turn() {
        let runner = Runner {
            failing: Some(id("both")),
            skipping: Some(id("watch-b")),
            ..Runner::default()
        };
        let budget = Budget::new(Vec::new());
        let clock = SteppedClock::new(at(100));
        let recorder = Recorder::default();
        let report = run(RunEstimateCycle::new(&runner, &budget, &clock)
            .observed(&recorder)
            .execute(&universe(), None))
        .expect("순환");
        assert_eq!(report.progress, CycleProgress::Finished);
        assert_eq!(
            recorder.steps(),
            vec![
                (id("held-a"), EstimateStep::Queued),
                (id("both"), EstimateStep::Queued),
                (id("watch-b"), EstimateStep::Queued),
                (id("held-a"), EstimateStep::Running),
                (id("held-a"), SUBMITTED),
                (id("both"), EstimateStep::Running),
                (
                    id("both"),
                    EstimateStep::Finished(SingleEstimateOutcome::Failed)
                ),
                (id("watch-b"), EstimateStep::Running),
                (
                    id("watch-b"),
                    EstimateStep::Finished(SingleEstimateOutcome::NoTask)
                ),
            ]
        );
    }

    #[test]
    fn a_pause_releases_the_targets_that_were_still_queued() {
        let runner = Runner::default();
        let budget = Budget::new(vec![
            Ok(CycleAdmission::Admitted),
            Ok(CycleAdmission::Paused { resumes_at: None }),
        ]);
        let clock = SteppedClock::new(at(100));
        let recorder = Recorder::default();
        let report = run(RunEstimateCycle::new(&runner, &budget, &clock)
            .observed(&recorder)
            .execute(&universe(), None))
        .expect("순환");
        assert_eq!(
            report.progress,
            CycleProgress::Paused {
                resume_after: Some(id("held-a")),
                resumes_at: None,
            }
        );
        assert_eq!(
            recorder.steps(),
            vec![
                (id("held-a"), EstimateStep::Queued),
                (id("both"), EstimateStep::Queued),
                (id("watch-b"), EstimateStep::Queued),
                (id("held-a"), EstimateStep::Running),
                (id("held-a"), SUBMITTED),
                (id("both"), EstimateStep::Released),
                (id("watch-b"), EstimateStep::Released),
            ]
        );
    }

    #[test]
    fn a_budget_error_still_releases_what_was_queued() {
        let runner = Runner::default();
        let budget = Budget::new(vec![
            Ok(CycleAdmission::Admitted),
            Err(SystemPortError::new(
                SystemPort::Repository,
                SystemFailure::InvalidData,
            )),
        ]);
        let clock = SteppedClock::new(at(100));
        let recorder = Recorder::default();
        let outcome = run(RunEstimateCycle::new(&runner, &budget, &clock)
            .observed(&recorder)
            .execute(&universe(), None));
        assert_eq!(
            outcome,
            Err(SystemPortError::new(
                SystemPort::Repository,
                SystemFailure::InvalidData,
            ))
        );
        assert_eq!(
            recorder.steps().into_iter().skip(5).collect::<Vec<_>>(),
            vec![
                (id("both"), EstimateStep::Released),
                (id("watch-b"), EstimateStep::Released),
            ]
        );
    }

    #[test]
    fn a_resumed_cycle_only_queues_what_is_left() {
        let runner = Runner::default();
        let budget = Budget::new(Vec::new());
        let clock = SteppedClock::new(at(100));
        let recorder = Recorder::default();
        let _report = run(RunEstimateCycle::new(&runner, &budget, &clock)
            .observed(&recorder)
            .execute(&universe(), Some(&id("both"))))
        .expect("순환");
        assert_eq!(
            recorder.steps(),
            vec![
                (id("watch-b"), EstimateStep::Queued),
                (id("watch-b"), EstimateStep::Running),
                (id("watch-b"), SUBMITTED),
            ]
        );
    }

    #[test]
    fn a_selected_run_estimates_the_chosen_instruments_candidates_included() {
        let runner = Runner::default();
        let budget = Budget::new(Vec::new());
        let clock = SteppedClock::new(at(100));
        let recorder = Recorder::default();
        let report = run(RunEstimateCycle::new(&runner, &budget, &clock)
            .observed(&recorder)
            .execute_selected(
                &universe(),
                &[id("watch-b"), id("candidate-c"), id("unknown")],
            ))
        .expect("선택 실행");
        assert_eq!(
            *runner.calls.read().expect("잠금"),
            vec![id("watch-b"), id("candidate-c")]
        );
        assert_eq!(
            report.attempted,
            vec![
                (id("watch-b"), SingleEstimateOutcome::Submitted),
                (id("candidate-c"), SingleEstimateOutcome::Submitted),
            ]
        );
        assert_eq!(report.progress, CycleProgress::Finished);
        assert_eq!(
            recorder.steps(),
            vec![
                (id("watch-b"), EstimateStep::Queued),
                (id("candidate-c"), EstimateStep::Queued),
                (id("watch-b"), EstimateStep::Running),
                (id("watch-b"), SUBMITTED),
                (id("candidate-c"), EstimateStep::Running),
                (id("candidate-c"), SUBMITTED),
            ]
        );
    }

    #[test]
    fn the_whole_cycle_still_leaves_candidates_out() {
        let runner = Runner::default();
        let budget = Budget::new(Vec::new());
        let clock = SteppedClock::new(at(100));
        let _report =
            run(RunEstimateCycle::new(&runner, &budget, &clock).execute(&universe(), None))
                .expect("순환");
        assert_eq!(
            *runner.calls.read().expect("잠금"),
            vec![id("held-a"), id("both"), id("watch-b")]
        );
    }

    #[derive(Debug, Default)]
    struct Batches(RwLock<Vec<(Vec<InstrumentId>, EstimateStep)>>);
    impl EstimateProgress for Batches {
        fn mark(&self, _instrument: &InstrumentId, _step: EstimateStep) {}
        fn mark_each(&self, instruments: &[&InstrumentId], step: EstimateStep) {
            self.0.write().expect("잠금").push((
                instruments.iter().map(|found| (*found).clone()).collect(),
                step,
            ));
        }
    }

    #[test]
    fn queued_and_released_targets_are_reported_as_one_batch_each() {
        let runner = Runner::default();
        let budget = Budget::new(vec![
            Ok(CycleAdmission::Admitted),
            Ok(CycleAdmission::Paused { resumes_at: None }),
        ]);
        let clock = SteppedClock::new(at(100));
        let batches = Batches::default();
        let _report = run(RunEstimateCycle::new(&runner, &budget, &clock)
            .observed(&batches)
            .execute(&universe(), None))
        .expect("순환");
        assert_eq!(
            *batches.0.read().expect("잠금"),
            vec![
                (
                    vec![id("held-a"), id("both"), id("watch-b")],
                    EstimateStep::Queued
                ),
                (vec![id("both"), id("watch-b")], EstimateStep::Released),
            ]
        );
    }

    #[test]
    fn a_selected_run_stops_at_the_budget_like_the_cycle_does() {
        let runner = Runner::default();
        let budget = Budget::new(vec![Ok(CycleAdmission::Paused {
            resumes_at: Some(at(500)),
        })]);
        let clock = SteppedClock::new(at(100));
        let recorder = Recorder::default();
        let report = run(RunEstimateCycle::new(&runner, &budget, &clock)
            .observed(&recorder)
            .execute_selected(&universe(), &[id("held-a")]))
        .expect("선택 실행");
        assert_eq!(
            *runner.calls.read().expect("잠금"),
            Vec::<InstrumentId>::new()
        );
        assert_eq!(
            report.progress,
            CycleProgress::Paused {
                resume_after: None,
                resumes_at: Some(at(500)),
            }
        );
        assert_eq!(
            recorder.steps(),
            vec![
                (id("held-a"), EstimateStep::Queued),
                (id("held-a"), EstimateStep::Released),
            ]
        );
    }
}
