use crate::domain::failure::{StorageFailure, StorageFailureSource, TechnicalFailureNature};
use crate::domain::local_event::{CommitBatchError, LocalEventQueryError};

impl From<CommitBatchError> for StorageFailure {
    fn from(error: CommitBatchError) -> Self {
        let nature = match &error {
            CommitBatchError::Technical(failure) => failure.nature,
            CommitBatchError::QueueBusy
            | CommitBatchError::OutcomeUnknown { .. }
            | CommitBatchError::AppendOutcomeUnknown => TechnicalFailureNature::Transient,
            CommitBatchError::StorageUnavailable { failure }
            | CommitBatchError::StorageAccessRequired { failure } => failure.nature,
            _ => TechnicalFailureNature::Other,
        };
        Self {
            nature,
            context: None,
            source: StorageFailureSource::Commit(error),
        }
    }
}

impl From<LocalEventQueryError> for StorageFailure {
    fn from(error: LocalEventQueryError) -> Self {
        let nature = match &error {
            LocalEventQueryError::Technical(failure) => failure.nature,
            LocalEventQueryError::QueryBusy => TechnicalFailureNature::Transient,
            LocalEventQueryError::StorageUnavailable { failure }
            | LocalEventQueryError::StorageAccessRequired { failure } => failure.nature,
            _ => TechnicalFailureNature::Other,
        };
        Self {
            nature,
            context: None,
            source: StorageFailureSource::Query(error),
        }
    }
}

impl From<crate::domain::workflow::WorkflowError> for StorageFailure {
    fn from(error: crate::domain::workflow::WorkflowError) -> Self {
        use crate::domain::workflow::WorkflowTechnicalFailure;
        let error = match error {
            crate::domain::workflow::WorkflowError::Technical(WorkflowTechnicalFailure::Store(
                failure,
            )) => return failure,
            error => error,
        };
        let nature = match &error {
            crate::domain::workflow::WorkflowError::Technical(
                WorkflowTechnicalFailure::Failure(failure),
            ) => failure.nature,
            _ => TechnicalFailureNature::Other,
        };
        Self {
            nature,
            context: None,
            source: StorageFailureSource::Workflow(Box::new(error)),
        }
    }
}

impl From<crate::adaptor::gateway::workflow::fact_log::FactReadError> for StorageFailure {
    fn from(error: crate::adaptor::gateway::workflow::fact_log::FactReadError) -> Self {
        LocalEventQueryError::from(error).into()
    }
}

impl From<crate::domain::git::GitError> for StorageFailure {
    fn from(error: crate::domain::git::GitError) -> Self {
        let nature = match &error {
            crate::domain::git::GitError::Technical(failure) => failure.nature,
            _ => TechnicalFailureNature::Other,
        };
        Self {
            nature,
            context: None,
            source: StorageFailureSource::Repository(error),
        }
    }
}

impl From<crate::domain::agent_session::repository::AgentSessionRepositoryError>
    for StorageFailure
{
    fn from(error: crate::domain::agent_session::repository::AgentSessionRepositoryError) -> Self {
        use crate::domain::agent_session::repository::AgentSessionRepositoryError;
        if let AgentSessionRepositoryError::Store(failure) = error {
            return failure;
        }
        let nature = if matches!(error, AgentSessionRepositoryError::Unavailable) {
            TechnicalFailureNature::Transient
        } else {
            TechnicalFailureNature::Other
        };
        Self {
            nature,
            context: None,
            source: StorageFailureSource::AgentSession(Box::new(error)),
        }
    }
}

impl From<crate::usecase::agent_session::AgentSessionQueryError> for StorageFailure {
    fn from(error: crate::usecase::agent_session::AgentSessionQueryError) -> Self {
        use crate::domain::agent_session::repository::AgentSessionRepositoryError as R;
        use crate::usecase::agent_session::AgentSessionQueryError as E;
        match error {
            E::Store(failure) => failure,
            E::Unavailable => R::Unavailable.into(),
            E::Corrupt => R::Corrupt.into(),
            E::InvalidRequest => R::InvalidRequest.into(),
        }
    }
}

