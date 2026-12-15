use super::*;
use crate::domain::workflow::entities::workflow_execution::test_helpers::definition_fixture as fixture;
use crate::domain::workflow::services::test_helpers::execution_id as test_execution_id;
use crate::domain::workflow::NodeExecutionId;
use crate::domain::workflow::{
    ApprovalGrantedFact, ArtifactProducedFact, ExecutionParentRef, ExecutionTreeLaunch,
    NodeFactMeta, ProcessExitedFact, StartedFact, StopReceivedFact, SubmitReceivedFact,
    WorkflowDefinitionContent,
};

struct Log {
    root: TreeRootFact,
    records: Vec<NodeFactRecord>,
}

impl Log {
    fn new(definition: WorkflowDefinitionContent) -> Self {
        Self {
            root: TreeRootFact {
                repository_root: Some("/repo".into()),
                workspace_identity: "/repo".into(),
                worktree_path: "/repo".into(),
                request: String::new(),
                workflow_name: definition.name.clone(),
                definition: Some(definition.load(&mut crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id).unwrap()),
                launched_as: ExecutionTreeLaunch::Workflow,
            },
            records: Vec::new(),
        }
    }

    fn start(&mut self, id: &str, name: &str, parent: Option<ExecutionParentRef>, attempt: u32) {
        let id = NodeExecutionId::new(id.into()).unwrap();
        let workflow = self.root.definition.as_ref().unwrap();
        let definition_id = workflow.ids_by_display_name(name).pop().unwrap();
        let definition = workflow.node(&definition_id).unwrap();
        let meta = NodeFactMeta {
            tree_id: "tree".into(),
            node_execution_id: id.clone(),
            node_name: name.into(),
            kind: definition.kind_name(),
            parent_id: parent.as_ref().map(|parent| parent.parent_id.clone()),
            attempt,
        };
        let root = parent.is_none().then(|| Box::new(self.root.clone()));
        self.push(
            meta,
            NodeFact::Started(StartedFact {
                definition_id,
                inheritance:
                    crate::domain::workflow::value_objects::ConversationInheritance::Never {
                        worktree: crate::domain::workflow::WorktreeInheritance::new(
                            definition.worktree,
                        )
                        .for_attempt(self.root.repository_root.as_deref(), &id, attempt)
                        .unwrap(),
                    },
                parent,
                root,
            }),
        );
    }

    fn push(&mut self, meta: NodeFactMeta, fact: NodeFact) {
        let seq = self.records.len() as i64 + 1;
        self.records.push(NodeFactRecord {
            meta,
            fact,
            seq,
            timestamp_ms: seq * 1000,
        });
    }

    fn fact(&mut self, id: &str, fact: NodeFact) {
        let meta = self
            .records
            .iter()
            .find(|record| record.meta.node_execution_id == id)
            .unwrap()
            .meta
            .clone();
        self.push(meta, fact);
    }

    fn submit(&mut self, id: &str, value: Option<WorkflowValue>) {
        self.fact(
            id,
            NodeFact::SubmitReceived(SubmitReceivedFact { request_id: None }),
        );
        if let Some(value) = value {
            self.fact(
                id,
                NodeFact::ArtifactProduced(ArtifactProducedFact {
                    contract: None,
                    value,
                    request_id: None,
                }),
            );
        }
    }

    fn stop(&mut self, id: &str) {
        self.fact(
            id,
            NodeFact::StopReceived(StopReceivedFact {
                result_summary: None,
                token_usage: None,
            }),
        );
    }

    fn output(&self, name: &str) -> Option<Artifact> {
        let result = fact_replay::without_tree_fold(|| {
            latest_artifact_by_display_name("tree", &self.records, name)
        })
        .unwrap();
        let tree = fact_replay::fold_execution_tree("tree", &self.records)
            .unwrap()
            .unwrap();
        let nodes = tree.aggregate.node_executions();
        let last_submitted = self
            .records
            .iter()
            .rev()
            .filter(|record| {
                record.meta.node_name == name
                    && matches!(
                        record.fact,
                        NodeFact::SubmitReceived(_) | NodeFact::ArtifactProduced(_)
                    )
            })
            .find_map(|record| {
                nodes.iter().find(|node| {
                    node.id == record.meta.node_execution_id && node.artifact.is_some()
                })
            });
        let expected = last_submitted.or_else(|| {
            nodes
                .iter()
                .filter(|node| node.node_name == name && node.artifact.is_some())
                .max_by(|left, right| {
                    left.completed_at
                        .unwrap_or(left.started_at)
                        .total_cmp(&right.completed_at.unwrap_or(right.started_at))
                })
        });
        assert_eq!(
            result.as_ref().map(|artifact| &artifact.value),
            expected.and_then(|node| node.artifact.as_ref())
        );
        result
    }
}

