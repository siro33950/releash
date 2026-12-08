use crate::domain::workflow::entities::workflow_execution::*;
#[cfg(test)]
pub fn execution(yaml: &str) -> ExecutionTree {
    let source = serde_saphyr::from_str::<
        crate::adaptor::gateway::workflow::schema::WorkflowDefinitionYaml,
    >(yaml)
    .unwrap()
    .into_content();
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
pub fn definition_id_source() -> impl FnMut() -> NodeDefinitionId {
    new_definition_id
}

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
