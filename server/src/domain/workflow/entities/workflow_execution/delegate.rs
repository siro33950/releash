use super::*;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct DelegateRuntime {
    pub(super) iterations: u32,
    pub(super) last_child: Option<NodeExecutionId>,
    pub(super) previous_child: Option<NodeExecutionId>,
    pub(super) phase: DelegatePhase,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) enum DelegatePhase {
    #[default]
    AcceptingSubmission,
    StartChild,
    WaitingChild,
    InjectResult,
    Complete,
}

impl DelegateRuntime {
    pub(super) fn submitted(&mut self, predicate: bool) {
        if self.phase == DelegatePhase::StartChild && predicate {
            self.phase = DelegatePhase::Complete;
        }
    }

    pub(super) fn prepare_artifact(
        &mut self,
        delegate: &crate::domain::workflow::ResolvedSessionDelegate,
        value: WorkflowValue,
        last_child_artifact: Option<&WorkflowValue>,
    ) -> Option<WorkflowValue> {
        if self.phase != DelegatePhase::AcceptingSubmission {
            return None;
        }
        let child = if self.iterations >= delegate.max_iterations {
            last_child_artifact.cloned().unwrap_or(WorkflowValue::Null)
        } else {
            WorkflowValue::Null
        };
        let value = value.with_field("child", child)?;
        self.phase = if self.iterations >= delegate.max_iterations {
            DelegatePhase::Complete
        } else {
            DelegatePhase::StartChild
        };
        Some(value)
    }

    pub(super) fn inherit_pending_result(
        &self,
        artifact: Option<&WorkflowValue>,
        signals: NodeCompletionSignalState,
    ) -> Option<(Self, Option<WorkflowValue>, NodeCompletionSignalState)> {
        self.has_pending_result()
            .then(|| (self.clone(), artifact.cloned(), signals))
    }

    pub(super) fn settle_child(
        &mut self,
        delegate: &crate::domain::workflow::ResolvedSessionDelegate,
        child_id: &NodeExecutionId,
        parent: Option<&WorkflowValue>,
        child: Option<&WorkflowValue>,
    ) -> Result<Option<WorkflowValue>, crate::domain::workflow::WorkflowError> {
        if self.last_child.as_ref() != Some(child_id) {
            return Ok(None);
        }
        let child = child.ok_or_else(|| {
            crate::domain::workflow::WorkflowError::invalid_state("delegate child has no Artifact")
        })?;
        let artifact = parent
            .ok_or_else(|| {
                crate::domain::workflow::WorkflowError::invalid_state(
                    "delegate parent has no Artifact",
                )
            })?
            .with_field("child", child.clone())
            .ok_or_else(|| {
                crate::domain::workflow::WorkflowError::invalid_state(
                    "delegate Artifact is not an object",
                )
            })?;
        self.child_completed(delegate_predicate(delegate, Some(&artifact)));
        Ok(Some(artifact))
    }

    pub(super) fn child_started(&mut self, child: &NodeExecutionId) {
        self.iterations += 1;
        self.previous_child = self.last_child.take();
        self.last_child = Some(child.clone());
        self.phase = DelegatePhase::WaitingChild;
    }

    pub(super) fn child_restarted(&mut self, child: &NodeExecutionId) {
        self.last_child = Some(child.clone());
        self.phase = DelegatePhase::WaitingChild;
    }

    pub(super) fn has_pending_result(&self) -> bool {
        matches!(
            self.phase,
            DelegatePhase::StartChild | DelegatePhase::WaitingChild | DelegatePhase::InjectResult
        )
    }

    pub(super) fn child_completed(&mut self, predicate: bool) {
        self.phase = if predicate {
            DelegatePhase::Complete
        } else {
            DelegatePhase::InjectResult
        };
    }

    pub(super) fn pending_injection(
        &self,
        status: RuntimeNodeExecutionStatus,
        signals: NodeCompletionSignalState,
    ) -> Option<&NodeExecutionId> {
        (self.phase == DelegatePhase::InjectResult
            && signals.is_ready()
            && status == RuntimeNodeExecutionStatus::Running)
            .then_some(self.last_child.as_ref())
            .flatten()
    }

