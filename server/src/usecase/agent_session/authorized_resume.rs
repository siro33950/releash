//! AgentSession が認可した再開で、プロセスを起こして、結果を AgentSession に記録する手順。
//!
//! Terminal を開いたときの再開（`AgentSessionLifecycleUsecase`）と、履歴から選んだ会話の起動
//! （`AgentSessionLaunchUsecase`）が、どちらもこの手順を通す。provider の lifecycle の登録、起動の準備、
//! プロセスの起動、結果の記録、失敗したときの後始末を、ここだけが持つ。

use crate::domain::agent_session::aggregates::{AgentSessionRecoveryResult, AuthorizedResume};
use crate::domain::agent_session::{
    ProviderAgentLaunchGateway, ProviderAgentTerminalGateway, ProviderAvailabilityReader,
    ProviderLaunchTarget,
};
use crate::domain::provider_lifecycle::{
    ArmedProviderLifecycle, ProviderLifecycleScope, ProviderLifecycleSlotId,
};
use crate::domain::terminal_surface::TerminalSurfaceOwner;
use crate::usecase::provider_lifecycle::{ProviderHookHealthUsecase, ProviderLifecycleUsecase};

use super::agent_session_lifecycle_error::{
    map_lifecycle_error, map_session_error, AgentSessionLifecycleUsecaseError,
};
use super::AgentSessionUsecase;

/// 画面を伴わずに AgentSession のプロセスを起こすときの、Terminal の行数と桁数。
/// workflow が Session を起こすときと、実行木に頼らずに起こすときが使う。値を書くのは、ここだけである。
pub(crate) const RESUMED_TERMINAL_ROWS: u16 = 24;
pub(crate) const RESUMED_TERMINAL_COLS: u16 = 80;

/// 認可済みの再開の結果。
#[derive(Debug)]
pub(super) enum AuthorizedResumeOutcome {
    /// プロセスを起こして、起こしたことを AgentSession に記録した。
    Resumed,
    /// プロセスを起こせなかった。後始末と、起こせなかったことの記録は済んでいる。中身は、起こせなかった理由。
    NotSpawned(AgentSessionLifecycleUsecaseError),
}

/// 認可済みの再開を実行する手順と、その手順が使うもの。
///
/// 呼び出す usecase が、自分の持つものを貸して作る。
pub(super) struct AuthorizedResumeLaunch<'a> {
    pub(super) sessions: &'a AgentSessionUsecase,
    pub(super) lifecycle: &'a ProviderLifecycleUsecase,
    pub(super) launch_gateway: &'a dyn ProviderAgentLaunchGateway,
    pub(super) availability: &'a dyn ProviderAvailabilityReader,
    pub(super) terminal: &'a dyn ProviderAgentTerminalGateway,
    pub(super) hook_health: &'a ProviderHookHealthUsecase,
}

