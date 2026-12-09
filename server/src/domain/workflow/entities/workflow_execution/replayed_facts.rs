use std::collections::HashSet;

use super::*;
use crate::domain::workflow::services::event_replay;
use crate::domain::workflow::{
    Artifact, ExecutionStatus, NodeExecution, NodeFactRecord, WorkflowError,
};

/// 事実の再生で集約が覚える、NodeExecution の状態には現れない事実。
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ReplayedFacts {
    /// process の起動（`SessionAttached`、`CommandSpawned`）が記録された NodeExecution。
    started_processes: HashSet<NodeExecutionId>,
    /// 起動か実行の失敗（`RuntimeFailureObserved`）が記録された NodeExecution。
    runtime_failures: HashSet<NodeExecutionId>,
    /// process の終了（`ProcessExited`）が、その後の起動か Resume で打ち消されずに残っている NodeExecution。
    exited_processes: HashSet<NodeExecutionId>,
    /// 承認（`ApprovalGranted`）が記録された Node の表示名と NodeExecution の ID。
    approvals: Vec<(String, NodeExecutionId)>,
    /// Artifact の記録が持つ契約。NodeExecution の ID ごとに、最後に記録したもの。
    artifact_contracts: HashMap<NodeExecutionId, String>,
}

impl ExecutionTree {
    /// 再生する事実 `record` のうち、NodeExecution の状態には現れないものを覚える。
    ///
    /// 事実の再生は、実行木の全部の事実を記録した順に渡す。実行木の終端の後の事実も渡す。
    pub(crate) fn record_replayed_fact(&mut self, record: &NodeFactRecord) {
        let replayed = &mut self.replayed;
        let node_execution_id = &record.meta.node_execution_id;
        match &record.fact {
            NodeFact::SessionAttached(_) | NodeFact::CommandSpawned(_) => {
                replayed.started_processes.insert(node_execution_id.clone());
                replayed.exited_processes.remove(node_execution_id);
            }
            NodeFact::ResumeRequested => {
                replayed.exited_processes.remove(node_execution_id);
            }
            NodeFact::ProcessExited(_) => {
                replayed.exited_processes.insert(node_execution_id.clone());
            }
            NodeFact::RuntimeFailureObserved(_) => {
                replayed.runtime_failures.insert(node_execution_id.clone());
            }
            NodeFact::ApprovalGranted(_) => {
                replayed
                    .approvals
                    .push((record.meta.node_name.clone(), node_execution_id.clone()));
            }
            _ => {}
        }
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
    /// NodeExecution のうち、Session か Command で、`Running` で、Stop を受けておらず、
    /// 事実に process の起動も起動の失敗も無く、process の終了がその後の起動か Resume で
    /// 打ち消されずに残っていないものを、NodeExecution の並びで選ぶ。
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
                    && node.completion_signals != NodeCompletionSignalState::StopReceived
                    && !replayed.exited_processes.contains(&node.id)
                    && !replayed.started_processes.contains(&node.id)
                    && !replayed.runtime_failures.contains(&node.id)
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
                    .and_then(|definition| definition.artifact.clone())
            });
        NodeExecution {
            worktree: node.worktree.clone(),
            id: node.id.clone(),
            execution_id: node.execution_id.clone(),
            node_name: node.node_name.clone(),
            kind: node.kind,
            attempt: node.attempt,
            status: node.status,
            superseded_by: node.superseded_by.clone(),
            process_presence: Default::default(),
            session_id: node.session_id.clone(),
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
