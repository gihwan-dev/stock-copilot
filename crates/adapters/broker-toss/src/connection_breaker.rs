use std::sync::{Arc, RwLock, RwLockWriteGuard};

use application::{
    BrokerCall, CallMethod, CallResult, Clock, CollectedCount, DiagnosticEvent, DiagnosticText,
    TransportFailure,
};
use domain::{Nanosecond, SpanSeconds, TimeSpan, Timestamp};

use crate::diagnostics::record_diagnostic;
use crate::http::TossHttpError;

const FIRST_HOLD_SECONDS: u64 = 1;
const LONGEST_HOLD_SECONDS: u64 = 60;
const SHORTEST_QUIET_SECONDS: u64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Passage {
    Send,
    Refuse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reach {
    Answered,
    Failed(TransportFailure),
}

impl Reach {
    pub(crate) const fn of<T>(sent: &Result<T, TransportFailure>) -> Self {
        match sent {
            Ok(_) => Self::Answered,
            Err(failure) => Self::Failed(*failure),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Hold {
    seconds: u64,
    until: Timestamp,
    settles: Timestamp,
    refused: u32,
}

impl Hold {
    fn starting(now: Timestamp, seconds: u64, refused: u32) -> Self {
        let until = ends(now, seconds);
        Self {
            seconds,
            until,
            settles: ends(until, seconds.saturating_mul(2).max(SHORTEST_QUIET_SECONDS)),
            refused,
        }
    }
}

pub(crate) struct ConnectionBreaker {
    clock: Arc<dyn Clock>,
    hold: RwLock<Option<Hold>>,
}

fn span(seconds: u64) -> Option<TimeSpan> {
    TimeSpan::try_new(SpanSeconds::new(seconds), Nanosecond::new(0)).ok()
}

fn ends(now: Timestamp, seconds: u64) -> Timestamp {
    span(seconds)
        .and_then(|length| now.checked_add(length).ok())
        .unwrap_or(now)
}

fn note(path: &str, result: CallResult) {
    record_diagnostic(&DiagnosticEvent::BrokerCall(BrokerCall {
        method: CallMethod::Get,
        path: DiagnosticText::new(path),
        result,
        code: None,
        request: None,
        duration: None,
    }));
}

impl ConnectionBreaker {
    pub(crate) fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            hold: RwLock::new(None),
        }
    }

    fn state(&self) -> RwLockWriteGuard<'_, Option<Hold>> {
        match self.hold.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    pub(crate) fn admit(&self, path: &str) -> Result<(), TossHttpError> {
        let (passage, settled) = self.pass();
        if let Some(result) = settled {
            note(path, result);
        }
        match passage {
            Passage::Send => Ok(()),
            Passage::Refuse => Err(TossHttpError::Transport),
        }
    }

    fn pass(&self) -> (Passage, Option<CallResult>) {
        let now = self.clock.now();
        let mut state = self.state();
        match state.as_mut() {
            Some(hold) if now < hold.until => {
                hold.refused = hold.refused.saturating_add(1);
                (Passage::Refuse, None)
            }
            Some(hold) if now >= hold.settles => {
                let refused = hold.refused;
                *state = None;
                (
                    Passage::Send,
                    Some(CallResult::Resumed(CollectedCount::new(refused))),
                )
            }
            Some(_) | None => (Passage::Send, None),
        }
    }

    pub(crate) fn observe(&self, path: &str, started: Timestamp, reach: Reach) {
        if let Some(result) = self.change(started, reach) {
            note(path, result);
        }
    }

    fn change(&self, started: Timestamp, reach: Reach) -> Option<CallResult> {
        let now = self.clock.now();
        let mut state = self.state();
        match (reach, state.as_mut()) {
            (Reach::Answered, Some(hold)) => {
                let refused = hold.refused;
                *state = None;
                Some(CallResult::Resumed(CollectedCount::new(refused)))
            }
            (Reach::Failed(TransportFailure::Connect | TransportFailure::Timeout), Some(hold))
                if started >= hold.until =>
            {
                *hold = Hold::starting(
                    now,
                    hold.seconds.saturating_mul(2).min(LONGEST_HOLD_SECONDS),
                    hold.refused,
                );
                None
            }
            (Reach::Failed(TransportFailure::Connect | TransportFailure::Timeout), None) => {
                *state = Some(Hold::starting(now, FIRST_HOLD_SECONDS, 0));
                span(FIRST_HOLD_SECONDS).map(CallResult::Paused)
            }
            (Reach::Answered, None) | (Reach::Failed(_), _) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicI64, Ordering};

    use application::{CallResult, Clock, CollectedCount, TransportFailure};
    use domain::{Nanosecond, OffsetSeconds, SpanSeconds, TimeSpan, Timestamp, UnixSeconds};

    use super::{ConnectionBreaker, Passage, Reach};

    struct Moving(AtomicI64);

    impl Clock for Moving {
        fn now(&self) -> Timestamp {
            at(self.0.load(Ordering::SeqCst))
        }
    }

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각")
    }

    const START: i64 = 1_800_000_000;
    const CANDLES: &str = "/api/v1/candles";

    fn breaker() -> (Arc<Moving>, ConnectionBreaker) {
        let clock = Arc::new(Moving(AtomicI64::new(START)));
        let shared: Arc<dyn Clock> = Arc::<Moving>::clone(&clock);
        (clock, ConnectionBreaker::new(shared))
    }

    fn set(clock: &Moving, offset: i64) {
        clock
            .0
            .store(START.saturating_add(offset), Ordering::SeqCst);
    }

    fn fail(breaker: &ConnectionBreaker, clock: &Moving, sent: i64, failed: i64) {
        set(clock, failed);
        breaker.observe(
            CANDLES,
            at(START.saturating_add(sent)),
            Reach::Failed(TransportFailure::Connect),
        );
    }

    fn open_seconds(breaker: &ConnectionBreaker, clock: &Moving, from: i64) -> i64 {
        let mut offset = from;
        loop {
            set(clock, offset);
            if breaker.pass().0 == Passage::Send {
                return offset.saturating_sub(from);
            }
            offset = offset.saturating_add(1);
        }
    }

    #[test]
    fn calls_pass_until_a_connection_fails() {
        let (clock, breaker) = breaker();
        assert_eq!(breaker.pass().0, Passage::Send);
        breaker.observe("/api/v1/prices", at(START), Reach::Answered);
        assert_eq!(breaker.pass().0, Passage::Send);
        for failure in [
            TransportFailure::Body,
            TransportFailure::TooLarge,
            TransportFailure::Other,
        ] {
            breaker.observe("/api/v1/prices", at(START), Reach::Failed(failure));
            assert_eq!(breaker.pass().0, Passage::Send, "{failure:?}");
        }
        fail(&breaker, &clock, 0, 0);
        assert_eq!(breaker.pass().0, Passage::Refuse);
    }

    #[test]
    fn each_failed_probe_doubles_the_hold_up_to_a_minute() {
        let (clock, breaker) = breaker();
        fail(&breaker, &clock, 0, 0);
        let mut now = 0;
        let mut holds = Vec::new();
        for _ in 0_u8..8_u8 {
            let waited = open_seconds(&breaker, &clock, now);
            holds.push(waited);
            now = now.saturating_add(waited);
            fail(&breaker, &clock, now, now);
        }
        assert_eq!(holds, vec![1, 2, 4, 8, 16, 32, 60, 60]);
    }

    #[test]
    fn a_timeout_opens_the_hold_like_a_refused_connection() {
        let (clock, breaker) = breaker();
        set(&clock, 0);
        breaker.observe(
            "/api/v1/candles",
            at(START),
            Reach::Failed(TransportFailure::Timeout),
        );
        assert_eq!(breaker.pass().0, Passage::Refuse);
        assert_eq!(open_seconds(&breaker, &clock, 0), 1);
    }

    #[test]
    fn a_late_failure_of_a_call_sent_before_the_hold_does_not_stretch_it() {
        let (clock, breaker) = breaker();
        fail(&breaker, &clock, 0, 0);
        fail(&breaker, &clock, 0, 5);
        set(&clock, 5);
        assert_eq!(breaker.pass().0, Passage::Send);
        fail(&breaker, &clock, 5, 5);
        assert_eq!(open_seconds(&breaker, &clock, 5), 2);
    }

    #[test]
    fn an_answer_clears_the_hold_and_the_next_failure_starts_from_one_second() {
        let (clock, breaker) = breaker();
        fail(&breaker, &clock, 0, 0);
        assert_eq!(open_seconds(&breaker, &clock, 0), 1);
        fail(&breaker, &clock, 1, 1);
        assert_eq!(breaker.pass().0, Passage::Refuse);
        breaker.observe("/api/v1/candles", at(START), Reach::Answered);
        assert_eq!(breaker.pass().0, Passage::Send);
        fail(&breaker, &clock, 1, 1);
        assert_eq!(open_seconds(&breaker, &clock, 1), 1);
    }

    #[test]
    fn only_the_opening_and_the_closing_of_a_hold_are_reported() {
        let (clock, breaker) = breaker();
        let refused = Reach::Failed(TransportFailure::Connect);
        let one = TimeSpan::try_new(SpanSeconds::new(1), Nanosecond::new(0)).expect("간격");
        assert_eq!(
            breaker.change(at(START), refused),
            Some(CallResult::Paused(one))
        );
        for _ in 0_u8..3_u8 {
            assert_eq!(breaker.pass().0, Passage::Refuse);
        }
        set(&clock, 1);
        assert_eq!(breaker.pass().0, Passage::Send);
        assert_eq!(breaker.change(at(START.saturating_add(1)), refused), None);
        set(&clock, 2);
        assert_eq!(breaker.pass().0, Passage::Refuse);
        assert_eq!(
            breaker.change(at(START), Reach::Answered),
            Some(CallResult::Resumed(CollectedCount::new(4)))
        );
        assert_eq!(breaker.change(at(START), Reach::Answered), None);
        assert_eq!(
            breaker.change(at(START), Reach::Failed(TransportFailure::Body)),
            None
        );
    }

    #[test]
    fn a_quiet_spell_after_the_hold_ends_the_outage_and_restarts_from_one_second() {
        let (clock, breaker) = breaker();
        fail(&breaker, &clock, 0, 0);
        assert_eq!(open_seconds(&breaker, &clock, 0), 1);
        fail(&breaker, &clock, 1, 1);
        set(&clock, 2);
        assert_eq!(breaker.pass(), (Passage::Refuse, None));
        assert_eq!(breaker.pass(), (Passage::Refuse, None));
        set(&clock, 62);
        assert_eq!(breaker.pass(), (Passage::Send, None));
        set(&clock, 63);
        assert_eq!(
            breaker.pass(),
            (
                Passage::Send,
                Some(CallResult::Resumed(CollectedCount::new(3)))
            )
        );
        assert_eq!(breaker.pass(), (Passage::Send, None));
        fail(&breaker, &clock, 63, 63);
        assert_eq!(breaker.pass(), (Passage::Refuse, None));
        assert_eq!(open_seconds(&breaker, &clock, 63), 1);
        assert_eq!(
            breaker.change(at(START.saturating_add(64)), Reach::Answered),
            Some(CallResult::Resumed(CollectedCount::new(2)))
        );
    }

    #[test]
    fn a_failure_before_the_quiet_spell_ends_keeps_doubling() {
        let (clock, breaker) = breaker();
        fail(&breaker, &clock, 0, 0);
        assert_eq!(open_seconds(&breaker, &clock, 0), 1);
        fail(&breaker, &clock, 1, 1);
        assert_eq!(open_seconds(&breaker, &clock, 1), 2);
        fail(&breaker, &clock, 62, 62);
        assert_eq!(open_seconds(&breaker, &clock, 62), 4);
    }

    #[test]
    fn the_quiet_spell_grows_with_a_long_hold() {
        let (clock, breaker) = breaker();
        fail(&breaker, &clock, 0, 0);
        let mut now = 0_i64;
        for _ in 0_u8..6_u8 {
            now = now.saturating_add(open_seconds(&breaker, &clock, now));
            fail(&breaker, &clock, now, now);
        }
        let until = now.saturating_add(open_seconds(&breaker, &clock, now));
        assert_eq!(until.saturating_sub(now), 60);
        set(&clock, until.saturating_add(119));
        assert_eq!(breaker.pass(), (Passage::Send, None));
        set(&clock, until.saturating_add(120));
        assert_eq!(breaker.pass().0, Passage::Send);
        fail(
            &breaker,
            &clock,
            until.saturating_add(120),
            until.saturating_add(120),
        );
        assert_eq!(open_seconds(&breaker, &clock, until.saturating_add(120)), 1);
    }

    #[test]
    fn reach_reflects_whether_the_request_was_answered() {
        assert_eq!(Reach::of(&Ok::<(), TransportFailure>(())), Reach::Answered);
        assert_eq!(
            Reach::of(&Err::<(), _>(TransportFailure::Dns)),
            Reach::Failed(TransportFailure::Dns)
        );
    }
}
