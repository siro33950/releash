//! 起動に失敗した Node を、間をおいて起動し直す手順。

use crate::domain::workflow::NodeExecutionId;
use std::sync::atomic::Ordering;

use super::commit::CommitCandidate;
use super::ExecutionProgressUsecase;
use crate::common::retry::{attempts, bounded, AttemptProgress, RetryBackoff};
use crate::domain::workflow::entities::workflow_execution::{
    NodeStart, StartupRetryRestart, TransitionOutcome,
};
use crate::domain::workflow::WorkflowError;
use crate::usecase::failure::Failure;
use crate::usecase::failure::{attempt_expired, next_attempt, WorkFailure, ATTEMPT_LIMIT};
use crate::usecase::retry::Retrying;
use crate::usecase::workflow::node_startup::{FailedNodeStart, FailedStartupRetry};
use crate::usecase::workflow::work_failure_error;

pub(super) struct StartupRetryTask {
    execution_id: String,
    /// この再試行が起動し直す、起動に失敗した NodeExecution。
    origins: Vec<NodeExecutionId>,
    cancel: tokio::sync::watch::Sender<bool>,
    finished: tokio::sync::watch::Receiver<()>,
    handle: tokio::task::JoinHandle<()>,
}

/// 1 本の実行木の起動の再試行。取り消されたら、それ以上起動しない。
struct StartupRetry<'a> {
    usecase: &'a ExecutionProgressUsecase,
    execution_id: &'a str,
    worktree_path: &'a str,
    cancelled: tokio::sync::watch::Receiver<bool>,
}

#[async_trait::async_trait]
trait StartupAttempts: Sync {
    async fn start(&self, starts: Vec<NodeStart>) -> Result<Vec<FailedNodeStart>, WorkflowError>;
    async fn restart(
        &self,
        id: &NodeExecutionId,
        action: AttemptProgress,
    ) -> Result<Option<NodeStart>, WorkflowError>;
    async fn cancelled(&self);
    fn stopped(&self) -> bool;
}

#[async_trait::async_trait]
impl StartupAttempts for StartupRetry<'_> {
    async fn start(&self, starts: Vec<NodeStart>) -> Result<Vec<FailedNodeStart>, WorkflowError> {
        if *self.cancelled.borrow() {
            return Ok(Vec::new());
        }
        self.usecase
            .start_nodes_once(self.execution_id, self.worktree_path, starts)
            .await
    }

    async fn restart(
        &self,
        node_execution_id: &NodeExecutionId,
        action: AttemptProgress,
    ) -> Result<Option<NodeStart>, WorkflowError> {
        if *self.cancelled.borrow() {
            return Ok(None);
        }
        if action == AttemptProgress::Continue {
            let Some(execution) = self
                .usecase
                .load_control_plane_execution(self.execution_id)
                .await?
            else {
                return Ok(None);
            };
            return execution.startup_retry_start(node_execution_id);
        }
        self.usecase
            .restart_node_attempt(self.execution_id, node_execution_id)
            .await
    }

    async fn cancelled(&self) {
        let mut cancelled = self.cancelled.clone();
        if !*cancelled.borrow() {
            let _ = cancelled.changed().await;
        }
    }

    fn stopped(&self) -> bool {
        *self.cancelled.borrow() || crate::common::operation_context::check().is_err()
    }
}

async fn retry_failed_nodes(
    retry: &impl StartupAttempts,
    failed: Vec<FailedNodeStart>,
    retrying: &Retrying,
) -> Result<(), FailedStartupRetry> {
    use futures_util::StreamExt;
    let mut pending = futures_util::stream::FuturesUnordered::new();
    for failure in failed {
        pending.push(retry_node(retry, failure, retrying));
    }
    let mut first_error = None;
    while let Some(result) = pending.next().await {
        match result {
            Ok(failed) => {
                for failure in failed {
                    pending.push(retry_node(retry, failure, retrying));
                }
            }
            Err(error) => {
                if first_error.is_none() || error.node_execution_id.is_none() {
                    first_error = Some(error);
                }
            }
        }
    }
    first_error.map_or(Ok(()), Err)
}

fn retrying_startup(failure: &FailedNodeStart) -> FailedStartupRetry {
    FailedStartupRetry {
        node_execution_id: Some(failure.id.clone()),
        error: work_failure_error(WorkFailure {
            kind: failure.kind,
            message: "起動を再試行します".into(),
        }),
    }
}

