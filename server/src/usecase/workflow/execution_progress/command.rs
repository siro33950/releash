//! Command の Node の process を起動し、終わりを受けて結果を記録し、止める手順。

use crate::domain::workflow::NodeExecutionId;
use std::sync::Arc;

use super::commit::CommitCandidate;
use super::{ActiveCommandShutdownIntent, ExecutionProgressUsecase};
use crate::domain::workflow::entities::workflow_execution::{ExecutionTree, TransitionOutcome};
use crate::domain::workflow::services::command_output::command_artifact;
use crate::domain::workflow::services::secret_masker as workflow_secret_masker;
use crate::domain::workflow::{
    CommandExit, CommandExitHandling, CommandLaunch, CommandOutput, CommandProcessService,
    ExecutionTreeRevision, WorkflowError,
};

/// 起動する Command の attempt。結果を記録するときに、今の attempt かを確かめるのに使う。
#[derive(Clone)]
pub(super) struct CommandAttempt {
    pub(super) execution_id: String,
    pub(super) node_execution_id: NodeExecutionId,
    pub(super) node_name: String,
    pub(super) attempt: u32,
    pub(super) worktree_path: String,
    pub(super) contract: Option<String>,
}

/// 開始を記録するまでの Command。終わりを待つ task に渡さずに手放すと、Command をすぐに止める。
struct UnrecordedCommand {
    commands: Arc<dyn CommandProcessService>,
    node_execution_id: Option<NodeExecutionId>,
}

impl UnrecordedCommand {
    fn release(mut self) {
        self.node_execution_id = None;
    }
}

impl Drop for UnrecordedCommand {
    fn drop(&mut self) {
        if let Some(node_execution_id) = &self.node_execution_id {
            self.commands.abort(node_execution_id);
        }
    }
}

fn command_attempt_is_current(execution: &ExecutionTree, attempt: &CommandAttempt) -> bool {
    match execution.validate_command_attempt(
        &attempt.node_execution_id,
        &attempt.node_name,
        attempt.attempt,
    ) {
        Ok(()) => true,
        Err(reason) => {
            log::warn!(
                "workflow {}: command {} was not applied: {reason}",
                attempt.execution_id,
                attempt.node_execution_id
            );
            false
        }
    }
}

impl ExecutionProgressUsecase {
    async fn load_current_command(
        &self,
        attempt: &CommandAttempt,
    ) -> Result<Option<(ExecutionTree, ExecutionTreeRevision)>, WorkflowError> {
        let execution = self
            .load_execution_revision(&attempt.execution_id)
            .await
            .inspect_err(|error| {
                log::warn!(
                    "workflow {}: command {} was not applied: {error}",
                    attempt.execution_id,
                    attempt.node_execution_id
                )
            })?;
        match execution {
            Some((execution, revision)) if command_attempt_is_current(&execution, attempt) => {
                Ok(Some((execution, revision)))
            }
            Some(_) => Ok(None),
            None => {
                log::warn!(
                    "workflow {}: command {} was not applied: execution tree was not found",
                    attempt.execution_id,
                    attempt.node_execution_id
                );
                Ok(None)
            }
        }
    }

    async fn command_execution_still_current(&self, attempt: &CommandAttempt) -> bool {
        self.load_current_command(attempt)
            .await
            .is_ok_and(|execution| execution.is_some())
    }

