use crate::domain::workflow::services::test_helpers::execution_id as test_execution_id;
use crate::domain::workflow::ExecutionTreeLaunch;
use crate::domain::workflow::{ExecutionStatus, NodeKindName};
use crate::domain::workspace_tree::{
    WorkspaceExecution, WorkspaceStructureFact, WorkspaceTreeProjector,
};
use crate::domain::workspace_tree::{WorkspaceNodeStatusClassification, WorkspaceTree};

#[test]
fn test_カード集計_実行木単位で過去の試行と構造nodeとarchiveを除く() {
    // Given
    let id = "00000000-0000-4000-8000-000000001204";
    let mut tree = WorkspaceTree::empty("/repo");
    let mut facts = vec![WorkspaceStructureFact::WorkflowStarted {
        execution_id: id.into(),
        workflow_name: "review".into(),
        worktree_path: "/repo".into(),

        timestamp: 1.0,
    }];
    for (name, kind) in [
        ("s1", NodeKindName::Session),
        ("s2", NodeKindName::Session),
        ("cmd", NodeKindName::Command),
        ("sequence", NodeKindName::Sequence),
    ] {
        facts.push(WorkspaceStructureFact::NodeStarted {
            dynamic_fanout: false,
            execution_id: id.into(),
            node_execution_id: name.into(),
            node_name: name.into(),
            kind,
            attempt: 1,
            parent: None,
            timestamp: 2.0,
        });
    }
    WorkspaceTreeProjector::project(&mut tree, facts).unwrap();
    tree.record_executions(vec![WorkspaceExecution {
        unreadable_reason: None,
        started_at: 0.0,
        execution_id: id.into(),
        launched_as: ExecutionTreeLaunch::Workflow,
        worktree_path: "/repo".into(),
        workflow_name: "review".into(),
        status: ExecutionStatus::Running,
        updated_at: 2.0,
        archive: None,
        session: None,
    }]);
    WorkspaceTreeProjector::project(
        &mut tree,
        [
            WorkspaceStructureFact::NodeCompleted {
                execution_id: id.into(),
                node_execution_id: "s1".into(),
                timestamp: 2.5,
            },
            WorkspaceStructureFact::NodeStarted {
                dynamic_fanout: false,
                execution_id: id.into(),
                node_execution_id: "s1-retry".into(),
                node_name: "s1".into(),
                kind: NodeKindName::Session,
                attempt: 2,
                parent: None,
                timestamp: 3.0,
            },
            WorkspaceStructureFact::NodeRetryLinked {
                execution_id: id.into(),
                node_execution_id: "s1-retry".into(),
                predecessor_node_execution_id: "s1".into(),
            },
        ],
    )
    .unwrap();
    tree.observe_background_failure("s2", "needs attention");
    // When
    let summaries = tree.card_executions();
    // Then
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].1.node_count(), 3);
    assert_eq!(summaries[0].1.node().title.as_str(), "review");
    assert_eq!(
        summaries[0].1.node().status_classification,
        WorkspaceNodeStatusClassification::Attention
    );
}

#[test]
fn test_カード集計_archive済みの実行木は行に含めない() {
    // Given
    let id = "00000000-0000-4000-8000-000000001204";
    let mut tree = WorkspaceTree::empty("/repo");
    WorkspaceTreeProjector::project(
        &mut tree,
        [WorkspaceStructureFact::WorkflowStarted {
            execution_id: id.into(),
            workflow_name: "review".into(),
            worktree_path: "/repo".into(),

            timestamp: 1.0,
        }],
    )
    .unwrap();
    tree.record_executions(vec![WorkspaceExecution {
        unreadable_reason: None,
        started_at: 0.0,
        execution_id: id.into(),
        launched_as: ExecutionTreeLaunch::Workflow,
        worktree_path: "/repo".into(),
        workflow_name: "review".into(),
        status: ExecutionStatus::Running,
        updated_at: 2.0,
        archive: Some(crate::domain::workflow::ExecutionTreeArchiveRecord {
            execution_id: id.into(),
            archived_at: 3.0,
        }),
        session: None,
    }]);
    // When / Then
    assert!(tree.card_executions().is_empty());
}

