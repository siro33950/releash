use std::sync::Arc;

use crate::domain::agent_session::aggregates::AbnormalExitBeforeConversation;
use crate::domain::agent_session::ConversationContinuity;
use crate::domain::app_config::AppConfigRepository;
use crate::domain::provider_lifecycle::ScopedProviderLifecycleEvent;
use crate::domain::workflow::entities::workflow_execution::{
    AppliedSubmission, AttemptRestartGrounds, ExecutionAdvanceDecision,
    ExecutionTree as DomainExecutionTree, NodeStart, SessionResumeAction, SessionResumeOwner,
    SubmittedOutput, TransitionOutcome,
};
use crate::domain::workflow::services::secret_masker as workflow_secret_masker;
use crate::domain::workflow::{
    ExecutionTreeId, ExecutionTreeRevision, NodeExecutionId, PendingNodeFact, ReceivedProviderStop,
    WorkflowError,
};
use crate::usecase::agent_session::SessionResumeOutcome;

use super::command::{
    ApprovalCommand, ResumeSessionCommand, RetryNodeCommand, SubmitOutputArtifact,
};
use super::execution_progress::ExecutionProgressUsecase;

#[derive(Clone)]
pub struct WorkflowControlPlaneCommit {
    pub(crate) execution_id: String,
    /// `before` を読んだときの実行木の版。
    pub(crate) revision: ExecutionTreeRevision,
    pub(crate) before: DomainExecutionTree,
    pub after: DomainExecutionTree,
    pub(crate) transition_outcome: TransitionOutcome,
    /// 記録する事実（発生順）。
    pub facts: Vec<PendingNodeFact>,
}

/// 実行木への記録を終えた provider の Stop。
/// `WorkflowControlPlaneUsecase::advance_after_provider_stop` に渡して実行木を先へ進める。
#[must_use = "advance_after_provider_stop に渡さないと、実行木が先へ進まない"]
pub struct RecordedProviderStop {
    committed: Option<CommittedProviderStop>,
}

impl RecordedProviderStop {
    /// 実行木が受け付けて、記録し終えた Stop。実行木が見つからず、何も記録しなかったときは None である。
    pub(crate) fn received_stop(&self) -> Option<&ReceivedProviderStop> {
        self.committed.as_ref().map(|committed| &committed.stop)
    }
}

struct CommittedProviderStop {
    stop: ReceivedProviderStop,
    execution_id: String,
    worktree_path: String,
    outcome: Option<ExecutionAdvanceDecision>,
    auto_approval: Option<ApprovalCommand>,
}

/// 記録した後の実行木 `after` で、自動承認するなら、その承認の指示を返す。
fn auto_approval_request(after: &DomainExecutionTree) -> Option<ApprovalCommand> {
    let target = crate::domain::workflow::services::approval_rules::auto_approval_target(
        &after.node_executions,
    )?;
    Some(ApprovalCommand {
        execution_id: after.id.clone(),
        node_name: target.node_name.clone(),
        node_execution_id: Some(target.id.clone()),
        comment: None,
    })
}

/// 置き換えて保存した、新しい attempt。
struct RestartedAttempt {
    /// 新しい attempt。
    id: NodeExecutionId,
    /// 新しい attempt の起動を始めた結果。
    started: Result<(), WorkflowError>,
}

/// 会話が始まる前の異常終了の後の待機を終えた、起動し直す NodeExecution。
/// 作れるのは、待機を終えた [`WorkflowControlPlaneUsecase::await_abnormal_exit_restart`] だけである。
/// 起動し直す操作（[`WorkflowControlPlaneUsecase::restart_after_abnormal_exit`]）は、この値を受け取るので、
/// 待機を終える前には呼べない。
pub struct AbnormalExitRestartAfterWait {
    node_execution_id: NodeExecutionId,
}

#[derive(Clone)]
pub struct WorkflowControlPlaneUsecase {
    retrying: std::sync::Arc<crate::usecase::retry::Retrying>,
    progress: ExecutionProgressUsecase,
    config: Arc<dyn AppConfigRepository>,
}

