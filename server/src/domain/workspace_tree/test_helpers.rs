use super::{
    WorkspaceExecution, WorkspaceIdentity, WorkspaceNodeKind, WorkspaceNodeStatus,
    WorkspaceNodeStatusClassification, WorkspaceTree, WorkspaceTreeNode,
};
use crate::domain::agent_session::aggregates::{AgentSession, AgentSessionTreeLocation};
use crate::domain::provider_lifecycle::ProviderKind;
use crate::domain::workflow::entities::workflow_execution::{
    RuntimeNodeExecution, RuntimeNodeExecutionStatus,
};
use crate::domain::workflow::services::test_helpers::execution_id as test_execution_id;
use crate::domain::workflow::{
    AgentActivityObservedFact, NodeDefinitionId, NodeFact, NodeKindName, WorkflowDefinitionContent,
};
use crate::domain::workflow::{ExecutionStatus, ExecutionTreeLaunch, NodeCompletionSignalState};

pub(super) const WORKSPACE: &str = "/repo";

pub(super) fn node(
    id: &str,
    parent_id: Option<&str>,
    kind: WorkspaceNodeKind,
) -> WorkspaceTreeNode {
    let leaf_or_branch = kind != WorkspaceNodeKind::Workflow;
    WorkspaceTreeNode {
        worktree: None,
        id: id.to_string(),
        parent_id: parent_id.map(str::to_string),
        sibling_order: 0,
        kind,
        title: id.to_string(),
        status: WorkspaceNodeStatus::Running,
        process_presence: Default::default(),
        status_classification: WorkspaceNodeStatusClassification::Active,
        background_failure: false,
        activity: (kind == WorkspaceNodeKind::WorkflowSession)
            .then(crate::domain::agent_session::SessionActivity::default),
        error_reason: None,
        updated_at_bits: 0.0_f64.to_bits(),
        execution_id: Some("execution".to_string()),
        node_execution_id: leaf_or_branch.then(|| format!("{id}-exec")),
        node_name: leaf_or_branch.then(|| id.to_string()),
        attempt: leaf_or_branch.then_some(1),
        retry_predecessor_id: None,
        past_attempt_ids: Vec::new(),
        is_retry_history: false,
        completion_signals: NodeCompletionSignalState::Pending,
        has_artifact: false,
        session: Default::default(),
        model: None,
        provider: None,
        can_rename: false,
        can_approve: false,
        can_retry: false,

        archive_stops_process: false,
        can_archive: false,
        display_command: None,
        shell: None,
        cwd: None,
        command_result: None,
        dynamic_fanout: false,
    }
}

pub(super) fn in_execution(
    mut node: WorkspaceTreeNode,
    execution_id: &str,
    order: u64,
) -> WorkspaceTreeNode {
    node.execution_id = Some(execution_id.to_string());
    node.sibling_order = order;
    node
}

pub(super) fn execution(
    execution_id: &str,
    launched_as: ExecutionTreeLaunch,
) -> WorkspaceExecution {
    WorkspaceExecution {
        unreadable_reason: None,
        started_at: 0.0,
        execution_id: execution_id.to_string(),
        launched_as,
        worktree_path: WORKSPACE.to_string(),
        workflow_name: "wf".to_string(),
        status: ExecutionStatus::Completed,
        updated_at: 1.0,
        archive: None,
        session: None,
    }
}

pub(super) fn tree(
    nodes: Vec<WorkspaceTreeNode>,
    executions: Vec<WorkspaceExecution>,
) -> WorkspaceTree {
    let mut tree = WorkspaceTree::restore(WORKSPACE, nodes).unwrap();
    tree.record_executions(executions);
    tree
}

pub(super) fn session_execution(
    session_id: &str,
    archive: bool,
) -> (Vec<WorkspaceTreeNode>, WorkspaceExecution) {
    let workspace = WorkspaceIdentity::new(WORKSPACE);
    let mut session = AgentSession::create(
        session_id,
        workspace,
        WORKSPACE,
        ProviderKind::Codex,
        Default::default(),
        AgentSessionTreeLocation::session_tree_root(session_id).unwrap(),
    )
    .unwrap();
    session.take_uncommitted_events();
    if archive {
        crate::domain::agent_session::test_helpers::archive_derived(&mut session);
    }
    let owner = in_execution(
        node(session_id, None, WorkspaceNodeKind::Workflow),
        session_id,
        0,
    );
    let mut leaf = in_execution(
        node(
            &format!("node-{session_id}"),
            Some(session_id),
            WorkspaceNodeKind::WorkflowSession,
        ),
        session_id,
        0,
    );
    leaf.node_execution_id = Some(session_id.to_string());
    leaf.session = crate::domain::workflow::NodeSessionUse::Current(session_id.to_string());
    let mut execution = execution(session_id, ExecutionTreeLaunch::Session);
    execution.session = Some(session);
    (vec![owner, leaf], execution)
}

