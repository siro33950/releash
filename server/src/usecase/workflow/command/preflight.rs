use crate::domain::workflow::services::approval_rules;
use crate::domain::workflow::{
    ContractType, ExecutionTreeId, NodeDefinitionName, NodeExecutionId, WorkflowDefinitionName,
    WorkflowError, WorkspaceWorktreePath,
};

use super::{ApprovalCommand, StartExecutionCommand, SubmitOutputCommand};

#[derive(Debug, Clone, Default)]
pub(crate) struct WorkflowRuntimeCommandPreflight;

impl WorkflowRuntimeCommandPreflight {
    pub(crate) fn validate_start_execution(
        &self,
        command: &StartExecutionCommand,
    ) -> Result<(), WorkflowError> {
        WorkflowDefinitionName::new(command.workflow_name.clone())?;
        WorkspaceWorktreePath::new(command.worktree_path.clone())?;
        Ok(())
    }

    /// 承認の指示 `command` を確かめ、承認する実行木の ID を返す。
    pub(crate) fn validate_approval(
        &self,
        command: &ApprovalCommand,
    ) -> Result<ExecutionTreeId, WorkflowError> {
        let tree_id = ExecutionTreeId::new(command.execution_id.clone())?;
        NodeDefinitionName::new(command.node_name.clone())?;
        approval_rules::validate_optional_comment_text(
            command.comment.as_deref(),
            "Approve comment",
        )
        .map_err(|err| WorkflowError::validation(err.to_string()))?;
        Ok(tree_id)
    }

    /// 成果の提出 `command` を確かめ、提出先の NodeExecution の ID を返す。
    pub(crate) fn validate_submit_output(
        &self,
        command: &SubmitOutputCommand,
    ) -> Result<NodeExecutionId, WorkflowError> {
        let node_execution_id = NodeExecutionId::new(command.node_execution_id.clone())?;
        if let Some(artifact) = &command.artifact {
            ContractType::new(artifact.contract.clone())?;
        }
        Ok(node_execution_id)
    }
}

#[cfg(test)]
#[path = "preflight_test.rs"]
mod preflight_tests;
