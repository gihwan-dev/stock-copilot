use crate::{PortError, PortErrorKind, UnavailableCause};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchFlow {
    Continue,
    Halt,
}

impl BatchFlow {
    #[must_use]
    pub const fn after_read(error: &PortError) -> Self {
        match error.kind() {
            PortErrorKind::Unavailable {
                cause: UnavailableCause::Network | UnavailableCause::RateLimited,
                ..
            } => Self::Halt,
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
            | PortErrorKind::InvalidResponse(_) => Self::Continue,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::BatchFlow;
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
    fn only_network_and_rate_limit_outages_stop_the_rest_of_a_batch() {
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
            assert_eq!(BatchFlow::after_read(&failure(kind)), expected, "{kind:?}");
        }
    }
}