impl WorkflowControlPlaneUsecase {
    async fn commit_control_plane(
        &self,
        commit: &WorkflowControlPlaneCommit,
    ) -> Result<(), WorkflowError> {
        self.retrying
            .stage(
                crate::usecase::failure::FailureKey::new(
                    "workflow_control_plane",
                    &commit.execution_id,
                ),
                crate::common::retry::RetryBackoff::CONFLICT,
                |_| self.progress.commit(commit),
            )
            .await
            .map(|_| ())
    }

    async fn finish_control_plane_commit(
        &self,
        worktree: &str,
        execution_id: &str,
        outcome: Option<ExecutionAdvanceDecision>,
    ) -> Result<(), WorkflowError> {
        self.retrying
            .stage(
                crate::usecase::failure::FailureKey::new("workflow_control_plane", execution_id),
                crate::common::retry::RetryBackoff::CONFLICT,
                |_| {
                    self.progress.finish_control_plane_commit(
                        worktree,
                        execution_id,
                        outcome.clone(),
                    )
                },
            )
            .await
    }

    fn node_execution_id_source(&self) -> impl FnMut() -> NodeExecutionId {
        let ids = Arc::clone(&self.progress.node_execution_ids);
        move || ids.next_id()
    }

    fn definition_id_source(&self) -> impl FnMut() -> crate::domain::workflow::NodeDefinitionId {
        let definition_ids = Arc::clone(&self.progress.definition_ids);
        move || definition_ids.next_id()
    }

    pub fn new(
        retrying: std::sync::Arc<crate::usecase::retry::Retrying>,
        progress: ExecutionProgressUsecase,
        config: Arc<dyn AppConfigRepository>,
    ) -> Self {
        Self {
            retrying,
            progress,
            config,
        }
    }

    async fn load_active_execution(
        &self,
        execution_id: &str,
    ) -> Result<Option<(DomainExecutionTree, ExecutionTreeRevision)>, WorkflowError> {
        self.progress.load_execution_revision(execution_id).await
    }

    fn node_process_presence(
        &self,
        execution: &DomainExecutionTree,
        node_execution_id: &NodeExecutionId,
    ) -> Result<crate::domain::workflow::NodeProcessPresence, WorkflowError> {
        let node = execution
            .node_execution(node_execution_id)
            .ok_or_else(|| WorkflowError::NotFound(node_execution_id.to_string()))?;
        super::read_process_presence(self.progress.processes.as_ref(), execution, Some(node))
    }

    fn approval_auto_approve_enabled(&self) -> bool {
        self.config
            .load()
            .is_ok_and(|config| config.workflow().approval_auto_approve)
    }

    /// NodeExecution が属する実行木の ID を返す。見つからないときは None。
    pub(crate) async fn resolve_workflow_execution_id(
        &self,
        node_execution_id: &NodeExecutionId,
    ) -> Result<Option<String>, WorkflowError> {
        Ok(self
            .progress
            .trees
            .find_tree_id_of_node(node_execution_id)
            .await?
            .map(|id| id.to_string()))
    }

    pub async fn resolve_approval(&self, command: ApprovalCommand) -> Result<(), WorkflowError> {
        let tree_id =
            super::command::WorkflowRuntimeCommandPreflight.validate_approval(&command)?;
        super::command::retry_control_plane_conflicts(&self.retrying, tree_id.as_str(), || {
            self.resolve_approval_once(&tree_id, command.clone())
        })
        .await
    }

    async fn resolve_approval_once(
        &self,
        tree_id: &ExecutionTreeId,
        command: ApprovalCommand,
    ) -> Result<(), WorkflowError> {
        let (current, revision) = self
            .load_active_execution(tree_id.as_str())
            .await?
            .ok_or_else(|| {
                WorkflowError::NotFound(format!("Workflow execution not found: {tree_id}"))
            })?;
        let Some(target) =
            current.approval_target(&command.node_name, command.node_execution_id.as_ref())?
        else {
            return Ok(());
        };
        let timestamp = self.progress.clock.now();
        let event_comment = command.comment.map(|comment| {
            workflow_secret_masker::mask_sensitive_text(
                &comment,
                &self.progress.secrets.secret_values(),
            )
        });
        let mut candidate = current.clone();
        let mut new_id = self.node_execution_id_source();
        let mut new_definition_id = self.definition_id_source();
        let applied = candidate.apply_approval(
            &target.node_execution_id,
            event_comment,
            &mut new_id,
            &mut new_definition_id,
            timestamp,
        )?;
        let outcome = applied.decision;
        let worktree_path = current.worktree_path.clone();
        let commit = WorkflowControlPlaneCommit {
            execution_id: tree_id.to_string(),
            revision,
            before: current,
            after: candidate,
            transition_outcome: TransitionOutcome::Applied,
            facts: applied.facts,
        };
        self.commit_control_plane(&commit).await?;
        self.finish_control_plane_commit(&worktree_path, &commit.after.id, Some(outcome))
            .await?;
        self.auto_approve_if_needed(auto_approval_request(&commit.after))
            .await
    }

