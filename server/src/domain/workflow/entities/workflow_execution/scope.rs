//! Composite scope state inside the execution tree.
//!
//! 合成子（sequence / fanout）の実行インスタンスごとに、進行カーソル・子の
//! 実行カウント・子の Artifact をスコープとして所有する。loop_guard のカウント
//! 範囲と兄弟参照の解決空間はこのスコープに閉じ、同じ部品 sequence を再訪する
//! たび新しいスコープが生まれてカウントはフレッシュになる。

use crate::domain::workflow::NodeExecutionId;
use std::collections::HashMap;

use crate::domain::workflow::services::routing::RouteDecision;
use crate::domain::workflow::value_objects::RuntimeArtifact;
use crate::domain::workflow::{
    NodeDefinitionId, NodeExecutionStatus, ResolvedNodeDefinition, ResolvedWorkflowDefinition,
    WorkflowError, WorkflowValue,
};

use super::{ExecutionTree, FanoutChildRuntime, RuntimeNodeExecution};

/// アクティブな合成子実行インスタンスのスコープ状態。
///
/// 合成子インスタンスが完了・失敗・中断で確定するとスコープは実行木から
/// 取り除かれる（確定した事実は node_executions とイベントが持つ）。
#[derive(Debug, Clone, PartialEq)]
pub struct ScopeRuntime {
    /// この合成子インスタンスの NodeExecution id。
    pub node_execution_id: NodeExecutionId,
    /// この合成子の定義。
    pub definition_id: NodeDefinitionId,
    /// 親スコープ（合成子インスタンス）の NodeExecution id。root は None。
    pub parent_scope_id: Option<NodeExecutionId>,
    /// 起動時に親スコープの解決空間から束縛された input パラメータ値。
    pub parameters: Vec<(String, WorkflowValue)>,
    pub kind: ScopeRuntimeKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ScopeRuntimeKind {
    Sequence(SequenceScopeRuntime),
    Fanout(FanoutScopeRuntime),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SequenceScopeRuntime {
    /// スコープ内カーソル: 現在アクティブな子の定義。
    pub current_child: Option<NodeDefinitionId>,
    /// スコープ内の子の定義ごとの開始回数（attempt 採番と loop_guard 判定）。
    pub child_counts: HashMap<NodeDefinitionId, u32>,
    /// スコープ内で子が確定させた Artifact（兄弟参照・統合 map の解決空間）。キーは子の定義。
    pub artifacts: HashMap<NodeDefinitionId, RuntimeArtifact>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FanoutScopeRuntime {
    /// 展開に使った items（スコープ生成時に確定。slot の item 復元に使う）。
    pub items: Option<Vec<WorkflowValue>>,
    /// 展開された子スロット（宣言順 = items 行 × children 列）。
    /// attempt は slot が所有する（lane ごとに 1 始まり）。
    pub children: Vec<FanoutChildRuntime>,
}

impl ScopeRuntime {
    pub fn sequence(&self) -> Option<&SequenceScopeRuntime> {
        match &self.kind {
            ScopeRuntimeKind::Sequence(scope) => Some(scope),
            ScopeRuntimeKind::Fanout(_) => None,
        }
    }

    pub fn sequence_mut(&mut self) -> Option<&mut SequenceScopeRuntime> {
        match &mut self.kind {
            ScopeRuntimeKind::Sequence(scope) => Some(scope),
            ScopeRuntimeKind::Fanout(_) => None,
        }
    }

    pub fn fanout(&self) -> Option<&FanoutScopeRuntime> {
        match &self.kind {
            ScopeRuntimeKind::Fanout(scope) => Some(scope),
            ScopeRuntimeKind::Sequence(_) => None,
        }
    }

    pub fn fanout_mut(&mut self) -> Option<&mut FanoutScopeRuntime> {
        match &mut self.kind {
            ScopeRuntimeKind::Fanout(scope) => Some(scope),
            ScopeRuntimeKind::Sequence(_) => None,
        }
    }
}

impl SequenceScopeRuntime {
    pub(crate) fn replay_child_start(&mut self, child: &NodeDefinitionId, attempt: u32) {
        self.raise_child_count_to(child, attempt);
        self.current_child = Some(child.clone());
        self.artifacts.remove(child);
    }

    pub(crate) fn record_child_result(&mut self, artifact: RuntimeArtifact) {
        self.artifacts
            .insert(artifact.definition_id.clone(), artifact);
    }

    pub(crate) fn artifact_field(
        &self,
        child: &NodeDefinitionId,
        path: &crate::domain::workflow::FieldPath,
    ) -> Option<&WorkflowValue> {
        self.artifacts
            .get(child)
            .and_then(|artifact| artifact.artifact.as_ref())
            .and_then(|artifact| {
                crate::domain::workflow::services::reference::resolve_value_at_path(artifact, path)
            })
    }

    /// 子の開始を記録し、その attempt（スコープ内 1 始まり）を返す。
    /// loop_guard のカウント範囲もこの値で決まる。fanout の子の attempt は
    /// slot が所有するため、このカウントは sequence スコープ専用。
    pub fn record_child_start(&mut self, child: &NodeDefinitionId) -> u32 {
        let count = self.child_counts.entry(child.clone()).or_insert(0);
        *count += 1;
        *count
    }

    /// 子の attempt カウントを少なくとも `attempt` まで進める（retry / replay 用）。
    pub fn raise_child_count_to(&mut self, child: &NodeDefinitionId, attempt: u32) {
        self.child_counts
            .entry(child.clone())
            .and_modify(|current| *current = (*current).max(attempt))
            .or_insert(attempt);
    }
}

pub(super) enum CompletionParent<'a> {
    Root,
    Delegate(&'a NodeExecutionId),
    Scope(&'a NodeExecutionId),
}

impl ExecutionTree {
    fn scope_children(&self, scope_id: &NodeExecutionId) -> Vec<&RuntimeNodeExecution> {
        let mut children: Vec<_> = self
            .runtime
            .node_executions
            .iter()
            .filter(|child| {
                child
                    .parent
                    .as_ref()
                    .is_some_and(|parent| parent.parent_id == scope_id)
            })
            .collect();
        children.retain(|child| child.superseded_by.is_none());
        children
    }

    pub(super) fn completion_parent<'a>(
        &self,
        parent: Option<&'a NodeExecutionId>,
    ) -> CompletionParent<'a> {
        match parent {
            None => CompletionParent::Root,
            Some(id) if self.is_delegate_parent(id) => CompletionParent::Delegate(id),
            Some(id) => CompletionParent::Scope(id),
        }
    }

    /// 子の定義 `completed_child` が終わった後の、合成子スコープの前進を決める。
    ///
    /// Sequence では、終わった子の定義を実行した最新の子の Artifact で行き先の定義を決める。
    /// Fanout では、全 slot の子が完了したときに完了とする。
    pub(super) fn advance_composite(
        &self,
        scope_id: &NodeExecutionId,
        workflow: &ResolvedWorkflowDefinition,
        node: &ResolvedNodeDefinition,
        completed_child: &NodeDefinitionId,
        counts: &HashMap<NodeDefinitionId, u32>,
        item_count: Option<usize>,
    ) -> Result<Option<RouteDecision>, WorkflowError> {
        let children = self.scope_children(scope_id);
        match &node.kind {
            crate::domain::workflow::ResolvedNodeKind::Sequence(sequence) => {
                let artifact = children
                    .iter()
                    .rev()
                    .find(|child| &child.definition_id == completed_child)
                    .and_then(|child| child.artifact.as_ref());
                crate::domain::workflow::services::routing::route_in_scope(
                    workflow,
                    sequence,
                    completed_child,
                    artifact,
                    counts,
                )
                .map(Some)
                .map_err(Into::into)
            }
            crate::domain::workflow::ResolvedNodeKind::Fanout(fanout) => Ok(item_count
                .filter(|count| {
                    children.len() >= count * fanout.children.len()
                        && children
                            .iter()
                            .all(|child| child.status == NodeExecutionStatus::Completed)
                })
                .map(|_| RouteDecision::Completed)),
            _ => Ok(None),
        }
    }

    /// 合成子の終わり方（完了か承認待ちか）と、子の Artifact を集めた Artifact を決める。
    ///
    /// Sequence の Artifact のキーは、子の定義を指す children エントリ名である。
    /// Fanout の Artifact のキーは、slot の座標から決める。
    pub(super) fn finish_composite(
        &self,
        scope_id: &NodeExecutionId,
        node: &ResolvedNodeDefinition,
        status: NodeExecutionStatus,
        approved: bool,
        item_count: Option<usize>,
    ) -> Result<Option<(NodeExecutionStatus, Option<WorkflowValue>)>, WorkflowError> {
        let children = self.scope_children(scope_id);
        use NodeExecutionStatus as S;
        if status == S::WaitingApproval && !approved {
            return Ok(None);
        }
        if let crate::domain::workflow::ResolvedNodeKind::Fanout(fanout) = &node.kind {
            if item_count.is_none_or(|count| children.len() < count * fanout.children.len()) {
                return Ok(None);
            }
        }
        let status = if !approved && node.requires_approval_completion() {
            S::WaitingApproval
        } else {
            S::Completed
        };
        if status == S::WaitingApproval {
            return Ok(Some((status, None)));
        }
        let mut artifacts = std::collections::BTreeMap::new();
        for child in children {
            let key = match &node.kind {
                crate::domain::workflow::ResolvedNodeKind::Sequence(sequence) => sequence
                    .children
                    .iter()
                    .find(|entry| entry.node == child.definition_id)
                    .map(|entry| entry.name.clone()),
                crate::domain::workflow::ResolvedNodeKind::Fanout(fanout) => child
                    .parent
                    .as_ref()
                    .and_then(|parent| parent.fanout_slot())
                    .and_then(|slot| fanout.artifact_keys().key(slot)),
                _ => None,
            };
            let Some(key) = key else {
                if matches!(
                    node.kind,
                    crate::domain::workflow::ResolvedNodeKind::Sequence(_)
                ) {
                    continue;
                }
                return Err(WorkflowError::invalid_state(match node.kind {
                    crate::domain::workflow::ResolvedNodeKind::Fanout(_) => {
                        format!("fanout child '{}' has no valid slot coordinates", child.id)
                    }
                    _ => format!("sequence child '{}' is undefined", child.id),
                }));
            };
            match &node.kind {
                crate::domain::workflow::ResolvedNodeKind::Sequence(_) => {
                    artifacts.remove(&key);
                    if child.status == S::Completed {
                        if let Some(value) = &child.artifact {
                            artifacts.insert(key, value.clone());
                        }
                    }
                }
                crate::domain::workflow::ResolvedNodeKind::Fanout(_) => {
                    artifacts.insert(key, child.artifact.clone().unwrap_or(WorkflowValue::Null));
                }
                _ => {
                    return Err(WorkflowError::invalid_state(format!(
                        "node '{}' is not composite",
                        node.name
                    )))
                }
            }
        }
        Ok(Some((status, Some(WorkflowValue::Object(artifacts)))))
    }
}

#[cfg(test)]
#[path = "scope_test.rs"]
mod scope_tests;