    pub(super) fn inject_result(
        &mut self,
        child: &NodeExecutionId,
        status: RuntimeNodeExecutionStatus,
        signals: &mut NodeCompletionSignalState,
    ) -> bool {
        if self.pending_injection(status, *signals) != Some(child) {
            return false;
        }
        self.phase = DelegatePhase::AcceptingSubmission;
        *signals = NodeCompletionSignalState::Pending;
        true
    }

    pub(super) fn handshake(
        &self,
        signals: NodeCompletionSignalState,
    ) -> Option<NodeCompletionHandshakeDecision> {
        use NodeCompletionHandshakeDecision as D;
        match self.phase {
            DelegatePhase::StartChild => Some(D::Delegate),
            DelegatePhase::InjectResult if signals.is_ready() => Some(D::Delegate),
            DelegatePhase::Complete => None,
            _ => Some(D::AwaitingSignal),
        }
    }

    pub(super) fn waits_for_child(&self) -> bool {
        matches!(
            self.phase,
            DelegatePhase::WaitingChild | DelegatePhase::StartChild
        )
    }
}

fn delegate_continuation<'a>(
    parent: &'a NodeExecutionId,
    nodes: impl Iterator<Item = (&'a NodeExecutionId, Option<&'a NodeExecutionId>)>,
) -> &'a NodeExecutionId {
    let mut continuations = DelegateContinuations::default();
    for (id, predecessor) in nodes {
        continuations.record(id, predecessor);
    }
    continuations.resolve(parent)
}

pub(crate) struct DelegateContinuations<T> {
    roots: HashMap<T, T>,
    heads: HashMap<T, T>,
}

impl<T> Default for DelegateContinuations<T> {
    fn default() -> Self {
        Self {
            roots: HashMap::new(),
            heads: HashMap::new(),
        }
    }
}

impl<T: Clone + Eq + std::hash::Hash> DelegateContinuations<T> {
    pub(crate) fn record(&mut self, id: T, predecessor: Option<T>) {
        let root = predecessor
            .and_then(|previous| {
                let root = self.roots.get(&previous).unwrap_or(&previous);
                self.heads
                    .get(root)
                    .is_none_or(|head| *head == previous)
                    .then(|| root.clone())
            })
            .unwrap_or_else(|| id.clone());
        self.roots.insert(id.clone(), root.clone());
        self.heads.insert(root, id);
    }

    pub(crate) fn resolve(&self, parent: T) -> T {
        self.roots
            .get(&parent)
            .and_then(|root| self.heads.get(root))
            .cloned()
            .unwrap_or(parent)
    }
}