async fn retry_node(
    retry: &impl StartupAttempts,
    failure: FailedNodeStart,
    retrying: &Retrying,
) -> Result<Vec<FailedNodeStart>, FailedStartupRetry> {
    if next_attempt(failure.kind).is_none() {
        return Ok(Vec::new());
    }
    let state = tokio::sync::Mutex::new((failure, true));
    let state = &state;
    let work = attempts(
        RetryBackoff::ITEM,
        &retrying.limiter,
        |failure: &FailedStartupRetry| next_attempt(Failure::from(&failure.error)),
        |action| async move {
            let mut state = state.lock().await;
            let (failure, first) = &mut *state;
            if *first {
                *first = false;
                return Err(retrying_startup(failure));
            }
            if retry.stopped() {
                return Ok(Vec::new());
            }
            let attempted = bounded(ATTEMPT_LIMIT, attempt_expired, async {
                Ok::<_, WorkFailure>(match retry.restart(&failure.id, action).await {
                    Ok(Some(start)) => {
                        failure.id = start.node_execution_id().clone();
                        (Box::pin(retry.start(vec![start])).await, None)
                    }
                    Ok(None) => (Ok(Vec::new()), None),
                    Err(error) => (Err(error), Some(failure.id.clone())),
                })
            })
            .await;
            let (result, node_execution_id) = attempted
                .unwrap_or_else(|error| (Err(work_failure_error(error)), Some(failure.id.clone())));
            match result {
                Ok(mut failed) if failed.len() == 1 && next_attempt(failed[0].kind).is_some() => {
                    *failure = failed.remove(0);
                    Err(retrying_startup(failure))
                }
                Ok(failed) => Ok(failed),
                Err(error) => Err(FailedStartupRetry {
                    node_execution_id,
                    error,
                }),
            }
        },
    );
    tokio::select! {
        biased;
        _ = async {
            retry.cancelled().await;
            let _attempt = state.lock().await;
        } => Ok(Vec::new()),
        result = work => result,
    }
}

