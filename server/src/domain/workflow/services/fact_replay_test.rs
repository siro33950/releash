use super::observe_nothing;
use super::*;
use crate::domain::agent_session::AgentSessionActivity;
use crate::domain::provider_lifecycle::ProviderKind;
use crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id;
use crate::domain::workflow::entities::workflow_execution::{
    predecessors_by_successor, NodeSubmitRejection, RuntimeNodeExecutionStatus, TransitionOutcome,
};
use crate::domain::workflow::services::test_helpers::execution_id as test_execution_id;
use crate::domain::workflow::services::test_helpers::session_attached as attached;
use crate::domain::workflow::ExecutionStatus;
use crate::domain::workflow::WorkflowValue;
use crate::domain::workflow::{
    AgentActivityObservedFact, ApprovalGrantedFact, ArtifactProducedFact, CommandSpec,
    ExecutionParentRef, ExecutionTreeLaunch, FanoutSpec, NodeCompletionSignal, NodeDefinition,
    NodeExecutionFailureKind, NodeExecutionStatus, NodeFactMeta, NodeKind, RuntimeExecutionState,
    RuntimeFailureObservedFact, SequenceChild, SequenceSpec, SessionAttachedFact,
    SessionExecutionTreeRootFacts, StartedFact, StopReceivedFact, SubmitReceivedFact,
    WorkflowDefinitionContent,
};

use crate::domain::agent_session::{
    aggregates::AgentSessionLifecycle,
    services::{SessionFactsView, TreeSessionFacts},
};
use crate::domain::workspace_tree::{ExecutionTreeFold, FoldedExecutionTree};

fn folded_sessions(records: &[NodeFactRecord]) -> FoldedExecutionTree {
    ExecutionTreeFold::from_records(TREE, records)
        .unwrap()
        .unwrap()
        .1
}

fn derive_session_facts(
    records: &[NodeFactRecord],
    node: &NodeExecutionId,
    id: &str,
) -> SessionFactsView {
    let mut sessions = TreeSessionFacts::new(TREE);
    for record in records {
        sessions.push(record).unwrap();
    }
    assert_eq!(sessions.connections().current_node(id), Some(node));
    sessions.views().remove(id).unwrap().as_ref().clone()
}

const TREE: &str = "root-exec";

struct FactLog {
    seq: i64,
    records: Vec<NodeFactRecord>,
    definition: Option<ResolvedWorkflowDefinition>,
}

impl FactLog {
    fn new() -> Self {
        Self {
            seq: 0,
            records: Vec::new(),
            definition: None,
        }
    }

    fn push(&mut self, meta: NodeFactMeta, fact: NodeFact) {
        if let NodeFact::Started(StartedFact {
            root: Some(root), ..
        }) = &fact
        {
            self.definition = root.definition.clone();
        }
        self.seq += 1;
        self.records.push(NodeFactRecord {
            meta,
            seq: self.seq,
            timestamp_ms: self.seq * 1000,
            fact,
        });
    }
}

fn meta(
    node_execution_id: &str,
    parent_id: Option<&str>,
    node_name: &str,
    kind: NodeKindName,
    attempt: u32,
) -> NodeFactMeta {
    NodeFactMeta {
        tree_id: TREE.to_string(),
        node_execution_id: test_execution_id(node_execution_id),
        parent_id: parent_id.map(test_execution_id),
        node_name: node_name.to_string(),
        kind,
        attempt,
    }
}

fn session_leaf(name: &str) -> NodeDefinition {
    NodeDefinition {
        name: name.to_string(),
        ..NodeDefinition::default()
    }
}

fn codex_session(name: &str) -> NodeDefinition {
    NodeDefinition {
        kind: NodeKind::Session {
            spec: crate::domain::workflow::SessionSpec {
                provider: ProviderKind::Codex,
                ..Default::default()
            },
            artifact: None,
        },
        ..session_leaf(name)
    }
}

fn command_leaf(name: &str) -> NodeDefinition {
    NodeDefinition {
        name: name.to_string(),
        kind: NodeKind::Command {
            spec: CommandSpec {
                run: "true".to_string(),
                env: Default::default(),
            },
            artifact: None,
        },
        ..NodeDefinition::default()
    }
}

fn sequence_node(name: &str, children: Vec<SequenceChild>) -> NodeDefinition {
    NodeDefinition {
        name: name.to_string(),
        kind: NodeKind::Sequence(SequenceSpec { children }),
        ..NodeDefinition::default()
    }
}

fn fanout_node(name: &str, children: Vec<SequenceChild>) -> NodeDefinition {
    NodeDefinition {
        name: name.to_string(),
        kind: NodeKind::Fanout(FanoutSpec {
            children: children
                .into_iter()
                .map(|c| crate::domain::workflow::FanoutChild {
                    approval: c.approval,
                    isolated: c.isolated,
                    ..crate::domain::workflow::FanoutChild::reference(c.name)
                })
                .collect(),
        }),
        ..NodeDefinition::default()
    }
}

fn workflow_definition(nodes: Vec<NodeDefinition>, entry: &str) -> WorkflowDefinitionContent {
    WorkflowDefinitionContent {
        name: "wf".to_string(),
        description: String::new(),
        schemas: Default::default(),
        nodes,
        entry: entry.to_string(),
    }
}

fn workflow_root(definition: WorkflowDefinitionContent) -> TreeRootFact {
    TreeRootFact {
        repository_root: None,
        workspace_identity: "/repo".to_string(),
        worktree_path: "/repo".to_string(),
        request: "please work".to_string(),
        workflow_name: definition.name.clone(),
        definition: Some(definition.load(&mut new_definition_id).unwrap()),
        launched_as: ExecutionTreeLaunch::Workflow,
    }
}

fn session_root() -> TreeRootFact {
    let NodeFact::Started(StartedFact {
        inheritance:
            crate::domain::workflow::value_objects::ConversationInheritance::Never { worktree: None },
        root: Some(root),
        ..
    }) = SessionExecutionTreeRootFacts::new(
        TREE,
        new_definition_id(),
        "/repo",
        "/repo",
        ProviderKind::Codex,
        None,
    )
    .unwrap()
    .started
    else {
        unreachable!();
    };
    *root
}

fn standalone_log(path: &str, completed: bool) -> (FactLog, NodeFactMeta) {
    let seed = SessionExecutionTreeRootFacts::new(
        TREE,
        new_definition_id(),
        path,
        path,
        ProviderKind::Codex,
        None,
    )
    .unwrap();
    let root_meta = seed.meta.clone();
    let mut log = FactLog::new();
    for (meta, fact) in seed.into_facts() {
        if completed || !matches!(fact, NodeFact::StandaloneSessionNodeCompleted) {
            log.push(meta, fact);
        }
    }
    (log, root_meta)
}

fn completed_standalone_log(path: &str) -> (FactLog, NodeFactMeta) {
    standalone_log(path, true)
}

fn legacy_standalone_log(path: &str) -> (FactLog, NodeFactMeta) {
    standalone_log(path, false)
}

#[test]
fn test_単独session新規起動_nodeは完了済みでstopとsubmitを受け付けない() {
    // Given
    let (mut log, root_meta) = completed_standalone_log("/repo");
    let initial = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
    assert_eq!(initial.aggregate.state(), &RuntimeExecutionState::Running);
    assert_eq!(
        node_status(&initial, TREE),
        RuntimeNodeExecutionStatus::Completed
    );

    // When
    log.push(root_meta.clone(), stop());
    log.push(root_meta, submit());
    let folded = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
    // Then
    assert_eq!(folded.aggregate.state(), &RuntimeExecutionState::Running);
    assert_eq!(
        folded
            .aggregate
            .node_execution(&test_execution_id(TREE))
            .unwrap()
            .completion_signals,
        crate::domain::workflow::NodeCompletionSignalState::Pending
    );
    assert_eq!(
        folded_sessions(&log.records)
            .session_of(&test_execution_id(TREE))
            .unwrap()
            .1
            .activity()
            .current(),
        AgentSessionActivity::AwaitingInstruction
    );
}

#[test]
fn test_完了済みsession_nodeはworkflowと単独の両方で後続stopをactivityだけに反映する() {
    // Given
    let mut workflow = FactLog::new();
    let workflow_root_meta = meta("workflow-root", None, "root", NodeKindName::Fanout, 1);
    let workflow_meta = meta(
        "workflow-session",
        Some("workflow-root"),
        "main",
        NodeKindName::Session,
        1,
    );
    workflow.push(
        workflow_root_meta,
        started_root(workflow_root(workflow_definition(
            vec![
                fanout_node(
                    "root",
                    vec![
                        crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "main".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Node("pending".into()),
                            ),
                        },
                        crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "pending".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Exit,
                            ),
                        },
                    ],
                ),
                session_leaf("main"),
                session_leaf("pending"),
            ],
            "root",
        ))),
    );
    workflow.push_child(
        workflow_meta.clone(),
        ExecutionParentRef::fanout_child(test_execution_id("workflow-root"), None, 0),
    );
    workflow.push_child(
        meta(
            "pending-session",
            Some("workflow-root"),
            "pending",
            NodeKindName::Session,
            1,
        ),
        ExecutionParentRef::fanout_child(test_execution_id("workflow-root"), None, 1),
    );
    workflow.push(workflow_meta.clone(), attached("workflow-agent"));
    workflow.push(workflow_meta.clone(), submit());
    workflow.push(workflow_meta.clone(), stop());
    workflow.push(
        workflow_meta.clone(),
        NodeFact::AgentActivityObserved(AgentActivityObservedFact {
            activity: AgentSessionActivity::Working,
        }),
    );

    let (mut standalone, standalone_meta) = completed_standalone_log("/repo");
    standalone.push(
        standalone_meta.clone(),
        NodeFact::AgentActivityObserved(AgentActivityObservedFact {
            activity: AgentSessionActivity::Working,
        }),
    );
    let workflow_before = fold_execution_tree(TREE, &workflow.records)
        .unwrap()
        .unwrap();
    let standalone_before = fold_execution_tree(TREE, &standalone.records)
        .unwrap()
        .unwrap();
    let mut workflow_action = workflow_before.aggregate.clone();
    let mut standalone_action = standalone_before.aggregate.clone();
    let workflow_node = workflow_action
        .node_execution(&test_execution_id("workflow-session"))
        .unwrap()
        .clone();
    let standalone_node = standalone_action.node_executions()[0].clone();
    assert_eq!(workflow_action.state(), &RuntimeExecutionState::Running);
    assert_eq!(standalone_action.state(), &RuntimeExecutionState::Running);
    assert_eq!(
        folded_sessions(&workflow.records)
            .session_of(&workflow_node.id)
            .unwrap()
            .1
            .activity()
            .current(),
        AgentSessionActivity::Working
    );
    assert_eq!(
        folded_sessions(&standalone.records)
            .session_of(&standalone_node.id)
            .unwrap()
            .1
            .activity()
            .current(),
        AgentSessionActivity::Working
    );
    assert_eq!(
        workflow_action.admit_node_submit(&workflow_node.id),
        Err(NodeSubmitRejection::AttemptNotCurrent)
    );
    assert_eq!(
        standalone_action.admit_node_submit(&standalone_node.id),
        Err(NodeSubmitRejection::AttemptNotCurrent)
    );

    // When
    let outcomes = [NodeCompletionSignal::Stop, NodeCompletionSignal::Submit].map(|signal| {
        (
            signal,
            workflow_action.record_node_completion_signal(&workflow_node.id, signal, 6.0),
            standalone_action.record_node_completion_signal(&standalone_node.id, signal, 6.0),
        )
    });

    // Then
    for (signal, workflow_result, standalone_result) in outcomes {
        assert_eq!(workflow_result, standalone_result, "{signal:?}");
        assert_eq!(
            workflow_result,
            TransitionOutcome::NotApplicable,
            "{signal:?}"
        );
    }
    assert_eq!(
        workflow_action.node_execution(&workflow_node.id).unwrap(),
        &workflow_node
    );
    assert_eq!(
        standalone_action
            .node_execution(&standalone_node.id)
            .unwrap(),
        &standalone_node
    );

    // When
    for (log, meta) in [
        (&mut workflow, workflow_meta),
        (&mut standalone, standalone_meta),
    ] {
        log.push(meta, stop());
    }
    let workflow_after = fold_execution_tree(TREE, &workflow.records)
        .unwrap()
        .unwrap();
    let standalone_after = fold_execution_tree(TREE, &standalone.records)
        .unwrap()
        .unwrap();

    // Then
    for (name, before, after) in [
        ("workflow", workflow_before, workflow_after),
        ("standalone", standalone_before, standalone_after),
    ] {
        let node_id = if name == "workflow" {
            "workflow-session"
        } else {
            TREE
        };
        let previous = before
            .aggregate
            .node_execution(&test_execution_id(node_id))
            .unwrap();
        let current = after
            .aggregate
            .node_execution(&test_execution_id(node_id))
            .unwrap();
        assert_eq!(after.aggregate.state(), &RuntimeExecutionState::Running);
        assert_eq!(
            after
                .aggregate
                .admit_node_submit(&test_execution_id(node_id)),
            Err(NodeSubmitRejection::AttemptNotCurrent),
            "{name}"
        );
        assert_eq!(
            current.status,
            RuntimeNodeExecutionStatus::Completed,
            "{name}"
        );
        assert_eq!(current.status, previous.status, "{name}");
        assert_eq!(current.completed_at, previous.completed_at, "{name}");
        assert_eq!(
            current.completion_signals, previous.completion_signals,
            "{name}"
        );
        assert_eq!(
            folded_sessions(if name == "workflow" {
                &workflow.records
            } else {
                &standalone.records
            })
            .session_of(&current.id)
            .unwrap()
            .1
            .activity()
            .current(),
            AgentSessionActivity::AwaitingInstruction,
            "{name}"
        );
    }
}

#[test]
fn test_旧単独sessionはstopのみでは未完了を保つ() {
    // Given
    let (mut legacy, root_meta) = legacy_standalone_log("/repo");
    legacy.push(root_meta, stop());
    // When
    let folded = fold_execution_tree(TREE, &legacy.records).unwrap().unwrap();
    // Then
    assert_eq!(
        folded.aggregate.node_executions()[0].status,
        RuntimeNodeExecutionStatus::Running
    );
}

#[test]
fn test_単独session_node完了事実は別nodeとworkflowの木で拒否される() {
    // Given
    let (mut wrong_node, _) = legacy_standalone_log("/repo");
    wrong_node.push(
        meta("other", None, "session", NodeKindName::Session, 1),
        NodeFact::StandaloneSessionNodeCompleted,
    );

    let mut wrong_tree = FactLog::new();
    let root_meta = meta("root-exec", None, "main", NodeKindName::Session, 1);
    wrong_tree.push(
        root_meta.clone(),
        started_root(workflow_root(workflow_definition(
            vec![session_leaf("main")],
            "main",
        ))),
    );
    wrong_tree.push(root_meta, NodeFact::StandaloneSessionNodeCompleted);

    for log in [wrong_node, wrong_tree] {
        // When
        let result = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
        // Then
        assert_eq!(
            result.aggregate.unreadable_reason(),
            Some(&crate::domain::workflow::UnreadableReason::StateUnderivable)
        );
    }
}

