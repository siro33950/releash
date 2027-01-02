use super::test_helpers::execution_from_definition as execution;
use super::test_helpers::*;
use super::*;
use crate::domain::workflow::entities::workflow_execution::test_helpers::definition_fixture as fixture;
use crate::domain::workflow::services::test_helpers::replay_fanout_progress;
use crate::domain::workflow::{NodeDefinition, NodeKind, WorkflowDefinitionContent, WorkflowError};
use crate::test_support::agent_session::conversation_after_stop;

use crate::domain::workflow::services::test_helpers::execution_id as test_execution_id;

fn restored_tree(state: RuntimeExecutionState) -> ExecutionTree {
    let mut tree = execution(fixture::workflow(
        "workflow",
        vec![fixture::codex_session("main")],
    ));
    match state {
        RuntimeExecutionState::Running => {}
        RuntimeExecutionState::Completed => {
            tree.replay_terminal_fact(&NodeFact::ExecutionCompleted, 1.0)
        }
        RuntimeExecutionState::Unreadable(reason) => {
            let root = crate::domain::workflow::TreeRootFact {
                repository_root: None,
                worktree_path: "/repo".into(),
                workspace_identity: "/repo".into(),
                workflow_name: "workflow".into(),
                request: String::new(),
                definition: None,
                launched_as: ExecutionTreeLaunch::Workflow,
            };
            return ExecutionTree::restore_unreadable("execution", &root, 1.0, reason);
        }
    }
    tree
}

#[test]
fn test_成果の提出_対象の実行がなければ消失した実行のidを返す() {
    // Given
    let mut tree = restored_tree(RuntimeExecutionState::Running);
    // When
    let result = tree.apply_submitted_output(
        "main".into(),
        &test_execution_id("missing"),
        1,
        None,
        "result".into(),
        WorkflowValue::String("output".into()),
        None,
        10.0,
    );
    // Then
    assert_eq!(
        result.unwrap_err(),
        WorkflowError::invalid_state("node execution 'missing' disappeared during Submit")
    );
}

#[test]

fn test_workflow状態復元_三状態をそのまま復元する() {
    for state in [
        RuntimeExecutionState::Running,
        RuntimeExecutionState::Completed,
        RuntimeExecutionState::Unreadable(
            crate::domain::workflow::UnreadableReason::StateUnderivable,
        ),
    ] {
        // Given
        let execution = restored_tree(state.clone());

        // Then
        assert_eq!(execution.state(), &state);
    }
}

fn tree_with_session_root() -> ExecutionTree {
    let mut tree = execution(fixture::workflow(
        "session",
        vec![fixture::codex_session("main")],
    ));
    tree.begin_node_attempt(
        tree.workflow_definition()
            .unwrap()
            .ids_by_display_name("main")
            .pop()
            .unwrap(),
        "main".into(),
        NodeKindName::Session,
        1,
        None,
        NodeExecutionId::new("root".into()).unwrap(),
        Default::default(),
        Some(Default::default()),
        1.0,
    )
    .unwrap();
    tree
}

#[test]

fn test_単独session_node完了事実はworkflowの木で拒否される() {
    // Given
    let mut tree = tree_with_session_root();
    let root_before = tree
        .node_execution(&test_execution_id("root"))
        .unwrap()
        .clone();

    // When
    assert_eq!(
        tree.complete_standalone_session_node(&test_execution_id("root"), 2.0),
        TransitionOutcome::NotApplicable
    );
    // Then
    assert_eq!(
        tree.node_execution(&test_execution_id("root")).unwrap(),
        &root_before
    );
}

#[test]

fn test_単独session_node完了事実は子nodeで拒否される() {
    // Given
    let mut tree = execution(fixture::workflow(
        "session",
        vec![
            fixture::codex_session("main"),
            fixture::codex_session("child"),
        ],
    ));
    tree.begin_node_attempt(
        tree.workflow_definition()
            .unwrap()
            .ids_by_display_name("main")
            .pop()
            .unwrap(),
        "main".into(),
        NodeKindName::Session,
        1,
        None,
        NodeExecutionId::new("root".into()).unwrap(),
        Default::default(),
        Some(Default::default()),
        1.0,
    )
    .unwrap();
    tree.begin_node_attempt(
        tree.workflow_definition()
            .unwrap()
            .ids_by_display_name("child")
            .pop()
            .unwrap(),
        "child".into(),
        NodeKindName::Session,
        1,
        Some(ExecutionParentRef::sequence_child(test_execution_id(
            "root",
        ))),
        NodeExecutionId::new("child".into()).unwrap(),
        Default::default(),
        Some(Default::default()),
        1.0,
    )
    .unwrap();
    tree.runtime.launched_as = ExecutionTreeLaunch::Session;
    let child_before = tree
        .node_execution(&test_execution_id("child"))
        .unwrap()
        .clone();
    // When
    assert_eq!(
        tree.complete_standalone_session_node(&test_execution_id("child"), 2.0),
        TransitionOutcome::NotApplicable
    );
    // Then
    assert_eq!(
        tree.node_execution(&test_execution_id("child")).unwrap(),
        &child_before
    );
}

#[test]

fn test_単独session_node完了事実は存在しないnodeで拒否される() {
    // Given
    let mut tree = tree_with_session_root();
    tree.runtime.launched_as = ExecutionTreeLaunch::Session;
    let nodes_before = tree.node_executions().to_vec();
    // When
    assert_eq!(
        tree.complete_standalone_session_node(&test_execution_id("missing"), 2.0),
        TransitionOutcome::NotApplicable
    );
    // Then
    assert_eq!(tree.node_executions(), nodes_before);
}

#[test]

fn test_単独session_node完了事実はrootを一度だけ完了する() {
    // Given
    let mut tree = tree_with_session_root();
    tree.runtime.launched_as = ExecutionTreeLaunch::Session;
    // When
    let outcome = tree.complete_standalone_session_node(&test_execution_id("root"), 2.0);
    // Then
    assert_eq!(outcome, TransitionOutcome::Applied);
    assert_eq!(
        tree.node_execution(&test_execution_id("root"))
            .unwrap()
            .status,
        RuntimeNodeExecutionStatus::Completed
    );
    assert_eq!(
        tree.node_execution(&test_execution_id("root"))
            .unwrap()
            .completed_at,
        Some(2.0)
    );

    // When
    let repeated = tree.complete_standalone_session_node(&test_execution_id("root"), 3.0);
    // Then
    assert_eq!(repeated, TransitionOutcome::AlreadyApplied);
    assert_eq!(
        tree.node_execution(&test_execution_id("root"))
            .unwrap()
            .status,
        RuntimeNodeExecutionStatus::Completed
    );
    assert_eq!(
        tree.node_execution(&test_execution_id("root"))
            .unwrap()
            .completed_at,
        Some(2.0)
    );
}

#[test]
fn test_provider停止_完了または置換済みのsessionでは停止だけを受理しnodeを変えない() {
    // Given
    let root = test_execution_id("root");
    let mut completed = tree_with_session_root();
    completed.runtime.launched_as = ExecutionTreeLaunch::Session;
    completed
        .attach_node_session(&root, "agent".into(), 2.0)
        .unwrap();
    assert_eq!(
        completed.complete_standalone_session_node(&root, 3.0),
        TransitionOutcome::Applied
    );

    let mut replaced = tree_with_session_root();
    replaced
        .attach_node_session(&root, "agent".into(), 2.0)
        .unwrap();
    replaced.supersede_node_execution(&root, &test_execution_id("successor"), 3.0);

    for mut tree in [completed, replaced] {
        let node_before = tree.node_execution(&root).unwrap().clone();

        // When
        let outcome = tree.record_provider_stop(
            &root,
            conversation_after_stop("agent"),
            &mut id_source(),
            &mut new_definition_id,
            4.0,
        );

        // Then
        assert_eq!(
            outcome.map(|accepted| accepted.node_signal),
            Ok(TransitionOutcome::NotApplicable)
        );
        assert_eq!(tree.node_execution(&root).unwrap(), &node_before);
    }
}

fn root_execution(tree: &ExecutionTree) -> &RuntimeNodeExecution {
    tree.node_executions()
        .iter()
        .find(|node| node.parent.is_none())
        .expect("expected a root node")
}

pub(crate) fn finish_leaf(
    execution: &mut ExecutionTree,
    leaf: &LeafStart,
    artifact: Option<WorkflowValue>,
    new_id: &mut dyn FnMut() -> NodeExecutionId,
) -> AppliedAdvance {
    assert_eq!(
        execution.record_pending_result(
            &leaf.node_execution_id,
            Some("leaf result".to_string()),
            artifact,
            Some("leaf-contract".to_string()),
            Some(TokenUsage::default()),
            2.0,
        ),
        TransitionOutcome::Applied
    );
    if leaf.kind == LeafKind::Session {
        for signal in [NodeCompletionSignal::Submit, NodeCompletionSignal::Stop] {
            assert_eq!(
                execution.record_node_completion_signal(&leaf.node_execution_id, signal, 3.0),
                TransitionOutcome::Applied
            );
        }
        let applied = execution
            .apply_node_completion_handshake(
                &leaf.node_execution_id,
                new_id,
                &mut new_definition_id,
                3.0,
            )
            .unwrap();
        return AppliedAdvance {
            decision: applied.advance.expect("session must advance"),
            facts: applied.facts,
        };
    }
    execution
        .complete_test_leaf(&leaf.node_execution_id, new_id, 3.0)
        .unwrap()
}

pub(crate) fn next_leaf(decision: ExecutionAdvanceDecision) -> LeafStart {
    let ExecutionAdvanceDecision::StartNodes(mut leaves) = decision else {
        panic!("expected a leaf start, got {decision:?}");
    };
    assert_eq!(leaves.len(), 1);
    match leaves.remove(0) {
        NodeStart::Leaf(leaf) => leaf,
        _ => panic!("expected leaf start"),
    }
}

#[test]

fn test_node起動_起動済みのleafと終了したleafは再起動しない() {
    for kind in [codex_session(), test_command("true")] {
        let mut execution = execution(test_workflow("launch", vec![named_node("main", kind)]));
        let leaf = next_leaf(
            execution
                .start_root(&mut id_source(), &mut definition_id_source(), 1.0)
                .unwrap()
                .decision,
        );
        assert!(execution.can_start_node_process(&leaf.node_execution_id));
        assert!(execution.can_prepare_node_worktree(&leaf.node_execution_id));

        // When
        match leaf.kind {
            LeafKind::Session => {
                execution
                    .attach_node_session(&leaf.node_execution_id, "agent".into(), 2.0)
                    .unwrap();
            }
            LeafKind::Command => {
                execution
                    .record_node_display_command(
                        &leaf.node_execution_id,
                        "true".into(),
                        None,
                        None,
                        2.0,
                    )
                    .unwrap();
            }
        }

        // Then
        assert!(!execution.can_start_node_process(&leaf.node_execution_id));
        assert!(!execution.can_prepare_node_worktree(&leaf.node_execution_id));
        let mut node = execution
            .node_execution(&leaf.node_execution_id)
            .unwrap()
            .clone();
        node.display_command = None;
        for status in [
            RuntimeNodeExecutionStatus::WaitingApproval,
            RuntimeNodeExecutionStatus::Completed,
        ] {
            node.status = status;
            assert!(!node.can_start_process());
        }
        node.status = RuntimeNodeExecutionStatus::Running;
        node.supersede(&test_execution_id("new"), 12.0);
        assert!(!node.can_start_process());
        node.status = RuntimeNodeExecutionStatus::Running;
        node.superseded_by = None;
        for kind in [NodeKindName::Sequence, NodeKindName::Fanout] {
            node.kind = kind;
            assert!(!node.can_start_process());
        }
    }
}

#[test]

fn test_sequenceの成果_通って成果を産出した子だけをmapに統合する() {
    // Given
    let mut execution = execution({
        use crate::domain::workflow::*;
        fixture::workflow(
            "merged-artifact",
            vec![
                fixture::sequence(
                    "main",
                    vec![
                        crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "part".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Node("report".into()),
                            ),
                        },
                        crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "report".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Exit,
                            ),
                        },
                    ],
                ),
                NodeDefinition {
                    name: "part".into(),
                    kind: NodeKind::Sequence(SequenceSpec {
                        children: vec![
                            SequenceChild {
                                approval: false,
                                isolated: false,
                                next: crate::domain::workflow::Next::To(
                                    crate::domain::workflow::Target::Node("z".into()),
                                ),
                                lifetime: None,
                                loop_guard: None,
                                ..crate::domain::workflow::SequenceChild {
                                    approval: false,
                                    isolated: false,
                                    name: "a".into(),
                                    inputs: vec![],
                                    lifetime: None,
                                    loop_guard: None,
                                    next: crate::domain::workflow::Next::To(
                                        crate::domain::workflow::Target::Exit,
                                    ),
                                }
                            },
                            SequenceChild {
                                approval: false,
                                isolated: false,
                                next: Next::Check {
                                    check: ValueRef::new("z.visit_skipped"),
                                    pass: Target::Node("skipped".into()),
                                    fail: Target::Node("silent".into()),
                                },
                                ..crate::domain::workflow::SequenceChild {
                                    approval: false,
                                    isolated: false,
                                    name: "z".into(),
                                    inputs: vec![],
                                    lifetime: None,
                                    loop_guard: None,
                                    next: crate::domain::workflow::Next::To(
                                        crate::domain::workflow::Target::Exit,
                                    ),
                                }
                            },
                            crate::domain::workflow::SequenceChild {
                                approval: false,
                                isolated: false,
                                name: "skipped".into(),
                                inputs: vec![],
                                lifetime: None,
                                loop_guard: None,
                                next: crate::domain::workflow::Next::To(
                                    crate::domain::workflow::Target::Node("silent".into()),
                                ),
                            },
                            crate::domain::workflow::SequenceChild {
                                approval: false,
                                isolated: false,
                                name: "silent".into(),
                                inputs: vec![],
                                lifetime: None,
                                loop_guard: None,
                                next: crate::domain::workflow::Next::To(
                                    crate::domain::workflow::Target::Exit,
                                ),
                            },
                        ],
                    }),
                    ..Default::default()
                },
                fixture::codex_session("z"),
                fixture::codex_session("a"),
                fixture::codex_session("skipped"),
                fixture::codex_session("silent"),
                fixture::codex_session("report"),
            ],
        )
    });
    let mut new_id = id_source();
    let leaf = next_leaf(
        execution
            .start_root(&mut new_id, &mut definition_id_source(), 1.0)
            .unwrap()
            .decision,
    );

    // When
    assert_eq!(leaf.node_name, "a");
    let leaf = next_leaf(
        finish_leaf(
            &mut execution,
            &leaf,
            Some(WorkflowValue::Object(
                [("value".into(), WorkflowValue::Integer(42_i64.into()))].into(),
            )),
            &mut new_id,
        )
        .decision,
    );
    assert_eq!(leaf.node_name, "z");
    let leaf = next_leaf(
        finish_leaf(
            &mut execution,
            &leaf,
            Some(WorkflowValue::Object(
                [("visit_skipped".into(), WorkflowValue::Boolean(false))].into(),
            )),
            &mut new_id,
        )
        .decision,
    );
    assert_eq!(leaf.node_name, "silent");
    let completed = finish_leaf(&mut execution, &leaf, None, &mut new_id);

    // Then
    assert_eq!(next_leaf(completed.decision).node_name, "report");
    let part = execution
        .node_executions()
        .iter()
        .find(|node| node.node_name == "part")
        .unwrap();
    let expected = WorkflowValue::Object(
        [
            (
                "z".into(),
                WorkflowValue::Object(
                    [("visit_skipped".into(), WorkflowValue::Boolean(false))].into(),
                ),
            ),
            (
                "a".into(),
                WorkflowValue::Object(
                    [("value".into(), WorkflowValue::Integer(42_i64.into()))].into(),
                ),
            ),
        ]
        .into(),
    );
    assert_eq!(part.artifact, Some(expected.clone()));
    assert_eq!(
        part.artifact
            .as_ref()
            .unwrap()
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect::<std::collections::BTreeSet<_>>(),
        std::collections::BTreeSet::from(["z", "a"])
    );
    assert_eq!(part.result_summary, None);
    assert_eq!(part.token_usage, None);
    assert_eq!(part.status, RuntimeNodeExecutionStatus::Completed);
    let artifact = execution.flattened_artifacts().remove("part").unwrap();
    assert_eq!(artifact.contract, None);
    assert_eq!(artifact.result, None);
    assert_eq!(artifact.token_usage, None);
    assert_eq!(artifact.artifact, Some(expected));
}

#[test]

fn test_sequenceの成果_成果を持たない子だけなら空mapで完了する() {
    // Given
    let mut execution = execution({
        fixture::workflow(
            "empty-artifact",
            vec![
                fixture::sequence(
                    "main",
                    vec![crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "silent".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Exit,
                        ),
                    }],
                ),
                fixture::codex_session("silent"),
            ],
        )
    });
    let mut new_id = id_source();
    let leaf = next_leaf(
        execution
            .start_root(&mut new_id, &mut definition_id_source(), 1.0)
            .unwrap()
            .decision,
    );

    // When
    let completed = finish_leaf(&mut execution, &leaf, None, &mut new_id);

    // Then
    assert_eq!(*execution.state(), RuntimeExecutionState::Completed);
    assert_eq!(
        root_execution(&execution).artifact,
        Some(WorkflowValue::empty_object())
    );
    assert!(!completed.facts.iter().any(|event| matches!(
        event,
        PendingNodeFact {
            fact: NodeFact::RuntimeFailureObserved(_),
            ..
        }
    )));
}

#[test]

fn test_sequenceの成果_後方辺で再訪した子は最後の成果だけを残す() {
    // Given
    let mut execution = execution({
        use crate::domain::workflow::*;
        fixture::workflow(
            "loop-artifact",
            vec![
                fixture::sequence(
                    "main",
                    vec![
                        SequenceChild {
                            approval: false,
                            isolated: false,
                            loop_guard: Some(crate::domain::workflow::LoopGuard {
                                max_iterations: 2.try_into().unwrap(),
                                on_exhausted: crate::domain::workflow::Target::Node(
                                    "silent".into(),
                                ),
                            }),
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Node("repeat".into()),
                            ),
                            ..crate::domain::workflow::SequenceChild {
                                approval: false,
                                isolated: false,
                                name: "repeat".into(),
                                inputs: vec![],
                                lifetime: None,
                                loop_guard: None,
                                next: crate::domain::workflow::Next::To(
                                    crate::domain::workflow::Target::Exit,
                                ),
                            }
                        },
                        crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "silent".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Exit,
                            ),
                        },
                    ],
                ),
                fixture::codex_session("repeat"),
                fixture::codex_session("silent"),
            ],
        )
    });
    let mut new_id = id_source();
    let leaf = next_leaf(
        execution
            .start_root(&mut new_id, &mut definition_id_source(), 1.0)
            .unwrap()
            .decision,
    );

    // When
    let leaf = next_leaf(
        finish_leaf(
            &mut execution,
            &leaf,
            Some(WorkflowValue::Object(
                [("attempt".into(), WorkflowValue::Integer(1_i64.into()))].into(),
            )),
            &mut new_id,
        )
        .decision,
    );
    assert_eq!(leaf.node_name, "repeat");
    let leaf = next_leaf(
        finish_leaf(
            &mut execution,
            &leaf,
            Some(WorkflowValue::Object(
                [("attempt".into(), WorkflowValue::Integer(2_i64.into()))].into(),
            )),
            &mut new_id,
        )
        .decision,
    );
    assert_eq!(leaf.node_name, "silent");
    finish_leaf(&mut execution, &leaf, None, &mut new_id);

    // Then
    assert_eq!(*execution.state(), RuntimeExecutionState::Completed);
    assert_eq!(
        root_execution(&execution).artifact,
        Some(WorkflowValue::Object(
            [(
                "repeat".into(),
                WorkflowValue::Object(
                    [("attempt".into(), WorkflowValue::Integer(2_i64.into()))].into()
                )
            )]
            .into()
        ))
    );
}