    async fn auto_approve_if_needed(
        &self,
        request: Option<ApprovalCommand>,
    ) -> Result<(), WorkflowError> {
        if !self.approval_auto_approve_enabled() {
            return Ok(());
        }
        let Some(request) = request else {
            return Ok(());
        };
        Box::pin(self.resolve_approval(request)).await
    }

    /// NodeExecution `node_execution_id` への Submit と成果 `artifact` を受け付けて記録し、実行木を進める。
    pub(crate) async fn submit_output(
        &self,
        node_execution_id: NodeExecutionId,
        artifact: Option<SubmitOutputArtifact>,
    ) -> Result<(), WorkflowError> {
        super::command::retry_control_plane_conflicts(
            &self.retrying,
            node_execution_id.as_str(),
            || self.submit_output_once(&node_execution_id, artifact.clone()),
        )
        .await
    }

    async fn submit_output_once(
        &self,
        node_execution_id: &NodeExecutionId,
        artifact: Option<SubmitOutputArtifact>,
    ) -> Result<(), WorkflowError> {
        let execution_id = self
            .resolve_workflow_execution_id(node_execution_id)
            .await?
            .ok_or_else(|| {
                WorkflowError::NotFound(format!("Node execution not found: {node_execution_id}"))
            })?;

        let (current, revision) = self
            .load_active_execution(&execution_id)
            .await?
            .ok_or_else(|| {
                WorkflowError::NotFound(format!(
                    "Active node execution not found: {node_execution_id}"
                ))
            })?;

        let target = current.submit_target(node_execution_id)?;
        let output = artifact
            .map(|artifact| {
                SubmittedOutput::validate(
                    current.workflow_definition()?,
                    &target.definition_id,
                    artifact.contract,
                    artifact.value,
                    &self.progress.secrets.secret_values(),
                )
            })
            .transpose()?;
        let timestamp = self.progress.clock.now();
        let mut candidate = current.clone();
        let mut new_id = self.node_execution_id_source();
        let mut new_definition_id = self.definition_id_source();
        let Some(AppliedSubmission {
            advance: outcome,
            facts,
        }) = candidate.accept_submission(
            node_execution_id,
            target.node_name,
            target.attempt,
            target.session_id,
            output,
            &mut new_id,
            &mut new_definition_id,
            timestamp,
        )?
        else {
            return Ok(());
        };
        let worktree_path = current.worktree_path.clone();
        let commit = WorkflowControlPlaneCommit {
            execution_id,
            revision,
            before: current,
            after: candidate,
            transition_outcome: TransitionOutcome::Applied,
            facts,
        };
        self.commit_control_plane(&commit).await?;
        self.finish_control_plane_commit(&worktree_path, &commit.after.id, outcome)
            .await?;
        self.auto_approve_if_needed(auto_approval_request(&commit.after))
            .await
    }

    /// 利用者による NodeExecution の再実行を受け付けて、新しい attempt を起動する。
    ///
    /// 実行木の ID、NodeExecution の ID の順に確かめ、形が正しくなければ `WorkflowError::Validation` で失敗する。
    pub async fn retry_node(&self, command: RetryNodeCommand) -> Result<(), WorkflowError> {
        let tree_id = ExecutionTreeId::new(command.execution_id)?;
        let node_execution_id = NodeExecutionId::new(command.node_execution_id)?;
        super::command::retry_control_plane_conflicts(
            &self.retrying,
            node_execution_id.as_str(),
            || self.retry_node_once(&tree_id, &node_execution_id),
        )
        .await
    }