fn started_root(root: TreeRootFact) -> NodeFact {
    NodeFact::Started(StartedFact {
        definition_id: root
            .definition
            .as_ref()
            .map(|definition| definition.entry().clone())
            .unwrap_or_else(new_definition_id),
        inheritance: Default::default(),
        parent: None,
        root: Some(Box::new(root)),
    })
}

impl FactLog {
    fn seed(&mut self, parent: &str, count: usize) {
        let seed = meta("seed-id", Some(parent), "seed", NodeKindName::Session, 1);
        self.push_child(
            seed.clone(),
            ExecutionParentRef::sequence_child(test_execution_id(parent)),
        );
        self.push(seed.clone(), submit());
        self.push(seed.clone(),artifact("values",crate::domain::workflow::entities::workflow_execution::test_helpers::definition_fixture::values(count)));
        self.push(seed, stop());
    }
    fn push_child(&mut self, mut meta: NodeFactMeta, parent: ExecutionParentRef) {
        if let Some(index) = parent.fanout_slot().and_then(|slot| slot.item_index) {
            let parent_record = self
                .records
                .iter()
                .find(|record| {
                    record.meta.node_execution_id == parent.parent_id
                        && matches!(record.fact, NodeFact::Started(_))
                })
                .unwrap();
            if let (Some(definition), NodeFact::Started(started)) =
                (&self.definition, &parent_record.fact)
            {
                let name = format!("{}#{index}", meta.node_name);
                if definition.ids_by_display_name(&name).is_empty() {
                    if let Some(spec) = definition
                        .node(&started.definition_id)
                        .and_then(|node| node.fanout())
                        .filter(|spec| spec.children.iter().any(|c| c.each.is_some()))
                    {
                        let (expanded, records) = definition
                            .with_item_definitions(
                                &started.definition_id,
                                &vec![Some(2); spec.children.len()],
                                &mut new_definition_id,
                            )
                            .unwrap();
                        self.definition = Some(expanded);
                        self.push(
                            parent_record.meta.clone(),
                            NodeFact::ItemDefinitionsCreated(records),
                        );
                    }
                }
                meta.node_name = name;
            }
        }
        let definition_id = self
            .definition
            .as_ref()
            .and_then(|definition| definition.ids_by_display_name(&meta.node_name).pop())
            .or_else(|| {
                self.records.iter().find_map(|record| match &record.fact {
                    NodeFact::Started(started)
                        if record.meta.node_name == meta.node_name
                            && record.meta.parent_id == meta.parent_id =>
                    {
                        Some(started.definition_id.clone())
                    }
                    _ => None,
                })
            })
            .unwrap_or_else(new_definition_id);
        let mode = self
            .definition
            .as_ref()
            .and_then(|workflow| {
                let record = self
                    .records
                    .iter()
                    .find(|r| r.meta.node_execution_id == parent.parent_id)?;
                let NodeFact::Started(start) = &record.fact else {
                    return None;
                };
                workflow
                    .node(&start.definition_id)?
                    .child_placement(workflow.node(&definition_id)?, parent.fanout_slot())
            })
            .is_some_and(|placement| placement.options.isolated);
        let repository_root = self.records.first().and_then(|record| match &record.fact {
            NodeFact::Started(start) => start.root.as_ref()?.repository_root.as_deref(),
            _ => None,
        });
        let worktree = crate::domain::workflow::WorktreeInheritance::new(mode)
            .for_attempt(repository_root, &meta.node_execution_id, meta.attempt)
            .unwrap();
        self.push(
            meta,
            NodeFact::Started(StartedFact {
                definition_id,
                inheritance:
                    crate::domain::workflow::value_objects::ConversationInheritance::Never {
                        worktree,
                    },
                parent: Some(parent),
                root: None,
            }),
        );
    }
}

fn submit() -> NodeFact {
    NodeFact::SubmitReceived(SubmitReceivedFact { request_id: None })
}

fn artifact(contract: &str, value: WorkflowValue) -> NodeFact {
    NodeFact::ArtifactProduced(ArtifactProducedFact {
        contract: Some(contract.to_string()),
        value,
        request_id: None,
    })
}

fn stop() -> NodeFact {
    NodeFact::StopReceived(StopReceivedFact {
        activity_after_stop: Default::default(),
        result_summary: None,
        token_usage: None,
    })
}

fn stop_with_summary(summary: &str) -> NodeFact {
    NodeFact::StopReceived(StopReceivedFact {
        activity_after_stop: Default::default(),
        result_summary: Some(summary.to_string()),
        token_usage: None,
    })
}

fn exited(code: i32) -> NodeFact {
    NodeFact::ProcessExited(crate::domain::workflow::ProcessExitedFact {
        failure_kind: None,
        exit_code: Some(code),
        result_summary: None,
        failure_reason: None,
    })
}

fn process_lost() -> NodeFact {
    NodeFact::ProcessExited(crate::domain::workflow::ProcessExitedFact {
        failure_kind: None,
        exit_code: None,
        result_summary: None,
        failure_reason: None,
    })
}

fn node_status(tree: &FoldedTree, node_execution_id: &str) -> RuntimeNodeExecutionStatus {
    tree.aggregate
        .node_execution(&test_execution_id(node_execution_id))
        .expect("node execution must exist")
        .status
}

mod standalone_session_tests {
    use super::*;

    #[test]
    fn test_単独session_startedの追記だけで1ノードの実行木として導出される() {
        // Given: 単独 session の root started のみ
        let mut log = FactLog::new();
        let root_meta = meta("root-exec", None, "session", NodeKindName::Session, 1);
        log.push(root_meta.clone(), started_root(session_root()));
        let assert_running = |log: &FactLog| {
            // When
            let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
            // Then
            assert_eq!(*tree.aggregate.state(), RuntimeExecutionState::Running);
            assert_eq!(tree.aggregate.node_executions().len(), 1);
            assert_eq!(
                node_status(&tree, "root-exec"),
                RuntimeNodeExecutionStatus::Running
            );
            assert_eq!(tree.root.launched_as, ExecutionTreeLaunch::Session);
        };
        assert_running(&log);
        log.push(root_meta, attached("session-1"));
        assert_running(&log);
    }

    #[test]
    fn test_単独session_submitとstopの二信号で完了が導出される() {
        // Given: 完了二信号まで揃った事実列（遷移イベントは存在しない）
        let mut log = FactLog::new();
        let root_meta = meta("root-exec", None, "session", NodeKindName::Session, 1);
        log.push(root_meta.clone(), started_root(session_root()));
        log.push(root_meta.clone(), attached("session-1"));
        log.push(root_meta.clone(), submit());
        log.push(root_meta, stop());

        // When
        let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();

        // Then: 完了は事実からの導出のみで決まる
        assert_eq!(*tree.aggregate.state(), RuntimeExecutionState::Completed);
        assert_eq!(
            node_status(&tree, "root-exec"),
            RuntimeNodeExecutionStatus::Completed
        );
    }

    #[test]
    fn test_単独session_活動事実はsubmitとstopの完了条件を変えない() {
        // Given: 活動事実を完了信号の前後へ挟んだ事実列
        let cases = [
            (
                vec![
                    NodeFact::AgentActivityObserved(AgentActivityObservedFact {
                        activity: AgentSessionActivity::Working,
                    }),
                    submit(),
                    NodeFact::AgentActivityObserved(AgentActivityObservedFact {
                        activity: AgentSessionActivity::AwaitingAnswer,
                    }),
                ],
                crate::domain::workflow::NodeCompletionSignalState::SubmitReceived,
                RuntimeNodeExecutionStatus::Running,
                RuntimeExecutionState::Running,
                AgentSessionActivity::AwaitingAnswer,
            ),
            (
                vec![
                    NodeFact::AgentActivityObserved(AgentActivityObservedFact {
                        activity: AgentSessionActivity::Working,
                    }),
                    stop(),
                    NodeFact::AgentActivityObserved(AgentActivityObservedFact {
                        activity: AgentSessionActivity::AwaitingAnswer,
                    }),
                ],
                crate::domain::workflow::NodeCompletionSignalState::StopReceived,
                RuntimeNodeExecutionStatus::Running,
                RuntimeExecutionState::Running,
                AgentSessionActivity::AwaitingAnswer,
            ),
            (
                vec![
                    NodeFact::AgentActivityObserved(AgentActivityObservedFact {
                        activity: AgentSessionActivity::Working,
                    }),
                    submit(),
                    NodeFact::AgentActivityObserved(AgentActivityObservedFact {
                        activity: AgentSessionActivity::AwaitingAnswer,
                    }),
                    stop(),
                    NodeFact::AgentActivityObserved(AgentActivityObservedFact {
                        activity: AgentSessionActivity::Working,
                    }),
                ],
                crate::domain::workflow::NodeCompletionSignalState::Ready,
                RuntimeNodeExecutionStatus::Completed,
                RuntimeExecutionState::Completed,
                AgentSessionActivity::Working,
            ),
        ];

        for (facts, expected_signals, expected_status, expected_state, expected_activity) in cases {
            let mut log = FactLog::new();
            let root_meta = meta("root-exec", None, "session", NodeKindName::Session, 1);
            log.push(root_meta.clone(), started_root(session_root()));
            log.push(root_meta.clone(), attached("session-1"));
            for fact in facts {
                log.push(root_meta.clone(), fact);
            }

            // When: 事実列を実行木へ fold する
            let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
            let node = tree
                .aggregate
                .node_execution(&test_execution_id("root-exec"))
                .unwrap();

            // Then: 完了は二信号だけで決まり、活動状態は最後の観測を保つ
            assert_eq!(node.completion_signals, expected_signals);
            assert_eq!(node.status, expected_status);
            assert_eq!(*tree.aggregate.state(), expected_state);
            assert_eq!(
                folded_sessions(&log.records)
                    .session_of(&test_execution_id("root-exec"))
                    .map(|(_, view)| view.activity().current()),
                Some(expected_activity)
            );
        }
    }

    #[test]
    fn test_単独session_process_exitの前後で完了はstopとsubmitだけで決まる() {
        // Given
        use crate::domain::workflow::NodeCompletionSignalState::{Ready, StopReceived};
        use RuntimeNodeExecutionStatus::{Completed, Running};

        for (facts, status, signals) in [
            (vec![stop(), exited(0)], Running, StopReceived),
            (vec![stop(), process_lost()], Running, StopReceived),
            (vec![process_lost(), stop()], Running, StopReceived),
            (vec![submit(), stop(), process_lost()], Completed, Ready),
        ] {
            let mut log = FactLog::new();
            let root = meta("root-exec", None, "session", NodeKindName::Session, 1);
            log.push(root.clone(), started_root(session_root()));
            log.push(root.clone(), attached("session-1"));
            for fact in facts {
                log.push(root.clone(), fact);
            }

            // When
            let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
            let node = tree
                .aggregate
                .node_execution(&root.node_execution_id)
                .unwrap();
            // Then
            assert_eq!(
                (node.status, node.completion_signals),
                (status, signals),
                "{:?}",
                log.records
            );
        }
    }

    #[test]
    fn test_単独session_stopが運ぶ結果summaryがread_modelへ導出される() {
        // Given: 親スコープを持たない root leaf の stop が result summary を運ぶ
        let mut log = FactLog::new();
        let root_meta = meta("root-exec", None, "session", NodeKindName::Session, 1);
        log.push(root_meta.clone(), started_root(session_root()));
        log.push(root_meta.clone(), submit());
        log.push(
            root_meta,
            NodeFact::StopReceived(StopReceivedFact {
                activity_after_stop: Default::default(),
                result_summary: Some("summarized".to_string()),
                token_usage: None,
            }),
        );

        // When
        let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
        let model = tree.aggregate.read_model();

        // Then: root leaf でも result_summary が失われない
        assert_eq!(
            model.node_executions[0].result_summary.as_deref(),
            Some("summarized")
        );
        assert_eq!(
            model.status,
            crate::domain::workflow::ExecutionStatus::Completed
        );
    }

    #[test]
    fn test_session_受理済みの続行指示識別子を同じsessionの事実からだけ集める() {
        let mut log = FactLog::new();
        let root_meta = meta("root-exec", None, "session", NodeKindName::Session, 1);
        log.push(root_meta.clone(), started_root(session_root()));
        log.push(root_meta.clone(), attached("session-1"));
        let admitted = |session_id: &str, request_id: &str| {
            NodeFact::SessionContinuationAdmitted(
                crate::domain::workflow::SessionContinuationAdmittedFact {
                    session_id: session_id.to_string(),
                    request_id: request_id.to_string(),
                },
            )
        };
        log.push(root_meta.clone(), admitted("session-1", "child-1"));
        log.push(root_meta.clone(), admitted("session-2", "child-x"));
        log.push(root_meta.clone(), admitted("session-1", "child-2"));

        let view =
            super::derive_session_facts(&log.records, &test_execution_id("root-exec"), "session-1");

        let fold = ExecutionTreeFold::from_records(TREE, &log.records)
            .unwrap()
            .unwrap()
            .0;
        assert_eq!(
            fold.view().unwrap().sessions()["session-1"].admitted_continuations(),
            ["child-1", "child-2"]
        );
        assert!(view.is_open());
    }

    #[test]
    fn test_単独session_活動状態を初期値と最後の観測から導出しprocess_exit後も保つ() {
        let mut log = FactLog::new();
        let root_meta = meta("root-exec", None, "session", NodeKindName::Session, 1);
        log.push(root_meta.clone(), started_root(session_root()));
        log.push(root_meta.clone(), attached("session-1"));

        assert_eq!(
            folded_sessions(&log.records)
                .session_of(&test_execution_id("root-exec"))
                .map(|(_, view)| view.activity().current()),
            Some(AgentSessionActivity::AwaitingInstruction)
        );

        log.push(
            root_meta.clone(),
            NodeFact::AgentActivityObserved(AgentActivityObservedFact {
                activity: AgentSessionActivity::Working,
            }),
        );
        log.push(
            root_meta.clone(),
            NodeFact::AgentActivityObserved(AgentActivityObservedFact {
                activity: AgentSessionActivity::AwaitingAnswer,
            }),
        );
        assert_eq!(
            folded_sessions(&log.records)
                .session_of(&test_execution_id("root-exec"))
                .map(|(_, view)| view.activity().current()),
            Some(AgentSessionActivity::AwaitingAnswer)
        );
        assert_eq!(
            derive_session_facts(&log.records, &test_execution_id("root-exec"), "session-1")
                .activity()
                .current(),
            AgentSessionActivity::AwaitingAnswer
        );

        log.push(root_meta, exited(0));
        assert_eq!(
            folded_sessions(&log.records)
                .session_of(&test_execution_id("root-exec"))
                .map(|(_, view)| view.activity().current()),
            Some(AgentSessionActivity::AwaitingAnswer)
        );
        assert_eq!(
            derive_session_facts(&log.records, &test_execution_id("root-exec"), "session-1")
                .activity()
                .current(),
            AgentSessionActivity::AwaitingAnswer
        );
    }