fn test_workflow(name: &str, nodes: Vec<NodeDefinition>) -> WorkflowDefinitionContent {
    WorkflowDefinitionContent {
        name: name.into(),
        description: "test".into(),
        nodes,
        ..Default::default()
    }
}
fn named_node(name: &str, kind: NodeKind) -> NodeDefinition {
    NodeDefinition {
        name: name.into(),
        kind,
        ..Default::default()
    }
}
fn codex_session() -> NodeKind {
    NodeKind::Session {
        spec: crate::domain::workflow::SessionSpec {
            provider: crate::domain::provider_lifecycle::ProviderKind::Codex,
            ..Default::default()
        },
        artifact: None,
    }
}
fn test_command(command: &str) -> NodeKind {
    NodeKind::Command {
        spec: crate::domain::workflow::CommandSpec {
            run: command.into(),
            env: Default::default(),
        },
        artifact: None,
    }
}
fn fanout_execution(children: &[&str], items: Option<&[&str]>) -> ExecutionTree {
    use crate::domain::workflow::*;
    let source = test_workflow(
        "fanout-map",
        vec![
            named_node(
                "main",
                NodeKind::Fanout(FanoutSpec {
                    children: children
                        .iter()
                        .map(|name| FanoutChild {
                            each: items.map(|_| ValueRef::new("list")),
                            ..FanoutChild::reference(*name)
                        })
                        .collect(),
                }),
            ),
            named_node("a", test_command("echo a")),
            named_node("b", test_command("echo b")),
        ],
    );
    execution(if items.is_some() {
        fixture::seeded(source)
    } else {
        source
    })
}

pub(crate) fn start_fanout(
    execution: &mut ExecutionTree,
    new_id: &mut dyn FnMut() -> NodeExecutionId,
) -> Vec<LeafStart> {
    let ExecutionAdvanceDecision::StartNodes(leaves) = execution
        .start_root(new_id, &mut new_definition_id, 1.0)
        .unwrap()
        .decision
    else {
        panic!("expected fanout leaves");
    };
    leaves
        .into_iter()
        .map(|start| match start {
            NodeStart::Leaf(leaf) => leaf,
            _ => panic!("expected leaf start"),
        })
        .collect()
}

#[test]

fn test_fanoutの成果_eachの子だけ添字でまとめ空の配列でも子のキーを残す() {
    // Given
    let slot =
        |i: u64| WorkflowValue::Object([("slot".into(), WorkflowValue::Integer(i.into()))].into());
    let indexed =
        |a, b| WorkflowValue::Object([("0".into(), slot(a)), ("1".into(), slot(b))].into());
    for (children, items, expected) in [
        (
            &["a", "b"][..],
            None,
            WorkflowValue::Object([("a".into(), slot(0)), ("b".into(), slot(1))].into()),
        ),
        (
            &["a"][..],
            Some(&["x", "y"][..]),
            WorkflowValue::Object([("a".into(), indexed(0, 1))].into()),
        ),
        (
            &["a", "b"][..],
            Some(&["x", "y"][..]),
            WorkflowValue::Object(
                [("a".into(), indexed(0, 2)), ("b".into(), indexed(1, 3))].into(),
            ),
        ),
        (
            &["a"][..],
            Some(&[][..]),
            WorkflowValue::Object([("a".into(), WorkflowValue::empty_object())].into()),
        ),
    ] {
        let mut execution = fanout_execution(children, items);
        let mut new_id = id_source();
        let started = match items {
            Some(values) => execution.start_seeded(values.len(), &mut new_id),
            None => execution
                .start_root(&mut new_id, &mut definition_id_source(), 1.0)
                .unwrap(),
        };
        let mut events = started.facts;

        // When
        if let ExecutionAdvanceDecision::StartNodes(leaves) = started.decision {
            let names: Vec<String> = match items {
                Some(values) => (0..values.len())
                    .flat_map(|i| children.iter().map(move |name| format!("{name}#{i}")))
                    .collect(),
                None => children.iter().map(|name| name.to_string()).collect(),
            };
            assert_eq!(leaves.len(), names.len());
            for (index, name) in names.iter().enumerate().rev() {
                let leaf = leaves
                    .iter()
                    .find(|leaf| leaf.node_name() == name)
                    .unwrap_or_else(|| panic!("missing fanout child {name}"));
                execution.record_pending_result(
                    leaf.node_execution_id(),
                    None,
                    Some(WorkflowValue::Object(
                        [("slot".into(), WorkflowValue::Integer((index as u64).into()))].into(),
                    )),
                    None,
                    Some(TokenUsage {
                        input_tokens: 2,
                        output_tokens: 3,
                    }),
                    2.0,
                );
                events.extend(
                    execution
                        .complete_test_leaf(leaf.node_execution_id(), &mut new_id, 3.0)
                        .unwrap()
                        .facts,
                );
            }
        }

        // Then
        let slot_count = (children.len() * items.map_or(1, |v| v.len())) as u64;
        assert_eq!(*execution.state(), RuntimeExecutionState::Completed);
        let root = execution
            .node_executions()
            .iter()
            .find(|n| n.node_name == if items.is_some() { "dispatch" } else { "main" })
            .unwrap();
        assert_eq!(root.artifact, Some(expected));
        assert_eq!(root.result_summary.as_deref(), Some("complete"));
        assert_eq!(
            root.token_usage,
            Some(TokenUsage {
                input_tokens: slot_count * 2,
                output_tokens: slot_count * 3
            })
        );
        assert!(events
            .iter()
            .any(|record| matches!(record.fact, NodeFact::ExecutionCompleted)));
    }
}

#[test]

fn test_fanoutの成果_artifact未宣言の完了slotをnullで残す() {
    // Given
    let mut execution = execution({
        fixture::workflow(
            "null-slots",
            vec![
                fixture::fanout(
                    "main",
                    vec![
                        crate::domain::workflow::FanoutChild::reference("silent"),
                        crate::domain::workflow::FanoutChild::reference("failed"),
                    ],
                ),
                fixture::codex_session("silent"),
                fixture::command("failed", "exit 1"),
            ],
        )
    });
    let mut new_id = id_source();
    let leaves = start_fanout(&mut execution, &mut new_id);
    let silent = leaves
        .iter()
        .find(|leaf| leaf.node_name() == "silent")
        .unwrap();
    let failed = leaves
        .iter()
        .find(|leaf| leaf.node_name() == "failed")
        .unwrap();

    // When
    finish_leaf(&mut execution, silent, None, &mut new_id);
    finish_leaf(
        &mut execution,
        failed,
        Some(WorkflowValue::Object(
            [("ok".into(), WorkflowValue::Boolean(false))].into(),
        )),
        &mut new_id,
    );

    // Then
    assert_eq!(
        root_execution(&execution).artifact,
        Some(WorkflowValue::Object(
            [
                ("silent".into(), WorkflowValue::Null),
                (
                    "failed".into(),
                    WorkflowValue::Object([("ok".into(), WorkflowValue::Boolean(false))].into())
                )
            ]
            .into()
        ))
    );
}

#[test]

fn test_fanoutの成果_replayのpush順が異なっても展開座標から同じキーを作る() {
    // Given
    let mut execution = fanout_execution(&["a", "b"][..], Some(&["x", "y"][..]));
    let mut ids = id_source();
    execution.start_seeded(2, &mut ids);
    let dispatch = execution_id_of(&execution, "dispatch");
    execution
        .runtime
        .node_executions
        .retain(|node| node.parent.as_ref().is_none_or(|p| p.parent_id != dispatch));
    for (index, name, item_index, child_index) in [
        (3, "b", 1, 1),
        (0, "a", 0, 0),
        (2, "a", 1, 0),
        (1, "b", 0, 1),
    ] {
        execution
            .replay_node_started(
                &test_execution_id(format!("slot-{index}")),
                &execution
                    .workflow_definition()
                    .unwrap()
                    .ids_by_display_name(name)[0],
                name,
                NodeKindName::Command,
                1,
                Some(ExecutionParentRef::fanout_child(
                    dispatch.clone(),
                    Some(item_index),
                    child_index,
                )),
                Default::default(),
                None,
                2.0,
            )
            .unwrap();
    }
    let mut new_id = id_source();

    // When
    for index in [0, 1, 2, 3] {
        let leaf = execution
            .leaf_start_for(&test_execution_id(format!("slot-{index}")))
            .unwrap();
        finish_leaf(
            &mut execution,
            &leaf,
            Some(WorkflowValue::Object(
                [("slot".into(), WorkflowValue::Integer((index as u64).into()))].into(),
            )),
            &mut new_id,
        );
    }

    // Then
    assert_eq!(
        execution
            .node_execution(&dispatch.clone())
            .unwrap()
            .artifact,
        Some(WorkflowValue::Object(
            [("a", 0u64), ("b", 1)]
                .into_iter()
                .map(|(name, start)| (
                    name.into(),
                    WorkflowValue::Object(
                        [0u64, 1]
                            .into_iter()
                            .map(|i| (
                                i.to_string(),
                                WorkflowValue::Object(
                                    [(
                                        "slot".into(),
                                        WorkflowValue::Integer((start + 2 * i).into())
                                    )]
                                    .into()
                                )
                            ))
                            .collect()
                    )
                ))
                .collect()
        ))
    );
}

#[test]

fn test_fanoutの成果_解決不能な展開座標は集約エラーになる() {
    // Given
    let mut execution = fanout_execution(&["a"][..], None);
    let mut new_id = id_source();
    let leaves = start_fanout(&mut execution, &mut new_id);
    let parent = execution
        .runtime
        .node_executions
        .iter_mut()
        .find(|node| node.id == leaves[0].node_execution_id)
        .unwrap()
        .parent
        .as_mut()
        .unwrap();
    *parent = crate::domain::workflow::ExecutionParentRef::fanout_child(
        parent.parent_id.clone(),
        parent.fanout_slot().unwrap().item_index,
        1,
    );
    let scope_id = parent.parent_id.clone();

    // When
    let result = execution.complete_scope(&scope_id, false, &mut AdvanceEffects::Derive, 2.0);

    // Then
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("invalid fanout slot"));
}

#[test]

fn test_承認対象検証_承認要求未宣言ならapprovalの不足を示す() {
    // Given
    let mut execution = execution(fixture::workflow(
        "missing-approval-requirement",
        vec![fixture::codex_session("main")],
    ));
    let mut new_id = id_source();
    let leaf = next_leaf(
        execution
            .start_root(&mut new_id, &mut definition_id_source(), 1.0)
            .unwrap()
            .decision,
    );
    assert_eq!(
        execution.mark_node_waiting_approval(&leaf.node_execution_id, 2.0),
        TransitionOutcome::Applied
    );

    // When
    let error = execution
        .resolve_approval_attempt_target("main", Some(&leaf.node_execution_id))
        .unwrap_err();

    // Then
    assert_eq!(
        error,
        crate::domain::workflow::WorkflowError::UnauthorizedApprovalTarget(
            "child does not declare approval: true".to_string()
        )
    );
}

#[test]

fn test_completion要求_全node種別で本来の完了条件後に承認を待ち省略時は自動完了する() {
    // Given
    use crate::domain::workflow::*;
    for kind in [
        NodeKind::Session {
            spec: SessionSpec::default(),
            artifact: None,
        },
        test_command("true"),
        NodeKind::Fanout(FanoutSpec {
            children: vec![crate::domain::workflow::FanoutChild::reference("leaf")],
        }),
        NodeKind::Sequence(SequenceSpec {
            children: vec![crate::domain::workflow::SequenceChild {
                approval: false,
                isolated: false,
                name: "leaf".into(),
                inputs: vec![],
                lifetime: None,
                loop_guard: None,
                next: crate::domain::workflow::Next::To(crate::domain::workflow::Target::Exit),
            }],
        }),
    ] {
        for require_approval in [false, true] {
            let root = named_node("main", kind.clone());
            let mut nodes = vec![root];
            if kind.name().is_composite_kind() {
                nodes.push(named_node("leaf", test_command("true")));
            }
            let mut execution = execution(fixture::placed(
                test_workflow("completion", nodes),
                require_approval,
                false,
            ));
            let mut new_id = id_source();
            // When
            let leaf = next_leaf(
                execution
                    .start_root(&mut new_id, &mut definition_id_source(), 1.0)
                    .unwrap()
                    .decision,
            );
            if leaf.kind == LeafKind::Session {
                execution.record_node_completion_signal(
                    &leaf.node_execution_id,
                    NodeCompletionSignal::Submit,
                    2.0,
                );
                assert_eq!(
                    execution.decide_node_completion_handshake(&leaf.node_execution_id),
                    NodeCompletionHandshakeDecision::AwaitingSignal
                );
                assert_eq!(
                    execution
                        .node_execution(&leaf.node_execution_id)
                        .unwrap()
                        .status,
                    RuntimeNodeExecutionStatus::Running
                );
                execution.record_node_completion_signal(
                    &leaf.node_execution_id,
                    NodeCompletionSignal::Stop,
                    3.0,
                );
                let expected = if require_approval {
                    NodeCompletionHandshakeDecision::RequestApproval
                } else {
                    NodeCompletionHandshakeDecision::CompleteAuto
                };
                assert_eq!(
                    execution.decide_node_completion_handshake(&leaf.node_execution_id),
                    expected
                );
                let applied = execution
                    .apply_node_completion_handshake(
                        &leaf.node_execution_id,
                        &mut new_id,
                        &mut new_definition_id,
                        3.0,
                    )
                    .unwrap();
                assert_eq!(applied.advance.is_none(), require_approval);
                applied.facts
            } else if leaf.node_name == "main" {
                let disposition = workflow_transition::decide_completion_disposition(
                    execution
                        .node_execution(&leaf.node_execution_id)
                        .unwrap()
                        .placement,
                );
                if require_approval {
                    assert_eq!(
                        disposition,
                        workflow_transition::CompletionDisposition::RequestApproval
                    );
                    assert_eq!(
                        execution.record_pending_result(
                            &leaf.node_execution_id,
                            Some("process exited".into()),
                            Some(WorkflowValue::Object(
                                [("ok".into(), WorkflowValue::Boolean(true))].into()
                            )),
                            None,
                            None,
                            3.0
                        ),
                        TransitionOutcome::Applied
                    );
                    assert_eq!(
                        execution.mark_node_waiting_approval(&leaf.node_execution_id, 3.0),
                        TransitionOutcome::Applied
                    );
                    Vec::new()
                } else {
                    assert_eq!(
                        disposition,
                        workflow_transition::CompletionDisposition::Complete
                    );
                    finish_leaf(&mut execution, &leaf, None, &mut new_id).facts
                }
            } else {
                finish_leaf(&mut execution, &leaf, None, &mut new_id).facts
            };
            let root = execution
                .node_executions()
                .iter()
                .find(|node| node.node_name == "main")
                .unwrap();
            let root_id = root.id.clone();
            // Then
            if require_approval {
                assert_eq!(
                    root.status,
                    RuntimeNodeExecutionStatus::WaitingApproval,
                    "{kind:?}"
                );
                assert!(execution
                    .approval_target("main", Some(&root_id))
                    .unwrap()
                    .is_some());
                assert_ne!(*execution.state(), RuntimeExecutionState::Completed);
                execution
                    .apply_approval(&root_id, None, &mut new_id, &mut new_definition_id, 4.0)
                    .unwrap();
            } else {
                assert_ne!(root.status, RuntimeNodeExecutionStatus::WaitingApproval);
            }
            assert_eq!(
                *execution.state(),
                RuntimeExecutionState::Completed,
                "{kind:?}"
            );
            assert!(execution
                .node_executions()
                .iter()
                .all(|node| node.status == RuntimeNodeExecutionStatus::Completed));
        }
    }
}

#[test]

fn test_実行木archive遷移_状態を保ちarchiveとrestoreを冪等に受理する() {
    use crate::domain::workflow::{ArchiveRequestedFact, NodeFact};
    // Given
    for state in [
        RuntimeExecutionState::Running,
        RuntimeExecutionState::Completed,
    ] {
        let mut execution = restored_tree(state.clone());
        // When / Then
        assert_eq!(
            execution.archive(3.125),
            Some(NodeFact::ArchiveRequested(ArchiveRequestedFact {
                archived_at: 3.125
            }))
        );
        assert!(!execution.is_active());
        assert!(execution.archive(4.0).is_none());
        assert_eq!(
            execution.restore_archive(),
            Some(NodeFact::RestoreRequested)
        );
        assert!(execution.restore_archive().is_none());
        assert_eq!(execution.state(), &state);
        assert_eq!(
            execution.is_active(),
            state == RuntimeExecutionState::Running
        );
    }
}

#[test]
fn test_attempt置換_古い実行だけが進行対象から外れる() {
    // Given
    let (mut tree, leaf) = session_tree();
    let id = leaf.node_execution_id.as_str();
    assert_eq!(
        predecessors_by_successor(tree.node_executions()).get(&test_execution_id("next")),
        None
    );
    let node = tree
        .runtime
        .node_executions
        .iter_mut()
        .find(|node| node.id == id)
        .unwrap();
    node.artifact = Some(WorkflowValue::String("pending".into()));
    let name = node.node_name.clone();
    assert!(node.is_active());
    // When / Then
    assert_eq!(
        node.supersede(&test_execution_id("next"), 20.0),
        TransitionOutcome::Applied
    );
    assert!(!node.is_active());
    assert_eq!(node.status, RuntimeNodeExecutionStatus::Completed);
    assert_eq!(node.completed_at, Some(20.0));
    assert_eq!(
        node.superseded_by.as_ref().map(|id| id.as_str()),
        Some("next")
    );
    assert_eq!(
        node.supersede(&test_execution_id("other"), 21.0),
        TransitionOutcome::NotApplicable
    );
    assert!(!tree.flattened_artifacts().contains_key(&name));
}

#[test]

fn test_command反映判定_実行木とnodeとattemptが一致するrunningだけを受理する() {
    // Given
    let mut tree = execution(fixture::workflow(
        "wf",
        vec![fixture::command("main", "true")],
    ));
    let leaf = next_leaf(
        tree.start_root(&mut id_source(), &mut definition_id_source(), 1.0)
            .unwrap()
            .decision,
    );
    let id = &leaf.node_execution_id;
    // When / Then
    assert!(tree.validate_command_attempt(id, "main", 1).is_ok());
    assert!(tree
        .validate_command_attempt(&test_execution_id("missing"), "main", 1)
        .is_err());
    assert!(tree.validate_command_attempt(id, "other", 1).is_err());
    assert!(tree.validate_command_attempt(id, "main", 2).is_err());
    tree.mark_node_waiting_approval(id, 2.0);
    assert_eq!(
        tree.validate_command_attempt(id, "main", 1),
        Err("command NodeExecution is no longer running")
    );
    tree.complete();
    assert_eq!(
        tree.validate_command_attempt(id, "main", 1),
        Err("execution tree is terminal")
    );
}

fn disconnected_session_tree() -> (ExecutionTree, LeafStart) {
    let mut tree = execution(fixture::workflow(
        "wf",
        vec![fixture::session(
            "main",
            crate::domain::provider_lifecycle::ProviderKind::Claude,
        )],
    ));
    let leaf = next_leaf(
        tree.start_root(&mut id_source(), &mut definition_id_source(), 1.0)
            .unwrap()
            .decision,
    );
    (tree, leaf)
}

#[test]
fn test_session未接続_別の木のために用意されたsessionを拒み再開できない() {
    // Given
    let (mut tree, leaf) = disconnected_session_tree();
    let prepared = crate::domain::workflow::PreparedNodeSession::new(
        crate::domain::workflow::ExecutionTreeId::new("00000000-0000-4000-8000-000000000099")
            .unwrap(),
        leaf.node_execution_id.clone(),
        "session".into(),
    );
    // When / Then
    assert!(
        matches!(tree.attach_prepared_session(&prepared, 1.5), Err(crate::domain::workflow::WorkflowError::InvalidState(message)) if message == "AgentSession was prepared for another execution tree")
    );
    assert_eq!(
        tree.session_resume_action(
            &leaf.node_execution_id,
            crate::domain::workflow::NodeProcessPresence::ConfirmedAbsent,
            ConversationContinuity::observed(true, true)
        ),
        Err(SessionResumeRejection::SessionNotConnected)
    );
}

