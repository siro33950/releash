use std::sync::Arc;

use crate::domain::agent_session::aggregates::AbnormalExitBeforeConversation;
use crate::domain::workflow::WorkflowError;

use super::command::{
    ApprovalCommand, ResumeSessionCommand, RetryNodeCommand, StartExecutionCommand,
    SubmitOutputCommand, WorkflowRetryNodeUsecase, WorkflowStartExecutionUsecase,
    WorkflowSubmitOutputUsecase,
};
use super::control_plane::WorkflowControlPlaneUsecase;
use super::execution_progress::ExecutionProgressUsecase;

#[derive(Clone)]
pub struct WorkflowRuntimeUsecase {
    pub(super) session_tabs: crate::usecase::workspace_state::session_tabs::SessionTabsUsecase,
    pub(super) state_publisher:
        Option<crate::usecase::state_subscription::StateSubscriptionUsecase>,
    pub(super) worktree_operations: Arc<crate::usecase::worktree_operation::WorktreeOperations>,
    pub(super) execution_archives: Arc<dyn crate::domain::workflow::ExecutionTreeArchiveRepository>,
    pub(super) progress: ExecutionProgressUsecase,
    pub(super) worktrees: Arc<dyn crate::domain::workflow::ManagedWorktreeService>,
    pub(super) archive_locks: Arc<
        std::sync::Mutex<
            std::collections::HashMap<String, std::sync::Weak<tokio::sync::Mutex<()>>>,
        >,
    >,
    start_execution: WorkflowStartExecutionUsecase,
    retry_node: WorkflowRetryNodeUsecase,
    submit_output: WorkflowSubmitOutputUsecase,
    control_plane: WorkflowControlPlaneUsecase,
}

