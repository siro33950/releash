//! 集約の候補を、読んだ版を指定して追記する手順。

use super::{execution_not_found, CommandAdmission, ExecutionProgressUsecase};
use crate::domain::workflow::entities::workflow_execution::{
    ExecutionTree, NewlyTerminalSession, TransitionOutcome,
};
use crate::domain::workflow::{
    ExecutionTreeId, ExecutionTreeRevision, PendingNodeFact, WorkflowError,
};
use crate::usecase::workflow::control_plane::WorkflowControlPlaneCommit;

/// 版 `revision` で読んだ実行木 `snapshot_before` から作った候補 `candidate` と、追記する事実。
#[derive(Clone)]
pub(super) struct CommitCandidate<'a> {
    pub(super) execution_id: &'a str,
    pub(super) revision: ExecutionTreeRevision,
    pub(super) snapshot_before: &'a ExecutionTree,
    pub(super) candidate: &'a ExecutionTree,
    pub(super) transition_outcome: TransitionOutcome,
    pub(super) facts: &'a [PendingNodeFact],
}

/// 版 `revision` で読んだ実行木に追記する必須事実。
pub(super) struct RequiredEventCommit<'a> {
    pub(super) execution_id: &'a str,
    pub(super) revision: ExecutionTreeRevision,
    pub(super) snapshot_before: &'a ExecutionTree,
    pub(super) candidate: &'a ExecutionTree,
    pub(super) required_facts: &'a [PendingNodeFact],
    /// 追記が技術的な失敗で終わったときに、失敗の文言の先頭に足す、操作を示す文言。
    pub(super) append_error_context: &'a str,
}

impl ExecutionProgressUsecase {
    /// 制御面の操作が作った候補を記録する。
    ///
    /// 事実が NodeExecution の新しい attempt を始めるなら、実行木の起動と止める処理と排他にしてから記録する。
    /// 記録した実行木の worktree の path を返す。
    /// 記録の前に実行木が読んだときの版から進んでいたら `WorkflowError::Conflict` で失敗する。
    pub(crate) async fn commit(
        &self,
        commit: &WorkflowControlPlaneCommit,
    ) -> Result<String, WorkflowError> {
        let activation_gate = if PendingNodeFact::starts_new_attempt(&commit.facts) {
            Some(self.activation_gate(&commit.execution_id).await)
        } else {
            None
        };
        let _activation_guard = match &activation_gate {
            Some(gate) => Some(gate.lock.lock().await),
            None => None,
        };
        self.commit_candidate(CommitCandidate {
            execution_id: &commit.execution_id,
            revision: commit.revision,
            snapshot_before: &commit.before,
            candidate: &commit.after,
            transition_outcome: commit.transition_outcome.clone(),
            facts: &commit.facts,
        })
        .await
    }

    pub(super) async fn commit_candidate(
        &self,
        commit: CommitCandidate<'_>,
    ) -> Result<String, WorkflowError> {
        self.retrying
            .stage(
                crate::usecase::failure::FailureKey::new("workflow_runtime", commit.execution_id),
                crate::common::retry::RetryBackoff::CONFLICT,
                |_| self.commit_candidate_once(commit.clone()),
            )
            .await
    }

    async fn commit_candidate_once(
        &self,
        commit: CommitCandidate<'_>,
    ) -> Result<String, WorkflowError> {
        let commit_lock = self.commit_lock(commit.execution_id).await;
        let _commit_guard = commit_lock.lock().await;
        self.commit_candidate_locked(commit).await
    }

    pub(super) async fn commit_admitted(
        &self,
        admission: &CommandAdmission<'_>,
        commit: CommitCandidate<'_>,
    ) -> Result<Option<String>, WorkflowError> {
        self.retrying
            .stage(
                crate::usecase::failure::FailureKey::new("workflow_runtime", commit.execution_id),
                crate::common::retry::RetryBackoff::CONFLICT,
                |_| async {
                    let commit_lock = self.commit_lock(commit.execution_id).await;
                    let _commit_guard = commit_lock.lock().await;
                    if !admission.admits().await {
                        return Ok(None);
                    }
                    self.commit_candidate_locked(commit.clone()).await.map(Some)
                },
            )
            .await
    }

    async fn commit_candidate_locked(
        &self,
        commit: CommitCandidate<'_>,
    ) -> Result<String, WorkflowError> {
        let CommitCandidate {
            execution_id,
            revision,
            snapshot_before,
            candidate,
            transition_outcome,
            facts,
        } = commit;
        let worktree_path = candidate.worktree_path.clone();
        let stopped_sessions =
            candidate.admit_recorded_transition(snapshot_before, &transition_outcome, facts)?;
        let id = ExecutionTreeId::parse(execution_id)
            .ok_or_else(|| execution_not_found(execution_id))?;
        let presences = snapshot_before
            .retry_process_targets(facts)
            .map(|node| {
                crate::usecase::workflow::read_process_presence(
                    self.processes.as_ref(),
                    snapshot_before,
                    Some(node),
                )
                .map(|presence| (node.id.clone(), presence))
            })
            .collect::<Result<std::collections::HashMap<_, _>, WorkflowError>>()?;
        snapshot_before.admit_retry_facts(facts, &presences)?;
        self.trees.append(&id, revision, facts).await?;
        self.spawn_session_stops(stopped_sessions).await;
        Ok(worktree_path)
    }

