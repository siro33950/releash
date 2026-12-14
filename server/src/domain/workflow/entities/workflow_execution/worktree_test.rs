use super::test_helpers::new_definition_id;
use super::*;
use crate::domain::workflow::entities::workflow_execution::test_helpers::definition_fixture as fixture;
use crate::domain::workflow::services::test_helpers::execution_id as test_execution_id;
use crate::domain::workflow::{
    CommandSpec, NodeKind, SessionSpec, WorkflowDefinitionContent, WorktreeMode,
};

fn execution(content: WorkflowDefinitionContent) -> ExecutionTree {
    ExecutionTree::restore_runtime(ExecutionTreeRestore {
        worktree_path: "/repo-root-worktrees/development".into(),
        repository_root: Some("/repo-root".into()),
        ..ExecutionTreeRestore::started(
            "execution".into(),
            content.load(&mut new_definition_id).unwrap(),
        )
    })
}

pub(crate) fn ids() -> impl FnMut() -> NodeExecutionId {
    let mut count = 0;
    move || {
        count += 1;
        NodeExecutionId::new(format!("node-{count}")).unwrap()
    }
}

pub(crate) fn leaves(advance: AppliedAdvance) -> Vec<NodeStart> {
    match advance.decision {
        ExecutionAdvanceDecision::StartNodes(leaves) => leaves,
        other => panic!("expected starts: {other:?}"),
    }
}

pub(crate) fn complete(
    execution: &mut ExecutionTree,
    start: &NodeStart,
    artifact: Option<WorkflowValue>,
    ids: &mut dyn FnMut() -> NodeExecutionId,
) -> AppliedAdvance {
    let leaf = expect_leaf(start);
    if artifact.is_some() {
        assert_eq!(
            execution.record_pending_result(
                &leaf.node_execution_id,
                None,
                artifact,
                None,
                None,
                2.0
            ),
            TransitionOutcome::Applied
        );
    }
    if leaf.kind == LeafKind::Session {
        for signal in [NodeCompletionSignal::Submit, NodeCompletionSignal::Stop] {
            assert_eq!(
                execution.record_node_completion_signal(&leaf.node_execution_id, signal, 3.0),
                TransitionOutcome::Applied
            );
        }
        let completed = execution
            .apply_node_completion_handshake(
                &leaf.node_execution_id,
                ids,
                &mut new_definition_id,
                3.0,
            )
            .unwrap();
        AppliedAdvance {
            decision: completed.advance.unwrap(),
            facts: completed.facts,
        }
    } else {
        execution
            .complete_test_leaf(&leaf.node_execution_id, ids, 3.0)
            .unwrap()
    }
}

#[test]
fn test_隔離実行_sequence準備完了後だけchildを始めsharedと省略は親を継承する() {
    // Given
    let mut execution = execution({
        use crate::domain::workflow::*;
        fixture::workflow(
            "isolated",
            vec![
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::sequence(
                        "main",
                        vec![
                            ChildEntry::reference("first"),
                            ChildEntry::reference("second"),
                        ],
                    )
                },
                fixture::codex_session("first"),
                NodeDefinition {
                    worktree: Some(WorktreeMode::Shared),
                    ..fixture::command("second", "true")
                },
            ],
        )
    });
    let mut ids = ids();

    // When
    let root = leaves(
        execution
            .start_root(&mut ids, &mut new_definition_id, 1.0)
            .unwrap(),
    )
    .remove(0);
    let path = execution
        .execution_worktree_path(root.node_execution_id())
        .unwrap()
        .to_string();

    // Then
    assert_eq!(execution.node_executions.len(), 1);
    assert_eq!(
        execution.parent_worktree_path(root.node_execution_id()),
        Some("/repo-root-worktrees/development")
    );
    assert!(path.starts_with("/repo-root-worktrees/.releash-isolated/"));
    let first = leaves(
        execution
            .start_prepared_composite(
                root.node_execution_id(),
                &mut ids,
                &mut new_definition_id,
                1.0,
            )
            .unwrap(),
    )
    .remove(0);
    assert_eq!(
        execution.execution_worktree_path(first.node_execution_id()),
        Some(path.as_str())
    );
    assert!(execution
        .node_execution(first.node_execution_id())
        .unwrap()
        .inheritance
        .own_worktree()
        .is_none());
    let second = leaves(complete(&mut execution, &first, None, &mut ids)).remove(0);
    assert_eq!(
        execution.execution_worktree_path(second.node_execution_id()),
        Some(path.as_str())
    );
    complete(
        &mut execution,
        &second,
        Some(WorkflowValue::Object(
            [("ok".into(), WorkflowValue::Boolean(true))].into(),
        )),
        &mut ids,
    );
    let artifact = execution
        .node_execution(root.node_execution_id())
        .unwrap()
        .artifact
        .as_ref()
        .unwrap();
    assert_eq!(
        artifact
            .get("worktree")
            .unwrap()
            .get("path")
            .unwrap()
            .as_str()
            .unwrap(),
        path
    );
    assert_eq!(
        artifact
            .get("second")
            .unwrap()
            .get("ok")
            .unwrap()
            .as_bool()
            .unwrap(),
        true
    );
    assert!(artifact.get("first").is_none());
}

