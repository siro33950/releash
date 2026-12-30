use std::collections::HashSet;
use std::sync::Arc;

use super::*;
use crate::domain::workflow::services::event_replay;
use crate::domain::workflow::{
    Artifact, ExecutionStatus, NodeExecution, NodeFactRecord, WorkflowError,
};

/// 事実の再生で集約が覚える、NodeExecution の状態には現れない事実。
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ReplayedFacts {
    /// process の起動（`SessionAttached`、`CommandSpawned`）が記録された NodeExecution。
    /// Session の引き継ぎ（`SessionInherited`）は、プロセスを起動していないので数えない。
    started_processes: HashSet<NodeExecutionId>,
    /// 起動か実行の失敗（`RuntimeFailureObserved`）が記録された NodeExecution。
    runtime_failures: HashMap<NodeExecutionId, Arc<str>>,
    /// process の終了（`ProcessExited`）が、その後の起動か会話の再開で打ち消されずに残っている NodeExecution。
    exited_processes: HashSet<NodeExecutionId>,
    /// 会話が始まる前の異常終了で続けて起動し直した回数（`AbnormalExitRestartCounted`）が記録された
    /// NodeExecution と、その回数。記録が無い NodeExecution は、一度も起動し直していない。
    abnormal_exit_restarts:
        HashMap<NodeExecutionId, crate::domain::workflow::value_objects::AbnormalExitRestartCount>,
    /// process の起動が記録されたか、Session を接続した後で、実行木のアーカイブ（`ArchiveRequested`）が
    /// 記録された NodeExecution。Session を引き継いだだけの NodeExecution も含む。
    /// その後の process の起動（`SessionAttached`、`CommandSpawned`）で外す。実行木を復元しても外さない。
    /// アーカイブの前に止まったプロセスを、復元の後で、会話が始まる前の異常終了を理由に起動し直さない
    /// ために覚える（[`ExecutionTree::abnormal_exit_restart_wait`]）。
    archived_after_start: HashSet<NodeExecutionId>,
    /// 今回の呼び出しの指示の受理が記録された NodeExecution。
    ///
    /// 受理（`SessionContinuationAdmitted`）のうち、記録先の NodeExecution への今回の呼び出しの指示の受理
    /// （[`crate::domain::workflow::SessionContinuationAdmittedFact::admits_call`]）だけを数える。
    /// 受理を決めて記録するのは AgentSession だけである（`AgentSession::admit_continuation`）。
    /// 実行木は、AgentSession が記録したその事実を読むだけで、受理を別には記録しない。
    continued_sessions: HashSet<NodeExecutionId>,
    /// 承認（`ApprovalGranted`）が記録された Node の表示名と NodeExecution の ID。
    approvals: Vec<(String, NodeExecutionId)>,
    /// Artifact の記録が持つ契約。NodeExecution の ID ごとに、最後に記録したもの。
    artifact_contracts: HashMap<NodeExecutionId, String>,
}

impl ReplayedFacts {
    pub(super) fn ensure_started(&self, id: &NodeExecutionId) -> Result<(), WorkflowError> {
        match self.runtime_failures.get(id) {
            Some(reason) => Err(WorkflowError::RestartedAttemptNotStarted(
                reason.to_string(),
            )),
            None => Ok(()),
        }
    }
    pub(super) fn call_admitted(&self, node_execution_id: &NodeExecutionId) -> bool {
        self.continued_sessions.contains(node_execution_id)
    }
    /// NodeExecution `id` に記録された、会話が始まる前の異常終了で続けて起動し直した回数。
    /// 記録が無ければ None を返す。
    pub(super) fn abnormal_exit_restarts(
        &self,
        id: &NodeExecutionId,
    ) -> Option<crate::domain::workflow::value_objects::AbnormalExitRestartCount> {
        self.abnormal_exit_restarts.get(id).copied()
    }
    /// NodeExecution `id` が、process の起動か Session の接続の後で実行木がアーカイブされた NodeExecution か。
    pub(super) fn archived_after_start(&self, id: &NodeExecutionId) -> bool {
        self.archived_after_start.contains(id)
    }
}