    /// 記録した後に終わった AgentSession を、AgentSession ごとの detached task で止める。
    ///
    /// provider Stop 受理経路は同一 AgentSession の operation lock と provider
    /// lifecycle slot lock を保持したまま commit するため、AgentSession の停止を
    /// 同じ call stack で実行すると lock を再取得して deadlock する。
    /// task が終わったことを知らせる受け口を、AgentSession の ID で控える。同じ AgentSession を引き継ぐ
    /// 次の呼び出しと、Session の再開が、止める処理の終わりを待つためである（[`Self::wait_session_stop`]）。
    /// task は、送り口を持ち、終わるときに手放す。受け口は、送り口が手放されたことで、終わったと知る。
    /// 控えるのは順序のためで、止める処理の結果は控えない。終わった task の受け口は、ここで取り除く。
    /// 同じ AgentSession を止める task は、同時に 1 つである。AgentSession をいま使っている NodeExecution が
    /// 終わるのは 1 度で、次の NodeExecution は、その task を待ってから AgentSession を引き継ぐ。
    async fn spawn_session_stops(&self, stops: Vec<NewlyTerminalSession>) {
        if stops.is_empty() {
            return;
        }
        let mut running = self.session_stops.lock().await;
        running.retain(|_, finished| finished.has_changed().is_ok());
        for stop in stops {
            let (stopping, finished) = tokio::sync::watch::channel(());
            running.insert(stop.agent_session_id.clone(), finished);
            let sessions = self.sessions.clone();
            let session_id = stop.agent_session_id.clone();
            let task = tokio::spawn(stop_sessions(sessions, vec![stop]));
            tokio::spawn(async move {
                let _stopping = stopping;
                let _ = crate::common::telemetry::warn_on_failure(
                    task,
                    "Stopping AgentSession",
                    &session_id,
                    |_| true,
                )
                .await;
            });
        }
    }

    /// AgentSession `session_id` を止める task（[`Self::spawn_session_stops`]）が動いていれば、
    /// 終わるのを待つ。動いていなければ、何も待たない。
    ///
    /// 決めるのは順序だけである。止める処理と、同じ AgentSession を引き継ぐ次の呼び出しを、同時に進めない。
    /// 止める処理が成功したかは、次の呼び出しの前提にしない。止める処理は前の呼び出しの後始末で、
    /// その失敗は、止める task が記録する。止められなかったプロセスが居れば、次の呼び出しは、
    /// 利用者が Terminal を開いて起こしたプロセスと同じく、そのプロセスに今回の指示を渡す
    /// （`ExecutionTree::inherited_session_start`）。
    /// Session の再開（`WorkflowRuntimeUsecase::resume_session`）も、新しい attempt に置き換えたときに、
    /// 戻る前に、これで待つ。置き換えた AgentSession の停止を、再開の操作が戻る前に記録させるためである。
    /// 同じ task を、いくつの呼び出しが待ってもよい。待つ側は、受け口の写しを取って待ち、控えを
    /// 取り除かない。どの呼び出しも、task が終わるまで進まない。
    pub(crate) async fn wait_session_stop(&self, session_id: &str) {
        let finished = self.session_stops.lock().await.get(session_id).cloned();
        if let Some(mut finished) = finished {
            while finished.changed().await.is_ok() {}
        }
    }

    /// 読んだときの版を指定して必須事実を追記し、実行木の worktree の path を返す。
    ///
    /// 技術的な失敗は、文言を `<append_error_context>: <元の文言>` にして返す。失敗の種類は変えない。
    /// そのほかの失敗は、そのまま返す。
    pub(super) async fn commit_required_events(
        &self,
        commit: RequiredEventCommit<'_>,
    ) -> Result<String, WorkflowError> {
        let RequiredEventCommit {
            execution_id,
            revision,
            snapshot_before,
            candidate,
            required_facts,
            append_error_context,
        } = commit;
        self.commit_candidate(CommitCandidate {
            execution_id,
            revision,
            snapshot_before,
            candidate,
            transition_outcome: TransitionOutcome::Applied,
            facts: required_facts,
        })
        .await
        .map_err(|error| match error {
            WorkflowError::Technical(failure) => {
                WorkflowError::Technical(failure.with_context(append_error_context))
            }
            other => other,
        })
    }
}

async fn stop_sessions(
    sessions: std::sync::Arc<dyn crate::usecase::workflow::NodeSessionService>,
    stops: Vec<NewlyTerminalSession>,
) {
    for NewlyTerminalSession {
        node_execution_id,
        agent_session_id,
    } in stops
    {
        if let Err(error) = sessions.stop(&agent_session_id, &node_execution_id).await {
            log::warn!(
                        "workflow NodeExecution '{node_execution_id}': failed to stop AgentSession '{agent_session_id}' after durable terminal transition: {error}"
                    );
        }
    }
}

#[cfg(test)]
#[path = "commit_test.rs"]
mod commit_tests;
