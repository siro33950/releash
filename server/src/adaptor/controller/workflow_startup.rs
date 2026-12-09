use crate::domain::workflow::WorkflowError;
use crate::usecase::retry::Retrying;
use crate::usecase::workflow::startup::WorkflowStartupUsecase;

pub async fn recover(
    retrying: &Retrying,
    usecase: &WorkflowStartupUsecase,
) -> Result<(), WorkflowError> {
    usecase.recover(retrying).await
}

#[cfg(test)]
#[path = "workflow_startup_test.rs"]
mod workflow_startup_tests;