impl ExecutionProgressUsecase {
    pub(super) fn schedule_startup_retries<'a>(
        &'a self,
        execution_id: &'a str,
        worktree_path: &'a str,
        failed: Vec<FailedNodeStart>,
    ) -> futures_util::future::BoxFuture<'a, ()> {
        Box::pin(async move {
            if failed.is_empty() {
                return;
            }
            let admission = self.command_admission().await;
            if !admission.admits().await {
                return;
            }
            let mut tasks = self.startup_retries.lock().await;
            let task_id = self.next_startup_retry.fetch_add(1, Ordering::Relaxed);
            let (cancel, cancelled) = tokio::sync::watch::channel(false);
            let usecase = self.clone();
            let execution_id = execution_id.to_string();
            let worktree_path = worktree_path.to_string();
            let owner = execution_id.clone();
            let origins = failed.iter().map(|failure| failure.id.clone()).collect();
            let (running, finished) = tokio::sync::watch::channel(());
            let handle = tokio::spawn(async move {
                let _running = running;
                let retry = StartupRetry {
                    usecase: &usecase,
                    execution_id: &execution_id,
                    worktree_path: &worktree_path,
                    cancelled,
                };
                if let Err(failure) = retry_failed_nodes(&retry, failed, &usecase.retrying).await {
                    let error = &failure.error;
                    log::warn!("workflow {execution_id}: startup retries failed: {error}");
                    let settled = match failure.node_execution_id {
                        Some(node_execution_id) => {
                            usecase
                                .settle_runtime_failure_for_node(
                                    &execution_id,
                                    &node_execution_id,
                                    error,
                                )
                                .await
                        }
                        None => usecase.settle_runtime_failure(&execution_id, error).await,
                    };
                    if let Err(settle_error) = settled {
                        log::warn!("workflow {execution_id}: startup failure settlement failed: {settle_error}");
                    }
                }
                usecase.startup_retries.lock().await.remove(&task_id);
            });
            tasks.insert(
                task_id,
                StartupRetryTask {
                    execution_id: owner,
                    origins,
                    cancel,
                    finished,
                    handle,
                },
            );
        })
    }

    #[cfg(feature = "test-support")]
    pub async fn test_restart_attempt(
        &self,
        tree: &str,
        node: &NodeExecutionId,
    ) -> Result<Option<NodeStart>, WorkflowError> {
        self.restart_node_attempt(tree, node).await
    }

    #[cfg(feature = "test-support")]
    pub async fn test_restart_for_startup_retry(
        &self,
        execution_id: &str,
        worktree_path: &str,
        id: &NodeExecutionId,
        action: AttemptProgress,
    ) -> Result<Option<NodeStart>, WorkflowError> {
        let (_sender, cancelled) = tokio::sync::watch::channel(false);
        StartupRetry {
            usecase: self,
            execution_id,
            worktree_path,
            cancelled,
        }
        .restart(id, action)
        .await
    }

    #[cfg(feature = "test-support")]
    pub async fn test_schedule_startup_retries(
        &self,
        execution_id: &str,
        worktree_path: &str,
        failed: Vec<FailedNodeStart>,
    ) {
        self.schedule_startup_retries(execution_id, worktree_path, failed)
            .await;
    }

    #[cfg(feature = "test-support")]
    pub async fn test_wait_startup_retries(&self) {
        self.wait_startup_retries_where(|_| true).await;
    }

    /// 実行木 `execution_id` の NodeExecution `origin` の起動に失敗して始まった再試行が走っていれば、
    /// 終わるまで待つ。再試行は、1 回の起動（`start_nodes`）で失敗した NodeExecution をまとめて起動し直し、
    /// 最後に残った失敗を 1 度だけ記録する。待つのは、`origin` を含む再試行の全体である。同じ起動で
    /// 失敗した、ほかの NodeExecution の起動し直しも、終わるまで待つ。ほかの起動で始まった再試行は待たない。
    /// `origin` の起動（`start_nodes`）が戻った後で呼ぶ。再試行は、起動が戻る前に登録される。
    pub(crate) async fn wait_startup_retries(&self, execution_id: &str, origin: &NodeExecutionId) {
        self.wait_startup_retries_where(|task| {
            task.execution_id == execution_id && task.origins.contains(origin)
        })
        .await;
    }

    /// `awaited` が選ぶ再試行が走っていれば、どれも終わるまで待つ。
    async fn wait_startup_retries_where(&self, awaited: impl Fn(&StartupRetryTask) -> bool) {
        loop {
            let completion = self
                .startup_retries
                .lock()
                .await
                .values()
                .find(|task| awaited(task) && task.finished.has_changed().is_ok())
                .map(|task| task.finished.clone());
            let Some(mut completion) = completion else {
                break;
            };
            let _ = completion.changed().await;
        }
    }

    pub(super) async fn cancel_startup_retries(&self, execution_id: &str) {
        for task in self.startup_retries.lock().await.values() {
            if task.execution_id == execution_id {
                task.cancel.send_replace(true);
            }
        }
    }

    pub(super) async fn shutdown_startup_retries(&self) {
        for task in self.startup_retries.lock().await.values() {
            task.cancel.send_replace(true);
        }
        self.wait_startup_retries_where(|_| true).await;
        let tasks = std::mem::take(&mut *self.startup_retries.lock().await);
        for (_, task) in tasks {
            if let Err(error) = task.handle.await {
                log::warn!(
                    "workflow {}: startup task failed during shutdown: {error}",
                    task.execution_id
                );
            }
        }
    }

    async fn restart_node_attempt(
        &self,
        execution_id: &str,
        node_execution_id: &NodeExecutionId,
    ) -> Result<Option<NodeStart>, WorkflowError> {
        let gate = self.activation_gate(execution_id).await;
        let _guard = gate.lock.lock().await;
        crate::usecase::workflow::command::retry_control_plane_operation(
            &self.retrying,
            node_execution_id.as_str(),
            || async {
                let Some((before, revision)) = self.load_execution_revision(execution_id).await?
                else {
                    return Ok(None);
                };
                let presence = crate::usecase::workflow::read_process_presence(
                    self.processes.as_ref(),
                    &before,
                    before.startup_retry_process_target(node_execution_id),
                )?;
                let mut candidate = before.clone();
                let restarted = match candidate.restart_for_startup_retry(
                    node_execution_id,
                    presence,
                    &mut self.new_node_execution_id(),
                    self.clock.now(),
                )? {
                    StartupRetryRestart::NotRestarted => return Ok(None),
                    StartupRetryRestart::PrepareComposite(composite) => {
                        return Ok(Some(NodeStart::PrepareComposite(composite)));
                    }
                    StartupRetryRestart::Restarted(restarted) => restarted,
                };
                let worktree_path = self
                    .commit_candidate(CommitCandidate {
                        execution_id,
                        revision,
                        snapshot_before: &before,
                        candidate: &candidate,
                        transition_outcome: TransitionOutcome::Applied,
                        facts: &restarted.facts,
                    })
                    .await?;
                self.broadcast_state(&worktree_path);
                Ok(Some(NodeStart::Leaf(restarted.leaf)))
            },
        )
        .await
    }
}

#[cfg(test)]
#[path = "startup_retry_test.rs"]
mod startup_retry_tests;
