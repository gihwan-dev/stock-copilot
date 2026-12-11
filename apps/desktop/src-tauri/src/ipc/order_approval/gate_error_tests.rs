use application::{
    HttpStatus, OrderGateError, PortError, PortErrorKind, ReadEndpoint, RetryDelay,
    UnavailableCause,
};
use approval_command::execute::ApprovalCommandError;
use approval_command::prepare::PrepareError;

use super::map_error;
use crate::ipc::error::{IpcError, IpcErrorKind};

fn commission_read_held() -> OrderGateError {
    OrderGateError::Broker(PortError::new(
        ReadEndpoint::CommissionRate,
        HttpStatus::NotReceived,
        PortErrorKind::Unavailable {
            cause: UnavailableCause::Network,
            retry: RetryDelay::Unknown,
        },
    ))
}

#[test]
fn a_commission_read_failure_in_the_order_check_reaches_the_screen_as_try_again() {
    for error in [
        ApprovalCommandError::Prepare(PrepareError::Gate(commission_read_held())),
        ApprovalCommandError::Gate(commission_read_held()),
    ] {
        assert_eq!(
            map_error(&error),
            IpcError {
                kind: IpcErrorKind::Retryable,
            }
        );
    }
}
