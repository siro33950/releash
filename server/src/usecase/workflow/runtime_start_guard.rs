//! Start command admission and domain validation mapping.

use crate::domain::workflow as domain;
use crate::domain::workflow::WorkflowDefinitionContent;
use crate::usecase::workflow::runtime_error::WorkflowRuntimeError;

pub(crate) fn validate_workflow_shape(
    workflow: &WorkflowDefinitionContent,
) -> Result<(), WorkflowRuntimeError> {
    domain::validation::validate_workflow_shape(workflow)
        .map_err(|err| domain_validation_to_runtime_error(err, workflow))
}

fn domain_validation_to_runtime_error(
    err: domain::WorkflowError,
    _workflow: &domain::WorkflowDefinitionContent,
) -> WorkflowRuntimeError {
    match err {
        error @ domain::WorkflowError::Diagnostics(_) => {
            WorkflowRuntimeError::InvalidWorkflow(error.to_string())
        }
        error @ (domain::WorkflowError::Technical(_) | domain::WorkflowError::Editor(_)) => {
            WorkflowRuntimeError::Store(error.into())
        }
        domain::WorkflowError::Store(kind) => WorkflowRuntimeError::Store(kind),
        domain::WorkflowError::Validation(message) if message == "workflow has no nodes" => {
            WorkflowRuntimeError::InvalidWorkflow("Workflow has no nodes".to_string())
        }
        domain::WorkflowError::Validation(message) => {
            WorkflowRuntimeError::InvalidWorkflow(message)
        }
        domain::WorkflowError::InvalidState(message) => WorkflowRuntimeError::InvalidState(message),
        domain::WorkflowError::Conflict(message) => WorkflowRuntimeError::Conflict(message),
        domain::WorkflowError::UnauthorizedApprovalTarget(message) => {
            WorkflowRuntimeError::UnauthorizedApprovalTarget(message)
        }
        domain::WorkflowError::NotFound(message)
        | domain::WorkflowError::External(message)
        | domain::WorkflowError::CorruptStoredState(message)
        | domain::WorkflowError::IncompatibleStoredEvent(message) => {
            WorkflowRuntimeError::InvalidWorkflow(message)
        }
    }
}

#[cfg(test)]
#[path = "runtime_start_guard_test.rs"]
mod runtime_start_guard_tests;
