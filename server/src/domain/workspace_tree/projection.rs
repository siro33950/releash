fn command_result_from_value(
    value: &crate::domain::workflow::WorkflowValue,
) -> Option<crate::domain::workspace_tree::WorkspaceCommandResult> {
    Some(crate::domain::workspace_tree::WorkspaceCommandResult {
        exit_code: value.get("exit_code")?.as_i64()?,
        duration: value.get("duration")?.as_u64()?,
        stdout: value.get("stdout")?.as_str()?.to_string(),
        stderr: value.get("stderr")?.as_str()?.to_string(),
    })
}

pub struct RuntimeSnapshotNodeProjection<'a> {
    pub runtime_failure_reasons:
        &'a std::collections::HashMap<crate::domain::workflow::NodeExecutionId, String>,
    pub process_presences: &'a std::collections::HashMap<
        crate::domain::workflow::NodeExecutionId,
        crate::domain::workflow::NodeProcessPresence,
    >,
    pub execution_id: &'a str,
    pub workflow_name: &'a str,
    pub workspace_identity: &'a str,
    pub workflow_definition: Option<&'a crate::domain::workflow::ResolvedWorkflowDefinition>,
    pub node_executions:
        &'a [crate::domain::workflow::entities::workflow_execution::RuntimeNodeExecution],
    pub delegate_waiting_node_ids:
        &'a std::collections::HashSet<crate::domain::workflow::NodeExecutionId>,
    pub execution_active: bool,
    pub started_at: f64,
    pub updated_at: f64,
    pub execution: &'a crate::domain::local_event::WorkflowExecutionMetadataRecord,

    pub session_activities: &'a std::collections::HashMap<
        crate::domain::workflow::NodeExecutionId,
        crate::domain::workflow::AgentSessionActivity,
    >,
    pub session_display_names: &'a std::collections::HashMap<
        crate::domain::workflow::NodeExecutionId,
        crate::domain::workflow::services::fact_replay::SessionDisplayNameInputs,
    >,
}

