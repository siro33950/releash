use super::agent_session_lifecycle_error::{map_session_error, AgentSessionLifecycleUsecaseError};
use super::authorized_resume::{RESUMED_TERMINAL_COLS, RESUMED_TERMINAL_ROWS};
use std::sync::Arc;

use crate::domain::agent_session::aggregates::{
    AgentSessionAvailability, AgentSessionMutationOutcome, AgentSessionOpenAction,
    AgentSessionProcessAction, AgentSessionProcessExitOutcome, ManagedPtyPresence,
};
use crate::domain::agent_session::{
    ProviderAgentLaunchGateway, ProviderAgentTerminalGateway, ProviderAvailabilityReader,
};
use crate::domain::provider_lifecycle::{ProviderLifecycleScope, ProviderLifecycleSlotId};
use crate::domain::terminal_surface::TerminalSurfaceOwner;
use crate::usecase::provider_lifecycle::ProviderHookHealthUsecase;
use crate::usecase::provider_lifecycle::ProviderLifecycleUsecase;
use crate::usecase::state_subscription::{StateChangeSource, StateSubscriptionUsecase};

use super::{AgentSessionExecutionTreeLifecycle, AgentSessionUsecase, ProviderAgentRuntime};

use crate::domain::agent_session::aggregates::AgentSessionOpenFailure;
pub use crate::domain::agent_session::aggregates::AgentSessionOpenOutcome;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentSessionGarbageCollectionOutcome {
    Retained,
    GarbageCollected,
}
pub struct AgentSessionLifecycleUsecase {
    identities: Arc<dyn crate::domain::identity::IdentityIssuer>,
    workspace_trees: Arc<dyn crate::domain::workspace_tree::WorkspaceTreeRepository>,
    sessions: Arc<AgentSessionUsecase>,
    lifecycle: Arc<ProviderLifecycleUsecase>,
    launch_gateway: Arc<dyn ProviderAgentLaunchGateway>,
    availability: Arc<dyn ProviderAvailabilityReader>,
    terminal: Arc<dyn ProviderAgentTerminalGateway>,
    hook_health: Arc<ProviderHookHealthUsecase>,
    subscriptions: StateSubscriptionUsecase,
    execution_trees: Arc<dyn AgentSessionExecutionTreeLifecycle>,
    /// AgentSession のプロセスを起こす前に、作業場所が在るかを観測する。
    worktrees: Arc<dyn crate::domain::workflow::IsolatedWorktreeService>,
}

