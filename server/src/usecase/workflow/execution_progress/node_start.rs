//! 前進が返した Node を準備して起動する手順。

use crate::domain::workflow::NodeExecutionId;
use std::collections::VecDeque;

use super::activation::run_runtime_activation;
use super::command::CommandAttempt;
use super::commit::RequiredEventCommit;
use super::{execution_not_found, ExecutionProgressUsecase};
use crate::domain::agent_session::ConversationContinuity;
use crate::domain::workflow::entities::workflow_execution::{
    AbsentInheritedSession, ExecutionAdvanceDecision, ExecutionTree, InheritedSessionCandidate,
    InheritedSessionLaunch, InheritedSessionStart, LeafLaunch, LeafStart, NodeStart,
    NodeWorktreePreparation, SessionContinuation, TransitionOutcome,
};
use crate::domain::workflow::{CommandLaunch, ExecutionTreeId, WorkflowError};
use crate::usecase::workflow::control_plane::WorkflowControlPlaneCommit;
use crate::usecase::workflow::node_startup::FailedNodeStart;

#[derive(Default)]
struct PreparedNodes {
    leaves: Vec<LeafStart>,
    failed: Vec<FailedNodeStart>,
}

type CommandStart = Result<(CommandAttempt, CommandLaunch), (NodeExecutionId, WorkflowError)>;

impl ExecutionProgressUsecase {
    /// advance が返した Node を準備して起動する。Session はまとめて prepare →
    /// SessionAttached を一括 commit → activate、Command は spawn する。
    /// 会話を引き継ぐ Session は、新しい Session を起動せず、前の Session に今回の指示を渡す。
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
        let prepared = self
            .prepare_isolated_starts(execution_id, worktree_path, starts)
            .await?;
        let mut failed = prepared.failed;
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