    #[test]
    fn test_単独session_process_exitの正常終了も異常終了もrunningを維持する() {
        for (fact, expected) in [
            (exited(0), RuntimeNodeExecutionStatus::Running),
            (exited(1), RuntimeNodeExecutionStatus::Running),
            (process_lost(), RuntimeNodeExecutionStatus::Running),
            (
                NodeFact::ProcessExited(crate::domain::workflow::ProcessExitedFact {
                    failure_kind: None,
                    exit_code: Some(0),
                    result_summary: None,
                    failure_reason: Some("provider failure".to_string()),
                }),
                RuntimeNodeExecutionStatus::Running,
            ),
        ] {
            let mut log = FactLog::new();
            let root_meta = meta("root-exec", None, "session", NodeKindName::Session, 1);
            log.push(root_meta.clone(), started_root(session_root()));
            log.push(root_meta.clone(), attached("session-1"));
            log.push(root_meta, fact);

            let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();

            assert_eq!(node_status(&tree, "root-exec"), expected);
        }
    }
}

mod session_display_name_fact_tests {
    use super::*;
    use crate::domain::workflow::{ProviderSessionTitleObservedFact, SessionNodeRenamedFact};

    fn provider_title(title: &str) -> NodeFact {
        NodeFact::ProviderSessionTitleObserved(ProviderSessionTitleObservedFact {
            title: title.to_string(),
        })
    }

    fn assert_provider_title(log: &FactLog, expected: Option<&str>) {
        assert_eq!(
            derive_session_facts(&log.records, &test_execution_id("root-exec"), "session-1")
                .provider_session_title()
                .as_deref(),
            expected
        );
        assert_eq!(
            folded_sessions(&log.records)
                .sessions()
                .get("session-1")
                .and_then(|inputs| inputs.provider_session_title()),
            expected
        );
    }

    #[test]
    fn test_session表示名事実は実行状態と完了signalを変えない() {
        let mut log = FactLog::new();
        let root_meta = meta("root-exec", None, "session", NodeKindName::Session, 1);
        log.push(root_meta.clone(), started_root(session_root()));
        log.push(root_meta.clone(), attached("session-1"));
        let before = fold_execution_tree(TREE, &log.records).unwrap().unwrap();

        log.push(
            root_meta.clone(),
            NodeFact::SessionNodeRenamed(SessionNodeRenamedFact {
                name: "release review".to_string(),
            }),
        );
        log.push(
            root_meta,
            NodeFact::ProviderSessionTitleObserved(ProviderSessionTitleObservedFact {
                title: "Fix the flaky test".to_string(),
            }),
        );
        let after = fold_execution_tree(TREE, &log.records).unwrap().unwrap();

        assert_eq!(after.aggregate.state(), before.aggregate.state());
        assert_eq!(
            after.aggregate.node_executions()[0].status,
            before.aggregate.node_executions()[0].status
        );
        assert_eq!(
            after.aggregate.node_executions()[0].completion_signals,
            before.aggregate.node_executions()[0].completion_signals
        );
    }

    #[test]
    fn test_session表示名事実はrenameとproviderタイトルを独立に最後の値から導出する() {
        let mut log = FactLog::new();
        let root_meta = meta("root-exec", None, "session", NodeKindName::Session, 1);
        log.push(root_meta.clone(), started_root(session_root()));
        log.push(root_meta.clone(), attached("session-1"));
        for fact in [
            NodeFact::SessionNodeRenamed(SessionNodeRenamedFact {
                name: "first name".to_string(),
            }),
            NodeFact::ProviderSessionTitleObserved(ProviderSessionTitleObservedFact {
                title: "first title".to_string(),
            }),
            NodeFact::SessionNodeRenamed(SessionNodeRenamedFact {
                name: "latest name".to_string(),
            }),
            NodeFact::ProviderSessionTitleObserved(ProviderSessionTitleObservedFact {
                title: "latest title".to_string(),
            }),
        ] {
            log.push(root_meta.clone(), fact);
        }

        let view = derive_session_facts(&log.records, &test_execution_id("root-exec"), "session-1");

        assert_eq!(view.manual_name(), Some("latest name"));
        assert_eq!(view.provider_session_title(), Some("latest title"));
        assert_eq!(
            folded_sessions(&log.records)
                .sessions()
                .get("session-1")
                .map(AsRef::as_ref),
            Some(&view)
        );
    }

    #[test]
    fn test_providerタイトル_停止後の観測は停止前の値の有無にかかわらず採用しない() {
        for previous in [Some("active title"), None] {
            for stop in [
                exited(0),
                NodeFact::ArchiveRequested(crate::domain::workflow::ArchiveRequestedFact {
                    archived_at: 0.0,
                }),
            ] {
                // Given
                let mut log = FactLog::new();
                let root_meta = meta("root-exec", None, "session", NodeKindName::Session, 1);
                log.push(root_meta.clone(), started_root(session_root()));
                log.push(root_meta.clone(), attached("session-1"));
                if let Some(title) = previous {
                    log.push(root_meta.clone(), provider_title(title));
                }
                log.push(root_meta.clone(), stop);

                // When
                log.push(root_meta, provider_title("title observed after stop"));

                // Then
                assert_provider_title(&log, previous);
            }
        }
    }

    #[test]
    fn test_providerタイトル_再活動後の観測を採用する() {
        for (stop, reactivate) in [
            (exited(0), NodeFact::ResumeRequested),
            (exited(0), attached("session-1")),
            (
                NodeFact::ArchiveRequested(crate::domain::workflow::ArchiveRequestedFact {
                    archived_at: 0.0,
                }),
                NodeFact::RestoreRequested,
            ),
        ] {
            // Given
            let mut log = FactLog::new();
            let root_meta = meta("root-exec", None, "session", NodeKindName::Session, 1);
            log.push(root_meta.clone(), started_root(session_root()));
            log.push(root_meta.clone(), attached("session-1"));
            log.push(root_meta.clone(), provider_title("active title"));
            log.push(root_meta.clone(), stop);
            log.push(
                root_meta.clone(),
                provider_title("title observed after stop"),
            );
            assert_provider_title(&log, Some("active title"));

            // When
            let needs_resume = matches!(
                reactivate,
                NodeFact::RestoreRequested | NodeFact::SessionAttached(_)
            );
            log.push(root_meta.clone(), reactivate);
            if needs_resume {
                log.push(root_meta.clone(), provider_title("restored but stopped"));
                assert_provider_title(&log, Some("active title"));
                log.push(root_meta.clone(), NodeFact::ResumeRequested);
            }
            log.push(root_meta, provider_title("reactivated title"));

            // Then
            assert_provider_title(&log, Some("reactivated title"));
        }
    }

    #[test]
    fn test_providerタイトル_別sessionのattachでは停止を解除しない() {
        // Given
        let mut log = FactLog::new();
        let root_meta = meta("root-exec", None, "session", NodeKindName::Session, 1);
        log.push(root_meta.clone(), started_root(session_root()));
        log.push(root_meta.clone(), attached("session-1"));
        log.push(root_meta.clone(), exited(0));

        // When
        log.push(root_meta.clone(), attached("session-2"));
        log.push(root_meta, provider_title("other session title"));

        // Then
        assert_provider_title(&log, None);
    }
}

mod sequence_tests {
    use super::*;

    fn two_step_definition() -> WorkflowDefinitionContent {
        workflow_definition(
            vec![
                session_leaf("a"),
                session_leaf("b"),
                sequence_node(
                    "main",
                    vec![
                        crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "a".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Node("b".into()),
                            ),
                        },
                        crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "b".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Exit,
                            ),
                        },
                    ],
                ),
            ],
            "main",
        )
    }

    #[test]
    fn test_sequence_子の完了導出と前進の事実で終端到達が完了になる() {
        // Given: a → b と進んだ workflow の事実列
        let mut log = FactLog::new();
        log.push(
            meta("main-exec", None, "main", NodeKindName::Sequence, 1),
            started_root(workflow_root(two_step_definition())),
        );
        let a = meta("a-exec", Some("main-exec"), "a", NodeKindName::Session, 1);
        log.push_child(
            a.clone(),
            ExecutionParentRef::sequence_child(test_execution_id("main-exec")),
        );
        log.push(a.clone(), attached("session-a"));
        log.push(a.clone(), submit());
        log.push(a, stop());
        let b = meta("b-exec", Some("main-exec"), "b", NodeKindName::Session, 1);
        log.push_child(
            b.clone(),
            ExecutionParentRef::sequence_child(test_execution_id("main-exec")),
        );
        log.push(b.clone(), attached("session-b"));
        log.push(b.clone(), submit());
        log.push(b, stop());

        // When
        let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();

        // Then: a / b とも完了、sequence は終端到達で完了、木全体も完了
        assert_eq!(
            node_status(&tree, "a-exec"),
            RuntimeNodeExecutionStatus::Completed
        );
        assert_eq!(
            node_status(&tree, "b-exec"),
            RuntimeNodeExecutionStatus::Completed
        );
        assert_eq!(
            node_status(&tree, "main-exec"),
            RuntimeNodeExecutionStatus::Completed
        );
        assert_eq!(*tree.aggregate.state(), RuntimeExecutionState::Completed);
    }

    #[test]
    fn test_sequence_前半のみの事実列では実行中のままになる() {
        // Given: a 完了までの事実列（b は未開始）
        let mut log = FactLog::new();
        log.push(
            meta("main-exec", None, "main", NodeKindName::Sequence, 1),
            started_root(workflow_root(two_step_definition())),
        );
        let a = meta("a-exec", Some("main-exec"), "a", NodeKindName::Session, 1);
        log.push_child(
            a.clone(),
            ExecutionParentRef::sequence_child(test_execution_id("main-exec")),
        );
        log.push(a.clone(), submit());
        log.push(a, stop());

        // When
        let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();

        // Then: a は完了・木は実行中（前進は事実が無い限り起きない）
        assert_eq!(
            node_status(&tree, "a-exec"),
            RuntimeNodeExecutionStatus::Completed
        );
        assert_eq!(*tree.aggregate.state(), RuntimeExecutionState::Running);
    }

    fn started_plan_sequence() -> (FactLog, NodeFactMeta) {
        let output = crate::domain::workflow::entities::workflow_execution::test_helpers::definition_fixture::with_artifact(session_leaf("make_plan"),"plan");
        let main = sequence_node(
            "main",
            vec![crate::domain::workflow::SequenceChild {
                approval: false,
                isolated: false,
                name: "make_plan".into(),
                inputs: vec![],
                lifetime: None,
                loop_guard: None,
                next: crate::domain::workflow::Next::To(crate::domain::workflow::Target::Exit),
            }],
        );

        let mut log = FactLog::new();
        log.push(
            meta("main-exec", None, "main", NodeKindName::Sequence, 1),
            started_root(workflow_root(workflow_definition(
                vec![output, main],
                "main",
            ))),
        );
        let make_plan = meta(
            "make-plan-exec",
            Some("main-exec"),
            "make_plan",
            NodeKindName::Session,
            1,
        );
        log.push_child(
            make_plan.clone(),
            ExecutionParentRef::sequence_child(test_execution_id("main-exec")),
        );
        (log, make_plan)
    }

    #[test]
    fn test_sequence_stopとsubmitの順序や成果の再適用によらず子の成果を一度だけ統合する() {
        // Given
        let produced =
            WorkflowValue::Object([("plan".into(), WorkflowValue::String("ready".into()))].into());
        let merged = WorkflowValue::Object([("make_plan".into(), produced.clone())].into());
        let assert_completed = |log: &FactLog| {
            // When
            let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
            let child = tree
                .aggregate
                .node_execution(&test_execution_id("make-plan-exec"))
                .unwrap();
            let sequence = tree
                .aggregate
                .node_execution(&test_execution_id("main-exec"))
                .unwrap();
            // Then
            assert_eq!(child.status, RuntimeNodeExecutionStatus::Completed);
            assert_eq!(child.artifact.as_ref(), Some(&produced));
            assert_eq!(sequence.status, RuntimeNodeExecutionStatus::Completed);
            assert_eq!(sequence.artifact.as_ref(), Some(&merged));
            assert_eq!(*tree.aggregate.state(), RuntimeExecutionState::Completed);
        };

        for facts in [
            [stop(), submit(), artifact("plan", produced.clone())],
            [submit(), artifact("plan", produced.clone()), stop()],
        ] {
            let (mut log, make_plan) = started_plan_sequence();
            for fact in facts {
                log.push(make_plan.clone(), fact);
            }
            assert_completed(&log);
            log.push(make_plan, artifact("plan", produced.clone()));
            assert_completed(&log);
        }
    }

    #[test]
    fn test_sequence_stop先着の子のartifactを下流入力と統合mapに使う() {
        // Given
        let output = crate::domain::workflow::entities::workflow_execution::test_helpers::definition_fixture::with_artifact(session_leaf("make_plan"),"plan");
        let mut downstream = session_leaf("judge");
        downstream.session_mut().unwrap().prompts.user = vec!["judge".into()];
        downstream.session_mut().unwrap().prompts.system = vec!["policy".into()];
        downstream.input.push(crate::domain::workflow::InputParam {
            name: "plan".to_string(),
            contract: Some("plan".to_string()),
        });
        let main = sequence_node(
            "main",
            vec![
                crate::domain::workflow::SequenceChild {
                    approval: false,
                    isolated: false,
                    name: "make_plan".into(),
                    inputs: vec![],
                    lifetime: None,
                    loop_guard: None,
                    next: crate::domain::workflow::Next::To(crate::domain::workflow::Target::Node(
                        "judge".into(),
                    )),
                },
                SequenceChild {
                    approval: false,
                    isolated: false,
                    name: "judge".to_string(),
                    inputs: vec![(
                        "plan".to_string(),
                        crate::domain::workflow::value_objects::ValueRef::new("make_plan"),
                    )],
                    next: crate::domain::workflow::Next::To(crate::domain::workflow::Target::Exit),
                    lifetime: None,
                    loop_guard: None,
                },
            ],
        );

        let mut log = FactLog::new();
        log.push(
            meta("main-exec", None, "main", NodeKindName::Sequence, 1),
            started_root(workflow_root(workflow_definition(
                vec![output, downstream, main],
                "main",
            ))),
        );
        let make_plan = meta(
            "make-plan-exec",
            Some("main-exec"),
            "make_plan",
            NodeKindName::Session,
            1,
        );
        log.push_child(
            make_plan.clone(),
            ExecutionParentRef::sequence_child(test_execution_id("main-exec")),
        );
        let produced =
            WorkflowValue::Object([("plan".into(), WorkflowValue::String("ready".into()))].into());
        log.push(make_plan.clone(), stop());
        log.push(make_plan.clone(), submit());
        log.push(make_plan, artifact("plan", produced.clone()));

        let judge = meta(
            "judge-exec",
            Some("main-exec"),
            "judge",
            NodeKindName::Session,
            1,
        );
        log.push_child(
            judge.clone(),
            ExecutionParentRef::sequence_child(test_execution_id("main-exec")),
        );
        let mut running = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
        running.aggregate.id = "00000000-0000-4000-8000-000000000001".into(); // When / Then
        let leaf = running
            .aggregate
            .leaf_start_for(&test_execution_id("judge-exec"))
            .unwrap();
        let Some(crate::domain::workflow::entities::workflow_execution::LeafLaunch::Session(
            candidate,
        )) = running.aggregate.leaf_launch(&leaf).unwrap()
        else {
            panic!("judge session")
        };
        let contents = running
            .aggregate
            .workflow_definition()
            .unwrap()
            .referenced_prompts()
            .into_iter()
            .map(|path| {
                let text = if path.as_str() == "policy" {
                    "system only"
                } else {
                    "user body"
                };
                (path, text.into())
            })
            .collect();
        let launch = running
            .aggregate
            .started_prompts(contents)
            .unwrap()
            .session_leaf_launch(&candidate)
            .unwrap();
        assert_eq!(launch.system_prompt(), Some("system only"));
        assert!(launch.initial_instruction().contains("user body"));
        assert!(!launch.initial_instruction().contains("system only"));
        assert!(launch.initial_instruction().contains(&format!(
            "## input: plan (plan)\n```json\n{}\n```",
            produced.to_pretty_json_text()
        )));

        log.push(judge.clone(), submit());
        log.push(judge, stop());
        let completed = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
        let output = completed
            .aggregate
            .node_execution(&test_execution_id("make-plan-exec"))
            .unwrap();
        let sequence = completed
            .aggregate
            .node_execution(&test_execution_id("main-exec"))
            .unwrap();
        assert_eq!(output.artifact.as_ref(), Some(&produced));
        assert_eq!(
            sequence.artifact,
            Some(WorkflowValue::Object(
                [("make_plan".into(), produced.clone())].into()
            ))
        );
        assert_eq!(sequence.status, RuntimeNodeExecutionStatus::Completed);
        assert!(!completed.aggregate.can_retry_node(
            sequence,
            crate::domain::workflow::NodeProcessPresence::ConfirmedAbsent
        ));
    }

    #[test]
    fn test_sequence_子がartifactなしで終端到達すると空mapを導出する() {
        // Given
        let (mut log, make_plan) = started_plan_sequence();
        log.push(make_plan.clone(), stop());
        log.push(make_plan, submit());

        let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
        let sequence = tree
            .aggregate
            .node_execution(&test_execution_id("main-exec"))
            .unwrap();
        // When / Then
        assert_eq!(sequence.status, RuntimeNodeExecutionStatus::Completed);
        assert_eq!(sequence.artifact, Some(WorkflowValue::empty_object()));
        assert_eq!(*tree.aggregate.state(), RuntimeExecutionState::Completed);
        log.push(
            meta("main-exec", None, "main", NodeKindName::Sequence, 1),
            NodeFact::ExecutionCompleted,
        );
        let terminal = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
        assert_eq!(
            terminal
                .aggregate
                .node_execution(&test_execution_id("main-exec"))
                .unwrap()
                .artifact,
            sequence.artifact
        );
    }
}