pub(super) const EXECUTION_ID: &str = "00000000-0000-4000-8000-000000000901";

pub(super) fn observed_activity(
    activity: crate::domain::agent_session::AgentSessionActivity,
) -> Vec<NodeFact> {
    vec![NodeFact::AgentActivityObserved(AgentActivityObservedFact {
        activity,
    })]
}

pub(super) fn test_definition_id() -> NodeDefinitionId {
    NodeDefinitionId::new("00000000-0000-4000-8000-000000000001").unwrap()
}

pub(super) fn runtime_node(
    id: &str,
    execution_id: &str,
    status: RuntimeNodeExecutionStatus,
) -> RuntimeNodeExecution {
    RuntimeNodeExecution {
        placement: Default::default(),
        superseded_by: None,
        inheritance: Default::default(),
        id: test_execution_id(id),
        definition_id: test_definition_id(),
        execution_id: execution_id.to_string(),
        node_name: "test".to_string(),
        kind: NodeKindName::Command,
        attempt: 1,
        status,
        display_command: Some("cargo test".to_string()),
        shell: None,
        cwd: None,
        artifact: None,
        result_summary: None,
        token_usage: None,

        parent: None,
        completion_signals: NodeCompletionSignalState::Pending,
        started_at: 2.0,
        completed_at: None,
    }
}