#[test]
fn test_隔離実行_fanout本体は単一環境を共有し隔離childはslotごとの環境を持つ() {
    // Given
    for isolated_children in [false, true] {
        let child_mode = if isolated_children {
            WorktreeMode::Isolated
        } else {
            WorktreeMode::Shared
        };
        let mut execution = execution({
            use crate::domain::workflow::*;
            fixture::workflow(
                "isolated",
                vec![
                    NodeDefinition {
                        worktree: Some(WorktreeMode::Isolated),
                        ..fixture::fanout(
                            "main",
                            vec![ChildEntry::reference("one"), ChildEntry::reference("two")],
                            None,
                        )
                    },
                    NodeDefinition {
                        worktree: Some(child_mode),
                        ..fixture::codex_session("one")
                    },
                    NodeDefinition {
                        worktree: Some(child_mode),
                        ..fixture::codex_session("two")
                    },
                ],
            )
        });
        let mut ids = ids();
        let root = leaves(
            execution
                .start_root(&mut ids, &mut new_definition_id, 1.0)
                .unwrap(),
        )
        .remove(0);
        let root_path = execution
            .execution_worktree_path(root.node_execution_id())
            .unwrap()
            .to_string();

        // When
        let slots = leaves(
            execution
                .start_prepared_composite(
                    root.node_execution_id(),
                    &mut ids,
                    &mut new_definition_id,
                    1.0,
                )
                .unwrap(),
        );

        // Then
        assert_eq!(slots.len(), 2);
        let paths = slots
            .iter()
            .map(|slot| {
                execution
                    .execution_worktree_path(slot.node_execution_id())
                    .unwrap()
                    .to_string()
            })
            .collect::<Vec<_>>();
        if isolated_children {
            assert_ne!(paths[0], paths[1]);
        } else {
            assert_eq!(paths, vec![root_path.clone(); 2]);
        }
        for slot in &slots {
            assert_eq!(
                execution.parent_worktree_path(slot.node_execution_id()),
                Some(root_path.as_str())
            );
            complete(&mut execution, slot, None, &mut ids);
        }
        let artifact = execution
            .node_execution(root.node_execution_id())
            .unwrap()
            .artifact
            .as_ref()
            .unwrap();
        assert_eq!(
            artifact
                .get("worktree")
                .unwrap()
                .get("path")
                .unwrap()
                .as_str()
                .unwrap(),
            root_path
        );
        for slot in slots {
            let value = artifact.get(slot.node_name()).unwrap();
            if isolated_children {
                assert!(value
                    .get("worktree")
                    .and_then(|w| w.get("path"))
                    .and_then(WorkflowValue::as_str)
                    .is_some());
            } else {
                assert!(matches!(value, WorkflowValue::Null));
            }
        }
    }
}