mod fanout_tests {
    use super::*;

    #[test]
    fn test_空の並列実行_隔離なしの要素定義を再生して千回まで完了する() {
        use crate::domain::workflow::entities::workflow_execution::test_helpers::definition_fixture as fixture;
        use crate::domain::workflow::{FanoutChild, InputParam, Next, Target, ValueRef};
        // Given
        let mut main = fixture::seeded_sequence("fan");
        let NodeKind::Sequence(seq) = &mut main.kind else {
            unreachable!()
        };
        seq.children[1].next = Next::To(Target::Node("fan".into()));
        let mut fan = fixture::fanout(
            "fan",
            vec![FanoutChild {
                each: Some(ValueRef::new("list")),
                ..FanoutChild::reference("work")
            }],
        );
        fan.input.push(InputParam {
            name: "list".into(),
            contract: None,
        });
        let root = workflow_root(workflow_definition(
            vec![main, codex_session("seed"), fan, codex_session("work")],
            "main",
        ));
        let mut log = FactLog::new();
        log.push(
            meta("root", None, "main", NodeKindName::Sequence, 1),
            started_root(root),
        );
        log.seed("root", 0);
        for attempt in 1..=1001 {
            let fan = meta(
                &format!("fan-{attempt}"),
                Some("root"),
                "fan",
                NodeKindName::Fanout,
                attempt,
            );
            log.push_child(
                fan.clone(),
                ExecutionParentRef::sequence_child(test_execution_id("root")),
            );
            log.push(fan, NodeFact::ItemDefinitionsCreated(vec![]));
        }
        // When
        let (_, folded, ()) = fold_records_from_start(TREE, &log.records, &observe_nothing)
            .unwrap()
            .unwrap();
        // Then
        let tree = &folded.aggregate;
        assert_eq!(
            tree.node_executions()
                .iter()
                .filter(
                    |n| n.node_name == "fan" && n.status == RuntimeNodeExecutionStatus::Completed
                )
                .count(),
            1000
        );
        assert_eq!(
            tree.node_execution(&test_execution_id("fan-1001"))
                .unwrap()
                .status,
            RuntimeNodeExecutionStatus::Running
        );
    }

    #[test]
    fn test_終端復元_fanoutのusageを空と入れ子とdynamicも通常foldと同じにする() {
        use crate::domain::workflow::TokenUsage;

        // Given
        for (items, slots, usage_count) in [
            (None, 2, 2),
            (Some(vec!["a", "b"]), 4, 3),
            (Some(vec![]), 0, 0),
            (None, 2, 0),
        ] {
            let mut fan = fanout_node(
                "fan",
                vec![
                    crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "first".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Node("second".into()),
                        ),
                    },
                    crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "second".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Exit,
                        ),
                    },
                ],
            );

            if let NodeKind::Fanout(spec) = &mut fan.kind {
                for child in &mut spec.children {
                    child.each = items
                        .as_ref()
                        .map(|_| crate::domain::workflow::ValueRef::new("list"))
                }
            }
            let mut definition = WorkflowDefinitionContent {
                name: "usage".into(),
                description: "test".into(),
                nodes: vec![
                    fanout_node(
                        "main",
                        vec![crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: true,
                            name: "fan".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Exit,
                            ),
                        }],
                    ),
                    fan,
                    codex_session("first"),
                    codex_session("second"),
                ],
                ..Default::default()
            };
            if items.is_some() {
                definition.nodes[0]=crate::domain::workflow::entities::workflow_execution::test_helpers::definition_fixture::seeded_sequence("fan");
                if let NodeKind::Sequence(seq) = &mut definition.nodes[0].kind {
                    seq.children[1].isolated = true;
                }
                definition.nodes[1]
                    .input
                    .push(crate::domain::workflow::InputParam {
                        name: "list".into(),
                        contract: None,
                    });
                definition.nodes.push(codex_session("seed"));
            }
            let mut log = FactLog::new();
            let root = meta(
                "root",
                None,
                "main",
                if items.is_some() {
                    NodeKindName::Sequence
                } else {
                    NodeKindName::Fanout
                },
                1,
            );
            let mut root_fact = workflow_root(definition);
            root_fact.repository_root = Some("/repo".into());
            log.push(root.clone(), started_root(root_fact));
            if let Some(values) = &items {
                log.seed("root", values.len())
            }
            log.push(
                meta("fan", Some("root"), "fan", NodeKindName::Fanout, 1),
                NodeFact::Started(StartedFact {
                    definition_id: log
                        .definition
                        .as_ref()
                        .unwrap()
                        .ids_by_display_name("fan")
                        .pop()
                        .unwrap(),
                    inheritance:
                        crate::domain::workflow::value_objects::ConversationInheritance::Never {
                            worktree: Some(crate::domain::workflow::IsolatedWorktree::for_attempt(
                                "/repo",
                                &test_execution_id("fan"),
                                1,
                            )),
                        },
                    parent: Some(if items.is_some() {
                        ExecutionParentRef::sequence_child(test_execution_id("root"))
                    } else {
                        ExecutionParentRef::fanout_child(test_execution_id("root"), None, 0)
                    }),
                    root: None,
                }),
            );
            let mut leaves = Vec::new();
            for index in 0..slots {
                let leaf = meta(
                    &format!("leaf-{index}"),
                    Some("fan"),
                    if index % 2 == 0 { "first" } else { "second" },
                    NodeKindName::Session,
                    1,
                );
                log.push_child(
                    leaf.clone(),
                    ExecutionParentRef::fanout_child(
                        test_execution_id("fan"),
                        items.is_some().then_some(index / 2),
                        index % 2,
                    ),
                );
                leaves.push(leaf);
            }
            for (index, leaf) in leaves.into_iter().enumerate() {
                log.push(leaf.clone(), submit());
                log.push(
                    leaf,
                    NodeFact::StopReceived(StopReceivedFact {
                        activity_after_stop: Default::default(),
                        result_summary: None,
                        token_usage: (index < usage_count).then_some(TokenUsage {
                            input_tokens: index as u64 + 1,
                            output_tokens: (index as u64 + 1) * 10,
                        }),
                    }),
                );
            }
            let expected = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
            assert_eq!(
                *expected.aggregate.state(),
                RuntimeExecutionState::Completed
            );
            log.push(root, NodeFact::ExecutionCompleted);
            if let NodeFact::Started(started) = &mut log.records[0].fact {
                started.root.as_mut().unwrap().definition = None;
            }

            // When
            let actual = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
            let model = actual.aggregate.read_model();

            // Then
            let total = (usage_count * (usage_count + 1) / 2) as u64;
            for id in ["root", "fan"] {
                let node = model
                    .node_executions
                    .iter()
                    .find(|node| node.id == id)
                    .unwrap();
                assert_eq!(node.status, NodeExecutionStatus::Completed);
                assert_eq!(
                    node.token_usage,
                    (id == "fan" || items.is_none()).then_some(TokenUsage {
                        input_tokens: total,
                        output_tokens: total * 10,
                    })
                );
                assert_eq!(
                    node.token_usage,
                    expected
                        .aggregate
                        .node_execution(&test_execution_id(id))
                        .unwrap()
                        .token_usage
                );
            }
        }
    }

    #[test]
    fn test_fanout_全子完了で合成子と木全体の完了が導出される() {
        // Given: fanout の 2 子が完了した事実列
        let definition = workflow_definition(
            vec![
                session_leaf("x"),
                session_leaf("y"),
                fanout_node(
                    "fan",
                    vec![
                        crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "x".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Node("y".into()),
                            ),
                        },
                        crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "y".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Exit,
                            ),
                        },
                    ],
                ),
                sequence_node(
                    "main",
                    vec![crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "fan".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Exit,
                        ),
                    }],
                ),
            ],
            "main",
        );
        let mut log = FactLog::new();
        log.push(
            meta("main-exec", None, "main", NodeKindName::Sequence, 1),
            started_root(workflow_root(definition)),
        );
        log.push_child(
            meta(
                "fan-exec",
                Some("main-exec"),
                "fan",
                NodeKindName::Fanout,
                1,
            ),
            ExecutionParentRef::sequence_child(test_execution_id("main-exec")),
        );
        let x = meta("x-exec", Some("fan-exec"), "x", NodeKindName::Session, 1);
        log.push_child(
            x.clone(),
            ExecutionParentRef::fanout_child(test_execution_id("fan-exec"), None, 0),
        );
        let y = meta("y-exec", Some("fan-exec"), "y", NodeKindName::Session, 1);
        log.push_child(
            y.clone(),
            ExecutionParentRef::fanout_child(test_execution_id("fan-exec"), None, 1),
        );
        log.push(x.clone(), submit());
        log.push(x, stop());

        // 1 子完了時点では fanout は未完了
        let halfway = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
        assert_eq!(
            node_status(&halfway, "fan-exec"),
            RuntimeNodeExecutionStatus::Running
        );

        log.push(y.clone(), submit());
        log.push(y, stop());

        // When
        let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();

        // Then: 全子完了 → fanout 完了 → sequence 終端 → 木完了
        assert_eq!(
            node_status(&tree, "fan-exec"),
            RuntimeNodeExecutionStatus::Completed
        );
        assert_eq!(*tree.aggregate.state(), RuntimeExecutionState::Completed);
    }

    #[test]
    fn test_fanout_同名同attemptの並走laneで結果summaryを取り違えない() {
        // Given
        let definition = workflow_definition(
            vec![
                session_leaf("worker"),
                fanout_node(
                    "fan",
                    vec![
                        crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "worker".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Node("worker".into()),
                            ),
                        },
                        crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "worker".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Exit,
                            ),
                        },
                    ],
                ),
                sequence_node(
                    "main",
                    vec![crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "fan".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Exit,
                        ),
                    }],
                ),
            ],
            "main",
        );
        let mut log = FactLog::new();
        log.push(
            meta("main-exec", None, "main", NodeKindName::Sequence, 1),
            started_root(workflow_root(definition)),
        );
        log.push_child(
            meta(
                "fan-exec",
                Some("main-exec"),
                "fan",
                NodeKindName::Fanout,
                1,
            ),
            ExecutionParentRef::sequence_child(test_execution_id("main-exec")),
        );
        for (index, id) in [(0, "worker-a"), (1, "worker-b")] {
            let worker = meta(id, Some("fan-exec"), "worker", NodeKindName::Session, 1);
            log.push_child(
                worker.clone(),
                ExecutionParentRef::fanout_child(test_execution_id("fan-exec"), None, index),
            );
        }
        for (id, summary) in [("worker-a", None), ("worker-b", Some("result-b"))] {
            let worker = meta(id, Some("fan-exec"), "worker", NodeKindName::Session, 1);
            log.push(worker.clone(), submit());
            log.push(worker, summary.map_or_else(stop, stop_with_summary));
        }

        // When
        let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
        let model = tree.aggregate.read_model();

        for (id, expected) in [("worker-a", None), ("worker-b", Some("result-b"))] {
            // Then
            assert_eq!(
                model
                    .node_executions
                    .iter()
                    .find(|node| node.id == id)
                    .unwrap_or_else(|| panic!("missing {id}"))
                    .result_summary
                    .as_deref(),
                expected
            );
        }
    }

    #[test]
    fn test_fanout_stop先着の最終子artifactをnullにせず集約する() {
        // Given
        let x = crate::domain::workflow::entities::workflow_execution::test_helpers::definition_fixture::with_artifact(session_leaf("x"),"result");
        let y = crate::domain::workflow::entities::workflow_execution::test_helpers::definition_fixture::with_artifact(session_leaf("y"),"result");
        let definition = workflow_definition(
            vec![
                x,
                y,
                fanout_node(
                    "fan",
                    vec![
                        crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "x".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Node("y".into()),
                            ),
                        },
                        crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "y".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Exit,
                            ),
                        },
                    ],
                ),
                sequence_node(
                    "main",
                    vec![crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "fan".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Exit,
                        ),
                    }],
                ),
            ],
            "main",
        );
        let mut log = FactLog::new();
        log.push(
            meta("main-exec", None, "main", NodeKindName::Sequence, 1),
            started_root(workflow_root(definition)),
        );
        log.push_child(
            meta(
                "fan-exec",
                Some("main-exec"),
                "fan",
                NodeKindName::Fanout,
                1,
            ),
            ExecutionParentRef::sequence_child(test_execution_id("main-exec")),
        );
        let x = meta("x-exec", Some("fan-exec"), "x", NodeKindName::Session, 1);
        log.push_child(
            x.clone(),
            ExecutionParentRef::fanout_child(test_execution_id("fan-exec"), None, 0),
        );
        let y = meta("y-exec", Some("fan-exec"), "y", NodeKindName::Session, 1);
        log.push_child(
            y.clone(),
            ExecutionParentRef::fanout_child(test_execution_id("fan-exec"), None, 1),
        );
        let x_artifact =
            WorkflowValue::Object([("result".into(), WorkflowValue::String("x".into()))].into());
        log.push(x.clone(), submit());
        log.push(x.clone(), artifact("result", x_artifact.clone()));
        log.push(x, stop());

        let y_artifact =
            WorkflowValue::Object([("result".into(), WorkflowValue::String("y".into()))].into());
        log.push(y.clone(), stop());
        log.push(y.clone(), submit());
        log.push(y, artifact("result", y_artifact.clone()));

        let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
        let fanout = tree
            .aggregate
            .node_execution(&test_execution_id("fan-exec"))
            .unwrap();
        // When / Then
        assert_eq!(
            fanout.artifact.as_ref(),
            Some(&WorkflowValue::Object(
                [
                    ("x".into(), x_artifact.clone()),
                    ("y".into(), y_artifact.clone())
                ]
                .into()
            ))
        );
        assert_eq!(fanout.status, RuntimeNodeExecutionStatus::Completed);
        assert_eq!(*tree.aggregate.state(), RuntimeExecutionState::Completed);
    }
}

