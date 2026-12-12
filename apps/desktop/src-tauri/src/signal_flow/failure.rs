use application::{EvaluateSignalError, SystemFailure, SystemPortError};

const fn port_failure(error: SystemPortError) -> &'static str {
    match error.failure() {
        SystemFailure::PermissionDenied => "permission_denied",
        SystemFailure::Unavailable(_) => "unavailable",
        SystemFailure::InvalidData => "invalid_data",
        SystemFailure::RepositoryIntegrity => "integrity",
        SystemFailure::SecretIntegrity => "secret_integrity",
    }
}

const fn failure_kind(error: &EvaluateSignalError) -> (&'static str, Option<SystemPortError>) {
    match error {
        EvaluateSignalError::Storage(port) => ("storage", Some(*port)),
        EvaluateSignalError::Inputs(port) => ("inputs", Some(*port)),
        EvaluateSignalError::Sources(port) => ("sources", Some(*port)),
        EvaluateSignalError::Occurrences(port) => ("occurrences", Some(*port)),
        EvaluateSignalError::Invalidation {
            error: invalidation,
            ..
        } => ("invalidation", Some(*invalidation)),
        EvaluateSignalError::Assignment(_) => ("assignment", None),
        EvaluateSignalError::Preparation(_) => ("preparation", None),
        EvaluateSignalError::Calibration(_) => ("calibration", None),
        EvaluateSignalError::Transition(_) => ("transition", None),
        EvaluateSignalError::Occurrence(_) => ("occurrence", None),
        EvaluateSignalError::ConcurrentUpdate => ("concurrent_update", None),
        EvaluateSignalError::RestorationUnavailable => ("restoration_unavailable", None),
        EvaluateSignalError::RestorationValuationMismatch => ("restoration_valuation", None),
        EvaluateSignalError::RestorationMasters(_) => ("restoration_masters", None),
        EvaluateSignalError::RestorationPortfolio(_) => ("restoration_portfolio", None),
        EvaluateSignalError::Restoration(_) => ("restoration", None),
        EvaluateSignalError::RestorationOccurrence(_) => ("restoration_occurrence", None),
    }
}

pub(super) fn evaluation_failure(error: &EvaluateSignalError) -> String {
    match failure_kind(error) {
        (kind, Some(port)) => format!("evaluation_failed:{kind}:{}", port_failure(port)),
        (kind, None) => format!("evaluation_failed:{kind}"),
    }
}