#[test]
fn test_隔離実行_隔離sessionの成果を配線し後続はrootで実行する() {
    // Given
    let mut execution = execution({
        use crate::domain::workflow::*;
        fixture::workflow(
            "isolated",
            vec![
                fixture::sequence(
                    "main",
                    vec![
                        ChildEntry::reference("part"),
                        ChildEntry {
                            inputs: vec![
                                (
                                    "path".into(),
                                    crate::domain::workflow::value_objects::InputSourceRef::new(
                                        "part.work.worktree.path",
                                    ),
                                ),
                                (
                                    "branch".into(),
                                    crate::domain::workflow::value_objects::InputSourceRef::new(
                                        "part.work.worktree.branch",
                                    ),
                                ),
                            ],
                            ..ChildEntry::reference("report")
                        },
                    ],
                ),
                fixture::sequence("part", vec![ChildEntry::reference("work")]),
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::codex_session("work")
                },
                NodeDefinition {
                    name: "report".into(),
                    input: vec![
                        InputParam {
                            name: "path".into(),
                            contract: None,
                        },
                        InputParam {
                            name: "branch".into(),
                            contract: None,
                        },
                    ],
                    kind: NodeKind::Command(CommandSpec {
                        command: "true".into(),
                        env: [
                            (
                                EnvironmentVariableName::new("PATH_VALUE").unwrap(),
                                InputParameterRef::new("path").unwrap(),
                            ),
                            (
                                EnvironmentVariableName::new("BRANCH").unwrap(),
                                InputParameterRef::new("branch").unwrap(),
                            ),
                        ]
                        .into(),
                    }),
                    ..Default::default()
                },
            ],
        )
    });
    let mut ids = ids();
    let work = leaves(
        execution
            .start_root(&mut ids, &mut new_definition_id, 1.0)
            .unwrap(),
    )
    .remove(0);
    let worktree = execution
        .node_execution(work.node_execution_id())
        .unwrap()
        .inheritance
        .own_worktree()
        .cloned()
        .unwrap();

    // When
    let report = leaves(complete(&mut execution, &work, None, &mut ids)).remove(0);

    // Then
    assert_eq!(
        expect_leaf(&report).bindings,
        vec![
            ("path".into(), WorkflowValue::String(worktree.path.clone())),
            (
                "branch".into(),
                WorkflowValue::String(worktree.branch.clone())
            )
        ]
    );
    let command = execution
        .workflow
        .as_ref()
        .unwrap()
        .node(
            &execution
                .node_execution(report.node_execution_id())
                .unwrap()
                .definition_id,
        )
        .unwrap()
        .command_spec()
        .unwrap();
    let environment = workflow_reference::resolve_command_environment(
        &command.env,
        &expect_leaf(&report).bindings,
    )
    .unwrap();
    assert!(environment.contains(&("BRANCH".into(), worktree.branch.clone())));
    assert_eq!(
        execution.execution_worktree_path(report.node_execution_id()),
        Some("/repo-root-worktrees/development")
    );
    assert_eq!(
        execution
            .node_execution(work.node_execution_id())
            .unwrap()
            .artifact,
        Some(WorkflowValue::Object(
            [(
                "worktree".into(),
                WorkflowValue::Object(
                    [
                        ("path".into(), WorkflowValue::String(worktree.path.clone())),
                        (
                            "branch".into(),
                            WorkflowValue::String(worktree.branch.clone())
                        )
                    ]
                    .into()
                )
            )]
            .into()
        ))
    );
}

#[test]
fn test_隔離実行_自動retryは異なる識別子とattemptでworktreeを導出する() {
    // Given
    let mut execution = execution({
        use crate::domain::workflow::*;
        fixture::workflow(
            "isolated",
            vec![
                fixture::sequence("main", vec![ChildEntry::reference("work")]),
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::codex_session("work")
                },
            ],
        )
    });
    let mut ids = ids();
    let first = leaves(
        execution
            .start_root(&mut ids, &mut new_definition_id, 1.0)
            .unwrap(),
    )
    .remove(0);
    let previous = execution
        .node_execution(first.node_execution_id())
        .unwrap()
        .inheritance
        .own_worktree()
        .cloned()
        .unwrap();

    // When
    let retry = NodeStart::Leaf(
        execution
            .restart_node_attempt_at(
                first.node_execution_id(),
                ids(),
                crate::domain::workflow::value_objects::ConversationInheritanceRequest::Inherit,
                2.0,
            )
            .unwrap()
            .unwrap()
            .leaf,
    );

    // Then
    let node = execution.node_execution(retry.node_execution_id()).unwrap();
    assert_eq!(node.attempt, 2);
    assert_ne!(node.id, first.node_execution_id());
    assert_ne!(node.inheritance.own_worktree().unwrap().path, previous.path);
    assert!(node
        .inheritance
        .own_worktree()
        .unwrap()
        .branch
        .ends_with("-a2"));
    assert_eq!(
        execution
            .node_execution(first.node_execution_id())
            .unwrap()
            .inheritance
            .own_worktree(),
        Some(&previous)
    );
}

