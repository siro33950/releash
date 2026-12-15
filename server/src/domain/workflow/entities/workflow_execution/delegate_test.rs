use super::*;
use crate::domain::workflow::entities::workflow_execution::test_helpers::definition_fixture as fixture;

use crate::domain::workflow::services::test_helpers::execution_id as test_execution_id;
use crate::domain::workflow::{
    CommandSpec, NodeCompletion, NodeDefinition, NodeKind, Predicate, SessionDelegate, SessionSpec,
    WorkflowDefinitionContent,
};

fn fixture(
    when: &str,
    max_iterations: u32,
    approval: bool,
) -> (
    ExecutionTree,
    impl FnMut() -> NodeExecutionId,
    NodeExecutionId,
) {
    let parent = NodeDefinition {
        name: "main".into(),
        kind: NodeKind::Session(SessionSpec::default()),
        artifact: Some("result".into()),
        completion: NodeCompletion {
            require: approval.then_some(crate::domain::workflow::CompletionRequirement::Approval),
            delegate: Some(SessionDelegate {
                child: "verify".into(),
                inputs: Vec::new(),
                when: Predicate::Ref(when.into()),
                max_iterations,
            }),
        },
        ..Default::default()
    };
    let child = NodeDefinition {
        name: "verify".into(),
        kind: NodeKind::Command(CommandSpec {
            command: "check".into(),
            env: Default::default(),
        }),
        ..Default::default()
    };
    let mut execution = ExecutionTree::restore_runtime(ExecutionTreeRestore {
        id: "tree".into(),
        ..ExecutionTreeRestore::started(
            "tree".into(),
            WorkflowDefinitionContent {
                name: "delegate".into(),
                entry: "main".into(),
                nodes: vec![parent, child],
                ..Default::default()
            }
            .load(&mut super::test_helpers::new_definition_id)
            .unwrap(),
        )
    });
    let mut n = 0;
    let mut ids = move || {
        n += 1;
        NodeExecutionId::new(format!("node-{n}")).unwrap()
    };
    execution.start_root(&mut ids, &mut crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id, 1.0).unwrap();
    let parent = execution.node_executions()[0].id.clone();
    execution
        .attach_node_session(&parent, "agent-session".into(), 1.0)
        .unwrap();
    (execution, ids, parent)
}

fn submit(
    execution: &mut ExecutionTree,
    parent: &NodeExecutionId,
    value: WorkflowValue,
    ids: &mut dyn FnMut() -> NodeExecutionId,
) -> AppliedNodeCompletionHandshake {
    assert_eq!(
        execution.record_node_completion_signal(parent, NodeCompletionSignal::Submit, 2.0),
        TransitionOutcome::Applied
    );
    execution
        .apply_submitted_output(
            execution.node_execution(parent).unwrap().node_name.clone(),
            parent,
            1,
            Some("agent-session".into()),
            "result".into(),
            value,
            None,
            2.0,
        )
        .unwrap();
    execution
        .apply_node_completion_handshake(parent, ids, &mut crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id, 2.0)
        .unwrap()
}

fn stop(
    execution: &mut ExecutionTree,
    parent: &NodeExecutionId,
    ids: &mut dyn FnMut() -> NodeExecutionId,
) -> AppliedNodeCompletionHandshake {
    execution.record_node_completion_signal(parent, NodeCompletionSignal::Stop, 3.0);
    execution
        .apply_node_completion_handshake(parent, ids, &mut crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id, 3.0)
        .unwrap()
}

fn child_id(execution: &ExecutionTree, parent: &NodeExecutionId) -> NodeExecutionId {
    execution
        .node_executions
        .iter()
        .rev()
        .find(|node| {
            node.parent
                .as_ref()
                .is_some_and(|reference| reference.parent_id == parent)
        })
        .unwrap()
        .id
        .clone()
}

fn finish_child(
    execution: &mut ExecutionTree,
    parent: &NodeExecutionId,
    value: WorkflowValue,
    ids: &mut dyn FnMut() -> NodeExecutionId,
) -> AppliedAdvance {
    let id = child_id(execution, parent);
    assert_eq!(
        execution.record_pending_result(&id, None, Some(value), None, None, 4.0),
        TransitionOutcome::Applied
    );
    execution.complete_test_leaf(&id, ids, 4.0).unwrap()
}

