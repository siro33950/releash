use crate::domain::workflow::WorkflowError;
use crate::usecase::retry::Retrying;
use crate::usecase::workflow::startup::WorkflowStartupUsecase;

pub async fn recover(
    retrying: &Retrying,
    usecase: &WorkflowStartupUsecase,
) -> Result<(), WorkflowError> {
    usecase.recover(retrying).await
}
