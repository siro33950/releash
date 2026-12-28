use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

use crate::domain::agent_session::aggregates::{
    AgentSession, AgentSessionAccess, AgentSessionAvailability,
    AgentSessionInitialInstructionOutcome, AgentSessionLifecycleEvent, AgentSessionMutationOutcome,
    AgentSessionOpenFailure, AgentSessionOpenOutcome, AgentSessionOpeningTrial,
    AgentSessionOpenings, AgentSessionProcessExitOutcome, AgentSessionRecoveryResult,
    AgentSessionWithheldExit, ManagedPtyPresence, ReflectedProgramStatuses,
};
use crate::domain::agent_session::repository::{
    AgentSessionRepository, AgentSessionRepositoryError, VersionedAgentSession,
};
use crate::domain::agent_session::services::{AgentSessionSendThreadError, AgentSessionService};
use crate::domain::agent_session::{AgentSessionActivity, SessionActivityRecording};
use crate::domain::comment::ThreadRepository;
use crate::domain::provider_lifecycle::ProviderKind;
use crate::domain::provider_lifecycle::ScopedProviderLifecycleEvent;
use crate::domain::terminal_surface::entities::TerminalProgramStatuses;
use crate::domain::workflow::ReceivedProviderStop;
use crate::domain::workspace_tree::WorkspaceIdentity;
use crate::usecase::workspace_state::session_tabs::SessionTabsUsecase;

use super::agent_session_lifecycle_error::map_session_error;
use super::AgentSessionLifecycleUsecaseError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentSessionUsecaseError {
    Store(crate::domain::failure::StorageFailure),
    NotFound,
    InvalidOperation,
    Conflict,
    ProviderSessionAlreadyOwned { agent_session_id: String },
    Unavailable,
    Corrupt,
}

/// Thread を Session へ送る操作の失敗。
#[derive(Debug)]
pub(crate) enum SendThreadUsecaseError {
    Session(AgentSessionUsecaseError),
    SessionNotFound,
    Thread(crate::domain::comment::Error),
    Send(AgentSessionSendThreadError),
}

pub(crate) struct AgentSessionCreateRequest {
    pub(crate) agent_session_id: String,
    pub(crate) workspace: WorkspaceIdentity,
    pub(crate) worktree_path: String,
    pub(crate) provider: ProviderKind,
    /// provider を起動するときの model と権限。AgentSession が持ち、最初の起動も会話の再開もこの値で行う。
    pub(crate) launch_options: crate::domain::agent_session::ProviderLaunchOptions,
    pub(crate) tree_location: crate::domain::agent_session::aggregates::AgentSessionTreeLocation,
    pub(crate) admit_initial_instruction: bool,
}

pub struct AgentSessionActivityObservation {
    pub outcome: AgentSessionMutationOutcome,
    pub(crate) worktree_path: String,
}

pub(crate) struct ProgramStatusSession {
    pub(crate) workspace: WorkspaceIdentity,
    pub(crate) worktree_path: String,
    pub(crate) provider: ProviderKind,
}

#[derive(Default)]
struct ProgramStatusObservation {
    session: Option<Arc<ProgramStatusSession>>,
    reflected: ReflectedProgramStatuses,
}

/// Session の操作に必要な取得、排他、ドメイン処理を調整する。
pub struct AgentSessionUsecase {
    repository: Arc<dyn AgentSessionRepository>,
    operation_locks: Mutex<HashMap<String, Weak<AsyncMutex<()>>>>,
    threads: Arc<dyn ThreadRepository>,
    service: AgentSessionService,
    session_tabs: SessionTabsUsecase,
    openings: Arc<parking_lot::Mutex<AgentSessionOpenings<AgentSessionLifecycleUsecaseError>>>,
    /// SessionConnections::inherit は同じ定義と作業場所への引き継ぎだけを許す。
    /// 記録先の NodeExecution は変わるので保持しない。
    program_statuses: parking_lot::Mutex<HashMap<String, ProgramStatusObservation>>,
}

