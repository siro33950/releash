use crate::domain::workflow::WorkflowError;
use crate::usecase::workflow::control_plane::WorkflowControlPlaneUsecase;

use super::preflight::WorkflowRuntimeCommandPreflight;

#[derive(Debug, Clone, PartialEq)]
pub struct SubmitOutputArtifact {
    pub contract: String,
    pub value: crate::domain::workflow::WorkflowValue,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SubmitOutputCommand {
    pub node_execution_id: String,
    pub artifact: Option<SubmitOutputArtifact>,
}

#[derive(Clone)]
pub(crate) struct WorkflowSubmitOutputUsecase {
    control_plane: WorkflowControlPlaneUsecase,
    preflight: WorkflowRuntimeCommandPreflight,
}

impl WorkflowSubmitOutputUsecase {
    pub(crate) fn new(control_plane: WorkflowControlPlaneUsecase) -> Self {
        Self {
            control_plane,
            preflight: WorkflowRuntimeCommandPreflight,
        }
    }

    pub(crate) async fn execute(&self, command: SubmitOutputCommand) -> Result<(), WorkflowError> {
        let node_execution_id = self.preflight.validate_submit_output(&command)?;
        self.control_plane
            .submit_output(node_execution_id, command.artifact)
            .await
    }
}
