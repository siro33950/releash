use std::sync::Arc;

use crate::adaptor::gateway::local_event_store::LocalEventStore;

#[cfg(any(test, feature = "test-support"))]
use super::event::WorkflowEvent;
#[cfg(any(test, feature = "test-support"))]
use crate::domain::workflow::WorkflowExecutionSummary as WorkflowExecutionMetadata;

pub struct WorkflowSessionFactSeed<'a> {
    pub workflow_name: &'a str,
    pub request: &'a str,
    pub worktree_path: &'a str,
    pub provider: crate::domain::provider_lifecycle::ProviderKind,
    pub workflow_execution_id: &'a str,
    pub node_execution_id: &'a str,
    pub session_id: &'a str,
    pub initial_instruction_admitted: bool,
}

pub async fn seed_workflow_session_facts(
    store: &Arc<LocalEventStore>,
    seed: WorkflowSessionFactSeed<'_>,
) -> Result<(), String> {
    use crate::domain::workflow::{
        ChildEntry, ExecutionParentRef, ExecutionTreeLaunch, NodeDefinition, NodeFact,
        NodeFactMeta, NodeKind, NodeKindName, SequenceSpec, SessionAttachedFact, SessionSpec,
        StartedFact, TreeRootFact, WorkflowDefinitionContent,
    };

    if !super::fact_log::read_tree_records(store, seed.workflow_execution_id)
        .await
        .map_err(|error| error.to_string())?
        .is_empty()
    {
        return Ok(());
    }
    let definition = WorkflowDefinitionContent {
        name: seed.workflow_name.to_string(),
        description: String::new(),
        schemas: Default::default(),
        nodes: vec![
            NodeDefinition {
                name: "main".to_string(),
                kind: NodeKind::Sequence(SequenceSpec {
                    entry: None,
                    children: vec![ChildEntry::reference("impl")],
                }),
                artifact: None,
                input: Vec::new(),
                completion: crate::domain::workflow::NodeCompletion::default(),
                worktree: None,
            },
            NodeDefinition {
                name: "impl".to_string(),
                kind: NodeKind::Session(SessionSpec {
                    provider: seed.provider,
                    model: None,
                    permission: None,
                    facets: Default::default(),
                }),
                artifact: None,
                input: Vec::new(),
                completion: crate::domain::workflow::NodeCompletion::default(),
                worktree: None,
            },
        ],
        entry: "main".to_string(),
    };
    let root_meta = NodeFactMeta {
        tree_id: seed.workflow_execution_id.to_string(),
        node_execution_id: seed.workflow_execution_id.to_string(),
        parent_id: None,
        node_name: "main".to_string(),
        kind: NodeKindName::Sequence,
        attempt: 1,
    };
    let node_meta = NodeFactMeta {
        tree_id: seed.workflow_execution_id.to_string(),
        node_execution_id: seed.node_execution_id.to_string(),
        parent_id: Some(seed.workflow_execution_id.to_string()),
        node_name: "impl".to_string(),
        kind: NodeKindName::Session,
        attempt: 1,
    };
    super::fact_log::append_single_fact(
        store,
        &root_meta,
        &NodeFact::Started(StartedFact {
            worktree: None,
            parent: None,
            root: Some(Box::new(TreeRootFact {
                repository_root: None,
                workspace_identity: crate::domain::workspace_tree::WorkspaceIdentity::new(
                    seed.worktree_path,
                )
                .as_str()
                .to_string(),
                worktree_path: seed.worktree_path.to_string(),
                request: seed.request.to_string(),
                workflow_name: definition.name.clone(),
                definition: Some(definition),
                launched_as: ExecutionTreeLaunch::Workflow,
            })),
        }),
        1,
    )
    .await
    .map_err(|error| error.to_string())?;
    super::fact_log::append_single_fact(
        store,
        &node_meta,
        &NodeFact::Started(StartedFact {
            worktree: None,
            parent: Some(ExecutionParentRef::sequence_child(
                seed.workflow_execution_id,
            )),
            root: None,
        }),
        2,
    )
    .await
    .map_err(|error| error.to_string())?;
    super::fact_log::append_single_fact(
        store,
        &node_meta,
        &NodeFact::SessionAttached(SessionAttachedFact {
            session_id: seed.session_id.to_string(),
            provider_session_id: None,
            transcript_ref: None,
            initial_instruction_admitted: seed.initial_instruction_admitted,
        }),
        3,
    )
    .await
    .map_err(|error| error.to_string())
}