impl ExecutionTree {
    /// 再生する事実 `record` のうち、NodeExecution の状態には現れないものを覚える。
    ///
    /// 事実の再生は、実行木の全部の事実を記録した順に渡す。実行木の終端の後の事実も渡す。
    /// 覚えるものは [`ReplayedFacts`] の各項目である。会話が始まる前の異常終了で続けて起動し直した回数
    /// （`AbnormalExitRestartCounted`）は、記録された NodeExecution の回数として覚える。
    /// 実行木のアーカイブ（`ArchiveRequested`）では、その時点で process の起動を覚えている NodeExecution と、
    /// Session を接続している NodeExecution を、起動の後でアーカイブされた NodeExecution として覚える。
    /// 失敗の事実なら、表示にも使うために記録した理由を返す。
    pub(crate) fn record_replayed_fact(&mut self, record: &NodeFactRecord) -> Option<Arc<str>> {
        let replayed = &mut self.replayed;
        let node_execution_id = &record.meta.node_execution_id;
        match &record.fact {
            NodeFact::SessionAttached(_) | NodeFact::CommandSpawned(_) => {
                replayed.archived_after_start.remove(node_execution_id);
                replayed.started_processes.insert(node_execution_id.clone());
                replayed.exited_processes.remove(node_execution_id);
            }
            NodeFact::ArchiveRequested(_) => {
                replayed
                    .archived_after_start
                    .clone_from(&replayed.started_processes);
                replayed.archived_after_start.extend(
                    self.runtime
                        .node_executions
                        .iter()
                        .filter(|node| self.session_connections.session_of(&node.id).is_some())
                        .map(|node| node.id.clone()),
                );
            }
            NodeFact::AbnormalExitRestartCounted(count) => {
                replayed
                    .abnormal_exit_restarts
                    .insert(node_execution_id.clone(), *count);
            }
            NodeFact::ResumeRequested => {
                replayed.exited_processes.remove(node_execution_id);
            }
            NodeFact::ProcessExited(_) => {
                replayed.exited_processes.insert(node_execution_id.clone());
            }
            NodeFact::RuntimeFailureObserved(failure) => {
                let reason = Arc::<str>::from(failure.reason.as_str());
                replayed
                    .runtime_failures
                    .insert(node_execution_id.clone(), reason.clone());
                return Some(reason);
            }
            NodeFact::SessionContinuationAdmitted(fact)
                if self.session_connections.session_of(node_execution_id)
                    == Some(fact.session_id.as_str())
                    && fact.admits_call(node_execution_id) =>
            {
                replayed
                    .continued_sessions
                    .insert(node_execution_id.clone());
            }
            NodeFact::ApprovalGranted(_) => {
                replayed
                    .approvals
                    .push((record.meta.node_name.clone(), node_execution_id.clone()));
            }
            _ => {}
        }
        None
    }

    /// 再生した Artifact の記録が持つ契約 `contract` を、NodeExecution `node_execution_id` の契約として覚える。
    pub(crate) fn record_replayed_artifact_contract(
        &mut self,
        node_execution_id: &NodeExecutionId,
        contract: &str,
    ) {
        self.replayed
            .artifact_contracts
            .insert(node_execution_id.clone(), contract.to_string());
    }

    /// サーバの起動時に起動し直す葉（Session と Command）を決め、その起動を返す。
    ///
    /// 進まない実行木では、どの葉も起動し直さない。
    /// 選ぶのは、Session か Command で、`Running` で、Stop を受けておらず、事実に起動の失敗が無い
    /// NodeExecution のうち、次のどちらかである。NodeExecution の並びで返す。
    ///
    /// - Session を接続しておらず、事実に process の起動が無く、process の終了がその後の起動か
    ///   会話の再開で打ち消されずに残っていないもの。
    /// - Session を引き継いで接続し、今回の呼び出しの指示を待っているもの
    ///   （[`Self::awaits_call_instruction`]）。process の起動と終了の記録も、Stop を受けたかも見ない。引き継いだ Session の
    ///   プロセスは、この NodeExecution が起動したものではない。会話の関連付けやプロセスの終了が、
    ///   指示を受け付ける前に、この NodeExecution に記録されることがある。プロセスを起こすかは、
    ///   指示を渡すときに AgentSession が決める（`AgentSession::workflow_process_action`）。
    ///
    /// Session を引き継いで接続した NodeExecution を選ぶ経路は、これ一つである。
    /// 受け付けを記録した後に止まったものは、指示を書き込めていなくても選ばない。
    /// 葉の起動を作れないときは、[`ExecutionTree::leaf_start_for`] の失敗をそのまま返す。
    pub fn leaves_to_restart(&self) -> Result<Vec<NodeStart>, WorkflowError> {
        if !self.is_active() {
            return Ok(Vec::new());
        }
        let replayed = &self.replayed;
        self.runtime
            .node_executions
            .iter()
            .filter(|node| {
                matches!(node.kind, NodeKindName::Session | NodeKindName::Command)
                    && node.status == RuntimeNodeExecutionStatus::Running
                    && !replayed.runtime_failures.contains_key(&node.id)
                    && (self.awaits_call_instruction(&node.id)
                        || (node.completion_signals != NodeCompletionSignalState::StopReceived
                            && self.connected_session(&node.id).is_none()
                            && !replayed.exited_processes.contains(&node.id)
                            && !replayed.started_processes.contains(&node.id)))
            })
            .map(|node| self.leaf_start_for(&node.id).map(NodeStart::Leaf))
            .collect()
    }