mod approval_tests {
    use super::*;

    #[test]
    fn test_承認付きcommand_正常終了を承認待ちへ再生し承認事実で完了する() {
        // Given
        let mut definition = approval_definition();
        definition.nodes[0] = command_leaf("reviewed");
        let mut log = FactLog::new();
        log.push(
            meta("parent", None, "main", NodeKindName::Sequence, 1),
            started_root(workflow_root(definition)),
        );
        let node = meta(TREE, Some("parent"), "reviewed", NodeKindName::Command, 1);
        log.push_child(
            node.clone(),
            ExecutionParentRef::sequence_child(test_execution_id("parent")),
        );
        log.push(node.clone(), exited(0));

        // When
        let waiting = fold_execution_tree(TREE, &log.records).unwrap().unwrap();

        // Then
        assert_eq!(
            waiting.aggregate.read_model().current_node.as_deref(),
            Some("reviewed")
        );
        assert_eq!(
            node_status(&waiting, TREE),
            RuntimeNodeExecutionStatus::WaitingApproval
        );
        assert_eq!(*waiting.aggregate.state(), RuntimeExecutionState::Running);

        // When
        log.push(
            node,
            NodeFact::ApprovalGranted(ApprovalGrantedFact { comment: None }),
        );
        let approved = fold_execution_tree(TREE, &log.records).unwrap().unwrap();

        // Then
        assert_eq!(
            node_status(&approved, TREE),
            RuntimeNodeExecutionStatus::Completed
        );
        assert_eq!(
            *approved.aggregate.state(),
            RuntimeExecutionState::Completed
        );
    }

    fn approval_definition() -> WorkflowDefinitionContent {
        let reviewed = session_leaf("reviewed");
        workflow_definition(
            vec![
                reviewed,
                sequence_node(
                    "main",
                    vec![crate::domain::workflow::SequenceChild {
                        approval: true,
                        isolated: false,
                        name: "reviewed".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Exit,
                        ),
                    }],
                ),
            ],
            "main",
        )
    }

    #[test]
    fn test_approval_二信号が揃っても承認事実まで完了しない() {
        // Given: completion: approval の node が二信号まで揃った事実列
        let mut log = FactLog::new();
        log.push(
            meta("main-exec", None, "main", NodeKindName::Sequence, 1),
            started_root(workflow_root(approval_definition())),
        );
        let node = meta(
            "r-exec",
            Some("main-exec"),
            "reviewed",
            NodeKindName::Session,
            1,
        );
        log.push_child(
            node.clone(),
            ExecutionParentRef::sequence_child(test_execution_id("main-exec")),
        );
        log.push(node.clone(), submit());
        log.push(node.clone(), stop());

        // When / Then: 承認待ちの導出
        let waiting = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
        assert_eq!(
            node_status(&waiting, "r-exec"),
            RuntimeNodeExecutionStatus::WaitingApproval
        );
        assert_eq!(*waiting.aggregate.state(), RuntimeExecutionState::Running);

        // When: approval_granted の追記
        log.push(
            node,
            NodeFact::ApprovalGranted(ApprovalGrantedFact { comment: None }),
        );
        let approved = fold_execution_tree(TREE, &log.records).unwrap().unwrap();

        // Then: human の承認事実で完了が導出される
        assert_eq!(
            node_status(&approved, "r-exec"),
            RuntimeNodeExecutionStatus::Completed
        );
        assert_eq!(
            *approved.aggregate.state(),
            RuntimeExecutionState::Completed
        );
    }

    #[test]
    fn test_approval_正常終了と異常終了と消失の前後で承認待ちを維持する() {
        for (process_exit, working) in [
            (exited(0), true),
            (exited(1), false),
            (process_lost(), false),
        ] {
            // Given: completion: approval の Session Node が承認待ちに到達した事実列
            let mut log = FactLog::new();
            log.push(
                meta("main-exec", None, "main", NodeKindName::Sequence, 1),
                started_root(workflow_root(approval_definition())),
            );
            let node = meta(
                "r-exec",
                Some("main-exec"),
                "reviewed",
                NodeKindName::Session,
                1,
            );
            log.push_child(
                node.clone(),
                ExecutionParentRef::sequence_child(test_execution_id("main-exec")),
            );
            log.push(node.clone(), attached("session-1"));
            if working {
                log.push(
                    node.clone(),
                    NodeFact::AgentActivityObserved(AgentActivityObservedFact {
                        activity: AgentSessionActivity::Working,
                    }),
                );
            }
            log.push(node.clone(), submit());
            log.push(node.clone(), stop());
            assert_eq!(
                node_status(
                    &fold_execution_tree(TREE, &log.records).unwrap().unwrap(),
                    "r-exec",
                ),
                RuntimeNodeExecutionStatus::WaitingApproval
            );

            // When
            log.push(node, process_exit);
            let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();

            // Then: プロセス在否と承認待ちの状態を混同しない
            assert_eq!(
                node_status(&tree, "r-exec"),
                RuntimeNodeExecutionStatus::WaitingApproval
            );
            assert_eq!(
                derive_session_facts(&log.records, &test_execution_id("r-exec"), "session-1")
                    .activity()
                    .current(),
                AgentSessionActivity::AwaitingInstruction
            );
        }
    }
}

mod failure_tests {
    use super::*;

    #[test]
    fn test_commandの異常process_exitだけでは成果を導出せずrunningを保つ() {
        // Given
        let definition = workflow_definition(
            vec![
                command_leaf("c"),
                sequence_node(
                    "main",
                    vec![crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "c".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Exit,
                        ),
                    }],
                ),
            ],
            "main",
        );
        let mut log = FactLog::new();
        log.push(
            meta("main-exec", None, "main", NodeKindName::Sequence, 1),
            started_root(workflow_root(definition)),
        );
        let c = meta("c-exec", Some("main-exec"), "c", NodeKindName::Command, 1);
        log.push_child(
            c.clone(),
            ExecutionParentRef::sequence_child(test_execution_id("main-exec")),
        );
        log.push(c, exited(1));

        // When
        let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
        // Then
        assert_eq!(
            tree.aggregate.read_model().current_node.as_deref(),
            Some("c")
        );
        assert_eq!(
            node_status(&tree, "c-exec"),
            RuntimeNodeExecutionStatus::Running
        );
        assert_eq!(*tree.aggregate.state(), RuntimeExecutionState::Running);
    }
}

mod process_observation_tests {
    use super::*;

    #[test]
    fn test_command起動失敗_差分再生で理由を更新し起動成功で解消し完了後の失敗は記録しない() {
        // Given
        let mut log = FactLog::new();
        let root_meta = meta(TREE, None, "work", NodeKindName::Command, 1);
        log.push(
            root_meta.clone(),
            started_root(workflow_root(workflow_definition(
                vec![command_leaf("work")],
                "work",
            ))),
        );
        let (mut fold, _, ()) =
            TreeFold::from_records_observed(TREE, &log.records, &super::observe_nothing)
                .unwrap()
                .unwrap();
        for reason in ["spawn failed", "preparation failed"] {
            // When
            log.push(
                root_meta.clone(),
                NodeFact::RuntimeFailureObserved(RuntimeFailureObservedFact {
                    reason: reason.into(),
                    failure_kind: NodeExecutionFailureKind::InfrastructureCrash,
                }),
            );
            fold.push_observed(
                log.records.last().unwrap(),
                &mut (),
                &super::observe_nothing,
            )
            .unwrap();
            let view = fold.view().unwrap();
            // Then
            assert_eq!(
                view.runtime_failure_reasons.get(TREE).map(AsRef::as_ref),
                Some(reason)
            );
            assert_eq!(
                view,
                fold_execution_tree(TREE, &log.records).unwrap().unwrap()
            );
            assert_eq!(
                view.aggregate
                    .node_execution(&test_execution_id(TREE))
                    .unwrap()
                    .status,
                RuntimeNodeExecutionStatus::Running
            );
        }
        // When
        log.push(
            root_meta.clone(),
            NodeFact::CommandSpawned(crate::domain::workflow::CommandSpawnedFact {
                display_command: "true".into(),
                shell: None,
                cwd: None,
            }),
        );
        fold.push_observed(
            log.records.last().unwrap(),
            &mut (),
            &super::observe_nothing,
        )
        .unwrap();
        // Then
        assert!(fold.view().unwrap().runtime_failure_reasons.is_empty());
        assert_eq!(
            fold.view().unwrap(),
            fold_execution_tree(TREE, &log.records).unwrap().unwrap()
        );
        // When
        for fact in [
            NodeFact::ExecutionCompleted,
            NodeFact::RuntimeFailureObserved(RuntimeFailureObservedFact {
                reason: "spawn failed after completion".into(),
                failure_kind: NodeExecutionFailureKind::InfrastructureCrash,
            }),
        ] {
            log.push(root_meta.clone(), fact);
            fold.push_observed(
                log.records.last().unwrap(),
                &mut (),
                &super::observe_nothing,
            )
            .unwrap();
        }
        // Then
        assert!(fold.view().unwrap().runtime_failure_reasons.is_empty());
        assert_eq!(
            fold.view().unwrap(),
            fold_execution_tree(TREE, &log.records).unwrap().unwrap()
        );
    }

    #[test]
    fn test_session起動失敗_差分再生で理由を記録しsession紐づけで解消し完了後の失敗も記録する() {
        // Given
        let mut log = FactLog::new();
        let root_meta = meta(TREE, None, "work", NodeKindName::Session, 1);
        log.push(
            root_meta.clone(),
            started_root(workflow_root(workflow_definition(
                vec![session_leaf("work")],
                "work",
            ))),
        );
        let (mut fold, _, ()) =
            TreeFold::from_records_observed(TREE, &log.records, &super::observe_nothing)
                .unwrap()
                .unwrap();
        // When
        log.push(
            root_meta.clone(),
            NodeFact::RuntimeFailureObserved(RuntimeFailureObservedFact {
                reason: "activation failed".into(),
                failure_kind: NodeExecutionFailureKind::InfrastructureCrash,
            }),
        );
        fold.push_observed(
            log.records.last().unwrap(),
            &mut (),
            &super::observe_nothing,
        )
        .unwrap();
        // Then
        let view = fold.view().unwrap();
        assert_eq!(
            view.runtime_failure_reasons.get(TREE).map(AsRef::as_ref),
            Some("activation failed")
        );
        assert_eq!(
            view,
            fold_execution_tree(TREE, &log.records).unwrap().unwrap()
        );
        // When
        log.push(root_meta.clone(), attached("session-1"));
        fold.push_observed(
            log.records.last().unwrap(),
            &mut (),
            &super::observe_nothing,
        )
        .unwrap();
        // Then
        let attached_view = fold.view().unwrap();
        assert!(attached_view.runtime_failure_reasons.is_empty());
        assert_eq!(
            attached_view
                .aggregate
                .ensure_restarted_attempt_started(&test_execution_id(TREE)),
            Err(
                crate::domain::workflow::WorkflowError::RestartedAttemptNotStarted(
                    "activation failed".into()
                )
            )
        );
        assert_eq!(
            fold.view().unwrap(),
            fold_execution_tree(TREE, &log.records).unwrap().unwrap()
        );
        // When
        for fact in [
            NodeFact::ExecutionCompleted,
            NodeFact::RuntimeFailureObserved(RuntimeFailureObservedFact {
                reason: "activation failed after completion".into(),
                failure_kind: NodeExecutionFailureKind::InfrastructureCrash,
            }),
        ] {
            log.push(root_meta.clone(), fact);
            fold.push_observed(
                log.records.last().unwrap(),
                &mut (),
                &super::observe_nothing,
            )
            .unwrap();
        }
        // Then
        let view = fold.view().unwrap();
        assert_eq!(
            view.runtime_failure_reasons.get(TREE).map(AsRef::as_ref),
            Some("activation failed after completion")
        );
        assert_eq!(
            view,
            fold_execution_tree(TREE, &log.records).unwrap().unwrap()
        );
    }

    #[test]
    fn runtime_failure_facts_do_not_settle_session_or_command_attempts() {
        for kind in [NodeKindName::Session, NodeKindName::Command] {
            let mut log = FactLog::new();
            let root_meta = meta("root-exec", None, "work", kind, 1);
            let definition = if kind == NodeKindName::Session {
                session_leaf("work")
            } else {
                command_leaf("work")
            };
            log.push(
                root_meta.clone(),
                started_root(workflow_root(workflow_definition(vec![definition], "work"))),
            );
            log.push(
                root_meta.clone(),
                NodeFact::RuntimeFailureObserved(RuntimeFailureObservedFact {
                    reason: "activation failed".into(),
                    failure_kind: NodeExecutionFailureKind::InfrastructureCrash,
                }),
            );
            let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
            let node = tree
                .aggregate
                .node_execution(&test_execution_id("root-exec"))
                .unwrap();
            assert_eq!(node.status, RuntimeNodeExecutionStatus::Running);
            assert_eq!(node.attempt, 1);
            assert_eq!(node.completed_at, None);
            assert_eq!(tree.aggregate.connected_session(&node.id), None);
            assert!(matches!(
                log.records.last().unwrap().fact,
                NodeFact::RuntimeFailureObserved(_)
            ));
        }
    }

    #[test]
    fn session_process_exit_and_resume_facts_preserve_the_same_unfinished_attempt() {
        for process_exit in [exited(0), exited(1), process_lost()] {
            let mut log = FactLog::new();
            let root_meta = meta("root-exec", None, "session", NodeKindName::Session, 1);
            log.push(root_meta.clone(), started_root(session_root()));
            log.push(root_meta.clone(), attached("session-1"));
            log.push(root_meta.clone(), submit());
            log.push(root_meta.clone(), process_exit);
            log.push(root_meta, NodeFact::ResumeRequested);
            let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
            let node = tree
                .aggregate
                .node_execution(&test_execution_id("root-exec"))
                .unwrap();
            assert_eq!(node.status, RuntimeNodeExecutionStatus::Running);
            assert_eq!(node.attempt, 1);
            assert_eq!(
                tree.aggregate.connected_session(&node.id),
                Some("session-1")
            );
            assert_eq!(
                node.completion_signals,
                crate::domain::workflow::NodeCompletionSignalState::SubmitReceived
            );
        }
    }
}

mod command_process_exit_tests {
    use super::*;

