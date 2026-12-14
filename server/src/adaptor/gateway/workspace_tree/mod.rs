pub(crate) mod execution_reads;
pub(crate) mod query_service;
pub(crate) mod repository;

pub(crate) use query_service::SqliteWorkspaceQueryService;
pub(crate) use repository::SqliteWorkspaceTreeRepository;

fn snapshot_nodes(
    workspace: &str,
    folded: &crate::domain::workspace_tree::FoldedExecutionTree,
    record: &crate::domain::local_event::WorkflowExecutionMetadataRecord,
    processes: &Option<std::sync::Arc<dyn crate::domain::workflow::NodeProcessReader>>,
) -> Result<
    Vec<crate::domain::workspace_tree::WorkspaceTreeNode>,
    crate::domain::workflow::WorkflowError,
> {
    use crate::domain::workspace_tree::RuntimeSnapshotNodeProjection;
    let mut process_presences = std::collections::HashMap::new();
    let mut session_presences = std::collections::HashMap::new();
    if let Some(processes) = processes {
        for node in &folded.tree().aggregate.node_executions {
            match folded.tree().aggregate.connected_session(&node.id) {
                Some(session_id) => {
                    if !session_presences.contains_key(session_id) {
                        session_presences.insert(
                            session_id.to_owned(),
                            processes.presence(workspace, &node.id, node.kind, Some(session_id))?,
                        );
                    }
                }
                None => {
                    process_presences.insert(
                        node.id.clone(),
                        processes.presence(workspace, &node.id, node.kind, None)?,
                    );
                }
            }
        }
    }
    crate::domain::workspace_tree::runtime_snapshot_nodes(RuntimeSnapshotNodeProjection {
        folded,
        process_presences: &process_presences,
        session_presences: &session_presences,
        workspace_identity: workspace,
        execution: record,
    })
    .map_err(|reason| record_projection_error(&reason))
}

fn record_projection_error(context: &str) -> crate::domain::workflow::WorkflowError {
    let correlation_id = uuid::Uuid::new_v4();
    log::error!("Workspace query record invariant failure [{correlation_id}]: {context}");
    crate::domain::workflow::WorkflowError::CorruptStoredState(format!(
        "{context} (correlation_id={correlation_id})"
    ))
}

fn background_failures(
    nodes: &[crate::domain::workspace_tree::WorkspaceTreeNode],
    failures: &dyn crate::domain::failure::FailureRecordRepository,
) -> Vec<(String, String)> {
    let mut seen = std::collections::HashSet::new();
    let mut targets = nodes
        .iter()
        .flat_map(|node| {
            [
                Some(node.id.as_str()),
                node.node_execution_id.as_deref(),
                node.execution_id.as_deref(),
            ]
        })
        .flatten()
        .rev()
        .filter(|target| seen.insert(*target))
        .collect::<Vec<_>>();
    targets.reverse();
    targets
        .into_iter()
        .flat_map(|target| {
            failures
                .attention_messages(target)
                .into_iter()
                .map(move |message| (target.to_string(), message))
        })
        .collect()
}
