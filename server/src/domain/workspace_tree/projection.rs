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

/// 1 本の実行木から Workspace の木の節を作るための入力。
///
/// 実行木の状態（NodeExecution の一覧、接続、失敗の理由、時刻）と Session の状態は、`folded` の 1 つから
/// 読む。同じ事実の走査から導いた組なので、別の実行木や、別の時点の値を組み合わせられない。
/// ほかの項目は、事実から導けない値である。
pub struct RuntimeSnapshotNodeProjection<'a> {
    /// 実行木の状態と、その実行木が接続している Session の状態。
    pub folded: &'a crate::domain::workspace_tree::FoldedExecutionTree,
    /// Session を接続していない NodeExecution ごとの、プロセスが居るかを観測した値。
    pub process_presences: &'a std::collections::HashMap<
        crate::domain::workflow::NodeExecutionId,
        crate::domain::workflow::NodeProcessPresence,
    >,
    /// Session の ID ごとの、プロセスが居るかを観測した値。Session のプロセスは 1 つなので、観測も
    /// Session ごとに 1 つだけ持つ。行は、Terminal が対象にする Session（`ExecutionTree::terminal_session`）の
    /// 値を引く。同じ Session を対象にする行は、どれも同じ値を引く。
    pub session_presences:
        &'a std::collections::HashMap<String, crate::domain::workflow::NodeProcessPresence>,
    pub workspace_identity: &'a str,
    pub execution: &'a crate::domain::local_event::WorkflowExecutionMetadataRecord,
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
        folded,
        process_presences,
        session_presences,
        workspace_identity,
        execution,
    } = input;
    let presence_of =
        |node: &crate::domain::workflow::entities::workflow_execution::RuntimeNodeExecution| {
            match folded.tree().aggregate.terminal_session(node) {
                Some(session_id) => session_presences.get(session_id),
                None => process_presences.get(&node.id),
            }
            .copied()
            .unwrap_or_default()
        };
    let aggregate = &folded.tree().aggregate;
    let runtime_failure_reasons = &folded.tree().runtime_failure_reasons;
    let execution_id = aggregate.id.as_str();
    let workflow_definition = aggregate.workflow.as_ref();
    let node_executions = aggregate.node_executions.as_slice();

    let mut facts = vec![F::WorkflowStarted {
        execution_id: execution_id.to_string(),
        workflow_name: aggregate.workflow_name.clone(),
        worktree_path: workspace_identity.to_string(),
        timestamp: aggregate.started_at,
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
        if let Some(session_id) = folded.tree().aggregate.terminal_session(node) {
            facts.push(F::NodeAgentBound {
                execution_id: execution_id.to_string(),
                node_execution_id: node.id.to_string(),
                session_id: session_id.to_string(),
                timestamp: node.started_at,
            });
        }
        if node.kind == crate::domain::workflow::NodeKindName::Session {
            let session = folded.terminal_session_of(node).map(|(_, facts)| facts);
            facts.push(F::NodeActivityProjected {
                execution_id: execution_id.to_string(),
                node_execution_id: node.id.to_string(),
                activity: session.map(|facts| facts.activity()).unwrap_or_default(),
            });
            facts.push(F::NodeSessionDisplayNameProjected {
                execution_id: execution_id.to_string(),
                node_execution_id: node.id.to_string(),
                manual_name: session.and_then(|facts| facts.manual_name().map(str::to_owned)),
                provider_session_title: session
                    .and_then(|facts| facts.provider_session_title().map(str::to_owned)),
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
            aggregate.updated_at,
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
        node.delegate_waits_for_child = aggregate.delegate_waits_for_child(&runtime.id);
        node.has_artifact = runtime.artifact.is_some();
        node.process_presence = presence_of(runtime);
        node.can_retry =
            aggregate.is_active() && aggregate.can_retry_node(runtime, node.process_presence);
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
        node.worktree = runtime.inheritance.own_worktree().cloned();
        let session_not_attached = runtime.kind != crate::domain::workflow::NodeKindName::Session
            || folded
                .tree()
                .aggregate
                .connected_session(&runtime.id)
                .is_none();
        if let Some(reason) = runtime_failure_reasons
            .get(&runtime.id)
            .filter(|_| session_not_attached)
        {
            node.error_reason = Some(reason.clone());
        }
    }
    let archive_stops_process = node_executions
        .iter()
        .filter(|runtime| runtime.execution_id == execution_id)
        .any(|runtime| presence_of(runtime).archive_stops_process(runtime.kind));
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