impl AgentSessionUsecase {
    /// Session と Thread の取得先、Session への送信サービス、および Session の事実に追従させるタブ配置を持つ。
    pub(crate) fn new(
        repository: Arc<dyn AgentSessionRepository>,
        threads: Arc<dyn ThreadRepository>,
        service: AgentSessionService,
        session_tabs: SessionTabsUsecase,
    ) -> Self {
        Self {
            repository,
            operation_locks: Mutex::new(HashMap::new()),
            threads,
            service,
            session_tabs,
            openings: Arc::default(),
            program_statuses: parking_lot::Mutex::default(),
        }
    }

    /// AgentSession `agent_session_id` を使える状態にする試みを、始めるかを決める
    /// （`AgentSessionOpenings::begin`）。始めると決まったら、その試みを返す。
    ///
    /// サーバが AgentSession を使える状態にする試みの記録は、この usecase が持ち、この usecase のメソッド
    /// だけが変える。試みの開始、取り消し、結末は `AgentSessionOpeningUsecase` が、後を継ぐ Session の起動は
    /// `AgentSessionLaunchUsecase` が、ここへ知らせる。Session に起きた事実は、この usecase が保存したときに
    /// 反映する。
    pub(crate) fn begin_opening(&self, agent_session_id: &str) -> Option<AgentSessionOpeningTrial> {
        self.openings.lock().begin(agent_session_id)
    }

    /// 始めた試み `trial` を、走らせずに取り消す（`AgentSessionOpenings::abandon`）。
    pub(crate) fn abandon_opening(&self, trial: &AgentSessionOpeningTrial) {
        self.openings.lock().abandon(trial);
    }

    /// 始めた試み `trial` を、走らせてよいかを返す（`AgentSessionOpenings::start`）。
    #[must_use]
    pub(crate) fn start_opening(&self, trial: &AgentSessionOpeningTrial) -> bool {
        self.openings.lock().start(trial)
    }

    /// AgentSession `agent_session_id` を、利用者が使えるかを返す（`AgentSessionOpenings::access`）。
    pub(crate) fn opening_access(
        &self,
        agent_session_id: &str,
        availability: AgentSessionAvailability,
    ) -> AgentSessionAccess<AgentSessionLifecycleUsecaseError> {
        self.openings.lock().access(agent_session_id, availability)
    }

    /// 試み `trial` の手順の結末 `result` を記録する（`AgentSessionOpenings::conclude`）。
    ///
    /// 記録が、預かっていた停止の事実を返したら、その事実にタブ配置を追従させ、追従できたかを記録に返す
    /// （`AgentSessionOpenings::settle_withheld_exit`）。Session の操作の排他を取れなかったときは、
    /// 追従させずに、排他の失敗を、追従できなかった理由として返す。
    /// 結末を記録してから、追従できたかを返すまでを、Session の操作の排他のなかで行う。そのあいだに、
    /// Session の再開と停止が記録されないようにするためである。
    /// 預かっていた停止の事実が無ければ、排他を取れなくても、結末は `result` のまま記録する。
    pub(crate) async fn conclude_opening(
        &self,
        trial: &AgentSessionOpeningTrial,
        result: Result<
            AgentSessionOpenOutcome,
            AgentSessionOpenFailure<AgentSessionLifecycleUsecaseError>,
        >,
    ) {
        let operation = self.lock_operation(trial.agent_session_id()).await;
        let Some(withheld) = self.openings.lock().conclude(trial, result) else {
            return;
        };
        let delivered = match &operation {
            Ok(_) => self.follow_withheld_exit(&withheld).await,
            Err(error) => Err(map_session_error(error.clone())),
        };
        self.openings
            .lock()
            .settle_withheld_exit(withheld, delivered);
    }

    /// 試み `trial` の手順が、失敗 `failure` で終わったことを記録する（`AgentSessionOpenings::fail`）。
    pub(crate) fn fail_opening(
        &self,
        trial: &AgentSessionOpeningTrial,
        failure: AgentSessionLifecycleUsecaseError,
    ) {
        self.openings.lock().fail(trial, failure);
    }