impl AgentSessionLifecycleUsecase {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        identities: Arc<dyn crate::domain::identity::IdentityIssuer>,
        sessions: Arc<AgentSessionUsecase>,
        lifecycle: Arc<ProviderLifecycleUsecase>,
        provider_runtime: ProviderAgentRuntime,
        hook_health: Arc<ProviderHookHealthUsecase>,
        subscriptions: StateSubscriptionUsecase,
        execution_trees: Arc<dyn AgentSessionExecutionTreeLifecycle>,
        workspace_trees: Arc<dyn crate::domain::workspace_tree::WorkspaceTreeRepository>,
        worktrees: Arc<dyn crate::domain::workflow::IsolatedWorktreeService>,
    ) -> Self {
        let ProviderAgentRuntime {
            availability,
            launch_gateway,
            terminal,
        } = provider_runtime;
        Self {
            worktrees,
            workspace_trees,
            identities,
            sessions,
            lifecycle,
            launch_gateway,
            availability,
            terminal,
            hook_health,
            subscriptions,
            execution_trees,
        }
    }

    pub(crate) async fn terminal_availability(
        &self,
        id: &str,
    ) -> Result<(ManagedPtyPresence, AgentSessionAvailability), AgentSessionLifecycleUsecaseError>
    {
        let session = self.required(id).await?;
        let presence = self
            .terminal
            .presence(&session.session().terminal_surface_owner())
            .map_err(AgentSessionLifecycleUsecaseError::Terminal)?;
        Ok((presence, session.session().availability(presence)))
    }

    /// AgentSession を、使える状態にする。
    ///
    /// 呼ぶのは、Session の配信の購読が始まったときの試み（`AgentSessionOpeningUsecase`）である。
    /// 何をするかは `AgentSession::open_action` が決める。プロセスが居ないときは、実行木に、
    /// この AgentSession を起こさせる（`AgentSessionExecutionTreeLifecycle::resume_session`）。実行木は、AgentSession をいま使っている NodeExecution を
    /// 自分で引き、同じ会話で起こすか、新しい attempt を作るかを決める。同じ会話で起こしたときは `Resumed`、
    /// 新しい attempt を作って、実行木が起動の失敗を記録していないときは `Restarted` を返す。新しい attempt の
    /// 起動が、自動の再試行を含めて終わるまで、戻らない。
    /// 実行木が、何もしていないと答えたとき（`SessionResumeOutcome::LeftToAgentSession`。読み込めない実行木）は、
    /// 実行木に頼らずに、同じ会話で起こす（[`Self::resume_without_execution_tree`]）。
    /// provider の会話が記録されていない単独の AgentSession は、取り除いて `GarbageCollected` を返す。
    /// AgentSession が無いときは、何もせずに `Absent` を返す。取り除かれた AgentSession のタブの購読が、
    /// 取り除いた後に始まることがあるためである。
    ///
    /// 使える状態にできなかったときは、理由を返す（`AgentSessionOpenFailure`）。
    /// - Archive されているときは、何もせずに `Archived` を返す。
    /// - プロセスが居るかを確かめられないときは、何もせずに `Indeterminate` を返す。
    /// - 実行木が、新しい attempt に置き換えた後で、起動を終えられなかったか、起動の失敗を記録したとき
    ///   （`SessionResumeOutcome::AttemptNotStarted`）は、実行木の失敗を入れた `SuccessorNotStarted` を返す。
    ///   実行木が失敗を記録したときの失敗は `Workflow(WorkflowError::RestartedAttemptNotStarted(..))` である。
    /// - そのほかの失敗は、`Procedure` に入れて返す。新しい attempt に置き換える前の失敗である。実行木が
    ///   受け付けなかった理由は、型のまま入れる（`Workflow(WorkflowError::SessionResumeRejected(..))`）。
    ///   同じ会話で起こせず、新しい attempt も作れないときの理由は `SessionResumeRejection::Unrecoverable`
    ///   である。presenter は、この理由から、会話を再開できないことを利用者に伝える。
    pub async fn open(
        &self,
        agent_session_id: &str,
        caller_request_id: &str,
    ) -> Result<AgentSessionOpenOutcome, AgentSessionOpenFailure<AgentSessionLifecycleUsecaseError>>
    {
        use AgentSessionOpenFailure::Procedure;
        let (action, tree_id) = match self
            .open_action_locked(agent_session_id, caller_request_id)
            .await
        {
            Err(AgentSessionLifecycleUsecaseError::NotFound) => {
                return Ok(AgentSessionOpenOutcome::Absent)
            }
            action => action.map_err(Procedure)?,
        };
        match action {
            AgentSessionOpenAction::Process(AgentSessionProcessAction::Attach) => {
                Ok(AgentSessionOpenOutcome::Attached)
            }
            AgentSessionOpenAction::Process(AgentSessionProcessAction::Resume) => {
                use crate::usecase::agent_session::SessionResumeOutcome;
                match self
                    .execution_trees
                    .resume_session(&tree_id, agent_session_id)
                    .await
                    .map_err(|error| Procedure(map_workflow_error(error)))?
                {
                    SessionResumeOutcome::ConversationResumed => {
                        Ok(AgentSessionOpenOutcome::Resumed)
                    }
                    SessionResumeOutcome::AttemptRestarted { .. } => {
                        Ok(AgentSessionOpenOutcome::Restarted)
                    }
                    SessionResumeOutcome::AttemptNotStarted { failure } => {
                        Err(AgentSessionOpenFailure::SuccessorNotStarted(Some(
                            map_workflow_error(failure),
                        )))
                    }
                    SessionResumeOutcome::LeftToAgentSession => {
                        self.resume_without_execution_tree(agent_session_id, caller_request_id)
                            .await
                            .map_err(Procedure)?;
                        Ok(AgentSessionOpenOutcome::Resumed)
                    }
                }
            }
            AgentSessionOpenAction::RemainArchived => Err(AgentSessionOpenFailure::Archived),
            AgentSessionOpenAction::Indeterminate => Err(AgentSessionOpenFailure::Indeterminate),
            AgentSessionOpenAction::GarbageCollect => Ok(AgentSessionOpenOutcome::GarbageCollected),
        }
    }

    /// 実行木に頼らずに、AgentSession のプロセスを同じ会話で起こす。プロセスが居れば何もしない。
    ///
    /// AgentSession をいま使っている NodeExecution を名指しして、[`Self::ensure_provider_running`] を通す。
    /// 排他、AgentSession の読み直し、プロセスが居るかの観測、`AgentSession::workflow_process_action` と
    /// `AgentSession::authorize_resume` の判断、起動は、どれもその手順が行う。別の手順は持たない。
    /// provider の会話が記録されていないときと、作業場所が無いときは、プロセスを起こさずに
    /// `InvalidOperation` で失敗する。
    /// 新しい attempt は作らない。Terminal の大きさは、workflow が Session を起こすときと同じ定数を使う。
    async fn resume_without_execution_tree(
        &self,
        agent_session_id: &str,
        caller_request_id: &str,
    ) -> Result<(), AgentSessionLifecycleUsecaseError> {
        let session = self.required(agent_session_id).await?;
        let node_execution_id = session
            .session()
            .tree_location()
            .node_execution_id()
            .to_string();
        self.ensure_provider_running(
            agent_session_id,
            &node_execution_id,
            RESUMED_TERMINAL_ROWS,
            RESUMED_TERMINAL_COLS,
            caller_request_id,
        )
        .await
        .map(|_| ())
    }

    /// 排他を取って、Terminal を開いた AgentSession に何をするかを読む。
    ///
    /// 返すのは、その判断と、AgentSession が属する実行木の ID である。
    /// 取り除くと決まった AgentSession は、排他を持ったまま取り除く。
    /// 排他は、戻る前に手放す。実行木に Session を起こさせる間は、排他を持たない。
    async fn open_action_locked(
        &self,
        agent_session_id: &str,
        caller_request_id: &str,
    ) -> Result<(AgentSessionOpenAction, String), AgentSessionLifecycleUsecaseError> {
        let session = self.required(agent_session_id).await?;
        let _workspace_mutation = self
            .execution_trees
            .begin_worktree_mutation(session.session().workspace().as_str())
            .map_err(map_workflow_error)?;
        let _worktree_mutation = self
            .execution_trees
            .begin_worktree_mutation(session.session().worktree_path())
            .map_err(map_workflow_error)?;
        let session = self.required(agent_session_id).await?;
        let _tree_operation = self
            .execution_trees
            .lock_execution_tree(session.session().tree_location().tree_id())
            .await
            .map_err(map_workflow_error)?;
        let _operation = self
            .sessions
            .lock_operation(agent_session_id)
            .await
            .map_err(map_session_error)?;
        let session = self.required(agent_session_id).await?;
        let owner = session.session().terminal_surface_owner();
        let presence = self
            .terminal
            .presence(&owner)
            .map_err(AgentSessionLifecycleUsecaseError::Terminal)?;
        let action = session.session().open_action(presence);
        if action == AgentSessionOpenAction::GarbageCollect {
            self.remove_gc(owner, agent_session_id, caller_request_id)
                .await?;
        }
        Ok((
            action,
            session.session().tree_location().tree_id().to_string(),
        ))
    }

    /// AgentSession に、再開できる会話が記録されているか（`AgentSession::has_recoverable_conversation`）。
    ///
    /// AgentSession が見つからないときは `NotFound` で失敗する。会話が記録されていないこととは区別する。
    pub async fn has_recoverable_conversation(
        &self,
        agent_session_id: &str,
    ) -> Result<bool, AgentSessionLifecycleUsecaseError> {
        let session = self.required(agent_session_id).await?;
        Ok(session.session().has_recoverable_conversation())
    }

    /// AgentSession のプロセスを、同じ会話で起こす。プロセスが居れば何もしない。
    ///
    /// workflow が Session に入力を渡すときと、実行木が Terminal を開いた Session を
    /// 同じ会話で起こすと決めたときに使う。`node_execution_id` は、プロセスを要る相手として名指しされた
    /// NodeExecution である。何をするかは `AgentSession::workflow_process_action` が決める。
    /// AgentSession が受け付けないときは、プロセスを起こさずに `InvalidOperation` で失敗する。
    /// 受け付けるかは AgentSession だけが決め、ここでは理由ごとに扱いを分けない。
    /// プロセスが居るかを読むこと自体の失敗は、`Terminal` の失敗のまま返す。
    pub async fn ensure_provider_running(
        &self,
        agent_session_id: &str,
        node_execution_id: &str,
        rows: u16,
        cols: u16,
        caller_request_id: &str,
    ) -> Result<AgentSessionOpenOutcome, AgentSessionLifecycleUsecaseError> {
        let session = self.required(agent_session_id).await?;
        let _workspace_mutation = self
            .execution_trees
            .begin_worktree_mutation(session.session().workspace().as_str())
            .map_err(map_workflow_error)?;
        let _worktree_mutation = self
            .execution_trees
            .begin_worktree_mutation(session.session().worktree_path())
            .map_err(map_workflow_error)?;
        let _operation = self
            .sessions
            .lock_operation(agent_session_id)
            .await
            .map_err(map_session_error)?;
        let session = self.required(agent_session_id).await?;
        let presence = self
            .terminal
            .presence(&session.session().terminal_surface_owner())
            .map_err(AgentSessionLifecycleUsecaseError::Terminal)?;
        match session
            .session()
            .workflow_process_action(node_execution_id, presence)
            .map_err(|_| AgentSessionLifecycleUsecaseError::InvalidOperation)?
        {
            AgentSessionProcessAction::Attach => Ok(AgentSessionOpenOutcome::Attached),
            AgentSessionProcessAction::Resume => {
                self.resume_locked(agent_session_id, rows, cols, caller_request_id)
                    .await
            }
        }
    }

    async fn resume_locked(
        &self,
        agent_session_id: &str,
        rows: u16,
        cols: u16,
        caller_request_id: &str,
    ) -> Result<AgentSessionOpenOutcome, AgentSessionLifecycleUsecaseError> {
        let session = self.required(agent_session_id).await?;
        let worktree_exists = self
            .worktrees
            .exists(session.session().worktree_path())
            .await
            .map_err(|failure| AgentSessionLifecycleUsecaseError::Workflow(failure.into()))?;
        let resume = session
            .session()
            .resume_launch(worktree_exists)
            .map_err(|_| AgentSessionLifecycleUsecaseError::InvalidOperation)?;
        let slot_id = ProviderLifecycleSlotId::new(self.identities.issue())
            .map_err(|_| AgentSessionLifecycleUsecaseError::Corrupt)?;
        match self
            .authorized_resume()
            .run(&resume, slot_id, rows, cols, caller_request_id)
            .await?
        {
            super::authorized_resume::AuthorizedResumeOutcome::Resumed => {
                Ok(AgentSessionOpenOutcome::Resumed)
            }
            super::authorized_resume::AuthorizedResumeOutcome::NotSpawned(error) => Err(error),
        }
    }

    pub async fn restore(
        &self,
        agent_session_id: &str,
        rows: u16,
        cols: u16,
        caller_request_id: &str,
    ) -> Result<
        (
            AgentSessionOpenOutcome,
            crate::domain::agent_session::repository::VersionedAgentSession,
        ),
        AgentSessionLifecycleUsecaseError,
    > {
        let session = self.required(agent_session_id).await?;
        let _workspace_mutation = self
            .execution_trees
            .begin_worktree_mutation(session.session().workspace().as_str())
            .map_err(map_workflow_error)?;
        let _worktree_mutation = self
            .execution_trees
            .begin_worktree_mutation(session.session().worktree_path())
            .map_err(map_workflow_error)?;
        let _tree_operation = self
            .execution_trees
            .lock_execution_tree(session.session().tree_location().tree_id())
            .await
            .map_err(map_workflow_error)?;
        let _operation = self
            .sessions
            .lock_operation(agent_session_id)
            .await
            .map_err(map_session_error)?;
        let outcome = self
            .restore_locked(agent_session_id, rows, cols, caller_request_id)
            .await?;
        Ok((outcome, session))
    }

    async fn restore_locked(
        &self,
        agent_session_id: &str,
        _rows: u16,
        _cols: u16,
        _caller_request_id: &str,
    ) -> Result<AgentSessionOpenOutcome, AgentSessionLifecycleUsecaseError> {
        let session = self.required(agent_session_id).await?;
        session
            .session()
            .authorize_restore()
            .map_err(|_| AgentSessionLifecycleUsecaseError::InvalidOperation)?;
        self.execution_trees
            .restore_execution_tree(session.session().tree_location().tree_id())
            .await
            .map_err(map_workflow_error)?;
        self.notify_worktree(session.session().workspace().as_str());
        Ok(AgentSessionOpenOutcome::Restored)
    }

    pub async fn restore_selection(
        &self,
        id: &str,
        rows: u16,
        cols: u16,
        request: &str,
    ) -> Result<
        (String, crate::domain::workspace_tree::WorkspaceTreeNode),
        AgentSessionLifecycleUsecaseError,
    > {
        let (_, session) = self.restore(id, rows, cols, request).await?;
        let node = self
            .workspace_trees
            .load_node_by_session_id(session.session().workspace(), id)
            .await
            .map_err(|error| match error {
                crate::domain::local_event::LocalEventQueryError::Technical(error) => {
                    AgentSessionLifecycleUsecaseError::Workflow(
                        crate::domain::workflow::WorkflowError::Technical(error.into()),
                    )
                }
                error => AgentSessionLifecycleUsecaseError::Store(error.into()),
            })?
            .ok_or(AgentSessionLifecycleUsecaseError::Corrupt)?;
        Ok((id.to_string(), node))
    }

    pub async fn stop_for_terminal_execution_tree_node_preserving_checkpoint(
        &self,
        agent_session_id: &str,
        node_execution_id: &str,
        caller_request_id: &str,
    ) -> Result<(), AgentSessionLifecycleUsecaseError> {
        let _operation = self
            .sessions
            .lock_operation(agent_session_id)
            .await
            .map_err(map_session_error)?;
        let session = self.required(agent_session_id).await?;
        session
            .session()
            .authorize_execution_tree_node_stop(node_execution_id)
            .map_err(|_| AgentSessionLifecycleUsecaseError::InvalidOperation)?;
        self.terminal
            .stop_preserving_checkpoint(&session.session().terminal_surface_owner())
            .map_err(AgentSessionLifecycleUsecaseError::Terminal)?;
        let outcome = self
            .sessions
            .stop_for_terminal_execution_tree_node(
                agent_session_id,
                node_execution_id,
                caller_request_id,
            )
            .await
            .map_err(map_session_error)?;
        if outcome == AgentSessionMutationOutcome::Applied {
            self.notify_worktree(session.session().workspace().as_str());
        }
        self.release_launch_binding(agent_session_id).await?;
        self.launch_gateway
            .cleanup(agent_session_id)
            .map_err(AgentSessionLifecycleUsecaseError::Launch)
    }

    pub async fn delete(
        &self,
        agent_session_id: &str,
        caller_request_id: &str,
    ) -> Result<(), AgentSessionLifecycleUsecaseError> {
        let session = self.required(agent_session_id).await?;
        let _workspace_mutation = self
            .execution_trees
            .begin_worktree_mutation(session.session().workspace().as_str())
            .map_err(map_workflow_error)?;
        let _worktree_mutation = self
            .execution_trees
            .begin_worktree_mutation(session.session().worktree_path())
            .map_err(map_workflow_error)?;
        let _operation = self
            .sessions
            .lock_operation(agent_session_id)
            .await
            .map_err(map_session_error)?;
        let session = self.required(agent_session_id).await?;
        let owner = session.session().terminal_surface_owner();
        session
            .session()
            .authorize_delete()
            .map_err(|_| AgentSessionLifecycleUsecaseError::InvalidOperation)?;
        self.remove_explicit(owner, agent_session_id, caller_request_id)
            .await
    }

    /// AgentSession `agent_session_id` の provider のプロセスが終わったことを記録し、後始末をする。
    ///
    /// 終わったのが、いまの Terminal の世代 `runtime_generation` のプロセスでなければ、何もしない。
    /// 終了を受け付けるかと、その終了が会話が始まる前の異常終了かは、AgentSession が決める
    /// （`AgentSession::observe_provider_process_exit`）。会話が始まる前の異常終了なら、実行木に、
    /// その Session の Node の起動し直しを頼む
    /// （`AgentSessionExecutionTreeLifecycle::schedule_restart_after_abnormal_exit`）。起動し直すかは
    /// 実行木が決め、この操作はその結果を待たない。起動し直しを頼めなかったときも、起動の紐付けの解放と
    /// 後始末は行い、その後で、頼めなかった失敗を返す。
    /// provider の会話が記録されていない単独の AgentSession は、取り除く。
    pub async fn observe_process_exit(
        &self,
        agent_session_id: &str,
        runtime_generation: u64,
        exit_code: Option<i32>,
        caller_request_id: &str,
    ) -> Result<(), AgentSessionLifecycleUsecaseError> {
        let session = self.required(agent_session_id).await?;
        let _tree_operation = self
            .execution_trees
            .lock_execution_tree(session.session().tree_location().tree_id())
            .await
            .map_err(map_workflow_error)?;
        let _operation = self
            .sessions
            .lock_operation(agent_session_id)
            .await
            .map_err(map_session_error)?;
        let session = self.required(agent_session_id).await?;
        if !self
            .terminal
            .is_current_runtime_generation(
                &session.session().terminal_surface_owner(),
                runtime_generation,
            )
            .map_err(AgentSessionLifecycleUsecaseError::Terminal)?
        {
            return Ok(());
        }
        let scope = ProviderLifecycleScope::new(agent_session_id)
            .map_err(|_| AgentSessionLifecycleUsecaseError::Corrupt)?;
        match self
            .lifecycle
            .active_launch_id(session.session().provider(), &scope)
            .await
        {
            Ok(Some(launch_id)) => {
                if let Err(error) = self
                    .hook_health
                    .record_unavailable(
                        session.session().provider(),
                        launch_id.as_str(),
                        crate::domain::provider_lifecycle::ProviderLifecycleUnavailableReason::SessionStartDeadlineExceeded,
                        &format!("{caller_request_id}.hook-session-start-missing"),
                    )
                    .await
                {
                    log::warn!(
                        "failed to persist confirmed Provider SessionStart absence: {error:?}"
                    );
                }
            }
            Ok(None) => {}
            Err(error) => {
                log::warn!("failed to correlate Provider process exit with launch: {error:?}");
            }
        }
        let outcome = self
            .sessions
            .observe_process_exit(
                agent_session_id,
                Some(
                    crate::domain::terminal_surface::TerminalRuntimeGeneration::new(
                        runtime_generation,
                    ),
                ),
                exit_code,
                caller_request_id,
            )
            .await
            .map_err(map_session_error)?;
        if matches!(
            outcome,
            AgentSessionProcessExitOutcome::Paused
                | AgentSessionProcessExitOutcome::AbnormallyExitedBeforeConversation(_)
        ) {
            self.notify_worktree(session.session().workspace().as_str());
        }
        let restart_scheduled = match &outcome {
            AgentSessionProcessExitOutcome::AbnormallyExitedBeforeConversation(exit) => {
                self.execution_trees.schedule_restart_after_abnormal_exit(
                    session.session().tree_location().tree_id(),
                    exit.clone(),
                )
            }
            _ => Ok(()),
        };
        if outcome != AgentSessionProcessExitOutcome::GcRequired {
            self.release_launch_binding(agent_session_id).await?;
            self.launch_gateway
                .cleanup(agent_session_id)
                .map_err(AgentSessionLifecycleUsecaseError::Launch)?;
            return restart_scheduled.map_err(map_workflow_error);
        }
        let session = self.required(agent_session_id).await?;
        let owner = session.session().terminal_surface_owner();
        let presence = self
            .terminal
            .presence(&owner)
            .map_err(AgentSessionLifecycleUsecaseError::Terminal)?;
        if presence != ManagedPtyPresence::ConfirmedAbsent {
            return Err(AgentSessionLifecycleUsecaseError::InvalidOperation);
        }
        self.remove_gc(owner, agent_session_id, caller_request_id)
            .await
    }

    pub async fn reconcile_garbage_collection(
        &self,
        agent_session_id: &str,
        caller_request_id: &str,
    ) -> Result<AgentSessionGarbageCollectionOutcome, AgentSessionLifecycleUsecaseError> {
        let session = self.required(agent_session_id).await?;
        let _tree_operation = self
            .execution_trees
            .lock_execution_tree(session.session().tree_location().tree_id())
            .await
            .map_err(map_workflow_error)?;
        let _operation = self
            .sessions
            .lock_operation(agent_session_id)
            .await
            .map_err(map_session_error)?;
        let session = self.required(agent_session_id).await?;
        let owner = session.session().terminal_surface_owner();
        let presence = self
            .terminal
            .presence(&owner)
            .map_err(AgentSessionLifecycleUsecaseError::Terminal)?;
        if session.session().authorize_gc(presence).is_err() {
            return Ok(AgentSessionGarbageCollectionOutcome::Retained);
        }
        self.remove_gc(owner, agent_session_id, caller_request_id)
            .await?;
        Ok(AgentSessionGarbageCollectionOutcome::GarbageCollected)
    }

    /// 認可済みの再開を実行する手順（`AuthorizedResumeLaunch`）を、この usecase が持つもので作る。
    fn authorized_resume(&self) -> super::authorized_resume::AuthorizedResumeLaunch<'_> {
        super::authorized_resume::AuthorizedResumeLaunch {
            sessions: &self.sessions,
            lifecycle: &self.lifecycle,
            launch_gateway: &*self.launch_gateway,
            availability: &*self.availability,
            terminal: &*self.terminal,
            hook_health: &self.hook_health,
        }
    }

    async fn remove_explicit(
        &self,
        owner: TerminalSurfaceOwner,
        agent_session_id: &str,
        caller_request_id: &str,
    ) -> Result<(), AgentSessionLifecycleUsecaseError> {
        self.terminal
            .delete(&owner)
            .map_err(AgentSessionLifecycleUsecaseError::Terminal)?;
        self.release_launch_binding(agent_session_id).await?;
        self.launch_gateway
            .cleanup(agent_session_id)
            .map_err(AgentSessionLifecycleUsecaseError::Launch)?;
        self.sessions
            .delete(agent_session_id, caller_request_id)
            .await
            .map_err(map_session_error)?;
        self.notify_worktree(owner.workspace_identity().as_str());
        Ok(())
    }

    async fn remove_gc(
        &self,
        owner: TerminalSurfaceOwner,
        agent_session_id: &str,
        caller_request_id: &str,
    ) -> Result<(), AgentSessionLifecycleUsecaseError> {
        self.terminal
            .delete(&owner)
            .map_err(AgentSessionLifecycleUsecaseError::Terminal)?;
        self.release_launch_binding(agent_session_id).await?;
        self.launch_gateway
            .cleanup(agent_session_id)
            .map_err(AgentSessionLifecycleUsecaseError::Launch)?;
        self.sessions
            .garbage_collect(
                agent_session_id,
                ManagedPtyPresence::ConfirmedAbsent,
                caller_request_id,
            )
            .await
            .map_err(map_session_error)?;
        self.notify_worktree(owner.workspace_identity().as_str());
        Ok(())
    }

    fn notify_worktree(&self, workspace_path: &str) {
        self.subscriptions
            .notify(StateChangeSource::Worktree(workspace_path.into()));
    }

    async fn release_launch_binding(
        &self,
        agent_session_id: &str,
    ) -> Result<(), AgentSessionLifecycleUsecaseError> {
        super::authorized_resume::release_launch_binding(&self.lifecycle, agent_session_id).await
    }

    async fn required(
        &self,
        agent_session_id: &str,
    ) -> Result<
        crate::domain::agent_session::repository::VersionedAgentSession,
        AgentSessionLifecycleUsecaseError,
    > {
        self.sessions
            .find(agent_session_id)
            .await
            .map_err(map_session_error)?
            .ok_or(AgentSessionLifecycleUsecaseError::NotFound)
    }
}

fn map_workflow_error(
    error: crate::domain::workflow::WorkflowError,
) -> AgentSessionLifecycleUsecaseError {
    use crate::domain::workflow::WorkflowError;
    match error {
        error @ WorkflowError::Conflict(_) => {
            AgentSessionLifecycleUsecaseError::Conflict(error.into())
        }
        WorkflowError::InvalidState(_) => AgentSessionLifecycleUsecaseError::InvalidOperation,
        WorkflowError::NotFound(_) => AgentSessionLifecycleUsecaseError::NotFound,
        WorkflowError::CorruptStoredState(_) => AgentSessionLifecycleUsecaseError::Corrupt,
        WorkflowError::Technical(crate::domain::workflow::WorkflowTechnicalFailure::Store(
            kind,
        )) => AgentSessionLifecycleUsecaseError::Store(kind),
        error => AgentSessionLifecycleUsecaseError::Workflow(error),
    }
}

#[cfg(test)]
#[path = "agent_session_lifecycle_test.rs"]
mod agent_session_lifecycle_tests;