#[test]
fn test_終端の成果_定義なしで子孫を復元し終端後の事実を無視する() {
    {
        let terminal = NodeFact::ExecutionCompleted;
        for keep_definition in [false, true] {
            // Given
            let mut log = Log::new({
                use crate::domain::workflow::*;
                fixture::workflow(
                    "test",
                    vec![
                        fixture::sequence(
                            "main",
                            vec![
                                ChildEntry::reference("group"),
                                ChildEntry::reference("other"),
                            ],
                        ),
                        NodeDefinition {
                            worktree: Some(WorktreeMode::Isolated),
                            ..fixture::fanout("group", vec![ChildEntry::reference("work")], None)
                        },
                        NodeDefinition {
                            worktree: Some(WorktreeMode::Isolated),
                            ..fixture::codex_session("work")
                        },
                        fixture::command("other", "true"),
                    ],
                )
            });
            log.start("main-id", "main", None, 1);
            log.start(
                "group-id",
                "group",
                Some(ExecutionParentRef::sequence_child(
                    NodeExecutionId::new("main-id".into()).unwrap(),
                )),
                1,
            );
            log.start(
                "work-id",
                "work",
                Some(ExecutionParentRef::fanout_child(
                    NodeExecutionId::new("group-id".into()).unwrap(),
                    None,
                    0,
                )),
                1,
            );
            log.submit(
                "work-id",
                Some(WorkflowValue::Object(
                    [("answer".into(), WorkflowValue::String("kept".into()))].into(),
                )),
            );
            log.stop("work-id");
            log.start(
                "other-id",
                "other",
                Some(ExecutionParentRef::sequence_child(
                    NodeExecutionId::new("main-id".into()).unwrap(),
                )),
                1,
            );
            log.fact("main-id", terminal.clone());
            if !keep_definition {
                let NodeFact::Started(started) = &mut log.records[0].fact else {
                    panic!()
                };
                started.root.as_mut().unwrap().definition = None;
            }
            // When / Then
            let group = log.output("group");
            if keep_definition || matches!(terminal, NodeFact::ExecutionCompleted) {
                let group = group.unwrap();
                assert_eq!(
                    group
                        .value
                        .get("work")
                        .unwrap()
                        .get("answer")
                        .unwrap()
                        .as_str()
                        .unwrap(),
                    "kept"
                );
                assert_eq!(group.produced_at, if keep_definition { 6.0 } else { 8.0 });
            } else {
                assert!(group.is_none());
            }
            let output = log.output("work").unwrap();
            assert_eq!(
                output.value.get("answer").unwrap().as_str().unwrap(),
                "kept"
            );
            assert_eq!(
                output
                    .value
                    .get("worktree")
                    .unwrap()
                    .get("branch")
                    .unwrap()
                    .as_str()
                    .unwrap(),
                "releash/isolated/work-id-a1"
            );
            log.submit(
                "work-id",
                Some(WorkflowValue::Object(
                    [("answer".into(), WorkflowValue::String("late".into()))].into(),
                )),
            );
            assert_eq!(log.output("work").unwrap(), output);
            if finished_without_definition(&log.records) {
                assert!(log.output("missing").is_none());
            } else {
                assert!(latest_artifact_by_display_name("tree", &log.records, "missing").is_err());
            }
        }
    }
}

#[test]
fn test_終端の成果_保存されたcontractを定義なしで保持する() {
    // Given
    let mut log = Log::new({
        use crate::domain::workflow::*;
        fixture::workflow(
            "test",
            vec![NodeDefinition {
                worktree: Some(WorktreeMode::Isolated),
                ..fixture::codex_session("main")
            }],
        )
    });
    log.start("main-id", "main", None, 1);
    log.submit(
        "main-id",
        Some(WorkflowValue::Object(
            [("answer".into(), WorkflowValue::String("kept".into()))].into(),
        )),
    );
    let NodeFact::ArtifactProduced(fact) = &mut log.records[2].fact else {
        panic!()
    };
    fact.contract = Some("stored-result".into());
    log.stop("main-id");
    log.fact("main-id", NodeFact::ExecutionCompleted);
    let NodeFact::Started(started) = &mut log.records[0].fact else {
        panic!()
    };
    started.root.as_mut().unwrap().definition = None;
    // When
    let output = fact_replay::without_tree_fold(|| {
        latest_artifact_by_display_name("tree", &log.records, "main")
    })
    .unwrap()
    .unwrap();
    // Then
    assert_eq!(output.contract.as_deref(), Some("stored-result"));
    assert_eq!(
        output.value.get("answer").unwrap().as_str().unwrap(),
        "kept"
    );
}

#[test]
fn test_隔離合成子の成果_sequenceとfanoutが未完了時は未提出で完了後は子とworktreeを返す() {
    for kind in ["sequence", "fanout"] {
        // Given
        let mut log = Log::new({
            use crate::domain::workflow::*;
            fixture::workflow(
                "test",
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
                    NodeDefinition {
                        worktree: Some(WorktreeMode::Isolated),
                        ..fixture::codex_session("work")
                    },
                ],
            )
        });
        log.start("main-id", "main", None, 1);
        let parent = if kind == "sequence" {
            ExecutionParentRef::sequence_child(NodeExecutionId::new("main-id".into()).unwrap())
        } else {
            ExecutionParentRef::fanout_child(
                NodeExecutionId::new("main-id".into()).unwrap(),
                None,
                0,
            )
        };
        log.start("work-id", "work", Some(parent), 2);
        // When / Then
        assert!(log.output("main").is_none());
        log.submit("work-id", None);
        assert!(log.output("main").is_none());
        log.stop("work-id");
        let output = log.output("main").unwrap();
        assert_eq!(
            output
                .value
                .get("worktree")
                .unwrap()
                .get("branch")
                .unwrap()
                .as_str()
                .unwrap(),
            "releash/isolated/main-id-a1"
        );
        assert_eq!(
            output
                .value
                .get("work")
                .unwrap()
                .get("worktree")
                .unwrap()
                .get("branch")
                .unwrap()
                .as_str()
                .unwrap(),
            "releash/isolated/work-id-a2"
        );
        assert_eq!(output.produced_at, 4.0);
    }
}

