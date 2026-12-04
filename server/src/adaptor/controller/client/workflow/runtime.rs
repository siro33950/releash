use crate::adaptor::presenter::error::AppError;
use std::sync::Arc;

use crate::usecase::workflow::command::StartExecutionCommand;
use crate::usecase::workflow::WorkflowRuntimeUsecase;

pub(crate) async fn start_workflow_shared(
    runtime: &Arc<WorkflowRuntimeUsecase>,
    workflow_name: String,
    worktree_path: String,
    request: Option<String>,
) -> Result<String, AppError> {
    runtime
        .start_execution(StartExecutionCommand {
            workflow_name,
            worktree_path,
            request,
        })
        .await
        .map_err(AppError::from_failure)
}