    /// 起動する Session が後を継いだ attempt の Session `candidates` のうち、試みの記録が在るものを返す
    /// （`AgentSessionOpenings::predecessors`）。
    pub(crate) fn opening_predecessors(&self, candidates: &[String]) -> Vec<String> {
        self.openings.lock().predecessors(candidates)
    }

    /// AgentSession `predecessors` の後を継ぐ Session が起動したことを、試みの記録に反映する
    /// （`AgentSessionOpenings::successor_started`）。
    pub(crate) fn successor_started(&self, predecessors: &[String]) {
        self.openings.lock().successor_started(predecessors);
    }

    /// 指定した Session に Thread の内容を一つの指示として送る。
    ///
    /// 成功は、指示を会話に入力したか、provider の画面が入力を受け付けた時点で入力するように
    /// 預けたことを表す（`AgentSessionService::send_thread`）。預けた指示は、入力する前にプロセスが
    /// 終わると、入力されない。
    pub(crate) async fn send_thread(
        &self,
        session_id: &str,
        thread_ids: Vec<String>,
        releash_alias: &str,
    ) -> Result<(), SendThreadUsecaseError> {
        let _operation = self
            .lock_operation(session_id)
            .await
            .map_err(SendThreadUsecaseError::Session)?;
        let session = self
            .find(session_id)
            .await
            .map_err(SendThreadUsecaseError::Session)?
            .ok_or(SendThreadUsecaseError::SessionNotFound)?;
        let repository = Arc::clone(&self.threads);
        let workspace = session.session().workspace().clone();
        let threads = crate::usecase::comment::blocking(move || {
            repository.find_by_ids(&workspace, &thread_ids)
        })
        .await
        .map_err(SendThreadUsecaseError::Thread)?;
        self.service
            .send_thread(session.session(), threads, releash_alias)
            .map_err(SendThreadUsecaseError::Send)
    }

    pub async fn lock_operation(
        &self,
        agent_session_id: &str,
    ) -> Result<OwnedMutexGuard<()>, AgentSessionUsecaseError> {
        let lock = {
            let mut locks = self
                .operation_locks
                .lock()
                .map_err(|_| AgentSessionUsecaseError::Corrupt)?;
            locks.retain(|_, lock| lock.strong_count() > 0);
            if let Some(lock) = locks.get(agent_session_id).and_then(Weak::upgrade) {
                lock
            } else {
                let lock = Arc::new(AsyncMutex::new(()));
                locks.insert(agent_session_id.to_string(), Arc::downgrade(&lock));
                lock
            }
        };
        Ok(lock.lock_owned().await)
    }

    pub async fn create(
        &self,
        agent_session_id: &str,
        workspace: WorkspaceIdentity,
        worktree_path: &str,
        provider: ProviderKind,
        tree_location: crate::domain::agent_session::aggregates::AgentSessionTreeLocation,
        caller_request_id: &str,
    ) -> Result<VersionedAgentSession, AgentSessionUsecaseError> {
        let session = AgentSession::create(
            agent_session_id,
            workspace,
            worktree_path,
            provider,
            Default::default(),
            tree_location,
        )
        .map_err(|_| AgentSessionUsecaseError::InvalidOperation)?;
        self.repository
            .create(session, caller_request_id)
            .await
            .map_err(map_repository_error)
    }