#[test]
fn test_隔離合成子の成果_入れ子と同名slotを混ぜず最後に完了した成果を選ぶ() {
    // Given
    let mut log = Log::new({
        use crate::domain::workflow::*;
        fixture::workflow(
            "test",
            vec![
                fixture::fanout(
                    "main",
                    vec![ChildEntry::reference("part")],
                    Some(ItemsSource::Literal(vec![
                        WorkflowValue::String("x".into()),
                        WorkflowValue::String("y".into()),
                    ])),
                ),
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::sequence("part", vec![ChildEntry::reference("work")])
                },
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::codex_session("work")
                },
            ],
        )
    });
    log.start("main-id", "main", None, 1);
    for (index, id) in [(0, "first"), (1, "second")] {
        log.start(
            id,
            "part",
            Some(ExecutionParentRef::fanout_child(
                NodeExecutionId::new("main-id".into()).unwrap(),
                Some(index),
                0,
            )),
            1,
        );
        log.start(
            &format!("{id}-work"),
            "work",
            Some(ExecutionParentRef::sequence_child(
                NodeExecutionId::new(id.into()).unwrap(),
            )),
            1,
        );
    }
    // When / Then
    for id in ["second", "first"] {
        log.submit(&format!("{id}-work"), None);
        log.stop(&format!("{id}-work"));
        let output = log.output("part").unwrap();
        assert_eq!(
            output
                .value
                .get("worktree")
                .unwrap()
                .get("branch")
                .unwrap()
                .as_str()
                .unwrap(),
            format!("releash/isolated/{id}-a1")
        );
        assert_eq!(
            output
                .value
                .get("work")
                .unwrap()
                .get("worktree")
                .unwrap()
                .get("branch")
                .unwrap()
                .as_str()
                .unwrap(),
            format!("releash/isolated/{id}-work-a1")
        );
    }
    assert!(log.output("main").is_some());
}

#[test]
fn test_隔離合成子の成果_承認までは未提出でarchive後も確定済みの成果を保持する() {
    // Given
    let mut log = Log::new({
        use crate::domain::workflow::*;
        fixture::workflow(
            "test",
            vec![
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    completion: NodeCompletion {
                        require: Some(CompletionRequirement::Approval),
                        ..Default::default()
                    },
                    ..fixture::sequence("main", vec![ChildEntry::reference("work")])
                },
                fixture::codex_session("work"),
            ],
        )
    });
    log.start("main-id", "main", None, 1);
    log.start(
        "work-id",
        "work",
        Some(ExecutionParentRef::sequence_child(
            NodeExecutionId::new("main-id".into()).unwrap(),
        )),
        1,
    );
    log.submit("work-id", None);
    log.stop("work-id");
    // When / Then
    assert!(log.output("main").is_none());
    log.fact(
        "main-id",
        NodeFact::ApprovalGranted(ApprovalGrantedFact { comment: None }),
    );
    let output = log.output("main").unwrap();
    assert_eq!(output.produced_at, 5.0);
    log.fact(
        "main-id",
        NodeFact::ArchiveRequested(crate::domain::workflow::ArchiveRequestedFact {
            archived_at: 8.0,
        }),
    );
    assert_eq!(log.output("main"), Some(output));
}

#[test]
fn test_隔離合成子の成果_失敗したslotの再試行では旧attemptの成果を混ぜない() {
    // Given
    let mut log = Log::new({
        use crate::domain::workflow::*;
        fixture::workflow(
            "test",
            vec![
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::fanout("main", vec![ChildEntry::reference("work")], None)
                },
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::command("work", "true")
                },
            ],
        )
    });
    log.start("main-id", "main", None, 1);
    let parent =
        ExecutionParentRef::fanout_child(NodeExecutionId::new("main-id".into()).unwrap(), None, 0);
    log.start("old", "work", Some(parent.clone()), 1);
    log.fact(
        "old",
        NodeFact::ProcessExited(ProcessExitedFact {
            failure_kind: None,
            exit_code: Some(1),
            result_summary: None,
            failure_reason: None,
        }),
    );
    assert!(log.output("main").is_none());
    log.fact("old", NodeFact::RetryRequested);
    log.start("new", "work", Some(parent), 2);
    // When / Then
    assert!(log.output("main").is_none());
    log.fact(
        "new",
        NodeFact::ProcessExited(ProcessExitedFact {
            failure_kind: None,
            exit_code: Some(0),
            result_summary: None,
            failure_reason: None,
        }),
    );
    let output = log.output("main").unwrap();
    assert_eq!(
        output
            .value
            .get("work")
            .unwrap()
            .get("worktree")
            .unwrap()
            .get("branch")
            .unwrap()
            .as_str()
            .unwrap(),
        "releash/isolated/new-a2"
    );
}

#[test]
fn test_隔離合成子の成果_途中のarchiveと欠損したrepository_rootから成果を捏造しない() {
    // Given
    let mut log = Log::new({
        use crate::domain::workflow::*;
        fixture::workflow(
            "test",
            vec![
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::sequence("main", vec![ChildEntry::reference("work")])
                },
                fixture::codex_session("work"),
            ],
        )
    });
    log.start("main-id", "main", None, 1);
    log.start(
        "work-id",
        "work",
        Some(ExecutionParentRef::sequence_child(
            NodeExecutionId::new("main-id".into()).unwrap(),
        )),
        1,
    );
    log.submit("work-id", None);
    log.fact(
        "main-id",
        NodeFact::ArchiveRequested(crate::domain::workflow::ArchiveRequestedFact {
            archived_at: 8.0,
        }),
    );
    // When / Then
    assert!(log.output("main").is_none());
    log.records.pop();
    log.stop("work-id");
    let NodeFact::Started(started) = &mut log.records[0].fact else {
        unreachable!()
    };
    started.root.as_mut().unwrap().repository_root = None;
    assert!(latest_artifact_by_display_name("tree", &log.records, "main").is_err());
}

#[test]
fn test_隔離合成子の成果_fanoutのprocess終了だけでは成果を生成しない() {
    // Given
    let mut log = Log::new({
        use crate::domain::workflow::*;
        fixture::workflow(
            "test",
            vec![
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::fanout(
                        "main",
                        vec![
                            ChildEntry::reference("failed"),
                            ChildEntry::reference("done"),
                        ],
                        None,
                    )
                },
                fixture::command("failed", "true"),
                fixture::codex_session("done"),
            ],
        )
    });
    log.start("main-id", "main", None, 1);
    log.start(
        "failed-id",
        "failed",
        Some(ExecutionParentRef::fanout_child(
            NodeExecutionId::new("main-id".into()).unwrap(),
            None,
            0,
        )),
        1,
    );
    log.start(
        "done-id",
        "done",
        Some(ExecutionParentRef::fanout_child(
            NodeExecutionId::new("main-id".into()).unwrap(),
            None,
            1,
        )),
        1,
    );
    log.fact(
        "failed-id",
        NodeFact::ProcessExited(ProcessExitedFact {
            failure_kind: None,
            exit_code: Some(1),
            result_summary: None,
            failure_reason: None,
        }),
    );
    log.submit("done-id", None);
    log.stop("done-id");
    // When / Then
    assert!(log.output("main").is_none());
}