#[test]
fn test_カード集計_session行を先に並べる() {
    // Given
    let workflow = "00000000-0000-4000-8000-000000001205";
    let session = "00000000-0000-4000-8000-000000001206";
    let mut tree = WorkspaceTree::empty("/repo");
    WorkspaceTreeProjector::project(
        &mut tree,
        [
            WorkspaceStructureFact::WorkflowStarted {
                execution_id: workflow.into(),
                workflow_name: "review".into(),
                worktree_path: "/repo".into(),

                timestamp: 1.0,
            },
            WorkspaceStructureFact::WorkflowStarted {
                execution_id: session.into(),
                workflow_name: "session".into(),
                worktree_path: "/repo".into(),

                timestamp: 1.0,
            },
            WorkspaceStructureFact::NodeStarted {
                dynamic_fanout: false,
                execution_id: session.into(),
                node_execution_id: session.into(),
                node_name: "session".into(),
                kind: NodeKindName::Session,
                attempt: 1,
                parent: None,
                timestamp: 2.0,
            },
            WorkspaceStructureFact::NodeSessionDisplayNameProjected {
                execution_id: session.into(),
                node_execution_id: session.into(),
                manual_name: Some("作業session".into()),
                provider_session_title: None,
            },
        ],
    )
    .unwrap();
    tree.record_executions(vec![
        WorkspaceExecution {
        unreadable_reason: None,
        started_at: 0.0,
            execution_id: workflow.into(),
            launched_as: ExecutionTreeLaunch::Workflow,
            worktree_path: "/repo".into(),
            workflow_name: "review".into(),
            status: ExecutionStatus::Running,
            updated_at: 2.0,
            archive: None,
            session: None,
        },
        WorkspaceExecution {
        unreadable_reason: None,
        started_at: 0.0,
            execution_id: session.into(),
            launched_as: ExecutionTreeLaunch::Session,
            worktree_path: "/repo".into(),
            workflow_name: "session".into(),
            status: ExecutionStatus::Running,
            updated_at: 2.0,
            archive: None,
            session: Some(crate::domain::agent_session::aggregates::AgentSession::create(
                session, crate::domain::workspace_tree::WorkspaceIdentity::new("/repo"), "/repo",
                crate::domain::provider_lifecycle::ProviderKind::Codex,
                crate::domain::agent_session::aggregates::AgentSessionTreeLocation::session_tree_root(session).unwrap(),
            ).unwrap()),
        },
    ]);
    tree.observe_background_failure(workflow, "failed");
    // When
    let rows = tree.card_executions();
    // Then
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].0.execution_id, session);
    assert!(!rows[0].1.is_workflow());
    assert_eq!(rows[0].1.node().title.as_str(), "作業session");
    assert_eq!(
        rows[0].0.session.as_ref().map(|session| session.provider()),
        Some(crate::domain::provider_lifecycle::ProviderKind::Codex)
    );
    assert_eq!(
        rows[0].1.node().status_classification,
        WorkspaceNodeStatusClassification::Active
    );
    assert_eq!(
        rows[1].1.node().status_classification,
        WorkspaceNodeStatusClassification::Attention
    );
    assert!(rows[1].1.is_workflow());
}

