//! 前進が返した Node を準備して起動する手順。

use crate::domain::workflow::NodeExecutionId;
use std::collections::VecDeque;

use super::activation::run_runtime_activation;
use super::command::CommandAttempt;
use super::commit::RequiredEventCommit;
use super::delegate::DelegateInjectionOrigin;
use super::{execution_not_found, ExecutionProgressUsecase};
use crate::domain::workflow::entities::workflow_execution::{
    DelegateInjection, ExecutionAdvanceDecision, LeafLaunch, LeafStart, NodePreparation, NodeStart,
    NodeWorktreePreparation,
};
use crate::domain::workflow::{CommandLaunch, ExecutionTreeId, NodeSessionLaunch, WorkflowError};
use crate::usecase::workflow::facet::load_workflow_facet_contents;
use crate::usecase::workflow::node_startup::FailedNodeStart;

#[derive(Default)]
struct PreparedNodes {
    leaves: Vec<LeafStart>,
    failed: Vec<FailedNodeStart>,
    injections: Vec<DelegateInjection>,
}

type CommandStart = Result<(CommandAttempt, CommandLaunch), (NodeExecutionId, WorkflowError)>;

impl ExecutionProgressUsecase {
    /// advance が返した Node を準備して起動する。Session はまとめて prepare →
    /// SessionAttached を一括 commit → activate、Command は spawn する。
    /// 起動に失敗した Node のうち、やり直せるものは起動の再試行に回す。
    pub(super) async fn start_nodes(
        &self,
        execution_id: &str,
        worktree_path: &str,
        starts: Vec<NodeStart>,
    ) -> Result<(), WorkflowError> {
        let failed = self
            .start_nodes_once(execution_id, worktree_path, starts)
            .await?;
        self.schedule_startup_retries(execution_id, worktree_path, failed)
            .await;
        Ok(())
    }