#[test]
fn test_隔離合成子の成果_動的itemsは開始時の兄弟成果から件数を得る() {
    // Given
    let mut log = Log::new({
        use crate::domain::workflow::*;
        fixture::workflow(
            "test",
            vec![
                fixture::sequence(
                    "main",
                    vec![
                        ChildEntry::reference("produce"),
                        ChildEntry::reference("part"),
                    ],
                ),
                fixture::codex_session("produce"),
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::fanout(
                        "part",
                        vec![ChildEntry::reference("work")],
                        Some(ItemsSource::artifact_field("produce.items").unwrap()),
                    )
                },
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::codex_session("work")
                },
            ],
        )
    });
    log.start("main-id", "main", None, 1);
    log.start(
        "produce-id",
        "produce",
        Some(ExecutionParentRef::sequence_child(
            NodeExecutionId::new("main-id".into()).unwrap(),
        )),
        1,
    );
    log.submit(
        "produce-id",
        Some(WorkflowValue::Object(
            [(
                "items".into(),
                WorkflowValue::List(vec![
                    WorkflowValue::String("x".into()),
                    WorkflowValue::String("y".into()),
                ]),
            )]
            .into(),
        )),
    );
    log.stop("produce-id");
    log.start(
        "part-id",
        "part",
        Some(ExecutionParentRef::sequence_child(
            NodeExecutionId::new("main-id".into()).unwrap(),
        )),
        1,
    );
    for index in 0..2 {
        let id = format!("work-{index}");
        log.start(
            &id,
            "work",
            Some(ExecutionParentRef::fanout_child(
                NodeExecutionId::new("part-id".into()).unwrap(),
                Some(index),
                0,
            )),
            1,
        );
        log.submit(&id, None);
        log.stop(&id);
        if index == 0 {
            assert!(log.output("part").is_none());
        }
    }
    // When / Then
    let output = log.output("part").unwrap();
    for index in 0..2 {
        assert_eq!(
            output
                .value
                .get(&index.to_string())
                .unwrap()
                .get("worktree")
                .unwrap()
                .get("branch")
                .unwrap()
                .as_str()
                .unwrap(),
            format!("releash/isolated/work-{index}-a1")
        );
    }
}

#[test]
fn test_隔離合成子の成果_sequenceは未実行のchildを含めず明示終端で完了する() {
    // Given
    let mut log = Log::new({
        use crate::domain::workflow::*;
        fixture::workflow(
            "test",
            vec![
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::sequence(
                        "main",
                        vec![
                            ChildEntry {
                                rules: Some(vec![]),
                                ..ChildEntry::reference("work")
                            },
                            ChildEntry::reference("skipped"),
                        ],
                    )
                },
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::codex_session("work")
                },
                fixture::codex_session("skipped"),
            ],
        )
    });
    log.start("main-id", "main", None, 1);
    log.start(
        "work-id",
        "work",
        Some(ExecutionParentRef::sequence_child(
            NodeExecutionId::new("main-id".into()).unwrap(),
        )),
        1,
    );
    log.submit("work-id", None);
    log.stop("work-id");
    // When / Then
    let output = log.output("main").unwrap();
    assert!(output.value.get("skipped").is_none());
    assert!(output.value.get("work").is_some());
}

#[test]
fn test_隔離合成子の成果_破損した実行木を成果に置き換えない() {
    // Given
    let mut log = Log::new({
        use crate::domain::workflow::*;
        fixture::workflow(
            "test",
            vec![
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::sequence("main", vec![ChildEntry::reference("work")])
                },
                fixture::codex_session("work"),
            ],
        )
    });
    log.start("main-id", "main", None, 1);
    log.start(
        "work-id",
        "work",
        Some(ExecutionParentRef::sequence_child(
            NodeExecutionId::new("main-id".into()).unwrap(),
        )),
        1,
    );
    log.submit("work-id", None);
    log.stop("work-id");
    // When / Then
    assert!(latest_artifact_by_display_name("other-tree", &log.records, "main").is_err());
    assert!(latest_artifact_by_display_name("tree", &log.records[1..], "main").is_err());
    assert!(latest_artifact_by_display_name("tree", &log.records[2..], "main").is_err());
}

#[test]
fn test_隔離合成子の成果_同じtimestampの遅延事実で完了順を変えない() {
    // Given
    let mut log = Log::new({
        use crate::domain::workflow::*;
        fixture::workflow(
            "test",
            vec![
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::fanout(
                        "main",
                        vec![
                            ChildEntry::reference("failed"),
                            ChildEntry::reference("done"),
                        ],
                        None,
                    )
                },
                fixture::command("failed", "true"),
                fixture::codex_session("done"),
            ],
        )
    });
    log.start("main-id", "main", None, 1);
    log.start(
        "failed-id",
        "failed",
        Some(ExecutionParentRef::fanout_child(
            NodeExecutionId::new("main-id".into()).unwrap(),
            None,
            0,
        )),
        1,
    );
    log.start(
        "done-id",
        "done",
        Some(ExecutionParentRef::fanout_child(
            NodeExecutionId::new("main-id".into()).unwrap(),
            None,
            1,
        )),
        1,
    );
    log.fact(
        "failed-id",
        NodeFact::ArtifactProduced(ArtifactProducedFact {
            contract: None,
            value: WorkflowValue::Object(
                [
                    ("ok".into(), WorkflowValue::Boolean(false)),
                    ("exit_code".into(), WorkflowValue::Integer(1_i64.into())),
                ]
                .into(),
            ),
            request_id: None,
        }),
    );
    log.fact(
        "failed-id",
        NodeFact::ProcessExited(ProcessExitedFact {
            failure_kind: None,
            exit_code: Some(0),
            result_summary: None,
            failure_reason: None,
        }),
    );
    log.submit("done-id", None);
    log.stop("done-id");
    log.fact(
        "failed-id",
        NodeFact::ProcessExited(ProcessExitedFact {
            failure_kind: None,
            exit_code: Some(0),
            result_summary: None,
            failure_reason: None,
        }),
    );
    for record in &mut log.records {
        record.timestamp_ms = 1000;
    }
    // When / Then
    assert_eq!(log.output("main").unwrap().produced_at, 1.0);
}