fn session_tree() -> (ExecutionTree, LeafStart) {
    let (mut tree, leaf) = disconnected_session_tree();
    assert!(tree
        .attach_node_session(&leaf.node_execution_id, "session-1".to_string(), 1.5)
        .unwrap()
        .is_some());
    (tree, leaf)
}

#[test]

fn test_session再開_実行木の可読性と接続から再開の担当を返す() {
    // Given
    let (mut tree, leaf) = session_tree();
    // When / Then
    assert_eq!(
        tree.session_resume_owner("session-1").unwrap(),
        SessionResumeOwner::ExecutionTree(leaf.node_execution_id)
    );
    assert!(matches!(
        tree.session_resume_owner("missing"),
        Err(crate::domain::workflow::WorkflowError::NotFound(_))
    ));
    tree.state = RuntimeExecutionState::Unreadable(
        crate::domain::workflow::UnreadableReason::StateUnderivable,
    );
    assert_eq!(
        tree.session_resume_owner("session-1").unwrap(),
        SessionResumeOwner::AgentSession
    );
}

#[test]
fn test_session再開_動いているnodeは会話が残れば再開し無ければ新しいattemptで起動し直す() {
    use crate::domain::workflow::NodeProcessPresence as P;
    // Given
    let (shared, shared_leaf) = session_tree();
    assert_eq!(
        shared.session_resume_action(
            &shared_leaf.node_execution_id,
            P::ConfirmedAbsent,
            ConversationContinuity::WorktreeMissing
        ),
        Err(SessionResumeRejection::Unrecoverable)
    );
    let node = fixture::codex_session("main");
    let mut tree = execution(fixture::placed(
        fixture::workflow("isolated", vec![node]),
        false,
        true,
    ));
    tree.runtime.repository_root = Some("/repo".into());
    tree.runtime.worktree_path = "/repo".into();
    let leaf = next_leaf(
        tree.start_root(&mut id_source(), &mut definition_id_source(), 1.0)
            .unwrap()
            .decision,
    );
    tree.attach_node_session(&leaf.node_execution_id, "session-1".into(), 1.5)
        .unwrap();
    let id = &leaf.node_execution_id;
    // When / Then
    assert_eq!(
        tree.session_resume_action(
            id,
            P::ConfirmedAbsent,
            ConversationContinuity::observed(true, true)
        ),
        Ok(SessionResumeAction::ResumeConversation {
            session_id: "session-1".to_string(),
        })
    );
    for (conversation, worktree) in [(false, true), (true, false), (false, false)] {
        assert_eq!(
            tree.session_resume_action(
                id,
                P::ConfirmedAbsent,
                ConversationContinuity::observed(conversation, worktree)
            ),
            Ok(SessionResumeAction::RestartAttempt)
        );
    }
}

#[test]

fn test_session再開_終わったnodeも会話が残れば再開し無ければ起動し直せず拒否する() {
    use crate::domain::workflow::NodeProcessPresence as P;
    // Given
    let (mut tree, leaf) = session_tree();
    let id = leaf.node_execution_id.clone();
    finish_leaf(&mut tree, &leaf, None, &mut id_source());
    assert_eq!(
        tree.node_execution(&id).unwrap().status,
        RuntimeNodeExecutionStatus::Completed
    );
    let (mut archived, archived_leaf) = session_tree();
    archived.archive(2.0);
    for (tree, id) in [
        (&tree, id.as_str()),
        (&archived, archived_leaf.node_execution_id.as_str()),
    ] {
        // When / Then
        assert_eq!(
            tree.session_resume_action(
                &test_execution_id(id),
                P::ConfirmedAbsent,
                ConversationContinuity::observed(true, true)
            ),
            Ok(SessionResumeAction::ResumeConversation {
                session_id: "session-1".to_string(),
            })
        );
        assert_eq!(
            tree.session_resume_action(
                &test_execution_id(id),
                P::ConfirmedAbsent,
                ConversationContinuity::observed(false, true)
            ),
            Err(SessionResumeRejection::Unrecoverable)
        );
    }
}

#[test]

fn test_session再開_プロセスが居るか不明なnodeとsession以外と存在しないnodeは拒否する() {
    use crate::domain::workflow::NodeProcessPresence as P;
    // Given
    let (tree, leaf) = session_tree();
    let mut command = execution(fixture::workflow(
        "wf",
        vec![fixture::command("main", "true")],
    ));
    let command_leaf = next_leaf(
        command
            .start_root(&mut id_source(), &mut definition_id_source(), 1.0)
            .unwrap()
            .decision,
    );
    // When / Then
    assert!(matches!(
        tree.admit_session_resume(&leaf.node_execution_id, "session-1"),
        Ok(())
    ));
    for (execution, id, expected) in [
        (
            &tree,
            leaf.node_execution_id.clone(),
            "Session attempt cannot be resumed",
        ),
        (
            &command,
            command_leaf.node_execution_id.clone(),
            "Session attempt cannot be resumed",
        ),
        (
            &tree,
            test_execution_id("missing"),
            "Session attempt no longer exists",
        ),
    ] {
        assert_eq!(
            execution.admit_session_resume(&id, "another-session"),
            Err(WorkflowError::invalid_state(expected))
        );
    }
    for presence in [P::Live, P::Unknown] {
        assert_eq!(
            tree.session_resume_action(
                &leaf.node_execution_id,
                presence,
                ConversationContinuity::observed(true, true)
            ),
            Ok(SessionResumeAction::ResumeConversation {
                session_id: "session-1".into(),
            })
        );
        assert_eq!(
            tree.session_resume_action(
                &leaf.node_execution_id,
                presence,
                ConversationContinuity::observed(false, true)
            ),
            Err(SessionResumeRejection::ProcessPresent)
        );
    }
    assert_eq!(
        command.session_resume_action(
            &command_leaf.node_execution_id,
            P::ConfirmedAbsent,
            ConversationContinuity::observed(true, true)
        ),
        Err(SessionResumeRejection::NotSession)
    );
    assert_eq!(
        tree.session_resume_action(
            &test_execution_id("missing"),
            P::ConfirmedAbsent,
            ConversationContinuity::observed(true, true)
        ),
        Err(SessionResumeRejection::NodeExecutionNotFound)
    );
}
pub(crate) mod tests {
    use super::*;

    fn aggregate(state: RuntimeExecutionState) -> ExecutionTree {
        restored_tree(state)
    }

    #[test]
    fn test_fanout実行時解決_多段の終端配列と固定の子を別々に展開する() {
        // Given
        use crate::domain::workflow::*;
        let child = |name: &str, each: Option<&str>| ResolvedFanoutChild {
            options: Default::default(),
            node: new_definition_id(),
            name: name.into(),
            inputs: vec![],
            each: each.map(|r| InputParameterRef::new(r).unwrap()),
        };
        let spec = ResolvedFanoutSpec {
            children: vec![
                child("fixed", None),
                child("review", Some("payload.groups.items")),
                child("empty", Some("empty")),
            ],
        };
        let list = WorkflowValue::List(vec![
            WorkflowValue::Boolean(false),
            WorkflowValue::Boolean(true),
        ]);
        let parameters = [
            (
                "payload".into(),
                WorkflowValue::Object(
                    [(
                        "groups".into(),
                        WorkflowValue::Object([("items".into(), list)].into()),
                    )]
                    .into(),
                ),
            ),
            ("empty".into(), WorkflowValue::List(vec![])),
        ];
        // When
        let expansion = FanoutExpansion::resolve(&spec, &parameters).unwrap();
        // Then
        assert_eq!(expansion.item_counts(), [None, Some(2), Some(0)]);
        assert_eq!(expansion.slot_count(), 3);
        assert_eq!(
            spec.item(expansion.slots()[2], &parameters),
            Some(&WorkflowValue::Boolean(true))
        );
        assert!(FanoutExpansion::resolve(&spec, &[]).is_err());
    }

    #[test]
    fn test_workflow状態遷移_実行中だけ完了へ遷移する() {
        // Given
        for (state, outcome) in [
            (RuntimeExecutionState::Running, TransitionOutcome::Applied),
            (
                RuntimeExecutionState::Completed,
                TransitionOutcome::AlreadyApplied,
            ),
            (
                RuntimeExecutionState::Unreadable(
                    crate::domain::workflow::UnreadableReason::StateUnderivable,
                ),
                TransitionOutcome::NotApplicable,
            ),
        ] {
            let mut tree = aggregate(state.clone());
            // When / Then
            assert_eq!(tree.is_active(), state == RuntimeExecutionState::Running);
            assert_eq!(tree.complete(), outcome);
            assert_eq!(
                tree.state(),
                if outcome == TransitionOutcome::NotApplicable {
                    &state
                } else {
                    &RuntimeExecutionState::Completed
                }
            );
        }
    }

    fn restored_execution(state: RuntimeExecutionState) -> ExecutionTree {
        let mut tree = restored_tree(state);
        tree.runtime.id = "execution-1".into();
        tree.runtime.workflow = Some(
            WorkflowDefinitionContent {
                name: "workflow".into(),
                entry: "implement".into(),
                nodes: vec![
                    NodeDefinition {
                        name: "implement".into(),
                        ..Default::default()
                    },
                    tree_command_node("command"),
                ],
                ..Default::default()
            }
            .load(&mut new_definition_id)
            .unwrap(),
        );
        tree
    }

    #[test]

    fn test_会話停止の対象_実行中から終端への最初の遷移だけを選ぶ() {
        // Given
        for active in [
            RuntimeNodeExecutionStatus::Running,
            RuntimeNodeExecutionStatus::WaitingApproval,
        ] {
            for replaced in [false, true] {
                let mut before = restored_execution(RuntimeExecutionState::Running);
                before
                    .begin_node_attempt(
                        before
                            .workflow_definition()
                            .unwrap()
                            .ids_by_display_name("implement")
                            .pop()
                            .unwrap(),
                        "implement".to_string(),
                        NodeKindName::Session,
                        1,
                        None,
                        NodeExecutionId::new("node-execution-1".to_string()).unwrap(),
                        Default::default(),
                        Some(Default::default()),
                        10.0,
                    )
                    .unwrap();
                before
                    .attach_node_session(
                        &test_execution_id("node-execution-1"),
                        "agent-session-1".to_string(),
                        11.0,
                    )
                    .unwrap();
                before.node_executions[0].status = active;
                let mut after = before.clone();
                if replaced {
                    after.node_executions[0].supersede(&test_execution_id("new"), 12.0);
                } else {
                    after.node_executions[0].status = RuntimeNodeExecutionStatus::Completed;
                }

                // When / Then
                assert_eq!(
                    after.newly_terminal_sessions_since(&before),
                    vec![NewlyTerminalSession {
                        node_execution_id: test_execution_id("node-execution-1"),
                        agent_session_id: "agent-session-1".to_string(),
                    }],
                    "{active:?}, replaced={replaced}"
                );
                after.id = "different-execution".into();
                assert!(after.newly_terminal_sessions_since(&before).is_empty());
            }
        }
    }

    #[test]

    fn newly_terminal_sessions_active維持と既終端と非sessionと参照なしを除外する() {
        // Given
        let mut before = restored_execution(RuntimeExecutionState::Running);
        for (id, kind, session_id, status) in [
            (
                "running",
                NodeKindName::Session,
                Some("running-session"),
                RuntimeNodeExecutionStatus::Running,
            ),
            (
                "waiting-approval",
                NodeKindName::Session,
                Some("waiting-approval-session"),
                RuntimeNodeExecutionStatus::WaitingApproval,
            ),
            (
                "terminal",
                NodeKindName::Session,
                Some("terminal-session"),
                RuntimeNodeExecutionStatus::Completed,
            ),
            (
                "command",
                NodeKindName::Command,
                Some("command-session"),
                RuntimeNodeExecutionStatus::Running,
            ),
            (
                "unattached",
                NodeKindName::Session,
                None,
                RuntimeNodeExecutionStatus::Running,
            ),
        ] {
            let name = if kind == NodeKindName::Command {
                "command"
            } else {
                "implement"
            };
            before
                .begin_node_attempt(
                    before
                        .workflow_definition()
                        .unwrap()
                        .ids_by_display_name(name)
                        .pop()
                        .unwrap(),
                    name.to_string(),
                    kind,
                    1,
                    None,
                    NodeExecutionId::new(id.to_string()).unwrap(),
                    Default::default(),
                    Some(Default::default()),
                    10.0,
                )
                .unwrap();
            if let Some(session_id) = session_id {
                before
                    .attach_node_session(&test_execution_id(id), session_id.to_string(), 11.0)
                    .unwrap();
            }
            before
                .node_executions
                .iter_mut()
                .find(|node| node.id == id)
                .unwrap()
                .status = status;
        }
        let mut after = before.clone();
        for id in ["terminal", "command", "unattached"] {
            after
                .node_executions
                .iter_mut()
                .find(|node| node.id == id)
                .unwrap()
                .status = RuntimeNodeExecutionStatus::Completed;
        }

        // When / Then
        assert!(after.newly_terminal_sessions_since(&before).is_empty());
        after.id = "different-execution".to_string();
        assert!(after.newly_terminal_sessions_since(&before).is_empty());
    }

    #[test]

    fn node_submit_target_is_derived_from_node_execution_identity() {
        let mut execution = restored_execution(RuntimeExecutionState::Running);
        execution
            .begin_node_attempt(
                execution
                    .workflow_definition()
                    .unwrap()
                    .ids_by_display_name("implement")
                    .pop()
                    .unwrap(),
                "implement".to_string(),
                NodeKindName::Session,
                1,
                None,
                NodeExecutionId::new("node-execution-1".to_string()).unwrap(),
                Default::default(),
                Some(Default::default()),
                10.0,
            )
            .unwrap();

        let target = execution
            .admit_node_submit(&test_execution_id("node-execution-1"))
            .unwrap();
        assert_eq!(target.node_name, "implement");
        assert_eq!(target.attempt, 1);
        assert_eq!(
            execution.admit_node_submit(&test_execution_id("missing")),
            Err(NodeSubmitRejection::NodeExecutionNotFound)
        );
    }

    #[test]

    fn aggregate_owns_node_attempt_session_and_terminal_fact() {
        // Given
        let mut execution = restored_execution(RuntimeExecutionState::Running);
        let node_execution_id = execution
            .begin_node_attempt(
                execution
                    .workflow_definition()
                    .unwrap()
                    .ids_by_display_name("implement")
                    .pop()
                    .unwrap(),
                "implement".to_string(),
                NodeKindName::Session,
                1,
                None,
                NodeExecutionId::new("node-execution-1".to_string()).unwrap(),
                Default::default(),
                Some(Default::default()),
                10.0,
            )
            .unwrap();

        // When / Then
        assert_eq!(
            execution
                .decide_node_completion_handshake(&test_execution_id(node_execution_id.as_str())),
            NodeCompletionHandshakeDecision::AwaitingSignal
        );
        assert!(execution
            .attach_node_session(
                &test_execution_id(node_execution_id.as_str()),
                "session-1".to_string(),
                11.0
            )
            .unwrap()
            .is_some());
        assert_eq!(
            execution.record_node_completion_signal(
                &test_execution_id(node_execution_id.as_str()),
                NodeCompletionSignal::Submit,
                11.5,
            ),
            TransitionOutcome::Applied
        );
        assert_eq!(
            execution.record_node_completion_signal(
                &test_execution_id(node_execution_id.as_str()),
                NodeCompletionSignal::Stop,
                11.75,
            ),
            TransitionOutcome::Applied
        );
        assert_eq!(
            execution.complete_node_execution(
                &test_execution_id(node_execution_id.as_str()),
                Some(WorkflowValue::Object(
                    [("ok".into(), WorkflowValue::Boolean(true))].into()
                )),
                Some(TokenUsage {
                    input_tokens: 2,
                    output_tokens: 3,
                }),
                12.0,
            ),
            TransitionOutcome::Applied
        );

        let node = &execution.node_executions()[0];
        assert_eq!(node.status, RuntimeNodeExecutionStatus::Completed);
        assert_eq!(execution.connected_session(&node.id), Some("session-1"));
        assert_eq!(
            node.artifact.as_ref(),
            Some(&WorkflowValue::Object(
                [("ok".into(), WorkflowValue::Boolean(true))].into()
            ))
        );
        assert_eq!(
            execution.complete_node_execution(
                &test_execution_id(node_execution_id.as_str()),
                None,
                None,
                13.0
            ),
            TransitionOutcome::AlreadyApplied
        );
    }

    #[test]

    fn provider_stop_admission_belongs_to_the_workflow_aggregate() {
        let mut execution = restored_execution(RuntimeExecutionState::Running);
        let node_execution_id = execution
            .begin_node_attempt(
                execution
                    .workflow_definition()
                    .unwrap()
                    .ids_by_display_name("implement")
                    .pop()
                    .unwrap(),
                "implement".to_string(),
                NodeKindName::Session,
                1,
                None,
                NodeExecutionId::new("node-execution-1".to_string()).unwrap(),
                Default::default(),
                Some(Default::default()),
                10.0,
            )
            .unwrap();
        execution
            .attach_node_session(
                &test_execution_id(node_execution_id.as_str()),
                "session-1".to_string(),
                11.0,
            )
            .unwrap();

        assert_eq!(
            execution.record_provider_stop(
                &test_execution_id(&node_execution_id),
                conversation_after_stop("session-2"),
                &mut id_source(),
                &mut new_definition_id,
                12.0
            ),
            Err(ProviderStopRejection::SessionDoesNotOwnAttempt)
        );
        assert_eq!(
            execution
                .record_provider_stop(
                    &test_execution_id(&node_execution_id),
                    conversation_after_stop("session-1"),
                    &mut id_source(),
                    &mut new_definition_id,
                    13.0
                )
                .map(|accepted| accepted.node_signal),
            Ok(TransitionOutcome::Applied)
        );
        assert_eq!(
            execution
                .record_provider_stop(
                    &test_execution_id(&node_execution_id),
                    conversation_after_stop("session-1"),
                    &mut id_source(),
                    &mut new_definition_id,
                    14.0
                )
                .map(|accepted| accepted.node_signal),
            Ok(TransitionOutcome::AlreadyApplied)
        );
    }

    #[test]

    fn test_列挙分岐_値がなければ既定の行き先で終了する() {
        // Given
        let mut execution = execution({
            use crate::domain::workflow::*;
            fixture::workflow(
                "workflow",
                vec![
                    fixture::sequence(
                        "main",
                        vec![
                            SequenceChild {
                                approval: false,
                                isolated: false,
                                next: Next::Match {
                                    on: ValueRef::new("implement.verdict"),
                                    cases: [("ready".into(), Target::Node("done".into()))].into(),
                                    default: Target::Exit,
                                },
                                ..crate::domain::workflow::SequenceChild {
                                    approval: false,
                                    isolated: false,
                                    name: "implement".into(),
                                    inputs: vec![],
                                    lifetime: None,
                                    loop_guard: None,
                                    next: crate::domain::workflow::Next::To(
                                        crate::domain::workflow::Target::Exit,
                                    ),
                                }
                            },
                            crate::domain::workflow::SequenceChild {
                                approval: false,
                                isolated: false,
                                name: "done".into(),
                                inputs: vec![],
                                lifetime: None,
                                loop_guard: None,
                                next: crate::domain::workflow::Next::To(
                                    crate::domain::workflow::Target::Exit,
                                ),
                            },
                        ],
                    ),
                    fixture::codex_session("implement"),
                    fixture::command("done", "true"),
                ],
            )
        });
        execution
            .replay_node_started(
                &test_execution_id("main-1"),
                &execution
                    .workflow_definition()
                    .unwrap()
                    .ids_by_display_name("main")[0],
                "main",
                NodeKindName::Sequence,
                1,
                None,
                Default::default(),
                None,
                9.0,
            )
            .unwrap();
        execution
            .replay_node_started(
                &test_execution_id("node-execution-1"),
                &execution
                    .workflow_definition()
                    .unwrap()
                    .ids_by_display_name("implement")[0],
                "implement",
                NodeKindName::Session,
                1,
                Some(ExecutionParentRef::sequence_child(test_execution_id(
                    "main-1",
                ))),
                Default::default(),
                None,
                10.0,
            )
            .unwrap();
        execution.record_node_completion_signal(
            &test_execution_id("node-execution-1"),
            NodeCompletionSignal::Submit,
            10.5,
        );
        execution.record_node_completion_signal(
            &test_execution_id("node-execution-1"),
            NodeCompletionSignal::Stop,
            10.75,
        );

        let mut new_id = || test_execution_id("next-node".to_string());
        // When
        let result = execution.apply_node_completion_handshake(
            &test_execution_id("node-execution-1"),
            &mut new_id,
            &mut new_definition_id,
            11.0,
        );

        // Then
        result.unwrap();
        assert_eq!(execution.state(), &RuntimeExecutionState::Completed);
    }

