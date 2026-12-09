use crate::domain::workflow::entities::workflow_execution::*;
#[cfg(test)]
pub fn execution_from_definition(
    source: crate::domain::workflow::WorkflowDefinitionContent,
) -> ExecutionTree {
    let mut ids = definition_id_source();
    let definition = source.load(&mut ids).unwrap();
    ExecutionTree::restore_runtime(ExecutionTreeRestore::started(
        "execution".into(),
        definition,
    ))
}
pub fn id_source() -> impl FnMut() -> NodeExecutionId {
    let mut counter = 0;
    move || {
        counter += 1;
        NodeExecutionId::new(format!("node-{counter}")).unwrap()
    }
}
#[cfg(test)]
pub fn definition_id_source() -> impl FnMut() -> NodeDefinitionId {
    new_definition_id
}

#[cfg(test)]
pub fn new_definition_id() -> NodeDefinitionId {
    NodeDefinitionId::new(uuid::Uuid::new_v4().to_string()).unwrap()
}
pub fn started_names(facts: &[PendingNodeFact]) -> Vec<String> {
    facts
        .iter()
        .filter(|record| matches!(record.fact, NodeFact::Started(_)))
        .map(|record| record.meta.node_name.clone())
        .collect()
}
pub fn execution_id_of(execution: &ExecutionTree, node_name: &str) -> NodeExecutionId {
    execution
        .node_executions()
        .iter()
        .find(|node| node.node_name == node_name)
        .unwrap_or_else(|| panic!("node execution '{node_name}' must exist"))
        .id
        .clone()
}

#[cfg(test)]
impl ExecutionTree {
    pub(crate) fn complete_test_leaf(
        &mut self,
        id: &NodeExecutionId,
        new_id: &mut dyn FnMut() -> NodeExecutionId,
        timestamp: f64,
    ) -> Result<AppliedAdvance, crate::domain::workflow::WorkflowError> {
        let mut facts = Vec::new();
        let mut starts = Vec::new();
        self.apply_leaf_completion(
            id,
            &mut AdvanceEffects::Live {
                new_id,
                new_definition_id: &mut new_definition_id,
                facts: &mut facts,
                starts: &mut starts,
            },
            timestamp,
        )?;
        let decision = if starts.is_empty() {
            ExecutionAdvanceDecision::Persist
        } else {
            ExecutionAdvanceDecision::StartNodes(starts)
        };
        Ok(AppliedAdvance { decision, facts })
    }
}

#[cfg(test)]
pub(crate) mod definition_fixture {
    use crate::domain::provider_lifecycle::ProviderKind;
    use crate::domain::workflow::*;

    pub(crate) fn workflow(name: &str, nodes: Vec<NodeDefinition>) -> WorkflowDefinitionContent {
        WorkflowDefinitionContent {
            name: name.into(),
            description: "test".into(),
            nodes,
            ..Default::default()
        }
    }
    pub(crate) fn codex_session(name: &str) -> NodeDefinition {
        session(name, ProviderKind::Codex)
    }
    pub(crate) fn session(name: &str, provider: ProviderKind) -> NodeDefinition {
        NodeDefinition {
            name: name.into(),
            kind: NodeKind::Session(SessionSpec {
                provider,
                ..Default::default()
            }),
            ..Default::default()
        }
    }
    pub(crate) fn command(name: &str, command: &str) -> NodeDefinition {
        NodeDefinition {
            name: name.into(),
            kind: NodeKind::Command(CommandSpec {
                command: command.into(),
                env: Default::default(),
            }),
            ..Default::default()
        }
    }
    pub(crate) fn sequence(name: &str, children: Vec<ChildEntry>) -> NodeDefinition {
        NodeDefinition {
            name: name.into(),
            kind: NodeKind::Sequence(SequenceSpec {
                children,
                entry: None,
            }),
            ..Default::default()
        }
    }
    pub(crate) fn fanout(
        name: &str,
        children: Vec<ChildEntry>,
        items: Option<ItemsSource>,
    ) -> NodeDefinition {
        NodeDefinition {
            name: name.into(),
            kind: NodeKind::Fanout(FanoutSpec { children, items }),
            ..Default::default()
        }
    }
}