#[test]
fn test_隔離実行_items展開された同じsequenceのslotを独立させる() {
    // Given
    let mut execution = execution({
        use crate::domain::workflow::*;
        fixture::workflow(
            "isolated",
            vec![
                fixture::fanout(
                    "main",
                    vec![ChildEntry::reference("group")],
                    Some(ItemsSource::Literal(vec![
                        WorkflowValue::String("x".into()),
                        WorkflowValue::String("y".into()),
                    ])),
                ),
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::sequence("group", vec![ChildEntry::reference("work")])
                },
                fixture::codex_session("work"),
            ],
        )
    });
    let mut ids = ids();

    // When
    let groups = leaves(
        execution
            .start_root(&mut ids, &mut new_definition_id, 1.0)
            .unwrap(),
    );

    // Then
    assert_eq!(groups.len(), 2);
    let paths = groups
        .iter()
        .map(|group| {
            execution
                .execution_worktree_path(group.node_execution_id())
                .unwrap()
                .to_string()
        })
        .collect::<Vec<_>>();
    assert_ne!(paths[0], paths[1]);
    for (index, group) in groups.iter().enumerate() {
        let work = leaves(
            execution
                .start_prepared_composite(
                    group.node_execution_id(),
                    &mut ids,
                    &mut new_definition_id,
                    2.0,
                )
                .unwrap(),
        )
        .remove(0);
        assert_eq!(
            execution.execution_worktree_path(work.node_execution_id()),
            Some(paths[index].as_str())
        );
        complete(&mut execution, &work, None, &mut ids);
    }
    let artifact = execution.node_executions[0].artifact.as_ref().unwrap();
    assert_eq!(
        artifact
            .get("0")
            .unwrap()
            .get("worktree")
            .unwrap()
            .get("path")
            .unwrap()
            .as_str()
            .unwrap(),
        paths[0]
    );
    assert_eq!(
        artifact
            .get("1")
            .unwrap()
            .get("worktree")
            .unwrap()
            .get("path")
            .unwrap()
            .as_str()
            .unwrap(),
        paths[1]
    );
}

#[test]
fn test_隔離実行_contractの成果にworktreeを追加して保持する() {
    // Given
    for kind in [
        NodeKind::Command(CommandSpec {
            command: "true".into(),
            env: Default::default(),
        }),
        NodeKind::Session(SessionSpec {
            provider: crate::domain::provider_lifecycle::ProviderKind::Codex,
            ..Default::default()
        }),
    ] {
        let mut execution = execution({
            use crate::domain::workflow::*;
            fixture::workflow(
                "isolated",
                vec![NodeDefinition {
                    name: "main".into(),
                    worktree: Some(WorktreeMode::Isolated),
                    kind: kind,
                    ..Default::default()
                }],
            )
        });
        let mut ids = ids();
        let leaf = leaves(
            execution
                .start_root(&mut ids, &mut new_definition_id, 1.0)
                .unwrap(),
        )
        .remove(0);
        let expected = execution
            .node_execution(leaf.node_execution_id())
            .unwrap()
            .inheritance
            .own_worktree()
            .cloned()
            .unwrap();

        // When
        complete(
            &mut execution,
            &leaf,
            Some(WorkflowValue::Object(
                [
                    ("summary".into(), WorkflowValue::String("done".into())),
                    ("ok".into(), WorkflowValue::Boolean(true)),
                ]
                .into(),
            )),
            &mut ids,
        );

        // Then
        assert_eq!(
            execution
                .node_execution(leaf.node_execution_id())
                .unwrap()
                .artifact,
            Some(WorkflowValue::Object(
                [
                    ("summary".into(), WorkflowValue::String("done".into())),
                    ("ok".into(), WorkflowValue::Boolean(true)),
                    (
                        "worktree".into(),
                        WorkflowValue::Object(
                            [
                                ("path".into(), WorkflowValue::String(expected.path.clone())),
                                (
                                    "branch".into(),
                                    WorkflowValue::String(expected.branch.clone())
                                )
                            ]
                            .into()
                        )
                    )
                ]
                .into()
            ))
        );
    }
}