    async fn retry_node_once(
        &self,
        tree_id: &ExecutionTreeId,
        node_execution_id: &NodeExecutionId,
    ) -> Result<(), WorkflowError> {
        let (current, revision) = self
            .load_active_execution(tree_id.as_str())
            .await?
            .ok_or_else(|| {
                WorkflowError::NotFound(format!("Workflow execution not found: {tree_id}"))
            })?;
        let node = current.node_execution(node_execution_id).ok_or_else(|| {
            WorkflowError::NotFound(format!("Node execution not found: {node_execution_id}"))
        })?;
        let presence = self.node_process_presence(&current, &node.id)?;
        let path = current.retry_worktree_path(node_execution_id, presence)?;
        let worktree_exists = self.progress.isolated_worktrees.exists(path).await?;
        self.restart_node_attempt(
            current,
            revision,
            tree_id.to_string(),
            node_execution_id,
            AttemptRestartGrounds::UserRetry {
                presence,
                worktree_exists,
            },
        )
        .await?
        .started
    }

    /// 利用者が開いた、プロセスが居ない Session `session_id` を起こす。
    ///
    /// だれが起こすかは `ExecutionTree::session_resume_owner` が決める。AgentSession が起こすときは、何もせずに
    /// `LeftToAgentSession` を返す。呼び出し元が AgentSession に起こさせる。
    /// 実行木が起こすときは、同じ会話で起こすか、新しい attempt に置き換えるかを
    /// `ExecutionTree::session_resume_action` が決める。同じ会話で起こしたら `ConversationResumed` を返す。
    /// 新しい attempt に置き換えたら、新しい attempt の起動を始めて、新しい attempt を入れた
    /// `AttemptRestarted` を返す。新しい attempt の起動の失敗は、Node の失敗として実行木に記録され、
    /// この操作の失敗にはならない。起動できたかは、[`Self::settle_restarted_attempt`] で確かめる。
    /// 置き換えを保存した後で、起動を始める処理が失敗したときは、その失敗を入れた `AttemptNotStarted` を
    /// 返す。この操作の失敗は、置き換えを保存する前の失敗だけである。
    /// 読み込めない実行木でも、だれが起こすかを決められるように、実行木は読み込めるかを確かめずに読む。
    /// 版の競合でやり直すたびに、その Session をいま使っている NodeExecution を引き直す。
    pub async fn resume_session(
        &self,
        command: ResumeSessionCommand,
    ) -> Result<SessionResumeOutcome, WorkflowError> {
        let tree_id = ExecutionTreeId::new(command.execution_id)?;
        super::command::retry_control_plane_conflicts(&self.retrying, &command.session_id, || {
            self.resume_session_once(&tree_id, &command.session_id)
        })
        .await
    }

    async fn resume_session_once(
        &self,
        tree_id: &ExecutionTreeId,
        session_id: &str,
    ) -> Result<SessionResumeOutcome, WorkflowError> {
        let (current, revision) = self
            .progress
            .find_execution_revision(tree_id.as_str())
            .await?
            .ok_or_else(|| {
                WorkflowError::NotFound(format!("Workflow execution not found: {tree_id}"))
            })?;
        let owner = current.session_resume_owner(session_id)?;
        let SessionResumeOwner::ExecutionTree(node_execution_id) = &owner else {
            return Ok(SessionResumeOutcome::LeftToAgentSession);
        };
        let (presence, continuity) = self
            .observe_session_node(&current, node_execution_id, session_id)
            .await?;
        match current.session_resume_action(node_execution_id, presence, continuity)? {
            SessionResumeAction::RestartAttempt => {
                let restarted = self
                    .restart_node_attempt(
                        current,
                        revision,
                        tree_id.to_string(),
                        node_execution_id,
                        AttemptRestartGrounds::UnresumableSession {
                            presence,
                            continuity,
                        },
                    )
                    .await?;
                Ok(match restarted.started {
                    Ok(()) => SessionResumeOutcome::AttemptRestarted {
                        restarted: restarted.id,
                    },
                    Err(failure) => SessionResumeOutcome::AttemptNotStarted { failure },
                })
            }
            SessionResumeAction::ResumeConversation { session_id } => {
                self.progress
                    .resume_session_process(tree_id.as_str(), node_execution_id, &session_id)
                    .await?;
                Ok(SessionResumeOutcome::ConversationResumed)
            }
        }
    }