#[test]
fn test_delegate_親の複数回再開とchild再試行後も最新の親へ一度だけ結果を渡す() {
    let (mut execution, mut ids, parent) = fixture("child.passed", 2, false);
    submit(
        &mut execution,
        &parent,
        WorkflowValue::Object([("round".into(), WorkflowValue::Integer(1_i64.into()))].into()),
        &mut ids,
    );
    stop(&mut execution, &parent, &mut ids);
    let child = child_id(&execution, &parent);
    let original_path = execution
        .execution_worktree_path(&child)
        .unwrap()
        .to_string();
    let mut current = parent.clone();
    for timestamp in [5.0, 6.0] {
        current = execution
            .restart_node_attempt_at(
                &current,
                ids(),
                crate::domain::workflow::value_objects::ConversationInheritanceRequest::Inherit,
                timestamp,
            )
            .unwrap()
            .unwrap()
            .attempt
            .id;
    }
    let retried = execution
        .restart_node_attempt_at(
            &child,
            ids(),
            crate::domain::workflow::value_objects::ConversationInheritanceRequest::Inherit,
            7.0,
        )
        .unwrap()
        .unwrap()
        .attempt
        .id;
    assert_eq!(
        execution
            .node_execution(&retried)
            .unwrap()
            .parent
            .as_ref()
            .unwrap()
            .parent_id,
        parent
    );
    assert_eq!(
        execution.execution_worktree_path(&retried),
        Some(original_path.as_str())
    );
    execution.record_pending_result(
        &retried,
        None,
        Some(WorkflowValue::Object(
            [("passed".into(), WorkflowValue::Boolean(false))].into(),
        )),
        None,
        None,
        8.0,
    );
    execution
        .complete_test_leaf(&retried, &mut ids, 8.0)
        .unwrap();
    let injection = execution.pending_delegate_injection(&current).unwrap();
    assert_eq!(injection.child_execution_id, retried);
    assert_eq!(execution.delegates[&current].iterations, 1);
    assert!(execution.pending_delegate_injection(&parent).is_none());
    assert!(execution
        .record_delegate_injected(&injection, 9.0)
        .unwrap()
        .is_some());
    assert!(execution
        .record_delegate_injected(&injection, 9.0)
        .unwrap()
        .is_none());
}

#[test]
fn test_delegate_親の述語が真ならchildを起こさず二信号で完了する() {
    // Given
    let (mut execution, mut ids, parent) = fixture("done", 2, false);
    // When
    let submitted = submit(
        &mut execution,
        &parent,
        WorkflowValue::Object([("done".into(), WorkflowValue::Boolean(true))].into()),
        &mut ids,
    );
    // Then
    assert!(submitted.advance.is_none());
    assert_eq!(execution.node_executions.len(), 1);
    assert_eq!(
        execution.node_execution(&parent).unwrap().artifact,
        Some(WorkflowValue::Object(
            [
                ("done".into(), WorkflowValue::Boolean(true)),
                ("child".into(), WorkflowValue::Null)
            ]
            .into()
        ))
    );
    stop(&mut execution, &parent, &mut ids);
    assert_eq!(
        execution.node_execution(&parent).unwrap().status,
        RuntimeNodeExecutionStatus::Completed
    );
}

#[test]
fn test_delegate_再開後のchild完了は最新の親を承認待ちにする() {
    // Given
    let (mut execution, mut ids, parent) = fixture("child.passed", 2, true);
    submit(
        &mut execution,
        &parent,
        WorkflowValue::Object([("round".into(), WorkflowValue::Integer(1_i64.into()))].into()),
        &mut ids,
    );
    stop(&mut execution, &parent, &mut ids);
    let next = execution
        .restart_node_attempt_at(
            &parent,
            ids(),
            crate::domain::workflow::value_objects::ConversationInheritanceRequest::Inherit,
            5.0,
        )
        .unwrap()
        .unwrap()
        .attempt
        .id;
    finish_child(
        &mut execution,
        &parent,
        WorkflowValue::Object([("passed".into(), WorkflowValue::Boolean(true))].into()),
        &mut ids,
    );
    // When / Then
    assert_eq!(
        execution.node_execution(&next).unwrap().status,
        RuntimeNodeExecutionStatus::WaitingApproval
    );
    assert_eq!(
        execution
            .node_execution(&parent)
            .unwrap()
            .superseded_by
            .as_ref(),
        Some(&next)
    );
    assert!(execution.pending_delegate_injections().is_empty());
}

#[test]
fn test_delegate_提出で発火し同じsessionで再提出し上限後は最後の結果を保持する() {
    // Given
    let (mut execution, mut ids, parent) = fixture("child.passed", 2, false);
    // When
    for attempt in 1..=2 {
        let submitted = submit(
            &mut execution,
            &parent,
            WorkflowValue::Object(
                [(
                    "round".into(),
                    WorkflowValue::Integer(i64::from(attempt).into()),
                )]
                .into(),
            ),
            &mut ids,
        );
        assert!(matches!(
            submitted.advance,
            Some(ExecutionAdvanceDecision::StartNodes(_))
        ));
        let child = execution
            .node_execution(&child_id(&execution, &parent))
            .unwrap();
        assert_eq!(child.attempt, attempt);
        assert_eq!(
            child.parent,
            Some(ExecutionParentRef::delegate_child(parent.clone()))
        );
        assert_eq!(
            execution
                .node_execution(&parent)
                .unwrap()
                .artifact
                .as_ref()
                .unwrap()
                .get("child")
                .cloned()
                .unwrap(),
            WorkflowValue::Null
        );
        stop(&mut execution, &parent, &mut ids);
        finish_child(
            &mut execution,
            &parent,
            WorkflowValue::Object(
                [
                    ("passed".into(), WorkflowValue::Boolean(false)),
                    (
                        "round".into(),
                        WorkflowValue::Integer(i64::from(attempt).into()),
                    ),
                ]
                .into(),
            ),
            &mut ids,
        );
        let injection = execution.pending_delegate_injection(&parent).unwrap();
        assert!(execution
            .record_delegate_injected(&injection, 5.0)
            .unwrap()
            .is_some());
        assert!(execution
            .record_delegate_injected(&injection, 5.0)
            .unwrap()
            .is_none());
        let node = execution.node_execution(&parent).unwrap();
        assert_eq!(node.status, RuntimeNodeExecutionStatus::Running);
        assert_eq!(node.attempt, 1);
        assert_eq!(execution.connected_session(&node.id), Some("agent-session"));
    }
    submit(
        &mut execution,
        &parent,
        WorkflowValue::Object([("round".into(), WorkflowValue::Integer(3_i64.into()))].into()),
        &mut ids,
    );
    stop(&mut execution, &parent, &mut ids);
    // Then
    assert_eq!(execution.node_executions.len(), 3);
    let node = execution.node_execution(&parent).unwrap();
    assert_eq!(node.status, RuntimeNodeExecutionStatus::Completed);
    assert_eq!(
        node.artifact
            .as_ref()
            .unwrap()
            .get("child")
            .cloned()
            .unwrap(),
        WorkflowValue::Object(
            [
                ("passed".into(), WorkflowValue::Boolean(false)),
                ("round".into(), WorkflowValue::Integer(2_i64.into()))
            ]
            .into()
        )
    );
}

