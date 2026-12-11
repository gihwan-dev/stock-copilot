use crate::{PortError, PortErrorKind, UnavailableCause};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchFlow {
    Continue,
    Halt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReadFailure {
    Outage,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Streak {
    #[default]
    Clear,
    Struck,
    Halted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OutageStreak(Streak);

const fn failure_of(error: &PortError) -> ReadFailure {
    match error.kind() {
        PortErrorKind::Unavailable {
            cause: UnavailableCause::Network | UnavailableCause::RateLimited,
            ..
        } => ReadFailure::Outage,
        PortErrorKind::Unavailable {
            cause:
                UnavailableCause::Maintenance
                | UnavailableCause::ServerError
                | UnavailableCause::ExpiredToken,
            ..
        }
        | PortErrorKind::MasterNotReady(_)
        | PortErrorKind::AccessDenied(_)
        | PortErrorKind::NotFound(_)
        | PortErrorKind::Unsupported(_)
        | PortErrorKind::InvalidRequest(_)
        | PortErrorKind::InvalidResponse(_) => ReadFailure::Other,
    }
}

impl OutageStreak {
    #[must_use]
    pub const fn new() -> Self {
        Self(Streak::Clear)
    }

    #[must_use]
    pub const fn flow(self) -> BatchFlow {
        match self.0 {
            Streak::Clear | Streak::Struck => BatchFlow::Continue,
            Streak::Halted => BatchFlow::Halt,
        }
    }

    pub const fn after_read(&mut self, error: &PortError) -> BatchFlow {
        self.0 = match (failure_of(error), self.0) {
            (ReadFailure::Outage, Streak::Struck | Streak::Halted)
            | (ReadFailure::Other, Streak::Halted) => Streak::Halted,
            (ReadFailure::Outage, Streak::Clear) => Streak::Struck,
            (ReadFailure::Other, Streak::Clear | Streak::Struck) => Streak::Clear,
        };
        self.flow()
    }

    pub const fn after_success(&mut self) {
        self.0 = match self.0 {
            Streak::Clear | Streak::Struck => Streak::Clear,
            Streak::Halted => Streak::Halted,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::{BatchFlow, OutageStreak};
    use crate::{
        AccessDenial, BrokerCapability, HttpStatus, MasterNotReady, MissingData, PortError,
        PortErrorKind, ReadEndpoint, RequestRejection, ResponseMismatch, RetryDelay,
        UnavailableCause,
    };

    fn failure(kind: PortErrorKind) -> PortError {
        PortError::new(ReadEndpoint::Candles, HttpStatus::NotReceived, kind)
    }

    fn unavailable(cause: UnavailableCause) -> PortErrorKind {
        PortErrorKind::Unavailable {
            cause,
            retry: RetryDelay::Unknown,
        }
    }

    #[test]
    fn only_network_and_rate_limit_outages_on_two_items_in_a_row_stop_the_batch() {
        let cases = [
            (unavailable(UnavailableCause::Network), BatchFlow::Halt),
            (unavailable(UnavailableCause::RateLimited), BatchFlow::Halt),
            (
                unavailable(UnavailableCause::Maintenance),
                BatchFlow::Continue,
            ),
            (
                unavailable(UnavailableCause::ServerError),
                BatchFlow::Continue,
            ),
            (
                unavailable(UnavailableCause::ExpiredToken),
                BatchFlow::Continue,
            ),
            (
                PortErrorKind::MasterNotReady(MasterNotReady::StatusCoverage),
                BatchFlow::Continue,
            ),
            (
                PortErrorKind::AccessDenied(AccessDenial::Forbidden),
                BatchFlow::Continue,
            ),
            (
                PortErrorKind::NotFound(MissingData::Stock),
                BatchFlow::Continue,
            ),
            (
                PortErrorKind::Unsupported(BrokerCapability::DailyCandles),
                BatchFlow::Continue,
            ),
            (
                PortErrorKind::InvalidRequest(RequestRejection::MalformedRequest),
                BatchFlow::Continue,
            ),
            (
                PortErrorKind::InvalidResponse(ResponseMismatch::Schema),
                BatchFlow::Continue,
            ),
        ];
        for (kind, expected) in cases {
            let mut streak = OutageStreak::new();
            assert_eq!(
                streak.after_read(&failure(kind)),
                BatchFlow::Continue,
                "{kind:?}"
            );
            assert_eq!(streak.after_read(&failure(kind)), expected, "{kind:?}");
            assert_eq!(streak.flow(), expected, "{kind:?}");
        }
    }

    #[test]
    fn a_success_or_another_failure_between_two_outages_keeps_the_batch_going() {
        let outage = failure(unavailable(UnavailableCause::Network));
        let other = failure(unavailable(UnavailableCause::ServerError));
        let mut streak = OutageStreak::new();
        assert_eq!(streak.after_read(&outage), BatchFlow::Continue);
        streak.after_success();
        assert_eq!(streak.after_read(&outage), BatchFlow::Continue);
        assert_eq!(streak.after_read(&other), BatchFlow::Continue);
        assert_eq!(streak.after_read(&outage), BatchFlow::Continue);
        assert_eq!(streak.flow(), BatchFlow::Continue);
        assert_eq!(streak.after_read(&outage), BatchFlow::Halt);
        streak.after_success();
        assert_eq!(streak.after_read(&other), BatchFlow::Halt);
        assert_eq!(streak.flow(), BatchFlow::Halt);
    }
}