    /// AgentSession を作り、provider の lifecycle の事実と一緒に保存する。
    ///
    /// workflow の Node の AgentSession では、用意した Session の値
    /// （`AgentSession::prepared_node_session`）を、保存した AgentSession と一緒に返す。
    /// この値は、最初の指示を受け付ける前に作る。受け付けた後の AgentSession からは作れないからである。
    /// workflow の Node の AgentSession でなければ、値は None である。
    pub(crate) async fn create_with_lifecycle_events(
        &self,
        request: AgentSessionCreateRequest,
        lifecycle_events: Vec<ScopedProviderLifecycleEvent>,
        caller_request_id: &str,
    ) -> Result<
        (
            VersionedAgentSession,
            Option<crate::domain::workflow::PreparedNodeSession>,
        ),
        AgentSessionUsecaseError,
    > {
        let mut session = AgentSession::create(
            &request.agent_session_id,
            request.workspace,
            &request.worktree_path,
            request.provider,
            request.launch_options,
            request.tree_location,
        )
        .map_err(|_| AgentSessionUsecaseError::InvalidOperation)?;
        let prepared_node = session.prepared_node_session();
        if request.admit_initial_instruction {
            session
                .admit_initial_instruction()
                .map_err(|_| AgentSessionUsecaseError::InvalidOperation)?;
        }
        let created = self
            .repository
            .create_with_lifecycle_events(session, lifecycle_events, caller_request_id)
            .await
            .map_err(map_repository_error)?;
        Ok((created, prepared_node))
    }

    pub async fn find(
        &self,
        agent_session_id: &str,
    ) -> Result<Option<VersionedAgentSession>, AgentSessionUsecaseError> {
        self.repository
            .find(agent_session_id)
            .await
            .map_err(map_repository_error)
    }

    pub async fn associate_provider_session(
        &self,
        agent_session_id: &str,
        provider_session_id: &str,
        transcript_ref: Option<&str>,
        caller_request_id: &str,
    ) -> Result<VersionedAgentSession, AgentSessionUsecaseError> {
        let session = self
            .prepare_provider_session_association(
                agent_session_id,
                provider_session_id,
                transcript_ref,
            )
            .await?;
        self.save_if_changed(session, caller_request_id).await
    }

    pub(crate) async fn prepare_provider_session_association(
        &self,
        agent_session_id: &str,
        provider_session_id: &str,
        transcript_ref: Option<&str>,
    ) -> Result<VersionedAgentSession, AgentSessionUsecaseError> {
        let mut session = self
            .repository
            .find(agent_session_id)
            .await
            .map_err(map_repository_error)?
            .ok_or(AgentSessionUsecaseError::NotFound)?;
        session
            .session_mut()
            .associate_provider_session(provider_session_id, transcript_ref)
            .map_err(|_| AgentSessionUsecaseError::InvalidOperation)?;
        Ok(session)
    }

    pub async fn observe_process_exit(
        &self,
        agent_session_id: &str,
        exit_code: Option<i32>,
        caller_request_id: &str,
    ) -> Result<AgentSessionProcessExitOutcome, AgentSessionUsecaseError> {
        let mut session = self.required(agent_session_id).await?;
        let outcome = session
            .session_mut()
            .observe_provider_process_exit(exit_code);
        self.save_if_changed(session, caller_request_id).await?;
        Ok(outcome)
    }

    pub async fn observe_activity(
        &self,
        agent_session_id: &str,
        activity: AgentSessionActivity,
        caller_request_id: &str,
    ) -> Result<AgentSessionActivityObservation, AgentSessionUsecaseError> {
        let recording = self
            .repository
            .find_for_activity(agent_session_id)
            .await
            .map_err(map_repository_error)?
            .ok_or(AgentSessionUsecaseError::NotFound)?;
        self.record_activity(recording, activity, caller_request_id)
            .await
    }

    /// 読んだ `recording` に、活動 `activity` の観測を受け付けさせ、受け付けた観測を保存する。
    async fn record_activity(
        &self,
        recording: SessionActivityRecording,
        activity: AgentSessionActivity,
        caller_request_id: &str,
    ) -> Result<AgentSessionActivityObservation, AgentSessionUsecaseError> {
        let worktree_path = recording.workspace().as_str().to_string();
        let outcome = match recording.observe(activity) {
            Some(observation) => {
                self.repository
                    .save_activity(observation, caller_request_id)
                    .await
                    .map_err(map_repository_error)?;
                AgentSessionMutationOutcome::Applied
            }
            None => AgentSessionMutationOutcome::AlreadyApplied,
        };
        Ok(AgentSessionActivityObservation {
            outcome,
            worktree_path,
        })
    }