    pub(super) async fn start_nodes_once(
        &self,
        execution_id: &str,
        worktree_path: &str,
        starts: Vec<NodeStart>,
    ) -> Result<Vec<FailedNodeStart>, WorkflowError> {
        if starts.is_empty() {
            return Ok(Vec::new());
        }
        let (preparations, mut injections) = NodeStart::partition(starts);
        let prepared = self
            .prepare_isolated_starts(execution_id, worktree_path, preparations)
            .await?;
        let mut failed = prepared.failed;
        injections.extend(prepared.injections);
        for injection in injections {
            self.inject_delegate(execution_id, &injection, DelegateInjectionOrigin::Automatic)
                .await?;
        }
        let leaves = prepared.leaves;
        if leaves.is_empty() {
            return Ok(failed);
        }
        let execution_id = execution_id.to_string();
        let activation_gate = self.activation_gate(&execution_id).await;
        let activation_guard = activation_gate.lock.lock().await;
        let tree = ExecutionTreeId::parse(&execution_id)
            .ok_or_else(|| execution_not_found(&execution_id))?;
        let execution = self.load_execution(&execution_id).await?;
        let facet_contents =
            load_workflow_facet_contents(execution.workflow_definition()?, self.facets.as_ref())?;

        let mut command_starts: Vec<CommandStart> = Vec::new();
        let mut session_plans = Vec::new();
        for leaf in leaves {
            let launch = execution.leaf_launch(&leaf, &facet_contents)?;
            match launch {
                None => continue,
                Some(LeafLaunch::Command {
                    worktree_path: execution_worktree_path,
                    command,
                    definition_env,
                    attempt,
                    contract,
                }) => command_starts.push(Ok((
                    CommandAttempt {
                        execution_id: execution_id.clone(),
                        node_execution_id: leaf.node_execution_id.clone(),
                        node_name: leaf.node_name.clone(),
                        attempt,
                        worktree_path: execution_worktree_path.clone(),
                        contract,
                    },
                    CommandLaunch {
                        execution_tree_id: tree.clone(),
                        node_execution_id: leaf.node_execution_id.clone(),
                        worktree_path: execution_worktree_path,
                        command,
                        definition_env,
                        session_id: None,
                    },
                ))),
                Some(LeafLaunch::FailNode(error)) => {
                    command_starts.push(Err((leaf.node_execution_id.clone(), error)))
                }
                Some(LeafLaunch::Session {
                    spec,
                    worktree_path: execution_worktree_path,
                    initial_instruction,
                }) => session_plans.push(NodeSessionLaunch::new(
                    &spec,
                    worktree_path,
                    &execution_worktree_path,
                    &tree,
                    &leaf.node_execution_id,
                    initial_instruction,
                )),
            }
        }

        // Session を先に全 prepare し、SessionAttached を一括 commit してから activate する。
        let mut session_setups: Vec<(NodeExecutionId, String)> =
            Vec::with_capacity(session_plans.len());
        let mut session_failures = Vec::new();
        for launch in session_plans {
            match self.sessions.prepare(&launch).await {
                Ok(session_id) => session_setups.push((launch.node_execution_id, session_id)),
                Err(launch_error) => {
                    session_failures.push((launch.node_execution_id, launch_error))
                }
            }
        }
        if !session_setups.is_empty() {
            let timestamp = self.clock.now();
            let commit_result: Result<String, WorkflowError> =
                crate::usecase::workflow::command::retry_control_plane_operation(
                    &self.retrying,
                    &execution_id,
                    || async {
                        let (snapshot_before, revision) =
                            self.load_execution_at(&execution_id).await?;
                        let mut candidate = snapshot_before.clone();
                        let mut facts = Vec::new();
                        for (node_execution_id, session_id) in &session_setups {
                            facts.push(candidate.attach_prepared_session(
                                node_execution_id,
                                session_id.clone(),
                                timestamp,
                            )?);
                        }
                        self.commit_required_events(RequiredEventCommit {
                            execution_id: &execution_id,
                            revision,
                            snapshot_before: &snapshot_before,
                            candidate: &candidate,
                            required_facts: &facts,
                            append_error_context: "session attachment event append failed",
                        })
                        .await
                    },
                )
                .await;
            if let Err(error) = commit_result {
                if let Some(rollback_error) = self.rollback_prepared_sessions(&session_setups).await
                {
                    log::warn!(
                        "workflow {execution_id}: prepared Sessions were not rolled back after {error}: {rollback_error}"
                    );
                }
                return Err(error);
            }
            self.broadcast_state(worktree_path);
        }
        let mut activated_sessions = Vec::with_capacity(session_setups.len());
        for (node_execution_id, session_id) in &session_setups {
            match run_runtime_activation(&activation_gate, &execution_id, "session", async {
                self.sessions.activate(session_id, node_execution_id).await
            })
            .await
            {
                Ok(()) => activated_sessions.push(node_execution_id.clone()),
                Err(error) => {
                    log::warn!(
                        "workflow {execution_id}: NodeExecution '{node_execution_id}' failed to activate: {error}"
                    );
                    session_failures.push((node_execution_id.clone(), error));
                }
            }
        }
        drop(activation_guard);
        drop(activation_gate);
        for node_execution_id in activated_sessions {
            let injection = self
                .load_control_plane_execution(&execution_id)
                .await?
                .and_then(|execution| execution.pending_delegate_injection(&node_execution_id));
            if let Some(injection) = injection {
                self.inject_delegate(
                    &execution_id,
                    &injection,
                    DelegateInjectionOrigin::Automatic,
                )
                .await?;
            }
        }
        for (node_execution_id, error) in session_failures {
            self.record_node_start_failure(&execution_id, &node_execution_id, &error, &mut failed)
                .await?;
        }
        for start in command_starts {
            let (node_execution_id, result) = match start {
                Ok((attempt, launch)) => {
                    let node_execution_id = attempt.node_execution_id.clone();
                    let result = self.spawn_command_execution(attempt, launch).await;
                    (node_execution_id, result)
                }
                Err((node_execution_id, error)) => (node_execution_id, Err(error)),
            };
            if let Err(error) = result {
                self.record_node_start_failure(
                    &execution_id,
                    &node_execution_id,
                    &error,
                    &mut failed,
                )
                .await?;
                log::warn!(
                    "workflow {execution_id}: Command NodeExecution '{node_execution_id}' failed to activate: {error}"
                );
            }
        }
        Ok(failed)
    }

    pub(super) async fn record_node_start_failure(
        &self,
        execution_id: &str,
        node_execution_id: &NodeExecutionId,
        error: &WorkflowError,
        failed: &mut Vec<FailedNodeStart>,
    ) -> Result<(), WorkflowError> {
        let kind = crate::usecase::failure::Failure::from(error);
        if crate::usecase::failure::next_attempt(kind).is_some() {
            failed.push(FailedNodeStart {
                id: node_execution_id.clone(),
                kind,
            });
        }
        if !error.is_version_conflict() {
            Box::pin(self.settle_runtime_failure_for_node(execution_id, node_execution_id, error))
                .await?;
        }
        Ok(())
    }