#[test]
fn test_カード集計_launched_asで種別と題名と状態を揃える() {
    // Given
    let id = "00000000-0000-4000-8000-000000001204";
    let mut tree = WorkspaceTree::empty("/repo");
    WorkspaceTreeProjector::project(
        &mut tree,
        [
            WorkspaceStructureFact::WorkflowStarted {
                execution_id: id.into(),
                workflow_name: "session".into(),
                worktree_path: "/repo".into(),

                timestamp: 1.0,
            },
            WorkspaceStructureFact::NodeStarted {
                dynamic_fanout: false,
                execution_id: id.into(),
                node_execution_id: id.into(),
                node_name: "session".into(),
                kind: NodeKindName::Session,
                attempt: 1,
                parent: None,
                timestamp: 2.0,
            },
            WorkspaceStructureFact::NodeSessionDisplayNameProjected {
                execution_id: id.into(),
                node_execution_id: id.into(),
                manual_name: Some("作業session".into()),
                provider_session_title: None,
            },
            WorkspaceStructureFact::NodeCompleted {
                execution_id: id.into(),
                node_execution_id: id.into(),
                timestamp: 3.0,
            },
            WorkspaceStructureFact::NodeAgentBound {
                execution_id: id.into(),
                node_execution_id: id.into(),
                session_id: "agent".into(),
                timestamp: 2.0,
            },
            WorkspaceStructureFact::NodeActivityProjected {
                execution_id: id.into(),
                node_execution_id: id.into(),
                activity: crate::domain::workflow::AgentSessionActivity::AwaitingInstruction,
            },
        ],
    )
    .unwrap();
    tree.record_executions(vec![WorkspaceExecution {
        unreadable_reason: None,
        started_at: 0.0,
        execution_id: id.into(),
        launched_as: ExecutionTreeLaunch::Session,
        worktree_path: "/repo".into(),
        workflow_name: "session".into(),
        status: ExecutionStatus::Running,
        updated_at: 3.0,
        archive: None,
        session: None,
    }]);
    // When / Then
    for (launch, is_workflow, title, status) in [
        (
            ExecutionTreeLaunch::Session,
            false,
            "作業session",
            WorkspaceNodeStatusClassification::Idle,
        ),
        (
            ExecutionTreeLaunch::Workflow,
            true,
            "session",
            WorkspaceNodeStatusClassification::Active,
        ),
    ] {
        let mut executions = tree.executions().to_vec();
        executions[0].launched_as = launch;
        tree.record_executions(executions);
        let rows = tree.card_executions();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].1.is_workflow(), is_workflow);
        assert_eq!(rows[0].1.node().title, title);
        assert_eq!(rows[0].1.node().status_classification, status);
        assert_eq!(
            rows[0].1.root.owner().status_classification,
            WorkspaceNodeStatusClassification::Active
        );
    }
}

#[test]
fn test_カード集計_子のないworkflowもownerの状態で行に含める() {
    // Given
    let id = "00000000-0000-4000-8000-000000001204";
    let mut tree = WorkspaceTree::empty("/repo");
    WorkspaceTreeProjector::project(
        &mut tree,
        [WorkspaceStructureFact::WorkflowStarted {
            execution_id: id.into(),
            workflow_name: "review".into(),
            worktree_path: "/repo".into(),

            timestamp: 1.0,
        }],
    )
    .unwrap();
    tree.record_executions(vec![WorkspaceExecution {
        unreadable_reason: None,
        started_at: 0.0,
        execution_id: id.into(),
        launched_as: ExecutionTreeLaunch::Workflow,
        worktree_path: "/repo".into(),
        workflow_name: "review".into(),
        status: ExecutionStatus::Running,
        updated_at: 1.0,
        archive: None,
        session: None,
    }]);
    // When
    let rows = tree.card_executions();
    // Then
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].1.node().title.as_str(), "review");
    assert_eq!(
        rows[0].1.node().status_classification,
        rows[0].1.root.owner().status_classification
    );
    drop(rows);
    WorkspaceTreeProjector::project(
        &mut tree,
        [
            WorkspaceStructureFact::NodeStarted {
                dynamic_fanout: false,
                execution_id: id.into(),
                node_execution_id: "child".into(),
                node_name: "child".into(),
                kind: NodeKindName::Command,
                attempt: 1,
                parent: None,
                timestamp: 2.0,
            },
            WorkspaceStructureFact::NodeCompleted {
                execution_id: id.into(),
                node_execution_id: "child".into(),
                timestamp: 3.0,
            },
        ],
    )
    .unwrap();
    let rows = tree.card_executions();
    assert_eq!(
        rows[0].1.root.node().status_classification,
        WorkspaceNodeStatusClassification::Idle
    );
    assert_eq!(
        rows[0].1.node().status_classification,
        WorkspaceNodeStatusClassification::Active
    );
}