#[cfg(any(test, feature = "test-support"))]
pub async fn seed_canonical_execution(
    store: &Arc<LocalEventStore>,
    execution: &WorkflowExecutionMetadata,
    events: &[WorkflowEvent],
) {
    if events.is_empty() {
        // 事実列が既に seed 済みなら合成しない（既存の木を正とする）。
        let existing = super::fact_log::read_tree_records(store, &execution.execution_id)
            .await
            .unwrap();
        if existing.is_empty() {
            let synthesized = synthesized_metadata_events(execution);
            super::fact_log::append_facts_for_events(store, &synthesized)
                .await
                .unwrap();
        }
    } else {
        super::fact_log::append_facts_for_events(store, events)
            .await
            .unwrap();
    }
}

/// metadata のみの seed を fold（node_events）でも観測できるよう、
/// 状態に対応する最小の事実列を合成する。
#[cfg(any(test, feature = "test-support"))]
fn synthesized_metadata_events(execution: &WorkflowExecutionMetadata) -> Vec<WorkflowEvent> {
    use crate::domain::workflow::{
        ExecutionStatus, NodeDefinition, NodeKindName, WorkflowDefinitionContent,
    };

    let definition = WorkflowDefinitionContent {
        name: execution.workflow_name.clone(),
        description: String::new(),
        schemas: Default::default(),
        nodes: vec![NodeDefinition {
            name: "main".to_string(),
            kind: crate::domain::workflow::NodeKind::Session(
                crate::domain::workflow::SessionSpec::default(),
            ),
            artifact: None,
            input: Vec::new(),
            completion: crate::domain::workflow::NodeCompletion::default(),
            worktree: None,
        }],
        entry: "main".to_string(),
    };
    let root_node_execution_id = format!("{}-root", execution.execution_id);
    let mut events = vec![
        WorkflowEvent::ExecutionStarted {
            repository_root: None,
            execution_id: execution.execution_id.clone(),
            workflow_name: execution.workflow_name.clone(),
            worktree_path: execution.worktree_path.clone(),
            request: String::new(),
            definition,
            timestamp: execution.started_at,
        },
        WorkflowEvent::NodeStarted {
            worktree: None,
            execution_id: execution.execution_id.clone(),
            node_execution_id: root_node_execution_id.clone(),
            node_name: "main".to_string(),
            kind: NodeKindName::Session,
            attempt: 1,
            parent: None,
            timestamp: execution.started_at,
        },
    ];
    let settled_at = execution.completed_at.unwrap_or(execution.updated_at);
    match execution.status {
        ExecutionStatus::Completed => {
            events.push(WorkflowEvent::NodeSubmitReceived {
                execution_id: execution.execution_id.clone(),
                node_execution_id: root_node_execution_id.clone(),
                timestamp: settled_at,
            });
            events.push(WorkflowEvent::NodeStopReceived {
                execution_id: execution.execution_id.clone(),
                node_execution_id: root_node_execution_id,
                timestamp: settled_at,
            });
            events.push(WorkflowEvent::ExecutionCompleted {
                execution_id: execution.execution_id.clone(),
                total_token_usage: execution.total_token_usage.clone(),
                timestamp: settled_at,
            });
        }
        ExecutionStatus::Aborted => {
            events.push(WorkflowEvent::ExecutionAborted {
                execution_id: execution.execution_id.clone(),
                aborted_node: None,
                timestamp: settled_at,
            });
        }
        ExecutionStatus::Running => {}
        ExecutionStatus::Unreadable => {
            if let WorkflowEvent::NodeStarted { node_name, .. } = &mut events[1] {
                *node_name = "missing".into();
            }
        }
    }
    events
}

