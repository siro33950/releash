use super::*;

impl ExecutionTree {
    /// NodeExecution `node_execution_id` の作業場所を、今用意してよいかを返す。
    ///
    /// アーカイブされていない実行木の、process を起動できる葉と、実行中か完了した合成子で true を返す。
    /// 今回の呼び出しの指示を待っている NodeExecution（[`Self::awaits_call_instruction`]）でも true を返す。
    pub fn can_prepare_node_worktree(&self, node_execution_id: &NodeExecutionId) -> bool {
        !self.is_archived()
            && self.node_execution(node_execution_id).is_some_and(|node| {
                self.is_unstarted_leaf(node_execution_id)
                    || self.awaits_call_instruction(node_execution_id)
                    || node.kind.is_composite_kind()
                        && matches!(
                            node.status,
                            RuntimeNodeExecutionStatus::Running
                                | RuntimeNodeExecutionStatus::Completed
                        )
            })
    }

    /// NodeExecution `node_execution_id` の作業場所の path を返す。NodeExecution が無ければ None を返す。
    ///
    /// 作業場所は、自分か、最も近い祖先が持つ worktree である。作る worktree でも、引き継いだ worktree でも
    /// 同じである。どれも持たなければ、実行木の worktree である。
    /// Session の起動と、会話の再開は、どちらもこの path を使う。AgentSession が持つ作業場所
    /// （`SessionExecutionContext::worktree_path`）も、開始の事実に記録した値から、
    /// 同じ `ConversationInheritance::effective_worktree_path` で導く。
    pub fn execution_worktree_path(&self, node_execution_id: &NodeExecutionId) -> Option<&str> {
        let node = self.node_execution(node_execution_id)?;
        Some(ConversationInheritance::effective_worktree_path(
            &self.runtime.worktree_path,
            self.inheritance_chain(node),
        ))
    }

    /// NodeExecution `node` 自身から root へ向かう順の、各 NodeExecution の会話と worktree の始まり方。
    /// 作業場所を決めるとき（`ConversationInheritance::effective_worktree`）に渡す並びである。
    pub(super) fn inheritance_chain<'a>(
        &'a self,
        node: &'a RuntimeNodeExecution,
    ) -> impl Iterator<Item = &'a ConversationInheritance> {
        std::iter::successors(Some(node), |node| {
            node.parent
                .as_ref()
                .and_then(|parent| self.node_execution(&parent.parent_id))
        })
        .map(|node| &node.inheritance)
    }

    pub fn parent_worktree_path(&self, node_execution_id: &NodeExecutionId) -> Option<&str> {
        let node = self.node_execution(node_execution_id)?;
        match &node.parent {
            Some(parent) => self.execution_worktree_path(&parent.parent_id),
            None => Some(&self.runtime.worktree_path),
        }
    }

    pub fn isolated_composite_start(
        &self,
        scope_id: &NodeExecutionId,
    ) -> Option<CompositePreparation> {
        let node = self.node_execution(scope_id)?;
        if node.inheritance.worktree_to_create().is_none()
            || !node.kind.is_composite_kind()
            || node.status != RuntimeNodeExecutionStatus::Running
        {
            return None;
        }
        self.scope(scope_id)?;
        if self.runtime.node_executions.iter().any(|child| {
            child
                .parent
                .as_ref()
                .is_some_and(|parent| parent.parent_id == scope_id)
        }) {
            return None;
        }
        Some(CompositePreparation {
            node_execution_id: scope_id.clone(),
            definition_id: node.definition_id.clone(),
            node_name: node.node_name.clone(),
        })
    }

    pub fn start_prepared_composite(
        &mut self,
        scope_id: &NodeExecutionId,
        new_id: &mut dyn FnMut() -> NodeExecutionId,
        new_definition_id: &mut dyn FnMut() -> crate::domain::workflow::NodeDefinitionId,
        timestamp: f64,
    ) -> Result<AppliedAdvance, crate::domain::workflow::WorkflowError> {
        let node = self.node_execution(scope_id).ok_or_else(|| {
            crate::domain::workflow::WorkflowError::invalid_state("composite execution is missing")
        })?;
        if node.status == RuntimeNodeExecutionStatus::Completed {
            let ancestors = std::iter::successors(Some(node), |node| {
                node.parent
                    .as_ref()
                    .and_then(|parent| self.node_execution(&parent.parent_id))
            })
            .map(|node| node.id.clone())
            .collect::<Vec<_>>();
            if let Some(advance) = self.derive_pending_advances().into_iter().find(|advance| {
                matches!(advance, PendingAdvance::AfterChild { scope_id, .. } if ancestors.contains(scope_id))
            }) {
                return self.apply_pending_advance(&advance, new_id, new_definition_id, timestamp);
            }
            let starts = ancestors
                .iter()
                .filter_map(|id| self.pending_delegate_injection(id))
                .filter(|injection| ancestors.contains(&injection.child_execution_id))
                .map(NodeStart::InjectDelegate)
                .collect::<Vec<_>>();
            return Ok(AppliedAdvance {
                decision: if starts.is_empty() {
                    ExecutionAdvanceDecision::Persist
                } else {
                    ExecutionAdvanceDecision::StartNodes(starts)
                },
                facts: Vec::new(),
            });
        }
        let advance = match node.kind {
            NodeKindName::Sequence => PendingAdvance::StartEntry {
                scope_id: scope_id.clone(),
            },
            NodeKindName::Fanout => PendingAdvance::ExpandFanout {
                scope_id: scope_id.clone(),
            },
            _ => {
                return Err(crate::domain::workflow::WorkflowError::invalid_state(
                    "node is not a composite",
                ))
            }
        };
        self.apply_pending_advance(&advance, new_id, new_definition_id, timestamp)
    }

    pub(super) fn with_worktree_artifact(
        &self,
        node_execution_id: &NodeExecutionId,
        artifact: Option<WorkflowValue>,
    ) -> Option<WorkflowValue> {
        let Some(worktree) = self
            .node_execution(node_execution_id)
            .and_then(|node| node.inheritance.own_worktree())
        else {
            return artifact;
        };
        Some(worktree.with_artifact(artifact))
    }
}

#[cfg(test)]
#[path = "worktree_test.rs"]
pub(crate) mod worktree_tests;