    /// Session `session_id` を接続している NodeExecution `node_execution_id` の、プロセスの有無と、
    /// 会話を、その NodeExecution の作業場所で使い続けられるかを観測する。
    ///
    /// NodeExecution の作業場所を引けないときは `WorkflowError::InvalidState`
    /// （`execution worktree is unavailable`）で失敗する。観測の失敗は、そのまま返す。
    async fn observe_session_node(
        &self,
        current: &DomainExecutionTree,
        node_execution_id: &NodeExecutionId,
        session_id: &str,
    ) -> Result<
        (
            crate::domain::workflow::NodeProcessPresence,
            ConversationContinuity,
        ),
        WorkflowError,
    > {
        let presence = self.node_process_presence(current, node_execution_id)?;
        let path = current
            .execution_worktree_path(node_execution_id)
            .ok_or_else(|| WorkflowError::invalid_state("execution worktree is unavailable"))?;
        let worktree_exists = self.progress.isolated_worktrees.exists(path).await?;
        let conversation_recoverable = self
            .progress
            .sessions
            .has_recoverable_conversation(session_id)
            .await?;
        Ok((
            presence,
            ConversationContinuity::observed(conversation_recoverable, worktree_exists),
        ))
    }

    /// 会話が始まる前の異常終了で止まった Session `session_id` を起動し直すなら、待機が終わるまで待ち、
    /// 起動し直す NodeExecution を返す。起動し直さないなら、待たずに None を返す。
    ///
    /// 起動し直す NodeExecution は、その Session をいま使っている NodeExecution
    /// （`ExecutionTree::session_current_node`）である。起動し直すかと、待機は
    /// `ExecutionTree::abnormal_exit_restart_wait` が決める。返った待機を、ばらつきを掛けずに、
    /// そのまま待つ。待機の後で、サーバ全体のやり直しの枠が空くのも待つ。
    /// 実行木が無いとき、Session を使っている NodeExecution が無いとき、待機が取り消されたときも
    /// None を返す。待機の後の実行木は、ここでは確かめない。起動し直す操作
    /// （[`Self::restart_after_abnormal_exit`]）が確かめ直す。
    /// 待機の前の実行木の読み取りが一時的な失敗で失敗したら、起動し直す操作の保存と同じやり方で、
    /// 読み取りからやり直す。読み取りの失敗は、実行木を対象に、control plane のほかの操作と同じ記録にまとめる。
    pub async fn await_abnormal_exit_restart(
        &self,
        tree_id: &str,
        session_id: &str,
    ) -> Result<Option<AbnormalExitRestartAfterWait>, WorkflowError> {
        let Some((node_execution_id, wait)) =
            super::command::retry_control_plane_conflicts(&self.retrying, tree_id, || {
                self.abnormal_exit_restart_wait(tree_id, session_id)
            })
            .await?
        else {
            return Ok(None);
        };
        let fixed = crate::common::retry::RetryBackoff::new(wait, 1.0, wait);
        if self
            .retrying
            .limiter
            .wait_with_spread(fixed, 1, 0.0)
            .await
            .is_err()
        {
            return Ok(None);
        }
        Ok(Some(AbnormalExitRestartAfterWait { node_execution_id }))
    }

    async fn abnormal_exit_restart_wait(
        &self,
        tree_id: &str,
        session_id: &str,
    ) -> Result<Option<(NodeExecutionId, std::time::Duration)>, WorkflowError> {
        let Some((tree, _)) = self.progress.find_execution_revision(tree_id).await? else {
            return Ok(None);
        };
        let Some(node_execution_id) = tree.session_current_node(session_id).cloned() else {
            return Ok(None);
        };
        let wait = tree.abnormal_exit_restart_wait(&node_execution_id);
        Ok(wait.map(|wait| (node_execution_id, wait)))
    }