#[cfg(any(test, feature = "test-support"))]
pub async fn append_canonical_events(
    store: &Arc<LocalEventStore>,
    events: &[WorkflowEvent],
) -> Result<(), String> {
    super::fact_log::append_facts_for_events(store, events)
        .await
        .map_err(|error| error.to_string())
}

#[cfg(any(test, feature = "test-support"))]
pub async fn seed_unavailable_definition(
    store: &Arc<LocalEventStore>,
    tree_id: &str,
    workspace: &str,
    unavailable: &str,
) {
    use crate::adaptor::gateway::local_event_store::node_events::NewNodeEventRow;
    use crate::domain::workflow::*;
    let mut definition = serde_json::json!({
        "name": "stored workflow", "description": "", "entry": "main",
        "nodes": {
            "main": { "sequence": { "children": ["command", "session"] } },
            "command": { "command": "printf kept" },
            "session": { "session": { "provider": "codex" } },
            "unused": { "command": "true" }
        }
    });
    if unavailable == "main" {
        definition["nodes"]["main"]["sequence"]["output"] = serde_json::json!("session");
    } else {
        definition["nodes"][unavailable]["unrecognized_field"] = serde_json::json!(true);
    }
    let root = serde_json::json!({"root": {
        "workspaceIdentity": workspace, "worktreePath": workspace,
        "request": "work", "launchedAs": "workflow",
        "definition": definition
    }});
    store
        .append_node_event(
            NewNodeEventRow {
                tree_id: tree_id.into(),
                node_execution_id: tree_id.into(),
                parent_id: None,
                node_name: "main".into(),
                kind: "sequence".into(),
                attempt: 1,
                event_type: "started".into(),
                session_id: None,
                detail: root.to_string(),
            },
            Some(1),
        )
        .await
        .unwrap();
    let command = NodeFactMeta {
        tree_id: tree_id.into(),
        node_execution_id: format!("{tree_id}-command"),
        parent_id: Some(tree_id.into()),
        node_name: "command".into(),
        kind: NodeKindName::Command,
        attempt: 1,
    };
    let session = NodeFactMeta {
        node_execution_id: format!("{tree_id}-session"),
        node_name: "session".into(),
        kind: NodeKindName::Session,
        ..command.clone()
    };
    let started = NodeFact::Started(StartedFact {
        worktree: None,
        root: None,
        parent: Some(ExecutionParentRef::sequence_child(tree_id)),
    });
    for (index, (meta, fact)) in [
        (command.clone(), started.clone()),
        (command.clone(), NodeFact::CommandSpawned(CommandSpawnedFact { display_command: "printf kept".into(), shell: Some("/bin/sh".into()), cwd: Some(workspace.into()) })),
        (command.clone(), NodeFact::ArtifactProduced(ArtifactProducedFact { contract: None, value: serde_json::json!({"stdout":"kept", "stderr":"", "exit_code":0, "duration":10}), request_id: None })),
        (command, NodeFact::ProcessExited(ProcessExitedFact { exit_code: Some(0), result_summary: None, failure_reason: None, failure_kind: None })),
        (session.clone(), started),
        (session, NodeFact::SessionAttached(SessionAttachedFact { session_id: format!("{tree_id}-session"), provider_session_id: Some("provider-session".into()), transcript_ref: Some("/transcripts/session.jsonl".into()), initial_instruction_admitted: true })),
    ].iter().enumerate() {
        super::fact_log::append_single_fact(store, meta, fact, index as i64 + 2).await.unwrap();
    }
}
