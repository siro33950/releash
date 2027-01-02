//! Composite scope state inside the execution tree.
//!
//! 合成子（sequence / fanout）の実行インスタンスごとに、進行カーソル・子の
//! 実行カウント・子の Artifact をスコープとして所有する。loop_guard のカウント
//! 範囲と兄弟参照の解決空間はこのスコープに閉じ、同じ部品 sequence を再訪する
//! たび新しいスコープが生まれてカウントはフレッシュになる。

use crate::domain::workflow::NodeExecutionId;
use std::collections::HashMap;

use crate::domain::workflow::services::transition;
use crate::domain::workflow::value_objects::RuntimeArtifact;
use crate::domain::workflow::{
    FanoutExpansion, NodeDefinitionId, NodeExecutionStatus, ResolvedNodeDefinition, RouteDecision,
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
    /// この実行が決めた、子ごとの動く回数。展開するときに決まり、それまでは無い。
    /// 完了の判定に使う。
    pub expansion: Option<FanoutExpansion>,
    /// 展開された子スロット。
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

    /// 子の定義 `completed_child` が終わった後の、合成子スコープの前進を決める。
    ///
    /// Sequence では、終わった子の定義を実行した最新の子の Artifact で、行き先を決める
    /// （`ResolvedSequenceSpec::route`）。
    /// Fanout では、`slot_count` の数の子が展開されていて、その全部が完了したときに完了とする。
    /// `slot_count` は、その Fanout の実行が決めた座標の数（`FanoutExpansion::slot_count`）である。
    /// まだ決めていないときは None を渡す。
    pub(super) fn advance_composite(
        &self,
        scope_id: &NodeExecutionId,
        node: &ResolvedNodeDefinition,
        completed_child: &NodeDefinitionId,
        counts: &HashMap<NodeDefinitionId, u32>,
        slot_count: Option<usize>,
    ) -> Result<Option<RouteDecision>, WorkflowError> {
        let children = self.scope_children(scope_id);
        match &node.kind {
            crate::domain::workflow::ResolvedNodeKind::Sequence(sequence) => {
                let artifact = children
                    .iter()
                    .rev()
                    .find(|child| &child.definition_id == completed_child)
                    .and_then(|child| child.artifact.as_ref());
                sequence.route(completed_child, artifact, counts).map(Some)
            }
            crate::domain::workflow::ResolvedNodeKind::Fanout(_) => Ok(slot_count
                .filter(|count| {
                    children.len() >= *count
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
    /// 合成子の呼び出しが、`approval: true` を書いた要素の呼び出し（`RuntimeNodeExecution::placement` の
    /// `options` の `approval` が真）で、まだ承認されていなければ、承認待ちにして Artifact を作らない。同じ定義でも、
    /// `approval: true` を書いていない要素の呼び出しは、承認を待たずに完了する。
    /// Sequence の Artifact は、子の名前をキーにして、その子の最新の完了した実行の Artifact を持つ。
    /// Fanout の Artifact は、`FanoutArtifactKeys::assemble` が、slot の座標から作る。
    /// Fanout で、`slot_count` の数の子がまだ展開されていないときは None を返す。
    pub(super) fn finish_composite(
        &self,
        scope_id: &NodeExecutionId,
        node: &ResolvedNodeDefinition,
        status: NodeExecutionStatus,
        approved: bool,
        slot_count: Option<usize>,
    ) -> Result<Option<(NodeExecutionStatus, Option<WorkflowValue>)>, WorkflowError> {
        let children = self.scope_children(scope_id);
        use NodeExecutionStatus as S;
        if status == S::WaitingApproval && !approved {
            return Ok(None);
        }
        if let crate::domain::workflow::ResolvedNodeKind::Fanout(_) = &node.kind {
            if slot_count.is_none_or(|count| children.len() < count) {
                return Ok(None);
            }
        }
        let requests_approval = self.node_execution(scope_id).is_some_and(|execution| {
            transition::decide_completion_disposition(execution.placement)
                == transition::CompletionDisposition::RequestApproval
        });
        let status = if !approved && requests_approval {
            S::WaitingApproval
        } else {
            S::Completed
        };
        if status == S::WaitingApproval {
            return Ok(Some((status, None)));
        }
        let artifact = if let Some(spec) = node.fanout() {
            let slots = children
                .iter()
                .map(|child| {
                    Some((
                        child.parent.as_ref()?.fanout_slot()?,
                        child.artifact.clone(),
                    ))
                })
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| WorkflowError::invalid_state("missing fanout slot"))?;
            spec.artifact_keys()
                .assemble(slots.into_iter())
                .ok_or_else(|| WorkflowError::invalid_state("invalid fanout slot"))?
        } else if let Some(sequence) = node.sequence() {
            let mut artifacts = std::collections::BTreeMap::new();
            for child in children {
                if child.status != S::Completed {
                    continue;
                }
                if let Some(entry) = sequence.child(&child.definition_id) {
                    if let Some(value) = &child.artifact {
                        artifacts.insert(entry.name.clone(), value.clone());
                    } else {
                        artifacts.remove(&entry.name);
                    }
                }
            }
            WorkflowValue::Object(artifacts)
        } else {
            return Err(WorkflowError::invalid_state("expected composite node"));
        };
        Ok(Some((status, Some(artifact))))
    }
}

#[cfg(test)]
#[path = "scope_test.rs"]
mod scope_tests;
