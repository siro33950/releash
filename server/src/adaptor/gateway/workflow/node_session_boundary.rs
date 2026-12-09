use std::sync::Arc;

use crate::domain::provider_lifecycle::ProviderKind;
use crate::domain::workflow::WorkflowError;
use crate::domain::workspace_tree::WorkspaceIdentity;
use crate::usecase::agent_session::{
    AgentSessionInitialInstructionUsecase, AgentSessionLaunchUsecase,
    AgentSessionLaunchUsecaseError, AgentSessionLifecycleUsecase,
    WorkflowAgentSessionLaunchRequest,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkflowSessionLaunchConfig {
    pub provider: ProviderKind,
    pub model: Option<String>,
    pub permission: Option<crate::domain::workflow::SessionPermission>,
}

/// 起動済み Workflow AgentSession の識別情報。
pub struct NodeSessionInfo {
    pub id: String,
}

#[async_trait::async_trait]
pub trait WorkflowAgentSessionPort: Send + Sync {
    async fn prepare_workflow_agent_session(
        &self,
        workspace_worktree_path: &str,
        worktree_path: &str,
        config: WorkflowSessionLaunchConfig,
        workflow_execution_id: &str,
        node_execution_id: &str,
        initial_instruction: &str,
    ) -> Result<NodeSessionInfo, WorkflowError>;

    async fn activate_workflow_agent_session(
        &self,
        node_session_id: &str,
        node_execution_id: &str,
    ) -> Result<(), WorkflowError>;

    async fn confirm_workflow_agent_session_attachment(
        &self,
        node_session_id: &str,
    ) -> Result<(), WorkflowError>;

    /// Session は Session と child の組ごとに受け付けを記録してから指示を書き込む。
    /// 同じ child の再送では、指示をもう一度は書き込まずに成功を返す。
    /// 指示の書き込みに失敗して届いたかどうか分からないときも、成功を返す。
    /// 指示が空のとき、Session が見つからないとき、Session が workflow の指示を受け付けない
    /// 状態のときは `WorkflowError::AgentSessionRejected` で、受け付けを記録できないときは
    /// 技術的な失敗で失敗する。
    async fn dispatch_continuation(
        &self,
        node_session_id: &str,
        child_execution_id: &str,
        instruction: &str,
    ) -> Result<(), WorkflowError>;

    async fn has_recoverable_conversation(
        &self,
        node_session_id: &str,
    ) -> Result<bool, WorkflowError>;

    async fn recover_workflow_agent_session_provider(
        &self,
        node_session_id: &str,
        node_execution_id: &str,
    ) -> Result<(), WorkflowError>;

    async fn stop_agent_session_for_terminal_node_preserving_checkpoint(
        &self,
        node_session_id: &str,
        node_execution_id: &str,
    ) -> Result<(), WorkflowError>;

    async fn rollback_workflow_agent_session(
        &self,
        node_session_id: &str,
        node_execution_id: &str,
    ) -> Result<(), WorkflowError>;
}

pub struct ProviderWorkflowAgentSessionPort {
    launch: Arc<AgentSessionLaunchUsecase>,
    initial_instruction: Arc<AgentSessionInitialInstructionUsecase>,
    lifecycle: Arc<AgentSessionLifecycleUsecase>,
}

fn activation_error(node_session_id: &str, error: AgentSessionLaunchUsecaseError) -> WorkflowError {
    let context = format!("activate Workflow AgentSession '{node_session_id}'");
    if error.technical_failure().is_none() {
        return WorkflowError::AgentSessionRejected(format!("{context}: {error}"));
    }
    launch_failure(context, error)
}

impl ProviderWorkflowAgentSessionPort {
    pub fn new(
        launch: Arc<AgentSessionLaunchUsecase>,
        initial_instruction: Arc<AgentSessionInitialInstructionUsecase>,
        lifecycle: Arc<AgentSessionLifecycleUsecase>,
    ) -> Self {
        Self {
            launch,
            initial_instruction,
            lifecycle,
        }
    }
}

fn workflow_launch_request(
    workspace_worktree_path: &str,
    worktree_path: &str,
    config: WorkflowSessionLaunchConfig,
    workflow_execution_id: &str,
    node_execution_id: &str,
    initial_instruction: &str,
) -> WorkflowAgentSessionLaunchRequest {
    WorkflowAgentSessionLaunchRequest {
        workspace: WorkspaceIdentity::new(workspace_worktree_path),
        worktree_path: worktree_path.to_string(),
        provider: config.provider,
        model: config.model,
        permission: config.permission,
        workflow_execution_id: workflow_execution_id.to_string(),
        node_execution_id: node_execution_id.to_string(),
        initial_instruction: initial_instruction.to_string(),
        rows: 24,
        cols: 80,
        caller_request_id: format!("workflow-node-launch-{node_execution_id}"),
    }
}

#[async_trait::async_trait]
impl WorkflowAgentSessionPort for ProviderWorkflowAgentSessionPort {
    async fn prepare_workflow_agent_session(
        &self,
        workspace_worktree_path: &str,
        worktree_path: &str,
        config: WorkflowSessionLaunchConfig,
        workflow_execution_id: &str,
        node_execution_id: &str,
        initial_instruction: &str,
    ) -> Result<NodeSessionInfo, WorkflowError> {
        let launched = self
            .launch
            .prepare_workflow_node(workflow_launch_request(
                workspace_worktree_path,
                worktree_path,
                config,
                workflow_execution_id,
                node_execution_id,
                initial_instruction,
            ))
            .await
            .map_err(|error| {
                launch_failure(
                    format!("launch Workflow AgentSession for NodeExecution '{node_execution_id}'"),
                    error,
                )
            })?;
        Ok(NodeSessionInfo {
            id: launched.session().id().to_string(),
        })
    }

    async fn activate_workflow_agent_session(
        &self,
        node_session_id: &str,
        _node_execution_id: &str,
    ) -> Result<(), WorkflowError> {
        self.launch
            .activate_workflow_node(node_session_id)
            .await
            .map_err(|error| activation_error(node_session_id, error))?;
        Ok(())
    }

    async fn confirm_workflow_agent_session_attachment(
        &self,
        node_session_id: &str,
    ) -> Result<(), WorkflowError> {
        self.launch
            .confirm_workflow_node_attachment(node_session_id)
            .await
            .map_err(|error| {
                launch_failure(
                    format!("confirm Workflow AgentSession attachment '{node_session_id}'"),
                    error,
                )
            })
    }

    async fn dispatch_continuation(
        &self,
        node_session_id: &str,
        child_execution_id: &str,
        instruction: &str,
    ) -> Result<(), WorkflowError> {
        self.initial_instruction
            .dispatch_continuation(
                node_session_id,
                instruction,
                &format!("workflow-delegate-continuation-{node_session_id}-{child_execution_id}"),
            )
            .await
            .map(|_| ())
            .map_err(|error| {
                use crate::usecase::agent_session::AgentSessionInitialInstructionError as E;
                let message =
                    format!("continue Workflow AgentSession '{node_session_id}': {error:?}");
                match error {
                    E::Store(failure) => {
                        WorkflowError::Technical(failure.with_message(message).into())
                    }
                    E::StorageUnavailable | E::Corrupt => WorkflowError::technical(message),
                    E::InvalidInput | E::NotFound | E::Conflict(_) => {
                        WorkflowError::AgentSessionRejected(message)
                    }
                }
            })
    }

    async fn has_recoverable_conversation(
        &self,
        node_session_id: &str,
    ) -> Result<bool, WorkflowError> {
        self.lifecycle
            .has_recoverable_conversation(node_session_id)
            .await
            .map_err(|error| {
                lifecycle_error(
                    format!("read provider conversation for '{node_session_id}'"),
                    error,
                )
            })
    }

    async fn recover_workflow_agent_session_provider(
        &self,
        node_session_id: &str,
        node_execution_id: &str,
    ) -> Result<(), WorkflowError> {
        let outcome = self
            .lifecycle
            .ensure_provider_running(
                node_session_id,
                24,
                80,
                &format!(
                    "workflow-node-provider-recovery-{node_execution_id}-{}",
                    uuid::Uuid::new_v4()
                ),
            )
            .await
            .map_err(|error| {
                lifecycle_error(
                    format!("recover provider for Workflow AgentSession '{node_session_id}'"),
                    error,
                )
            })?;
        match outcome {
            crate::usecase::agent_session::AgentSessionOpenOutcome::Attached
            | crate::usecase::agent_session::AgentSessionOpenOutcome::Resumed => Ok(()),
            _ => Err(WorkflowError::AgentSessionRejected(format!(
                "provider for Workflow AgentSession '{node_session_id}' did not resume"
            ))),
        }
    }

    async fn stop_agent_session_for_terminal_node_preserving_checkpoint(
        &self,
        node_session_id: &str,
        node_execution_id: &str,
    ) -> Result<(), WorkflowError> {
        self.lifecycle
            .stop_for_terminal_execution_tree_node_preserving_checkpoint(
                node_session_id,
                node_execution_id,
                &format!("workflow-node-terminal-stop-{node_execution_id}"),
            )
            .await
            .map_err(|error| {
                lifecycle_error(format!("stop Workflow AgentSession '{node_session_id}' for NodeExecution '{node_execution_id}'"), error)
            })
    }

    async fn rollback_workflow_agent_session(
        &self,
        node_session_id: &str,
        node_execution_id: &str,
    ) -> Result<(), WorkflowError> {
        self.launch
            .rollback_workflow_node(
                node_session_id,
                &format!("workflow-node-launch-rollback-{node_execution_id}-{node_session_id}"),
            )
            .await
            .map_err(|error| {
                launch_failure(
                    format!("rollback unattached Workflow AgentSession '{node_session_id}'"),
                    error,
                )
            })
    }
}

#[async_trait::async_trait]
impl crate::domain::workflow::NodeSessionService for ProviderWorkflowAgentSessionPort {
    async fn prepare(
        &self,
        launch: &crate::domain::workflow::NodeSessionLaunch,
    ) -> Result<String, WorkflowError> {
        self.prepare_workflow_agent_session(
            &launch.workspace_worktree_path,
            &launch.worktree_path,
            WorkflowSessionLaunchConfig {
                provider: launch.provider,
                model: launch.model.clone(),
                permission: launch.permission,
            },
            launch.execution_tree_id.as_str(),
            launch.node_execution_id.as_str(),
            &launch.initial_instruction,
        )
        .await
        .map(|session| session.id)
    }

    async fn activate(
        &self,
        session_id: &str,
        node_execution_id: &crate::domain::workflow::NodeExecutionId,
    ) -> Result<(), WorkflowError> {
        self.activate_workflow_agent_session(session_id, node_execution_id.as_str())
            .await?;
        if let Err(error) = self
            .confirm_workflow_agent_session_attachment(session_id)
            .await
        {
            log::warn!(
                "NodeExecution '{node_execution_id}': failed to release attached AgentSession '{session_id}' launch state: {error}"
            );
        }
        Ok(())
    }

    async fn rollback(
        &self,
        session_id: &str,
        node_execution_id: &crate::domain::workflow::NodeExecutionId,
    ) -> Result<(), WorkflowError> {
        self.rollback_workflow_agent_session(session_id, node_execution_id.as_str())
            .await
    }

    async fn resume(
        &self,
        session_id: &str,
        node_execution_id: &crate::domain::workflow::NodeExecutionId,
    ) -> Result<(), WorkflowError> {
        self.recover_workflow_agent_session_provider(session_id, node_execution_id.as_str())
            .await
    }

    async fn dispatch_continuation(
        &self,
        session_id: &str,
        child_execution_id: &crate::domain::workflow::NodeExecutionId,
        instruction: &str,
    ) -> Result<(), WorkflowError> {
        WorkflowAgentSessionPort::dispatch_continuation(
            self,
            session_id,
            child_execution_id.as_str(),
            instruction,
        )
        .await
    }

    async fn has_recoverable_conversation(&self, session_id: &str) -> Result<bool, WorkflowError> {
        WorkflowAgentSessionPort::has_recoverable_conversation(self, session_id).await
    }

    async fn stop(
        &self,
        session_id: &str,
        node_execution_id: &crate::domain::workflow::NodeExecutionId,
    ) -> Result<(), WorkflowError> {
        self.stop_agent_session_for_terminal_node_preserving_checkpoint(
            session_id,
            node_execution_id.as_str(),
        )
        .await
    }
}

fn lifecycle_error(
    context: String,
    error: crate::usecase::agent_session::AgentSessionLifecycleUsecaseError,
) -> WorkflowError {
    match error.technical_failure() {
        Some(failure) => WorkflowError::Technical(
            crate::domain::failure::TechnicalFailure {
                nature: failure.nature,
                message: format!("{context}: {}", failure.message),
            }
            .into(),
        ),
        None => WorkflowError::AgentSessionRejected(format!("{context}: {error:?}")),
    }
}

fn launch_failure(context: String, error: AgentSessionLaunchUsecaseError) -> WorkflowError {
    match error.technical_failure() {
        Some(failure) => WorkflowError::Technical(
            crate::domain::failure::TechnicalFailure {
                nature: failure.nature,
                message: format!("{context}: {}", failure.message),
            }
            .into(),
        ),
        None => WorkflowError::AgentSessionRejected(format!("{context}: {error:?}")),
    }
}

#[cfg(test)]
#[path = "node_session_boundary_test.rs"]
mod node_session_boundary_tests;