    pub(super) fn spawn_command_execution(
        &self,
        attempt: CommandAttempt,
        launch: CommandLaunch,
    ) -> futures_util::future::BoxFuture<'_, Result<(), WorkflowError>> {
        Box::pin(async move {
            let command_admission = self.command_admission().await;
            if !command_admission.admits().await {
                log::warn!(
                    "workflow {}: command {} start was not applied: application is shutting down",
                    attempt.execution_id,
                    attempt.node_execution_id
                );
                return Ok(());
            }
            let display_command = workflow_secret_masker::mask_sensitive_text(
                &launch.command,
                &self.secrets.secret_values(),
            );
            // Keep the execution lock from the final current-node check through process registration.
            // A concurrent stop therefore has only two observable orders: it wins first and no process
            // is spawned, or the process is registered first and stop can always find and kill it.
            let spawn_result = {
                let commit_lock = self.commit_lock(&attempt.execution_id).await;
                let _commit_guard = commit_lock.lock().await;
                let Some((execution, _)) = self.load_current_command(&attempt).await? else {
                    return Ok(());
                };
                let presence = crate::usecase::workflow::read_process_presence(
                    self.processes.as_ref(),
                    &execution,
                    execution.node_execution(&attempt.node_execution_id),
                )?;
                if !execution.admits_command_start(&attempt.node_execution_id, presence) {
                    log::warn!(
                        "workflow {}: command {} start was not applied: node was already started",
                        attempt.execution_id,
                        attempt.node_execution_id
                    );
                    return Ok(());
                }
                if !command_admission.admits().await {
                    return Ok(());
                }
                let spawn_result = self.commands.start(&launch).map(|spawned| {
                    (
                        spawned,
                        UnrecordedCommand {
                            commands: Arc::clone(&self.commands),
                            node_execution_id: Some(attempt.node_execution_id.clone()),
                        },
                    )
                });
                if spawn_result.is_ok() {
                    self.active_command_executions.lock().await.insert(
                        attempt.node_execution_id.clone(),
                        attempt.execution_id.clone(),
                    );
                }
                spawn_result
            };
            drop(launch);

            // The caller converts runtime activation failures into a crash checkpoint after
            // releasing any activation lock. Interrupting here would recurse into that lock
            // for fanout command children.
            let (spawned, unrecorded) = spawn_result?;
            match self
                .commit_command_spawned(&attempt, display_command, spawned.shell)
                .await
            {
                Ok(true) => {}
                Ok(false) => {
                    self.commands.abort(&attempt.node_execution_id);
                    unrecorded.release();
                    self.active_command_executions
                        .lock()
                        .await
                        .remove(&attempt.node_execution_id);
                    return Ok(());
                }
                Err(error) => {
                    self.commands.abort(&attempt.node_execution_id);
                    unrecorded.release();
                    self.active_command_executions
                        .lock()
                        .await
                        .remove(&attempt.node_execution_id);
                    return Err(error);
                }
            }
            let usecase = self.clone();
            let node_execution_id = attempt.node_execution_id.clone();
            let still_current = self.command_execution_still_current(&attempt).await;
            let observer_node_execution_id = node_execution_id.clone();
            let mut observers = self.command_completion_observers.lock().await;
            let observer = tokio::spawn(async move {
                let exit = usecase.commands.wait_exit(&attempt.node_execution_id).await;
                usecase.finish_command_execution(attempt, exit).await;
                usecase
                    .command_completion_observers
                    .lock()
                    .await
                    .remove(&observer_node_execution_id);
            });
            unrecorded.release();
            observers.insert(node_execution_id.clone(), observer);
            drop(observers);
            drop(command_admission);
            if !still_current {
                self.shutdown_active_command_execution(&node_execution_id)
                    .await;
            }
            Ok(())
        })
    }

    async fn commit_command_spawned(
        &self,
        attempt: &CommandAttempt,
        display_command: String,
        shell: String,
    ) -> Result<bool, WorkflowError> {
        let timestamp = self.clock.now();

        let result = crate::usecase::workflow::command::retry_control_plane_operation(
            &self.retrying,
            attempt.node_execution_id.as_str(),
            || async {
                let Some((before, revision)) = self.load_current_command(attempt).await? else {
                    return Ok(None);
                };
                let mut candidate = before.clone();
                let fact = candidate.record_node_display_command(
                    &attempt.node_execution_id,
                    display_command.clone(),
                    Some(shell.clone()),
                    Some(attempt.worktree_path.clone()),
                    timestamp,
                )?;
                self.commit_candidate(CommitCandidate {
                    execution_id: &attempt.execution_id,
                    revision,
                    snapshot_before: &before,
                    candidate: &candidate,
                    transition_outcome: TransitionOutcome::Applied,
                    facts: &[fact],
                })
                .await
                .map(Some)
            },
        )
        .await;
        let worktree_path = match result {
            Ok(Some(worktree_path)) => worktree_path,
            Ok(None) => return Ok(false),
            Err(error) if error.is_version_conflict() => {
                log::warn!(
                    "workflow {}: command {} start was not applied: {error}",
                    attempt.execution_id,
                    attempt.node_execution_id
                );
                return Ok(false);
            }
            Err(error) => return Err(error),
        };
        self.broadcast_state(&worktree_path);
        Ok(true)
    }

    async fn finish_command_execution(&self, attempt: CommandAttempt, exit: CommandExit) {
        self.active_command_executions
            .lock()
            .await
            .remove(&attempt.node_execution_id);

        match exit.handling() {
            CommandExitHandling::RecordOutput(output) => {
                let failure_attempt = attempt.clone();
                if let Err(error) = self.commit_command_output(attempt, output).await {
                    if error.is_version_conflict() {
                        log::warn!(
                            "workflow {}: command {} result was not applied: {error}",
                            failure_attempt.execution_id,
                            failure_attempt.node_execution_id
                        );
                        return;
                    }
                    let reason = CommandExitHandling::output_record_failure_reason(&error);
                    log::warn!("{reason}");
                    if let Err(settle_error) = self
                        .fail_current_command_node(&failure_attempt, reason.clone())
                        .await
                    {
                        log::error!(
                            "workflow {}: command completion failed and NodeFailed settlement also failed: {settle_error}",
                            failure_attempt.execution_id
                        );
                    }
                }
            }
            CommandExitHandling::RecordNothing => {
                let intent = self
                    .command_shutdown_intents
                    .lock()
                    .await
                    .remove(&attempt.node_execution_id);
                if matches!(intent, Some(ActiveCommandShutdownIntent::GracefulShutdown)) {
                    log::debug!(
                        "workflow {}: command {} cancellation was not applied: graceful shutdown",
                        attempt.execution_id,
                        attempt.node_execution_id
                    );
                } else {
                    log::warn!("workflow {}: command {} cancellation was not applied: process was cancelled", attempt.execution_id, attempt.node_execution_id);
                }
            }
            CommandExitHandling::Fail { reason } => {
                if let Err(settle_error) = self
                    .fail_current_command_node(&attempt, reason.clone())
                    .await
                {
                    log::error!(
                        "workflow {}: command runtime failed and NodeFailed settlement also failed: {settle_error}",
                        attempt.execution_id
                    );
                }
                log::warn!("{reason}");
            }
        }
    }

    async fn commit_command_output(
        &self,
        attempt: CommandAttempt,
        output: CommandOutput,
    ) -> Result<(), WorkflowError> {
        let command_admission = self.command_admission().await;
        if !command_admission.admits().await {
            log::warn!(
                "workflow {}: command {} result was not applied: application is shutting down",
                attempt.execution_id,
                attempt.node_execution_id
            );
            return Ok(());
        }
        let secrets = self.secrets.secret_values();
        let timestamp = self.clock.now();

        let committed = crate::usecase::workflow::command::retry_control_plane_operation(
            &self.retrying,
            attempt.node_execution_id.as_str(),
            || async {
                let Some((mut exec, revision)) = self.load_current_command(&attempt).await? else {
                    return Ok::<_, WorkflowError>(None);
                };
                if !command_admission.admits().await {
                    return Ok(None);
                }
                let artifact = command_artifact(
                    exec.workflow_definition()?.schemas(),
                    attempt.contract.as_deref(),
                    &output,
                    &secrets,
                );
                let snapshot_before = exec.clone();
                let applied = exec.apply_command_output(
                    &attempt.node_execution_id,
                    artifact.result_summary,
                    artifact.value,
                    artifact.contract,
                    &mut self.new_node_execution_id(),
                    &mut self.new_definition_id(),
                    timestamp,
                )?;
                let required_facts = applied.facts;
                let outcome = applied.advance;
                let execution_id = exec.id.clone();
                let worktree_path = exec.worktree_path.clone();

                let Some(_) = self
                    .commit_admitted(
                        &command_admission,
                        CommitCandidate {
                            execution_id: &attempt.execution_id,
                            revision,
                            snapshot_before: &snapshot_before,
                            candidate: &exec,
                            transition_outcome: TransitionOutcome::Applied,
                            facts: &required_facts,
                        },
                    )
                    .await?
                else {
                    return Ok(None);
                };
                Ok(Some((outcome, execution_id, worktree_path)))
            },
        )
        .await?;
        let Some((outcome, execution_id, worktree_path)) = committed else {
            return Ok(());
        };
        drop(command_admission);
        self.broadcast_state(&worktree_path);
        if let Some(outcome) = outcome {
            Box::pin(self.dispatch_node_outcome_side_effects(
                &worktree_path,
                &execution_id,
                outcome,
            ))
            .await?;
        }
        Ok(())
    }

    async fn fail_current_command_node(
        &self,
        attempt: &CommandAttempt,
        reason: String,
    ) -> Result<(), WorkflowError> {
        let command_admission = self.command_admission().await;
        if !command_admission.admits().await {
            log::warn!(
                "workflow {}: command {} failure was not applied: application is shutting down",
                attempt.execution_id,
                attempt.node_execution_id
            );
            return Ok(());
        }
        let timestamp = self.clock.now();
        let worktree_path = crate::usecase::workflow::command::retry_control_plane_operation(
            &self.retrying,
            attempt.node_execution_id.as_str(),
            || async {
                let Some((before, revision)) = self.load_current_command(attempt).await? else {
                    return Ok(None);
                };
                if !command_admission.admits().await {
                    return Ok(None);
                }
                let facts = [before.command_runtime_failure_fact(
                    &attempt.node_execution_id,
                    reason.clone(),
                    timestamp,
                )?];
                self.commit_admitted(
                    &command_admission,
                    CommitCandidate {
                        execution_id: &attempt.execution_id,
                        revision,
                        snapshot_before: &before,
                        candidate: &before,
                        transition_outcome: TransitionOutcome::AlreadyApplied,
                        facts: &facts,
                    },
                )
                .await
            },
        )
        .await
        .inspect_err(|error| {
            log::warn!(
                "workflow {}: command {} failure was not applied: {error}",
                attempt.execution_id,
                attempt.node_execution_id
            );
        })?;
        let Some(worktree_path) = worktree_path else {
            return Ok(());
        };
        drop(command_admission);
        self.finish_control_plane_commit(&worktree_path, &attempt.execution_id, None)
            .await?;
        Ok(())
    }

    async fn shutdown_active_command_execution(&self, node_execution_id: &NodeExecutionId) {
        self.commands.stop(node_execution_id);
        let observer = self
            .command_completion_observers
            .lock()
            .await
            .remove(node_execution_id);
        if let Some(observer) = observer {
            if let Err(error) = observer.await {
                log::warn!(
                    "node execution {node_execution_id}: command completion observer failed: {error}"
                );
            }
        }
        self.command_shutdown_intents
            .lock()
            .await
            .remove(node_execution_id);
        self.active_command_executions
            .lock()
            .await
            .remove(node_execution_id);
    }

    pub(super) async fn shutdown_active_commands_for_execution(&self, execution_id: &str) -> bool {
        let node_execution_ids = self
            .active_command_executions
            .lock()
            .await
            .iter()
            .filter_map(|(node_execution_id, owner_execution_id)| {
                (owner_execution_id == execution_id).then_some(node_execution_id.clone())
            })
            .collect::<Vec<_>>();
        let observed_owned_command = !node_execution_ids.is_empty();
        for node_execution_id in node_execution_ids {
            self.shutdown_active_command_execution(&node_execution_id)
                .await;
        }
        observed_owned_command
    }

    /// サーバの終了処理で、新しい Command の受け付けを止め、起動の再試行と動いている Command を止める。
    ///
    /// 受け付け中の Command の起動と結果の記録が終わるまで待ってから止める。
    /// 止めた Command の終わりは、終了処理による取り消しとして扱い、Node の失敗として記録しない。
    pub(crate) async fn shutdown_active_commands(&self) {
        drop(self.command_admission.write().await);
        self.shutdown_startup_retries().await;
        let node_execution_ids = self
            .active_command_executions
            .lock()
            .await
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        if node_execution_ids.is_empty() {
            return;
        }
        {
            let mut intents = self.command_shutdown_intents.lock().await;
            for node_execution_id in &node_execution_ids {
                intents.insert(
                    node_execution_id.clone(),
                    ActiveCommandShutdownIntent::GracefulShutdown,
                );
            }
        }
        for node_execution_id in &node_execution_ids {
            self.commands.stop(node_execution_id);
        }
        let observers = {
            let mut observers = self.command_completion_observers.lock().await;
            node_execution_ids
                .iter()
                .filter_map(|node_execution_id| observers.remove(node_execution_id))
                .collect::<Vec<_>>()
        };
        for observer in observers {
            if let Err(error) = observer.await {
                log::warn!("workflow command completion observer failed during shutdown: {error}");
            }
        }
        {
            let mut intents = self.command_shutdown_intents.lock().await;
            for node_execution_id in &node_execution_ids {
                intents.remove(node_execution_id);
            }
        }
        let mut executions = self.active_command_executions.lock().await;
        for node_execution_id in &node_execution_ids {
            executions.remove(node_execution_id);
        }
    }
}

#[cfg(test)]
#[path = "command_test.rs"]
mod command_tests;

#[cfg(feature = "test-support")]
#[path = "command_test_support.rs"]
pub(super) mod test_support;