/// 1 本の実行木から、Workspace の木の節を作る。
///
/// 読み込めない実行木からは節を作らず、空の並びを返す。
pub fn runtime_snapshot_nodes(
    input: RuntimeSnapshotNodeProjection<'_>,
) -> Result<Vec<crate::domain::workspace_tree::WorkspaceTreeNode>, String> {
    if input.execution.status == crate::domain::workflow::ExecutionStatus::Unreadable {
        return Ok(Vec::new());
    }
    use crate::domain::workspace_tree::{
        WorkspaceStructureFact as F, WorkspaceTree, WorkspaceTreeProjector,
    };
    let RuntimeSnapshotNodeProjection {
        runtime_failure_reasons,
        process_presences,
        execution_id,
        workflow_name,
        workspace_identity,
        workflow_definition,
        node_executions,
        delegate_waiting_node_ids,
        execution_active,
        started_at,
        updated_at,
        execution,
        session_activities,
        session_display_names,
    } = input;

    let mut facts = vec![F::WorkflowStarted {
        execution_id: execution_id.to_string(),
        workflow_name: workflow_name.to_string(),
        worktree_path: workspace_identity.to_string(),
        timestamp: started_at,
    }];
    let predecessors =
        crate::domain::workflow::entities::workflow_execution::predecessors_by_successor(
            node_executions,
        );
    for node in node_executions
        .iter()
        .filter(|node| node.execution_id == execution_id)
    {
        facts.push(F::NodeStarted {
            execution_id: execution_id.to_string(),
            node_execution_id: node.id.to_string(),
            node_name: node.node_name.clone(),
            kind: node.kind,
            attempt: node.attempt,
            parent: node.parent.clone(),
            dynamic_fanout: workflow_definition
                .and_then(|definition| definition.node(&node.definition_id))
                .is_some_and(|definition| definition.is_dynamic_fanout()),
            timestamp: node.started_at,
        });
        if let Some(predecessor) = predecessors.get(&node.id) {
            facts.push(F::NodeRetryLinked {
                execution_id: execution_id.to_string(),
                node_execution_id: node.id.to_string(),
                predecessor_node_execution_id: predecessor.to_string(),
            });
        }
        if let Some(session_id) = node.session_id.as_deref() {
            facts.push(F::NodeAgentBound {
                execution_id: execution_id.to_string(),
                node_execution_id: node.id.to_string(),
                session_id: session_id.to_string(),
                timestamp: node.started_at,
            });
        }
        if node.kind == crate::domain::workflow::NodeKindName::Session {
            facts.push(F::NodeActivityProjected {
                execution_id: execution_id.to_string(),
                node_execution_id: node.id.to_string(),
                activity: session_activities
                    .get(&node.id)
                    .copied()
                    .unwrap_or_default(),
            });
            let display_name = session_display_names
                .get(&node.id)
                .cloned()
                .unwrap_or_default();
            facts.push(F::NodeSessionDisplayNameProjected {
                execution_id: execution_id.to_string(),
                node_execution_id: node.id.to_string(),
                manual_name: display_name.manual_name,
                provider_session_title: display_name.provider_session_title,
            });
        }
        if let Some(display_command) = &node.display_command {
            facts.push(F::NodeCommandPrepared {
                execution_id: execution_id.to_string(),
                node_execution_id: node.id.to_string(),
                display_command: display_command.clone(),
                shell: node.shell.clone(),
                cwd: node.cwd.clone(),
                timestamp: node.started_at,
            });
        }
        use super::value_objects::NodeTimestampObservation as T;
        for observation in T::snapshot(
            node.started_at,
            node.completed_at,
            node.status,
            node.artifact.is_some(),
            updated_at,
        )
        .skip(1)
        {
            let timestamp = observation.timestamp();
            let fact = match observation {
                T::Artifact(_) => F::NodeArtifactProduced {
                    execution_id: execution_id.into(),
                    node_execution_id: node.id.to_string(),
                    command_result_candidate: node
                        .artifact
                        .as_ref()
                        .and_then(command_result_from_value),
                    timestamp,
                },
                T::Approval(_) => F::NodeApprovalRequested {
                    execution_id: execution_id.into(),
                    node_execution_id: node.id.to_string(),
                    timestamp,
                },
                T::Completed(_) => F::NodeCompleted {
                    execution_id: execution_id.into(),
                    node_execution_id: node.id.to_string(),
                    timestamp,
                },
                T::Started(_) | T::Bound(_) | T::Prepared(_) => {
                    unreachable!("snapshot emits only artifact and state after start")
                }
            };
            facts.push(fact);
        }
    }
    facts.push(F::WorkflowSummaryProjected {
        execution_id: execution.execution_id.clone(),
        workflow_name: execution.workflow_name.clone(),
        status: execution.status,
        updated_at: f64::from_bits(execution.updated_at_bits),
    });
    let mut tree = WorkspaceTree::empty(workspace_identity);
    WorkspaceTreeProjector::project(&mut tree, facts).map_err(|error| error.to_string())?;
    for runtime in node_executions
        .iter()
        .filter(|runtime| runtime.execution_id == execution_id)
    {
        let Some(node) = tree.execution_node_mut(execution_id, runtime.id.as_str()) else {
            continue;
        };
        node.completion_signals = runtime.completion_signals;
        node.delegate_waits_for_child = delegate_waiting_node_ids.contains(&runtime.id);
        node.has_artifact = runtime.artifact.is_some();
        node.process_presence = process_presences
            .get(&runtime.id)
            .copied()
            .unwrap_or_default();
        node.can_retry = execution_active && runtime.can_retry(node.process_presence);
        node.provider = workflow_definition
            .and_then(|definition| definition.node(&runtime.definition_id))
            .and_then(|definition| match &definition.kind {
                crate::domain::workflow::ResolvedNodeKind::Session(spec) => Some(spec.provider),
                _ => None,
            });
        node.model = workflow_definition
            .and_then(|definition| definition.node(&runtime.definition_id))
            .and_then(|definition| match &definition.kind {
                crate::domain::workflow::ResolvedNodeKind::Session(spec) => spec.model.clone(),
                _ => None,
            });
        node.worktree = runtime.worktree.clone();
        let session_not_attached = runtime.kind != crate::domain::workflow::NodeKindName::Session
            || runtime.session_id.is_none();
        if let Some(reason) = runtime_failure_reasons
            .get(&runtime.id)
            .filter(|_| session_not_attached)
        {
            node.error_reason = Some(reason.clone());
        }
        node.can_resume_session = runtime.can_resume_session(node.process_presence);
    }
    let archive_stops_process = node_executions
        .iter()
        .filter(|runtime| runtime.execution_id == execution_id)
        .any(|runtime| {
            process_presences
                .get(&runtime.id)
                .copied()
                .unwrap_or_default()
                .archive_stops_process(runtime.kind)
        });
    if let Some(workflow) = tree.workflow_node_mut(execution_id) {
        workflow.archive_stops_process = archive_stops_process;
    }
    tree.recompute_status_classifications();
    Ok(tree
        .nodes()
        .iter()
        .filter(|node| node.execution_id.as_deref() == Some(execution_id))
        .cloned()
        .collect())
}

#[cfg(test)]
#[path = "projection_test.rs"]
mod projection_tests;