pub(super) fn single_node_workflow(
    kind: crate::domain::workflow::NodeKind,
) -> WorkflowDefinitionContent {
    WorkflowDefinitionContent {
        name: "test".into(),
        description: "test".into(),
        entry: "test".into(),
        nodes: vec![crate::domain::workflow::NodeDefinition {
            name: "test".into(),
            kind,
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn projection_definition(
    nodes: &[crate::domain::workflow::entities::workflow_execution::RuntimeNodeExecution],
) -> crate::domain::workflow::ResolvedWorkflowDefinition {
    use crate::domain::workflow::*;
    let mut definitions = Vec::<NodeDefinition>::new();
    for n in nodes {
        if definitions.iter().any(|d| d.name == n.node_name) {
            continue;
        }
        let mut children: Vec<_> = nodes
            .iter()
            .filter(|c| c.parent.as_ref().is_some_and(|p| p.parent_id == n.id))
            .map(|c| crate::domain::workflow::SequenceChild {
                approval: c.status == RuntimeNodeExecutionStatus::WaitingApproval,
                isolated: c.inheritance.own_worktree().is_some(),
                name: c.node_name.clone(),
                inputs: vec![],
                lifetime: None,
                loop_guard: None,
                next: Next::To(Target::Exit),
            })
            .collect();
        if n.kind.is_composite_kind() && children.is_empty() {
            definitions.push(NodeDefinition {
                name: "child".into(),
                ..Default::default()
            });
            children.push(crate::domain::workflow::SequenceChild {
                approval: false,
                isolated: false,
                name: "child".into(),
                inputs: vec![],
                lifetime: None,
                loop_guard: None,
                next: crate::domain::workflow::Next::To(crate::domain::workflow::Target::Exit),
            });
        }
        let kind = match n.kind {
            NodeKindName::Session => NodeKind::Session {
                spec: Default::default(),
                artifact: None,
            },
            NodeKindName::Command => NodeKind::Command {
                spec: CommandSpec {
                    run: n.display_command.clone().unwrap(),
                    env: Default::default(),
                },
                artifact: None,
            },
            NodeKindName::Sequence => NodeKind::Sequence(SequenceSpec { children }),
            NodeKindName::Fanout => NodeKind::Fanout(FanoutSpec {
                children: children
                    .into_iter()
                    .map(|c| FanoutChild {
                        approval: c.approval,
                        isolated: c.isolated,
                        ..FanoutChild::reference(c.name)
                    })
                    .collect(),
            }),
        };
        definitions.push(NodeDefinition {
            name: n.node_name.clone(),
            kind,
            ..Default::default()
        });
    }
    WorkflowDefinitionContent {
        name: "workflow".into(),
        entry: nodes[0].node_name.clone(),
        nodes: definitions,
        ..Default::default()
    }
    .load(&mut entities::workflow_execution::test_helpers::new_definition_id)
    .unwrap()
}

pub(super) fn projection_records(
    nodes: &[crate::domain::workflow::entities::workflow_execution::RuntimeNodeExecution],
    ids: &[&str],
    sessions: &std::collections::HashMap<String, Vec<NodeFact>>,
    definition: Option<&crate::domain::workflow::ResolvedWorkflowDefinition>,
    updated_at: f64,
    failures: &std::collections::HashMap<crate::domain::workflow::NodeExecutionId, String>,
) -> Vec<crate::domain::workflow::NodeFactRecord> {
    use crate::domain::workflow::services::test_helpers::session_attached;
    use crate::domain::workflow::*;
    let workflow = definition
        .cloned()
        .unwrap_or_else(|| projection_definition(nodes));

    let mut records = Vec::new();
    let mut session_ids = ids.iter();
    for node in nodes {
        let meta = NodeFactMeta {
            tree_id: node.execution_id.clone(),
            node_execution_id: node.id.clone(),
            parent_id: node.parent.as_ref().map(|p| p.parent_id.clone()),
            kind: node.kind,
            node_name: node.node_name.clone(),
            attempt: node.attempt,
        };
        let root = records.is_empty().then(|| {
            Box::new(TreeRootFact {
                repository_root: Some("/repo".into()),
                workspace_identity: "/repo".into(),
                worktree_path: "/repo".into(),
                request: String::new(),
                workflow_name: "workflow".into(),
                launched_as: ExecutionTreeLaunch::Workflow,
                definition: Some(workflow.clone()),
            })
        });
        let mut push = |fact, time: f64| {
            records.push(NodeFactRecord {
                meta: meta.clone(),
                seq: records.len() as i64 + 1,
                timestamp_ms: (time * 1000.) as i64,
                fact,
            })
        };
        push(
            NodeFact::Started(StartedFact {
                root,
                definition_id: workflow.ids_by_display_name(&node.node_name).pop().unwrap(),
                inheritance: node.inheritance.clone(),
                parent: node.parent.clone(),
            }),
            node.started_at,
        );
        if let Some(command) = &node.display_command {
            push(
                NodeFact::CommandSpawned(CommandSpawnedFact {
                    display_command: command.clone(),
                    shell: None,
                    cwd: None,
                }),
                node.started_at,
            );
        }
        let session_id = if node.kind == NodeKindName::Session {
            session_ids.next()
        } else {
            None
        };
        if let Some(id) = session_id {
            push(session_attached(id), node.started_at);
        }
        push_result_facts(node, updated_at, &mut push);
        if let Some(facts) = session_id.and_then(|id| sessions.get(*id)) {
            for fact in facts {
                push(fact.clone(), updated_at);
            }
        }
        if let Some(reason) = failures.get(&node.id) {
            push(
                NodeFact::RuntimeFailureObserved(RuntimeFailureObservedFact {
                    reason: reason.clone(),
                    failure_kind: NodeExecutionFailureKind::InfrastructureCrash,
                }),
                updated_at,
            );
        }
    }
    records
}

fn push_result_facts(
    node: &crate::domain::workflow::entities::workflow_execution::RuntimeNodeExecution,
    updated_at: f64,
    push: &mut impl FnMut(NodeFact, f64),
) {
    use crate::domain::workflow::*;
    let end = node.completed_at.unwrap_or(updated_at);
    let settling = node.status != RuntimeNodeExecutionStatus::Running;
    let session_complete = node.kind == NodeKindName::Session && settling;
    if node.completion_signals == NodeCompletionSignalState::SubmitReceived || session_complete {
        push(
            NodeFact::SubmitReceived(SubmitReceivedFact { request_id: None }),
            end,
        );
    }
    if let Some(value) = &node.artifact {
        push(
            NodeFact::ArtifactProduced(ArtifactProducedFact {
                value: value.clone(),
                contract: None,
                request_id: None,
            }),
            end,
        );
    }
    if node.completion_signals == NodeCompletionSignalState::StopReceived || session_complete {
        push(
            NodeFact::StopReceived(StopReceivedFact {
                result_summary: None,
                token_usage: None,
                activity_after_stop:
                    crate::domain::agent_session::AgentSessionActivity::AwaitingInstruction,
            }),
            end,
        );
    }
    if node.superseded_by.is_some() {
        push(NodeFact::RetryRequested, end);
    } else if node.kind == NodeKindName::Command && settling {
        push(
            NodeFact::ProcessExited(ProcessExitedFact {
                exit_code: Some(0),
                result_summary: None,
                failure_reason: None,
                failure_kind: None,
            }),
            end,
        );
    }
}

pub(super) struct SingletonSessionRecords {
    pub records: Vec<crate::domain::workflow::NodeFactRecord>,
    pub source: crate::domain::workflow::NodeExecutionId,
    pub target: crate::domain::workflow::NodeExecutionId,
    pub inherited: crate::domain::workflow::NodeFactRecord,
}

pub(super) fn singleton_session_records() -> SingletonSessionRecords {
    use crate::domain::agent_session::AgentSessionActivity;
    use crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id;
    use crate::domain::workflow::value_objects::ConversationInheritance;
    use crate::domain::workflow::{
        ExecutionParentRef, LoopGuard, Next, NodeDefinition, SequenceChild, SequenceSpec, Target,
    };
    use crate::domain::workflow::{
        NodeFactRecord, NodeKind, SessionInheritedFact, SessionLifetime, SessionNodeRenamedFact,
        SessionSpec,
    };

    let mut workflow = single_node_workflow(NodeKind::Session {
        spec: SessionSpec::default(),
        artifact: None,
    });
    workflow.entry = "main".into();
    workflow.nodes.push(NodeDefinition {
        name: "main".into(),
        kind: NodeKind::Sequence(SequenceSpec {
            children: vec![
                SequenceChild {
                    approval: false,
                    isolated: false,
                    loop_guard: Some(LoopGuard {
                        max_iterations: 2.try_into().unwrap(),
                        on_exhausted: Target::Node("end".into()),
                    }),
                    next: Next::To(Target::Node("test".into())),
                    ..crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "test".into(),
                        inputs: vec![],
                        lifetime: Some(SessionLifetime::Singleton),
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Exit,
                        ),
                    }
                },
                crate::domain::workflow::SequenceChild {
                    approval: false,
                    isolated: false,
                    name: "end".into(),
                    inputs: vec![],
                    lifetime: None,
                    loop_guard: None,
                    next: crate::domain::workflow::Next::To(crate::domain::workflow::Target::Exit),
                },
            ],
        }),
        ..Default::default()
    });
    workflow.nodes.push(NodeDefinition {
        name: "end".into(),
        ..Default::default()
    });
    let definition = workflow.load(&mut new_definition_id).unwrap();
    let mut parent = runtime_node("main", EXECUTION_ID, RuntimeNodeExecutionStatus::Running);
    parent.node_name = "main".into();
    parent.kind = NodeKindName::Sequence;
    parent.display_command = None;
    let mut first = runtime_node("first", EXECUTION_ID, RuntimeNodeExecutionStatus::Completed);
    first.parent = Some(ExecutionParentRef::sequence_child(parent.id.clone()));
    first.kind = NodeKindName::Session;
    first.display_command = None;
    first.inheritance = ConversationInheritance::Fresh { worktree: None };
    let source = first.id.clone();
    let mut next = first.clone();
    next.id = test_execution_id("next");
    next.attempt = 2;
    next.status = RuntimeNodeExecutionStatus::Running;
    next.started_at = 4.0;
    next.inheritance = ConversationInheritance::Successor {
        source: source.clone(),
        worktree: None,
    };
    let mut facts = observed_activity(AgentSessionActivity::AwaitingAnswer);
    facts.push(NodeFact::SessionNodeRenamed(SessionNodeRenamedFact {
        name: "計画".into(),
    }));
    let target = next.id.clone();
    let records = projection_records(
        &[parent, first, next],
        &["agent"],
        &[("agent".into(), facts)].into(),
        Some(&definition),
        3.0,
        &Default::default(),
    );
    let started = records
        .iter()
        .find(|r| r.meta.node_execution_id == target && matches!(r.fact, NodeFact::Started(_)))
        .unwrap();
    let inherited = NodeFactRecord {
        meta: started.meta.clone(),
        seq: records.len() as i64 + 1,
        timestamp_ms: 5000,
        fact: NodeFact::SessionInherited(SessionInheritedFact {
            session_id: "agent".into(),
            source: source.clone(),
        }),
    };
    SingletonSessionRecords {
        records,
        source,
        target,
        inherited,
    }
}
