use super::*;
use crate::domain::workflow::entities::workflow_execution::test_helpers::definition_fixture as fixture;
use crate::domain::workflow::services::test_helpers::execution_id as test_execution_id;
use crate::domain::workflow::services::test_helpers::{node_started, push_record, TREE};
use crate::domain::workflow::NodeExecutionId;
use crate::domain::workflow::{
    ApprovalGrantedFact, ArtifactProducedFact, ExecutionParentRef, ExecutionTreeLaunch,
    NodeFactMeta, ProcessExitedFact, StartedFact, StopReceivedFact, SubmitReceivedFact,
    WorkflowDefinitionContent,
};
use crate::domain::workflow::{NodeKindName, PendingNodeFact};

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

    fn start_seeded(&mut self, count: usize) {
        self.start("root-id", "main", None, 1);
        let parent = Some(ExecutionParentRef::sequence_child(test_execution_id(
            "root-id",
        )));
        self.start("seed-id", "seed", parent.clone(), 1);
        self.submit("seed-id", Some(fixture::values(count)));
        self.stop("seed-id");
        self.start("main-id", "dispatch", parent, 1);
    }

    fn start(&mut self, id: &str, name: &str, parent: Option<ExecutionParentRef>, attempt: u32) {
        let parent = if parent.is_none()
            && name == "main"
            && self
                .root
                .definition
                .as_ref()
                .unwrap()
                .entry_node()
                .unwrap()
                .name
                == "outer"
        {
            self.start("outer-id", "outer", None, 1);
            Some(ExecutionParentRef::sequence_child(test_execution_id(
                "outer-id",
            )))
        } else {
            parent
        };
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
                            parent
                                .as_ref()
                                .and_then(|parent| {
                                    let record = self.records.iter().find(|row| {
                                        row.meta.node_execution_id == parent.parent_id
                                    })?;
                                    workflow
                                        .node(super::definition_id(record)?)?
                                        .child_placement(definition, parent.fanout_slot())
                                })
                                .is_some_and(|placement| placement.options.isolated),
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
        let timestamp_ms = self.records.last().map_or_else(
            || if meta.node_name == "outer" { 0 } else { 1000 },
            |last| last.timestamp_ms + 1000,
        );
        self.records.push(NodeFactRecord {
            meta,
            fact,
            seq,
            timestamp_ms,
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
        self.submit_with_contract(id, value, None);
    }

    fn submit_with_contract(
        &mut self,
        id: &str,
        value: Option<WorkflowValue>,
        contract: Option<String>,
    ) {
        self.fact(
            id,
            NodeFact::SubmitReceived(SubmitReceivedFact { request_id: None }),
        );
        if let Some(value) = value {
            self.fact(
                id,
                NodeFact::ArtifactProduced(ArtifactProducedFact {
                    contract,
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
                activity_after_stop: Default::default(),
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
    for keep_definition in [false, true] {
        // Given
        let mut log = Log::new({
            fixture::workflow(
                "test",
                vec![
                    fixture::sequence(
                        "main",
                        vec![
                            crate::domain::workflow::SequenceChild {
                                approval: false,
                                isolated: true,
                                name: "group".into(),
                                inputs: vec![],
                                lifetime: None,
                                loop_guard: None,
                                next: crate::domain::workflow::Next::To(
                                    crate::domain::workflow::Target::Node("other".into()),
                                ),
                            },
                            crate::domain::workflow::SequenceChild {
                                approval: false,
                                isolated: false,
                                name: "other".into(),
                                inputs: vec![],
                                lifetime: None,
                                loop_guard: None,
                                next: crate::domain::workflow::Next::To(
                                    crate::domain::workflow::Target::Exit,
                                ),
                            },
                        ],
                    ),
                    fixture::fanout(
                        "group",
                        vec![crate::domain::workflow::FanoutChild {
                            isolated: true,
                            ..crate::domain::workflow::FanoutChild::reference("work")
                        }],
                    ),
                    fixture::codex_session("work"),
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
        log.fact("main-id", NodeFact::ExecutionCompleted);
        if !keep_definition {
            let NodeFact::Started(started) = &mut log.records[0].fact else {
                panic!()
            };
            started.root.as_mut().unwrap().definition = None;
        }
        // When / Then
        let group = log.output("group").unwrap();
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
        if !keep_definition {
            assert!(log.output("missing").is_none());
        } else {
            assert!(matches!(
                latest_artifact_by_display_name("tree", &log.records, "missing"),
                Err(WorkflowError::Validation(_))
            ));
        }
    }
}

#[test]
fn test_終端の成果_保存されたcontractを定義なしで保持する() {
    // Given
    let mut log = Log::new(fixture::workflow(
        "test",
        vec![fixture::codex_session("main")],
    ));
    log.start("main-id", "main", None, 1);
    log.submit_with_contract(
        "main-id",
        Some(WorkflowValue::Object(
            [("answer".into(), WorkflowValue::String("kept".into()))].into(),
        )),
        Some("stored-result".into()),
    );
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
        let mut log = Log::new(fixture::placed(
            {
                use crate::domain::workflow::*;
                fixture::workflow(
                    "test",
                    vec![
                        NodeDefinition {
                            name: "main".into(),
                            kind: if kind == "sequence" {
                                NodeKind::Sequence(SequenceSpec {
                                    children: vec![crate::domain::workflow::SequenceChild {
                                        approval: false,
                                        isolated: true,
                                        name: "work".into(),
                                        inputs: vec![],
                                        lifetime: None,
                                        loop_guard: None,
                                        next: crate::domain::workflow::Next::To(
                                            crate::domain::workflow::Target::Exit,
                                        ),
                                    }],
                                })
                            } else {
                                NodeKind::Fanout(FanoutSpec {
                                    children: vec![crate::domain::workflow::FanoutChild {
                                        isolated: true,
                                        ..crate::domain::workflow::FanoutChild::reference("work")
                                    }],
                                })
                            },
                            ..Default::default()
                        },
                        fixture::codex_session("work"),
                    ],
                )
            },
            false,
            true,
        ));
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
    let mut log = Log::new(fixture::seeded({
        use crate::domain::workflow::*;
        fixture::workflow(
            "test",
            vec![
                fixture::fanout(
                    "main",
                    vec![crate::domain::workflow::FanoutChild {
                        each: Some(crate::domain::workflow::ValueRef::new("list")),
                        isolated: true,
                        ..crate::domain::workflow::FanoutChild::reference("part")
                    }],
                ),
                fixture::sequence(
                    "part",
                    vec![SequenceChild {
                        approval: false,
                        isolated: true,
                        name: "work".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: Next::To(Target::Exit),
                    }],
                ),
                fixture::codex_session("work"),
            ],
        )
    }));
    log.start_seeded(2);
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
    assert!(log.output("dispatch").is_some());
}

#[test]
fn test_隔離合成子の成果_承認までは未提出でarchive後も確定済みの成果を保持する() {
    // Given
    let mut log = Log::new(fixture::placed(
        {
            use crate::domain::workflow::*;
            fixture::workflow(
                "test",
                vec![
                    fixture::sequence(
                        "main",
                        vec![SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "work".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: Next::To(Target::Exit),
                        }],
                    ),
                    fixture::codex_session("work"),
                ],
            )
        },
        true,
        true,
    ));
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
    let mut log = Log::new(fixture::placed(
        {
            fixture::workflow(
                "test",
                vec![
                    fixture::fanout(
                        "main",
                        vec![crate::domain::workflow::FanoutChild {
                            isolated: true,
                            ..crate::domain::workflow::FanoutChild::reference("work")
                        }],
                    ),
                    fixture::command("work", "true"),
                ],
            )
        },
        false,
        true,
    ));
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
    let mut log = Log::new(fixture::placed(
        {
            fixture::workflow(
                "test",
                vec![
                    fixture::sequence(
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
                    fixture::codex_session("work"),
                ],
            )
        },
        false,
        true,
    ));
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
    assert!(matches!(
        latest_artifact_by_display_name("tree", &log.records, "main"),
        Err(WorkflowError::CorruptStoredState(_))
    ));
}

#[test]
fn test_隔離合成子の成果_fanoutのprocess終了だけでは成果を生成しない() {
    // Given
    let mut log = Log::new(fixture::placed(
        {
            fixture::workflow(
                "test",
                vec![
                    fixture::fanout(
                        "main",
                        vec![
                            crate::domain::workflow::FanoutChild::reference("failed"),
                            crate::domain::workflow::FanoutChild::reference("done"),
                        ],
                    ),
                    fixture::command("failed", "true"),
                    fixture::codex_session("done"),
                ],
            )
        },
        false,
        true,
    ));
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

fn sequence_fanout_log() -> Log {
    let mut log = Log::new({
        use crate::domain::workflow::*;
        fixture::workflow(
            "test",
            vec![
                fixture::sequence(
                    "main",
                    vec![
                        crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "produce".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Node("part".into()),
                            ),
                        },
                        crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: true,
                            name: "part".into(),
                            inputs: vec![("list".into(), ValueRef::new("produce.items"))],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Exit,
                            ),
                        },
                    ],
                ),
                fixture::codex_session("produce"),
                NodeDefinition {
                    input: vec![InputParam {
                        name: "list".into(),
                        contract: None,
                    }],
                    ..fixture::fanout(
                        "part",
                        vec![crate::domain::workflow::FanoutChild {
                            each: Some(crate::domain::workflow::ValueRef::new("list")),
                            isolated: true,
                            ..crate::domain::workflow::FanoutChild::reference("work")
                        }],
                    )
                },
                fixture::codex_session("work"),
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
    log
}

#[test]
fn test_隔離合成子の成果_先行する子の開始事実がなければ入力名と実行idを返す() {
    // Given
    let mut log = sequence_fanout_log();
    log.records.retain(|record| {
        !(record.meta.node_execution_id.as_str() == "produce-id"
            && matches!(record.fact, NodeFact::Started(_)))
    });
    // When
    let result = latest_artifact_by_display_name("tree", &log.records, "part");
    // Then
    assert!(
        matches!(result, Err(WorkflowError::CorruptStoredState(message)) if message == "input 'list' unavailable for part-id")
    );
}

#[test]
fn test_隔離合成子の成果_動的itemsは開始時の兄弟成果から件数を得る() {
    // Given
    let mut log = sequence_fanout_log();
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
                .get("work")
                .unwrap()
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
    let mut log = Log::new(fixture::placed(
        {
            use crate::domain::workflow::*;
            fixture::workflow(
                "test",
                vec![
                    fixture::sequence(
                        "main",
                        vec![
                            SequenceChild {
                                approval: false,
                                isolated: true,
                                name: "work".into(),
                                inputs: vec![],
                                lifetime: None,
                                loop_guard: None,
                                next: Next::To(Target::Exit),
                            },
                            SequenceChild {
                                approval: false,
                                isolated: false,
                                name: "skipped".into(),
                                inputs: vec![],
                                lifetime: None,
                                loop_guard: None,
                                next: Next::To(Target::Exit),
                            },
                        ],
                    ),
                    fixture::codex_session("work"),
                    fixture::codex_session("skipped"),
                ],
            )
        },
        false,
        true,
    ));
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
    let mut log = Log::new(fixture::placed(
        {
            use crate::domain::workflow::*;
            fixture::workflow(
                "test",
                vec![
                    fixture::sequence(
                        "main",
                        vec![SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "work".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: Next::To(Target::Exit),
                        }],
                    ),
                    fixture::codex_session("work"),
                ],
            )
        },
        false,
        true,
    ));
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
    assert!(matches!(
        latest_artifact_by_display_name("other-tree", &log.records, "main"),
        Err(WorkflowError::CorruptStoredState(_))
    ));
    for records in [&log.records[1..], &log.records[2..]] {
        assert!(matches!(
            latest_artifact_by_display_name("tree", records, "main"),
            Err(WorkflowError::IncompatibleStoredEvent(_))
        ));
    }
}

#[test]
fn test_隔離合成子の成果_同じtimestampの遅延事実で完了順を変えない() {
    // Given
    let mut log = Log::new(fixture::placed(
        {
            fixture::workflow(
                "test",
                vec![
                    fixture::fanout(
                        "main",
                        vec![
                            crate::domain::workflow::FanoutChild::reference("failed"),
                            crate::domain::workflow::FanoutChild::reference("done"),
                        ],
                    ),
                    fixture::command("failed", "true"),
                    fixture::codex_session("done"),
                ],
            )
        },
        false,
        true,
    ));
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
    for record in &mut log.records {
        record.timestamp_ms = 1000;
    }
    let completed = log.output("main").unwrap();
    log.fact(
        "failed-id",
        NodeFact::ProcessExited(ProcessExitedFact {
            failure_kind: None,
            exit_code: Some(0),
            result_summary: None,
            failure_reason: None,
        }),
    );
    log.records.last_mut().unwrap().timestamp_ms = 1000;
    // When / Then
    assert_eq!(completed.produced_at, 1.0);
    assert_eq!(log.output("main"), Some(completed));
}

#[test]
fn test_隔離合成子の成果_sequenceのループでは最後のattemptだけを統合する() {
    // Given
    let mut log = Log::new(fixture::placed(
        {
            use crate::domain::workflow::*;
            fixture::workflow(
                "test",
                vec![
                    fixture::sequence(
                        "main",
                        vec![
                            crate::domain::workflow::SequenceChild {
                                approval: false,
                                isolated: true,
                                name: "work".into(),
                                inputs: vec![],
                                lifetime: None,
                                loop_guard: None,
                                next: crate::domain::workflow::Next::To(
                                    crate::domain::workflow::Target::Node("again".into()),
                                ),
                            },
                            SequenceChild {
                                approval: false,
                                isolated: false,
                                loop_guard: Some(crate::domain::workflow::LoopGuard {
                                    max_iterations: 2.try_into().unwrap(),
                                    on_exhausted: crate::domain::workflow::Target::Node(
                                        "done".into(),
                                    ),
                                }),
                                next: crate::domain::workflow::Next::To(
                                    crate::domain::workflow::Target::Node("work".into()),
                                ),
                                ..crate::domain::workflow::SequenceChild {
                                    approval: false,
                                    isolated: false,
                                    name: "again".into(),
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
                    fixture::codex_session("work"),
                    fixture::codex_session("again"),
                    fixture::codex_session("done"),
                ],
            )
        },
        false,
        true,
    ));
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
    let mut log = Log::new(fixture::placed(
        {
            fixture::workflow(
                "test",
                vec![
                    fixture::fanout(
                        "main",
                        vec![
                            crate::domain::workflow::FanoutChild {
                                isolated: true,
                                ..crate::domain::workflow::FanoutChild::reference("work")
                            },
                            crate::domain::workflow::FanoutChild::reference("observer"),
                        ],
                    ),
                    fixture::codex_session("work"),
                    fixture::codex_session("observer"),
                ],
            )
        },
        false,
        true,
    ));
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
    let mut log = Log::new(fixture::placed(
        {
            fixture::workflow(
                "test",
                vec![
                    fixture::sequence(
                        "main",
                        vec![crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: true,
                            name: "work".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Exit,
                            ),
                        }],
                    ),
                    fixture::codex_session("work"),
                ],
            )
        },
        false,
        true,
    ));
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
fn test_空の隔離fanout_並列の子の成果は展開の事実が届いてから返す() {
    use crate::domain::workflow::{FanoutChild, InputParam, NodeDefinition, ValueRef};
    // Given
    let mut log = Log::new(fixture::seeded(fixture::workflow(
        "test",
        vec![
            fixture::fanout(
                "main",
                vec![FanoutChild {
                    inputs: vec![("list".into(), ValueRef::new("list"))],
                    isolated: true,
                    ..FanoutChild::reference("part")
                }],
            ),
            NodeDefinition {
                input: vec![InputParam {
                    name: "list".into(),
                    contract: None,
                }],
                ..fixture::fanout(
                    "part",
                    vec![FanoutChild {
                        each: Some(ValueRef::new("list")),
                        ..FanoutChild::reference("work")
                    }],
                )
            },
            fixture::codex_session("work"),
        ],
    )));
    log.start_seeded(0);
    log.start(
        "part-id",
        "part",
        Some(ExecutionParentRef::fanout_child(
            test_execution_id("main-id"),
            None,
            0,
        )),
        1,
    );
    // When
    let preparing = log.output("part");
    log.fact("part-id", NodeFact::ItemDefinitionsCreated(vec![]));
    let prepared = log.output("part");
    // Then
    assert_eq!(preparing, None);
    assert_eq!(
        prepared.unwrap().value.get("work"),
        Some(&WorkflowValue::Object(Default::default()))
    );
}

#[test]
fn test_空の隔離fanout_保存事実だけからworktree成果と完了を復元する() {
    // Given
    let mut log = Log::new(fixture::isolated_seeded(
        {
            fixture::workflow(
                "test",
                vec![
                    fixture::fanout(
                        "main",
                        vec![crate::domain::workflow::FanoutChild {
                            each: Some(crate::domain::workflow::ValueRef::new("list")),
                            ..crate::domain::workflow::FanoutChild::reference("work")
                        }],
                    ),
                    fixture::codex_session("work"),
                ],
            )
        },
        false,
    ));
    log.start_seeded(0);
    // When
    let output = log.output("dispatch").unwrap();
    let folded = fact_replay::fold_execution_tree("tree", &log.records)
        .unwrap()
        .unwrap();
    // Then
    assert_eq!(
        output.value,
        WorkflowValue::Object(
            [
                ("work".into(), WorkflowValue::empty_object()),
                (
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
                )
            ]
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
        let mut log = Log::new(fixture::isolated_seeded(
            {
                fixture::workflow(
                    "test",
                    vec![
                        fixture::fanout(
                            "main",
                            vec![crate::domain::workflow::FanoutChild {
                                each: Some(crate::domain::workflow::ValueRef::new("list")),
                                ..crate::domain::workflow::FanoutChild::reference("work")
                            }],
                        ),
                        fixture::codex_session("work"),
                    ],
                )
            },
            outcome != "failure",
        ));
        log.start_seeded(0);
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
        assert!(log.output("dispatch").is_none());
        if outcome == "approval" {
            log.fact(
                "main-id",
                NodeFact::ApprovalGranted(ApprovalGrantedFact { comment: None }),
            );
            assert!(log.output("dispatch").is_some());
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
                        crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "produce".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Node("part".into()),
                            ),
                        },
                        crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: true,
                            name: "part".into(),
                            inputs: vec![("list".into(), ValueRef::new("produce.items"))],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Node("next".into()),
                            ),
                        },
                        crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "next".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Exit,
                            ),
                        },
                    ],
                ),
                fixture::codex_session("produce"),
                NodeDefinition {
                    input: vec![InputParam {
                        name: "list".into(),
                        contract: None,
                    }],
                    ..fixture::fanout(
                        "part",
                        vec![crate::domain::workflow::FanoutChild {
                            each: Some(crate::domain::workflow::ValueRef::new("list")),
                            ..crate::domain::workflow::FanoutChild::reference("work")
                        }],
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

    for failure_after_archive in [false, true] {
        let mut log = Log::new(fixture::isolated_seeded(
            {
                fixture::workflow(
                    "test",
                    vec![
                        fixture::fanout(
                            "main",
                            vec![crate::domain::workflow::FanoutChild {
                                each: Some(crate::domain::workflow::ValueRef::new("list")),
                                ..crate::domain::workflow::FanoutChild::reference("work")
                            }],
                        ),
                        fixture::codex_session("work"),
                    ],
                )
            },
            false,
        ));
        log.start_seeded(0);
        log.fact(
            "root-id",
            NodeFact::ArchiveRequested(crate::domain::workflow::ArchiveRequestedFact {
                archived_at: 8.0,
            }),
        );
        if failure_after_archive {
            log.fact(
                "main-id",
                NodeFact::RuntimeFailureObserved(
                    crate::domain::workflow::RuntimeFailureObservedFact {
                        reason: "creation failed".into(),
                        failure_kind:
                            crate::domain::workflow::NodeExecutionFailureKind::InfrastructureCrash,
                    },
                ),
            );
        }
        // When
        let output = log.output("dispatch");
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

#[test]
fn test_隔離成果選択_提出順と完了順が逆転しても最後の提出を返す() {
    // Given
    let mut log = Log::new(fixture::seeded({
        fixture::workflow(
            "test",
            vec![
                fixture::fanout(
                    "main",
                    vec![crate::domain::workflow::FanoutChild {
                        each: Some(crate::domain::workflow::ValueRef::new("list")),
                        isolated: true,
                        ..crate::domain::workflow::FanoutChild::reference("work")
                    }],
                ),
                fixture::codex_session("work"),
            ],
        )
    }));
    log.start_seeded(2);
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
    let composite = log.output("dispatch").unwrap();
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
fn test_出力取得_未提出と未定義と読めない記録を区別する() {
    // Given
    let mut records = Vec::new();
    let root = node_started(TREE, "main", NodeKindName::Sequence, None, 1.0);
    push_record(&mut records, root.clone());
    // When / Then
    assert!(latest_artifact_by_display_name(TREE, &records, "a")
        .unwrap()
        .is_none());
    assert!(
        matches!(latest_artifact_by_display_name(TREE, &records, "missing"), Err(WorkflowError::Validation(message)) if message.contains("is not defined"))
    );
    let mut invalid = root;
    invalid.meta.tree_id = "different-tree".into();
    push_record(&mut records, invalid);
    assert!(matches!(
        latest_artifact_by_display_name(TREE, &records, "main"),
        Err(WorkflowError::CorruptStoredState(_))
    ));
}

#[test]
fn test_出力取得_契約のないcommand成果の内容と提出時刻を返す() {
    // Given
    let mut records = Vec::new();
    let root = node_started(TREE, "main", NodeKindName::Sequence, None, 1.0);
    let command = node_started(
        "command",
        "run",
        NodeKindName::Command,
        Some(ExecutionParentRef::sequence_child(
            root.meta.node_execution_id.clone(),
        )),
        2.0,
    );
    let meta = command.meta.clone();
    push_record(&mut records, root);
    push_record(&mut records, command);
    let value = WorkflowValue::Object(
        [
            ("ok".into(), WorkflowValue::Boolean(false)),
            ("exit_code".into(), WorkflowValue::Integer(7_i64.into())),
            ("stdout".into(), WorkflowValue::String("out".into())),
            ("stderr".into(), WorkflowValue::String("err".into())),
            ("duration".into(), WorkflowValue::Integer(10_i64.into())),
        ]
        .into(),
    );
    push_record(
        &mut records,
        PendingNodeFact {
            meta,
            timestamp: 4.0,
            fact: NodeFact::ArtifactProduced(ArtifactProducedFact {
                contract: None,
                value: value.clone(),
                request_id: None,
            }),
        },
    );
    // When
    let result = latest_artifact_by_display_name(TREE, &records, "run").unwrap();
    // Then
    assert_eq!(
        result,
        Some(Artifact {
            node_name: "run".into(),
            contract: None,
            value,
            produced_at: 4.0,
            submitted_at: Some(4.0),
            request_id: None
        })
    );
}

fn nested_fanout_log(item: WorkflowValue) -> Log {
    use crate::domain::workflow::{FanoutChild, InputParam, NodeDefinition, ValueRef};
    // Given
    let input = |name: &str| InputParam {
        name: name.into(),
        contract: None,
    };
    let mut log = Log::new(fixture::workflow(
        "nested",
        vec![
            fixture::seeded_sequence("outer"),
            fixture::codex_session("seed"),
            NodeDefinition {
                input: vec![input("list")],
                ..fixture::fanout(
                    "outer",
                    vec![FanoutChild {
                        approval: false,
                        isolated: false,
                        name: "inner".into(),
                        each: Some(ValueRef::new("list")),
                        inputs: vec![
                            ("a".into(), ValueRef::new("item.a")),
                            ("b".into(), ValueRef::new("item.b")),
                        ],
                    }],
                )
            },
            NodeDefinition {
                input: vec![input("a"), input("b")],
                ..fixture::fanout(
                    "inner",
                    vec![
                        FanoutChild {
                            each: Some(ValueRef::new("a")),
                            ..FanoutChild::reference("left")
                        },
                        FanoutChild {
                            each: Some(ValueRef::new("b")),
                            ..FanoutChild::reference("right")
                        },
                    ],
                )
            },
            fixture::codex_session("left"),
            fixture::codex_session("right"),
        ],
    ));
    log.start("root", "main", None, 1);
    let parent = Some(ExecutionParentRef::sequence_child(test_execution_id(
        "root",
    )));
    log.start("seed", "seed", parent.clone(), 1);
    log.submit(
        "seed",
        Some(WorkflowValue::Object(
            [("values".into(), WorkflowValue::List(vec![item]))].into(),
        )),
    );
    log.stop("seed");
    log.start("outer", "outer", parent, 1);
    log.start(
        "inner",
        "inner",
        Some(ExecutionParentRef::fanout_child(
            test_execution_id("outer"),
            Some(0),
            0,
        )),
        1,
    );
    log.start(
        "right",
        "right",
        Some(ExecutionParentRef::fanout_child(
            test_execution_id("inner"),
            Some(0),
            1,
        )),
        1,
    );
    log.submit("right", Some(WorkflowValue::Boolean(true)));
    log.stop("right");
    log
}

#[test]
fn test_入れ子の並列実行_同じ要素から二つの配列を受け取って成果を復元する() {
    // Given
    let item = WorkflowValue::Object(
        [
            ("a".into(), WorkflowValue::List(vec![])),
            (
                "b".into(),
                WorkflowValue::List(vec![WorkflowValue::Boolean(true)]),
            ),
        ]
        .into(),
    );
    let log = nested_fanout_log(item);
    // When
    let result = log.output("inner").unwrap().value;
    // Then
    assert_eq!(
        result.get("left"),
        Some(&WorkflowValue::Object(Default::default()))
    );
    assert_eq!(
        result.get("right").unwrap().get("0"),
        Some(&WorkflowValue::Boolean(true))
    );
}

#[test]
fn test_入れ子の並列実行_復元できない展開元の名前と実行idを返す() {
    // Given
    let log = nested_fanout_log(WorkflowValue::Object(
        [(
            "b".into(),
            WorkflowValue::List(vec![WorkflowValue::Boolean(true)]),
        )]
        .into(),
    ));
    // When
    let result = latest_artifact_by_display_name("tree", &log.records, "inner");
    // Then
    assert!(
        matches!(result,Err(WorkflowError::CorruptStoredState(message)) if message == "input 'a' unavailable for inner")
    );
}

#[test]
fn test_共有するsessionの成果_隔離する親だけにworktreeを返す() {
    use crate::domain::workflow::{Next, SequenceChild, Target};
    // Given
    let child = |name: &str, isolated, next| SequenceChild {
        name: name.into(),
        lifetime: None,
        next: Next::To(next),
        approval: false,
        isolated,
        inputs: vec![],
        loop_guard: None,
    };
    let mut log = Log::new(fixture::workflow(
        "shared",
        vec![
            fixture::sequence(
                "main",
                vec![
                    child("first", false, Target::Node("second".into())),
                    child("second", false, Target::Exit),
                ],
            ),
            fixture::sequence("first", vec![child("worker", true, Target::Exit)]),
            fixture::sequence("second", vec![child("worker", false, Target::Exit)]),
            fixture::codex_session("worker"),
        ],
    ));
    let parent = |name| Some(ExecutionParentRef::sequence_child(test_execution_id(name)));
    log.start("root", "main", None, 1);
    for (scope, id) in [("first", "one"), ("second", "two")] {
        log.start(scope, scope, parent("root"), 1);
        log.start(id, "worker", parent(scope), 1);
        log.submit(id, None);
        log.stop(id);
    }
    // When
    let result = log.output("main").unwrap().value;
    // Then
    let worker = result.get("first").unwrap().get("worker").unwrap();
    assert_eq!(
        worker
            .get("worktree")
            .unwrap()
            .get("branch")
            .unwrap()
            .as_str(),
        Some("releash/isolated/one-a1")
    );
    assert!(result.get("second").unwrap().get("worker").is_none());
}

#[test]
fn test_成果の取得_同じsessionの通常の名前とitemの名前で別の提出を返す() {
    use crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id;
    use crate::domain::workflow::{FanoutChild, InputParam, NodeKind, SchemaDef, ValueRef};
    // Given
    let mut first = fixture::seeded_sequence("batch");
    let NodeKind::Sequence(seq) = &mut first.kind else {
        unreachable!()
    };
    seq.children[0].name = "worker".into();
    seq.children[1].inputs = vec![("list".into(), ValueRef::new("worker.values"))];
    let mut batch = fixture::fanout(
        "batch",
        vec![FanoutChild {
            each: Some(ValueRef::new("list")),
            ..FanoutChild::reference("worker")
        }],
    );
    batch.input.push(InputParam {
        name: "list".into(),
        contract: None,
    });
    let mut source = fixture::workflow(
        "shared",
        vec![
            first,
            batch,
            fixture::with_artifact(fixture::codex_session("worker"), "result"),
        ],
    );
    source
        .schemas
        .insert("text".into(), SchemaDef::String { r#enum: None });
    source.schemas.insert(
        "result".into(),
        SchemaDef::Object {
            properties: [(
                "values".into(),
                SchemaDef::Array {
                    items: "text".into(),
                },
            )]
            .into(),
            required: ["values".into()].into(),
        },
    );
    let mut log = Log::new(source);
    let parent = Some(ExecutionParentRef::sequence_child(test_execution_id(
        "first",
    )));
    log.start("first", "main", None, 1);
    log.start("regular", "worker", parent.clone(), 1);
    log.submit_with_contract("regular", Some(fixture::values(1)), Some("result".into()));
    log.stop("regular");
    log.start("batch-id", "batch", parent, 1);
    let definition = log.root.definition.as_ref().unwrap();
    let (expanded, items) = definition
        .with_item_definitions(
            &definition.ids_by_display_name("batch")[0],
            &[Some(1)],
            &mut new_definition_id,
        )
        .unwrap();
    log.fact("batch-id", NodeFact::ItemDefinitionsCreated(items));
    log.root.definition = Some(expanded);
    log.start(
        "item",
        "worker#0",
        Some(ExecutionParentRef::fanout_child(
            test_execution_id("batch-id"),
            Some(0),
            0,
        )),
        1,
    );
    log.submit_with_contract("item", Some(fixture::values(2)), Some("result".into()));
    log.stop("item");
    // When
    let regular = latest_artifact_by_display_name("tree", &log.records, "worker");
    let item = latest_artifact_by_display_name("tree", &log.records, "worker#0");
    // Then
    assert_eq!(regular.unwrap().unwrap().value, fixture::values(1));
    assert_eq!(item.unwrap().unwrap().value, fixture::values(2));
}

#[test]
fn test_成果の復元_親の子にない定義の開始を拒否する() {
    // Given
    let mut log = Log::new(fixture::placed(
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
    log.start("root", "outer", None, 1);
    log.start(
        "wrong",
        "outside",
        Some(ExecutionParentRef::sequence_child(test_execution_id(
            "root",
        ))),
        1,
    );
    // When
    let result = latest_artifact_by_display_name("tree", &log.records, "outside");
    // Then
    assert_eq!(
        result.unwrap_err(),
        WorkflowError::CorruptStoredState("placement of wrong is unavailable".into())
    );
}