#[test]
fn test_カード集計_ループ再訪とその子とfanoutの別項目をすべて数える() {
    use crate::domain::workflow::ExecutionParentRef;
    // Given
    let id = "00000000-0000-4000-8000-000000001204";
    let mut tree = WorkspaceTree::empty("/repo");
    let mut facts = vec![WorkspaceStructureFact::WorkflowStarted {
        execution_id: id.into(),
        workflow_name: "review".into(),
        worktree_path: "/repo".into(),

        timestamp: 1.0,
    }];
    for (execution, name, kind, attempt, parent) in [
        ("s1", "session", NodeKindName::Session, 1, None),
        ("s2", "session", NodeKindName::Session, 2, None),
        (
            "delegated",
            "delegated",
            NodeKindName::Session,
            1,
            Some(ExecutionParentRef::delegate_child(test_execution_id("s1"))),
        ),
        ("c1", "command", NodeKindName::Command, 1, None),
        ("c2", "command", NodeKindName::Command, 2, None),
        ("seq1", "sequence", NodeKindName::Sequence, 1, None),
        (
            "seq1-session",
            "session",
            NodeKindName::Session,
            1,
            Some(ExecutionParentRef::sequence_child(test_execution_id(
                "seq1",
            ))),
        ),
        ("seq2", "sequence", NodeKindName::Sequence, 2, None),
        (
            "seq2-command",
            "command",
            NodeKindName::Command,
            1,
            Some(ExecutionParentRef::sequence_child(test_execution_id(
                "seq2",
            ))),
        ),
        ("f1", "fanout", NodeKindName::Fanout, 1, None),
        (
            "old",
            "child",
            NodeKindName::Session,
            1,
            Some(ExecutionParentRef::fanout_child(
                test_execution_id("f1"),
                Some(0),
                0,
            )),
        ),
        ("f2", "fanout", NodeKindName::Fanout, 2, None),
        (
            "item0",
            "child",
            NodeKindName::Session,
            1,
            Some(ExecutionParentRef::fanout_child(
                test_execution_id("f2"),
                Some(0),
                0,
            )),
        ),
        (
            "item1",
            "child",
            NodeKindName::Session,
            2,
            Some(ExecutionParentRef::fanout_child(
                test_execution_id("f2"),
                Some(1),
                0,
            )),
        ),
        (
            "item0-retry",
            "child",
            NodeKindName::Session,
            2,
            Some(ExecutionParentRef::fanout_child(
                test_execution_id("f2"),
                Some(0),
                0,
            )),
        ),
    ] {
        facts.push(WorkspaceStructureFact::NodeStarted {
            dynamic_fanout: false,
            execution_id: id.into(),
            node_execution_id: execution.into(),
            node_name: name.into(),
            kind,
            attempt,
            parent,
            timestamp: 2.0,
        });
    }
    WorkspaceTreeProjector::project(&mut tree, facts).unwrap();
    tree.record_executions(vec![WorkspaceExecution {
        unreadable_reason: None,
        started_at: 0.0,
        execution_id: id.into(),
        launched_as: ExecutionTreeLaunch::Workflow,
        worktree_path: "/repo".into(),
        workflow_name: "review".into(),
        status: ExecutionStatus::Running,
        updated_at: 2.0,
        archive: None,
        session: None,
    }]);
    // When
    let rows = tree.card_executions();
    // Then
    assert_eq!(rows[0].1.node_count(), 11);
    assert_eq!(
        rows[0]
            .1
            .leaves
            .iter()
            .map(|node| node.node_execution_id.as_deref().unwrap())
            .collect::<Vec<_>>(),
        [
            "s1",
            "s2",
            "delegated",
            "c1",
            "c2",
            "seq1-session",
            "seq2-command",
            "old",
            "item0",
            "item1",
            "item0-retry"
        ]
    );
}