fn delegate_predicate(
    delegate: &crate::domain::workflow::ResolvedSessionDelegate,
    artifact: Option<&WorkflowValue>,
) -> bool {
    delegate.when.evaluate(&mut |field| {
        crate::domain::workflow::FieldPath::from_dotted(field)
            .ok()
            .and_then(|path| workflow_reference::resolve_value_at_path(artifact?, &path))
            .and_then(WorkflowValue::as_bool)
            .unwrap_or(false)
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelegateInjection {
    pub node_execution_id: NodeExecutionId,
    pub child_execution_id: NodeExecutionId,
}

impl ExecutionTree {
    pub fn is_delegate_parent(&self, id: &NodeExecutionId) -> bool {
        self.node_execution(id)
            .and_then(|execution| self.node_definition(&execution.definition_id))
            .is_some_and(|node| node.completion.delegate.is_some())
    }

    pub fn delegate_waits_for_child(&self, id: &NodeExecutionId) -> bool {
        self.delegates
            .get(id)
            .is_some_and(DelegateRuntime::waits_for_child)
    }

    fn delegate_predicate(&self, id: &NodeExecutionId) -> bool {
        let Some(execution) = self.node_execution(id) else {
            return false;
        };
        let Some(delegate) = self
            .node_definition(&execution.definition_id)
            .and_then(|node| node.completion.delegate.as_ref())
        else {
            return false;
        };
        delegate_predicate(delegate, execution.artifact.as_ref())
    }

    pub(super) fn accept_submitted_artifact(
        &mut self,
        id: &NodeExecutionId,
        result: Option<String>,
        value: WorkflowValue,
        contract: Option<String>,
        timestamp: f64,
    ) -> Option<TransitionOutcome> {
        let value = self.prepare_delegate_submission(id, value)?;
        let outcome =
            self.record_pending_result(id, result, Some(value), contract, None, timestamp);
        self.evaluate_delegate_submission(id);
        Some(outcome)
    }

    fn prepare_delegate_submission(
        &mut self,
        id: &NodeExecutionId,
        value: WorkflowValue,
    ) -> Option<WorkflowValue> {
        if !self.is_delegate_parent(id) {
            return Some(value);
        }
        let node = self.node_execution(id)?;
        let delegate = self
            .node_definition(&node.definition_id)?
            .completion
            .delegate
            .as_ref()?;
        let mut state = self.delegates.get(id).cloned().unwrap_or_default();
        let last = state
            .last_child
            .as_ref()
            .and_then(|id| self.node_execution(id))
            .and_then(|node| node.artifact.as_ref());
        let value = state.prepare_artifact(delegate, value, last)?;
        self.delegates.insert(id.clone(), state);
        Some(value)
    }

    fn evaluate_delegate_submission(&mut self, id: &NodeExecutionId) {
        let predicate = self.delegate_predicate(id);
        if let Some(state) = self.delegates.get_mut(id) {
            state.submitted(predicate);
        }
    }

    pub(super) fn delegate_child_started(
        &mut self,
        parent: &NodeExecutionId,
        child: &NodeExecutionId,
    ) {
        self.delegates
            .entry(parent.clone())
            .or_default()
            .child_started(child);
    }

    /// delegate の child を始めるときの入力束縛を決める。
    ///
    /// 供給元は、親 Session の入力束縛、`request`、親 Session の Artifact（直前の child の
    /// Artifact を `child` に含む）である。親の Artifact は親の定義を指す供給元で解決する。
    pub(super) fn delegate_bindings(
        &self,
        parent_id: &NodeExecutionId,
    ) -> Vec<(String, WorkflowValue)> {
        let Some(parent) = self.node_execution(parent_id) else {
            return Vec::new();
        };
        let Some(node) = self.node_definition(&parent.definition_id) else {
            return Vec::new();
        };
        let Some(delegate) = &node.completion.delegate else {
            return Vec::new();
        };
        let bindings: HashMap<_, _> = self
            .leaf_start_for(parent_id)
            .map(|leaf| leaf.bindings.into_iter().collect())
            .unwrap_or_default();
        let request = WorkflowValue::String(self.request.clone().unwrap_or_default());
        let child = self
            .delegates
            .get(parent_id)
            .and_then(|state| {
                if state.phase == DelegatePhase::StartChild {
                    state.last_child.as_ref()
                } else {
                    state.previous_child.as_ref()
                }
            })
            .and_then(|id| self.node_execution(id))
            .and_then(|child| child.artifact.as_ref());
        let artifact = parent.artifact.as_ref().map(|value| {
            child
                .and_then(|child| value.with_field("child", child.clone()))
                .unwrap_or_else(|| value.clone())
        });
        delegate
            .inputs
            .iter()
            .filter_map(|(name, source)| {
                use crate::domain::workflow::ResolvedInputSource as Source;
                let (value, path) = match source {
                    Source::Request { field_path } => (&request, field_path),
                    Source::ParentParameter {
                        parameter,
                        field_path,
                    } => (bindings.get(parameter)?, field_path),
                    Source::NodeArtifact { node, field_path } if node == &parent.definition_id => {
                        (artifact.as_ref()?, field_path)
                    }
                    _ => return None,
                };
                Some((
                    name.clone(),
                    workflow_reference::resolve_value_at_path(value, path)?.clone(),
                ))
            })
            .collect()
    }

    pub(super) fn settle_delegate_child(
        &mut self,
        parent_id: &NodeExecutionId,
        child_id: &NodeExecutionId,
        effects: &mut AdvanceEffects<'_>,
        timestamp: f64,
    ) -> Result<(), crate::domain::workflow::WorkflowError> {
        let parent_id = self.delegate_continuation_parent(parent_id).clone();
        let parent_id = &parent_id;
        let parent = self.node_execution(parent_id).ok_or_else(|| {
            crate::domain::workflow::WorkflowError::invalid_state("delegate parent is missing")
        })?;
        let delegate = self
            .node_definition(&parent.definition_id)
            .and_then(|node| node.completion.delegate.as_ref())
            .ok_or_else(|| {
                crate::domain::workflow::WorkflowError::invalid_state(
                    "delegate definition is missing",
                )
            })?;
        let mut state = self.delegates.get(parent_id).cloned().ok_or_else(|| {
            crate::domain::workflow::WorkflowError::invalid_state("delegate state is missing")
        })?;
        let child = self
            .node_execution(child_id)
            .and_then(|node| node.artifact.as_ref());
        let Some(artifact) =
            state.settle_child(delegate, child_id, parent.artifact.as_ref(), child)?
        else {
            return Ok(());
        };
        self.record_pending_result(parent_id, None, Some(artifact), None, None, timestamp);
        self.delegates.insert(parent_id.clone(), state);
        match effects {
            AdvanceEffects::Derive => self
                .derive_session_settlement(parent_id, timestamp)
                .map_err(crate::domain::workflow::WorkflowError::invalid_state),
            AdvanceEffects::Live {
                new_id,
                new_definition_id,
                facts,
                starts,
            } => {
                let applied = self.apply_node_completion_handshake(
                    parent_id,
                    *new_id,
                    *new_definition_id,
                    timestamp,
                )?;
                facts.extend(applied.facts);
                if let Some(ExecutionAdvanceDecision::StartNodes(next)) = applied.advance {
                    starts.extend(next);
                }
                Ok(())
            }
        }
    }

    pub(super) fn delegate_continuation_parent<'a>(
        &'a self,
        parent_id: &'a NodeExecutionId,
    ) -> &'a NodeExecutionId {
        let predecessors = predecessors_by_successor(&self.runtime.node_executions);
        delegate_continuation(
            parent_id,
            self.runtime
                .node_executions
                .iter()
                .map(|node| (&node.id, predecessors.get(&node.id).copied())),
        )
    }

    pub(super) fn inherit_pending_delegate_result(
        &mut self,
        previous_id: &NodeExecutionId,
        next_id: &NodeExecutionId,
    ) {
        let Some(previous) = self.node_execution(previous_id) else {
            return;
        };
        let Some((state, artifact, completion_signals)) =
            self.delegates.get(previous_id).and_then(|state| {
                state
                    .inherit_pending_result(previous.artifact.as_ref(), previous.completion_signals)
            })
        else {
            return;
        };
        let artifact = self.with_worktree_artifact(next_id, artifact);
        let next = self
            .runtime
            .node_executions
            .iter_mut()
            .find(|node| node.id == next_id)
            .unwrap();
        next.artifact = artifact;
        next.completion_signals = completion_signals;
        self.delegates.insert(next_id.clone(), state);
    }

    pub fn pending_delegate_injection(
        &self,
        parent_id: &NodeExecutionId,
    ) -> Option<DelegateInjection> {
        if !self.is_active() {
            return None;
        }
        let state = self.delegates.get(parent_id)?;
        let parent = self.node_execution(parent_id)?;
        let child = state.pending_injection(parent.status, parent.completion_signals)?;
        Some(DelegateInjection {
            node_execution_id: parent_id.clone(),
            child_execution_id: child.clone(),
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn pending_delegate_injections(&self) -> Vec<DelegateInjection> {
        self.delegates
            .keys()
            .filter_map(|id| self.pending_delegate_injection(id))
            .collect()
    }

    /// delegate の子の結果を、親の Session へ渡したことを受け付ける。
    ///
    /// 記録する事実として、結果を渡した事実（`DelegateResultInjected`）を返す。
    /// 渡す結果が保留されていないときは None を返す。
    pub fn record_delegate_injected(
        &mut self,
        injection: &DelegateInjection,
        timestamp: f64,
    ) -> Result<Option<PendingNodeFact>, crate::domain::workflow::WorkflowError> {
        if self
            .pending_delegate_injection(&injection.node_execution_id)
            .as_ref()
            != Some(injection)
        {
            return Ok(None);
        }
        let parent = self
            .runtime
            .node_executions
            .iter_mut()
            .find(|node| node.id == injection.node_execution_id)
            .unwrap();
        self.delegates
            .get_mut(&injection.node_execution_id)
            .unwrap()
            .inject_result(
                &injection.child_execution_id,
                parent.status,
                &mut parent.completion_signals,
            );
        self.runtime.updated_at = timestamp;
        self.node_fact(
            &injection.node_execution_id,
            NodeFact::DelegateResultInjected(injection.child_execution_id.clone()),
            timestamp,
        )
        .map(Some)
    }
}

#[cfg(test)]
#[path = "delegate_test.rs"]
pub(crate) mod delegate_tests;
