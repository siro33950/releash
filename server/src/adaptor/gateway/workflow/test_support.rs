use std::sync::Arc;

use crate::adaptor::gateway::local_event_store::LocalEventStore;

#[cfg(any(test, feature = "test-support"))]
use crate::domain::workflow::PendingNodeFact;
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
        ExecutionParentRef, ExecutionTreeLaunch, Next, NodeDefinition, NodeFact, NodeFactMeta,
        NodeKind, NodeKindName, SequenceChild, SequenceSpec, SessionAttachedFact, SessionSpec,
        StartedFact, Target, TreeRootFact, WorkflowDefinitionContent,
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
                    children: vec![SequenceChild {
                        name: "impl".into(),
                        inputs: vec![],
                        loop_guard: None,
                        next: Next::To(Target::Exit),
                    }],
                }),
                input: Vec::new(),
                approval: false,
                isolated: false,
            },
            NodeDefinition {
                name: "impl".to_string(),
                kind: NodeKind::Session {
                    spec: SessionSpec {
                        lifetime: Default::default(),
                        provider: seed.provider,
                        model: None,
                        permission: None,
                        prompts: Default::default(),
                    },
                    artifact: None,
                },
                input: Vec::new(),
                approval: false,
                isolated: false,
            },
        ],
        entry: "main".to_string(),
    };
    use crate::domain::workflow::{NodeDefinitionIdSource, NodeExecutionId};
    let source = super::runtime_command_gateway::NodeDefinitionIds;
    let definition = definition
        .load(&mut || source.next_id())
        .map_err(|e| e.to_string())?;
    let child = definition
        .ids_by_display_name("impl")
        .pop()
        .expect("fixture defines impl");
    let root_id =
        NodeExecutionId::new(seed.workflow_execution_id.to_owned()).map_err(|e| e.to_string())?;
    let root_meta = NodeFactMeta {
        tree_id: seed.workflow_execution_id.to_string(),
        node_execution_id: root_id.clone(),
        parent_id: None,
        node_name: "main".to_string(),
        kind: NodeKindName::Sequence,
        attempt: 1,
    };
    let node_meta = NodeFactMeta {
        tree_id: seed.workflow_execution_id.to_string(),
        node_execution_id: NodeExecutionId::new(seed.node_execution_id.to_owned())
            .map_err(|e| e.to_string())?,
        parent_id: Some(root_id.clone()),
        node_name: "impl".to_string(),
        kind: NodeKindName::Session,
        attempt: 1,
    };
    super::fact_log::append_single_fact(
        store,
        &root_meta,
        &NodeFact::Started(StartedFact {
            definition_id: definition.entry().clone(),
            inheritance: Default::default(),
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
                workflow_name: definition.name().into(),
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
            definition_id: child,
            inheritance: Default::default(),
            parent: Some(ExecutionParentRef::sequence_child(root_id)),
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
    facts: &[PendingNodeFact],
) {
    if !facts.is_empty() {
        super::fact_log::append_facts(store, facts).await.unwrap();
        return;
    }
    if !super::fact_log::read_tree_records(store, &execution.execution_id)
        .await
        .unwrap()
        .is_empty()
    {
        return;
    }
    let facts = synthesized_metadata_facts(execution);
    super::fact_log::append_facts(store, &facts).await.unwrap();
}

fn synthesized_metadata_facts(execution: &WorkflowExecutionMetadata) -> Vec<PendingNodeFact> {
    use crate::domain::workflow::*;
    let source = super::runtime_command_gateway::NodeDefinitionIds;
    let definition = WorkflowDefinitionContent {
        name: execution.workflow_name.clone(),
        nodes: vec![NodeDefinition {
            name: "main".into(),
            ..NodeDefinition::default()
        }],
        ..WorkflowDefinitionContent::default()
    }
    .load(&mut || source.next_id())
    .unwrap();
    let meta = NodeFactMeta {
        tree_id: execution.execution_id.clone(),
        node_execution_id: NodeExecutionId::new(format!("{}-root", execution.execution_id))
            .unwrap(),
        parent_id: None,
        node_name: "main".into(),
        kind: NodeKindName::Session,
        attempt: 1,
    };
    let started = NodeFact::Started(StartedFact {
        definition_id: if execution.status == ExecutionStatus::Unreadable {
            source.next_id()
        } else {
            definition.entry().clone()
        },
        inheritance: Default::default(),
        parent: None,
        root: Some(Box::new(TreeRootFact {
            repository_root: None,
            workspace_identity: execution.worktree_path.clone(),
            worktree_path: execution.worktree_path.clone(),
            request: String::new(),
            workflow_name: execution.workflow_name.clone(),
            definition: Some(definition),
            launched_as: ExecutionTreeLaunch::Workflow,
        })),
    });
    let mut facts = vec![PendingNodeFact {
        meta: meta.clone(),
        timestamp: execution.started_at,
        fact: started,
    }];
    if execution.status == ExecutionStatus::Completed {
        let timestamp = execution.completed_at.unwrap_or(execution.updated_at);
        for fact in [
            NodeFact::SubmitReceived(SubmitReceivedFact { request_id: None }),
            NodeFact::StopReceived(StopReceivedFact {
                result_summary: None,
                token_usage: Some(execution.total_token_usage.clone()),
                activity_after_stop:
                    crate::domain::agent_session::AgentSessionActivity::AwaitingInstruction,
            }),
            NodeFact::ExecutionCompleted,
        ] {
            facts.push(PendingNodeFact {
                meta: meta.clone(),
                timestamp,
                fact,
            });
        }
    }
    facts
}

pub async fn append_canonical_events(
    store: &Arc<LocalEventStore>,
    facts: &[PendingNodeFact],
) -> Result<(), String> {
    super::fact_log::append_facts(store, facts)
        .await
        .map_err(|e| e.to_string())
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
    let content = super::test_helpers::parse_workflow_yaml(
        "name: stored-workflow\ndescription: test\nnodes:\n  main: {sequence: {children: [{command: {next: session}}, {session: {next: exit}}]}}\n  command: {command: {run: printf kept}}\n  session: {session: {provider: codex}}\n  unused: {command: {run: 'true'}}",
    ).unwrap();
    let mut next = 0;
    let definition = content
        .load(&mut || {
            next += 1;
            NodeDefinitionId::new(format!("00000000-0000-4000-8000-{next:012x}")).unwrap()
        })
        .unwrap();
    let command_id = definition.ids_by_display_name("command").pop().unwrap();
    let session_id = definition.ids_by_display_name("session").pop().unwrap();
    let unavailable_id = definition.ids_by_display_name(unavailable).pop().unwrap();
    let fact = NodeFact::Started(StartedFact {
        definition_id: definition.entry().clone(),
        parent: None,
        inheritance: Default::default(),
        root: Some(Box::new(TreeRootFact {
            repository_root: None,
            workspace_identity: workspace.into(),
            worktree_path: workspace.into(),
            request: "work".into(),
            launched_as: ExecutionTreeLaunch::Workflow,
            workflow_name: definition.name().into(),
            definition: Some(definition),
        })),
    });
    let mut root: serde_json::Value =
        serde_json::from_str(&super::fact_codec::encode_detail(&fact).unwrap()).unwrap();
    let node = root["root"]["definition"]["nodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|node| node["id"] == unavailable_id.as_str())
        .unwrap();
    node["approval"] = serde_json::json!("unsupported");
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
        node_execution_id: NodeExecutionId::new(format!("{tree_id}-command")).unwrap(),
        parent_id: Some(NodeExecutionId::new(tree_id.into()).unwrap()),
        node_name: "command".into(),
        kind: NodeKindName::Command,
        attempt: 1,
    };
    let session = NodeFactMeta {
        node_execution_id: NodeExecutionId::new(format!("{tree_id}-session")).unwrap(),
        node_name: "session".into(),
        kind: NodeKindName::Session,
        ..command.clone()
    };
    let started = |id| {
        NodeFact::Started(StartedFact {
            definition_id: id,
            inheritance: Default::default(),
            root: None,
            parent: Some(ExecutionParentRef::sequence_child(
                NodeExecutionId::new(tree_id.into()).unwrap(),
            )),
        })
    };
    for (index, (meta, fact)) in [
        (command.clone(), started(command_id)),
        (
            command.clone(),
            NodeFact::CommandSpawned(CommandSpawnedFact {
                display_command: "printf kept".into(),
                shell: Some("/bin/sh".into()),
                cwd: Some(workspace.into()),
            }),
        ),
        (
            command.clone(),
            NodeFact::ArtifactProduced(ArtifactProducedFact {
                contract: None,
                value: super::fact_codec::workflow_value_from_json(
                    serde_json::json!({"stdout":"kept", "stderr":"", "exit_code":0, "duration":10}),
                ),
                request_id: None,
            }),
        ),
        (
            command,
            NodeFact::ProcessExited(ProcessExitedFact {
                exit_code: Some(0),
                result_summary: None,
                failure_reason: None,
                failure_kind: None,
            }),
        ),
        (session.clone(), started(session_id)),
        (
            session,
            NodeFact::SessionAttached(SessionAttachedFact {
                session_id: format!("{tree_id}-session"),
                provider_session_id: Some("provider-session".into()),
                transcript_ref: Some("/transcripts/session.jsonl".into()),
                initial_instruction_admitted: true,
            }),
        ),
    ]
    .iter()
    .enumerate()
    {
        super::fact_log::append_single_fact(store, meta, fact, index as i64 + 2)
            .await
            .unwrap();
    }
}