#[test]
fn test_カード集計_delegateの各発火と入れ子の部分木を数える() {
    use crate::domain::workflow::ExecutionParentRef;
    // Given
    for kind in [
        NodeKindName::Session,
        NodeKindName::Command,
        NodeKindName::Sequence,
        NodeKindName::Fanout,
    ] {
        let mut tree = WorkspaceTree::empty("/repo");
        let mut facts = vec![
            WorkspaceStructureFact::WorkflowStarted {
                execution_id: "00000000-0000-4000-8000-000000001204".into(),
                workflow_name: "review".into(),
                worktree_path: "/repo".into(),

                timestamp: 1.0,
            },
            WorkspaceStructureFact::NodeStarted {
                dynamic_fanout: false,
                execution_id: "00000000-0000-4000-8000-000000001204".into(),
                node_execution_id: "parent".into(),
                node_name: "parent".into(),
                kind: NodeKindName::Session,
                attempt: 1,
                parent: None,
                timestamp: 2.0,
            },
        ];
        for attempt in 1..=2 {
            let child = format!("child-{attempt}");
            facts.push(WorkspaceStructureFact::NodeStarted {
                dynamic_fanout: false,
                execution_id: "00000000-0000-4000-8000-000000001204".into(),
                node_execution_id: child.clone(),
                node_name: "child".into(),
                kind,
                attempt,
                parent: Some(ExecutionParentRef::delegate_child(test_execution_id(
                    "parent",
                ))),
                timestamp: 3.0,
            });
            if kind == NodeKindName::Command {
                continue;
            }
            let session = if kind == NodeKindName::Session {
                child.clone()
            } else {
                let session = format!("session-{attempt}");
                facts.push(WorkspaceStructureFact::NodeStarted {
                    dynamic_fanout: false,
                    execution_id: "00000000-0000-4000-8000-000000001204".into(),
                    node_execution_id: session.clone(),
                    node_name: "session".into(),
                    kind: NodeKindName::Session,
                    attempt: 1,
                    parent: Some(if kind == NodeKindName::Sequence {
                        ExecutionParentRef::sequence_child(test_execution_id(&child))
                    } else {
                        ExecutionParentRef::fanout_child(test_execution_id(&child), Some(0), 0)
                    }),
                    timestamp: 4.0,
                });
                session
            };
            for nested_attempt in 1..=2 {
                let nested = format!("nested-{attempt}-{nested_attempt}");
                facts.extend([
                    WorkspaceStructureFact::NodeStarted {
                        dynamic_fanout: false,
                        execution_id: "00000000-0000-4000-8000-000000001204".into(),
                        node_execution_id: nested.clone(),
                        node_name: "nested".into(),
                        kind: NodeKindName::Command,
                        attempt: nested_attempt,
                        parent: Some(ExecutionParentRef::delegate_child(test_execution_id(
                            &session,
                        ))),
                        timestamp: 5.0,
                    },
                    WorkspaceStructureFact::NodeCompleted {
                        execution_id: "00000000-0000-4000-8000-000000001204".into(),
                        node_execution_id: nested,
                        timestamp: 6.0,
                    },
                ]);
            }
            facts.extend([
                WorkspaceStructureFact::NodeAgentBound {
                    execution_id: "00000000-0000-4000-8000-000000001204".into(),
                    node_execution_id: session.clone(),
                    session_id: format!("agent-{attempt}"),
                    timestamp: 4.0,
                },
                WorkspaceStructureFact::NodeActivityProjected {
                    execution_id: "00000000-0000-4000-8000-000000001204".into(),
                    node_execution_id: session.clone(),
                    activity: crate::domain::workflow::AgentSessionActivity::AwaitingInstruction,
                },
                WorkspaceStructureFact::NodeCompleted {
                    execution_id: "00000000-0000-4000-8000-000000001204".into(),
                    node_execution_id: session,
                    timestamp: 6.0,
                },
            ]);
        }
        WorkspaceTreeProjector::project(&mut tree, facts).unwrap();
        tree.record_executions(vec![WorkspaceExecution {
            unreadable_reason: None,
            started_at: 0.0,
            execution_id: "00000000-0000-4000-8000-000000001204".into(),
            launched_as: ExecutionTreeLaunch::Workflow,
            worktree_path: "/repo".into(),
            workflow_name: "review".into(),
            status: ExecutionStatus::Running,
            updated_at: 6.0,
            archive: None,
            session: None,
        }]);
        tree.observe_background_failure("parent", "needs attention");
        // When
        let rows = tree.card_executions();
        // Then
        assert_eq!(
            rows[0].1.node_count(),
            if kind == NodeKindName::Command { 3 } else { 7 }
        );
    }
}