#[test]
fn test_隔離実行_repository_rootがない開始記録を拒否する() {
    // Given
    let mut execution = execution({
        use crate::domain::workflow::*;
        fixture::workflow(
            "isolated",
            vec![NodeDefinition {
                worktree: Some(WorktreeMode::Isolated),
                ..fixture::command("main", "true")
            }],
        )
    });
    execution.runtime.repository_root = None;

    // When / Then
    let error = execution
        .start_root(&mut ids(), &mut new_definition_id, 1.0)
        .unwrap_err();
    assert!(matches!(
        error,
        crate::domain::workflow::WorkflowError::InvalidState(_)
    ));
    assert!(execution.node_executions.is_empty());
}

#[test]
fn test_起動契約_隔離合成子は準備要求だけを返し葉runtimeとして起動できない() {
    for kind in ["sequence", "fanout"] {
        // Given
        let mut execution = execution({
            use crate::domain::workflow::*;
            fixture::workflow(
                "isolated",
                vec![
                    NodeDefinition {
                        name: "main".into(),
                        worktree: Some(WorktreeMode::Isolated),
                        kind: if kind == "sequence" {
                            NodeKind::Sequence(SequenceSpec {
                                children: vec![ChildEntry::reference("work")],
                                entry: None,
                            })
                        } else {
                            NodeKind::Fanout(FanoutSpec {
                                children: vec![ChildEntry::reference("work")],
                                items: None,
                            })
                        },
                        ..Default::default()
                    },
                    fixture::command("work", "true"),
                ],
            )
        });
        let mut ids = ids();
        // When
        let starts = leaves(
            execution
                .start_root(&mut ids, &mut new_definition_id, 1.0)
                .unwrap(),
        );
        // Then
        let [NodeStart::PrepareComposite(composite)] = starts.as_slice() else {
            panic!("composite must require preparation");
        };
        assert!(execution
            .leaf_start_for(&composite.node_execution_id)
            .is_err());
        let prepared = execution
            .start_prepared_composite(
                &composite.node_execution_id,
                &mut ids,
                &mut new_definition_id,
                2.0,
            )
            .unwrap();
        let children = leaves(prepared);
        let [NodeStart::Leaf(leaf)] = children.as_slice() else {
            panic!("command must have a leaf runtime");
        };
        assert_eq!(leaf.kind, LeafKind::Command);
        assert_eq!(leaf.node_name, "work");
    }
}

#[test]
fn test_worktree準備判定_実行中と導出で完了済みの合成子を許可しarchive中を拒否する() {
    // Given
    let mut execution = execution({
        use crate::domain::workflow::*;
        fixture::workflow(
            "isolated",
            vec![
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::fanout(
                        "main",
                        vec![ChildEntry::reference("work")],
                        Some(ItemsSource::Literal(vec![])),
                    )
                },
                fixture::command("work", "true"),
            ],
        )
    });
    let mut ids = ids();
    let root = leaves(
        execution
            .start_root(&mut ids, &mut new_definition_id, 1.0)
            .unwrap(),
    )
    .remove(0);
    let id = root.node_execution_id();
    // When / Then
    assert!(execution.can_prepare_node_worktree(id));
    let mut archived = execution.clone();
    archived.archive(2.0);
    assert!(!archived.can_prepare_node_worktree(id));
    execution
        .start_prepared_composite(id, &mut ids, &mut new_definition_id, 2.0)
        .unwrap();
    assert_eq!(
        execution.node_execution(id).unwrap().status,
        RuntimeNodeExecutionStatus::Completed
    );
    assert!(execution.can_prepare_node_worktree(id));
    assert!(!execution.can_prepare_node_worktree(&test_execution_id("missing")));
}