    pub(crate) async fn program_status_session(
        &self,
        id: &str,
    ) -> Result<Option<Arc<ProgramStatusSession>>, AgentSessionUsecaseError> {
        if let Some(session) = self
            .program_statuses
            .lock()
            .get(id)
            .and_then(|entry| entry.session.clone())
        {
            return Ok(Some(session));
        }
        Ok(self.find(id).await?.map(|stored| {
            let session = stored.session();
            Arc::new(ProgramStatusSession {
                workspace: session.workspace().clone(),
                worktree_path: session.worktree_path().to_owned(),
                provider: session.provider(),
            })
        }))
    }

    /// AgentSession `agent_session_id` の Terminal の記録の版 `version` が、まだ反映し終えていない版か
    /// （`ReflectedProgramStatuses::awaits`）。保存した値は読まない。Session の操作の排他も取らない。
    pub(crate) fn awaits_program_statuses(
        &self,
        agent_session_id: &str,
        version: crate::domain::terminal_surface::TerminalProgramStatusesVersion,
    ) -> bool {
        self.program_statuses
            .lock()
            .get(agent_session_id)
            .map(|entry| entry.reflected)
            .unwrap_or_default()
            .awaits(version)
    }

    /// AgentSession `agent_session_id` の Terminal で、provider が知らせている
    /// 状態の記録 `statuses` を、活動に反映する。呼び出し元が、その Session の操作の排他を取っていること。
    /// `session` は [`Self::program_status_session`] から取得する。
    ///
    /// 反映するかと、記録する活動は、`ReflectedProgramStatuses::reflect` が決める。その AgentSession の
    /// 反映し終えた版の複製に `reflect` を行う。
    /// 活動が返らなかったときは、保存した値を読まず、持っている値を複製に替えて、None を返す。
    /// 活動が返ったときは、その活動を [`Self::observe_activity`] と同じ手順で記録し終えてから、持っている
    /// 値を複製に替えて、記録の結果を返す。
    /// 活動を記録する先の AgentSession が無ければ、何も変えずに None を返す。
    /// 活動の記録に失敗したときは、複製を捨てて失敗を返す。次に呼ぶと、同じ記録をもう一度反映する。
    pub(crate) async fn observe_program_statuses(
        &self,
        agent_session_id: &str,
        session: Arc<ProgramStatusSession>,
        statuses: &TerminalProgramStatuses,
        caller_request_id: &str,
    ) -> Result<Option<AgentSessionActivityObservation>, AgentSessionUsecaseError> {
        let current = self
            .program_statuses
            .lock()
            .get(agent_session_id)
            .map(|entry| entry.reflected)
            .unwrap_or_default();
        let mut reflected = current;
        let observation = match reflected.reflect(session.provider, statuses) {
            Some(activity) => {
                let Some(recording) = self
                    .repository
                    .find_for_activity(agent_session_id)
                    .await
                    .map_err(map_repository_error)?
                else {
                    return Ok(None);
                };
                Some(
                    self.record_activity(recording, activity, caller_request_id)
                        .await?,
                )
            }
            None => None,
        };
        if reflected != current {
            self.program_statuses.lock().insert(
                agent_session_id.to_string(),
                ProgramStatusObservation {
                    session: Some(session),
                    reflected,
                },
            );
        }
        Ok(observation)
    }

    /// AgentSession が Stop `stop` を受領したことを、その AgentSession の反映し終えた Terminal の記録の版に
    /// 伝える（`ReflectedProgramStatuses::stop_received`）。`statuses_before_stop` には、Stop を記録する前に
    /// 読んだ記録を渡す。
    /// 呼び出し元が、その Session の操作の排他を取っていること。
    pub(crate) fn stop_received_after_program_statuses(
        &self,
        stop: &ReceivedProviderStop,
        statuses_before_stop: &TerminalProgramStatuses,
    ) {
        self.program_statuses
            .lock()
            .entry(stop.agent_session_id().to_string())
            .or_default()
            .reflected
            .stop_received(stop, statuses_before_stop);
    }

