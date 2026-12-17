use std::sync::Arc;

use crate::domain::agent_session::{
    ProviderAgentLaunchGatewayError, ProviderAgentTerminalGatewayError,
};
use crate::domain::failure::{Failure, WorkFailure};
use crate::domain::identity::IdentityIssuer;
use crate::domain::workflow::entities::workflow_execution::SessionContinuation;
use crate::domain::workflow::{
    NodeExecutionId, NodeSessionLaunch, WorkflowError, WorkflowTechnicalFailure,
};
use crate::usecase::agent_session::{
    AgentSessionInitialInstructionUsecase, AgentSessionLaunchUsecase,
    AgentSessionLaunchUsecaseError, AgentSessionLifecycleUsecase,
    AgentSessionLifecycleUsecaseError,
};

/// 実行木の usecase が呼ぶ Session の操作を、AgentSession の usecase で行う。
pub struct WorkflowNodeSessions {
    launch: Arc<AgentSessionLaunchUsecase>,
    initial_instruction: Arc<AgentSessionInitialInstructionUsecase>,
    lifecycle: Arc<AgentSessionLifecycleUsecase>,
    identities: Arc<dyn IdentityIssuer>,
}

impl WorkflowNodeSessions {
    pub fn new(
        launch: Arc<AgentSessionLaunchUsecase>,
        initial_instruction: Arc<AgentSessionInitialInstructionUsecase>,
        lifecycle: Arc<AgentSessionLifecycleUsecase>,
        identities: Arc<dyn IdentityIssuer>,
    ) -> Self {
        Self {
            launch,
            initial_instruction,
            lifecycle,
            identities,
        }
    }
}

#[async_trait::async_trait]
impl crate::usecase::workflow::NodeSessionService for WorkflowNodeSessions {
    async fn prepare(
        &self,
        launch: &NodeSessionLaunch,
    ) -> Result<crate::domain::workflow::PreparedNodeSession, WorkflowError> {
        let context = || {
            format!(
                "launch Workflow AgentSession for NodeExecution '{}'",
                launch.node_execution_id()
            )
        };
        self.launch
            .prepare_workflow_node(launch)
            .await
            .map_err(|error| launch_failure(context(), error))
    }

    async fn activate(
        &self,
        prepared: &crate::domain::workflow::PreparedNodeSession,
    ) -> Result<(), WorkflowError> {
        let session_id = prepared.session_id();
        let node_execution_id = prepared.node_execution_id();
        self.launch
            .activate_workflow_node(session_id, node_execution_id.as_str())
            .await
            .map_err(|error| activation_error(session_id, error))?;
        self.launch
            .release_activated_workflow_node(session_id)
            .await;
        Ok(())
    }

    async fn rollback(
        &self,
        prepared: &crate::domain::workflow::PreparedNodeSession,
    ) -> Result<(), WorkflowError> {
        let session_id = prepared.session_id();
        let node_execution_id = prepared.node_execution_id();
        self.launch
            .rollback_workflow_node(session_id, node_execution_id.as_str())
            .await
            .map_err(|error| {
                launch_failure(
                    format!("rollback unattached Workflow AgentSession '{session_id}'"),
                    error,
                )
            })
    }

    async fn resume(
        &self,
        session_id: &str,
        node_execution_id: &NodeExecutionId,
    ) -> Result<(), WorkflowError> {
        let outcome = self
            .lifecycle
            .ensure_provider_running(
                session_id,
                node_execution_id.as_str(),
                crate::usecase::agent_session::RESUMED_TERMINAL_ROWS,
                crate::usecase::agent_session::RESUMED_TERMINAL_COLS,
                &format!(
                    "workflow-node-provider-recovery-{node_execution_id}-{}",
                    self.identities.issue()
                ),
            )
            .await
            .map_err(|error| {
                lifecycle_error(
                    format!("recover provider for Workflow AgentSession '{session_id}'"),
                    error,
                )
            })?;
        match outcome {
            crate::usecase::agent_session::AgentSessionOpenOutcome::Attached
            | crate::usecase::agent_session::AgentSessionOpenOutcome::Resumed => Ok(()),
            _ => Err(WorkflowError::AgentSessionRejected(format!(
                "provider for Workflow AgentSession '{session_id}' did not resume"
            ))),
        }
    }

    async fn dispatch_continuation(
        &self,
        continuation: &SessionContinuation,
    ) -> Result<(), WorkflowError> {
        let failure = |error| {
            use crate::usecase::agent_session::AgentSessionInitialInstructionError as E;
            let context = format!(
                "continue Workflow AgentSession '{}'",
                continuation.session_id()
            );
            match error {
                E::Store(failure) | E::Conflict(failure) => technical(&context, failure),
                error => without_content(&context, WorkFailure::from_error(&error)),
            }
        };
        match self
            .initial_instruction
            .continuation_delivery(continuation)
            .await
            .map_err(failure)?
        {
            crate::domain::agent_session::aggregates::ContinuationDelivery::AlreadyAdmitted => {
                return Ok(())
            }
            crate::domain::agent_session::aggregates::ContinuationDelivery::Required => {}
        }
        self.resume(continuation.session_id(), continuation.node_execution_id())
            .await?;
        self.initial_instruction
            .dispatch_continuation(continuation)
            .await
            .map(|_| ())
            .map_err(failure)
    }