#[test]
fn test_合成子再入_成功済みの祖先から未実行の後続へ一度だけ前進する() {
    // Given
    let mut execution = execution({
        use crate::domain::workflow::*;
        fixture::workflow(
            "isolated",
            vec![
                fixture::sequence(
                    "main",
                    vec![
                        ChildEntry::reference("group"),
                        ChildEntry::reference("next"),
                    ],
                ),
                fixture::sequence("group", vec![ChildEntry::reference("inner")]),
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::fanout(
                        "inner",
                        vec![ChildEntry::reference("work")],
                        Some(ItemsSource::Literal(vec![])),
                    )
                },
                fixture::command("work", "true"),
                fixture::command("next", "true"),
            ],
        )
    });
    let mut ids = ids();
    let inner = leaves(
        execution
            .start_root(&mut ids, &mut new_definition_id, 1.0)
            .unwrap(),
    )
    .remove(0);
    let group = execution
        .node_execution(inner.node_execution_id())
        .unwrap()
        .parent
        .as_ref()
        .unwrap()
        .parent_id
        .clone();
    for id in [inner.node_execution_id(), &group] {
        assert_eq!(
            execution.complete_node_execution(id, None, None, 2.0),
            TransitionOutcome::Applied
        );
    }

    // When
    let applied = execution
        .start_prepared_composite(
            inner.node_execution_id(),
            &mut ids,
            &mut new_definition_id,
            3.0,
        )
        .unwrap();

    // Then
    assert!(!applied.facts.is_empty());
    let starts = leaves(applied);
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0].node_name(), "next");
    let count = execution.node_executions.len();
    let repeated = execution
        .start_prepared_composite(
            inner.node_execution_id(),
            &mut ids,
            &mut new_definition_id,
            4.0,
        )
        .unwrap();
    assert!(matches!(
        repeated.decision,
        ExecutionAdvanceDecision::Persist
    ));
    assert!(repeated.facts.is_empty());
    assert_eq!(execution.node_executions.len(), count);
}

#[test]
fn test_合成子再入_成功済みdelegate子は未注入の結果だけ返す() {
    // Given
    let mut execution = execution({
        use crate::domain::workflow::*;
        fixture::workflow(
            "isolated",
            vec![
                NodeDefinition {
                    artifact: Some("result".into()),
                    completion: NodeCompletion {
                        delegate: Some(SessionDelegate {
                            child: "group".into(),
                            inputs: vec![],
                            when: Predicate::Ref("child.work.ok".into()),
                            max_iterations: 2,
                        }),
                        ..Default::default()
                    },
                    ..fixture::codex_session("main")
                },
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::sequence("group", vec![ChildEntry::reference("work")])
                },
                fixture::command("work", "true"),
            ],
        )
    });
    let mut ids = ids();
    let parent = leaves(
        execution
            .start_root(&mut ids, &mut new_definition_id, 1.0)
            .unwrap(),
    )
    .remove(0);
    let parent_id = parent.node_execution_id();
    execution
        .attach_node_session(parent_id, "session".into(), 1.0)
        .unwrap();
    execution.record_node_completion_signal(parent_id, NodeCompletionSignal::Submit, 2.0);
    execution
        .apply_submitted_output(
            "main".into(),
            parent_id,
            1,
            Some("session".into()),
            "result".into(),
            WorkflowValue::empty_object(),
            None,
            2.0,
        )
        .unwrap();
    execution.record_node_completion_signal(parent_id, NodeCompletionSignal::Stop, 2.0);
    let advance = execution
        .apply_node_completion_handshake(parent_id, &mut ids, &mut new_definition_id, 2.0)
        .unwrap();
    let Some(ExecutionAdvanceDecision::StartNodes(starts)) = advance.advance else {
        panic!("delegate child must start");
    };
    let child_id = starts[0].node_execution_id();
    let work = leaves(
        execution
            .start_prepared_composite(child_id, &mut ids, &mut new_definition_id, 2.0)
            .unwrap(),
    )
    .remove(0);
    complete(
        &mut execution,
        &work,
        Some(WorkflowValue::Object(
            [("ok".into(), WorkflowValue::Boolean(false))].into(),
        )),
        &mut ids,
    );
    assert_eq!(
        execution.node_execution(child_id).unwrap().status,
        RuntimeNodeExecutionStatus::Completed
    );
    let count = execution.node_executions.len();

    // When
    let applied = execution
        .start_prepared_composite(child_id, &mut ids, &mut new_definition_id, 4.0)
        .unwrap();

    // Then
    assert!(applied.facts.is_empty());
    let starts = leaves(applied);
    let [NodeStart::InjectDelegate(injection)] = starts.as_slice() else {
        panic!("pending result must be injected");
    };
    assert_eq!(injection.node_execution_id, parent_id);
    assert_eq!(injection.child_execution_id, child_id);
    execution.record_delegate_injected(injection, 4.0).unwrap();
    let repeated = execution
        .start_prepared_composite(child_id, &mut ids, &mut new_definition_id, 5.0)
        .unwrap();
    assert!(matches!(
        repeated.decision,
        ExecutionAdvanceDecision::Persist
    ));
    assert!(repeated.facts.is_empty());
    assert_eq!(execution.node_executions.len(), count);
}