        let mut command_starts: Vec<CommandStart> = Vec::new();
        let mut new_sessions = Vec::new();
        let mut continuations: Vec<SessionContinuation> = Vec::new();
        let mut unstartable: Vec<(NodeExecutionId, WorkflowError)> = Vec::new();
        let mut inheriting: Vec<NodeExecutionId> = Vec::new();
        for leaf in leaves {
            let launch = execution.leaf_launch(&leaf)?;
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
                        node_execution_id: leaf.node_execution_id().clone(),
                        node_name: leaf.node_name().to_owned(),
                        attempt,
                        worktree_path: execution_worktree_path.clone(),
                        contract,
                    },
                    CommandLaunch {
                        execution_tree_id: tree.clone(),
                        node_execution_id: leaf.node_execution_id().clone(),
                        worktree_path: execution_worktree_path,
                        command,
                        definition_env,
                    },
                ))),
                Some(LeafLaunch::FailNode(error)) => {
                    command_starts.push(Err((leaf.node_execution_id().clone(), error)))
                }
                Some(LeafLaunch::Session(candidate)) => {
                    new_sessions.push((leaf.node_execution_id().clone(), candidate))
                }
                Some(LeafLaunch::InheritedSession(candidate)) => {
                    // 観測の失敗は、その葉の起動の失敗にする。ほかの葉の起動は続ける。
                    let launch = match self.inherited_session_launch(&execution, candidate).await {
                        Ok(launch) => launch,
                        Err(error) => {
                            unstartable.push((leaf.node_execution_id().clone(), error));
                            continue;
                        }
                    };
                    inheriting.extend(launch.inheriting_node().cloned());
                    match launch {
                        InheritedSessionLaunch::Continue(continuation) => {
                            continuations.push(continuation)
                        }
                        InheritedSessionLaunch::StartSession(candidate) => {
                            new_sessions.push((leaf.node_execution_id().clone(), candidate))
                        }
                        InheritedSessionLaunch::WorktreeUnavailable(unavailable) => unstartable
                            .push((
                                unavailable.node_execution_id().clone(),
                                unavailable.failure().into(),
                            )),
                    }
                }
            }
        }

        // 開始時の本文を読むのは、最初の指示を作る Session があるときだけにする。PromptFile のファイルは読まない。
        let mut session_plans = Vec::with_capacity(new_sessions.len());
        if !new_sessions.is_empty() {
            match self.trees.find_started_prompts(&execution).await {
                Ok(started_prompts) => {
                    for (_, candidate) in &new_sessions {
                        session_plans.push(started_prompts.session_leaf_launch(candidate)?);
                    }
                }
                // 本文を読めない失敗は、最初の指示を作る Session それぞれの起動の失敗にする。ほかの葉の起動は続ける。
                Err(error) => unstartable.extend(
                    new_sessions
                        .iter()
                        .map(|(node_execution_id, _)| (node_execution_id.clone(), error.clone())),
                ),
            }
        }

        // 引き継ぐ Session の接続は、指示を渡す前に、まとめて 1 度で記録する。
        // どの NodeExecution に記録するかは、実行木が決めている（`InheritedSessionLaunch::inheriting_node`）。
        if !inheriting.is_empty() {
            let attached = crate::usecase::workflow::command::retry_control_plane_conflicts(
                &self.retrying,
                &execution_id,
                || self.record_inherited_sessions_attached(&execution_id, &inheriting),
            )
            .await?;
            if attached {
                self.broadcast_state(worktree_path);
            }
        }

        // Session を先に全 prepare し、SessionAttached を一括 commit してから activate する。
        let mut session_setups: Vec<crate::domain::workflow::PreparedNodeSession> =
            Vec::with_capacity(session_plans.len());
        let mut session_failures = unstartable;
        for launch in session_plans {
            match self.sessions.prepare(&launch).await {
                Ok(prepared) => session_setups.push(prepared),
                Err(launch_error) => {
                    session_failures.push((launch.node_execution_id().clone(), launch_error))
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
                        for prepared in &session_setups {
                            facts.push(candidate.attach_prepared_session(prepared, timestamp)?);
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
        for prepared in &session_setups {
            let node_execution_id = prepared.node_execution_id();
            if let Err(error) =
                run_runtime_activation(&activation_gate, &execution_id, "session", async {
                    self.sessions.activate(prepared).await
                })
                .await
            {
                log::warn!(
                    "workflow {execution_id}: NodeExecution '{node_execution_id}' failed to activate: {error}"
                );
                session_failures.push((node_execution_id.clone(), error));
            }
        }
        for continuation in &continuations {
            if let Err(error) =
                run_runtime_activation(&activation_gate, &execution_id, "session", async {
                    self.deliver_continuation(continuation).await
                })
                .await
            {
                session_failures.push((continuation.node_execution_id().clone(), error));
            }
        }
        drop(activation_guard);
        drop(activation_gate);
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

    /// 引き継ぐ相手がある葉 `candidate` を起動する内容を、相手のプロセス、会話、作業場所を観測して決める。
    ///
    /// 何を観測するかと、観測から起動する内容を決める規則は、実行木が持つ
    /// （`ExecutionTree::inherited_session_start`、`ExecutionTree::absent_inherited_session_launch`）。
    /// 観測に失敗したときは、その失敗を返す。呼び出し元は、この葉の起動の失敗として扱う。
    /// 観測の前に、相手の終わりで AgentSession を止める処理が残っていれば、終わるのを待つ
    /// （[`Self::wait_session_stop`]）。止める処理と、同じ AgentSession を引き継ぐ起動を、同時に進めない。
    /// 止める処理が成功したかは問わない。プロセスが居るかは、待った後の観測で決まる。
    /// 相手のプロセスが、今回の呼び出しと違う作業場所で居るかもしれないと実行木が決めたとき
    /// （`InheritedSessionStart::Displaced`）は、相手の NodeExecution を名指しして、その AgentSession の
    /// プロセスを止める（`NodeSessionService::stop`）。止めた後に、相手のプロセスが居るかを読み直し、
    /// 読み直した値を実行木の型に渡す（`DisplacedInheritedSession::stopped`）。居ないと確かめられたかは、
    /// その型が決める。確かめられた後は、相手のプロセスが居ないときと同じ手順
    /// （[`Self::absent_inherited_session_launch`]）で決める。止めるのは、引き継ぎの接続を記録する前である。
    /// 止められなかったとき、読み直せなかったとき、居ないと確かめられなかったときは、その失敗を返し、
    /// 接続も記録しない。
    async fn inherited_session_launch(
        &self,
        execution: &ExecutionTree,
        candidate: InheritedSessionCandidate,
    ) -> Result<InheritedSessionLaunch, WorkflowError> {
        self.wait_session_stop(candidate.session_id()).await;
        let presence = crate::usecase::workflow::read_process_presence(
            self.processes.as_ref(),
            execution,
            execution.node_execution(candidate.source()),
        )?;
        match execution.inherited_session_start(candidate, presence)? {
            InheritedSessionStart::Decided(launch) => Ok(launch),
            InheritedSessionStart::Absent(absent) => {
                self.absent_inherited_session_launch(execution, absent)
                    .await
            }
            InheritedSessionStart::Displaced(displaced) => {
                self.sessions
                    .stop(displaced.session_id(), displaced.source())
                    .await?;
                let presence = crate::usecase::workflow::read_process_presence(
                    self.processes.as_ref(),
                    execution,
                    execution.node_execution(displaced.source()),
                )?;
                self.absent_inherited_session_launch(execution, displaced.stopped(presence)?)
                    .await
            }
        }
    }

    /// 相手のプロセスが居ない葉 `absent` を起動する内容を、会話と作業場所を観測して決める。
    ///
    /// 観測するのは、引き継ぐ Session に再開できる会話が残っているかと、今回の呼び出しの作業場所
    /// （`AbsentInheritedSession::worktree_path`）が在るかである。相手が使った worktree は観測しない。
    /// 観測から起動する内容を決める規則は、実行木が持つ（`ExecutionTree::absent_inherited_session_launch`）。
    async fn absent_inherited_session_launch(
        &self,
        execution: &ExecutionTree,
        absent: AbsentInheritedSession,
    ) -> Result<InheritedSessionLaunch, WorkflowError> {
        let conversation_recoverable = self
            .sessions
            .has_recoverable_conversation(absent.session_id())
            .await?;
        let worktree_exists = self
            .isolated_worktrees
            .exists(absent.worktree_path())
            .await?;
        Ok(execution.absent_inherited_session_launch(
            absent,
            ConversationContinuity::observed(conversation_recoverable, worktree_exists),
        )?)
    }

    /// 続きの指示 `continuation` を、宛先の Session に渡す（`NodeSessionService::dispatch_continuation`）。
    ///
    /// 会話を引き継いだ Session への今回の呼び出しの指示を、この手順で渡す。
    /// プロセスを同じ会話で起こすこと、Session がすでに受け付けた指示ではプロセスを起こさないこと、
    /// Session をいま使っている NodeExecution が指示の対象であることの確かめは、どれもその操作が行う。
    /// 引き継いだ Session の接続は、呼び出し元が先に記録している。接続を記録した後、Session が指示を
    /// 受け付ける前にサーバが止まったときは、次の起動時に、`ExecutionTree::leaves_to_restart` が
    /// その NodeExecution を選び、同じ手順で渡し直す。
    /// Session を同じ会話で起こせないときは失敗を返す。
    pub(super) async fn deliver_continuation(
        &self,
        continuation: &SessionContinuation,
    ) -> Result<(), WorkflowError> {
        self.sessions.dispatch_continuation(continuation).await
    }

    /// 引き継ぐ Session の接続を、実行木を 1 度だけ読んで、まとめて記録する。
    ///
    /// 記録した接続があれば true を返す。どれもすでに記録していれば、何も記録せずに false を返す。
    /// 接続を受け付けるかは、読んだ実行木が決める（`ExecutionTree::attach_inherited_session`）。
    /// 記録は、実行木のほかの操作と同じ [`Self::commit`] で行い、追記するのは接続の事実だけである。
    async fn record_inherited_sessions_attached(
        &self,
        execution_id: &str,
        inheriting: &[NodeExecutionId],
    ) -> Result<bool, WorkflowError> {
        let (current, revision) = self.load_execution_at(execution_id).await?;
        let timestamp = self.clock.now();
        let mut candidate = current.clone();
        let mut facts = Vec::new();
        for node_execution_id in inheriting {
            facts.extend(candidate.attach_inherited_session(node_execution_id, timestamp)?);
        }
        if facts.is_empty() {
            return Ok(false);
        }
        self.commit(&WorkflowControlPlaneCommit {
            execution_id: execution_id.into(),
            revision,
            before: current,
            after: candidate,
            transition_outcome: TransitionOutcome::Applied,
            facts,
        })
        .await?;
        Ok(true)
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
        session_setups: &[crate::domain::workflow::PreparedNodeSession],
    ) -> Option<WorkflowError> {
        let mut rollback_failure = None;
        for prepared in session_setups {
            if let Err(error) = self.sessions.rollback(prepared).await {
                rollback_failure.get_or_insert(error);
            }
        }
        rollback_failure
    }

    async fn prepare_isolated_starts(
        &self,
        execution_id: &str,
        worktree_path: &str,
        starts: Vec<NodeStart>,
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
                NodeStart::Leaf(leaf) => {
                    prepared.leaves.push(leaf);
                    continue;
                }
                NodeStart::PrepareComposite(composite) => composite,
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
                pending.extend(children);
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
        starts: Vec<NodeStart>,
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

#[cfg(test)]
#[path = "node_start_test.rs"]
mod node_start_tests;