    /// Node `node_name` への承認が事実として記録されているか。
    ///
    /// `node_execution_id` を指定したときは、その NodeExecution への承認だけを数える。
    pub(super) fn approval_recorded(
        &self,
        node_name: &str,
        node_execution_id: Option<&NodeExecutionId>,
    ) -> bool {
        self.replayed.approvals.iter().any(|(name, id)| {
            name == node_name && node_execution_id.is_none_or(|expected| expected == id)
        })
    }

    /// 実行木の公開 read model を導く。
    ///
    /// 読み込めない実行木は、状態が `ExecutionStatus::Unreadable` で、Node を持たない read model になる。
    /// Node の process の有無は既定の値のままにする。
    pub fn read_model(&self) -> crate::domain::workflow::ExecutionTree {
        let status = match self.state() {
            RuntimeExecutionState::Running => ExecutionStatus::Running,
            RuntimeExecutionState::Completed => ExecutionStatus::Completed,
            RuntimeExecutionState::Unreadable(_) => ExecutionStatus::Unreadable,
        };
        let request = self.request.clone().unwrap_or_default();
        let nodes: Vec<NodeExecution> = self
            .node_executions
            .iter()
            .map(|node| self.read_model_node(node))
            .collect();
        let fields = event_replay::derive_workflow_execution_fields(
            &request,
            self.started_at,
            status,
            &nodes,
        );
        crate::domain::workflow::ExecutionTree {
            id: self.id.clone(),
            workflow_name: self.workflow_name.clone(),
            status: fields.status,
            current_node: fields.current_node,
            worktree_path: self.worktree_path.clone(),
            started_at: self.started_at,
            updated_at: self.updated_at,
            completed_at: status.is_finished().then_some(self.updated_at),
            total_token_usage: event_replay::derive_total_token_usage(&nodes),
            node_executions: nodes,
            artifacts: fields.artifacts,
            fanouts: fields.fanouts,
            approval_target: fields.approval_target,
        }
    }

    /// 実行木の公開 read model を導き、Node ごとの process の有無を、NodeExecution の ID ごとに
    /// 観測した値 `presences` で埋める。
    ///
    /// `presences` が無いとき、`presences` に無い NodeExecution の process の有無は既定の値のままにする。
    /// 失敗しない。
    pub fn read_model_with_process_presence(
        &self,
        presences: Option<&HashMap<NodeExecutionId, crate::domain::workflow::NodeProcessPresence>>,
    ) -> crate::domain::workflow::ExecutionTree {
        let mut model = self.read_model();
        if let Some(presences) = presences {
            for node in &mut model.node_executions {
                if let Some(presence) = presences.get(&node.id) {
                    node.process_presence = *presence;
                }
            }
        }
        model
    }

    fn read_model_node(&self, node: &RuntimeNodeExecution) -> NodeExecution {
        let contract = self
            .replayed
            .artifact_contracts
            .get(&node.id)
            .cloned()
            .or_else(|| {
                self.node_definition(&node.definition_id)
                    .and_then(|definition| definition.artifact().map(str::to_owned))
            });
        NodeExecution {
            worktree: node.inheritance.own_worktree().cloned(),
            id: node.id.clone(),
            execution_id: node.execution_id.clone(),
            node_name: node.node_name.clone(),
            kind: node.kind,
            attempt: node.attempt,
            status: node.status,
            superseded_by: node.superseded_by.clone(),
            process_presence: Default::default(),
            session_id: self.connected_session(&node.id).map(str::to_owned),
            display_command: node.display_command.clone(),
            shell: node.shell.clone(),
            cwd: node.cwd.clone(),
            result_summary: node.result_summary.clone(),
            artifact: node.artifact.clone().map(|value| Artifact {
                node_name: node.node_name.clone(),
                contract,
                value,
                produced_at: node.completed_at.unwrap_or(node.started_at),
                request_id: None,
                submitted_at: None,
            }),
            token_usage: node.token_usage.clone(),
            parent: node.parent.clone(),
            completion_signals: node.completion_signals,
            started_at: node.started_at,
            completed_at: node.completed_at,
        }
    }
}