    #[test]
    fn test_command_正常終了だけで完了し再開要求で終了判定を変えない() {
        // Given
        for (fact, expected) in [
            (exited(0), RuntimeNodeExecutionStatus::Completed),
            (exited(1), RuntimeNodeExecutionStatus::Running),
            (process_lost(), RuntimeNodeExecutionStatus::Running),
        ] {
            let mut log = FactLog::new();
            let root_meta = meta("root-exec", None, "command", NodeKindName::Command, 1);
            log.push(
                root_meta.clone(),
                started_root(workflow_root(workflow_definition(
                    vec![command_leaf("command")],
                    "command",
                ))),
            );
            log.push(root_meta.clone(), fact);

            // When
            let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();

            // Then
            assert_eq!(node_status(&tree, "root-exec"), expected);

            log.push(root_meta, NodeFact::ResumeRequested);
            let resumed = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
            assert_eq!(node_status(&resumed, "root-exec"), expected);
        }
    }
}

mod retroactive_interpretation_tests {
    use super::*;

    /// 許容済みトレードオフの固定: 「当時完了と判定した」という記録は持たず、
    /// 完了は fold 時点の規則で毎回導出される。規則が変われば同じログの解釈も
    /// 変わる。このテストは、完了・遷移を表す事実が入力に一切存在しないことと、
    /// それでも完了が導出されることを両方主張する。
    #[test]
    fn test_遡及_完了は記録ではなくfold時点の規則による導出である() {
        let mut log = FactLog::new();
        let root_meta = meta("root-exec", None, "session", NodeKindName::Session, 1);
        log.push(root_meta.clone(), started_root(session_root()));
        log.push(root_meta.clone(), submit());
        log.push(root_meta, stop());

        // 入力の事実語彙に遷移（completed 等）は存在しない
        for record in &log.records {
            assert!(matches!(
                record.fact,
                NodeFact::Started(_) | NodeFact::SubmitReceived(_) | NodeFact::StopReceived(_)
            ));
        }

        // それでも完了は導出される（規則: Submit + Stop 揃いで完了）
        let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
        assert_eq!(*tree.aggregate.state(), RuntimeExecutionState::Completed);
    }
}

mod input_validation_tests {
    use super::*;

    #[test]
    fn test_空の事実列は木が存在しない() {
        assert!(fold_execution_tree(TREE, &[]).unwrap().is_none());
    }

    #[test]
    fn test_別のtreeの行が混ざった入力は拒否する() {
        let mut log = FactLog::new();
        log.push(
            meta("root-exec", None, "session", NodeKindName::Session, 1),
            started_root(session_root()),
        );
        assert!(fold_execution_tree("other-tree", &log.records).is_err());
    }

    #[test]
    fn test_先頭がstartedではない事実列を拒否する() {
        let mut log = FactLog::new();
        log.push(
            meta("root-exec", None, "session", NodeKindName::Session, 1),
            submit(),
        );

        assert!(fold_execution_tree(TREE, &log.records).is_err());
    }

    #[test]
    fn test_先頭startedがrootを持たない事実列を拒否する() {
        let mut log = FactLog::new();
        log.push(
            meta("root-exec", None, "session", NodeKindName::Session, 1),
            NodeFact::Started(StartedFact {
                definition_id: new_definition_id(),
                inheritance: Default::default(),
                parent: None,
                root: None,
            }),
        );

        assert!(fold_execution_tree(TREE, &log.records).is_err());
    }
}

#[test]
fn test_隔離成果選択_同名slotは開始順と完了順によらず最後に提出した成果を選ぶ() {
    // Given
    let work = codex_session("work");
    let mut main = fanout_node(
        "main",
        vec![crate::domain::workflow::SequenceChild {
            approval: false,
            isolated: true,
            name: "work".into(),
            inputs: vec![],
            lifetime: None,
            loop_guard: None,
            next: crate::domain::workflow::Next::To(crate::domain::workflow::Target::Exit),
        }],
    );
    if let NodeKind::Fanout(spec) = &mut main.kind {
        spec.children[0].each = Some(crate::domain::workflow::ValueRef::new("list"));
    }
    let definition = WorkflowDefinitionContent {
        name: "test".into(),
        description: "test".into(),
        nodes: vec![main, work],
        ..Default::default()
    };
    let mut source=crate::domain::workflow::entities::workflow_execution::test_helpers::definition_fixture::seeded(definition);
    *source.nodes.iter_mut().find(|n| n.name == "seed").unwrap() = codex_session("seed");
    let mut root = workflow_root(source);
    root.repository_root = Some("/repo".into());
    let mut log = FactLog::new();
    log.push(
        meta("root", None, "main", NodeKindName::Sequence, 1),
        started_root(root),
    );
    log.seed("root", 2);
    log.push_child(
        meta(TREE, Some("root"), "dispatch", NodeKindName::Fanout, 1),
        ExecutionParentRef::sequence_child(test_execution_id("root")),
    );
    let first = meta("first", Some(TREE), "work", NodeKindName::Session, 2);
    let second = meta("second", Some(TREE), "work", NodeKindName::Session, 1);
    log.push_child(
        first.clone(),
        ExecutionParentRef::fanout_child(test_execution_id(TREE), Some(0), 0),
    );
    log.push_child(
        second.clone(),
        ExecutionParentRef::fanout_child(test_execution_id(TREE), Some(1), 0),
    );
    let started = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
    assert_eq!(*started.aggregate.state(), RuntimeExecutionState::Running);
    use crate::domain::workflow::services::artifact_query::latest_artifact_by_display_name;
    assert!(
        latest_artifact_by_display_name(TREE, &log.records, "work#1")
            .unwrap()
            .is_none()
    );
    log.push(first.clone(), submit());
    log.push(second.clone(), submit());
    log.push(second, stop());
    log.push(first, stop());

    // When
    let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
    // Then
    assert_eq!(*tree.aggregate.state(), RuntimeExecutionState::Completed);
    for (name, id, branch) in [
        ("work#0", "first", "releash/isolated/first-a2"),
        ("work#1", "second", "releash/isolated/second-a1"),
    ] {
        let artifact = latest_artifact_by_display_name(TREE, &log.records, name)
            .unwrap()
            .unwrap();
        let node = tree
            .aggregate
            .node_execution(&test_execution_id(id))
            .unwrap();
        assert_eq!(node.artifact.as_ref(), Some(&artifact.value));
        assert_eq!(
            artifact
                .value
                .get("worktree")
                .unwrap()
                .get("branch")
                .unwrap()
                .as_str()
                .unwrap(),
            branch
        );
    }
    assert!(matches!(
        latest_artifact_by_display_name(TREE, &log.records, "missing"),
        Err(crate::domain::workflow::WorkflowError::Validation(_))
    ));
    let composite = latest_artifact_by_display_name(TREE, &log.records, "dispatch")
        .unwrap()
        .unwrap();
    assert_eq!(
        composite
            .value
            .get("work")
            .unwrap()
            .get("0")
            .unwrap()
            .get("worktree")
            .unwrap()
            .get("branch")
            .unwrap()
            .as_str()
            .unwrap(),
        "releash/isolated/first-a2"
    );
    assert_eq!(
        composite
            .value
            .get("work")
            .unwrap()
            .get("1")
            .unwrap()
            .get("worktree")
            .unwrap()
            .get("branch")
            .unwrap()
            .as_str()
            .unwrap(),
        "releash/isolated/second-a1"
    );
}

#[test]
fn test_終端事実_定義の変更や後続の事実に依存せず最初の終端と時刻を維持する() {
    // Given
    let mut log = FactLog::new();
    let root_meta = meta("main", None, "main", NodeKindName::Sequence, 1);
    log.push(
        root_meta.clone(),
        started_root(TreeRootFact {
            launched_as: ExecutionTreeLaunch::Workflow,
            ..session_root().without_definition()
        }),
    );
    log.push_child(
        meta("child", Some("main"), "missing", NodeKindName::Command, 1),
        ExecutionParentRef::sequence_child(test_execution_id("main")),
    );
    log.push(root_meta.clone(), NodeFact::ExecutionCompleted);
    log.push(
        root_meta.clone(),
        NodeFact::ArchiveRequested(crate::domain::workflow::ArchiveRequestedFact {
            archived_at: 1.0,
        }),
    );
    log.push(root_meta.clone(), NodeFact::RestoreRequested);
    log.push(root_meta, NodeFact::ExecutionCompleted);
    // When
    let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
    let model = tree.aggregate.read_model();
    // Then
    assert_eq!(tree.aggregate.state(), &RuntimeExecutionState::Completed);
    assert_eq!(model.completed_at, Some(3.0));
    assert_eq!(model.node_executions.len(), 2);
    assert!(model
        .node_executions
        .iter()
        .all(|node| !node.status.is_active()));
    assert!(tree.aggregate.advances_to_apply(&[]).is_empty());
}

#[test]
fn test_再試行の復元_タブの引き継ぎと投影が同じ先行実行を参照する() {
    // Given
    let mut log = FactLog::new();
    let root = meta("root", None, "main", NodeKindName::Sequence, 1);
    let old = meta("old", Some("root"), "work", NodeKindName::Session, 1);
    let new = meta("new", Some("root"), "work", NodeKindName::Session, 2);
    log.push(
        root.clone(),
        started_root(TreeRootFact {
            launched_as: ExecutionTreeLaunch::Workflow,
            ..session_root().without_definition()
        }),
    );
    log.push_child(
        old.clone(),
        ExecutionParentRef::sequence_child(test_execution_id("root")),
    );
    log.push(old.clone(), attached("previous"));
    log.push(old, NodeFact::RetryRequested);
    log.push_child(
        new,
        ExecutionParentRef::sequence_child(test_execution_id("root")),
    );
    log.push(root, NodeFact::ExecutionCompleted);
    // When
    let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
    let successor = test_execution_id("new");
    let predecessors = predecessors_by_successor(tree.aggregate.node_executions());
    let sessions = tree.aggregate.superseded_sessions(&successor);
    // Then
    assert_eq!(predecessors[&successor].as_str(), "old");
    assert_eq!(
        tree.aggregate.connected_session(predecessors[&successor]),
        Some("previous")
    );
    assert_eq!(sessions, ["previous"]);
}

#[test]
fn test_終端復元_定義がなくても再試行関係と記録済みの表示属性を保持する() {
    // Given
    let mut log = FactLog::new();
    let root = meta("root", None, "main", NodeKindName::Sequence, 1);
    let old = meta("old", Some("root"), "work", NodeKindName::Session, 1);
    let new = meta("new", Some("root"), "work", NodeKindName::Session, 2);
    log.push(
        root.clone(),
        started_root(TreeRootFact {
            launched_as: ExecutionTreeLaunch::Workflow,
            ..session_root().without_definition()
        }),
    );
    log.push_child(
        old.clone(),
        ExecutionParentRef::sequence_child(test_execution_id("root")),
    );
    log.push(old.clone(), NodeFact::RetryRequested);
    log.push_child(
        new.clone(),
        ExecutionParentRef::sequence_child(test_execution_id("root")),
    );
    log.push(new.clone(), attached("agent"));
    log.push(new.clone(), submit());
    log.push(
        new.clone(),
        artifact(
            "result",
            WorkflowValue::Object([("result".into(), WorkflowValue::Boolean(true))].into()),
        ),
    );
    log.push(
        new.clone(),
        NodeFact::StopReceived(StopReceivedFact {
            activity_after_stop: Default::default(),
            result_summary: Some("done".into()),
            token_usage: Some(crate::domain::workflow::TokenUsage {
                input_tokens: 1,
                output_tokens: 2,
            }),
        }),
    );
    log.push(root.clone(), NodeFact::ExecutionCompleted);
    log.push(new, NodeFact::RetryRequested);
    // When
    let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
    // Then
    assert_eq!(tree.aggregate.state(), &RuntimeExecutionState::Completed);
    assert_eq!(
        tree.aggregate
            .node_execution(&test_execution_id("old"))
            .unwrap()
            .status,
        RuntimeNodeExecutionStatus::Completed
    );
    assert_eq!(
        predecessors_by_successor(tree.aggregate.node_executions())
            .get(&test_execution_id("new"))
            .map(|id| id.as_str()),
        Some("old")
    );
    let node = tree
        .aggregate
        .node_execution(&test_execution_id("new"))
        .unwrap();
    assert_eq!(node.status, RuntimeNodeExecutionStatus::Completed);
    assert_eq!(tree.aggregate.connected_session(&node.id), Some("agent"));
    assert!(node.completion_signals.is_ready());
    assert_eq!(
        node.artifact,
        Some(WorkflowValue::Object(
            [("result".into(), WorkflowValue::Boolean(true))].into()
        ))
    );
    assert_eq!(node.result_summary.as_deref(), Some("done"));
    assert_eq!(node.token_usage.as_ref().unwrap().output_tokens, 2);
    assert_eq!(tree.aggregate.updated_at, 9.0);
}

#[test]
fn test_終端復元_読める定義では終端前に完了した葉の状態と完了時刻を保つ() {
    // Given
    for stop_first in [false, true] {
        let mut log = FactLog::new();
        let root = meta("root", None, "main", NodeKindName::Fanout, 1);
        log.push(
            root.clone(),
            started_root(workflow_root(workflow_definition(
                vec![
                    fanout_node(
                        "main",
                        vec![
                            crate::domain::workflow::SequenceChild {
                                approval: false,
                                isolated: false,
                                name: "command".into(),
                                inputs: vec![],
                                lifetime: None,
                                loop_guard: None,
                                next: crate::domain::workflow::Next::To(
                                    crate::domain::workflow::Target::Node("session".into()),
                                ),
                            },
                            crate::domain::workflow::SequenceChild {
                                approval: false,
                                isolated: false,
                                name: "session".into(),
                                inputs: vec![],
                                lifetime: None,
                                loop_guard: None,
                                next: crate::domain::workflow::Next::To(
                                    crate::domain::workflow::Target::Node("pending".into()),
                                ),
                            },
                            crate::domain::workflow::SequenceChild {
                                approval: false,
                                isolated: false,
                                name: "pending".into(),
                                inputs: vec![],
                                lifetime: None,
                                loop_guard: None,
                                next: crate::domain::workflow::Next::To(
                                    crate::domain::workflow::Target::Exit,
                                ),
                            },
                        ],
                    ),
                    command_leaf("command"),
                    session_leaf("session"),
                    session_leaf("pending"),
                ],
                "main",
            ))),
        );
        for (index, (name, kind)) in [
            ("command", NodeKindName::Command),
            ("session", NodeKindName::Session),
            ("pending", NodeKindName::Session),
        ]
        .into_iter()
        .enumerate()
        {
            log.push_child(
                meta(name, Some("root"), name, kind, 1),
                ExecutionParentRef::fanout_child(test_execution_id("root"), None, index),
            );
        }
        let command = meta("command", Some("root"), "command", NodeKindName::Command, 1);
        log.push(
            command,
            NodeFact::ProcessExited(crate::domain::workflow::ProcessExitedFact {
                exit_code: Some(0),
                result_summary: Some("done".into()),
                failure_kind: None,
                failure_reason: None,
            }),
        );
        let session = meta("session", Some("root"), "session", NodeKindName::Session, 1);
        if stop_first {
            log.push(session.clone(), stop());
        }
        log.push(session.clone(), submit());
        log.push(
            session.clone(),
            artifact(
                "result",
                WorkflowValue::Object([("ok".into(), WorkflowValue::Boolean(true))].into()),
            ),
        );
        if !stop_first {
            log.push(session, stop());
        }
        log.push(
            meta("pending", Some("root"), "pending", NodeKindName::Session, 1),
            stop(),
        );
        let mut expected = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
        log.push(root, NodeFact::ExecutionCompleted);
        expected
            .aggregate
            .replay_terminal_fact(&NodeFact::ExecutionCompleted, log.seq as f64);

        // When
        let actual = fold_execution_tree(TREE, &log.records).unwrap().unwrap();

        // Then
        assert_eq!(
            actual.aggregate.read_model(),
            expected.aggregate.read_model()
        );
        for (name, completed_at) in [("command", 5.0), ("session", 8.0), ("pending", 10.0)] {
            let node = actual
                .aggregate
                .node_execution(&test_execution_id(name))
                .unwrap();
            assert_eq!(node.status, RuntimeNodeExecutionStatus::Completed, "{name}");
            assert_eq!(node.completed_at, Some(completed_at), "{name}");
        }
    }
}