    #[test]

    fn agent_node_attempt_cannot_complete_before_submit_and_stop() {
        let mut execution = restored_execution(RuntimeExecutionState::Running);
        let node_execution_id = execution
            .begin_node_attempt(
                execution
                    .workflow_definition()
                    .unwrap()
                    .ids_by_display_name("implement")
                    .pop()
                    .unwrap(),
                "implement".to_string(),
                NodeKindName::Session,
                1,
                None,
                NodeExecutionId::new("node-execution-1".to_string()).unwrap(),
                Default::default(),
                Some(Default::default()),
                10.0,
            )
            .unwrap();

        assert_eq!(
            execution.complete_node_execution(
                &test_execution_id(node_execution_id.as_str()),
                None,
                None,
                11.0
            ),
            TransitionOutcome::NotApplicable
        );
        assert_eq!(
            execution.node_executions()[0].status,
            RuntimeNodeExecutionStatus::Running
        );
        assert_eq!(
            execution.record_node_completion_signal(
                &test_execution_id(node_execution_id.as_str()),
                NodeCompletionSignal::Stop,
                12.0,
            ),
            TransitionOutcome::Applied
        );
        assert_eq!(
            execution.node_executions()[0].completion_signals,
            NodeCompletionSignalState::StopReceived
        );
        assert_eq!(
            execution
                .decide_node_completion_handshake(&test_execution_id(node_execution_id.as_str())),
            NodeCompletionHandshakeDecision::AwaitingSignal
        );
        assert_eq!(
            execution.complete_node_execution(
                &test_execution_id(node_execution_id.as_str()),
                None,
                None,
                13.0
            ),
            TransitionOutcome::NotApplicable
        );
        assert_eq!(
            execution.record_node_completion_signal(
                &test_execution_id(node_execution_id.as_str()),
                NodeCompletionSignal::Stop,
                14.0,
            ),
            TransitionOutcome::AlreadyApplied
        );
        assert_eq!(
            execution.record_node_completion_signal(
                &test_execution_id(node_execution_id.as_str()),
                NodeCompletionSignal::Submit,
                15.0,
            ),
            TransitionOutcome::Applied
        );
        assert_eq!(
            execution.node_executions()[0].completion_signals,
            NodeCompletionSignalState::Ready
        );
        assert_eq!(
            execution
                .decide_node_completion_handshake(&test_execution_id(node_execution_id.as_str())),
            NodeCompletionHandshakeDecision::CompleteAuto
        );
        assert_eq!(
            execution.complete_node_execution(
                &test_execution_id(node_execution_id.as_str()),
                None,
                None,
                16.0
            ),
            TransitionOutcome::Applied
        );
        assert_eq!(
            execution
                .decide_node_completion_handshake(&test_execution_id(node_execution_id.as_str())),
            NodeCompletionHandshakeDecision::AlreadySettled
        );
    }

    #[test]

