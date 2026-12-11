use application::{EvaluateSignalError, RetryDelay, SystemFailure, SystemPort, SystemPortError};
use domain::{
    CalibrationError, EstimateAssignmentError, HistoricalPortfolioError, MasterInstrumentError,
    NoBuyQuantity, SignalOccurrenceRestoreError, SignalPreparationError, SignalRestoreError,
    SignalTransitionError,
};

use super::failure::evaluation_failure;

const fn repository(failure: SystemFailure) -> SystemPortError {
    SystemPortError::new(SystemPort::Repository, failure)
}

fn port_cases() -> Vec<(EvaluateSignalError, &'static str)> {
    vec![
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
    ]
}

fn kind_cases() -> Vec<(EvaluateSignalError, &'static str)> {
    vec![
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
        (
            EvaluateSignalError::Assignment(EstimateAssignmentError::UnknownTask),
            "evaluation_failed:assignment",
        ),
        (
            EvaluateSignalError::Preparation(SignalPreparationError::SubmissionMismatch),
            "evaluation_failed:preparation",
        ),
        (
            EvaluateSignalError::Occurrence(NoBuyQuantity::InsufficientBuyingPower),
            "evaluation_failed:occurrence",
        ),
        (
            EvaluateSignalError::RestorationMasters(MasterInstrumentError::InvalidCode),
            "evaluation_failed:restoration_masters",
        ),
        (
            EvaluateSignalError::RestorationPortfolio(
                HistoricalPortfolioError::MasterMissingOrAmbiguous,
            ),
            "evaluation_failed:restoration_portfolio",
        ),
        (
            EvaluateSignalError::Restoration(SignalRestoreError::ChangedSignal),
            "evaluation_failed:restoration",
        ),
        (
            EvaluateSignalError::RestorationOccurrence(SignalOccurrenceRestoreError::NotBuy),
            "evaluation_failed:restoration_occurrence",
        ),
    ]
}

#[test]
fn evaluation_failure_names_the_error_kind_and_port_failure() {
    let cases = [port_cases(), kind_cases()].concat();
    assert_eq!(cases.len(), 18);
    for (error, expected) in cases {
        assert_eq!(evaluation_failure(&error), expected, "{error:?}");
    }
}