    pub(crate) async fn stop_for_terminal_execution_tree_node(
        &self,
        agent_session_id: &str,
        node_execution_id: &str,
        caller_request_id: &str,
    ) -> Result<AgentSessionMutationOutcome, AgentSessionUsecaseError> {
        let mut session = self.required(agent_session_id).await?;
        let outcome = session
            .session_mut()
            .stop_for_terminal_execution_tree_node(node_execution_id)
            .map_err(|_| AgentSessionUsecaseError::InvalidOperation)?;
        self.save_if_changed(session, caller_request_id).await?;
        Ok(outcome)
    }

    /// AgentSession が認可した再開 `resume` でプロセスを起こした結果 `result` を、AgentSession に記録する。
    ///
    /// 受け付けるかは `AgentSession::complete_resume` が決める。受け付けないときは
    /// `InvalidOperation` で失敗する。
    pub async fn complete_resume(
        &self,
        agent_session_id: &str,
        resume: &crate::domain::agent_session::aggregates::AuthorizedResume,
        result: AgentSessionRecoveryResult,
        caller_request_id: &str,
    ) -> Result<AgentSessionMutationOutcome, AgentSessionUsecaseError> {
        let mut session = self.required(agent_session_id).await?;
        let outcome = session
            .session_mut()
            .complete_resume(resume, result)
            .map_err(|_| AgentSessionUsecaseError::InvalidOperation)?;
        self.save_if_changed(session, caller_request_id).await?;
        Ok(outcome)
    }

    /// Archive 済みの Session を削除し、その Session のタブを閉じる。Session を使える状態にする試みの記録
    /// （`AgentSessionOpenings::forget`）と、活動に反映し終えた Terminal の記録の版も消す。
    pub async fn delete(
        &self,
        agent_session_id: &str,
        caller_request_id: &str,
    ) -> Result<(), AgentSessionUsecaseError> {
        let session = self.required(agent_session_id).await?;
        let authorization = session
            .session()
            .authorize_delete()
            .map_err(|_| AgentSessionUsecaseError::InvalidOperation)?;
        let removed = session.session().clone();
        self.repository
            .remove(session, authorization, caller_request_id)
            .await
            .map_err(map_repository_error)?;
        self.openings.lock().forget(agent_session_id);
        self.program_statuses.lock().remove(agent_session_id);
        self.close_removed_session_tab(&removed).await;
        Ok(())
    }

    /// 会話を始めずに process が無くなった Session を削除し、その Session のタブを閉じる。Session を使える
    /// 状態にする試みの記録（`AgentSessionOpenings::forget`）と、活動に反映し終えた Terminal の記録の版も
    /// 消す。
    pub async fn garbage_collect(
        &self,
        agent_session_id: &str,
        pty_presence: ManagedPtyPresence,
        caller_request_id: &str,
    ) -> Result<(), AgentSessionUsecaseError> {
        let session = self.required(agent_session_id).await?;
        let authorization = session
            .session()
            .authorize_gc(pty_presence)
            .map_err(|_| AgentSessionUsecaseError::InvalidOperation)?;
        let removed = session.session().clone();
        self.repository
            .remove(session, authorization, caller_request_id)
            .await
            .map_err(map_repository_error)?;
        self.openings.lock().forget(agent_session_id);
        self.program_statuses.lock().remove(agent_session_id);
        self.close_removed_session_tab(&removed).await;
        Ok(())
    }

    /// 続きの指示 `continuation` の受理を、その宛先の AgentSession に記録する。
    ///
    /// 受理するかは `AgentSession::admit_continuation` が決める。受理しないときは
    /// `InvalidOperation` で失敗する。
    pub async fn admit_continuation(
        &self,
        continuation: &crate::domain::workflow::entities::workflow_execution::SessionContinuation,
    ) -> Result<AgentSessionInitialInstructionOutcome, AgentSessionUsecaseError> {
        let agent_session_id = continuation.session_id();
        let mut session = self.required(agent_session_id).await?;
        let outcome = session
            .session_mut()
            .admit_continuation(continuation)
            .map_err(|_| AgentSessionUsecaseError::InvalidOperation)?;
        self.save_if_changed(session, &continuation.request_id())
            .await?;
        Ok(outcome)
    }