#[test]
fn test_カード集計_retry履歴とその部分木を除き置き換え後の部分木を数える() {
    use crate::domain::workflow::ExecutionParentRef;
    // Given
    for kind in [
        NodeKindName::Session,
        NodeKindName::Command,
        NodeKindName::Sequence,
        NodeKindName::Fanout,
    ] {
        let mut tree = WorkspaceTree::empty("/repo");
        let mut facts = vec![WorkspaceStructureFact::WorkflowStarted {
            execution_id: "00000000-0000-4000-8000-000000001204".into(),
            workflow_name: "review".into(),
            worktree_path: "/repo".into(),

            timestamp: 1.0,
        }];
        for (attempt, id) in [(1, "past"), (2, "current")] {
            facts.push(WorkspaceStructureFact::NodeStarted {
                dynamic_fanout: false,
                execution_id: "00000000-0000-4000-8000-000000001204".into(),
                node_execution_id: id.into(),
                node_name: "work".into(),
                kind,
                attempt,
                parent: None,
                timestamp: 2.0,
            });
            if kind == NodeKindName::Command {
                continue;
            }
            let session = format!("{id}-session");
            facts.push(WorkspaceStructureFact::NodeStarted {
                dynamic_fanout: false,
                execution_id: "00000000-0000-4000-8000-000000001204".into(),
                node_execution_id: session.clone(),
                node_name: "session".into(),
                kind: NodeKindName::Session,
                attempt: 1,
                parent: Some(match kind {
                    NodeKindName::Session => {
                        ExecutionParentRef::delegate_child(test_execution_id(id))
                    }
                    NodeKindName::Sequence => {
                        ExecutionParentRef::sequence_child(test_execution_id(id))
                    }
                    _ => ExecutionParentRef::fanout_child(test_execution_id(id), Some(0), 0),
                }),
                timestamp: 3.0,
            });
            facts.push(WorkspaceStructureFact::NodeStarted {
                dynamic_fanout: false,
                execution_id: "00000000-0000-4000-8000-000000001204".into(),
                node_execution_id: format!("{id}-command"),
                node_name: "command".into(),
                kind: NodeKindName::Command,
                attempt: 1,
                parent: Some(ExecutionParentRef::delegate_child(test_execution_id(
                    session,
                ))),
                timestamp: 4.0,
            });
        }
        facts.extend([
            WorkspaceStructureFact::NodeCompleted {
                execution_id: "00000000-0000-4000-8000-000000001204".into(),
                node_execution_id: "past".into(),
                timestamp: 5.0,
            },
            WorkspaceStructureFact::NodeRetryLinked {
                execution_id: "00000000-0000-4000-8000-000000001204".into(),
                node_execution_id: "current".into(),
                predecessor_node_execution_id: "past".into(),
            },
        ]);
        WorkspaceTreeProjector::project(&mut tree, facts).unwrap();
        tree.record_executions(vec![WorkspaceExecution {
            unreadable_reason: None,
            started_at: 0.0,
            execution_id: "00000000-0000-4000-8000-000000001204".into(),
            launched_as: ExecutionTreeLaunch::Workflow,
            worktree_path: "/repo".into(),
            workflow_name: "review".into(),
            status: ExecutionStatus::Running,
            updated_at: 5.0,
            archive: None,
            session: None,
        }]);
        // When
        let rows = tree.card_executions();
        // Then
        let expected = if kind == NodeKindName::Session {
            vec!["current", "current-session", "current-command"]
        } else if kind == NodeKindName::Command {
            vec!["current"]
        } else {
            vec!["current-session", "current-command"]
        };
        assert_eq!(rows[0].1.node_count(), expected.len());
        assert_eq!(
            rows[0]
                .1
                .leaves
                .iter()
                .map(|node| node.node_execution_id.as_deref().unwrap())
                .collect::<Vec<_>>(),
            expected
        );
    }
}