#[test]
fn test_終端復元_完了済み隔離nodeの提出artifactにworktreeを保持する() {
    // Given
    let mut log = FactLog::new();
    let root = meta("session", None, "session", NodeKindName::Session, 1);
    let worktree = crate::domain::workflow::IsolatedWorktree::for_attempt(
        "/repo",
        &test_execution_id("session"),
        1,
    );
    let mut started = started_root(session_root());
    if let NodeFact::Started(started) = &mut started {
        started.inheritance =
            crate::domain::workflow::value_objects::ConversationInheritance::Never {
                worktree: Some(worktree.clone()),
            };
    }
    log.push(root.clone(), started);
    log.push(root.clone(), submit());
    log.push(
        root.clone(),
        artifact(
            "result",
            WorkflowValue::Object([("ok".into(), WorkflowValue::Boolean(true))].into()),
        ),
    );
    log.push(root, NodeFact::ExecutionCompleted);

    // When
    let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
    let model = tree.aggregate.read_model();

    // Then
    let node = &model.node_executions[0];
    assert_eq!(node.status, NodeExecutionStatus::Completed);
    assert_eq!(node.worktree.as_ref(), Some(&worktree));
    assert_eq!(
        node.artifact.as_ref().unwrap().value,
        WorkflowValue::Object(
            [
                ("ok".into(), WorkflowValue::Boolean(true)),
                (
                    "worktree".into(),
                    WorkflowValue::Object(
                        [
                            ("branch".into(), WorkflowValue::String(worktree.branch)),
                            ("path".into(), WorkflowValue::String(worktree.path)),
                        ]
                        .into()
                    )
                ),
            ]
            .into()
        )
    );
}

#[test]
fn test_終端復元_読める定義と定義なしで同じ状態と記録属性を復元する() {
    // Given
    let mut log = FactLog::new();
    let root = meta("root", None, "main", NodeKindName::Command, 1);
    log.push(
        root.clone(),
        started_root(workflow_root(workflow_definition(
            vec![NodeDefinition {
                name: "main".into(),
                kind: NodeKind::Command {
                    spec: crate::domain::workflow::CommandSpec {
                        run: "true".into(),
                        env: Default::default(),
                    },
                    artifact: None,
                },
                ..Default::default()
            }],
            "main",
        ))),
    );
    log.push(
        root.clone(),
        NodeFact::CommandSpawned(crate::domain::workflow::CommandSpawnedFact {
            display_command: "true".into(),
            shell: None,
            cwd: None,
        }),
    );
    log.push(root, NodeFact::ExecutionCompleted);
    let expected = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
    if let NodeFact::Started(started) = &mut log.records[0].fact {
        started.root.as_mut().unwrap().definition = None;
    }
    // When
    let actual = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
    // Then
    assert!(expected.root.definition.is_some());
    assert!(expected.aggregate.workflow.is_some());
    assert!(actual.root.definition.is_none());
    assert!(actual.aggregate.workflow.is_none());
    let model = actual.aggregate.read_model();
    assert_eq!(model.node_executions.len(), 1);
    assert_eq!(
        model.node_executions[0].display_command.as_deref(),
        Some("true")
    );
    assert_eq!(model, expected.aggregate.read_model());
}

#[test]
fn test_終端復元_定義なしworkflowの葉は完了条件を推定せず終端事実で決着する() {
    // Given
    for stop_first in [false, true] {
        let mut log = FactLog::new();
        let root = meta("root", None, "main", NodeKindName::Fanout, 1);
        let session = meta("session", Some("root"), "session", NodeKindName::Session, 1);
        let command = meta("command", Some("root"), "command", NodeKindName::Command, 1);
        log.push(
            root.clone(),
            started_root(TreeRootFact {
                launched_as: ExecutionTreeLaunch::Workflow,
                ..session_root().without_definition()
            }),
        );
        log.push_child(
            session.clone(),
            ExecutionParentRef::fanout_child(test_execution_id("root"), None, 0),
        );
        log.push_child(
            command.clone(),
            ExecutionParentRef::fanout_child(test_execution_id("root"), None, 1),
        );
        if stop_first {
            log.push(session.clone(), stop());
        }
        log.push(session.clone(), submit());
        log.push(
            session.clone(),
            artifact(
                "result",
                WorkflowValue::Object([("ok".into(), WorkflowValue::Boolean(true))].into()),
            ),
        );
        if !stop_first {
            log.push(session, stop());
        }
        log.push(
            command,
            NodeFact::ProcessExited(crate::domain::workflow::ProcessExitedFact {
                exit_code: Some(0),
                result_summary: Some("done".into()),
                failure_kind: None,
                failure_reason: None,
            }),
        );
        log.push(root, NodeFact::ExecutionCompleted);

        // When
        let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
        let model = tree.aggregate.read_model();

        // Then
        assert_eq!(tree.aggregate.state(), &RuntimeExecutionState::Completed);
        let expected = NodeExecutionStatus::Completed;
        for node in &model.node_executions {
            assert_eq!(node.status, expected);
            assert_eq!(node.completed_at, Some(log.seq as f64));
        }
        assert_eq!(model.node_executions.len(), 3);
        let session = model
            .node_executions
            .iter()
            .find(|node| node.id == "session")
            .unwrap();
        let command = model
            .node_executions
            .iter()
            .find(|node| node.id == "command")
            .unwrap();
        assert!(session.completion_signals.is_ready());
        assert_eq!(
            session.artifact.as_ref().unwrap().value,
            WorkflowValue::Object([("ok".into(), WorkflowValue::Boolean(true))].into())
        );
        assert_eq!(command.result_summary.as_deref(), Some("done"));
    }
}

#[test]
fn test_終端復元_単独sessionは定義なしでも二信号による完了時刻を保つ() {
    // Given
    let mut log = FactLog::new();
    let root = meta("session", None, "session", NodeKindName::Session, 1);
    log.push(
        root.clone(),
        started_root(session_root().without_definition()),
    );
    log.push(root.clone(), submit());
    log.push(root.clone(), stop());
    log.push(root, NodeFact::ExecutionCompleted);

    // When
    let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();

    // Then
    assert_eq!(tree.aggregate.state(), &RuntimeExecutionState::Completed);
    let node = tree
        .aggregate
        .node_execution(&test_execution_id("session"))
        .unwrap();
    assert_eq!(node.status, RuntimeNodeExecutionStatus::Completed);
    assert_eq!(node.completed_at, Some(3.0));
}

#[test]
fn test_事実復元_定義なしでも承認事実の完了時刻と提出属性を保持する() {
    // Given

    let mut log = FactLog::new();
    let root = meta("root", None, "main", NodeKindName::Session, 1);
    let definition = session_leaf("main");
    log.push(
        root.clone(),
        started_root(workflow_root(workflow_definition(vec![definition], "main"))),
    );
    log.push(root.clone(), attached("agent"));
    log.push(root.clone(), submit());
    log.push(
        root.clone(),
        artifact(
            "result",
            WorkflowValue::Object([("ok".into(), WorkflowValue::Boolean(true))].into()),
        ),
    );
    log.push(
        root.clone(),
        NodeFact::StopReceived(StopReceivedFact {
            activity_after_stop: Default::default(),
            result_summary: Some("done".into()),
            token_usage: Some(crate::domain::workflow::TokenUsage {
                input_tokens: 1,
                output_tokens: 2,
            }),
        }),
    );
    log.push(
        root.clone(),
        NodeFact::ApprovalGranted(ApprovalGrantedFact { comment: None }),
    );
    log.push(root, NodeFact::ExecutionCompleted);
    if let NodeFact::Started(started) = &mut log.records[0].fact {
        started.root.as_mut().unwrap().definition = None;
    }
    // When
    let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
    let model = tree.aggregate.read_model();
    // Then
    assert!(tree.aggregate.workflow.is_none());
    assert!(tree.aggregate.node_history.is_empty());
    assert_eq!(tree.aggregate.state(), &RuntimeExecutionState::Completed);
    let node = &model.node_executions[0];
    assert_eq!(node.status, NodeExecutionStatus::Completed);
    assert_eq!(node.completed_at, Some(6.0));
    assert_eq!(node.session_id.as_deref(), Some("agent"));
    assert_eq!(node.result_summary.as_deref(), Some("done"));
    assert_eq!(node.token_usage.as_ref().unwrap().output_tokens, 2);
    assert_eq!(
        node.artifact.as_ref().unwrap().contract.as_deref(),
        Some("result")
    );
    assert_eq!(
        node.artifact.as_ref().unwrap().value,
        WorkflowValue::Object([("ok".into(), WorkflowValue::Boolean(true))].into())
    );
}

#[test]
fn test_事実復元_承認待ちからのretry事実で旧attemptを終了する() {
    // Given
    let mut log = FactLog::new();
    let root = meta("root", None, "main", NodeKindName::Sequence, 1);
    let old = meta("old", Some("root"), "work", NodeKindName::Session, 1);
    let new = meta("new", Some("root"), "work", NodeKindName::Session, 2);
    log.push(
        root.clone(),
        started_root(TreeRootFact {
            launched_as: ExecutionTreeLaunch::Workflow,
            ..session_root().without_definition()
        }),
    );
    log.push_child(
        old.clone(),
        ExecutionParentRef::sequence_child(test_execution_id("root")),
    );
    log.push(old.clone(), submit());
    log.push(old.clone(), stop());
    log.push(old, NodeFact::RetryRequested);
    log.push_child(
        new.clone(),
        ExecutionParentRef::sequence_child(test_execution_id("root")),
    );
    log.push(new.clone(), submit());
    log.push(new, stop());
    log.push(root, NodeFact::ExecutionCompleted);
    // When
    let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
    // Then
    assert!(tree.aggregate.workflow.is_none());
    let old = tree
        .aggregate
        .node_execution(&test_execution_id("old"))
        .unwrap();
    assert_eq!(old.status, RuntimeNodeExecutionStatus::Completed);
    assert_eq!(old.completed_at, Some(6.0));
    assert_eq!(
        old.superseded_by.as_ref().map(|id| id.as_str()),
        Some("new")
    );
    let new = tree
        .aggregate
        .node_execution(&test_execution_id("new"))
        .unwrap();
    assert_eq!(new.status, RuntimeNodeExecutionStatus::Completed);
    assert_eq!(new.completed_at, Some(9.0));
}

#[test]
fn test_終端復元_読める定義の承認条件と全node公開情報を維持する() {
    // Given
    for approval in [false, true] {
        let work = session_leaf("work");
        let mut log = FactLog::new();
        let root = meta("root", None, "main", NodeKindName::Fanout, 1);
        let child = meta("child", Some("root"), "work", NodeKindName::Session, 1);
        log.push(
            root.clone(),
            started_root(workflow_root(workflow_definition(
                vec![
                    fanout_node(
                        "main",
                        vec![crate::domain::workflow::SequenceChild {
                            approval,
                            isolated: false,
                            name: "work".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Exit,
                            ),
                        }],
                    ),
                    work,
                ],
                "main",
            ))),
        );
        log.push_child(
            child.clone(),
            ExecutionParentRef::fanout_child(test_execution_id("root"), None, 0),
        );
        log.push(child.clone(), attached("agent"));
        log.push(child.clone(), submit());
        log.push(
            child.clone(),
            artifact(
                "result",
                WorkflowValue::Object([("ok".into(), WorkflowValue::Boolean(true))].into()),
            ),
        );
        log.push(
            child.clone(),
            NodeFact::StopReceived(StopReceivedFact {
                activity_after_stop: Default::default(),
                result_summary: Some("done".into()),
                token_usage: Some(crate::domain::workflow::TokenUsage {
                    input_tokens: 3,
                    output_tokens: 5,
                }),
            }),
        );
        if approval {
            log.push(
                child,
                NodeFact::ApprovalGranted(ApprovalGrantedFact { comment: None }),
            );
        }
        let expected = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
        let terminal_time = log.seq as f64 + 1.0;

        let expected_nodes = expected.aggregate.read_model().node_executions;
        log.push(root, NodeFact::ExecutionCompleted);

        // When
        let actual = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
        let model = actual.aggregate.read_model();

        // Then
        assert_eq!(actual.aggregate.state(), &RuntimeExecutionState::Completed);
        assert_eq!(model.completed_at, Some(terminal_time));
        assert_eq!(model.node_executions, expected_nodes);
        let child = model
            .node_executions
            .iter()
            .find(|node| node.id == "child")
            .unwrap();
        assert_eq!(child.completed_at, Some(if approval { 7.0 } else { 6.0 }));
        assert_eq!(child.status, NodeExecutionStatus::Completed);
    }
}

#[test]
fn test_実行木archive_rootの事実で子sessionもarchiveされrestoreではpausedを保つ() {
    // Given
    let mut log = FactLog::new();
    let root = meta("root", None, "root", NodeKindName::Sequence, 1);
    let child = meta("child", Some("root"), "child", NodeKindName::Session, 1);
    log.push(
        root.clone(),
        started_root(workflow_root(workflow_definition(
            vec![
                sequence_node(
                    "root",
                    vec![crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "child".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Exit,
                        ),
                    }],
                ),
                session_leaf("child"),
            ],
            "root",
        ))),
    );
    log.push_child(
        child.clone(),
        ExecutionParentRef::sequence_child(test_execution_id("root")),
    );
    log.push(
        child,
        NodeFact::SessionAttached(SessionAttachedFact {
            session_id: "session".into(),
            provider_session_id: Some("provider".into()),
            transcript_ref: None,
            initial_instruction_admitted: false,
        }),
    );
    log.push(
        root.clone(),
        NodeFact::ArchiveRequested(crate::domain::workflow::ArchiveRequestedFact {
            archived_at: 0.0,
        }),
    );
    let assert_child = |log: &FactLog, lifecycle| {
        let id = test_execution_id("child");
        // When
        let view = derive_session_facts(&log.records, &id, "session");
        // Then
        assert_eq!(view.lifecycle(), lifecycle);
        assert_eq!(view.provider_session_id(), Some("provider"));
        assert_eq!(
            folded_sessions(&log.records).session_of(&id),
            Some(("session", &view))
        );
    };
    assert_child(&log, AgentSessionLifecycle::Archived);
    log.push(root, NodeFact::RestoreRequested);
    assert_child(&log, AgentSessionLifecycle::Paused);
}