    async fn has_recoverable_conversation(&self, session_id: &str) -> Result<bool, WorkflowError> {
        self.lifecycle
            .has_recoverable_conversation(session_id)
            .await
            .map_err(|error| {
                lifecycle_error(
                    format!("read provider conversation for '{session_id}'"),
                    error,
                )
            })
    }

    async fn stop(
        &self,
        session_id: &str,
        node_execution_id: &NodeExecutionId,
    ) -> Result<(), WorkflowError> {
        self.lifecycle
            .stop_for_terminal_execution_tree_node_preserving_checkpoint(
                session_id,
                node_execution_id.as_str(),
                &format!("workflow-node-terminal-stop-{node_execution_id}"),
            )
            .await
            .map_err(|error| {
                lifecycle_error(
                    format!(
                        "stop Workflow AgentSession '{session_id}' for NodeExecution '{node_execution_id}'"
                    ),
                    error,
                )
            })
    }
}

/// 起動の失敗を workflow の失敗にする。中身を持たない失敗の文言には、失敗の表示を使う。
fn activation_error(session_id: &str, error: AgentSessionLaunchUsecaseError) -> WorkflowError {
    launch_failure_described(
        format!("activate Workflow AgentSession '{session_id}'"),
        error,
        |error| WorkFailure {
            kind: Failure::from(error),
            message: error.to_string(),
        },
    )
}

fn lifecycle_error(context: String, error: AgentSessionLifecycleUsecaseError) -> WorkflowError {
    use AgentSessionLifecycleUsecaseError as E;
    match error {
        E::Workflow(WorkflowError::Technical(failure)) => technical(&context, failure),
        E::Workflow(error) => error,
        E::Store(failure) | E::Conflict(failure) => technical(&context, failure),
        E::Launch(ProviderAgentLaunchGatewayError::Technical(failure))
        | E::Terminal(ProviderAgentTerminalGatewayError::Technical(failure)) => {
            technical(&context, failure)
        }
        error => without_content(&context, WorkFailure::from_error(&error)),
    }
}

fn launch_failure(context: String, error: AgentSessionLaunchUsecaseError) -> WorkflowError {
    launch_failure_described(context, error, WorkFailure::from_error)
}

/// 起動の usecase の失敗を workflow の失敗にする。
///
/// 中身を持つ失敗は、型を保って返す（[`technical`]）。中身を持たない失敗は、`describe` が作った
/// 分類と文言（`WorkFailure`）から組み立てる（[`without_content`]）。
fn launch_failure_described(
    context: String,
    error: AgentSessionLaunchUsecaseError,
    describe: impl FnOnce(&AgentSessionLaunchUsecaseError) -> WorkFailure,
) -> WorkflowError {
    use AgentSessionLaunchUsecaseError as E;
    match error {
        E::Technical(failure)
        | E::Launch(ProviderAgentLaunchGatewayError::Technical(failure))
        | E::Terminal(ProviderAgentTerminalGatewayError::Technical(failure)) => {
            technical(&context, failure)
        }
        E::Store(failure) | E::Conflict(failure) => technical(&context, failure),
        E::Resume(error) => lifecycle_error(context, error),
        error => without_content(&context, describe(&error)),
    }
}

/// 中身を持たない失敗 `failure` を、操作 `context` を文言の先頭に足して、workflow の失敗に組み立てる。
///
/// AgentSession の usecase の失敗のうち、変種だけで表されるもの（`InvalidInput`、`StorageUnavailable` など）に使う。
/// 業務の失敗は `AgentSessionRejected`、技術的な失敗は `Technical` にする。業務か技術かと、技術的な失敗の
/// 種類は、`failure` が持つ分類（`Failure::from`）をそのまま使い、ここでは決め直さない。
/// 中身（`TechnicalFailure`、`StorageFailure`）を持つ失敗には使わない。それは [`technical`] で、型を保って渡す。
fn without_content(context: &str, failure: WorkFailure) -> WorkflowError {
    let message = format!("{context}: {}", failure.message);
    match failure.kind {
        Failure::Business(_) => WorkflowError::AgentSessionRejected(message),
        Failure::Technical(nature) => WorkflowError::Technical(
            crate::domain::failure::TechnicalFailure { nature, message }.into(),
        ),
    }
}

/// 中身を持つ失敗 `failure` を、種類と中身を保ったまま、操作 `context` を文言の先頭に足して返す。
///
/// 技術的な失敗と、保存の失敗（`StorageFailure`）に使う。保存の失敗は、版の競合も含めて、型を保って渡す。
/// 版の競合かどうかは、失敗を読む側が、保存の失敗の分類（`Failure::from`）で決める。ここでは決めない。
fn technical(context: &str, failure: impl Into<WorkflowTechnicalFailure>) -> WorkflowError {
    WorkflowError::Technical(failure.into().with_context(context))
}

#[cfg(test)]
#[path = "workflow_node_session_test.rs"]
mod workflow_node_session_tests;