    fn test_fanout親_completion承認はauto子の完了経路でも承認待ちになる() {
        let mut execution = ExecutionTree::restore_runtime(ExecutionTreeRestore::started(
            "execution-1".into(),
            WorkflowDefinitionContent {
                entry: "fanout".into(),
                nodes: vec![
                    crate::domain::workflow::NodeDefinition {
                        name: "fanout".to_string(),
                        kind: crate::domain::workflow::NodeKind::Fanout(
                            crate::domain::workflow::FanoutSpec {
                                children: vec![crate::domain::workflow::FanoutChild::reference(
                                    "worker",
                                )],
                            },
                        ),
                        ..Default::default()
                    },
                    crate::domain::workflow::NodeDefinition {
                        name: "worker".to_string(),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }
            .load(&mut new_definition_id)
            .unwrap(),
        ));
        execution
            .replay_node_started(
                &test_execution_id("parent-execution-1"),
                &execution
                    .workflow_definition()
                    .unwrap()
                    .ids_by_display_name("fanout")[0],
                "fanout",
                NodeKindName::Fanout,
                1,
                None,
                Default::default(),
                Some(crate::domain::workflow::CallPlacement {
                    options: crate::domain::workflow::PlacementOptions {
                        approval: true,
                        ..Default::default()
                    },
                    ..Default::default()
                }),
                10.0,
            )
            .unwrap();
        execution
            .replay_node_started(
                &test_execution_id("child-execution-1"),
                &execution
                    .workflow_definition()
                    .unwrap()
                    .ids_by_display_name("worker")[0],
                "worker",
                NodeKindName::Session,
                1,
                Some(ExecutionParentRef::fanout_child(
                    test_execution_id("parent-execution-1"),
                    None,
                    0,
                )),
                Default::default(),
                None,
                10.0,
            )
            .unwrap();
        execution.record_node_completion_signal(
            &test_execution_id("child-execution-1"),
            NodeCompletionSignal::Submit,
            11.0,
        );
        execution.record_node_completion_signal(
            &test_execution_id("child-execution-1"),
            NodeCompletionSignal::Stop,
            12.0,
        );

        let mut new_id = || test_execution_id("node-execution-next".to_string());
        let result = execution
            .apply_node_completion_handshake(
                &test_execution_id("child-execution-1"),
                &mut new_id,
                &mut new_definition_id,
                13.0,
            )
            .unwrap();

        assert_eq!(
            result.advance,
            Some(ExecutionAdvanceDecision::Persist),
            "承認まで次 node へ進まない"
        );
        assert!(execution
            .approval_target("fanout", Some(&test_execution_id("parent-execution-1")))
            .unwrap()
            .is_some());
        let parent = execution
            .node_executions()
            .iter()
            .find(|node| node.id == "parent-execution-1")
            .unwrap();
        assert_eq!(
            parent.status,
            RuntimeNodeExecutionStatus::WaitingApproval,
            "親は承認待ちで完了しない"
        );
        assert!(
            execution
                .scope(&test_execution_id("parent-execution-1"))
                .is_some(),
            "承認時の artifact 集約のため fanout スコープは保持される"
        );
    }

    #[test]

    fn test_完了信号_状態を進め指定した識別子を後続に使う() {
        // Given
        let mut execution = execution({
            fixture::workflow(
                "workflow",
                vec![
                    fixture::sequence(
                        "main",
                        vec![
                            crate::domain::workflow::SequenceChild {
                                approval: false,
                                isolated: false,
                                name: "implement".into(),
                                inputs: vec![],
                                lifetime: None,
                                loop_guard: None,
                                next: crate::domain::workflow::Next::To(
                                    crate::domain::workflow::Target::Node("verify".into()),
                                ),
                            },
                            crate::domain::workflow::SequenceChild {
                                approval: false,
                                isolated: false,
                                name: "verify".into(),
                                inputs: vec![],
                                lifetime: None,
                                loop_guard: None,
                                next: crate::domain::workflow::Next::To(
                                    crate::domain::workflow::Target::Exit,
                                ),
                            },
                        ],
                    ),
                    fixture::codex_session("implement"),
                    fixture::command("verify", "true"),
                ],
            )
        });
        execution
            .replay_node_started(
                &test_execution_id("main-1"),
                &execution
                    .workflow_definition()
                    .unwrap()
                    .ids_by_display_name("main")[0],
                "main",
                NodeKindName::Sequence,
                1,
                None,
                Default::default(),
                None,
                9.0,
            )
            .unwrap();
        execution
            .replay_node_started(
                &test_execution_id("node-execution-1"),
                &execution
                    .workflow_definition()
                    .unwrap()
                    .ids_by_display_name("implement")[0],
                "implement",
                NodeKindName::Session,
                1,
                Some(ExecutionParentRef::sequence_child(test_execution_id(
                    "main-1",
                ))),
                Default::default(),
                None,
                10.0,
            )
            .unwrap();
        execution.record_node_completion_signal(
            &test_execution_id("node-execution-1"),
            NodeCompletionSignal::Submit,
            11.0,
        );
        execution.record_node_completion_signal(
            &test_execution_id("node-execution-1"),
            NodeCompletionSignal::Stop,
            12.0,
        );

        let mut new_id = || test_execution_id("node-execution-2".to_string());
        // When
        let result = execution
            .apply_node_completion_handshake(
                &test_execution_id("node-execution-1"),
                &mut new_id,
                &mut new_definition_id,
                13.0,
            )
            .unwrap();

        // Then
        assert_eq!(
            result.advance,
            Some(ExecutionAdvanceDecision::StartNodes(vec![NodeStart::Leaf(
                LeafStart {
                    node_execution_id: test_execution_id("node-execution-2"),
                    node_name: "verify".to_string(),
                    kind: LeafKind::Command,
                    bindings: Vec::new(),
                }
            )]))
        );
        assert_eq!(
            execution_id_of(&execution, "verify").as_str(),
            "node-execution-2"
        );
        assert!(result
            .facts
            .iter()
            .any(|event| matches!(event.fact, NodeFact::Started(_))
                && event.meta.node_execution_id.as_str() == "node-execution-2"
                && event.meta.node_name == "verify"));
    }

    #[test]

    fn approval_target_requires_an_exact_attempt_when_fanout_names_are_ambiguous() {
        let mut execution = tree_execution(vec![NodeDefinition {
            name: "main".into(),
            ..Default::default()
        }]);
        for (id, child_index) in [("child-1", 0), ("child-2", 1)] {
            execution
                .begin_node_attempt(
                    execution
                        .workflow_definition()
                        .unwrap()
                        .ids_by_display_name("main")
                        .pop()
                        .unwrap(),
                    "main".to_string(),
                    NodeKindName::Session,
                    1,
                    Some(ExecutionParentRef::fanout_child(
                        test_execution_id("parent-execution-1"),
                        None,
                        child_index,
                    )),
                    NodeExecutionId::new(id.to_string()).unwrap(),
                    Default::default(),
                    Some(crate::domain::workflow::CallPlacement {
                        options: crate::domain::workflow::PlacementOptions {
                            approval: true,
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
                    10.0,
                )
                .unwrap();
            assert_eq!(
                execution.mark_node_waiting_approval(&test_execution_id(id), 11.0),
                TransitionOutcome::Applied
            );
        }

        assert!(matches!(
            execution.resolve_approval_attempt_target("main", None),
            Err(crate::domain::workflow::WorkflowError::InvalidState(_))
        ));
        let target = execution
            .resolve_approval_attempt_target("main", Some(&test_execution_id("child-2")))
            .unwrap();
        assert_eq!(target.node_execution_id, "child-2");
        assert_eq!(target.parent.unwrap().fanout_slot().unwrap().child_index, 1);
    }

    #[test]

    fn test_再試行_以前の履歴を残して完了信号を分ける() {
        // Given
        let mut execution = restored_execution(RuntimeExecutionState::Running);
        let previous_id = execution
            .begin_node_attempt(
                execution
                    .workflow_definition()
                    .unwrap()
                    .ids_by_display_name("implement")
                    .pop()
                    .unwrap(),
                "implement".to_string(),
                NodeKindName::Session,
                1,
                None,
                NodeExecutionId::new("node-execution-1".to_string()).unwrap(),
                Default::default(),
                Some(Default::default()),
                10.0,
            )
            .unwrap();
        // When / Then
        assert!(execution
            .attach_node_session(
                &test_execution_id(previous_id.as_str()),
                "session-1".to_string(),
                11.0
            )
            .unwrap()
            .is_some());
        assert_eq!(
            execution.record_node_completion_signal(
                &test_execution_id(previous_id.as_str()),
                NodeCompletionSignal::Submit,
                12.0,
            ),
            TransitionOutcome::Applied
        );
        execution
            .apply_submitted_output(
                "implement".to_string(),
                &test_execution_id(&previous_id),
                1,
                Some("session-1".to_string()),
                "result".to_string(),
                WorkflowValue::Object(
                    [("attempt".into(), WorkflowValue::Integer(1_i64.into()))].into(),
                ),
                Some("first".to_string()),
                13.0,
            )
            .unwrap();

        execution
            .restart_node_attempt_at(
                &test_execution_id(&previous_id),
                test_execution_id("node-execution-2"),
                crate::domain::workflow::value_objects::ConversationInheritanceRequest::Inherit,
                20.0,
            )
            .unwrap()
            .unwrap();

        assert_eq!(execution.node_executions().len(), 2);
        let previous = execution
            .node_execution(&test_execution_id(&previous_id))
            .unwrap();
        assert_eq!(previous.id.as_str(), previous_id);
        assert_eq!(previous.status, RuntimeNodeExecutionStatus::Completed);
        assert_eq!(
            previous.completion_signals,
            NodeCompletionSignalState::SubmitReceived
        );
        assert_eq!(execution.connected_session(&previous.id), Some("session-1"));
        assert_eq!(
            previous.artifact.as_ref(),
            Some(&WorkflowValue::Object(
                [("attempt".into(), WorkflowValue::Integer(1_i64.into()))].into()
            ))
        );

        let current_id = test_execution_id("node-execution-2");
        let current = execution.node_execution(&current_id).unwrap();
        assert_eq!(current.id, "node-execution-2");
        assert_eq!(current.attempt, 2);
        assert_eq!(current.status, RuntimeNodeExecutionStatus::Running);
        assert_eq!(
            predecessors_by_successor(execution.node_executions())
                .get(&test_execution_id("node-execution-2"))
                .map(|id| id.as_str()),
            Some(previous_id.as_str())
        );
        assert_eq!(
            current.completion_signals,
            NodeCompletionSignalState::Pending
        );
        assert!(execution.connected_session(&current.id).is_none());
        assert!(current.artifact.is_none());

        assert_eq!(
            execution.record_node_completion_signal(
                &test_execution_id(previous_id.as_str()),
                NodeCompletionSignal::Stop,
                21.0,
            ),
            TransitionOutcome::NotApplicable
        );
        assert_eq!(
            execution
                .node_execution(&current_id)
                .unwrap()
                .completion_signals,
            NodeCompletionSignalState::Pending
        );
    }

    #[test]

    fn test_workflow_execution_session起動木もresume用の新attemptを作れる() {
        // Given
        let mut execution = restored_execution(RuntimeExecutionState::Running);
        execution.launched_as = ExecutionTreeLaunch::Session;
        let node_execution_id = execution
            .begin_node_attempt(
                execution
                    .workflow_definition()
                    .unwrap()
                    .ids_by_display_name("implement")
                    .pop()
                    .unwrap(),
                "implement".to_string(),
                NodeKindName::Session,
                1,
                None,
                NodeExecutionId::new("session-root".to_string()).unwrap(),
                Default::default(),
                Some(Default::default()),
                10.0,
            )
            .unwrap();
        execution.record_node_completion_signal(
            &test_execution_id(node_execution_id.as_str()),
            NodeCompletionSignal::Stop,
            11.0,
        );

        let restarted = execution.restart_node_attempt_at(
            &test_execution_id(&node_execution_id),
            test_execution_id("retry-attempt"),
            crate::domain::workflow::value_objects::ConversationInheritanceRequest::Inherit,
            12.0,
        );

        let restarted = restarted.unwrap().unwrap();
        // When / Then
        assert_eq!(restarted.attempt.attempt, 2);
        assert_eq!(
            execution
                .node_execution(&test_execution_id(node_execution_id.as_str()))
                .unwrap()
                .superseded_by
                .as_ref()
                .map(|id| id.as_str()),
            Some("retry-attempt")
        );
        assert_eq!(
            restarted.attempt.status,
            RuntimeNodeExecutionStatus::Running
        );
    }

    #[test]

    fn node_attempt_supersession_and_approval_transitions_are_closed() {
        // Given
        let mut execution = restored_execution(RuntimeExecutionState::Running);
        let first_id = execution
            .begin_node_attempt(
                execution
                    .workflow_definition()
                    .unwrap()
                    .ids_by_display_name("implement")
                    .pop()
                    .unwrap(),
                "implement".to_string(),
                NodeKindName::Session,
                1,
                None,
                NodeExecutionId::new("node-execution-1".to_string()).unwrap(),
                Default::default(),
                Some(Default::default()),
                10.0,
            )
            .unwrap();
        // When / Then
        assert_eq!(
            execution.mark_node_waiting_approval(&test_execution_id(first_id.as_str()), 11.0),
            TransitionOutcome::Applied
        );
        assert_eq!(
            execution.mark_node_waiting_approval(&test_execution_id(first_id.as_str()), 11.5),
            TransitionOutcome::AlreadyApplied
        );
        assert_eq!(
            execution.mark_node_running(&test_execution_id(first_id.as_str()), 12.0),
            TransitionOutcome::Applied
        );
        assert_eq!(
            execution
                .node_executions
                .iter_mut()
                .find(|node| node.id.as_str() == first_id)
                .unwrap()
                .supersede(&test_execution_id("node-execution-2"), 13.0),
            TransitionOutcome::Applied
        );
        assert_eq!(
            execution.complete_node_execution(
                &test_execution_id(first_id.as_str()),
                None,
                None,
                15.0
            ),
            TransitionOutcome::NotApplicable
        );

        let second_id = execution
            .begin_node_attempt(
                execution
                    .workflow_definition()
                    .unwrap()
                    .ids_by_display_name("implement")
                    .pop()
                    .unwrap(),
                "implement".to_string(),
                NodeKindName::Session,
                2,
                None,
                NodeExecutionId::new("node-execution-2".to_string()).unwrap(),
                Default::default(),
                Some(Default::default()),
                16.0,
            )
            .unwrap();
        execution.record_node_completion_signal(
            &test_execution_id(second_id.as_str()),
            NodeCompletionSignal::Submit,
            16.5,
        );
        execution.record_node_completion_signal(
            &test_execution_id(second_id.as_str()),
            NodeCompletionSignal::Stop,
            17.0,
        );
        assert_eq!(
            execution.complete_node_execution(
                &test_execution_id(second_id.as_str()),
                None,
                None,
                17.0
            ),
            TransitionOutcome::Applied
        );
        assert_eq!(
            execution.complete_node_execution(
                &test_execution_id(second_id.as_str()),
                None,
                None,
                18.0
            ),
            TransitionOutcome::AlreadyApplied
        );
        assert_eq!(execution.node_executions.len(), 2);
    }

    #[test]

    fn test_並列実行の子の完了_枠とノードをまとめて更新する() {
        // Given
        let mut execution = ExecutionTree::restore_runtime(ExecutionTreeRestore::started(
            "execution-1".into(),
            WorkflowDefinitionContent {
                entry: "fanout".into(),
                nodes: vec![
                    crate::domain::workflow::NodeDefinition {
                        name: "fanout".to_string(),
                        kind: crate::domain::workflow::NodeKind::Fanout(
                            crate::domain::workflow::FanoutSpec {
                                children: vec![
                                    crate::domain::workflow::FanoutChild::reference("implement"),
                                    crate::domain::workflow::FanoutChild::reference("verify"),
                                ],
                            },
                        ),
                        ..Default::default()
                    },
                    crate::domain::workflow::NodeDefinition {
                        name: "implement".to_string(),
                        ..Default::default()
                    },
                    crate::domain::workflow::NodeDefinition {
                        name: "verify".to_string(),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }
            .load(&mut new_definition_id)
            .unwrap(),
        ));
        execution
            .replay_node_started(
                &test_execution_id("parent-execution-1"),
                &execution
                    .workflow_definition()
                    .unwrap()
                    .ids_by_display_name("fanout")[0],
                "fanout",
                NodeKindName::Fanout,
                1,
                None,
                Default::default(),
                None,
                10.0,
            )
            .unwrap();
        for (id, name, child_index) in [("child-1", "implement", 0), ("child-2", "verify", 1)] {
            execution
                .replay_node_started(
                    &test_execution_id(id),
                    &execution
                        .workflow_definition()
                        .unwrap()
                        .ids_by_display_name(name)[0],
                    name,
                    NodeKindName::Session,
                    1,
                    Some(ExecutionParentRef::fanout_child(
                        test_execution_id("parent-execution-1"),
                        None,
                        child_index,
                    )),
                    Default::default(),
                    None,
                    10.5,
                )
                .unwrap();
        }
        execution.record_node_completion_signal(
            &test_execution_id("child-1"),
            NodeCompletionSignal::Submit,
            11.25,
        );
        execution.record_node_completion_signal(
            &test_execution_id("child-1"),
            NodeCompletionSignal::Stop,
            11.5,
        );
        execution.record_pending_result(
            &test_execution_id("child-1"),
            Some("done".to_string()),
            Some(WorkflowValue::Object(
                [("ok".into(), WorkflowValue::Boolean(true))].into(),
            )),
            Some("result".to_string()),
            None,
            11.9,
        );

        let mut new_id = || test_execution_id("unused".to_string());
        let applied = execution
            .complete_test_leaf(&test_execution_id("child-1"), &mut new_id, 12.0)
            .unwrap();

        // When / Then
        assert_eq!(applied.decision, ExecutionAdvanceDecision::Persist);
        let fanout = execution
            .scope(&test_execution_id("parent-execution-1"))
            .unwrap()
            .fanout()
            .unwrap();
        let child = |id: &str| {
            fanout
                .children
                .iter()
                .find(|slot| slot.node_execution_id.as_str() == id)
                .unwrap()
        };
        assert_eq!(child("child-1").state, FanoutChildRuntimeState::Completed);
        assert_eq!(
            child("child-1").artifact,
            Some(WorkflowValue::Object(
                [("ok".into(), WorkflowValue::Boolean(true))].into()
            ))
        );
        assert_eq!(child("child-2").state, FanoutChildRuntimeState::Running);
        assert_eq!(
            execution
                .node_executions()
                .iter()
                .find(|node| node.id == "child-1")
                .unwrap()
                .status,
            RuntimeNodeExecutionStatus::Completed
        );
        assert_eq!(execution.state(), &RuntimeExecutionState::Running);
    }

    #[test]

    fn fanout_child_retry_replaces_only_the_current_logical_child_attempt() {
        // Given
        let mut execution = ExecutionTree::restore_runtime(ExecutionTreeRestore::started(
            "execution-1".into(),
            WorkflowDefinitionContent {
                entry: "fanout".into(),
                nodes: vec![
                    crate::domain::workflow::NodeDefinition {
                        name: "fanout".to_string(),
                        kind: crate::domain::workflow::NodeKind::Fanout(
                            crate::domain::workflow::FanoutSpec {
                                children: vec![crate::domain::workflow::FanoutChild::reference(
                                    "implement",
                                )],
                            },
                        ),
                        ..Default::default()
                    },
                    crate::domain::workflow::NodeDefinition {
                        name: "implement".to_string(),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }
            .load(&mut new_definition_id)
            .unwrap(),
        ));
        execution
            .replay_node_started(
                &test_execution_id("parent-execution-1"),
                &execution
                    .workflow_definition()
                    .unwrap()
                    .ids_by_display_name("fanout")[0],
                "fanout",
                NodeKindName::Fanout,
                1,
                None,
                Default::default(),
                None,
                10.0,
            )
            .unwrap();
        execution
            .replay_node_started(
                &test_execution_id("child-execution-1"),
                &execution
                    .workflow_definition()
                    .unwrap()
                    .ids_by_display_name("implement")[0],
                "implement",
                NodeKindName::Session,
                1,
                Some(ExecutionParentRef::fanout_child(
                    test_execution_id("parent-execution-1"),
                    Some(0),
                    0,
                )),
                Default::default(),
                None,
                10.5,
            )
            .unwrap();
        execution.record_node_completion_signal(
            &test_execution_id("child-execution-1"),
            NodeCompletionSignal::Stop,
            12.0,
        );

        let restarted = execution
            .restart_node_attempt_at(
                &test_execution_id("child-execution-1"),
                test_execution_id("child-execution-2"),
                crate::domain::workflow::value_objects::ConversationInheritanceRequest::Inherit,
                13.0,
            )
            .unwrap()
            .unwrap();

        // When / Then
        assert!(restarted.fanout_child);
        assert_eq!(execution.node_executions().len(), 3);
        let old = execution
            .node_executions()
            .iter()
            .find(|node| node.id == "child-execution-1")
            .unwrap();
        assert_eq!(
            old.superseded_by.as_ref().map(|id| id.as_str()),
            Some("child-execution-2")
        );
        assert_eq!(
            old.completion_signals,
            NodeCompletionSignalState::StopReceived
        );
        let current = execution
            .node_executions()
            .iter()
            .find(|node| node.id == "child-execution-2")
            .unwrap();
        assert_eq!(current.attempt, 2);
        assert_eq!(
            current.completion_signals,
            NodeCompletionSignalState::Pending
        );
        let fanout = execution
            .scope(&test_execution_id("parent-execution-1"))
            .unwrap()
            .fanout()
            .unwrap();
        assert_eq!(fanout.children.len(), 1);
        assert_eq!(fanout.children[0].node_execution_id, "child-execution-2");
        assert_eq!(fanout.children[0].attempt, 2);
        assert_eq!(fanout.children[0].state, FanoutChildRuntimeState::Running);
    }

    // --- 実行木（#1463）: 合成子の再帰実行 -----------------------------------

    use crate::domain::workflow::{
        CommandSpec, FanoutSpec, NodeDefinition, NodeKind, SequenceChild, SequenceSpec,
        WorkflowDefinitionContent,
    };

    fn tree_command_node(name: &str) -> NodeDefinition {
        NodeDefinition {
            name: name.to_string(),
            kind: NodeKind::Command {
                spec: CommandSpec {
                    run: format!("printf {name}"),
                    env: Default::default(),
                },
                artifact: None,
            },
            ..Default::default()
        }
    }

    fn tree_sequence_node(name: &str, children: Vec<SequenceChild>) -> NodeDefinition {
        NodeDefinition {
            name: name.to_string(),
            kind: NodeKind::Sequence(SequenceSpec { children }),
            ..Default::default()
        }
    }

    fn tree_execution(nodes: Vec<NodeDefinition>) -> ExecutionTree {
        ExecutionTree::restore_runtime(ExecutionTreeRestore::started(
            "execution-1".into(),
            WorkflowDefinitionContent {
                name: "tree".into(),
                entry: "main".into(),
                nodes,
                ..Default::default()
            }
            .load(&mut new_definition_id)
            .unwrap(),
        ))
    }

    fn tree_id_source() -> impl FnMut() -> NodeExecutionId {
        let mut counter = 0;
        move || {
            counter += 1;
            NodeExecutionId::new(format!("id-{counter}")).unwrap()
        }
    }

    #[test]
    fn test_単独実行_rootがleafなら完了する() {
        // Given
        let mut execution = tree_execution(vec![NodeDefinition {
            name: "main".into(),
            kind: NodeKind::Command {
                spec: CommandSpec {
                    run: "echo hi".into(),
                    env: Default::default(),
                },
                artifact: None,
            },
            ..Default::default()
        }]);
        let mut new_id = tree_id_source();
        let start = execution
            .start_root(&mut new_id, &mut definition_id_source(), 1.0)
            .unwrap();
        let ExecutionAdvanceDecision::StartNodes(leaves) = start.decision else {
            panic!("expected root command");
        };
        let [root] = leaves.as_slice() else {
            panic!("expected only the root command");
        };

        // When
        let result = execution
            .complete_test_leaf(root.node_execution_id(), &mut new_id, 2.0)
            .unwrap();

        // Then
        assert!(matches!(result.decision, ExecutionAdvanceDecision::Persist));
        assert_eq!(execution.state(), &RuntimeExecutionState::Completed);
    }

    #[test]

    fn test_command_env_resumeは保存済み宣言と再構築bindingから値を再解決できる() {
        let mut command = tree_command_node("run");
        command.input.push(crate::domain::workflow::InputParam {
            name: "document".to_string(),
            contract: None,
        });
        let NodeKind::Command {
            spec: command_spec, ..
        } = &mut command.kind
        else {
            unreachable!();
        };
        command_spec.env = [(
            crate::domain::workflow::EnvironmentVariableName::new("DOC").unwrap(),
            crate::domain::workflow::InputParameterRef::new("document").unwrap(),
        )]
        .into_iter()
        .collect();
        let mut entry = crate::domain::workflow::SequenceChild {
            approval: false,
            isolated: false,
            name: "run".into(),
            inputs: vec![],
            lifetime: None,
            loop_guard: None,
            next: crate::domain::workflow::Next::To(crate::domain::workflow::Target::Exit),
        };
        entry.inputs.push((
            "document".to_string(),
            crate::domain::workflow::value_objects::ValueRef::new("request"),
        ));
        let mut execution = tree_execution(vec![tree_sequence_node("main", vec![entry]), command]);
        execution.request = Some("document body".to_string());
        let mut new_id = tree_id_source();
        let started = execution
            .start_root(&mut new_id, &mut definition_id_source(), 1.0)
            .unwrap();
        let ExecutionAdvanceDecision::StartNodes(leaves) = started.decision else {
            panic!("command leaf must start");
        };
        let original = leaves[0].node_execution_id();

        let restarted = execution
            .restart_node_attempt_at(
                original,
                test_execution_id("resumed-command"),
                crate::domain::workflow::value_objects::ConversationInheritanceRequest::Inherit,
                3.0,
            )
            .unwrap()
            .unwrap();

        assert_eq!(restarted.leaf.bindings, expect_leaf(&leaves[0]).bindings);
        let command = execution
            .node_definition(&execution.node_execution(original).unwrap().definition_id)
            .and_then(|node| node.command_spec())
            .unwrap();
        assert_eq!(
            crate::domain::workflow::services::reference::resolve_command_environment(
                &command.env,
                &restarted.leaf.bindings,
            )
            .unwrap(),
            [(
                crate::domain::workflow::EnvironmentVariableName::new("DOC").unwrap(),
                "document body".to_string()
            )]
            .into()
        );
    }

    /// 起動済み leaf 群を先入れ先出しで完了させ続け、実行を終端まで進める。
    /// 完了させた leaf の (node_name, node_execution_id) を完了順で返す。
    fn drive_leaves_to_end(
        execution: &mut ExecutionTree,
        initial: Vec<NodeStart>,
        new_id: &mut dyn FnMut() -> NodeExecutionId,
    ) -> Vec<(String, String)> {
        let mut queue: std::collections::VecDeque<NodeStart> = initial.into();
        let mut completed = Vec::new();
        let mut now = 10.0;
        while let Some(leaf) = queue.pop_front() {
            now += 1.0;
            let applied = execution
                .complete_test_leaf(leaf.node_execution_id(), new_id, now)
                .unwrap();
            completed.push((
                leaf.node_name().to_string(),
                leaf.node_execution_id().to_string(),
            ));
            if let ExecutionAdvanceDecision::StartNodes(next) = applied.decision {
                queue.extend(next);
            }
        }
        completed
    }

    #[test]

    fn test_並列実行の子の直列処理_入れ子の内側から完了する() {
        // Given
        let mut execution = tree_execution(vec![
            tree_sequence_node(
                "main",
                vec![
                    crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "fan".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Node("after".into()),
                        ),
                    },
                    crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "after".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Exit,
                        ),
                    },
                ],
            ),
            NodeDefinition {
                name: "fan".to_string(),
                kind: NodeKind::Fanout(FanoutSpec {
                    children: vec![
                        crate::domain::workflow::FanoutChild::reference("part"),
                        crate::domain::workflow::FanoutChild::reference("solo"),
                    ],
                }),
                ..Default::default()
            },
            tree_sequence_node(
                "part",
                vec![
                    crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "s1".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Node("s2".into()),
                        ),
                    },
                    crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "s2".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Exit,
                        ),
                    },
                ],
            ),
            tree_command_node("s1"),
            tree_command_node("s2"),
            tree_command_node("solo"),
            tree_command_node("after"),
        ]);
        let mut new_id = tree_id_source();

        let applied = execution
            .start_root(&mut new_id, &mut definition_id_source(), 1.0)
            .unwrap();
        // When / Then
        let mut started = started_names(&applied.facts);
        let solo = started.iter().position(|name| name == "solo").unwrap();
        assert!(solo >= 2, "solo must start after fan: {started:?}");
        started.remove(solo);
        assert_eq!(started, ["main", "fan", "part", "s1"]);
        let ExecutionAdvanceDecision::StartNodes(mut leaves) = applied.decision else {
            panic!("nested start must yield leaves");
        };
        leaves.sort_by(|a, b| a.node_name().cmp(b.node_name()));
        assert_eq!(
            leaves
                .iter()
                .map(|leaf| leaf.node_name())
                .collect::<Vec<_>>(),
            ["s1", "solo"]
        );

        // 親参照が実行木を成す: s1 → part（sequence の子）、part → fan（fanout の子）。
        let main_id = execution_id_of(&execution, "main");
        let fan_id = execution_id_of(&execution, "fan");
        let part_id = execution_id_of(&execution, "part");
        let s1 = execution
            .node_executions()
            .iter()
            .find(|node| node.node_name == "s1")
            .unwrap();
        assert_eq!(
            s1.parent,
            Some(ExecutionParentRef::sequence_child(part_id.clone()))
        );
        let part = execution
            .node_executions()
            .iter()
            .find(|node| node.node_name == "part")
            .unwrap();
        let part_parent = part.parent.clone().unwrap();
        assert_eq!(part_parent.parent_id, fan_id);
        assert!(part_parent.fanout_slot().is_some());
        let fan = execution
            .node_executions()
            .iter()
            .find(|node| node.node_name == "fan")
            .unwrap();
        assert_eq!(
            fan.parent,
            Some(ExecutionParentRef::sequence_child(main_id.clone()))
        );

        let completed = drive_leaves_to_end(&mut execution, leaves, &mut new_id);
        assert_eq!(
            completed
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>(),
            ["s1", "solo", "s2", "after"]
        );
        assert_eq!(*execution.state(), RuntimeExecutionState::Completed);
        for name in ["main", "fan", "part"] {
            assert_eq!(
                execution
                    .node_executions()
                    .iter()
                    .find(|node| node.node_name == name)
                    .unwrap()
                    .status,
                RuntimeNodeExecutionStatus::Completed,
                "composite instance '{name}' must complete bottom-up"
            );
        }
    }

    #[test]

    fn nested_approval_pauses_inside_the_tree_and_resumes_in_place() {
        // Given
        let mut execution = tree_execution(vec![
            tree_sequence_node(
                "main",
                vec![
                    crate::domain::workflow::SequenceChild {
                        approval: true,
                        isolated: false,
                        name: "part".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Node("report".into()),
                        ),
                    },
                    crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "report".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Exit,
                        ),
                    },
                ],
            ),
            NodeDefinition {
                ..tree_sequence_node(
                    "part",
                    vec![crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "inner".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Exit,
                        ),
                    }],
                )
            },
            tree_command_node("inner"),
            tree_command_node("report"),
        ]);
        let mut new_id = tree_id_source();

        let applied = execution
            .start_root(&mut new_id, &mut definition_id_source(), 1.0)
            .unwrap();
        let ExecutionAdvanceDecision::StartNodes(leaves) = applied.decision else {
            panic!("start must yield the inner leaf");
        };
        let part_id = execution_id_of(&execution, "part");
        let applied = execution
            .complete_test_leaf(leaves[0].node_execution_id(), &mut new_id, 2.0)
            .unwrap();

        // ネスト内で承認待ち停止: part は WaitingApproval、前進しない。
        // When / Then
        assert!(execution
            .approval_target("part", Some(&part_id))
            .unwrap()
            .is_some());
        assert_eq!(applied.decision, ExecutionAdvanceDecision::Persist);
        assert_eq!(
            execution
                .node_executions()
                .iter()
                .find(|node| node.id == part_id)
                .unwrap()
                .status,
            RuntimeNodeExecutionStatus::WaitingApproval
        );

        // 承認でネスト位置から再開し、親 sequence が report へ前進する。
        let applied = execution
            .apply_approval(&part_id, None, &mut new_id, &mut new_definition_id, 3.0)
            .unwrap();
        let ExecutionAdvanceDecision::StartNodes(leaves) = applied.decision else {
            panic!("approval must resume the parent sequence");
        };
        assert_eq!(leaves[0].node_name(), "report");
        let applied = execution
            .complete_test_leaf(leaves[0].node_execution_id(), &mut new_id, 4.0)
            .unwrap();
        assert!(applied.facts.iter().any(|event| matches!(
            event,
            PendingNodeFact {
                fact: NodeFact::ExecutionCompleted,
                ..
            }
        )));
        assert_eq!(*execution.state(), RuntimeExecutionState::Completed);
    }

    #[test]

    fn replay_restores_the_nested_position_for_resume() {
        // Given
        let nodes = vec![
            tree_sequence_node(
                "main",
                vec![
                    crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "part".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Node("report".into()),
                        ),
                    },
                    crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "report".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Exit,
                        ),
                    },
                ],
            ),
            tree_sequence_node(
                "part",
                vec![
                    crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "inner-a".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Node("inner-b".into()),
                        ),
                    },
                    crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "inner-b".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Exit,
                        ),
                    },
                ],
            ),
            tree_command_node("inner-a"),
            tree_command_node("inner-b"),
            tree_command_node("report"),
        ];
        let mut live = tree_execution(nodes);
        let mut replayed = live.clone();
        let mut new_id = tree_id_source();
        let applied = live
            .start_root(&mut new_id, &mut definition_id_source(), 1.0)
            .unwrap();
        let ExecutionAdvanceDecision::StartNodes(leaves) = applied.decision else {
            panic!("start must yield the inner-a leaf");
        };
        let advanced = live
            .complete_test_leaf(leaves[0].node_execution_id(), &mut new_id, 2.0)
            .unwrap();
        let mut events = applied.facts;
        events.extend(advanced.facts);

        // 事実列だけからスコープ木を再構築する（inner-b 実行中の位置）。
        for record in &events {
            match &record.fact {
                NodeFact::Started(started) => replayed
                    .replay_started_fact(&record.meta, started, record.timestamp)
                    .unwrap(),
                NodeFact::ProcessExited(exit) if exit.exit_code == Some(0) => replayed
                    .derive_leaf_completed(&record.meta.node_execution_id, record.timestamp)
                    .unwrap(),
                _ => {}
            }
        }

        let main_id = execution_id_of(&live, "main");
        let part_id = execution_id_of(&live, "part");
        let inner_b_id = execution_id_of(&live, "inner-b");
        // When / Then
        assert!(replayed.scope(&main_id).is_some());
        assert!(replayed.scope(&part_id).is_some());
        assert_eq!(
            replayed
                .scope(&part_id)
                .and_then(ScopeRuntime::sequence)
                .and_then(|sequence| sequence.current_child.clone()),
            Some(
                replayed
                    .node_execution(&inner_b_id)
                    .unwrap()
                    .definition_id
                    .clone()
            )
        );
        let leaf = replayed
            .leaf_start_for(&inner_b_id)
            .expect("the interrupted leaf must be restartable in place");
        assert_eq!(leaf.node_name, "inner-b");
        assert_eq!(
            replayed
                .node_executions()
                .iter()
                .find(|node| node.id == inner_b_id)
                .unwrap()
                .parent,
            Some(ExecutionParentRef::sequence_child(part_id.clone()))
        );
    }

    #[test]

    fn test_並列実行の繰り返し_分岐ごとに回数を数える() {
        // Given
        // fan は同じ部品 sequence "part" を items 2 件で並走させる。part 内の
        // fix は loop_guard(2) で自己ループする。lane 0 が予算を使い切っても
        // lane 1 の fix は自分のスコープの予算で 2 回目に入れる。
        let mut execution = tree_execution(vec![
            fixture::seeded_sequence("fan"),
            tree_command_node("seed"),
            NodeDefinition {
                input: vec![crate::domain::workflow::InputParam {
                    name: "list".into(),
                    contract: None,
                }],
                name: "fan".to_string(),
                kind: NodeKind::Fanout(FanoutSpec {
                    children: vec![crate::domain::workflow::FanoutChild {
                        each: Some(crate::domain::workflow::ValueRef::new("list")),
                        ..crate::domain::workflow::FanoutChild::reference("part")
                    }],
                }),
                ..Default::default()
            },
            tree_sequence_node(
                "part",
                vec![
                    SequenceChild {
                        approval: false,
                        isolated: false,
                        lifetime: None,
                        name: "fix".to_string(),
                        inputs: Vec::new(),
                        loop_guard: Some(crate::domain::workflow::LoopGuard {
                            max_iterations: 2.try_into().unwrap(),
                            on_exhausted: crate::domain::workflow::Target::Node("exit".into()),
                        }),
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Node("fix".into()),
                        ),
                    },
                    crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "exit".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Exit,
                        ),
                    },
                ],
            ),
            tree_command_node("fix"),
            tree_command_node("exit"),
        ]);
        let mut new_id = tree_id_source();

        // When
        let applied = execution.start_seeded(2, &mut new_id);
        let ExecutionAdvanceDecision::StartNodes(mut leaves) = applied.decision else {
            panic!("start must yield one fix leaf per lane");
        };
        leaves.sort_by(|a, b| a.node_name().cmp(b.node_name()));
        // Then
        assert_eq!(
            leaves
                .iter()
                .map(|leaf| leaf.node_name())
                .collect::<Vec<_>>(),
            ["fix#0", "fix#1"]
        );
        let lane_parts: Vec<NodeExecutionId> = leaves
            .iter()
            .map(|leaf| {
                execution
                    .node_executions()
                    .iter()
                    .find(|node| node.id == leaf.node_execution_id())
                    .and_then(|node| node.parent.clone())
                    .expect("a lane fix must hang under its part instance")
                    .parent_id
            })
            .collect();
        assert_ne!(
            lane_parts[0], lane_parts[1],
            "each lane must run its own part instance"
        );

        // lane 0 が fix の予算 2 回を使い切り exit へ抜ける。
        let applied = execution
            .complete_test_leaf(leaves[0].node_execution_id(), &mut new_id, 2.0)
            .unwrap();
        let ExecutionAdvanceDecision::StartNodes(lane0_second) = applied.decision else {
            panic!("lane 0 must revisit fix");
        };
        assert_eq!(lane0_second[0].node_name(), "fix#0");
        let applied = execution
            .complete_test_leaf(lane0_second[0].node_execution_id(), &mut new_id, 3.0)
            .unwrap();
        let ExecutionAdvanceDecision::StartNodes(lane0_exit) = applied.decision else {
            panic!("lane 0 must exhaust into exit");
        };
        assert_eq!(lane0_exit[0].node_name(), "exit#0");

        // lane 1 の fix はカウント独立: lane 0 が 2 回消費済みでも 2 回目に入れる。
        let applied = execution
            .complete_test_leaf(leaves[1].node_execution_id(), &mut new_id, 4.0)
            .unwrap();
        let ExecutionAdvanceDecision::StartNodes(lane1_second) = applied.decision else {
            panic!("lane 1 must revisit fix with its own budget");
        };
        assert_eq!(lane1_second[0].node_name(), "fix#1");
        assert_eq!(
            execution
                .node_executions()
                .iter()
                .find(|node| node.id == lane1_second[0].node_execution_id())
                .and_then(|node| node.parent.clone())
                .unwrap()
                .parent_id,
            lane_parts[1],
            "the second fix of lane 1 must stay in lane 1's part instance"
        );

        // 残りを流し切ると全体が完了する。
        let mut queue = vec![lane0_exit[0].clone(), lane1_second[0].clone()];
        let mut now = 5.0;
        while let Some(leaf) = queue.pop() {
            now += 1.0;
            let applied = execution
                .complete_test_leaf(leaf.node_execution_id(), &mut new_id, now)
                .unwrap();
            if let ExecutionAdvanceDecision::StartNodes(next) = applied.decision {
                queue.extend(next);
            }
        }
        assert_eq!(*execution.state(), RuntimeExecutionState::Completed);
        assert_eq!(
            execution
                .node_executions()
                .iter()
                .filter(|node| matches!(node.node_name.as_str(), "fix#0" | "fix#1"))
                .count(),
            4,
            "each lane must have run fix twice"
        );
    }

    #[test]

    fn part_sequence_input_parameters_feed_child_bindings() {
        // main は prepare の Artifact を part の input `target` に配線し、
        // part 内の worker は `target` を自分のパラメータ `data` として受け取る。
        let mut execution = tree_execution(vec![
            tree_sequence_node(
                "main",
                vec![
                    crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "prepare".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Node("part".into()),
                        ),
                    },
                    SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "part".to_string(),
                        inputs: vec![(
                            "target".to_string(),
                            crate::domain::workflow::value_objects::ValueRef::new("prepare"),
                        )],
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Exit,
                        ),
                        lifetime: None,
                        loop_guard: None,
                    },
                ],
            ),
            NodeDefinition {
                input: vec![crate::domain::workflow::InputParam {
                    name: "target".to_string(),
                    contract: None,
                }],
                ..tree_sequence_node(
                    "part",
                    vec![SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "worker".to_string(),
                        inputs: vec![(
                            "data".to_string(),
                            crate::domain::workflow::value_objects::ValueRef::new("target"),
                        )],
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Exit,
                        ),
                        lifetime: None,
                        loop_guard: None,
                    }],
                )
            },
            tree_command_node("prepare"),
            tree_command_node("worker"),
        ]);
        let mut new_id = tree_id_source();

        let applied = execution
            .start_root(&mut new_id, &mut definition_id_source(), 1.0)
            .unwrap();
        let ExecutionAdvanceDecision::StartNodes(leaves) = applied.decision else {
            panic!("start must yield the prepare leaf");
        };
        let prepared_value = WorkflowValue::Object(
            [("path".into(), WorkflowValue::String("src/lib.rs".into()))].into(),
        );
        assert_eq!(
            execution.record_pending_result(
                leaves[0].node_execution_id(),
                Some("done".to_string()),
                Some(prepared_value.clone()),
                None,
                None,
                2.0,
            ),
            TransitionOutcome::Applied
        );
        let applied = execution
            .complete_test_leaf(leaves[0].node_execution_id(), &mut new_id, 3.0)
            .unwrap();

        // part スコープは input `target` を prepare の Artifact で束縛し、
        // worker の起動束縛は `target` から `data` を受け取る。
        let ExecutionAdvanceDecision::StartNodes(leaves) = applied.decision else {
            panic!("main must advance into part");
        };
        assert_eq!(leaves[0].node_name(), "worker");
        assert_eq!(
            expect_leaf(&leaves[0]).bindings,
            vec![("data".to_string(), prepared_value.clone())]
        );
        let part_id = execution_id_of(&execution, "part");
        assert_eq!(
            execution
                .scope(&part_id)
                .map(|scope| scope.parameters.clone()),
            Some(vec![("target".to_string(), prepared_value)])
        );
    }

    #[test]

    fn test_並列実行の直下の子_各試行は一回目から始まり個別に再試行する() {
        // Given
        // items 2 件の直接 fanout 子（leaf）は lane ごとに attempt 1 で始まり、
        // 片方の retry だけがその lane の attempt 2 になる。
        let mut execution = tree_execution(vec![
            fixture::seeded_sequence("fan"),
            tree_command_node("seed"),
            NodeDefinition {
                input: vec![crate::domain::workflow::InputParam {
                    name: "list".into(),
                    contract: None,
                }],
                name: "fan".to_string(),
                kind: NodeKind::Fanout(FanoutSpec {
                    children: vec![crate::domain::workflow::FanoutChild {
                        each: Some(crate::domain::workflow::ValueRef::new("list")),
                        ..crate::domain::workflow::FanoutChild::reference("worker")
                    }],
                }),
                ..Default::default()
            },
            tree_command_node("worker"),
        ]);
        let mut new_id = tree_id_source();

        // When
        let applied = execution.start_seeded(2, &mut new_id);
        let ExecutionAdvanceDecision::StartNodes(mut leaves) = applied.decision else {
            panic!("start must yield one worker leaf per lane");
        };
        leaves.sort_by(|a, b| a.node_name().cmp(b.node_name()));
        // Then
        assert_eq!(
            leaves.iter().map(NodeStart::node_name).collect::<Vec<_>>(),
            ["worker#0", "worker#1"]
        );
        let attempts: Vec<u32> = leaves
            .iter()
            .map(|leaf| {
                execution
                    .node_executions()
                    .iter()
                    .find(|node| node.id == leaf.node_execution_id())
                    .unwrap()
                    .attempt
            })
            .collect();
        assert_eq!(attempts, [1, 1], "each lane must start at attempt 1");

        // lane 0 を失敗させて retry すると、その lane だけ attempt 2 になる。
        let lane0 = leaves[0].node_execution_id().to_string();
        let restarted = execution
            .restart_node_attempt_at(
                &test_execution_id(&lane0),
                test_execution_id("retry-1"),
                crate::domain::workflow::value_objects::ConversationInheritanceRequest::Inherit,
                3.0,
            )
            .unwrap()
            .expect("a failed lane leaf must be retryable");
        assert_eq!(restarted.attempt.attempt, 2);
        // lane 1 は attempt 1 のまま。
        assert_eq!(
            execution
                .node_executions()
                .iter()
                .find(|node| node.id == leaves[1].node_execution_id())
                .unwrap()
                .attempt,
            1
        );
    }

    #[test]

    fn revisited_part_sequence_gets_a_fresh_loop_guard_budget() {
        // main は part を loop_guard(2) で再訪し、part 内部の fix も
        // loop_guard(2) で自己ループする。カウントの範囲はスコープなので、
        // part の再訪ごとに内部カウントはフレッシュになる。
        let mut execution = tree_execution(vec![
            tree_sequence_node(
                "main",
                vec![
                    SequenceChild {
                        approval: false,
                        isolated: false,
                        lifetime: None,
                        name: "part".to_string(),
                        inputs: Vec::new(),
                        loop_guard: Some(crate::domain::workflow::LoopGuard {
                            max_iterations: 2.try_into().unwrap(),
                            on_exhausted: crate::domain::workflow::Target::Node("finish".into()),
                        }),
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Node("part".into()),
                        ),
                    },
                    crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "finish".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Exit,
                        ),
                    },
                ],
            ),
            tree_sequence_node(
                "part",
                vec![
                    SequenceChild {
                        approval: false,
                        isolated: false,
                        lifetime: None,
                        name: "fix".to_string(),
                        inputs: Vec::new(),
                        loop_guard: Some(crate::domain::workflow::LoopGuard {
                            max_iterations: 2.try_into().unwrap(),
                            on_exhausted: crate::domain::workflow::Target::Node("exit".into()),
                        }),
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Node("fix".into()),
                        ),
                    },
                    crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "exit".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Exit,
                        ),
                    },
                ],
            ),
            tree_command_node("fix"),
            tree_command_node("exit"),
            tree_command_node("finish"),
        ]);
        let mut new_id = tree_id_source();

        let applied = execution
            .start_root(&mut new_id, &mut definition_id_source(), 1.0)
            .unwrap();
        let ExecutionAdvanceDecision::StartNodes(leaves) = applied.decision else {
            panic!("start must yield the first fix leaf");
        };
        let completed = drive_leaves_to_end(&mut execution, leaves, &mut new_id);

        // part 2 訪問 × 内部 fix 2 回ずつ。1 回目の消費が持ち越されるなら
        // 2 回目の fix は 1 回で exhausted になり、この列は崩れる。
        assert_eq!(
            completed
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>(),
            ["fix", "fix", "exit", "fix", "fix", "exit", "finish"]
        );
        assert_eq!(*execution.state(), RuntimeExecutionState::Completed);
        assert_eq!(
            execution
                .node_executions()
                .iter()
                .filter(|node| node.node_name == "part")
                .count(),
            2,
            "part must have one execution instance per visit"
        );
    }
}