#[test]
fn test_隔離合成子の成果_sequenceのループでは最後のattemptだけを統合する() {
    // Given
    let mut log = Log::new({
        use crate::domain::workflow::*;
        fixture::workflow(
            "test",
            vec![
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::sequence(
                        "main",
                        vec![
                            ChildEntry::reference("work"),
                            ChildEntry {
                                rules: Some(vec![
                                    Rule::LoopGuard {
                                        max_iterations: 2,
                                        on_exhausted: "done".into(),
                                    },
                                    Rule::Next("work".into()),
                                ]),
                                ..ChildEntry::reference("again")
                            },
                            ChildEntry::reference("done"),
                        ],
                    )
                },
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::codex_session("work")
                },
                fixture::codex_session("again"),
                fixture::codex_session("done"),
            ],
        )
    });
    log.start("main-id", "main", None, 1);
    for attempt in 1..=2 {
        for name in ["work", "again"] {
            let id = format!("{name}-{attempt}");
            log.start(
                &id,
                name,
                Some(ExecutionParentRef::sequence_child(
                    NodeExecutionId::new("main-id".into()).unwrap(),
                )),
                attempt,
            );
            log.submit(&id, None);
            log.stop(&id);
            assert!(log.output("main").is_none());
        }
    }
    log.start(
        "done-id",
        "done",
        Some(ExecutionParentRef::sequence_child(
            NodeExecutionId::new("main-id".into()).unwrap(),
        )),
        1,
    );
    log.submit("done-id", None);
    log.stop("done-id");
    // When / Then
    let output = log.output("main").unwrap();
    assert_eq!(
        output
            .value
            .get("work")
            .unwrap()
            .get("worktree")
            .unwrap()
            .get("branch")
            .unwrap()
            .as_str()
            .unwrap(),
        "releash/isolated/work-2-a2"
    );
}

#[test]
fn test_隔離合成子の成果_別nodeの事実を挟んだ提出と成果を一対にしない() {
    // Given
    let mut log = Log::new({
        use crate::domain::workflow::*;
        fixture::workflow(
            "test",
            vec![
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::fanout(
                        "main",
                        vec![
                            ChildEntry::reference("work"),
                            ChildEntry::reference("observer"),
                        ],
                        None,
                    )
                },
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::codex_session("work")
                },
                fixture::codex_session("observer"),
            ],
        )
    });
    log.start("main-id", "main", None, 1);
    log.start(
        "work-id",
        "work",
        Some(ExecutionParentRef::fanout_child(
            NodeExecutionId::new("main-id".into()).unwrap(),
            None,
            0,
        )),
        1,
    );
    log.start(
        "observer-id",
        "observer",
        Some(ExecutionParentRef::fanout_child(
            NodeExecutionId::new("main-id".into()).unwrap(),
            None,
            1,
        )),
        1,
    );
    log.stop("work-id");
    log.submit("work-id", None);
    log.submit("observer-id", None);
    log.fact(
        "work-id",
        NodeFact::ArtifactProduced(ArtifactProducedFact {
            contract: None,
            value: WorkflowValue::Object([("late".into(), WorkflowValue::Boolean(true))].into()),
            request_id: None,
        }),
    );
    log.stop("observer-id");
    // When / Then
    let output = log.output("main").unwrap();
    assert_eq!(
        output
            .value
            .get("work")
            .unwrap()
            .get("late")
            .unwrap()
            .as_bool()
            .unwrap(),
        true
    );
    assert_eq!(log.output("work").unwrap().produced_at, 5.0);
}

#[test]
fn test_隔離合成子の成果_合成子完了後の葉の成果更新は確定したmapへ混ぜない() {
    // Given
    let mut log = Log::new({
        use crate::domain::workflow::*;
        fixture::workflow(
            "test",
            vec![
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::sequence("main", vec![ChildEntry::reference("work")])
                },
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::codex_session("work")
                },
            ],
        )
    });
    log.start("main-id", "main", None, 1);
    log.start(
        "work-id",
        "work",
        Some(ExecutionParentRef::sequence_child(
            NodeExecutionId::new("main-id".into()).unwrap(),
        )),
        1,
    );
    log.submit("work-id", None);
    log.stop("work-id");
    let original = log.output("main").unwrap();
    log.fact(
        "work-id",
        NodeFact::ArtifactProduced(ArtifactProducedFact {
            contract: None,
            value: WorkflowValue::Object([("late".into(), WorkflowValue::Boolean(true))].into()),
            request_id: None,
        }),
    );
    // When / Then
    assert_eq!(log.output("main"), Some(original));
    assert_eq!(
        log.output("work")
            .unwrap()
            .value
            .get("late")
            .unwrap()
            .as_bool()
            .unwrap(),
        true
    );
}