impl WorkflowRuntimeUsecase {
    pub fn with_state_publisher(
        mut self,
        publisher: crate::usecase::state_subscription::StateSubscriptionUsecase,
    ) -> Self {
        self.state_publisher = Some(publisher);
        self
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new_with_worktree_operations(
        retrying: std::sync::Arc<crate::usecase::retry::Retrying>,
        progress: ExecutionProgressUsecase,
        config: Arc<dyn crate::domain::app_config::AppConfigRepository>,
        execution_archives: Arc<dyn crate::domain::workflow::ExecutionTreeArchiveRepository>,
        worktree_operations: Arc<crate::usecase::worktree_operation::WorktreeOperations>,
        session_tabs: crate::usecase::workspace_state::session_tabs::SessionTabsUsecase,
        providers: Arc<dyn crate::domain::agent_session::ProviderAvailabilityReader>,
        prompts: Arc<dyn crate::domain::workflow::PromptFileRepository>,
        origins: crate::domain::workflow::DefinitionOrigins,
        definitions: Arc<dyn crate::domain::workflow::WorkflowDefinitionRepository>,
        worktrees: Arc<dyn crate::domain::workflow::ManagedWorktreeService>,
    ) -> Self {
        let control_plane = WorkflowControlPlaneUsecase::new(retrying, progress.clone(), config);
        Self {
            session_tabs,
            state_publisher: None,
            execution_archives,
            worktree_operations,
            worktrees: worktrees.clone(),
            archive_locks: Default::default(),
            start_execution: WorkflowStartExecutionUsecase::new(
                worktrees,
                progress.clone(),
                definitions,
                progress.definition_ids.clone(),
                providers,
                prompts,
                origins,
                progress.isolated_worktrees.clone(),
                progress.trees.clone(),
            ),
            retry_node: WorkflowRetryNodeUsecase::new(control_plane.clone()),
            submit_output: WorkflowSubmitOutputUsecase::new(control_plane.clone()),
            control_plane,
            progress,
        }
    }

    pub async fn start_execution(
        &self,
        command: StartExecutionCommand,
    ) -> Result<String, WorkflowError> {
        let _mutation = self.begin_worktree_mutation(&command.worktree_path)?;
        self.start_execution.execute(command).await
    }

    pub async fn retry_node(&self, command: RetryNodeCommand) -> Result<(), WorkflowError> {
        let _mutation = self
            .begin_execution_tree_mutation(&command.execution_id)
            .await?;
        self.retry_node.execute(command).await
    }

    /// プロセスが居ない Session を起こす。同じ会話で起こすか、新しい attempt を作るかは実行木が決める。
    /// 返すのは、実行木が行ったことである。`LeftToAgentSession` のときは、何もしていない。
    /// 新しい attempt に置き換えたときは、新しい attempt の起動が、自動の再試行を含めて終わるまで待ち、
    /// 実行木が起動の失敗を記録していないかを確かめる（`WorkflowControlPlaneUsecase::settle_restarted_attempt`）。
    /// 記録していたときと、確かめられなかったときは、その失敗を入れた `AttemptNotStarted` を返す。
    /// 待つあいだ、worktree の削除を止めないように、worktree の変更の印は、待つ前に離す。
    /// 新しい attempt に置き換えたときは、置き換えた Session を止める処理の終わりも待ってから戻る
    /// （`WorkflowControlPlaneUsecase::wait_session_stop`）。置き換えは、置き換えた Session を、別の task で
    /// 止める。その停止を、この操作が戻る前に記録させるためである。呼び出し元は、置き換えたと答えた
    /// この操作が戻るまでに記録された停止を、置き換えに伴う停止として扱う（`AgentSessionOpenings::conclude`）。
    /// この操作の失敗は、新しい attempt に置き換える前の失敗だけである。
    pub async fn resume_session(
        &self,
        command: ResumeSessionCommand,
    ) -> Result<crate::usecase::agent_session::SessionResumeOutcome, WorkflowError> {
        use crate::usecase::agent_session::SessionResumeOutcome;
        let execution_id = command.execution_id.clone();
        let session_id = command.session_id.clone();
        let mutation = self
            .begin_execution_tree_mutation(&command.execution_id)
            .await?;
        let outcome = self.control_plane.resume_session(command).await;
        drop(mutation);
        let outcome = match outcome? {
            SessionResumeOutcome::AttemptRestarted { restarted } => match self
                .control_plane
                .settle_restarted_attempt(&execution_id, &restarted)
                .await
            {
                Ok(()) => SessionResumeOutcome::AttemptRestarted { restarted },
                Err(failure) => SessionResumeOutcome::AttemptNotStarted { failure },
            },
            outcome => outcome,
        };
        if matches!(
            outcome,
            SessionResumeOutcome::AttemptRestarted { .. }
                | SessionResumeOutcome::AttemptNotStarted { .. }
        ) {
            self.control_plane.wait_session_stop(&session_id).await;
        }
        Ok(outcome)
    }

    /// 会話が始まる前の異常終了で止まった Session の Node を、待機の後で起動し直す。
    /// `exit` は、その Session の AgentSession が下した判定である。
    ///
    /// 起動し直すかは実行木が決める。待機の前（`WorkflowControlPlaneUsecase::await_abnormal_exit_restart`）と、
    /// 待機の後（`WorkflowControlPlaneUsecase::restart_after_abnormal_exit`）の両方で確かめる。
    /// 起動し直さないと決まったときは、何もせずに成功を返す。待機のあいだに、実行木がアーカイブされたときと、
    /// 利用者の操作で新しい attempt ができたときが、これに当たる。
    /// 待機の後で、サーバが操作を受け付けているかを一度確かめ、受け付けていなければ、起動し直さずに
    /// 成功を返す。client の呼び出しの入口と同じ確かめ方である。確かめた後で始まった終了処理は、
    /// 始めた起動し直しを止めない。
    /// 待つあいだ、worktree の削除を止めないように、worktree の変更の印は、待機の後で取る。
    /// 新しい attempt の起動の失敗は、Node の失敗として実行木に記録される。
    pub(crate) async fn restart_after_abnormal_exit(
        &self,
        tree_id: &str,
        exit: &AbnormalExitBeforeConversation,
    ) -> Result<(), WorkflowError> {
        let Some(waited) = self
            .control_plane
            .await_abnormal_exit_restart(tree_id, exit.agent_session_id())
            .await?
        else {
            return Ok(());
        };
        if !self.progress.admits_operations().await {
            return Ok(());
        }
        let _mutation = self.begin_execution_tree_mutation(tree_id).await?;
        self.control_plane
            .restart_after_abnormal_exit(tree_id, &waited, exit)
            .await
    }

    pub async fn resolve_approval(&self, command: ApprovalCommand) -> Result<(), WorkflowError> {
        let _mutation = self
            .begin_execution_tree_mutation(&command.execution_id)
            .await?;
        self.control_plane.resolve_approval(command).await
    }

    pub async fn submit_output(&self, command: SubmitOutputCommand) -> Result<(), WorkflowError> {
        let node_execution_id =
            super::command::WorkflowRuntimeCommandPreflight.validate_submit_output(&command)?;
        let id = self
            .control_plane
            .resolve_workflow_execution_id(&node_execution_id)
            .await?
            .ok_or_else(|| WorkflowError::NotFound(node_execution_id.to_string()))?;
        let _mutation = self.begin_execution_tree_mutation(&id).await?;
        self.submit_output.execute(command).await
    }

    pub async fn shutdown_active_commands(&self) {
        self.progress.shutdown_active_commands().await;
    }
}

#[async_trait::async_trait]
impl super::WorkspaceNodeWorkflowCommandExecutor for WorkflowRuntimeUsecase {
    async fn approve_node(&self, command: ApprovalCommand) -> Result<(), WorkflowError> {
        self.resolve_approval(command).await
    }