#[test]
fn test_command準備_実行環境を記録し終了済みattemptには上書きしない() {
    // Given
    let mut tree = execution(fixture::workflow(
        "check",
        vec![fixture::command("main", "true")],
    ));
    tree.begin_node_attempt(
        tree.workflow_definition()
            .unwrap()
            .ids_by_display_name("main")
            .pop()
            .unwrap(),
        "main".into(),
        NodeKindName::Command,
        1,
        None,
        NodeExecutionId::new("root".into()).unwrap(),
        Default::default(),
        Some(Default::default()),
        1.0,
    )
    .unwrap();
    // When
    assert!(matches!(
        tree.record_node_display_command(
            &test_execution_id("root"),
            "true".into(),
            Some("/bin/sh".into()),
            Some("/repo".into()),
            2.0
        )
        .unwrap()
        .fact,
        NodeFact::CommandSpawned(_)
    ));
    // Then
    let node = tree.node_execution(&test_execution_id("root")).unwrap();
    assert_eq!(node.shell.as_deref(), Some("/bin/sh"));
    assert_eq!(node.cwd.as_deref(), Some("/repo"));
    assert!(matches!(
        tree.record_node_display_command(
            &test_execution_id("root"),
            "true".into(),
            Some("/bin/sh".into()),
            Some("/repo".into()),
            3.0
        )
        .unwrap()
        .fact,
        NodeFact::CommandSpawned(_)
    ));
    tree.supersede_node_execution(
        &test_execution_id("root"),
        &test_execution_id("successor"),
        3.0,
    );
    assert!(matches!(
        tree.record_node_display_command(
            &test_execution_id("root"),
            "other".into(),
            Some("other".into()),
            Some("other".into()),
            5.0
        )
        .unwrap()
        .fact,
        NodeFact::CommandSpawned(_)
    ));
    let node = tree.node_execution(&test_execution_id("root")).unwrap();
    assert_eq!(node.display_command.as_deref(), Some("true"));
    assert_eq!(node.shell.as_deref(), Some("/bin/sh"));
    assert_eq!(node.cwd.as_deref(), Some("/repo"));
}

#[test]
fn test_順序合成の成果_同じ親の行き先を実行して完了する() {
    // Given
    let source = {
        use crate::domain::workflow::*;
        fixture::workflow(
            "test",
            vec![
                fixture::sequence(
                    "main",
                    vec![
                        SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "first".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: Next::To(Target::Node("target_only".into())),
                        },
                        SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "target_only".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: Next::To(Target::Exit),
                        },
                    ],
                ),
                fixture::codex_session("b"),
                fixture::codex_session("first"),
                fixture::codex_session("target_only"),
            ],
        )
    };
    assert!(crate::domain::workflow::validation::validate_all(&source).is_empty());
    let mut tree = execution(source);
    let mut ids = id_source();
    let first = next_leaf(
        tree.start_root(&mut ids, &mut definition_id_source(), 1.0)
            .unwrap()
            .decision,
    );
    // When
    let target = next_leaf(finish_leaf(&mut tree, &first, None, &mut ids).decision);
    finish_leaf(&mut tree, &target, None, &mut ids);
    // Then
    assert_eq!(target.node_name, "target_only");
    assert!(!tree.node_executions().iter().any(|n| n.node_name == "b"));
    assert_eq!(*tree.state(), RuntimeExecutionState::Completed);
}

#[test]
fn test_順序合成_共有する子を別の親で始め内側から順に終了する() {
    use crate::domain::workflow::{Next, SequenceChild, Target, ValueRef};
    // Given
    for approval in [false, true] {
        let mut main = fixture::sequence(
            "main",
            vec![SequenceChild {
                approval: false,
                isolated: false,
                name: "a".into(),
                inputs: vec![],
                lifetime: None,
                loop_guard: None,
                next: Next::Check {
                    check: ValueRef::new("a.done"),
                    pass: Target::Exit,
                    fail: Target::Node("inner".into()),
                },
            }],
        );
        let crate::domain::workflow::NodeKind::Sequence(seq) = &mut main.kind else {
            unreachable!()
        };
        let mut leaf = seq.children[0].clone();
        leaf.next = Next::To(Target::Exit);
        seq.children.push(SequenceChild {
            name: "inner".into(),
            approval,
            ..leaf.clone()
        });
        let inner = fixture::sequence("inner", vec![leaf]);
        let mut tree = execution(fixture::placed(
            fixture::workflow("shared", vec![main, inner, fixture::codex_session("a")]),
            approval,
            false,
        ));
        let mut ids = id_source();
        let first = next_leaf(
            tree.start_root(&mut ids, &mut definition_id_source(), 1.0)
                .unwrap()
                .decision,
        );
        let result = |done| {
            Some(WorkflowValue::Object(
                [("done".into(), WorkflowValue::Boolean(done))].into(),
            ))
        };
        // When
        let second = next_leaf(finish_leaf(&mut tree, &first, result(false), &mut ids).decision);
        let parent = |id: &NodeExecutionId| {
            tree.node_execution(id)
                .unwrap()
                .parent
                .as_ref()
                .unwrap()
                .parent_id
                .clone()
        };
        let outer = parent(&first.node_execution_id);
        let inner = parent(&second.node_execution_id);
        assert_ne!(inner, outer);
        assert_eq!(parent(&inner), outer);
        assert_eq!(
            tree.node_execution(&inner).unwrap().status,
            RuntimeNodeExecutionStatus::Running
        );
        let completed = finish_leaf(&mut tree, &second, result(true), &mut ids);
        // Then
        let completed = if approval {
            assert_eq!(
                tree.node_execution(&inner).unwrap().status,
                RuntimeNodeExecutionStatus::WaitingApproval
            );
            assert_eq!(
                tree.node_execution(&outer).unwrap().status,
                RuntimeNodeExecutionStatus::Running
            );
            let approved = tree
                .apply_approval(&inner, None, &mut ids, &mut new_definition_id, 4.)
                .unwrap();
            assert_eq!(
                tree.node_execution(&inner).unwrap().status,
                RuntimeNodeExecutionStatus::Completed
            );
            assert_eq!(
                tree.node_execution(&outer).unwrap().status,
                RuntimeNodeExecutionStatus::WaitingApproval
            );
            assert!(!approved
                .facts
                .iter()
                .any(|f| matches!(f.fact, NodeFact::ExecutionCompleted)));
            tree.apply_approval(&outer, None, &mut ids, &mut new_definition_id, 5.)
                .unwrap()
        } else {
            completed
        };
        assert_eq!(
            tree.node_execution(&inner).unwrap().status,
            RuntimeNodeExecutionStatus::Completed
        );
        assert_eq!(
            tree.node_execution(&outer).unwrap().status,
            RuntimeNodeExecutionStatus::Completed
        );
        assert!(matches!(
            completed.facts.last().unwrap().fact,
            NodeFact::ExecutionCompleted
        ));
        assert_eq!(second.node_name, "a");
        assert_ne!(first.node_execution_id, second.node_execution_id);
        assert_eq!(
            tree.node_executions()
                .iter()
                .filter(|n| n.node_name == "a")
                .count(),
            2
        );
        assert_eq!(*tree.state(), RuntimeExecutionState::Completed);
    }
}

