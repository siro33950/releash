//! 実行木の続きを進め、Session を再開し、実行木の process を止める手順。

use super::activation::run_runtime_activation;
use super::delegate::DelegateInjectionOrigin;
use super::{execution_not_found, ExecutionProgressUsecase};
use crate::domain::workflow::entities::workflow_execution::{
    ExecutionAdvanceDecision, ExecutionTree, NodeStart, ReconciliationStep,
};
use crate::domain::workflow::{ExecutionTreeId, NodeExecutionId, WorkflowError};

/// 1 回の続きで前進を繰り返す回数の上限。
const MAX_ADVANCE_ROUNDS: usize = 4_096;

/// 前進を `rounds` 回繰り返した後に、もう 1 回繰り返してよいかを確かめる。
///
/// `rounds` が `MAX_ADVANCE_ROUNDS` に達していれば、文言
/// `workflow tree <tree_id> reconciliation exceeded 4096 advance rounds` の技術的な失敗で失敗する。
fn admit_advance_round(tree_id: &ExecutionTreeId, rounds: usize) -> Result<(), WorkflowError> {
    if rounds == MAX_ADVANCE_ROUNDS {
        return Err(WorkflowError::technical(format!(
            "workflow tree {tree_id} reconciliation exceeded {MAX_ADVANCE_ROUNDS} advance rounds"
        )));
    }
    Ok(())
}

impl ExecutionProgressUsecase {
    /// 実行木の、途切れた続きを進める。
    ///
    /// 起動し直す葉と途切れた前進を domain に問い、前進の事実を追記してから、葉を起動する。
    /// 実行木が無いとき、進まない実行木のときは何もしない。
    pub(crate) async fn continue_execution_tree(&self, tree_id: &str) -> Result<(), WorkflowError> {
        let now = self.clock.now();
        let Some(id) = ExecutionTreeId::parse(tree_id) else {
            return Ok(());
        };
        let activation_gate = self.activation_gate(tree_id).await;
        let activation_guard = activation_gate.lock.lock().await;
        let Some((tree, starts)) = self.reconcile_tree_pass(&id, now).await? else {
            return Ok(());
        };
        let worktree_path = tree.worktree_path.clone();
        drop(activation_guard);
        if !starts.is_empty() {
            self.start_nodes(tree_id, &worktree_path, starts).await?;
        }
        Ok(())
    }

    /// 1 tree の冪等 reconciliation パス:
    /// 導出された状態を見て途切れた前進を実行し、その事実を追記する。
    ///
    /// 既に事実が揃っている行動は導出の差分に現れないため、同じパスを何度
    /// 実行しても新しい行は生まれない（冪等）。
    async fn reconcile_tree_pass(
        &self,
        id: &ExecutionTreeId,
        now: f64,
    ) -> Result<Option<(ExecutionTree, Vec<NodeStart>)>, WorkflowError> {
        let Some((mut tree, mut revision)) = self.trees.find(id).await? else {
            return Ok(None);
        };
        let mut leaves = tree.leaves_to_restart()?;
        let mut new_id = self.new_node_execution_id();
        let mut new_definition_id = self.new_definition_id();
        let mut advance_rounds = 0;
        loop {
            let advances = tree.advances_to_apply(&leaves);
            if advances.is_empty() {
                break;
            }
            admit_advance_round(id, advance_rounds)?;
            advance_rounds += 1;
            for advance in advances {
                let applied = match tree.apply_reconciliation_advance(
                    &advance,
                    &mut new_id,
                    &mut new_definition_id,
                    now,
                )? {
                    ReconciliationStep::PrepareComposite(start) => {
                        leaves.push(NodeStart::PrepareComposite(start));
                        continue;
                    }
                    ReconciliationStep::Applied(applied) => applied,
                };
                revision = self.trees.append(id, revision, &applied.facts).await?;
                if let ExecutionAdvanceDecision::StartNodes(applied_leaves) = applied.decision {
                    leaves.extend(applied_leaves);
                }
            }
        }
        Ok(Some((tree, leaves)))
    }

    /// 実行木のプロセスをすべて止める。
    ///
    /// 起動の途中の Node の起動を取り消し、起動の再試行を取り消し、Command を止めてから、
    /// Session を会話を残して止める。Session を止める失敗は、全部を試してから最初の失敗を返す。
    pub(crate) async fn stop_execution_tree_processes(
        &self,
        execution_id: &str,
    ) -> Result<(), WorkflowError> {
        let gate = self.activation_gate(execution_id).await;
        gate.request_cancel();
        let _guard = gate.lock.lock().await;
        gate.reset_cancel();
        self.cancel_startup_retries(execution_id).await;
        self.shutdown_active_commands_for_execution(execution_id)
            .await;
        let found = match ExecutionTreeId::parse(execution_id) {
            Some(id) => self.trees.find(&id).await?,
            None => None,
        };
        let (tree, _) = found.ok_or_else(|| execution_not_found(execution_id))?;
        let mut result = Ok(());
        for (node_execution_id, session_id) in tree.attached_sessions() {
            let stopped = self.sessions.stop(session_id, node_execution_id).await;
            if let Err(error) = &stopped {
                log::warn!("workflow execution tree '{execution_id}', NodeExecution '{node_execution_id}': failed to stop AgentSession '{session_id}': {error}");
            }
            result = result.and(stopped);
        }
        result
    }

    /// Session の Node の会話を再開する。
    ///
    /// 再開できる attempt でなければ `WorkflowError::InvalidState` で失敗する。
    /// delegate の結果が届いていれば、provider を戻す代わりに結果を渡す。最後に配信する。
    pub(crate) async fn resume_session_process(
        &self,
        execution_id: &str,
        node_execution_id: &NodeExecutionId,
        session_id: &str,
    ) -> Result<(), WorkflowError> {
        let gate = self.activation_gate(execution_id).await;
        let guard = gate.lock.lock().await;
        let execution = self.load_execution(execution_id).await?;
        let presence = crate::usecase::workflow::read_process_presence(
            self.processes.as_ref(),
            &execution,
            execution.node_execution(node_execution_id),
        )?;
        let injection = execution.admit_session_resume(node_execution_id, session_id, presence)?;
        if injection.is_none() {
            run_runtime_activation(&gate, execution_id, "session", async {
                self.sessions.resume(session_id, node_execution_id).await
            })
            .await?;
        }
        drop(guard);
        if let Some(injection) = injection {
            self.inject_delegate(execution_id, &injection, DelegateInjectionOrigin::Resume)
                .await?;
        }
        let current = self.load_execution(execution_id).await?;
        self.broadcast_state(&current.worktree_path);
        Ok(())
    }
}

#[cfg(feature = "test-support")]
impl ExecutionProgressUsecase {
    pub(crate) async fn test_reconcile_tree(
        mut self,
        id: &str,
        now: f64,
        ids: std::sync::Arc<dyn crate::domain::workflow::NodeExecutionIdSource>,
    ) -> Result<Option<(ExecutionTree, Vec<NodeStart>)>, WorkflowError> {
        self.node_execution_ids = ids;
        self.reconcile_tree_pass(&ExecutionTreeId::new(id)?, now)
            .await
    }
}