#[test]
fn test_空の隔離fanout_保存事実だけからworktree成果と完了を復元する() {
    // Given
    let mut log = Log::new({
        use crate::domain::workflow::*;
        fixture::workflow(
            "test",
            vec![
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::fanout(
                        "main",
                        vec![ChildEntry::reference("work")],
                        Some(ItemsSource::Literal(vec![])),
                    )
                },
                fixture::codex_session("work"),
            ],
        )
    });
    log.start("main-id", "main", None, 1);
    // When
    let output = log.output("main").unwrap();
    let folded = fact_replay::fold_execution_tree("tree", &log.records)
        .unwrap()
        .unwrap();
    // Then
    assert_eq!(
        output.value,
        WorkflowValue::Object(
            [(
                "worktree".into(),
                WorkflowValue::Object(
                    [
                        (
                            "branch".into(),
                            WorkflowValue::String("releash/isolated/main-id-a1".into())
                        ),
                        (
                            "path".into(),
                            WorkflowValue::String(
                                "/repo-worktrees/.releash-isolated/main-id-a1".into()
                            )
                        )
                    ]
                    .into()
                )
            )]
            .into()
        )
    );
    assert_eq!(folded.aggregate.node_execution(&test_execution_id("main-id")).unwrap().status, crate::domain::workflow::entities::workflow_execution::RuntimeNodeExecutionStatus::Completed);
    assert_eq!(
        folded.aggregate.read_model().status,
        crate::domain::workflow::ExecutionStatus::Completed
    );
}

#[test]
fn test_空の隔離fanout_承認待ちと生成失敗とarchiveを完了へ置き換えない() {
    // Given
    for outcome in ["approval", "failure", "archive"] {
        let mut log = Log::new({
            use crate::domain::workflow::*;
            fixture::workflow(
                "test",
                vec![
                    NodeDefinition {
                        worktree: Some(WorktreeMode::Isolated),
                        completion: NodeCompletion {
                            require: (outcome != "failure")
                                .then_some(CompletionRequirement::Approval),
                            ..Default::default()
                        },
                        ..fixture::fanout(
                            "main",
                            vec![ChildEntry::reference("work")],
                            Some(ItemsSource::Literal(vec![])),
                        )
                    },
                    fixture::codex_session("work"),
                ],
            )
        });
        log.start("main-id", "main", None, 1);
        // When
        match outcome {
            "failure" => log.fact(
                "main-id",
                NodeFact::RuntimeFailureObserved(
                    crate::domain::workflow::RuntimeFailureObservedFact {
                        reason: "creation failed".into(),
                        failure_kind:
                            crate::domain::workflow::NodeExecutionFailureKind::InfrastructureCrash,
                    },
                ),
            ),
            "archive" => log.fact(
                "main-id",
                NodeFact::ArchiveRequested(crate::domain::workflow::ArchiveRequestedFact {
                    archived_at: 8.0,
                }),
            ),
            _ => {}
        }
        // Then
        assert!(log.output("main").is_none());
        if outcome == "approval" {
            log.fact(
                "main-id",
                NodeFact::ApprovalGranted(ApprovalGrantedFact { comment: None }),
            );
            assert!(log.output("main").is_some());
        }
    }
}

#[test]
fn test_空の隔離fanout_動的itemsと後続nodeの事実をliveと同じ順で決着する() {
    // Given
    let mut log = Log::new({
        use crate::domain::workflow::*;
        fixture::workflow(
            "test",
            vec![
                fixture::sequence(
                    "main",
                    vec![
                        ChildEntry::reference("produce"),
                        ChildEntry::reference("part"),
                        ChildEntry::reference("next"),
                    ],
                ),
                fixture::codex_session("produce"),
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::fanout(
                        "part",
                        vec![ChildEntry::reference("work")],
                        Some(ItemsSource::artifact_field("produce.items").unwrap()),
                    )
                },
                fixture::codex_session("work"),
                fixture::codex_session("next"),
            ],
        )
    });
    log.start("main-id", "main", None, 1);
    log.start(
        "produce-id",
        "produce",
        Some(ExecutionParentRef::sequence_child(
            NodeExecutionId::new("main-id".into()).unwrap(),
        )),
        1,
    );
    log.submit(
        "produce-id",
        Some(WorkflowValue::Object(
            [("items".into(), WorkflowValue::List(vec![]))].into(),
        )),
    );
    log.stop("produce-id");
    log.start(
        "part-id",
        "part",
        Some(ExecutionParentRef::sequence_child(
            NodeExecutionId::new("main-id".into()).unwrap(),
        )),
        1,
    );
    // When
    let empty = log.output("part").unwrap();
    log.start(
        "next-id",
        "next",
        Some(ExecutionParentRef::sequence_child(
            NodeExecutionId::new("main-id".into()).unwrap(),
        )),
        1,
    );
    log.submit("next-id", None);
    log.stop("next-id");
    // Then
    assert_eq!(
        *log.output("main").unwrap().value.get("part").unwrap(),
        empty.value
    );
    assert_eq!(log.output("part"), Some(empty));
}

#[test]
fn test_空の隔離fanout_承認なしでも保存済みarchiveと後続failureを保持する() {
    // Given
    for parent_archive in [false, true] {
        for failure_after_archive in [false, true] {
            let mut log = Log::new({
                let mut definition = {
                    use crate::domain::workflow::*;
                    fixture::workflow(
                        "test",
                        vec![
                            NodeDefinition {
                                worktree: Some(WorktreeMode::Isolated),
                                ..fixture::fanout(
                                    "main",
                                    vec![ChildEntry::reference("work")],
                                    Some(ItemsSource::Literal(vec![])),
                                )
                            },
                            fixture::codex_session("work"),
                        ],
                    )
                };
                if parent_archive {
                    use crate::domain::workflow::*;
                    definition.nodes.insert(
                        0,
                        fixture::sequence("root", vec![ChildEntry::reference("main")]),
                    );
                }
                definition
            });
            let parent = parent_archive.then(|| {
                log.start("root-id", "root", None, 1);
                ExecutionParentRef::sequence_child(NodeExecutionId::new("root-id".into()).unwrap())
            });
            log.start("main-id", "main", parent, 1);
            log.fact(
                if parent_archive { "root-id" } else { "main-id" },
                NodeFact::ArchiveRequested(crate::domain::workflow::ArchiveRequestedFact {
                    archived_at: 8.0,
                }),
            );
            if failure_after_archive {
                log.fact("main-id", NodeFact::RuntimeFailureObserved(crate::domain::workflow::RuntimeFailureObservedFact {
                    reason: "creation failed".into(),
                    failure_kind: crate::domain::workflow::NodeExecutionFailureKind::InfrastructureCrash,
                }));
            }
            // When
            let output = log.output("main");
            let folded = fact_replay::fold_execution_tree("tree", &log.records)
                .unwrap()
                .unwrap();
            // Then
            assert!(output.is_none());
            assert_eq!(
                folded.aggregate.read_model().status,
                crate::domain::workflow::ExecutionStatus::Running
            );
            let node = folded
                .aggregate
                .node_execution(&test_execution_id("main-id"))
                .unwrap();
            assert!(node.artifact.is_none());
            assert_eq!(
                node.inheritance.own_worktree().unwrap().branch,
                "releash/isolated/main-id-a1"
            );
        }
    }
}