    /// 待機を終えた NodeExecution `waited` を、新しい attempt に置き換えて、新しい attempt の起動を始める。
    /// `exit` は、その NodeExecution が接続している Session の AgentSession が下した、
    /// 会話が始まる前の異常終了の判定である。
    ///
    /// `waited` を作れるのは待機を終えた [`Self::await_abnormal_exit_restart`] だけなので、待機の前には
    /// 呼べない。実行木を読み直し、まだ起動し直す NodeExecution かを
    /// `ExecutionTree::abnormal_exit_restart_wait` に確かめる。待機のあいだに、実行木がアーカイブされたか、
    /// 利用者の操作で新しい attempt に置き換えられていたら、何もせずに成功を返す。実行木が無いときも同じである。
    /// 起動し直すなら、プロセスの有無と会話を観測し、置き換えの操作（`ExecutionTree::restart_attempt`）に
    /// 理由 `AttemptRestartGrounds::AbnormalExitBeforeConversation` を渡す。置き換えてよいかは、その操作が
    /// 確かめる。利用者が Terminal を開いたときの作り直し（[`Self::resume_session`]）と同じ手順で保存し、
    /// 新しい attempt の起動を始める。
    /// 版の競合でやり直すたびに、実行木を読み直して確かめ直す。
    /// 失敗で返るのは、置き換えを受け付けなかった失敗、保存の失敗、新しい attempt の起動を始める処理の失敗である。
    pub async fn restart_after_abnormal_exit(
        &self,
        tree_id: &str,
        waited: &AbnormalExitRestartAfterWait,
        exit: &AbnormalExitBeforeConversation,
    ) -> Result<(), WorkflowError> {
        let tree_id = ExecutionTreeId::new(tree_id.to_string())?;
        let node_execution_id = &waited.node_execution_id;
        super::command::retry_control_plane_conflicts(
            &self.retrying,
            node_execution_id.as_str(),
            || self.restart_after_abnormal_exit_once(&tree_id, node_execution_id, exit),
        )
        .await
    }

    async fn restart_after_abnormal_exit_once(
        &self,
        tree_id: &ExecutionTreeId,
        node_execution_id: &NodeExecutionId,
        exit: &AbnormalExitBeforeConversation,
    ) -> Result<(), WorkflowError> {
        let Some((current, revision)) = self
            .progress
            .find_execution_revision(tree_id.as_str())
            .await?
        else {
            return Ok(());
        };
        if current
            .abnormal_exit_restart_wait(node_execution_id)
            .is_none()
        {
            return Ok(());
        }
        let (presence, continuity) = self
            .observe_session_node(&current, node_execution_id, exit.agent_session_id())
            .await?;
        self.restart_node_attempt(
            current,
            revision,
            tree_id.to_string(),
            node_execution_id,
            AttemptRestartGrounds::AbnormalExitBeforeConversation {
                exit: exit.clone(),
                presence,
                continuity,
            },
        )
        .await?
        .started
    }

    /// 実行木が AgentSession `session_id` を止める処理を始めていれば、終わるまで待つ
    /// （`ExecutionProgressUsecase::wait_session_stop`）。始めていなければ、何も待たない。
    pub async fn wait_session_stop(&self, session_id: &str) {
        self.progress.wait_session_stop(session_id).await;
    }

    /// Session の再開で作った attempt `restarted` の起動が、失敗を記録していないかを確かめる。
    ///
    /// `restarted` の起動の自動の再試行が走っていれば、終わるまで待つ。その後で実行木を読み、
    /// `ExecutionTree::ensure_restarted_attempt_started` に確かめさせる。失敗を記録していれば、その理由を入れた
    /// `WorkflowError::RestartedAttemptNotStarted` で失敗する。
    pub async fn settle_restarted_attempt(
        &self,
        execution_id: &str,
        restarted: &NodeExecutionId,
    ) -> Result<(), WorkflowError> {
        self.progress
            .wait_startup_retries(execution_id, restarted)
            .await;
        let (tree, _) = self
            .progress
            .find_execution_revision(execution_id)
            .await?
            .ok_or_else(|| {
                WorkflowError::NotFound(format!("Workflow execution not found: {execution_id}"))
            })?;
        tree.ensure_restarted_attempt_started(restarted)
    }