impl From<LocalEventQueryError>
    for crate::domain::agent_session::repository::AgentSessionRepositoryError
{
    fn from(error: LocalEventQueryError) -> Self {
        match error {
            LocalEventQueryError::QueryBusy => Self::Unavailable,
            LocalEventQueryError::Technical(ref failure)
                if failure.nature == TechnicalFailureNature::Transient =>
            {
                Self::Unavailable
            }
            LocalEventQueryError::StorageUnavailable { ref failure }
                if failure.nature == TechnicalFailureNature::Transient =>
            {
                Self::Unavailable
            }
            LocalEventQueryError::InvalidRequest => Self::InvalidRequest,
            LocalEventQueryError::Corrupt { .. } => Self::Corrupt,
            error => Self::Store(error.into()),
        }
    }
}

impl From<LocalEventQueryError>
    for crate::domain::provider_lifecycle::ProviderLifecycleRepositoryError
{
    fn from(error: LocalEventQueryError) -> Self {
        match error {
            LocalEventQueryError::QueryBusy => Self::StorageUnavailable,
            LocalEventQueryError::Technical(ref failure)
                if failure.nature == TechnicalFailureNature::Transient =>
            {
                Self::StorageUnavailable
            }
            LocalEventQueryError::StorageUnavailable { ref failure }
                if failure.nature == TechnicalFailureNature::Transient =>
            {
                Self::StorageUnavailable
            }
            LocalEventQueryError::InvalidRequest => Self::InvalidInput,
            LocalEventQueryError::Corrupt { .. } => Self::Corrupt,
            error => Self::Store(error.into()),
        }
    }
}

impl From<LocalEventQueryError>
    for crate::domain::provider_lifecycle::ProviderHookHealthRepositoryError
{
    fn from(error: LocalEventQueryError) -> Self {
        match error {
            LocalEventQueryError::QueryBusy => Self::StorageUnavailable,
            LocalEventQueryError::Technical(ref failure)
                if failure.nature == TechnicalFailureNature::Transient =>
            {
                Self::StorageUnavailable
            }
            LocalEventQueryError::StorageUnavailable { ref failure }
                if failure.nature == TechnicalFailureNature::Transient =>
            {
                Self::StorageUnavailable
            }
            LocalEventQueryError::InvalidRequest => Self::InvalidInput,
            LocalEventQueryError::Corrupt { .. } => Self::Corrupt,
            error => Self::Store(error.into()),
        }
    }
}

impl From<LocalEventQueryError> for crate::usecase::agent_session::AgentSessionQueryError {
    fn from(error: LocalEventQueryError) -> Self {
        match error {
            LocalEventQueryError::QueryBusy => Self::Unavailable,
            LocalEventQueryError::Technical(ref failure)
                if failure.nature == TechnicalFailureNature::Transient =>
            {
                Self::Unavailable
            }
            LocalEventQueryError::StorageUnavailable { ref failure }
                if failure.nature == TechnicalFailureNature::Transient =>
            {
                Self::Unavailable
            }
            LocalEventQueryError::InvalidRequest => Self::InvalidRequest,
            LocalEventQueryError::Corrupt { .. } => Self::Corrupt,
            error => Self::Store(error.into()),
        }
    }
}

use crate::domain::workflow::WorkflowError;
impl From<crate::domain::local_event::CommitBatchError> for WorkflowError {
    fn from(error: crate::domain::local_event::CommitBatchError) -> Self {
        let message = format!("node fact append failed: {error}");
        workflow_storage_error(error, message)
    }
}

/// 記録先の失敗を、文言 `message` を付けて workflow の失敗に変える。
///
/// 集約の版の競合は `WorkflowError::Conflict` に、それ以外は記録先の技術的な失敗にする。
pub(crate) fn workflow_storage_error(
    error: impl Into<StorageFailure>,
    message: impl Into<String>,
) -> WorkflowError {
    let failure = error.into().with_message(message);
    match failure.version_conflict() {
        Some(reason) => WorkflowError::Conflict(reason.into()),
        None => WorkflowError::Technical(failure.into()),
    }
}

#[cfg(test)]
#[path = "storage_failure_test.rs"]
mod storage_failure_tests;