impl AuthorizedResumeLaunch<'_> {
    /// 認可済みの再開 `resume`（`AgentSession::resume_launch`）でプロセスを起こし、結果を AgentSession に記録する。
    ///
    /// 起動先の AgentSession は、`resume` が持つ ID から引く。provider、作業場所、Terminal の持ち主は、
    /// その AgentSession の値である。別の AgentSession が認可した再開と、起動先を組み合わせられない。
    /// `slot_id` は、provider の lifecycle を登録する slot の ID である。
    /// プロセスを起こせなかったときは、後始末をして、起こせなかったことを AgentSession に記録
    /// （`AgentSessionRecoveryResult::Failed`）してから、起こせなかった理由を `NotSpawned` に入れて返す。
    /// 失敗にしない。起こせなかったときに何をするかは、呼び出し元が決める。
    /// 起こした後で、起こしたこと（`AgentSessionRecoveryResult::Succeeded`）を記録できなかったときは、
    /// 起こしたプロセスを止めて後始末をしてから、記録の失敗で失敗する。
    /// 後始末か、起こせなかったことの記録が失敗したときは、その失敗で失敗する。
    /// 成功の記録には `caller_request_id` を、ほかの記録には、それに接尾辞を足した ID を使う。
    pub(super) async fn run(
        &self,
        resume: &AuthorizedResume,
        slot_id: ProviderLifecycleSlotId,
        rows: u16,
        cols: u16,
        caller_request_id: &str,
    ) -> Result<AuthorizedResumeOutcome, AgentSessionLifecycleUsecaseError> {
        let agent_session_id = resume.agent_session_id();
        let spawned = self
            .spawn(resume, slot_id, rows, cols, caller_request_id)
            .await;
        let owner = match spawned {
            Ok(Ok(owner)) => owner,
            Ok(Err(error)) => {
                self.record_not_spawned(resume, caller_request_id).await?;
                return Ok(AuthorizedResumeOutcome::NotSpawned(error));
            }
            Err(error) => {
                self.record_not_spawned(resume, caller_request_id).await?;
                return Err(error);
            }
        };
        if let Err(error) = self
            .sessions
            .complete_resume(
                agent_session_id,
                resume,
                AgentSessionRecoveryResult::Succeeded,
                caller_request_id,
            )
            .await
            .map_err(map_session_error)
        {
            self.rollback_spawned(owner, agent_session_id).await?;
            return Err(error);
        }
        Ok(AuthorizedResumeOutcome::Resumed)
    }

    /// プロセスを起こせなかったことを、AgentSession に記録する。
    async fn record_not_spawned(
        &self,
        resume: &AuthorizedResume,
        caller_request_id: &str,
    ) -> Result<(), AgentSessionLifecycleUsecaseError> {
        self.sessions
            .complete_resume(
                resume.agent_session_id(),
                resume,
                AgentSessionRecoveryResult::Failed,
                &format!("{caller_request_id}.failed"),
            )
            .await
            .map(|_| ())
            .map_err(map_session_error)
    }

    /// 起動先の AgentSession を読み、provider の lifecycle を登録する。まだ何も起こしていない。
    async fn arm(
        &self,
        agent_session_id: &str,
        slot_id: ProviderLifecycleSlotId,
    ) -> Result<
        (
            crate::domain::agent_session::repository::VersionedAgentSession,
            crate::domain::agent_session::aggregates::ResolvedProviderExecutable,
            ArmedProviderLifecycle,
        ),
        AgentSessionLifecycleUsecaseError,
    > {
        let session = self
            .sessions
            .find(agent_session_id)
            .await
            .map_err(map_session_error)?
            .ok_or(AgentSessionLifecycleUsecaseError::NotFound)?;
        let executable = self
            .availability
            .resolved_executable(session.session().provider())
            .ok_or(AgentSessionLifecycleUsecaseError::ProviderUnavailable)?;
        let scope = ProviderLifecycleScope::new(agent_session_id)
            .map_err(|_| AgentSessionLifecycleUsecaseError::InvalidOperation)?;
        self.lifecycle
            .release_scope(&scope)
            .await
            .map_err(map_lifecycle_error)?;
        let armed = self
            .lifecycle
            .arm(slot_id, session.session().provider(), scope)
            .await
            .map_err(map_lifecycle_error)?;
        Ok((session, executable, armed))
    }

    /// `resume` の起動の内容でプロセスを起こし、起こした Terminal の持ち主を返す。
    ///
    /// 起こせなかったときは、後始末をしてから、起こせなかった理由を内側の `Err` で返す。
    /// 後始末が失敗したときは、その失敗を外側の `Err` で返す。
    async fn spawn(
        &self,
        resume: &AuthorizedResume,
        slot_id: ProviderLifecycleSlotId,
        rows: u16,
        cols: u16,
        caller_request_id: &str,
    ) -> Result<
        Result<TerminalSurfaceOwner, AgentSessionLifecycleUsecaseError>,
        AgentSessionLifecycleUsecaseError,
    > {
        let agent_session_id = resume.agent_session_id();
        let (session, executable, armed) = match self.arm(agent_session_id, slot_id).await {
            Ok(armed) => armed,
            Err(error) => return Ok(Err(error)),
        };
        let session = session.session();
        let prepared = match ProviderLaunchTarget::new(&armed, session)
            .map_err(|_| AgentSessionLifecycleUsecaseError::Corrupt)
            .and_then(|target| {
                self.launch_gateway
                    .prepare(&target, executable, resume.launch().clone())
                    .map_err(AgentSessionLifecycleUsecaseError::Launch)
            }) {
            Ok(prepared) => prepared,
            Err(error) => {
                self.cleanup_unspawned(agent_session_id).await?;
                return Ok(Err(error));
            }
        };
        if let Err(error) = self
            .hook_health
            .record_launch_with_warning(
                session.provider(),
                armed.slot_id().as_str(),
                None,
                &format!("{caller_request_id}.hook-launch"),
            )
            .await
        {
            log::warn!(
                "failed to persist Provider Hook launch health without blocking AgentSession resume: {error:?}"
            );
        }
        let initial_hook_warning = prepared.initial_hook_warning();
        let owner = session.terminal_surface_owner();
        if let Err(error) =
            self.terminal
                .spawn(owner.clone(), session.worktree_path(), prepared, rows, cols)
        {
            self.rollback_spawned(owner, agent_session_id).await?;
            return Ok(Err(AgentSessionLifecycleUsecaseError::Terminal(error)));
        }
        if let Some(warning) = initial_hook_warning {
            if let Err(error) = self
                .hook_health
                .record_unavailable(
                    session.provider(),
                    armed.slot_id().as_str(),
                    warning,
                    &format!("{caller_request_id}.hook-initial-warning"),
                )
                .await
            {
                log::warn!(
                    "failed to persist initial Provider Hook warning without blocking AgentSession resume: {error:?}"
                );
            }
        }
        Ok(Ok(owner))
    }

    async fn rollback_spawned(
        &self,
        owner: TerminalSurfaceOwner,
        agent_session_id: &str,
    ) -> Result<(), AgentSessionLifecycleUsecaseError> {
        let terminal_result = self
            .terminal
            .stop_preserving_checkpoint(&owner)
            .map_err(AgentSessionLifecycleUsecaseError::Terminal);
        let cleanup_result = self.cleanup_unspawned(agent_session_id).await;
        terminal_result?;
        cleanup_result
    }

    async fn cleanup_unspawned(
        &self,
        agent_session_id: &str,
    ) -> Result<(), AgentSessionLifecycleUsecaseError> {
        let lifecycle_result = release_launch_binding(self.lifecycle, agent_session_id).await;
        let launch_result = self
            .launch_gateway
            .cleanup(agent_session_id)
            .map_err(AgentSessionLifecycleUsecaseError::Launch);
        lifecycle_result?;
        launch_result
    }
}

/// AgentSession `agent_session_id` の起動が登録した、provider の lifecycle の scope を解放する。
pub(super) async fn release_launch_binding(
    lifecycle: &ProviderLifecycleUsecase,
    agent_session_id: &str,
) -> Result<(), AgentSessionLifecycleUsecaseError> {
    let scope = ProviderLifecycleScope::new(agent_session_id)
        .map_err(|_| AgentSessionLifecycleUsecaseError::Corrupt)?;
    lifecycle
        .release_scope(&scope)
        .await
        .map(|_| ())
        .map_err(map_lifecycle_error)
}