#[test]
fn test_repository所属の観測_旧実行木の不足だけを補い子の所属を混ぜない() {
    // Given
    let (mut log, root_meta) = completed_standalone_log("/gone");
    let mut child_meta = root_meta.clone();
    child_meta.parent_id = Some(root_meta.node_execution_id.clone());
    child_meta.node_execution_id = test_execution_id("child");
    log.push(
        child_meta,
        NodeFact::RepositoryRootObserved("/child-repo".into()),
    );
    // When / Then
    assert!(fold_execution_tree(TREE, &log.records)
        .unwrap()
        .unwrap()
        .root
        .repository_root
        .is_none());
    for _ in 0..2 {
        log.push(
            root_meta.clone(),
            NodeFact::RepositoryRootObserved("/repo".into()),
        );
        let folded = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
        assert_eq!(folded.root.repository_root.as_deref(), Some("/repo"));
        assert_eq!(
            folded.aggregate.read_model().status,
            ExecutionStatus::Running
        );
    }
    log.push(root_meta, NodeFact::RepositoryRootObserved("/other".into()));
    assert_eq!(
        fold_execution_tree(TREE, &log.records)
            .unwrap()
            .unwrap()
            .aggregate
            .unreadable_reason(),
        Some(&crate::domain::workflow::UnreadableReason::StateUnderivable)
    );
}

fn plan_sequence_log(explicit_terminal: bool) -> FactLog {
    let output = crate::domain::workflow::entities::workflow_execution::test_helpers::definition_fixture::with_artifact(session_leaf("make_plan"),"plan");
    let main = sequence_node(
        "main",
        vec![
            crate::domain::workflow::SequenceChild {
                approval: false,
                isolated: false,
                name: "make_plan".into(),
                inputs: vec![],
                lifetime: None,
                loop_guard: None,
                next: crate::domain::workflow::Next::To(crate::domain::workflow::Target::Node(
                    "review".into(),
                )),
            },
            crate::domain::workflow::SequenceChild {
                approval: false,
                isolated: false,
                name: "review".into(),
                inputs: vec![],
                lifetime: None,
                loop_guard: None,
                next: crate::domain::workflow::Next::To(crate::domain::workflow::Target::Exit),
            },
        ],
    );
    let mut log = FactLog::new();
    log.push(
        meta("main-exec", None, "main", NodeKindName::Sequence, 1),
        started_root(workflow_root(workflow_definition(
            vec![output, session_leaf("review"), main],
            "main",
        ))),
    );
    let make_plan = meta(
        "make-plan-exec",
        Some("main-exec"),
        "make_plan",
        NodeKindName::Session,
        1,
    );
    log.push_child(
        make_plan.clone(),
        ExecutionParentRef::sequence_child(test_execution_id("main-exec")),
    );
    log.push(make_plan.clone(), attached("session-plan"));
    log.push(make_plan.clone(), stop());
    log.push(make_plan.clone(), submit());
    log.push(
        make_plan,
        artifact(
            "plan",
            WorkflowValue::Object([("plan".into(), WorkflowValue::String("ready".into()))].into()),
        ),
    );
    let review = meta(
        "review-exec",
        Some("main-exec"),
        "review",
        NodeKindName::Session,
        1,
    );
    log.push_child(
        review.clone(),
        ExecutionParentRef::sequence_child(test_execution_id("main-exec")),
    );
    log.push(review.clone(), attached("session-review"));
    log.push(review.clone(), submit());
    log.push(review, stop());
    let root = meta("main-exec", None, "main", NodeKindName::Sequence, 1);
    if explicit_terminal {
        log.push(root.clone(), NodeFact::ExecutionCompleted);
    }
    log.push(
        root,
        NodeFact::ArchiveRequested(crate::domain::workflow::ArchiveRequestedFact {
            archived_at: 20.0,
        }),
    );
    log
}

#[test]
fn test_事実の追記_どの位置で区切っても全件foldと同じ状態になる() {
    // Given: Submit と Artifact の対、終端、archive を含む事実列
    for explicit_terminal in [false, true] {
        let log = plan_sequence_log(explicit_terminal);
        let full = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
        assert_eq!(*full.aggregate.state(), RuntimeExecutionState::Completed);

        for split in 1..log.records.len() {
            // When: 途中まで fold し、残りを 1 件ずつ足す
            let (mut fold, _, ()) = TreeFold::from_records_observed(
                TREE,
                &log.records[..split],
                &super::observe_nothing,
            )
            .unwrap()
            .unwrap();
            for record in &log.records[split..] {
                assert!(!fold.requires_restart(record));
                fold.push_observed(record, &mut (), &super::observe_nothing)
                    .unwrap();
            }

            // Then: 全件 fold と同じ状態になる
            assert_eq!(fold.view().unwrap(), full, "split at {split}");
        }
    }
}

#[test]
fn test_事実の追記_対のartifactを待つsubmitは読み出しにだけ反映する() {
    // Given: Submit までを fold した状態
    let log = plan_sequence_log(false);
    let submit_index = log
        .records
        .iter()
        .position(|record| matches!(record.fact, NodeFact::SubmitReceived(_)))
        .unwrap();
    let (mut fold, _, ()) = TreeFold::from_records_observed(
        TREE,
        &log.records[..=submit_index],
        &super::observe_nothing,
    )
    .unwrap()
    .unwrap();

    // When: 読み出した後に、対の Artifact を足す
    let before = fold.view().unwrap();
    fold.push_observed(
        &log.records[submit_index + 1],
        &mut (),
        &super::observe_nothing,
    )
    .unwrap();
    let after = fold.view().unwrap();

    // Then: どちらの時点も、同じ位置までの全件 fold と一致する
    assert_eq!(
        before,
        fold_execution_tree(TREE, &log.records[..=submit_index])
            .unwrap()
            .unwrap()
    );
    assert_eq!(
        after,
        fold_execution_tree(TREE, &log.records[..=submit_index + 1])
            .unwrap()
            .unwrap()
    );
}

#[test]
fn test_事実の追記_rootのrepository所属の観測は最初からの読み直しを求める() {
    // Given: repository の所属が未観測の実行木
    let (log, root_meta) = completed_standalone_log("/gone");
    let (fold, _, ()) =
        TreeFold::from_records_observed(TREE, &log.records, &super::observe_nothing)
            .unwrap()
            .unwrap();
    let observed = |meta: NodeFactMeta, path: &str| NodeFactRecord {
        meta,
        seq: 99,
        timestamp_ms: 99_000,
        fact: NodeFact::RepositoryRootObserved(path.into()),
    };
    let mut child_meta = root_meta.clone();
    child_meta.parent_id = Some(root_meta.node_execution_id.clone());
    child_meta.node_execution_id = test_execution_id("child");

    // When / Then: root の観測だけが読み直しを求める
    assert!(fold.requires_restart(&observed(root_meta, "/repo")));
    assert!(!fold.requires_restart(&observed(child_meta, "/repo")));
}

#[test]
fn test_事実の追記_session_nodeごとのsession状態を同じ走査から導出する() {
    // Given
    let log = plan_sequence_log(false);

    // When
    let folded = folded_sessions(&log.records);

    // Then: 最初に attach された session を対象に、個別の導出と同じ状態になる
    for (node_execution_id, session_id) in [
        ("make-plan-exec", "session-plan"),
        ("review-exec", "session-review"),
    ] {
        let (id, session) = folded
            .session_of(&test_execution_id(node_execution_id))
            .unwrap();
        assert_eq!(id, session_id);
        assert_eq!(
            *session,
            derive_session_facts(
                &log.records,
                &test_execution_id(node_execution_id),
                session_id
            )
        );
        assert_eq!(session.lifecycle(), AgentSessionLifecycle::Archived);
    }
    assert!(folded.session_of(&test_execution_id("main-exec")).is_none());
}

#[test]
fn test_所属の矛盾した実行木は理由を保持して一度だけアーカイブできる() {
    // Given
    let (mut log, meta) = completed_standalone_log("/gone");
    for path in ["/first", "/second"] {
        log.push(meta.clone(), NodeFact::RepositoryRootObserved(path.into()));
    }
    let (fold, mut tree, ()) =
        TreeFold::from_records_observed(TREE, &log.records, &super::observe_nothing)
            .unwrap()
            .unwrap();
    // When / Then
    assert_eq!(
        tree.aggregate.unreadable_reason(),
        Some(&crate::domain::workflow::UnreadableReason::StateUnderivable)
    );
    assert!(fold.requires_restart(&log.records[0]));
    assert_eq!(
        tree.aggregate.read_model().status,
        ExecutionStatus::Unreadable
    );
    assert!(tree.aggregate.read_model().node_executions.is_empty());
    assert!(tree.aggregate.archive(10.0).is_some());
    assert!(tree.aggregate.archive(11.0).is_none());
}

#[test]
fn test_submit後のarchive中のstopは再生で完了を導かない() {
    // Given
    let mut log = FactLog::new();
    let root = meta("session", None, "main", NodeKindName::Session, 1);
    log.push(
        root.clone(),
        started_root(workflow_root(workflow_definition(
            vec![session_leaf("main")],
            "main",
        ))),
    );
    log.push(root.clone(), submit());
    log.push(
        root.clone(),
        NodeFact::ArchiveRequested(crate::domain::workflow::ArchiveRequestedFact {
            archived_at: 3.0,
        }),
    );
    // When
    log.push(root, stop());
    let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
    // Then
    assert_eq!(
        node_status(&tree, "session"),
        RuntimeNodeExecutionStatus::Running
    );
    assert_eq!(tree.aggregate.state(), &RuntimeExecutionState::Running);
    assert_eq!(tree.aggregate.node_executions().len(), 1);
}

#[test]
fn test_異常終了_アーカイブ前の起動は復元後も再起動せず新たな起動で対象に戻る() {
    // Given
    let mut log = FactLog::new();
    let root = meta("root", None, "main", NodeKindName::Session, 1);
    log.push(
        root.clone(),
        started_root(workflow_root(workflow_definition(
            vec![codex_session("main")],
            "main",
        ))),
    );
    let wait = |log: &FactLog| {
        fold_execution_tree(TREE, &log.records)
            .unwrap()
            .unwrap()
            .aggregate
            .abnormal_exit_restart_wait(&root.node_execution_id)
    };
    // When
    let unattached = wait(&log);
    log.push(root.clone(), attached("agent"));
    let started = wait(&log);
    log.push(
        root.clone(),
        NodeFact::ArchiveRequested(crate::domain::workflow::ArchiveRequestedFact {
            archived_at: 3.,
        }),
    );
    let archived = wait(&log);
    log.push(root.clone(), NodeFact::RestoreRequested);
    let restored = wait(&log);
    log.push(root.clone(), attached("agent"));
    let restarted = wait(&log);
    // Then
    assert_eq!(unattached, None);
    assert!(started.is_some());
    assert_eq!(archived, None);
    assert_eq!(restored, None);
    assert!(restarted.is_some());
}

#[test]
fn test_異常終了の復元_各attemptの再起動回数に応じて待機し四回で打ち切る() {
    use crate::domain::workflow::value_objects::AbnormalExitRestartCount;
    use std::time::Duration;

    // Given
    let mut log = FactLog::new();
    log.push(
        meta("root", None, "main", NodeKindName::Sequence, 1),
        started_root(workflow_root(workflow_definition(
            vec![
                sequence_node(
                    "main",
                    vec![crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "work".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Exit,
                        ),
                    }],
                ),
                codex_session("work"),
            ],
            "main",
        ))),
    );
    let mut previous = None;
    for (attempt, seconds) in [
        (1, Some(1)),
        (2, Some(2)),
        (3, Some(4)),
        (4, Some(8)),
        (5, None),
    ] {
        // Given
        if let Some(previous) = previous {
            log.push(previous, NodeFact::RetryRequested);
        }
        let node = meta(
            &format!("work-{attempt}"),
            Some("root"),
            "work",
            NodeKindName::Session,
            attempt,
        );
        log.push_child(
            node.clone(),
            ExecutionParentRef::sequence_child(test_execution_id("root")),
        );
        if attempt > 1 {
            let count = AbnormalExitRestartCount::new(attempt - 1).unwrap();
            log.push(node.clone(), NodeFact::AbnormalExitRestartCounted(count));
        }
        log.push(node.clone(), attached(&format!("agent-{attempt}")));
        log.push(node.clone(), exited(1));
        previous = Some(node.clone());

        // When
        let tree = fold_execution_tree(TREE, &log.records).unwrap().unwrap();
        let wait = tree
            .aggregate
            .abnormal_exit_restart_wait(&node.node_execution_id);

        // Then
        assert!(tree.aggregate.is_active());
        assert_eq!(
            node_status(&tree, node.node_execution_id.as_str()),
            RuntimeNodeExecutionStatus::Running
        );
        assert_eq!(wait, seconds.map(Duration::from_secs), "attempt {attempt}");
    }
}

#[test]
fn test_異常終了_sessionを引き継いだnodeもアーカイブ後は復元しても再起動しない() {
    use crate::domain::workflow::value_objects::ConversationInheritance;
    use crate::domain::workflow::{SessionInheritedFact, SessionLifetime, SessionSpec};

    // Given
    let work = NodeDefinition {
        kind: NodeKind::Session {
            spec: SessionSpec {
                provider: ProviderKind::Codex,
                ..Default::default()
            },
            artifact: None,
        },
        ..session_leaf("work")
    };
    let mut log = FactLog::new();
    let root = meta("root", None, "main", NodeKindName::Sequence, 1);
    log.push(
        root.clone(),
        started_root(workflow_root(workflow_definition(
            vec![
                sequence_node(
                    "main",
                    vec![crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "work".into(),
                        inputs: vec![],
                        lifetime: Some(SessionLifetime::Singleton),
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Exit,
                        ),
                    }],
                ),
                work,
            ],
            "main",
        ))),
    );
    let source = meta("work-1", Some("root"), "work", NodeKindName::Session, 1);
    let heir = meta("work-2", Some("root"), "work", NodeKindName::Session, 2);
    for (node, inheritance) in [
        (&source, ConversationInheritance::Fresh { worktree: None }),
        (
            &heir,
            ConversationInheritance::Successor {
                source: source.node_execution_id.clone(),
                worktree: None,
            },
        ),
    ] {
        log.push_child(
            node.clone(),
            ExecutionParentRef::sequence_child(test_execution_id("root")),
        );
        let NodeFact::Started(started) = &mut log.records.last_mut().unwrap().fact else {
            unreachable!();
        };
        started.inheritance = inheritance;
        if node == &source {
            log.push(source.clone(), attached("agent"));
            log.push(source.clone(), NodeFact::RetryRequested);
        }
    }
    log.push(
        heir.clone(),
        NodeFact::SessionInherited(SessionInheritedFact {
            session_id: "agent".to_string(),
            source: source.node_execution_id.clone(),
        }),
    );
    log.push(heir.clone(), exited(1));
    let wait = |log: &FactLog| {
        fold_execution_tree(TREE, &log.records)
            .unwrap()
            .unwrap()
            .aggregate
            .abnormal_exit_restart_wait(&heir.node_execution_id)
    };

    // When
    let waiting = wait(&log);
    log.push(
        root.clone(),
        NodeFact::ArchiveRequested(crate::domain::workflow::ArchiveRequestedFact {
            archived_at: 3.,
        }),
    );
    log.push(root, NodeFact::RestoreRequested);
    let restored = wait(&log);

    // Then
    assert!(waiting.is_some());
    assert_eq!(restored, None);
}