#[test]
fn test_archive後の起動と接続とstopは実行木を進めない() {
    // Given
    let mut tree = execution(fixture::workflow(
        "wf",
        vec![fixture::codex_session("main")],
    ));
    let leaf = next_leaf(
        tree.start_root(&mut id_source(), &mut definition_id_source(), 1.0)
            .unwrap()
            .decision,
    );
    let id = &leaf.node_execution_id;
    assert!(tree.can_start_node_process(id));
    // When / Then
    tree.archive(2.0);
    assert!(!tree.can_start_node_process(id));
    assert!(tree
        .attach_node_session(id, "session".into(), 3.0)
        .unwrap()
        .is_none());
    tree.restore_archive();
    assert!(tree
        .attach_node_session(id, "session".into(), 4.0)
        .unwrap()
        .is_some());
    tree.record_node_completion_signal(id, NodeCompletionSignal::Submit, 5.0);
    tree.archive(6.0);
    let accepted = tree
        .record_provider_stop(
            id,
            conversation_after_stop("session"),
            &mut id_source(),
            &mut new_definition_id,
            7.0,
        )
        .unwrap();
    assert_eq!(accepted.stop.agent_session_id(), "session");
    assert_eq!(accepted.node_signal, TransitionOutcome::NotApplicable);
    assert_eq!(
        tree.node_execution(id).unwrap().completion_signals,
        NodeCompletionSignalState::SubmitReceived
    );
    assert_eq!(tree.state(), &RuntimeExecutionState::Running);
}
#[test]
fn test_runtimeの完了は置き換えられていない成果を区別する() {
    // Given
    let (tree, leaf) = session_tree();
    let mut node = tree
        .node_execution(&leaf.node_execution_id)
        .unwrap()
        .clone();
    // When / Then
    assert!(!node.completed_with_result());
    node.status = RuntimeNodeExecutionStatus::Completed;
    assert!(node.completed_with_result());
    node.superseded_by = Some(test_execution_id("next"));
    assert!(!node.completed_with_result());
}

#[test]
fn test_単独session_node完了_置き換え済みなら状態を保つ() {
    // Given
    let (mut tree, leaf) = session_tree();
    tree.runtime.launched_as = ExecutionTreeLaunch::Session;
    let id = &leaf.node_execution_id;
    tree.supersede_node_execution(id, &test_execution_id("next"), 2.0);
    let before = tree.node_execution(id).unwrap().clone();
    // When
    let handshake = tree.decide_node_completion_handshake(id);
    let outcome = tree.complete_standalone_session_node(id, 3.0);
    // Then
    assert_eq!(handshake, NodeCompletionHandshakeDecision::NotApplicable);
    assert_eq!(outcome, TransitionOutcome::NotApplicable);
    assert_eq!(tree.node_execution(id).unwrap(), &before);
}

#[test]
fn test_再実行_作業場所が無いときは専用の作業場所を作るセッションだけを受け付ける() {
    use crate::domain::workflow::NodeProcessPresence::ConfirmedAbsent;

    // Given
    let isolated = fixture::codex_session("main");
    for (node, allowed) in [
        (isolated, true),
        (fixture::codex_session("main"), false),
        (fixture::command("main", "true"), false),
    ] {
        let mut tree = execution(fixture::placed(
            fixture::workflow("retry", vec![node]),
            false,
            allowed,
        ));
        tree.runtime.repository_root = Some("/repo".into());
        tree.runtime.worktree_path = "/repo".into();
        let leaf = next_leaf(
            tree.start_root(&mut id_source(), &mut definition_id_source(), 1.0)
                .unwrap()
                .decision,
        );
        let id = &leaf.node_execution_id;
        // When
        let present = tree.admit_retry(id, ConfirmedAbsent, true);
        let missing = tree.admit_retry(id, ConfirmedAbsent, false);
        // Then
        assert!(present.is_ok());
        assert_eq!(missing.is_ok(), allowed);
    }
}

#[test]
fn test_会話の引き継ぎ_同じ親の呼び直しと親の再実行を区別する() {
    use crate::domain::workflow::{Next, SequenceChild, SessionLifetime::*, Target};
    for (lifetime, expected) in [
        (None, [false, false]),
        (Some(Transient), [false, false]),
        (Some(Scoped), [true, false]),
        (Some(Singleton), [true, true]),
    ] {
        for (route, inherit) in ["agent", "exit"].into_iter().zip(expected) {
            // Given
            let child = |name: &str, next, lifetime| SequenceChild {
                approval: false,
                isolated: false,
                name: name.into(),
                next: Next::To(next),
                inputs: vec![],
                loop_guard: None,
                lifetime,
            };
            let main = fixture::sequence(
                "main",
                vec![child("cycle", Target::Node("cycle".into()), None)],
            );
            let target = if route == "exit" {
                Target::Exit
            } else {
                Target::Node(route.into())
            };
            let cycle = fixture::sequence("cycle", vec![child("agent", target, lifetime)]);
            let mut tree = execution(fixture::workflow(
                "example",
                vec![main, cycle, fixture::codex_session("agent")],
            ));
            let mut ids = id_source();
            let first = next_leaf(
                tree.start_root(&mut ids, &mut new_definition_id, 1.)
                    .unwrap()
                    .decision,
            );
            tree.attach_node_session(first.node_execution_id(), "shared".into(), 2.)
                .unwrap();
            tree.record_node_completion_signal(
                first.node_execution_id(),
                NodeCompletionSignal::Submit,
                3.,
            );
            // When
            let next = next_leaf(
                tree.record_provider_stop(
                    first.node_execution_id(),
                    conversation_after_stop("shared"),
                    &mut ids,
                    &mut new_definition_id,
                    4.,
                )
                .unwrap()
                .advance
                .unwrap(),
            );
            // Then
            assert_eq!(
                tree.inheritance_source(next.node_execution_id())
                    .map(|node| &node.id),
                inherit.then_some(first.node_execution_id()),
                "{route} {lifetime:?}"
            );
        }
    }
}

fn isolated_successor() -> (ExecutionTree, ExecutionTree, LeafStart, LeafStart) {
    use crate::domain::workflow::value_objects::SessionLifetime;
    use crate::domain::workflow::{Next, SequenceChild, Target};
    let node = fixture::codex_session("agent");
    let main = fixture::sequence(
        "main",
        vec![SequenceChild {
            approval: false,
            isolated: true,
            name: "agent".into(),
            inputs: vec![],
            next: Next::To(Target::Node("agent".into())),
            loop_guard: None,
            lifetime: Some(SessionLifetime::Singleton),
        }],
    );
    let mut tree = execution(fixture::workflow("singleton", vec![main, node]));
    let mut ids = id_source();
    tree.runtime.worktree_path = "/repo".into();
    tree.runtime.repository_root = Some("/repo".into());
    let first = next_leaf(
        tree.start_root(&mut ids, &mut definition_id_source(), 1.0)
            .unwrap()
            .decision,
    );
    tree.attach_node_session(&first.node_execution_id, "shared".into(), 2.0)
        .unwrap();
    assert_eq!(
        tree.session_connections()
            .use_of(&first.node_execution_id)
            .current(),
        Some("shared")
    );
    assert_eq!(
        tree.session_connections()
            .use_of(&test_execution_id("missing")),
        NodeSessionUse::NotConnected
    );
    let before = tree.clone();
    tree.record_node_completion_signal(&first.node_execution_id, NodeCompletionSignal::Submit, 3.0);
    let next = next_leaf(
        tree.record_provider_stop(
            &first.node_execution_id,
            conversation_after_stop("shared"),
            &mut ids,
            &mut new_definition_id,
            4.,
        )
        .unwrap()
        .advance
        .unwrap(),
    );
    (before, tree, first, next)
}

#[test]
fn test_停止対象_singletonの完了後に別の実行が引き継いだら停止しない() {
    // Given
    let (before, mut tree, first, next) = isolated_successor();
    // When
    let stopped = tree.newly_terminal_sessions_since(&before);
    tree.attach_inherited_session(&next.node_execution_id, 5.0)
        .unwrap()
        .unwrap();
    // Then
    assert_eq!(
        stopped,
        vec![NewlyTerminalSession {
            node_execution_id: first.node_execution_id,
            agent_session_id: "shared".into(),
        }]
    );
    assert!(tree.newly_terminal_sessions_since(&before).is_empty());
}

#[test]
fn test_隔離作業場所_消失後の再試行と再開で専用の作業場所を作り直す() {
    use crate::domain::workflow::NodeProcessPresence::ConfirmedAbsent;
    for retry in [true, false] {
        // Given
        let (_, mut tree, _, next) = isolated_successor();
        let id = &next.node_execution_id;
        let presence = ConfirmedAbsent;
        let continuity = ConversationContinuity::WorktreeMissing;
        // When
        let grounds = if retry {
            tree.admit_retry(id, presence, false).unwrap();
            AttemptRestartGrounds::UserRetry {
                presence,
                worktree_exists: false,
            }
        } else {
            tree.attach_inherited_session(id, 5.).unwrap().unwrap();
            assert_eq!(
                tree.session_resume_action(id, presence, continuity),
                Ok(SessionResumeAction::RestartAttempt)
            );
            AttemptRestartGrounds::UnresumableSession {
                presence,
                continuity,
            }
        };
        let new_id = test_execution_id("replacement");
        tree.restart_attempt(id, grounds, new_id.clone(), 6.)
            .unwrap();
        // Then
        let new = tree.node_execution(&new_id).unwrap();
        assert_eq!(new.attempt, 3);
        assert_eq!(
            new.inheritance.own_worktree(),
            Some(&crate::domain::workflow::IsolatedWorktree::for_attempt(
                "/repo", &new_id, 3
            ))
        );
    }
}

#[test]
fn test_会話の引き継ぎ_新しい作業場所で前のsessionを継ぎ実行木の完了では停止しない() {
    use crate::domain::workflow::NodeProcessPresence;
    // Given
    let (_, mut tree, first, next) = isolated_successor();
    // When
    let Some(LeafLaunch::InheritedSession(candidate)) = tree.leaf_launch(&next).unwrap() else {
        panic!("expected inherited Session")
    };
    // Then
    assert_eq!(candidate.source(), &first.node_execution_id);
    assert_eq!(candidate.session_id(), "shared");
    let InheritedSessionStart::Absent(absent) = tree
        .inherited_session_start(candidate.clone(), NodeProcessPresence::ConfirmedAbsent)
        .unwrap()
    else {
        panic!("expected absent Session")
    };
    let original = tree
        .node_execution(&first.node_execution_id)
        .unwrap()
        .inheritance
        .own_worktree()
        .unwrap();
    assert_ne!(absent.worktree_path(), original.path);
    assert_eq!(
        absent.worktree_path(),
        crate::domain::workflow::IsolatedWorktree::for_attempt("/repo", &next.node_execution_id, 2)
            .path
    );
    assert_eq!(absent.session_id(), "shared");
    for (recoverable, exists) in [(true, true), (true, false), (false, false), (false, true)] {
        let launch = tree
            .absent_inherited_session_launch(
                absent.clone(),
                ConversationContinuity::observed(recoverable, exists),
            )
            .unwrap();
        match (recoverable, exists, &launch) {
            (true, true, InheritedSessionLaunch::Continue(call)) => {
                assert_eq!(call.node_execution_id(), &next.node_execution_id)
            }
            (_, false, InheritedSessionLaunch::WorktreeUnavailable(reason)) => {
                assert_eq!(launch.inheriting_node(), Some(&next.node_execution_id));
                assert_eq!(
                    reason.failure(),
                    super::progress::LeafLaunchRejection::WorktreeUnavailable
                );
            }
            (false, true, InheritedSessionLaunch::StartSession(_)) => {
                assert_eq!(launch.inheriting_node(), None);
                let row = tree.node_execution(&next.node_execution_id).unwrap();
                assert_eq!(
                    tree.session_connections().use_of(&row.id),
                    NodeSessionUse::NotConnected
                );
                assert!(tree.can_retry_node(row, NodeProcessPresence::ConfirmedAbsent));
            }
            _ => panic!("unexpected launch: {launch:?}"),
        }
    }
    let mut replaced = tree.clone();
    replaced
        .attach_node_session(&next.node_execution_id, "replacement".into(), 5.0)
        .unwrap();
    assert_eq!(
        replaced
            .session_connections()
            .use_of(&first.node_execution_id)
            .current(),
        Some("shared")
    );
    assert_eq!(
        replaced
            .session_connections()
            .use_of(&next.node_execution_id)
            .current(),
        Some("replacement")
    );
    let InheritedSessionStart::Displaced(displaced) = tree
        .inherited_session_start(candidate, NodeProcessPresence::Live)
        .unwrap()
    else {
        panic!("expected displaced process")
    };
    assert_eq!(displaced.source(), &first.node_execution_id);
    for presence in [NodeProcessPresence::Live, NodeProcessPresence::Unknown] {
        assert_eq!(
            displaced.clone().stopped(presence),
            Err(super::progress::LeafLaunchRejection::InheritedProcessRemains)
        );
    }
    let stopped = displaced
        .stopped(NodeProcessPresence::ConfirmedAbsent)
        .unwrap();
    assert_eq!(stopped, absent);
    let InheritedSessionLaunch::Continue(continuation) = tree
        .absent_inherited_session_launch(stopped, ConversationContinuity::observed(true, true))
        .unwrap()
    else {
        panic!("expected continuation")
    };
    assert_eq!(continuation.session_id, "shared");
    assert_eq!(continuation.node_execution_id(), &next.node_execution_id);
    assert!(!tree.awaits_call_instruction(&next.node_execution_id));
    let fact = tree
        .attach_inherited_session(&next.node_execution_id, 5.0)
        .unwrap()
        .unwrap();
    assert!(matches!(fact.fact, NodeFact::SessionInherited(_)));
    assert_eq!(
        tree.session_connections().use_of(&first.node_execution_id),
        NodeSessionUse::HandedOver
    );
    assert_eq!(
        tree.session_connections()
            .use_of(&next.node_execution_id)
            .current(),
        Some("shared")
    );
    assert!(tree.awaits_call_instruction(&next.node_execution_id));
    assert!(tree
        .attach_inherited_session(&next.node_execution_id, 6.0)
        .unwrap()
        .is_none());
    // When: 接続の記録後、今回の呼び出しの指示をまだ受け付けていない。
    let restarts = tree.leaves_to_restart().unwrap();
    // Then
    assert_eq!(restarts, vec![NodeStart::Leaf(next.clone())]);
    // When: 同じ呼び出しの指示を受け付けた事実を再生する。
    use crate::domain::workflow::value_objects::SessionContinuationAdmittedFact;
    use crate::domain::workflow::NodeFactRecord;
    tree.record_replayed_fact(&NodeFactRecord {
        meta: fact.meta,
        seq: 7,
        timestamp_ms: 7000,
        fact: NodeFact::SessionContinuationAdmitted(SessionContinuationAdmittedFact {
            session_id: "shared".into(),
            request_id: SessionContinuationAdmittedFact::call_request_id(
                "shared",
                &next.node_execution_id,
            ),
        }),
    });
    // Then
    assert!(tree.leaves_to_restart().unwrap().is_empty());
    // When
    let before_completion = tree.clone();
    for signal in [NodeCompletionSignal::Submit, NodeCompletionSignal::Stop] {
        tree.record_node_completion_signal(&next.node_execution_id, signal, 8.0);
    }
    assert_eq!(
        tree.complete_node_execution(&next.node_execution_id, None, None, 8.0),
        TransitionOutcome::Applied
    );
    let stopped = tree.newly_terminal_sessions_since(&before_completion);
    let before_tree_completion = tree.clone();
    tree.complete();
    // Then
    assert!(tree
        .newly_terminal_sessions_since(&before_tree_completion)
        .is_empty());
    assert_eq!(stopped.len(), 1);
    assert_eq!(stopped[0].node_execution_id, next.node_execution_id);
    assert_eq!(stopped[0].agent_session_id, "shared");
}

#[test]
fn test_再開_未接続の再試行を飛ばして先行会話を集め最新の失敗を返す() {
    use crate::domain::workflow::{NodeExecutionFailureKind, NodeFactRecord};
    // Given
    let (mut tree, leaf) = session_tree();
    let mut current = leaf.node_execution_id.clone();
    // When
    for (index, id) in ["second", "third", "fourth"].into_iter().enumerate() {
        let next = test_execution_id(id);
        tree.restart_node_attempt_at(
            &current,
            next.clone(),
            ConversationInheritanceRequest::Inherit,
            2.0 + index as f64,
        )
        .unwrap()
        .unwrap();
        current = next;
        if index == 1 {
            tree.attach_node_session(&current, "session-3".into(), 3.5)
                .unwrap();
        }
    }
    // Then
    assert!(tree
        .ensure_restarted_attempt_started(&leaf.node_execution_id)
        .is_ok());
    // When
    let failure = tree
        .observe_runtime_failure(
            &current,
            "spawn".into(),
            NodeExecutionFailureKind::InfrastructureCrash,
            6.0,
        )
        .unwrap()
        .unwrap()
        .fact;
    tree.record_replayed_fact(&NodeFactRecord {
        meta: failure.meta,
        seq: 7,
        timestamp_ms: 6000,
        fact: failure.fact,
    });
    // Then
    assert_eq!(
        tree.superseded_sessions(&test_execution_id("second")),
        ["session-1"]
    );
    assert_eq!(
        tree.superseded_sessions(&current),
        ["session-3", "session-1"]
    );
    assert_eq!(
        tree.ensure_restarted_attempt_started(&leaf.node_execution_id),
        Err(WorkflowError::RestartedAttemptNotStarted("spawn".into()))
    );
    assert!(matches!(
        tree.ensure_restarted_attempt_started(&test_execution_id("missing")),
        Err(WorkflowError::NotFound(_))
    ));
}

fn each_fanout(names: &[&str]) -> NodeDefinition {
    use crate::domain::workflow::{FanoutChild, InputParam, ValueRef};
    let mut fan = fixture::fanout(
        "review_files",
        names
            .iter()
            .map(|name| FanoutChild {
                each: Some(ValueRef::new("list")),
                ..FanoutChild::reference(*name)
            })
            .collect(),
    );
    fan.input.push(InputParam {
        name: "list".into(),
        contract: None,
    });
    fan
}

#[test]
fn test_隔離した並列実行_呼び出しをまたいでも事実を再生しても千回で止まる() {
    use crate::domain::workflow::{Next, Target};
    // Given
    let mut main = fixture::seeded_sequence("review_files");
    let NodeKind::Sequence(seq) = &mut main.kind else {
        unreachable!()
    };
    seq.children[1].next = Next::To(Target::Node("review_files".into()));
    let fan = each_fanout(&["work"]);
    seq.children[1].isolated = true;
    let mut live = execution(fixture::workflow(
        "empty",
        vec![
            main,
            fixture::command("seed", "true"),
            fan,
            fixture::command("work", "true"),
        ],
    ));
    live.runtime.repository_root = Some("/repo".into());
    live.runtime.worktree_path = "/repo".into();
    let mut ids = id_source();
    let seed = next_leaf(
        live.start_root(&mut ids, &mut new_definition_id, 1.)
            .unwrap()
            .decision,
    );
    live.record_pending_result(
        &seed.node_execution_id,
        None,
        Some(fixture::values(0)),
        None,
        None,
        1.1,
    );
    let mut replayed = live.clone();
    let mut advance = live
        .complete_test_leaf(&seed.node_execution_id, &mut ids, 2.)
        .unwrap();
    // When
    for round in 0..=1000 {
        replay_fanout_progress(&mut replayed, &advance.facts);
        if round < 1000 {
            let ExecutionAdvanceDecision::StartNodes(nodes) = advance.decision else {
                panic!("expected isolated fanout")
            };
            advance = live
                .start_prepared_composite(
                    nodes[0].node_execution_id(),
                    &mut ids,
                    &mut new_definition_id,
                    3.,
                )
                .unwrap();
        }
    }
    replayed.derive_pending_empty_fanout(None).unwrap();
    // Then
    let ExecutionAdvanceDecision::StartNodes(nodes) = advance.decision else {
        panic!("expected isolated fanout")
    };
    for tree in [&mut live, &mut replayed] {
        assert_eq!(
            tree.start_prepared_composite(
                nodes[0].node_execution_id(),
                &mut ids,
                &mut new_definition_id,
                4.
            )
            .unwrap_err(),
            WorkflowError::validation(
                "fanout without children to run completed 1000 times in a row"
            )
        );
    }
}

