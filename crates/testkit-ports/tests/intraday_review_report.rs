#[cfg(test)]
mod tests {
    use application::{
        AiEvent, InformationError, IntradayReviewOutcome, IntradayReviewReport,
        IntradayReviewSubject, IsolationCheck, ProcessEnd, ProcessExitCode, ProviderFailure,
        ResetTime, RunIntradayReview, StreamFailure, StreamFailureKind, TurnFailure,
    };
    use domain::{InstrumentId, Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
    use std::future::Future;
    use std::task::{Context, Poll, Waker};
    use testkit_ports::SteppedClock;
    use testkit_ports::chat_fakes::{
        ScriptedAiEventStream, ScriptedAiProvider, ScriptedStreamStep,
    };

    const UNAVAILABLE: InformationError = InformationError::Unavailable(ResetTime::NotProvided);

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

    fn report(provider: &ScriptedAiProvider) -> IntradayReviewReport {
        let clock = SteppedClock::new(
            Timestamp::from_parts(
                UnixSeconds::new(1_795_995_600),
                Nanosecond::new(0),
                OffsetSeconds::new(32_400),
            )
            .expect("시각"),
        );
        run(RunIntradayReview {
            ai: provider,
            clock: &clock,
        }
        .execute_reported(&IntradayReviewSubject::PriceMove(
            InstrumentId::try_new("005930").expect("종목"),
        )))
    }

    fn failing_stream(failure: Option<StreamFailure>) -> ScriptedAiProvider {
        let base = ScriptedAiEventStream::new(vec![
            ScriptedStreamStep::Event(AiEvent::IsolationChecked(IsolationCheck::Passed)),
            ScriptedStreamStep::Error(UNAVAILABLE),
        ]);
        let stream = match failure {
            Some(found) => base.with_stream_failure(found),
            None => base,
        };
        let provider = ScriptedAiProvider::default();
        provider.script_run().push(Ok(stream));
        provider
    }

    #[test]
    fn a_stream_failure_carries_its_end_cause_into_the_report() {
        let kinds = [
            StreamFailureKind::TurnFailed(TurnFailure::UsageLimit),
            StreamFailureKind::ProcessEnded(ProcessEnd::Code(ProcessExitCode::new(1_i32))),
            StreamFailureKind::IdleTimeout,
        ];
        for kind in kinds {
            assert_eq!(
                report(&failing_stream(Some(StreamFailure::new(kind)))),
                IntradayReviewReport {
                    outcome: IntradayReviewOutcome::ProviderUnavailable,
                    provider: Some(ProviderFailure::Streaming(UNAVAILABLE, Some(kind))),
                }
            );
        }
        assert_eq!(
            report(&failing_stream(None)).provider,
            Some(ProviderFailure::Streaming(UNAVAILABLE, None))
        );
    }

    #[test]
    fn a_start_failure_is_reported_as_a_start_stage_failure() {
        let provider = ScriptedAiProvider::default();
        provider.script_run().push(Err(UNAVAILABLE));
        assert_eq!(
            report(&provider),
            IntradayReviewReport {
                outcome: IntradayReviewOutcome::ProviderUnavailable,
                provider: Some(ProviderFailure::Start(UNAVAILABLE)),
            }
        );
    }

    #[test]
    fn an_end_before_the_isolation_check_has_no_provider_detail() {
        let provider = ScriptedAiProvider::default();
        provider
            .script_run()
            .push(Ok(ScriptedAiEventStream::from_events(Vec::new())));
        assert_eq!(
            report(&provider),
            IntradayReviewReport {
                outcome: IntradayReviewOutcome::ProviderUnavailable,
                provider: None,
            }
        );
    }
}
