//! Node の起動と実行の途中で起きた失敗を、実行木にどう記録するかの規則。

use super::{ExecutionTree, RuntimeNodeExecution};
use crate::domain::workflow::NodeExecutionId;
use crate::domain::workflow::{
    NodeExecutionFailureKind, NodeFact, NodeKindName, NodeProcessPresence, PendingNodeFact,
    RuntimeFailureObservedFact, WorkflowError,
};
use std::collections::HashMap;

/// 実行木に記録する、Node の起動か実行の失敗の事実と、失敗した NodeExecution の種類。
#[derive(Debug, Clone, PartialEq)]
pub struct ObservedRuntimeFailure {
    pub fact: PendingNodeFact,
    pub node_kind: NodeKindName,
}

impl ExecutionTree {
    /// 失敗した NodeExecution が分からない失敗を、どの NodeExecution の失敗として記録するかを決める。
    ///
    /// 進んでいる NodeExecution のうち合成子でないものを、最後に始まったものから探して返す。
    /// 進まない実行木では None を返す。該当する NodeExecution が無ければ
    /// `WorkflowError::InvalidState`（`workflow '<実行木の ID>' has no active node attempt to fail`）で失敗する。
    pub fn runtime_failure_target(&self) -> Result<Option<NodeExecutionId>, WorkflowError> {
        if !self.is_active() {
            return Ok(None);
        }
        self.node_executions
            .iter()
            .rev()
            .find(|node| node.status.is_active() && !node.kind.is_composite_kind())
            .map(|node| Some(node.id.clone()))
            .ok_or_else(|| {
                WorkflowError::InvalidState(format!(
                    "workflow '{}' has no active node attempt to fail",
                    self.id
                ))
            })
    }

    /// NodeExecution `node_execution_id` の起動か実行が失敗したことの事実を作る。
    ///
    /// 事実は理由 `reason` と種類 `failure_kind` を持つ。事実とともに、その NodeExecution の種類を返す。
    /// 実行木の状態は変えない。進まない実行木では None を返す。NodeExecution が無いか進んでいなければ
    /// `WorkflowError::InvalidState`（`workflow '<実行木の ID>' has no active NodeExecution '<ID>' to fail`）で失敗する。
    /// 事実を作れないときは、`node_fact` の失敗の文言を持つ `WorkflowError::InvalidState` で失敗する。
    pub fn observe_runtime_failure(
        &self,
        node_execution_id: &NodeExecutionId,
        reason: String,
        failure_kind: NodeExecutionFailureKind,
        timestamp: f64,
    ) -> Result<Option<ObservedRuntimeFailure>, WorkflowError> {
        if !self.is_active() {
            return Ok(None);
        }
        let Some(node) = self
            .node_executions
            .iter()
            .find(|node| node.id == node_execution_id && node.status.is_active())
        else {
            return Err(WorkflowError::InvalidState(format!(
                "workflow '{}' has no active NodeExecution '{node_execution_id}' to fail",
                self.id
            )));
        };
        let node_kind = node.kind;
        let fact = self
            .node_fact(
                node_execution_id,
                NodeFact::RuntimeFailureObserved(RuntimeFailureObservedFact {
                    reason,
                    failure_kind,
                }),
                timestamp,
            )
            .map_err(|error| WorkflowError::InvalidState(error.to_string()))?;
        Ok(Some(ObservedRuntimeFailure { fact, node_kind }))
    }

    /// 事実 `facts` を追記してよいかを決めるために、process の有無を確かめる NodeExecution を返す。
    ///
    /// `facts` の `RetryRequested` の順に、その NodeExecution のうち実行木にあるものを返す。
    pub fn retry_process_targets<'a>(
        &'a self,
        facts: &'a [PendingNodeFact],
    ) -> impl Iterator<Item = &'a RuntimeNodeExecution> + 'a {
        facts
            .iter()
            .filter(|fact| matches!(fact.fact, NodeFact::RetryRequested))
            .filter_map(|fact| self.node_execution(&fact.meta.node_execution_id))
    }

    /// 事実 `facts` を追記してよいかを、Retry で始める新しい attempt の前の process の有無で確かめる。
    ///
    /// process の有無は、NodeExecution の ID ごとに観測した値 `presences` で受け取る。
    /// `facts` の `RetryRequested` ごとに、その NodeExecution の process が無いと確かめられた
    /// （`ConfirmedAbsent`）ときだけ受け付ける。
    /// NodeExecution が無ければ `WorkflowError::NotFound`（`Node attempt no longer exists`）で失敗する。
    /// process が残っているか分からないか、`presences` に無ければ `WorkflowError::InvalidState`
    /// （`Node process must be absent before a new attempt can be committed`）で失敗する。
    pub fn admit_retry_facts(
        &self,
        facts: &[PendingNodeFact],
        presences: &HashMap<NodeExecutionId, NodeProcessPresence>,
    ) -> Result<(), WorkflowError> {
        for fact in facts {
            if !matches!(fact.fact, NodeFact::RetryRequested) {
                continue;
            }
            let node_execution_id = &fact.meta.node_execution_id;
            if self.node_execution(node_execution_id).is_none() {
                return Err(WorkflowError::NotFound(
                    "Node attempt no longer exists".into(),
                ));
            }
            if presences.get(node_execution_id) != Some(&NodeProcessPresence::ConfirmedAbsent) {
                return Err(WorkflowError::InvalidState(
                    "Node process must be absent before a new attempt can be committed".into(),
                ));
            }
        }
        Ok(())
    }
}