    async fn rollback_prepared_sessions(
        &self,
        session_setups: &[(NodeExecutionId, String)],
    ) -> Option<WorkflowError> {
        let mut rollback_failure = None;
        for (node_execution_id, session_id) in session_setups {
            if let Err(error) = self.sessions.rollback(session_id, node_execution_id).await {
                rollback_failure.get_or_insert(error);
            }
        }
        rollback_failure
    }

    async fn prepare_isolated_starts(
        &self,
        execution_id: &str,
        worktree_path: &str,
        starts: Vec<NodePreparation>,
    ) -> Result<PreparedNodes, WorkflowError> {
        let gate = self.activation_gate(execution_id).await;
        let guard = gate.lock.lock().await;
        let mut pending = VecDeque::from(starts);
        let mut prepared = PreparedNodes::default();
        let mut failures = Vec::new();
        let mut committed = None;
        while let Some(start) = pending.pop_front() {
            let preparation = self
                .load_execution(execution_id)
                .await?
                .worktree_preparation(start.node_execution_id())?;
            match preparation {
                NodeWorktreePreparation::Skip => continue,
                NodeWorktreePreparation::Inherited => {}
                NodeWorktreePreparation::Isolated {
                    worktree,
                    parent_worktree_path,
                } => {
                    if let Err(error) = self
                        .isolated_worktrees
                        .ensure_created(&parent_worktree_path, &worktree)
                        .await
                    {
                        failures.push((start.node_execution_id().clone(), error));
                        continue;
                    }
                }
            }
            let composite = match start {
                NodePreparation::Leaf(leaf) => {
                    prepared.leaves.push(leaf);
                    continue;
                }
                NodePreparation::Composite(composite) => composite,
            };
            let (worktree_path, decision) = match self
                .commit_prepared_composite(execution_id, &composite.node_execution_id)
                .await
            {
                Ok(Some(committed)) => committed,
                Ok(None) => continue,
                Err(error) => {
                    failures.push((composite.node_execution_id, error));
                    continue;
                }
            };
            if let ExecutionAdvanceDecision::StartNodes(children) = decision {
                let (children, injections) = NodeStart::partition(children);
                pending.extend(children);
                prepared.injections.extend(injections);
            }
            committed = Some(worktree_path);
        }
        drop(guard);
        drop(gate);
        if committed.is_some() {
            self.broadcast_state(worktree_path);
        }
        for (node_execution_id, error) in failures {
            self.record_node_start_failure(
                execution_id,
                &node_execution_id,
                &error,
                &mut prepared.failed,
            )
            .await?;
        }
        Ok(prepared)
    }

    async fn commit_prepared_composite(
        &self,
        execution_id: &str,
        node_execution_id: &NodeExecutionId,
    ) -> Result<Option<(String, ExecutionAdvanceDecision)>, WorkflowError> {
        crate::usecase::workflow::command::retry_control_plane_operation(
            &self.retrying,
            node_execution_id.as_str(),
            || async {
                let (before, revision) = self.load_execution_at(execution_id).await?;
                let mut candidate = before.clone();
                let Some(applied) = candidate.start_prepared_composite_if_preparable(
                    node_execution_id,
                    &mut self.new_node_execution_id(),
                    &mut self.new_definition_id(),
                    self.clock.now(),
                )?
                else {
                    return Ok(None);
                };
                let worktree_path = self
                    .commit_required_events(RequiredEventCommit {
                        execution_id,
                        revision,
                        snapshot_before: &before,
                        candidate: &candidate,
                        required_facts: &applied.facts,
                        append_error_context: "isolated composite child start append failed",
                    })
                    .await?;
                Ok(Some((worktree_path, applied.decision)))
            },
        )
        .await
    }
}

#[cfg(feature = "test-support")]
impl ExecutionProgressUsecase {
    pub async fn test_prepare_isolated_starts(
        &self,
        id: &str,
        path: &str,
        starts: Vec<NodePreparation>,
    ) -> Result<usize, WorkflowError> {
        Ok(self
            .prepare_isolated_starts(id, path, starts)
            .await?
            .leaves
            .len())
    }

    pub async fn test_commit_prepared_composite(
        &self,
        id: &str,
        node: &NodeExecutionId,
    ) -> Result<Option<(String, ExecutionAdvanceDecision)>, WorkflowError> {
        self.commit_prepared_composite(id, node).await
    }
}