    async fn retry_node(&self, command: RetryNodeCommand) -> Result<(), WorkflowError> {
        self.retry_node(command).await
    }
}

#[async_trait::async_trait]
impl crate::usecase::provider_lifecycle::ProviderExecutionTreeStopTransaction
    for WorkflowRuntimeUsecase
{
    fn begin_worktree_mutation(
        &self,
        path: &str,
    ) -> Result<
        crate::usecase::worktree_operation::WorktreeMutationGuard,
        crate::usecase::provider_lifecycle::ProviderLifecycleIngressUsecaseError,
    > {
        self.begin_worktree_mutation(path).map_err(|_| {
            crate::usecase::provider_lifecycle::ProviderLifecycleIngressUsecaseError::Conflict
        })
    }

    async fn commit_provider_stop(
        &self,
        command: crate::usecase::provider_lifecycle::ProviderExecutionTreeStopCommand,
        lifecycle_events: Vec<crate::domain::provider_lifecycle::ScopedProviderLifecycleEvent>,
    ) -> Result<
        crate::usecase::provider_lifecycle::ProviderStopCommit,
        crate::usecase::provider_lifecycle::ProviderLifecycleIngressUsecaseError,
    > {
        let recorded = self
            .control_plane
            .record_provider_stop(command, &lifecycle_events)
            .await
            .map_err(provider_stop_error)?;
        let received_stop = recorded.received_stop().cloned();
        if !lifecycle_events.is_empty() {
            if let Err(error) = self.progress.provider_events.append(lifecycle_events).await {
                log::warn!(
                    "workflow provider Stop facts committed but provider lifecycle commit failed: {error:?}"
                );
            }
        }
        let control_plane = self.control_plane.clone();
        Ok(crate::usecase::provider_lifecycle::ProviderStopCommit {
            received_stop,
            follow_up: Box::pin(async move {
                control_plane
                    .advance_after_provider_stop(recorded)
                    .await
                    .map_err(provider_stop_error)
            }),
        })
    }
}

fn provider_stop_error(
    error: WorkflowError,
) -> crate::usecase::provider_lifecycle::ProviderLifecycleIngressUsecaseError {
    match error {
        WorkflowError::Validation(_)
        | WorkflowError::NoNodes
        | WorkflowError::Diagnostics(_)
        | WorkflowError::InvalidState(_)
        | WorkflowError::SessionResumeRejected(_)
        | WorkflowError::RestartedAttemptNotStarted(_)
        | WorkflowError::NotFound(_)
        | WorkflowError::UnauthorizedApprovalTarget(_) => {
            crate::usecase::provider_lifecycle::ProviderLifecycleIngressUsecaseError::InvalidInput
        }
        WorkflowError::Conflict(_) => {
            crate::usecase::provider_lifecycle::ProviderLifecycleIngressUsecaseError::Conflict
        }
        error @ (WorkflowError::Technical(_)
        | WorkflowError::AgentSessionRejected(_)
        | WorkflowError::Editor(_)) => {
            crate::usecase::provider_lifecycle::ProviderLifecycleIngressUsecaseError::Store(
                error.into(),
            )
        }
        WorkflowError::CorruptStoredState(_) | WorkflowError::IncompatibleStoredEvent(_) => {
            crate::usecase::provider_lifecycle::ProviderLifecycleIngressUsecaseError::Corrupt
        }
    }
}

impl crate::usecase::agent_session::WorktreeMutationAdmission for WorkflowRuntimeUsecase {
    fn begin_worktree_mutation(
        &self,
        path: &str,
    ) -> Result<crate::usecase::worktree_operation::WorktreeMutationGuard, WorkflowError> {
        self.begin_worktree_mutation(path)
    }
}

#[async_trait::async_trait]
impl crate::usecase::agent_session::StartedExecutionTreeRegistrar for WorkflowRuntimeUsecase {
    async fn register_started_execution_tree(
        &self,
        tree_id: &str,
    ) -> Result<(), crate::usecase::agent_session::StartedExecutionTreeRegistrationError> {
        self.progress
            .register_started_execution_tree(tree_id)
            .await
            .map_err(map_started_execution_tree_error)
    }
}

#[async_trait::async_trait]
impl crate::usecase::agent_session::AgentSessionExecutionTreeLifecycle for WorkflowRuntimeUsecase {
    async fn lock_execution_tree(
        &self,
        tree_id: &str,
    ) -> Result<tokio::sync::OwnedMutexGuard<()>, WorkflowError> {
        self.lock_execution_tree(tree_id).await
    }