#[test]
fn test_隔離成果選択_提出順と完了順が逆転しても最後の提出を返す() {
    // Given
    let mut log = Log::new({
        use crate::domain::workflow::*;
        fixture::workflow(
            "test",
            vec![
                fixture::fanout(
                    "main",
                    vec![ChildEntry::reference("work")],
                    Some(ItemsSource::Literal(vec![
                        WorkflowValue::String("x".into()),
                        WorkflowValue::String("y".into()),
                    ])),
                ),
                NodeDefinition {
                    worktree: Some(WorktreeMode::Isolated),
                    ..fixture::codex_session("work")
                },
            ],
        )
    });
    log.start("main-id", "main", None, 1);
    log.start(
        "first",
        "work",
        Some(ExecutionParentRef::fanout_child(
            NodeExecutionId::new("main-id".into()).unwrap(),
            Some(0),
            0,
        )),
        2,
    );
    log.start(
        "second",
        "work",
        Some(ExecutionParentRef::fanout_child(
            NodeExecutionId::new("main-id".into()).unwrap(),
            Some(1),
            0,
        )),
        1,
    );
    log.submit("first", None);
    log.submit("second", None);
    log.stop("second");
    log.stop("first");
    // When
    let output = log.output("work").unwrap();
    // Then
    assert_eq!(
        output
            .value
            .get("worktree")
            .unwrap()
            .get("branch")
            .unwrap()
            .as_str()
            .unwrap(),
        "releash/isolated/second-a1"
    );
    let composite = log.output("main").unwrap();
    assert_eq!(
        composite
            .value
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
fn test_delegate_保存事実の再生は注入前後と同一内容の再提出と上限を保持する() {
    // Given
    let mut log = Log::new({
        use crate::domain::workflow::*;
        fixture::workflow(
            "test",
            vec![
                NodeDefinition {
                    artifact: Some("result".into()),
                    completion: NodeCompletion {
                        delegate: Some(SessionDelegate {
                            child: "check".into(),
                            inputs: vec![],
                            when: Predicate::Ref("child.passed".into()),
                            max_iterations: 2,
                        }),
                        ..Default::default()
                    },
                    ..fixture::codex_session("main")
                },
                NodeDefinition {
                    artifact: Some("result".into()),
                    ..fixture::codex_session("check")
                },
            ],
        )
    });
    log.start("parent", "main", None, 1);
    for round in 1..=2 {
        log.submit(
            "parent",
            Some(WorkflowValue::Object(
                [("done".into(), WorkflowValue::Boolean(false))].into(),
            )),
        );
        log.stop("parent");
        let id = format!("check-{round}");
        log.start(
            &id,
            "check",
            Some(ExecutionParentRef::delegate_child(
                NodeExecutionId::new("parent".into()).unwrap(),
            )),
            round,
        );
        log.submit(
            &id,
            Some(WorkflowValue::Object(
                [
                    ("passed".into(), WorkflowValue::Boolean(false)),
                    (
                        "round".into(),
                        WorkflowValue::Integer(i64::from(round).into()),
                    ),
                ]
                .into(),
            )),
        );
        log.stop(&id);
        // When / Then
        assert_eq!(
            log.output("main")
                .unwrap()
                .value
                .get("child")
                .unwrap()
                .get("round")
                .unwrap()
                .as_u64()
                .unwrap(),
            u64::from(round)
        );
        let tree = fact_replay::fold_execution_tree("tree", &log.records)
            .unwrap()
            .unwrap();
        assert_eq!(
            tree.aggregate
                .pending_delegate_injection(&test_execution_id("parent"))
                .unwrap()
                .child_execution_id
                .as_str(),
            id
        );
        assert!(tree.aggregate.advances_to_apply(&[]).is_empty());
        log.fact(
            "parent",
            NodeFact::DelegateResultInjected(NodeExecutionId::new(id).unwrap()),
        );
        let tree = fact_replay::fold_execution_tree("tree", &log.records)
            .unwrap()
            .unwrap();
        assert!(tree.aggregate.pending_delegate_injections().is_empty());
        assert_eq!(
            log.output("main")
                .unwrap()
                .value
                .get("child")
                .unwrap()
                .get("round")
                .unwrap()
                .as_u64()
                .unwrap(),
            u64::from(round)
        );
    }
    log.submit(
        "parent",
        Some(WorkflowValue::Object(
            [("done".into(), WorkflowValue::Boolean(false))].into(),
        )),
    );
    log.stop("parent");
    let tree = fact_replay::fold_execution_tree("tree", &log.records)
        .unwrap()
        .unwrap();
    assert_eq!(tree.aggregate.node_execution(&test_execution_id("parent")).unwrap().status, crate::domain::workflow::entities::workflow_execution::RuntimeNodeExecutionStatus::Completed);
    assert_eq!(
        log.output("main").unwrap().value,
        WorkflowValue::Object(
            [
                ("done".into(), WorkflowValue::Boolean(false)),
                (
                    "child".into(),
                    WorkflowValue::Object(
                        [
                            ("passed".into(), WorkflowValue::Boolean(false)),
                            ("round".into(), WorkflowValue::Integer(2_i64.into()))
                        ]
                        .into()
                    )
                )
            ]
            .into()
        )
    );
}

#[test]
fn test_delegate_合成子の配下でも子のmapと後続参照用の成果を局所的に再生する() {
    for kind in ["sequence", "fanout"] {
        // Given
        let mut log = Log::new({
            use crate::domain::workflow::*;
            fixture::workflow(
                "test",
                vec![
                    fixture::sequence("root", vec![ChildEntry::reference("main")]),
                    NodeDefinition {
                        artifact: Some("result".into()),
                        completion: NodeCompletion {
                            delegate: Some(SessionDelegate {
                                child: "checks".into(),
                                inputs: vec![],
                                when: Predicate::Ref("child.check.passed".into()),
                                max_iterations: 2,
                            }),
                            ..Default::default()
                        },
                        ..fixture::codex_session("main")
                    },
                    NodeDefinition {
                        name: "checks".into(),
                        kind: if kind == "sequence" {
                            NodeKind::Sequence(SequenceSpec {
                                children: vec![ChildEntry::reference("check")],
                                entry: None,
                            })
                        } else {
                            NodeKind::Fanout(FanoutSpec {
                                children: vec![ChildEntry::reference("check")],
                                items: None,
                            })
                        },
                        ..Default::default()
                    },
                    NodeDefinition {
                        artifact: Some("result".into()),
                        ..fixture::codex_session("check")
                    },
                ],
            )
        });
        log.start("root", "root", None, 1);
        log.start(
            "parent",
            "main",
            Some(ExecutionParentRef::sequence_child(
                NodeExecutionId::new("root".into()).unwrap(),
            )),
            1,
        );
        log.submit(
            "parent",
            Some(WorkflowValue::Object(
                [("done".into(), WorkflowValue::Boolean(false))].into(),
            )),
        );
        log.stop("parent");
        log.start(
            "checks",
            "checks",
            Some(ExecutionParentRef::delegate_child(
                NodeExecutionId::new("parent".into()).unwrap(),
            )),
            1,
        );
        let parent = if kind == "sequence" {
            ExecutionParentRef::sequence_child(NodeExecutionId::new("checks".into()).unwrap())
        } else {
            ExecutionParentRef::fanout_child(
                NodeExecutionId::new("checks".into()).unwrap(),
                None,
                0,
            )
        };
        log.start("check", "check", Some(parent), 1);
        // When
        log.submit(
            "check",
            Some(WorkflowValue::Object(
                [("passed".into(), WorkflowValue::Boolean(true))].into(),
            )),
        );
        log.stop("check");
        // Then
        let expected = WorkflowValue::Object(
            [
                ("done".into(), WorkflowValue::Boolean(false)),
                (
                    "child".into(),
                    WorkflowValue::Object(
                        [(
                            "check".into(),
                            WorkflowValue::Object(
                                [("passed".into(), WorkflowValue::Boolean(true))].into(),
                            ),
                        )]
                        .into(),
                    ),
                ),
            ]
            .into(),
        );
        assert_eq!(log.output("main").unwrap().value, expected);
        assert_eq!(
            *log.output("root").unwrap().value.get("main").unwrap(),
            expected
        );
    }
}

#[test]
fn test_delegate_childの失敗と手動retryの成果を部分木から再生する() {
    // Given
    let mut log = Log::new({
        use crate::domain::workflow::*;
        fixture::workflow(
            "test",
            vec![
                NodeDefinition {
                    artifact: Some("result".into()),
                    completion: NodeCompletion {
                        delegate: Some(SessionDelegate {
                            child: "check".into(),
                            inputs: vec![],
                            when: Predicate::Ref("child.passed".into()),
                            max_iterations: 2,
                        }),
                        ..Default::default()
                    },
                    ..fixture::codex_session("main")
                },
                NodeDefinition {
                    artifact: Some("result".into()),
                    ..fixture::codex_session("check")
                },
            ],
        )
    });
    log.start("parent", "main", None, 1);
    log.submit(
        "parent",
        Some(WorkflowValue::Object(
            [("done".into(), WorkflowValue::Boolean(false))].into(),
        )),
    );
    log.stop("parent");
    log.start(
        "first",
        "check",
        Some(ExecutionParentRef::delegate_child(
            NodeExecutionId::new("parent".into()).unwrap(),
        )),
        1,
    );
    log.fact(
        "first",
        NodeFact::RuntimeFailureObserved(crate::domain::workflow::RuntimeFailureObservedFact {
            reason: "child failed".into(),
            failure_kind: crate::domain::workflow::NodeExecutionFailureKind::InfrastructureCrash,
        }),
    );
    log.fact("first", NodeFact::RetryRequested);
    log.start(
        "retry",
        "check",
        Some(ExecutionParentRef::delegate_child(
            NodeExecutionId::new("parent".into()).unwrap(),
        )),
        2,
    );
    // When
    log.submit(
        "retry",
        Some(WorkflowValue::Object(
            [("passed".into(), WorkflowValue::Boolean(false))].into(),
        )),
    );
    log.stop("retry");
    // Then
    assert_eq!(
        log.output("main").unwrap().value,
        WorkflowValue::Object(
            [
                ("done".into(), WorkflowValue::Boolean(false)),
                (
                    "child".into(),
                    WorkflowValue::Object(
                        [("passed".into(), WorkflowValue::Boolean(false))].into()
                    )
                )
            ]
            .into()
        )
    );
    log.fact(
        "parent",
        NodeFact::DelegateResultInjected(NodeExecutionId::new("retry".into()).unwrap()),
    );
    assert_eq!(
        *log.output("main").unwrap().value.get("child").unwrap(),
        WorkflowValue::Object([("passed".into(), WorkflowValue::Boolean(false))].into())
    );
}
