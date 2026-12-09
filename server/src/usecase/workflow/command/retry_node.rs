use crate::domain::workflow::WorkflowError;
use crate::usecase::workflow::control_plane::WorkflowControlPlaneUsecase;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetryNodeCommand {
    pub execution_id: String,
    pub node_execution_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumeSessionNodeCommand {
    pub execution_id: String,
    pub node_execution_id: String,
}

#[derive(Clone)]
pub(crate) struct WorkflowRetryNodeUsecase {
    control_plane: WorkflowControlPlaneUsecase,
}

impl WorkflowRetryNodeUsecase {
    pub(crate) fn new(control_plane: WorkflowControlPlaneUsecase) -> Self {
        Self { control_plane }
    }

    pub(crate) async fn execute(&self, command: RetryNodeCommand) -> Result<(), WorkflowError> {
        self.control_plane.retry_node(command).await
    }
}