    async fn required(
        &self,
        agent_session_id: &str,
    ) -> Result<VersionedAgentSession, AgentSessionUsecaseError> {
        self.find(agent_session_id)
            .await?
            .ok_or(AgentSessionUsecaseError::NotFound)
    }

    /// 未保存の事実があれば Session を保存し、保存した事実にタブ配置を追従させる。
    async fn save_if_changed(
        &self,
        session: VersionedAgentSession,
        caller_request_id: &str,
    ) -> Result<VersionedAgentSession, AgentSessionUsecaseError> {
        if session.session().uncommitted_events().is_empty() {
            return Ok(session);
        }
        let events = session.session().uncommitted_events().to_vec();
        let saved = self
            .repository
            .save(session, caller_request_id)
            .await
            .map_err(map_repository_error)?;
        self.follow_in_session_tabs(saved.session(), &events).await;
        Ok(saved)
    }

    /// 保存した事実にタブ配置を追従させる。追従の失敗は警告として記録し、Session の操作を失敗にしない。
    /// 事実は、先に試みの記録に反映する（`AgentSessionOpenings::observe`）。追従させるのは、記録が返した
    /// 事実である。記録が預かった停止の事実は、試みの結末で追従させる（[`Self::conclude_opening`]）。
    async fn follow_in_session_tabs(
        &self,
        session: &AgentSession,
        events: &[AgentSessionLifecycleEvent],
    ) {
        let events = self.openings.lock().observe(session.id(), events);
        if let Err(error) = self.session_tabs.follow_session(session, &events).await {
            log::warn!(
                "failed to follow AgentSession '{}' facts in the Session tabs: {error:?}",
                session.id()
            );
        }
    }

    /// 試みの記録が返した、預かっていた停止の事実 `withheld` に、タブ配置を追従させる。
    /// 事実は、試みの記録に通さない。記録が、渡すと決めて返した事実だからである。
    async fn follow_withheld_exit(
        &self,
        withheld: &AgentSessionWithheldExit,
    ) -> Result<(), AgentSessionLifecycleUsecaseError> {
        let session = self
            .required(withheld.agent_session_id())
            .await
            .map_err(map_session_error)?;
        self.session_tabs
            .follow_session(session.session(), std::slice::from_ref(withheld.exit()))
            .await
            .map_err(AgentSessionLifecycleUsecaseError::SessionTabs)
    }

    /// 削除した Session のタブを閉じる。失敗は警告として記録し、Session の削除を失敗にしない。
    async fn close_removed_session_tab(&self, session: &AgentSession) {
        if let Err(error) = self.session_tabs.remove_session(session).await {
            log::warn!(
                "failed to close the Session tab of removed AgentSession '{}': {error:?}",
                session.id()
            );
        }
    }
}

fn map_repository_error(error: AgentSessionRepositoryError) -> AgentSessionUsecaseError {
    match error {
        AgentSessionRepositoryError::Conflict => AgentSessionUsecaseError::Conflict,
        AgentSessionRepositoryError::ProviderSessionAlreadyOwned { agent_session_id } => {
            AgentSessionUsecaseError::ProviderSessionAlreadyOwned { agent_session_id }
        }
        AgentSessionRepositoryError::InvalidRequest => AgentSessionUsecaseError::InvalidOperation,
        AgentSessionRepositoryError::Store(kind) => AgentSessionUsecaseError::Store(kind),
        AgentSessionRepositoryError::Corrupt => AgentSessionUsecaseError::Corrupt,
        AgentSessionRepositoryError::Unavailable => AgentSessionUsecaseError::Unavailable,
    }
}

#[cfg(test)]
#[path = "usecase_test.rs"]
mod usecase_tests;