#[test]
fn test_空の並列実行_コマンドかセッションが始まると連続回数が戻る() {
    use crate::domain::workflow::{LoopGuard, Next, Target};
    // Given
    for reset in [
        fixture::command("reset", "true"),
        fixture::codex_session("reset"),
    ] {
        let mut main = fixture::seeded_sequence("review_files");
        let NodeKind::Sequence(seq) = &mut main.kind else {
            unreachable!()
        };
        seq.children[1].next = Next::To(Target::Node("review_files".into()));
        seq.children[1].loop_guard = Some(LoopGuard {
            max_iterations: 1000u32.try_into().unwrap(),
            on_exhausted: Target::Node("reset".into()),
        });
        let mut after = seq.children[1].clone();
        after.name = "after".into();
        after.next = Next::To(Target::Exit);
        after.loop_guard = None;
        seq.children.push(crate::domain::workflow::SequenceChild {
            approval: false,
            isolated: false,
            name: "reset".into(),
            inputs: vec![],
            next: Next::To(Target::Node("after".into())),
            lifetime: None,
            loop_guard: None,
        });
        seq.children.push(after);
        let mut final_fan = each_fanout(&["final_work"]);
        final_fan.name = "after".into();
        let mut tree = execution(fixture::workflow(
            "empty",
            vec![
                main,
                fixture::command("seed", "true"),
                reset,
                final_fan,
                fixture::command("final_work", "true"),
                each_fanout(&["work"]),
                fixture::command("work", "true"),
            ],
        ));
        let mut ids = id_source();
        let seed = next_leaf(
            tree.start_root(&mut ids, &mut new_definition_id, 1.)
                .unwrap()
                .decision,
        );
        tree.record_pending_result(
            &seed.node_execution_id,
            None,
            Some(fixture::values(0)),
            None,
            None,
            1.1,
        );
        let mut replayed = tree.clone();
        // When
        let advance = tree
            .complete_test_leaf(&seed.node_execution_id, &mut ids, 2.)
            .unwrap();
        replay_fanout_progress(&mut replayed, &advance.facts);
        let next = next_leaf(advance.decision);
        // Then
        assert_eq!(next.node_name, "reset");
        assert_eq!(
            tree.node_executions()
                .iter()
                .filter(|n| n.node_name == "review_files")
                .count(),
            1000
        );
        assert_eq!(tree.consecutive_empty_fanouts, 0);
        assert_eq!(replayed.consecutive_empty_fanouts, 0);
        // When
        finish_leaf(&mut tree, &next, None, &mut ids);
        // Then
        let after = execution_id_of(&tree, "after");
        assert_eq!(
            tree.node_execution(&after).unwrap().status,
            RuntimeNodeExecutionStatus::Completed
        );
        assert_eq!(tree.consecutive_empty_fanouts, 1);
    }
}

#[test]
fn test_空の並列実行_連続千回で次の完了を拒み回数制限があれば終了する() {
    use crate::domain::workflow::{LoopGuard, Next, Target};
    for limit in [None, Some(3u32), Some(1000)] {
        // Given
        let mut main = fixture::seeded_sequence("review_files");
        let NodeKind::Sequence(seq) = &mut main.kind else {
            unreachable!()
        };
        seq.children[1].next = Next::To(Target::Node("review_files".into()));
        seq.children[1].loop_guard = limit.map(|n| LoopGuard {
            max_iterations: n.try_into().unwrap(),
            on_exhausted: Target::Exit,
        });
        let mut tree = execution(fixture::workflow(
            "empty",
            vec![
                main,
                fixture::command("seed", "true"),
                each_fanout(&["work"]),
                fixture::command("work", "true"),
            ],
        ));
        let mut ids = id_source();
        let seed = next_leaf(
            tree.start_root(&mut ids, &mut definition_id_source(), 1.)
                .unwrap()
                .decision,
        );
        tree.record_pending_result(
            &seed.node_execution_id,
            None,
            Some(fixture::values(0)),
            None,
            None,
            1.1,
        );
        // When
        let result = tree.complete_test_leaf(&seed.node_execution_id, &mut ids, 2.);
        // Then
        assert_eq!(
            tree.node_executions()
                .iter()
                .filter(|n| n.node_name == "review_files"
                    && n.status == RuntimeNodeExecutionStatus::Completed)
                .count(),
            limit.unwrap_or(1000) as usize
        );
        if limit.is_some() {
            result.unwrap();
            assert_eq!(*tree.state(), RuntimeExecutionState::Completed);
        } else {
            assert_eq!(
                result.unwrap_err(),
                WorkflowError::validation(
                    "fanout without children to run completed 1000 times in a row"
                )
            );
        }
    }
}

#[test]
fn test_並列実行_共有する行き先を各子の実行の中で一度ずつ開始する() {
    use crate::domain::workflow::{Next, SequenceChild, Target};
    // Given
    let seq = |name, child: &str| {
        fixture::sequence(
            name,
            vec![
                SequenceChild {
                    approval: false,
                    isolated: false,
                    name: child.into(),
                    inputs: vec![],
                    lifetime: None,
                    loop_guard: None,
                    next: Next::To(Target::Node("cleanup".into())),
                },
                SequenceChild {
                    name: "cleanup".into(),
                    approval: false,
                    isolated: false,
                    inputs: vec![],
                    lifetime: None,
                    loop_guard: None,
                    next: Next::To(Target::Exit),
                },
            ],
        )
    };
    let mut tree = execution(fixture::workflow(
        "shared",
        vec![
            fixture::seeded_sequence("review_files"),
            fixture::command("seed", "true"),
            each_fanout(&["review", "test"]),
            seq("review", "a"),
            seq("test", "b"),
            fixture::command("a", "true"),
            fixture::command("b", "true"),
            fixture::command("cleanup", "true"),
        ],
    ));
    let mut ids = id_source();
    // When
    let ExecutionAdvanceDecision::StartNodes(starts) = tree.start_seeded(1, &mut ids).decision
    else {
        panic!()
    };
    assert_eq!(starts.len(), 2);
    for start in starts {
        let NodeStart::Leaf(leaf) = start else {
            panic!()
        };
        let cleanup = next_leaf(finish_leaf(&mut tree, &leaf, None, &mut ids).decision);
        assert_eq!(cleanup.node_name, "cleanup#0");
        assert_eq!(
            tree.node_execution(&cleanup.node_execution_id)
                .unwrap()
                .parent,
            tree.node_execution(&leaf.node_execution_id).unwrap().parent
        );
        finish_leaf(&mut tree, &cleanup, None, &mut ids);
    }
    // Then
    let nodes = tree.node_executions();
    let cleanups = nodes
        .iter()
        .filter(|n| n.node_name == "cleanup#0")
        .collect::<Vec<_>>();
    assert_eq!(cleanups.len(), 2);
    assert_ne!(cleanups[0].definition_id, cleanups[1].definition_id);
    for name in ["review#0", "test#0"] {
        let id = execution_id_of(&tree, name);
        assert_eq!(
            cleanups
                .iter()
                .filter(|c| c.parent.as_ref().unwrap().parent_id == id)
                .count(),
            1
        );
    }
    assert_eq!(*tree.state(), RuntimeExecutionState::Completed);
}

#[test]
fn test_空の並列実行_承認を待つ完了は上限に達していても数えない() {
    // Given
    let fan = each_fanout(&["work"]);
    let mut main = fixture::seeded_sequence("review_files");
    let NodeKind::Sequence(seq) = &mut main.kind else {
        unreachable!()
    };
    seq.children[1].approval = true;
    let mut tree = execution(fixture::workflow(
        "approval",
        vec![
            main,
            fixture::command("seed", "true"),
            fan,
            fixture::command("work", "true"),
        ],
    ));
    let mut ids = id_source();
    let seed = next_leaf(
        tree.start_root(&mut ids, &mut new_definition_id, 1.)
            .unwrap()
            .decision,
    );
    tree.record_pending_result(
        &seed.node_execution_id,
        None,
        Some(fixture::values(0)),
        None,
        None,
        1.1,
    );
    tree.consecutive_empty_fanouts = 1000;
    let mut replayed = tree.clone();
    // When
    let advance = tree
        .complete_test_leaf(&seed.node_execution_id, &mut ids, 2.)
        .unwrap();
    replay_fanout_progress(&mut replayed, &advance.facts);
    // Then
    let id = execution_id_of(&tree, "review_files");
    assert_eq!(
        replayed.node_execution(&id).unwrap().status,
        RuntimeNodeExecutionStatus::WaitingApproval
    );
    assert_eq!(replayed.consecutive_empty_fanouts, 1000);
    assert_eq!(
        tree.node_execution(&id).unwrap().status,
        RuntimeNodeExecutionStatus::WaitingApproval
    );
    // When
    tree.apply_approval(&id, None, &mut ids, &mut new_definition_id, 3.)
        .unwrap();
    // Then
    assert_eq!(
        tree.node_execution(&id).unwrap().status,
        RuntimeNodeExecutionStatus::Completed
    );
    assert_eq!(tree.consecutive_empty_fanouts, 1000);
}

#[test]
fn test_空の並列実行_隔離準備の途中で別の子が始まってもその後の完了を数える() {
    use crate::domain::workflow::{FanoutChild, ValueRef};
    // Given
    let fan = each_fanout(&["work"]);
    let mut parallel = fixture::fanout(
        "parallel",
        vec![
            FanoutChild {
                isolated: true,
                inputs: vec![("list".into(), ValueRef::new("list"))],
                ..FanoutChild::reference("review_files")
            },
            FanoutChild::reference("other"),
        ],
    );
    parallel.input = fan.input.clone();
    let mut live = execution(fixture::workflow(
        "parallel",
        vec![
            fixture::seeded_sequence("parallel"),
            fixture::command("seed", "true"),
            parallel,
            fan,
            fixture::command("work", "true"),
            fixture::command("other", "true"),
        ],
    ));
    live.runtime.repository_root = Some("/repo".into());
    live.runtime.worktree_path = "/repo".into();
    let mut ids = id_source();
    let seed = next_leaf(
        live.start_root(&mut ids, &mut new_definition_id, 1.)
            .unwrap()
            .decision,
    );
    live.record_pending_result(
        &seed.node_execution_id,
        None,
        Some(fixture::values(0)),
        None,
        None,
        1.1,
    );
    let mut replayed = live.clone();
    // When
    let started = live
        .complete_test_leaf(&seed.node_execution_id, &mut ids, 2.)
        .unwrap();
    replay_fanout_progress(&mut replayed, &started.facts);
    let id = execution_id_of(&live, "review_files");
    let prepared = live
        .start_prepared_composite(&id, &mut ids, &mut new_definition_id, 3.)
        .unwrap();
    replay_fanout_progress(&mut replayed, &prepared.facts);

    // Then
    assert_eq!(
        started_names(&started.facts),
        ["parallel", "review_files", "other"]
    );
    for tree in [&live, &replayed] {
        assert_eq!(
            tree.node_execution(&id).unwrap().status,
            RuntimeNodeExecutionStatus::Completed
        );
        assert_eq!(tree.consecutive_empty_fanouts, 1);
    }
}

#[test]
fn test_会話の引き継ぎ_別の親のsingletonだけを引き継ぐ() {
    use crate::domain::workflow::{Next, SequenceChild, SessionLifetime::*, Target};
    for (previous, current, inherit) in [
        (Singleton, Singleton, true),
        (Transient, Singleton, false),
        (Scoped, Singleton, false),
        (Scoped, Scoped, false),
        (Singleton, Scoped, false),
    ] {
        // Given
        let child = |name: &str, lifetime, next| SequenceChild {
            name: name.into(),
            lifetime,
            next: Next::To(next),
            approval: false,
            isolated: false,
            inputs: vec![],
            loop_guard: None,
        };
        let mut tree = execution(fixture::workflow(
            "shared",
            vec![
                fixture::sequence(
                    "main",
                    vec![
                        child("first", None, Target::Node("second".into())),
                        child("second", None, Target::Exit),
                    ],
                ),
                fixture::sequence("first", vec![child("agent", Some(previous), Target::Exit)]),
                fixture::sequence("second", vec![child("agent", Some(current), Target::Exit)]),
                fixture::codex_session("agent"),
            ],
        ));
        let mut ids = id_source();
        let first = next_leaf(
            tree.start_root(&mut ids, &mut new_definition_id, 1.)
                .unwrap()
                .decision,
        );
        tree.attach_node_session(first.node_execution_id(), "shared".into(), 2.)
            .unwrap();
        tree.record_node_completion_signal(
            first.node_execution_id(),
            NodeCompletionSignal::Submit,
            3.,
        );
        // When
        let next = next_leaf(
            tree.record_provider_stop(
                first.node_execution_id(),
                conversation_after_stop("shared"),
                &mut ids,
                &mut new_definition_id,
                4.,
            )
            .unwrap()
            .advance
            .unwrap(),
        );
        // Then
        assert_eq!(
            tree.inheritance_source(next.node_execution_id())
                .map(|node| &node.id),
            inherit.then_some(first.node_execution_id()),
            "{previous:?} {current:?}"
        );
    }
}

fn sequence_entry(
    name: &str,
    next: crate::domain::workflow::Target,
) -> crate::domain::workflow::SequenceChild {
    crate::domain::workflow::SequenceChild {
        name: name.into(),
        next: crate::domain::workflow::Next::To(next),
        inputs: vec![],
        approval: false,
        isolated: false,
        lifetime: None,
        loop_guard: None,
    }
}

#[test]
fn test_共有するcommand_親ごとに隔離と承認を決める() {
    use crate::domain::workflow::Target;
    // Given
    let mut isolated = sequence_entry("job", Target::Exit);
    isolated.isolated = true;
    let mut approved = sequence_entry("job", Target::Exit);
    approved.approval = true;
    let mut tree = execution(fixture::workflow(
        "shared",
        vec![
            fixture::sequence(
                "main",
                vec![
                    sequence_entry("first", Target::Node("second".into())),
                    sequence_entry("second", Target::Exit),
                ],
            ),
            fixture::sequence("first", vec![isolated]),
            fixture::sequence("second", vec![approved]),
            fixture::command("job", "echo"),
        ],
    ));
    tree.runtime.repository_root = Some("/repo".into());
    tree.runtime.worktree_path = "/repo".into();
    let mut ids = id_source();
    // When
    let first = next_leaf(
        tree.start_root(&mut ids, &mut new_definition_id, 1.)
            .unwrap()
            .decision,
    );
    let mut finish = |leaf: &LeafStart, timestamp| {
        tree.apply_command_output(
            leaf.node_execution_id(),
            "done".into(),
            WorkflowValue::Object(Default::default()),
            None,
            &mut ids,
            &mut new_definition_id,
            timestamp,
        )
        .unwrap()
        .advance
    };
    let second = next_leaf(finish(&first, 2.).unwrap());
    let advance = finish(&second, 3.);
    // Then
    assert!(advance.is_none());
    let a = tree.node_execution(first.node_execution_id()).unwrap();
    let b = tree.node_execution(second.node_execution_id()).unwrap();
    assert_eq!(a.definition_id, b.definition_id);
    assert!(a.inheritance.own_worktree().is_some());
    assert!(b.inheritance.own_worktree().is_none());
    assert_eq!(a.status, RuntimeNodeExecutionStatus::Completed);
    assert_eq!(b.status, RuntimeNodeExecutionStatus::WaitingApproval);
}

#[test]
fn test_開始と再生_親の子にない定義を拒否する() {
    // Given
    let mut tree = execution(fixture::placed(
        fixture::workflow(
            "test",
            vec![
                fixture::codex_session("main"),
                fixture::codex_session("outside"),
            ],
        ),
        false,
        false,
    ));
    let mut ids = id_source();
    tree.start_root(&mut ids, &mut new_definition_id, 1.)
        .unwrap();
    let parent = Some(ExecutionParentRef::sequence_child(execution_id_of(
        &tree, "outer",
    )));
    let wf = tree.workflow_definition().unwrap();
    let node = wf
        .node(&wf.ids_by_display_name("outside")[0])
        .unwrap()
        .clone();
    let mut facts = Vec::new();
    // When
    let start = tree.push_started_node(
        &node,
        1,
        parent.clone(),
        ids(),
        ConversationInheritanceRequest::Inherit,
        2.,
        &mut facts,
    );
    let replay = tree.replay_node_started(
        &ids(),
        &node.id,
        &node.name,
        node.kind_name(),
        1,
        parent,
        Default::default(),
        None,
        2.,
    );
    // Then
    assert_eq!(
        start.unwrap_err(),
        WorkflowError::invalid_state(format!(
            "definition {} is not a child of its parent",
            node.id
        ))
    );
    assert!(facts.is_empty());
    assert_eq!(
        replay.unwrap_err(),
        "node_started was rejected: DefinitionMismatch"
    );
}

#[test]
fn test_共有する空のfanout_承認を待たない呼び出しだけ数える() {
    use crate::domain::workflow::Target;
    // Given
    let branch = |name: &str, approval| {
        let mut branch = fixture::seeded_sequence("review_files");
        branch.name = name.into();
        let NodeKind::Sequence(seq) = &mut branch.kind else {
            unreachable!()
        };
        seq.children[1].approval = approval;
        branch
    };
    let mut tree = execution(fixture::workflow(
        "empty",
        vec![
            fixture::sequence(
                "main",
                vec![
                    sequence_entry("first", Target::Node("second".into())),
                    sequence_entry("second", Target::Exit),
                ],
            ),
            branch("first", true),
            branch("second", false),
            fixture::command("seed", "echo"),
            each_fanout(&["work"]),
            fixture::command("work", "echo"),
        ],
    ));
    let mut ids = id_source();
    let first = next_leaf(
        tree.start_root(&mut ids, &mut new_definition_id, 1.)
            .unwrap()
            .decision,
    );
    // When
    finish_leaf(&mut tree, &first, Some(fixture::values(0)), &mut ids);
    let waiting = tree.consecutive_empty_fanouts;
    let id = execution_id_of(&tree, "review_files");
    let advance = tree
        .apply_approval(&id, None, &mut ids, &mut new_definition_id, 4.)
        .unwrap();
    let second = next_leaf(advance.decision);
    finish_leaf(&mut tree, &second, Some(fixture::values(0)), &mut ids);
    // Then
    assert_eq!(waiting, 0);
    assert_eq!(tree.consecutive_empty_fanouts, 1);
}

#[test]
fn test_会話の引き継ぎ_間のtransientを飛ばしsingletonを引き継ぐ() {
    use crate::domain::workflow::{SessionLifetime::*, Target};
    // Given
    let branch = |name, lifetime| {
        let mut child = sequence_entry("agent", Target::Exit);
        child.lifetime = Some(lifetime);
        fixture::sequence(name, vec![child])
    };
    let mut tree = execution(fixture::workflow(
        "shared",
        vec![
            fixture::sequence(
                "main",
                vec![
                    sequence_entry("first", Target::Node("middle".into())),
                    sequence_entry("middle", Target::Node("last".into())),
                    sequence_entry("last", Target::Exit),
                ],
            ),
            branch("first", Singleton),
            branch("middle", Transient),
            branch("last", Singleton),
            fixture::codex_session("agent"),
        ],
    ));
    let mut ids = id_source();
    let mut leaf = next_leaf(
        tree.start_root(&mut ids, &mut new_definition_id, 1.)
            .unwrap()
            .decision,
    );
    let first = leaf.node_execution_id().clone();
    // When
    for (session, time) in [("shared", 2.), ("other", 5.)] {
        tree.attach_node_session(leaf.node_execution_id(), session.into(), time)
            .unwrap();
        tree.record_node_completion_signal(
            leaf.node_execution_id(),
            NodeCompletionSignal::Submit,
            time + 1.,
        );
        leaf = next_leaf(
            tree.record_provider_stop(
                leaf.node_execution_id(),
                conversation_after_stop(session),
                &mut ids,
                &mut new_definition_id,
                time + 2.,
            )
            .unwrap()
            .advance
            .unwrap(),
        );
    }
    // Then
    assert_eq!(
        tree.inheritance_source(leaf.node_execution_id())
            .unwrap()
            .id,
        first
    );
}
