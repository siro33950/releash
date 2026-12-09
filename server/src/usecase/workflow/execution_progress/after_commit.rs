//! 追記の後の配信と、起動の失敗を実行木に記録する手順。

use super::commit::CommitCandidate;
use super::{execution_not_found, ExecutionProgressUsecase};
use crate::domain::workflow::entities::workflow_execution::{
    ExecutionAdvanceDecision, TransitionOutcome,
};
use crate::domain::workflow::NodeExecutionId;
use crate::domain::workflow::{NodeExecutionFailureKind, NodeKindName, WorkflowError};

impl ExecutionProgressUsecase {
    /// 事実を追記した後の手順を進める。
    ///
    /// `outcome` があれば配信し、実行木 `execution_id` で起動する Node を起動する。
    /// 起動に失敗したら、その失敗を Node の失敗として記録する。記録も失敗したら
    /// 起動の失敗をそのまま返す。`outcome` が無ければ配信だけを行う。
    pub(crate) async fn finish_control_plane_commit(
        &self,
        worktree_path: &str,
        execution_id: &str,
        outcome: Option<ExecutionAdvanceDecision>,
    ) -> Result<(), WorkflowError> {
        if let Some(outcome) = outcome {
            self.broadcast_state(worktree_path);
            self.dispatch_node_outcome_side_effects(worktree_path, execution_id, outcome)
                .await
        } else {
            self.broadcast_state(worktree_path);
            Ok(())
        }
    }

    /// 開始した実行木が進んでいることを確かめる。
    ///
    /// 実行木が無ければ `WorkflowError::NotFound`、進んでいなければ
    /// `WorkflowError::InvalidState` で失敗する。
    pub(crate) async fn register_started_execution_tree(
        &self,
        tree_id: &str,
    ) -> Result<(), WorkflowError> {
        self.load_control_plane_execution(tree_id)
            .await?
            .ok_or_else(|| execution_not_found(tree_id))?
            .ensure_active()
    }

    /// [04] post-commit variant work（共通 side-effect helper）。
    ///
    /// snapshot は既に persist 済みである前提で、outcome variant に応じた残りの副作用のみを担当する。
    /// 起動の失敗は Node の失敗として記録し、記録が競合したら warn にして成功を返す。
    pub(super) async fn dispatch_node_outcome_side_effects(
        &self,
        worktree_path: &str,
        execution_id: &str,
        outcome: ExecutionAdvanceDecision,
    ) -> Result<(), WorkflowError> {
        match outcome {
            ExecutionAdvanceDecision::Persist => Ok(()),
            ExecutionAdvanceDecision::StartNodes(starts) => {
                if let Err(e) =
                    Box::pin(self.start_nodes(execution_id, worktree_path, starts)).await
                {
                    if let Err(settle_error) =
                        Box::pin(self.settle_runtime_failure(execution_id, &e)).await
                    {
                        if settle_error.is_version_conflict() {
                            log::warn!(
                                "workflow {execution_id}: post-commit node start was not applied: {e}"
                            );
                            return Ok(());
                        }
                        log::warn!(
                            "workflow {execution_id}: post-commit node start failed and NodeFailed settlement failed: {settle_error}"
                        );
                        return Err(e);
                    }
                    return Ok(());
                }
                Ok(())
            }
        }
    }

    pub(super) async fn settle_runtime_failure(
        &self,
        execution_id: &str,
        error: &WorkflowError,
    ) -> Result<(), WorkflowError> {
        let Some(node_execution_id) = self
            .load_execution(execution_id)
            .await?
            .runtime_failure_target()?
        else {
            return Ok(());
        };
        self.settle_runtime_failure_for_node(execution_id, &node_execution_id, error)
            .await
    }

    pub(super) async fn settle_runtime_failure_for_node(
        &self,
        execution_id: &str,
        node_execution_id: &NodeExecutionId,
        error: &WorkflowError,
    ) -> Result<(), WorkflowError> {
        if error.is_version_conflict() {
            return Err(error.clone());
        }
        let failure_kind = NodeExecutionFailureKind::of_runtime_failure(error);
        let reason = NodeExecutionFailureKind::runtime_failure_reason(error);
        crate::usecase::workflow::command::retry_control_plane_operation(
            &self.retrying,
            node_execution_id.as_str(),
            || {
                self.settle_node_failure_for_node(
                    execution_id,
                    node_execution_id,
                    reason.clone(),
                    failure_kind,
                )
            },
        )
        .await
    }

    async fn settle_node_failure_for_node(
        &self,
        execution_id: &str,
        node_execution_id: &NodeExecutionId,
        reason: String,
        failure_kind: NodeExecutionFailureKind,
    ) -> Result<(), WorkflowError> {
        let command_admission = self.command_admission().await;
        let timestamp = self.clock.now();
        let (execution, revision) = self.load_execution_at(execution_id).await?;
        let Some(observed) = execution.observe_runtime_failure(
            node_execution_id,
            reason,
            failure_kind,
            timestamp,
        )?
        else {
            return Ok(());
        };
        let facts = [observed.fact];
        let commit = CommitCandidate {
            execution_id,
            revision,
            snapshot_before: &execution,
            candidate: &execution,
            transition_outcome: TransitionOutcome::AlreadyApplied,
            facts: &facts,
        };
        let worktree_path = if observed.node_kind == NodeKindName::Command {
            if !command_admission.admits().await {
                return Ok(());
            }
            let Some(worktree_path) = self.commit_admitted(&command_admission, commit).await?
            else {
                return Ok(());
            };
            worktree_path
        } else {
            self.commit_candidate(commit).await?
        };
        drop(command_admission);
        self.finish_control_plane_commit(&worktree_path, execution_id, None)
            .await?;
        Ok(())
    }
}
