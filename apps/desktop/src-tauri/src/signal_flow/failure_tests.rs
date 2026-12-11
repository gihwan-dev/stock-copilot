use application::{EvaluateSignalError, RetryDelay, SystemFailure, SystemPort, SystemPortError};
use domain::{CalibrationError, SignalTransitionError};

use super::failure::evaluation_failure;

const fn repository(failure: SystemFailure) -> SystemPortError {
    SystemPortError::new(SystemPort::Repository, failure)
}

#[test]
fn evaluation_failure_names_the_error_kind_and_port_failure() {
    let cases = [
        (
            EvaluateSignalError::Storage(repository(SystemFailure::InvalidData)),
            "evaluation_failed:storage:invalid_data",
        ),
        (
            EvaluateSignalError::Storage(repository(SystemFailure::RepositoryIntegrity)),
            "evaluation_failed:storage:integrity",
        ),
        (
            EvaluateSignalError::Inputs(repository(SystemFailure::Unavailable(
                RetryDelay::Unknown,
            ))),
            "evaluation_failed:inputs:unavailable",
        ),
        (
            EvaluateSignalError::Sources(repository(SystemFailure::PermissionDenied)),
            "evaluation_failed:sources:permission_denied",
        ),
        (
            EvaluateSignalError::Occurrences(repository(SystemFailure::SecretIntegrity)),
            "evaluation_failed:occurrences:secret_integrity",
        ),
        (
            EvaluateSignalError::Invalidation {
                cause: Box::new(EvaluateSignalError::ConcurrentUpdate),
                error: repository(SystemFailure::InvalidData),
            },
            "evaluation_failed:invalidation:invalid_data",
        ),
        (
            EvaluateSignalError::ConcurrentUpdate,
            "evaluation_failed:concurrent_update",
        ),
        (
            EvaluateSignalError::Transition(SignalTransitionError::InstrumentMismatch),
            "evaluation_failed:transition",
        ),
        (
            EvaluateSignalError::Calibration(CalibrationError::StaleCalibration),
            "evaluation_failed:calibration",
        ),
        (
            EvaluateSignalError::RestorationUnavailable,
            "evaluation_failed:restoration_unavailable",
        ),
        (
            EvaluateSignalError::RestorationValuationMismatch,
            "evaluation_failed:restoration_valuation",
        ),
    ];
    for (error, expected) in cases {
        assert_eq!(evaluation_failure(&error), expected, "{error:?}");
    }
}