    /// NodeExecution を新しい attempt に置き換えて保存し、新しい attempt の起動を始める。
    /// 返すのは、新しい attempt と、起動を始めた結果である。失敗で返るのは、置き換えを保存する前の失敗だけである。
    async fn restart_node_attempt(
        &self,
        current: DomainExecutionTree,
        revision: ExecutionTreeRevision,
        execution_id: String,
        node_execution_id: &NodeExecutionId,
        grounds: AttemptRestartGrounds,
    ) -> Result<RestartedAttempt, WorkflowError> {
        let timestamp = self.progress.clock.now();
        let mut candidate = current.clone();
        let restarted = candidate.restart_attempt(
            node_execution_id,
            grounds,
            self.progress.node_execution_ids.next_id(),
            timestamp,
        )?;
        let worktree_path = current.worktree_path.clone();
        let commit = WorkflowControlPlaneCommit {
            execution_id,
            revision,
            before: current,
            after: candidate,
            transition_outcome: TransitionOutcome::Applied,
            facts: restarted.facts,
        };
        self.commit_control_plane(&commit).await?;
        let start = NodeStart::Leaf(restarted.leaf);
        let id = start.node_execution_id().clone();
        let started = self
            .finish_control_plane_commit(
                &worktree_path,
                &commit.after.id,
                Some(ExecutionAdvanceDecision::StartNodes(vec![start])),
            )
            .await;
        Ok(RestartedAttempt { id, started })
    }

    /// provider の Stop を実行木に記録する。実行木を先へ進める処理と、provider lifecycle の event の記録は行わない。
    ///
    /// 実行木が見つからないとき、`lifecycle_events` が空なら何も記録せずに成功し、
    /// 空でなければ `WorkflowError::NotFound` で失敗する。
    pub async fn record_provider_stop(
        &self,
        command: crate::usecase::provider_lifecycle::ProviderExecutionTreeStopCommand,
        lifecycle_events: &[ScopedProviderLifecycleEvent],
    ) -> Result<RecordedProviderStop, WorkflowError> {
        super::command::retry_control_plane_conflicts(
            &self.retrying,
            &command.node_execution_id,
            || self.record_provider_stop_once(command.clone(), lifecycle_events),
        )
        .await
    }

    /// 記録を終えた provider の Stop から、実行木を先へ進める。
    /// 次の Node の起動を含む。
    /// Stop を受けた provider lifecycle slot の lock を持ったまま呼ばない。
    pub async fn advance_after_provider_stop(
        &self,
        recorded: RecordedProviderStop,
    ) -> Result<(), WorkflowError> {
        let Some(committed) = recorded.committed else {
            return Ok(());
        };
        self.finish_control_plane_commit(
            &committed.worktree_path,
            &committed.execution_id,
            committed.outcome,
        )
        .await?;
        self.auto_approve_if_needed(committed.auto_approval).await
    }

    async fn record_provider_stop_once(
        &self,
        command: crate::usecase::provider_lifecycle::ProviderExecutionTreeStopCommand,
        lifecycle_events: &[ScopedProviderLifecycleEvent],
    ) -> Result<RecordedProviderStop, WorkflowError> {
        let active = self.load_active_execution(&command.tree_id).await?;
        let Some((current, revision)) = active else {
            if lifecycle_events.is_empty() {
                return Ok(RecordedProviderStop { committed: None });
            }
            return Err(WorkflowError::NotFound(format!(
                "Workflow execution not found: {}",
                command.tree_id
            )));
        };
        let node_execution_id = NodeExecutionId::new(command.node_execution_id.clone())?;
        let timestamp = self.progress.clock.now();
        let mut candidate = current.clone();
        let mut new_id = self.node_execution_id_source();
        let mut new_definition_id = self.definition_id_source();
        let agent_session_id = command
            .conversation_after_stop
            .agent_session_id()
            .to_string();
        let accepted = candidate
            .record_provider_stop(
                &node_execution_id,
                command.conversation_after_stop,
                &mut new_id,
                &mut new_definition_id,
                timestamp,
            )
            .map_err(|rejection| {
                rejection.into_workflow_error(
                    &command.tree_id,
                    &node_execution_id,
                    &agent_session_id,
                )
            })?;
        let outcome = accepted.advance;
        let stop = accepted.stop;
        let worktree_path = current.worktree_path.clone();
        let commit = WorkflowControlPlaneCommit {
            execution_id: command.tree_id,
            revision,
            before: current,
            after: candidate,
            transition_outcome: accepted.node_signal,
            facts: accepted.facts,
        };
        self.commit_control_plane(&commit).await?;
        Ok(RecordedProviderStop {
            committed: Some(CommittedProviderStop {
                stop,
                execution_id: commit.after.id.clone(),
                worktree_path,
                outcome,
                auto_approval: auto_approval_request(&commit.after),
            }),
        })
    }
}

#[cfg(test)]
#[path = "control_plane_test.rs"]
mod control_plane_tests;