#[test]
fn test_delegate_上限後の提出は最後のchild結果でsequenceのgive_upへ進む() {
    // Given
    let workflow: WorkflowDefinitionContent = {
        use crate::domain::workflow::*;
        WorkflowDefinitionContent {
            schemas: [
                (
                    "result".into(),
                    SchemaDef::Object {
                        properties: [
                            ("round".into(), SchemaDef::Integer),
                            ("passed".into(), SchemaDef::Boolean),
                        ]
                        .into(),
                        required: ["round".into()].into(),
                    },
                ),
                (
                    "verdict".into(),
                    SchemaDef::Object {
                        properties: [
                            ("passed".into(), SchemaDef::Boolean),
                            ("round".into(), SchemaDef::Integer),
                        ]
                        .into(),
                        required: ["passed".into(), "round".into()].into(),
                    },
                ),
            ]
            .into(),
            ..fixture::workflow(
                "delegate-routing",
                vec![
                    fixture::sequence(
                        "main",
                        vec![
                            ChildEntry {
                                rules: Some(vec![Rule::When {
                                    on: Predicate::Ref("child.passed".into()),
                                    then: "done".into(),
                                    next: "give_up".into(),
                                }]),
                                ..ChildEntry::reference("implement")
                            },
                            ChildEntry {
                                rules: Some(vec![]),
                                ..ChildEntry::reference("done")
                            },
                            ChildEntry::reference("give_up"),
                        ],
                    ),
                    NodeDefinition {
                        name: "implement".into(),
                        kind: NodeKind::Session(SessionSpec {
                            provider: crate::domain::provider_lifecycle::ProviderKind::Codex,
                            facets: FacetRefs {
                                instruction: Some("implement".into()),
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                        artifact: Some("result".into()),
                        completion: NodeCompletion {
                            delegate: Some(SessionDelegate {
                                child: "verify".into(),
                                inputs: vec![],
                                when: Predicate::Ref("child.passed".into()),
                                max_iterations: 2,
                            }),
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    NodeDefinition {
                        artifact: Some("verdict".into()),
                        ..fixture::command("verify", "check")
                    },
                    fixture::command("done", "done"),
                    fixture::command("give_up", "give_up"),
                ],
            )
        }
    };
    let mut execution = ExecutionTree::restore_runtime(ExecutionTreeRestore::started(
        "tree".into(),
        workflow
            .load(&mut super::test_helpers::new_definition_id)
            .unwrap(),
    ));
    let mut index = 0;
    let mut ids = || {
        index += 1;
        NodeExecutionId::new(format!("node-{index}")).unwrap()
    };
    execution.start_root(&mut ids, &mut crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id, 1.0).unwrap();
    let parent = execution.node_executions.last().unwrap().id.clone();
    execution
        .attach_node_session(&parent, "agent-session".into(), 1.0)
        .unwrap();
    for round in 1..=2 {
        submit(
            &mut execution,
            &parent,
            WorkflowValue::Object(
                [(
                    "round".into(),
                    WorkflowValue::Integer(i64::from(round).into()),
                )]
                .into(),
            ),
            &mut ids,
        );
        stop(&mut execution, &parent, &mut ids);
        finish_child(
            &mut execution,
            &parent,
            WorkflowValue::Object(
                [
                    ("passed".into(), WorkflowValue::Boolean(false)),
                    (
                        "round".into(),
                        WorkflowValue::Integer(i64::from(round).into()),
                    ),
                ]
                .into(),
            ),
            &mut ids,
        );
        let injection = execution.pending_delegate_injection(&parent).unwrap();
        execution.record_delegate_injected(&injection, 5.0).unwrap();
    }

    // When
    let submitted = submit(
        &mut execution,
        &parent,
        WorkflowValue::Object([("round".into(), WorkflowValue::Integer(3_i64.into()))].into()),
        &mut ids,
    );
    let stopped = stop(&mut execution, &parent, &mut ids);

    // Then
    assert!(submitted.advance.is_none());
    let Some(ExecutionAdvanceDecision::StartNodes(starts)) = stopped.advance else {
        panic!("上限後は Sequence の後続 Node が起動する");
    };
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0].node_name(), "give_up");
    assert_eq!(
        execution
            .node_executions
            .iter()
            .filter(|node| node.node_name == "verify")
            .count(),
        2
    );
    assert!(!execution
        .node_executions
        .iter()
        .any(|node| node.node_name == "done"));
    let parent = execution.node_execution(&parent).unwrap();
    assert_eq!(parent.status, RuntimeNodeExecutionStatus::Completed);
    assert_eq!(
        parent
            .artifact
            .as_ref()
            .unwrap()
            .get("child")
            .cloned()
            .unwrap(),
        WorkflowValue::Object(
            [
                ("passed".into(), WorkflowValue::Boolean(false)),
                ("round".into(), WorkflowValue::Integer(2_i64.into()))
            ]
            .into()
        )
    );
    assert_eq!(
        execution.node_executions.last().unwrap().status,
        RuntimeNodeExecutionStatus::Running
    );
}

#[test]
fn test_delegate_childの成功はstopを待ち承認条件と併記できる() {
    // Given
    let (mut execution, mut ids, parent) = fixture("child.passed", 2, true);
    submit(
        &mut execution,
        &parent,
        WorkflowValue::empty_object(),
        &mut ids,
    );
    // When
    finish_child(
        &mut execution,
        &parent,
        WorkflowValue::Object([("passed".into(), WorkflowValue::Boolean(true))].into()),
        &mut ids,
    );
    // Then
    assert_eq!(
        execution.node_execution(&parent).unwrap().status,
        RuntimeNodeExecutionStatus::Running
    );
    assert!(execution.pending_delegate_injection(&parent).is_none());
    stop(&mut execution, &parent, &mut ids);
    assert_eq!(
        execution.node_execution(&parent).unwrap().status,
        RuntimeNodeExecutionStatus::WaitingApproval
    );
    assert_eq!(
        execution
            .node_execution(&parent)
            .unwrap()
            .artifact
            .as_ref()
            .unwrap()
            .get("child")
            .cloned()
            .unwrap(),
        WorkflowValue::Object([("passed".into(), WorkflowValue::Boolean(true))].into())
    );
    execution.apply_approval(&parent, None, &mut ids, &mut crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id, 5.0).unwrap();
    assert_eq!(
        execution.node_execution(&parent).unwrap().status,
        RuntimeNodeExecutionStatus::Completed
    );
}

#[test]
fn test_delegate_注入前の中断は結果を再利用し注入後の中断は再注入しない() {
    // Given
    let (mut execution, mut ids, parent) = fixture("child.passed", 2, false);
    submit(
        &mut execution,
        &parent,
        WorkflowValue::empty_object(),
        &mut ids,
    );
    stop(&mut execution, &parent, &mut ids);
    finish_child(
        &mut execution,
        &parent,
        WorkflowValue::Object([("passed".into(), WorkflowValue::Boolean(false))].into()),
        &mut ids,
    );
    // When
    assert!(execution.pending_delegate_injection(&parent).is_some());
    let injection = execution.pending_delegate_injection(&parent).unwrap();
    execution.record_delegate_injected(&injection, 7.0).unwrap();

    // Then
    assert!(execution.pending_delegate_injection(&parent).is_none());
    assert_eq!(execution.node_executions.len(), 2);
    assert_eq!(
        execution
            .node_execution(&child_id(&execution, &parent))
            .unwrap()
            .status,
        RuntimeNodeExecutionStatus::Completed
    );
}

#[test]
fn test_delegate_inputsは親の最新提出と前回childとrequestから起動ごとに解決する() {
    let (mut execution, mut ids) = execution_from_definition({
        use crate::domain::workflow::*;
        WorkflowDefinitionContent {
            schemas: [
                (
                    "result".into(),
                    SchemaDef::Object {
                        properties: [("round".into(), SchemaDef::Integer)].into(),
                        required: ["round".into()].into(),
                    },
                ),
                (
                    "verdict".into(),
                    SchemaDef::Object {
                        properties: [
                            ("round".into(), SchemaDef::Integer),
                            ("passed".into(), SchemaDef::Boolean),
                        ]
                        .into(),
                        required: ["passed".into()].into(),
                    },
                ),
            ]
            .into(),
            ..fixture::workflow(
                "delegate",
                vec![
                    NodeDefinition {
                        name: "main".into(),
                        kind: NodeKind::Session(SessionSpec {
                            provider: crate::domain::provider_lifecycle::ProviderKind::Codex,
                            facets: FacetRefs {
                                instruction: Some("implement".into()),
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                        artifact: Some("result".into()),
                        completion: NodeCompletion {
                            delegate: Some(SessionDelegate {
                                child: "verify".into(),
                                inputs: vec![
                                    (
                                        "current".into(),
                                        crate::domain::workflow::value_objects::InputSourceRef::new(
                                            "main.round",
                                        ),
                                    ),
                                    (
                                        "previous".into(),
                                        crate::domain::workflow::value_objects::InputSourceRef::new(
                                            "main.child",
                                        ),
                                    ),
                                    (
                                        "goal".into(),
                                        crate::domain::workflow::value_objects::InputSourceRef::new(
                                            "request",
                                        ),
                                    ),
                                ],
                                when: Predicate::Ref("child.passed".into()),
                                max_iterations: 3,
                            }),
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    NodeDefinition {
                        artifact: Some("verdict".into()),
                        input: vec![
                            InputParam {
                                name: "current".into(),
                                contract: None,
                            },
                            InputParam {
                                name: "previous".into(),
                                contract: None,
                            },
                            InputParam {
                                name: "goal".into(),
                                contract: None,
                            },
                        ],
                        ..fixture::command("verify", "check")
                    },
                ],
            )
        }
    });
    execution.runtime.request = Some("user request".into());
    let parent = execution.node_executions()[0].id.clone();
    execution
        .attach_node_session(&parent, "agent-session".into(), 1.0)
        .unwrap();
    for round in 1..=2 {
        // When
        submit(
            &mut execution,
            &parent,
            WorkflowValue::Object(
                [(
                    "round".into(),
                    WorkflowValue::Integer(i64::from(round).into()),
                )]
                .into(),
            ),
            &mut ids,
        );
        let id = child_id(&execution, &parent);
        let child = execution.leaf_start_for(&id).unwrap();
        let values: HashMap<_, _> = child.bindings.into_iter().collect();
        // Then
        assert_eq!(
            values["current"],
            WorkflowValue::Integer(i64::from(round).into())
        );
        assert_eq!(values["goal"], WorkflowValue::String("user request".into()));
        assert_eq!(
            values["previous"],
            if round == 1 {
                WorkflowValue::Null
            } else {
                WorkflowValue::Object(
                    [
                        ("passed".into(), WorkflowValue::Boolean(false)),
                        ("round".into(), WorkflowValue::Integer(1_i64.into())),
                    ]
                    .into(),
                )
            }
        );
        stop(&mut execution, &parent, &mut ids);
        finish_child(
            &mut execution,
            &parent,
            WorkflowValue::Object(
                [
                    ("passed".into(), WorkflowValue::Boolean(false)),
                    (
                        "round".into(),
                        WorkflowValue::Integer(i64::from(round).into()),
                    ),
                ]
                .into(),
            ),
            &mut ids,
        );
        let injection = execution.pending_delegate_injection(&parent).unwrap();
        execution.record_delegate_injected(&injection, 5.0).unwrap();
    }
}

#[test]
fn test_delegate_承認だけではchild待ちと未成立の続行を完了できない() {
    // Given
    let (mut execution, mut ids, parent) = fixture("child.passed", 2, true);
    submit(
        &mut execution,
        &parent,
        WorkflowValue::empty_object(),
        &mut ids,
    );
    stop(&mut execution, &parent, &mut ids);
    // When / Then
    assert!(execution.apply_approval(&parent, None, &mut ids, &mut crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id, 4.0).is_err());
    assert_eq!(
        execution.node_execution(&parent).unwrap().status,
        RuntimeNodeExecutionStatus::Running
    );
    finish_child(
        &mut execution,
        &parent,
        WorkflowValue::Object([("passed".into(), WorkflowValue::Boolean(false))].into()),
        &mut ids,
    );
    assert!(execution.apply_approval(&parent, None, &mut ids, &mut crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id, 5.0).is_err());
    let injection = execution.pending_delegate_injection(&parent).unwrap();
    execution.record_delegate_injected(&injection, 6.0).unwrap();
    assert!(execution.apply_approval(&parent, None, &mut ids, &mut crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id, 7.0).is_err());
    assert_eq!(
        execution.node_execution(&parent).unwrap().status,
        RuntimeNodeExecutionStatus::Running
    );
    assert_eq!(execution.node_executions.len(), 2);
}

fn execution_from_definition(
    workflow: WorkflowDefinitionContent,
) -> (ExecutionTree, impl FnMut() -> NodeExecutionId) {
    let errors = crate::domain::workflow::services::validation::validate_all(&workflow);
    assert!(errors.is_empty(), "{errors:?}");
    let mut execution = ExecutionTree::restore_runtime(ExecutionTreeRestore {
        id: "tree".into(),
        request: Some("specification".into()),
        ..ExecutionTreeRestore::started(
            "tree".into(),
            workflow
                .load(&mut super::test_helpers::new_definition_id)
                .unwrap(),
        )
    });
    let mut index = 0;
    let mut ids = move || {
        index += 1;
        NodeExecutionId::new(format!("node-{index}")).unwrap()
    };
    execution.start_root(&mut ids, &mut crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id, 1.0).unwrap();
    (execution, ids)
}

#[test]
fn test_delegate_合成子から親に配線したinputを初回と再発火のchildへ渡す() {
    // Given
    let (mut execution, mut ids) = execution_from_definition({
        use crate::domain::workflow::*;
        WorkflowDefinitionContent {
            schemas: [(
                "result".into(),
                SchemaDef::Object {
                    properties: [("done".into(), SchemaDef::Boolean)].into(),
                    required: ["done".into()].into(),
                },
            )]
            .into(),
            ..fixture::workflow(
                "delegate-input",
                vec![
                    fixture::sequence(
                        "main",
                        vec![ChildEntry {
                            inputs: vec![(
                                "spec".into(),
                                crate::domain::workflow::value_objects::InputSourceRef::new(
                                    "request",
                                ),
                            )],
                            ..ChildEntry::reference("implement")
                        }],
                    ),
                    NodeDefinition {
                        name: "implement".into(),
                        kind: NodeKind::Session(SessionSpec {
                            provider: crate::domain::provider_lifecycle::ProviderKind::Codex,
                            facets: FacetRefs {
                                instruction: Some("implement".into()),
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                        input: vec![InputParam {
                            name: "spec".into(),
                            contract: None,
                        }],
                        artifact: Some("result".into()),
                        completion: NodeCompletion {
                            delegate: Some(SessionDelegate {
                                child: "verify".into(),
                                inputs: vec![(
                                    "spec".into(),
                                    crate::domain::workflow::value_objects::InputSourceRef::new(
                                        "spec",
                                    ),
                                )],
                                when: Predicate::Ref("child.ok".into()),
                                max_iterations: 2,
                            }),
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    NodeDefinition {
                        input: vec![InputParam {
                            name: "spec".into(),
                            contract: None,
                        }],
                        ..fixture::command("verify", "check")
                    },
                ],
            )
        }
    });
    let parent = execution.node_executions.last().unwrap().id.clone();
    execution
        .attach_node_session(&parent, "agent-session".into(), 1.0)
        .unwrap();
    assert_eq!(
        execution.leaf_start_for(&parent).unwrap().bindings,
        vec![("spec".into(), WorkflowValue::String("specification".into()))]
    );
    for _ in 1..=2 {
        // When
        submit(
            &mut execution,
            &parent,
            WorkflowValue::Object([("done".into(), WorkflowValue::Boolean(false))].into()),
            &mut ids,
        );
        let child = child_id(&execution, &parent);
        // Then
        assert_eq!(
            execution.leaf_start_for(&child).unwrap().bindings,
            vec![("spec".into(), WorkflowValue::String("specification".into()))]
        );
        stop(&mut execution, &parent, &mut ids);
        finish_child(
            &mut execution,
            &parent,
            WorkflowValue::Object([("ok".into(), WorkflowValue::Boolean(false))].into()),
            &mut ids,
        );
        let injection = execution.pending_delegate_injection(&parent).unwrap();
        execution.record_delegate_injected(&injection, 5.0).unwrap();
    }
}

#[test]
fn test_delegate_下流配線は最後のchild結果を受け辺もその結果で分岐する() {
    // Given
    let (mut execution, mut ids) = execution_from_definition({
        use crate::domain::workflow::*;
        WorkflowDefinitionContent {
            schemas: [(
                "result".into(),
                SchemaDef::Object {
                    properties: [("done".into(), SchemaDef::Boolean)].into(),
                    required: ["done".into()].into(),
                },
            )]
            .into(),
            ..fixture::workflow(
                "delegate-downstream",
                vec![
                    fixture::sequence(
                        "main",
                        vec![
                            ChildEntry {
                                rules: Some(vec![Rule::When {
                                    on: Predicate::Ref("child.ok".into()),
                                    then: "done".into(),
                                    next: "failed".into(),
                                }]),
                                ..ChildEntry::reference("implement")
                            },
                            ChildEntry {
                                inputs: vec![(
                                    "verdict".into(),
                                    crate::domain::workflow::value_objects::InputSourceRef::new(
                                        "implement.child.ok",
                                    ),
                                )],
                                rules: Some(vec![]),
                                ..ChildEntry::reference("done")
                            },
                            ChildEntry::reference("failed"),
                        ],
                    ),
                    NodeDefinition {
                        name: "implement".into(),
                        kind: NodeKind::Session(SessionSpec {
                            provider: crate::domain::provider_lifecycle::ProviderKind::Codex,
                            facets: FacetRefs {
                                instruction: Some("implement".into()),
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                        artifact: Some("result".into()),
                        completion: NodeCompletion {
                            delegate: Some(SessionDelegate {
                                child: "verify".into(),
                                inputs: vec![],
                                when: Predicate::Ref("child.ok".into()),
                                max_iterations: 2,
                            }),
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    fixture::command("verify", "check"),
                    NodeDefinition {
                        input: vec![InputParam {
                            name: "verdict".into(),
                            contract: None,
                        }],
                        ..fixture::command("done", "done")
                    },
                    fixture::command("failed", "failed"),
                ],
            )
        }
    });
    let parent = execution.node_executions.last().unwrap().id.clone();
    execution
        .attach_node_session(&parent, "agent-session".into(), 1.0)
        .unwrap();
    for passed in [false, true] {
        // When
        submit(
            &mut execution,
            &parent,
            WorkflowValue::Object([("done".into(), WorkflowValue::Boolean(false))].into()),
            &mut ids,
        );
        stop(&mut execution, &parent, &mut ids);
        finish_child(
            &mut execution,
            &parent,
            WorkflowValue::Object([("ok".into(), WorkflowValue::Boolean(passed))].into()),
            &mut ids,
        );
        if !passed {
            let injection = execution.pending_delegate_injection(&parent).unwrap();
            execution.record_delegate_injected(&injection, 5.0).unwrap();
        }
    }
    // Then
    let downstream = execution.node_executions.last().unwrap();
    assert_eq!(downstream.node_name, "done");
    assert_eq!(
        execution.leaf_start_for(&downstream.id).unwrap().bindings,
        vec![("verdict".into(), WorkflowValue::Boolean(true))]
    );
    assert!(!execution
        .node_executions
        .iter()
        .any(|node| node.node_name == "failed"));
    assert_eq!(
        execution
            .node_execution(&parent)
            .unwrap()
            .artifact
            .as_ref()
            .unwrap()
            .get("child")
            .cloned()
            .unwrap()
            .get("ok")
            .and_then(WorkflowValue::as_bool)
            .unwrap(),
        true
    );
}

#[test]
fn test_delegate_child待ち中の再提出は消失と異なる状態拒否になり成果を変更しない() {
    // Given
    let (mut execution, mut ids, parent) = fixture("child.passed", 2, false);
    submit(
        &mut execution,
        &parent,
        WorkflowValue::Object([("done".into(), WorkflowValue::Boolean(false))].into()),
        &mut ids,
    );
    let before = execution.node_execution(&parent).unwrap().artifact.clone();
    // When
    let outcome = execution.apply_submitted_output(
        "main".into(),
        &parent,
        1,
        None,
        "result".into(),
        WorkflowValue::Object([("done".into(), WorkflowValue::Boolean(true))].into()),
        None,
        3.0,
    );
    let missing = execution.apply_submitted_output(
        "main".into(),
        &test_execution_id("missing"),
        1,
        None,
        "result".into(),
        WorkflowValue::empty_object(),
        None,
        3.0,
    );
    // Then
    assert_eq!(
        outcome,
        Err(crate::domain::workflow::WorkflowError::invalid_state(
            format!("node execution '{parent}' cannot accept Artifact in its current state")
        ))
    );
    assert_eq!(
        missing,
        Err(crate::domain::workflow::WorkflowError::invalid_state(
            "node execution 'missing' disappeared during Submit"
        ))
    );
    assert_eq!(execution.node_execution(&parent).unwrap().artifact, before);
    assert!(execution.delegate_waits_for_child(&parent));
    assert_eq!(execution.node_executions.len(), 2);
}

#[test]
fn test_delegate_falseのchildがstop前に完了してもstop後に一度だけ注入可能になる() {
    for interrupted in [false, true] {
        // Given
        let (mut execution, mut ids, parent) = fixture("child.passed", 2, false);
        submit(
            &mut execution,
            &parent,
            WorkflowValue::empty_object(),
            &mut ids,
        );
        let child = child_id(&execution, &parent);
        finish_child(
            &mut execution,
            &parent,
            WorkflowValue::Object([("passed".into(), WorkflowValue::Boolean(false))].into()),
            &mut ids,
        );
        assert!(execution.pending_delegate_injection(&parent).is_none());
        assert_eq!(
            execution
                .node_execution(&parent)
                .unwrap()
                .completion_signals,
            NodeCompletionSignalState::SubmitReceived
        );
        // When
        if interrupted {
            assert_eq!(
                execution.node_execution(&parent).unwrap().status,
                RuntimeNodeExecutionStatus::Running
            );
            assert!(execution.pending_delegate_injection(&parent).is_none());
        }
        stop(&mut execution, &parent, &mut ids);
        let injection = execution.pending_delegate_injection(&parent).unwrap();
        // Then
        assert_eq!(injection.child_execution_id, child);
        assert_eq!(execution.node_executions.len(), 2);
        assert_eq!(
            execution.node_execution(&child).unwrap().status,
            RuntimeNodeExecutionStatus::Completed
        );
        let node = execution.node_execution(&parent).unwrap();
        assert_eq!(
            node.artifact
                .as_ref()
                .unwrap()
                .get("child")
                .cloned()
                .unwrap(),
            WorkflowValue::Object([("passed".into(), WorkflowValue::Boolean(false))].into())
        );
        assert_eq!(execution.connected_session(&node.id), Some("agent-session"));
        assert_eq!(node.attempt, 1);
        assert!(execution
            .record_delegate_injected(&injection, 7.0)
            .unwrap()
            .is_some());
        assert!(execution
            .record_delegate_injected(&injection, 8.0)
            .unwrap()
            .is_none());
        stop(&mut execution, &parent, &mut ids);
        assert!(execution.pending_delegate_injections().is_empty());
    }
}

#[test]
fn test_delegate_提出の受理と再生はchild合成と述語と上限で同じ遷移になる() {
    for (done, exhausted) in [(false, false), (true, false), (false, true)] {
        // Given
        let (mut live, mut ids, parent) = fixture("done", 1, false);
        if exhausted {
            submit(
                &mut live,
                &parent,
                WorkflowValue::Object([("done".into(), WorkflowValue::Boolean(false))].into()),
                &mut ids,
            );
            stop(&mut live, &parent, &mut ids);
            finish_child(
                &mut live,
                &parent,
                WorkflowValue::Object([("passed".into(), WorkflowValue::Boolean(false))].into()),
                &mut ids,
            );
            let injection = live.pending_delegate_injection(&parent).unwrap();
            live.record_delegate_injected(&injection, 5.0).unwrap();
        }
        let mut replayed = live.clone();
        // When
        for execution in [&mut live, &mut replayed] {
            execution.record_node_completion_signal(&parent, NodeCompletionSignal::Submit, 6.0);
        }
        let submitted =
            WorkflowValue::Object([("done".into(), WorkflowValue::Boolean(done))].into());
        live.apply_submitted_output(
            "main".into(),
            &parent,
            1,
            Some("agent-session".into()),
            "result".into(),
            submitted.clone(),
            None,
            6.0,
        )
        .unwrap();
        assert_eq!(
            replayed.replay_artifact_produced(
                &parent,
                "main",
                Some("result".into()),
                submitted,
                6.0
            ),
            TransitionOutcome::Applied
        );
        // Then
        assert_eq!(live.node_executions, replayed.node_executions);
        assert_eq!(live.delegates, replayed.delegates);
        assert_eq!(
            live.derive_pending_advances(),
            replayed.derive_pending_advances()
        );
        assert_eq!(
            live.derive_pending_advances().len(),
            usize::from(!done && !exhausted)
        );
        assert_eq!(
            live.node_execution(&parent)
                .unwrap()
                .artifact
                .as_ref()
                .unwrap()
                .get("child")
                .cloned()
                .unwrap(),
            if exhausted {
                WorkflowValue::Object([("passed".into(), WorkflowValue::Boolean(false))].into())
            } else {
                WorkflowValue::Null
            }
        );
    }
}

#[test]
fn test_delegate_親の新attemptは未注入結果だけを引き継ぐ() {
    for injected in [false, true] {
        // Given
        let (mut execution, mut ids, parent) = fixture("child.passed", 2, false);
        submit(
            &mut execution,
            &parent,
            WorkflowValue::Object([("passed".into(), WorkflowValue::Boolean(false))].into()),
            &mut ids,
        );
        stop(&mut execution, &parent, &mut ids);
        finish_child(
            &mut execution,
            &parent,
            WorkflowValue::Object([("passed".into(), WorkflowValue::Boolean(false))].into()),
            &mut ids,
        );
        let pending = execution.pending_delegate_injection(&parent).unwrap();
        if injected {
            execution.record_delegate_injected(&pending, 5.0).unwrap();
        }
        // When
        let next = execution
            .restart_node_attempt_at(
                &parent,
                ids(),
                crate::domain::workflow::value_objects::ConversationInheritanceRequest::Inherit,
                6.0,
            )
            .unwrap()
            .unwrap();
        // Then
        assert!(execution.pending_delegate_injection(&parent).is_none());
        let inherited = execution.pending_delegate_injection(&next.attempt.id);
        if injected {
            assert!(inherited.is_none());
            assert!(next.attempt.artifact.is_none());
        } else {
            assert_eq!(
                inherited,
                Some(DelegateInjection {
                    node_execution_id: next.attempt.id.clone(),
                    child_execution_id: pending.child_execution_id,
                })
            );
            assert_eq!(
                next.attempt
                    .artifact
                    .as_ref()
                    .unwrap()
                    .get("child")
                    .cloned()
                    .unwrap()
                    .get("passed")
                    .and_then(WorkflowValue::as_bool)
                    .unwrap(),
                false
            );
            assert!(execution
                .record_delegate_injected(&inherited.unwrap(), 7.0)
                .unwrap()
                .is_some());
            assert!(execution
                .pending_delegate_injection(&next.attempt.id)
                .is_none());
        }
    }
}

#[test]
fn test_委任継続先の索引_開始順と複数試行の対応を保つ() {
    // Given
    let mut index = super::DelegateContinuations::default();
    let mut starts = Vec::new();
    for (id, predecessor, expected) in [
        ("old", None, ["old", "next", "other", "latest", "missing"]),
        (
            "next",
            Some("old"),
            ["next", "next", "other", "latest", "missing"],
        ),
        (
            "other",
            Some("old"),
            ["next", "next", "other", "latest", "missing"],
        ),
        (
            "latest",
            Some("next"),
            ["latest", "latest", "other", "latest", "missing"],
        ),
    ] {
        // When
        index.record(id, predecessor);
        starts.push((test_execution_id(id), predecessor.map(test_execution_id)));
        // Then
        for (parent, expected) in ["old", "next", "other", "latest", "missing"]
            .into_iter()
            .zip(expected)
        {
            assert_eq!(index.resolve(parent), expected);
            assert_eq!(
                super::delegate_continuation(
                    &test_execution_id(parent),
                    starts.iter().map(|(id, previous)| (id, previous.as_ref()))
                ),
                expected
            );
        }
    }
}
