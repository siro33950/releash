use super::*;
use crate::domain::workflow::NodeFactRecord;

pub(super) struct ReplayedNodeStart<'a> {
    pub node_execution_id: &'a NodeExecutionId,
    /// 開始した NodeExecution が実行する Node の定義。
    pub definition_id: &'a NodeDefinitionId,
    /// 定義の表示名。
    pub node_name: &'a str,
    pub kind: NodeKindName,
    pub attempt: u32,
    pub parent: Option<ExecutionParentRef>,
    /// 開始の事実が記録した、会話と worktree の始まり方。
    pub inheritance: ConversationInheritance,
    pub timestamp: f64,
}

pub(super) enum ReplayScope {
    Recorded,
    /// Artifact を導く部分木の root。root のスコープが持つ input の値を持つ。
    ArtifactRoot(Vec<(String, WorkflowValue)>, bool),
    ArtifactChild,
}

impl ExecutionTree {
    /// Artifact を導く部分木の root として、`start` の NodeExecution の開始を再生する。
    ///
    /// 定義は `start` の started が持つ定義の ID で引く。
    /// `parameters` は、root のスコープが持つ input の値である。Fanout の root では、`each` の指す
    /// input の値を渡す。子ごとの動く回数と、子が受け取る要素は、この値から決まる。Fanout でない root では空である。
    pub(crate) fn replay_artifact_scope(
        &mut self,
        start: &NodeFactRecord,
        parameters: Vec<(String, WorkflowValue)>,
        parallel_ancestor: bool,
    ) -> Result<(), String> {
        let crate::domain::workflow::NodeFact::Started(fact) = &start.fact else {
            return Err("artifact scope must begin with a started fact".into());
        };
        self.replay_node_start(
            ReplayedNodeStart {
                node_execution_id: &start.meta.node_execution_id,
                definition_id: &fact.definition_id,
                node_name: &start.meta.node_name,
                kind: start.meta.kind,
                attempt: start.meta.attempt,
                parent: None,
                inheritance: fact.inheritance.clone(),
                timestamp: start.timestamp_ms as f64 / 1000.0,
            },
            ReplayScope::ArtifactRoot(parameters, parallel_ancestor),
        )
    }

    pub(crate) fn replay_artifact_child_start(
        &mut self,
        start: &NodeFactRecord,
    ) -> Result<(), String> {
        let crate::domain::workflow::NodeFact::Started(fact) = &start.fact else {
            return Err("artifact child must begin with a started fact".into());
        };
        self.replay_node_start(
            ReplayedNodeStart {
                node_execution_id: &start.meta.node_execution_id,
                definition_id: &fact.definition_id,
                node_name: &start.meta.node_name,
                kind: start.meta.kind,
                attempt: start.meta.attempt,
                parent: fact.parent.clone(),
                inheritance: fact.inheritance.clone(),
                timestamp: start.timestamp_ms as f64 / 1000.0,
            },
            ReplayScope::ArtifactChild,
        )
    }

    pub(crate) fn derive_artifact_child_settlement(
        &mut self,
        child: &RuntimeNodeExecution,
    ) -> Result<(), String> {
        let timestamp = child.completed_at.unwrap_or(child.started_at);
        match child.status {
            RuntimeNodeExecutionStatus::Completed => {
                if child.kind == NodeKindName::Session {
                    if let Some(target) = self
                        .runtime
                        .node_executions
                        .iter_mut()
                        .find(|node| node.id == child.id)
                    {
                        target.completion_signals = child.completion_signals;
                    }
                }
                self.record_pending_result(
                    &child.id,
                    child.result_summary.clone(),
                    child.artifact.clone(),
                    None,
                    child.token_usage.clone(),
                    timestamp,
                );
                self.derive_leaf_completed(&child.id, timestamp)
            }
            _ => Ok(()),
        }
    }

    pub(crate) fn derive_pending_empty_fanout(
        &mut self,
        failing_node: Option<&str>,
    ) -> Result<(), String> {
        let Some(id) = self.pending_empty_fanout.take() else {
            return Ok(());
        };
        let Some(node) = self.node_execution(&id) else {
            return Ok(());
        };
        let (status, timestamp, definition_id) =
            (node.status, node.started_at, node.definition_id.clone());
        if !self.is_active()
            || status != RuntimeNodeExecutionStatus::Running
            || failing_node == Some(id.as_str())
            || self.count_empty_fanout_completion(&definition_id).is_err()
        {
            return Ok(());
        }
        self.complete_scope(&id, false, &mut AdvanceEffects::Derive, timestamp)
            .map_err(|error| error.to_string())
    }
}
