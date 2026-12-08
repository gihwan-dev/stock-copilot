#[cfg(test)]
mod tests {
    use application::{
        AiEvent, AiEventStream, AiProvider, AiRunId, AiUsage, ChatHistory, Clock, InformationError,
        IntradayReviewOutcome, IntradayReviewSubject, IsolationCheck, RunInput, RunIntradayReview,
        RunKind, RunSpec, estimate_prompt_source,
    };
    use domain::{InstrumentId, Nanosecond, OffsetSeconds, Timestamp, UnixSeconds, UntrustedText};
    use std::future::{Future, ready};
    use std::sync::RwLock;
    use std::task::{Context, Poll, Waker};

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

    struct FixedClock(Timestamp);

    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            self.0
        }
    }

    struct OneEvent(Option<AiEvent>);

    impl AiEventStream for OneEvent {
        fn next(
            &mut self,
        ) -> impl Future<Output = Result<Option<AiEvent>, InformationError>> + Send {
            ready(Ok(self.0.take()))
        }
    }

    struct CapturingAi {
        captured: RwLock<Vec<String>>,
    }

    impl AiProvider for CapturingAi {
        type Stream = OneEvent;

        fn run(
            &self,
            spec: RunSpec,
        ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
            if let RunInput::Analysis(prompt) = spec.input() {
                self.captured
                    .write()
                    .expect("잠금")
                    .push(prompt.as_str().to_owned());
            }
            ready(Ok(OneEvent(Some(AiEvent::IsolationChecked(
                IsolationCheck::Passed,
            )))))
        }

        fn resume(
            &self,
            _spec: RunSpec,
            _history: ChatHistory,
            _message: UntrustedText,
        ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
            ready(Ok(OneEvent(None)))
        }

        fn usage(&self) -> impl Future<Output = Result<AiUsage, InformationError>> + Send {
            ready(Ok(AiUsage::Unknown))
        }

        fn interrupt(
            &self,
            _run_id: &AiRunId,
        ) -> impl Future<Output = Result<(), InformationError>> + Send {
            ready(Ok(()))
        }

        fn verify_isolation(
            &self,
            _kind: RunKind,
        ) -> impl Future<Output = Result<IsolationCheck, InformationError>> + Send {
            ready(Ok(IsolationCheck::Passed))
        }
    }

    #[test]
    fn estimate_prompt_requires_korean_rationale_counterargument_and_thesis_even_without_news() {
        let prompt = estimate_prompt_source();
        let text = prompt.as_str();
        assert!(text.contains("rationale"));
        assert!(text.contains("counterargument"));
        assert!(text.contains("update_thesis"));
        assert!(text.contains("한국어"));
        assert!(text.contains("비어 있더라도"));
    }

    #[test]
    fn intraday_review_prompt_requires_korean_rationale_counterargument_and_thesis() {
        let provider = CapturingAi {
            captured: RwLock::new(Vec::new()),
        };
        let clock = FixedClock(
            Timestamp::from_parts(
                UnixSeconds::new(1_795_995_600),
                Nanosecond::new(0),
                OffsetSeconds::new(32_400),
            )
            .expect("시각"),
        );
        let subject =
            IntradayReviewSubject::PriceMove(InstrumentId::try_new("005387").expect("종목"));
        let outcome = run(RunIntradayReview {
            ai: &provider,
            clock: &clock,
        }
        .execute(&subject));
        assert_eq!(outcome, IntradayReviewOutcome::Completed);
        let prompts = provider.captured.read().expect("잠금");
        let text = prompts.first().expect("프롬프트");
        assert!(text.contains("rationale"));
        assert!(text.contains("counterargument"));
        assert!(text.contains("update_thesis"));
        assert!(text.contains("한국어"));
    }
}