    async fn restore_execution_tree(&self, tree_id: &str) -> Result<(), WorkflowError> {
        self.restore_execution_tree_locked(tree_id).await
    }

    async fn resume_session(
        &self,
        tree_id: &str,
        session_id: &str,
    ) -> Result<crate::usecase::agent_session::SessionResumeOutcome, WorkflowError> {
        self.resume_session(ResumeSessionCommand {
            execution_id: tree_id.to_string(),
            session_id: session_id.to_string(),
        })
        .await
    }

    fn schedule_restart_after_abnormal_exit(
        &self,
        tree_id: &str,
        exit: AbnormalExitBeforeConversation,
    ) -> Result<(), WorkflowError> {
        let runtime = self.clone();
        let tree_id = tree_id.to_string();
        tokio::spawn(async move {
            let _ = crate::common::telemetry::warn_on_failure(
                runtime.restart_after_abnormal_exit(&tree_id, &exit),
                "Restarting the Node after an abnormal exit of AgentSession",
                exit.agent_session_id(),
                |_| true,
            )
            .await;
        });
        Ok(())
    }
}

fn map_started_execution_tree_error(
    error: WorkflowError,
) -> crate::usecase::agent_session::StartedExecutionTreeRegistrationError {
    match error {
        error @ (WorkflowError::Technical(_)
        | WorkflowError::AgentSessionRejected(_)
        | WorkflowError::Editor(_)) => {
            crate::usecase::agent_session::StartedExecutionTreeRegistrationError::Store(
                error.into(),
            )
        }
        WorkflowError::Validation(_)
        | WorkflowError::NoNodes
        | WorkflowError::Diagnostics(_)
        | WorkflowError::InvalidState(_)
        | WorkflowError::SessionResumeRejected(_)
        | WorkflowError::RestartedAttemptNotStarted(_)
        | WorkflowError::NotFound(_)
        | WorkflowError::UnauthorizedApprovalTarget(_)
        | WorkflowError::Conflict(_)
        | WorkflowError::CorruptStoredState(_)
        | WorkflowError::IncompatibleStoredEvent(_) => {
            crate::usecase::agent_session::StartedExecutionTreeRegistrationError::Corrupt
        }
    }
}

#[cfg(test)]
#[path = "runtime_command_test.rs"]
pub(crate) mod runtime_command_tests;

#[cfg(feature = "test-support")]
impl WorkflowRuntimeUsecase {
    pub fn test_replace_worktree_operations(
        &mut self,
        operations: Arc<crate::usecase::worktree_operation::WorktreeOperations>,
    ) {
        self.worktree_operations = operations;
    }

    pub fn test_worktree_operations(
        &self,
    ) -> &crate::usecase::worktree_operation::WorktreeOperations {
        &self.worktree_operations
    }
}
