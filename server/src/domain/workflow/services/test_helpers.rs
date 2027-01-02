use crate::domain::workflow::{
    NodeDefinitionId, NodeExecutionId, ResolvedWorkflowDefinition, WorkflowDefinitionContent,
};
pub(crate) fn execution_id(value: impl Into<String>) -> NodeExecutionId {
    NodeExecutionId::new(value.into()).unwrap()
}
fn load_definition(content: &WorkflowDefinitionContent) -> ResolvedWorkflowDefinition {
    let mut index = 0;
    content
        .load(&mut || {
            index += 1;
            NodeDefinitionId::new(format!("00000000-0000-4000-8000-{index:012x}")).unwrap()
        })
        .unwrap()
}
fn definition_id(workflow: &ResolvedWorkflowDefinition, name: &str) -> NodeDefinitionId {
    workflow.ids_by_display_name(name).pop().unwrap()
}
use crate::domain::workflow::{NodeFact, SessionAttachedFact};

pub fn session_attached(session_id: &str) -> NodeFact {
    NodeFact::SessionAttached(SessionAttachedFact {
        session_id: session_id.to_string(),
        provider_session_id: None,
        transcript_ref: None,
        initial_instruction_admitted: false,
    })
}

fn scoped_dynamic_fanout_definition() -> WorkflowDefinitionContent {
    use crate::domain::workflow::*;
    WorkflowDefinitionContent {
        entry: "main".into(),
        nodes: vec![
            NodeDefinition {
                name: "main".into(),
                kind: NodeKind::Sequence(SequenceSpec {
                    children: vec![
                        SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "seed".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: Next::To(Target::Node("groups".into())),
                        },
                        SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "groups".into(),
                            inputs: vec![("list".into(), ValueRef::new("seed.values"))],
                            lifetime: None,
                            loop_guard: None,
                            next: Next::To(Target::Exit),
                        },
                    ],
                }),
                ..Default::default()
            },
            NodeDefinition {
                name: "seed".into(),
                ..Default::default()
            },
            NodeDefinition {
                name: "groups".into(),
                input: vec![InputParam {
                    name: "list".into(),
                    contract: None,
                }],
                kind: NodeKind::Fanout(FanoutSpec {
                    children: vec![FanoutChild {
                        each: Some(ValueRef::new("list")),
                        ..FanoutChild::reference("group")
                    }],
                }),
            },
            NodeDefinition {
                name: "group".into(),
                kind: NodeKind::Sequence(SequenceSpec {
                    children: vec![
                        SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "producer".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: Next::To(Target::Node("inner".into())),
                        },
                        SequenceChild {
                            approval: true,
                            isolated: false,
                            name: "inner".into(),
                            inputs: vec![("list".into(), ValueRef::new("producer.items"))],
                            lifetime: None,
                            loop_guard: None,
                            next: Next::To(Target::Exit),
                        },
                    ],
                }),
                ..Default::default()
            },
            NodeDefinition {
                name: "producer".into(),
                ..Default::default()
            },
            NodeDefinition {
                name: "inner".into(),
                input: vec![InputParam {
                    name: "list".into(),
                    contract: None,
                }],
                kind: NodeKind::Fanout(FanoutSpec {
                    children: vec![FanoutChild {
                        each: Some(ValueRef::new("list")),
                        ..FanoutChild::reference("judge")
                    }],
                }),
            },
            NodeDefinition {
                name: "judge".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    }
}

fn with_item_records(
    records: Vec<crate::domain::workflow::NodeFactRecord>,
) -> Vec<crate::domain::workflow::NodeFactRecord> {
    use crate::domain::workflow::*;
    use std::collections::HashMap;
    let NodeFact::Started(root) = &records[0].fact else {
        unreachable!()
    };
    let mut workflow = root.root.as_ref().unwrap().definition.clone().unwrap();
    let mut counts = HashMap::<NodeExecutionId, usize>::new();
    for record in &records {
        if let NodeFact::Started(started) = &record.fact {
            if let Some(parent) = &started.parent {
                if let Some(index) = parent.fanout_slot().and_then(|slot| slot.item_index) {
                    let count = counts.entry(parent.parent_id.clone()).or_default();
                    *count = (*count).max(index + 1);
                }
            }
        }
    }
    let mut suffixes = HashMap::<NodeExecutionId, String>::new();
    let mut next_id = 0;
    let mut output = Vec::new();
    for mut record in records {
        if let NodeFact::Started(started) = &mut record.fact {
            let mut suffix = String::new();
            if let Some(parent) = &started.parent {
                suffix = suffixes[&parent.parent_id].clone();
                if let Some(index) = parent.fanout_slot().and_then(|slot| slot.item_index) {
                    suffix.push_str(&format!("#{index}"));
                }
            }
            started.definition_id =
                definition_id(&workflow, &format!("{}{suffix}", record.meta.node_name));
            suffixes.insert(record.meta.node_execution_id.clone(), suffix);
        }
        record
            .meta
            .node_name
            .push_str(&suffixes[&record.meta.node_execution_id]);
        record.seq = output.len() as i64 + 1;
        let expansion = match &record.fact {
            NodeFact::Started(start) => counts.get(&record.meta.node_execution_id).map(|count| {
                let (expanded, items) = workflow
                    .with_item_definitions(&start.definition_id, &[Some(*count)], &mut || {
                        next_id += 1;
                        NodeDefinitionId::new(format!("11111111-0000-4000-8000-{next_id:012x}"))
                            .unwrap()
                    })
                    .unwrap();
                workflow = expanded;
                NodeFactRecord {
                    seq: record.seq + 1,
                    fact: NodeFact::ItemDefinitionsCreated(items),
                    ..record.clone()
                }
            }),
            _ => None,
        };
        output.push(record);
        output.extend(expansion);
    }
    output
}

pub fn scoped_dynamic_fanout_facts() -> Vec<crate::domain::workflow::NodeFactRecord> {
    with_item_records(scoped_dynamic_fanout_records())
}

fn scoped_dynamic_fanout_records() -> Vec<crate::domain::workflow::NodeFactRecord> {
    use crate::domain::workflow::*;
    let definition = scoped_dynamic_fanout_definition();
    let resolved = load_definition(&definition);
    let root = TreeRootFact {
        repository_root: None,
        workspace_identity: "/repo".into(),
        worktree_path: "/repo".into(),
        request: String::new(),
        workflow_name: "dynamic-scopes".into(),
        launched_as: ExecutionTreeLaunch::Workflow,
        definition: Some(resolved.clone()),
    };
    let id = |index| format!("00000000-0000-4000-8000-{index:012}");
    let mut records = Vec::new();
    let mut push = |index, name: &str, parent: Option<ExecutionParentRef>, fact| {
        let seq = records.len() as i64 + 1;
        records.push(NodeFactRecord {
            meta: NodeFactMeta {
                tree_id: id(206400),
                node_execution_id: execution_id(id(index)),
                node_name: name.into(),
                parent_id: parent.as_ref().map(|parent| parent.parent_id.clone()),
                kind: definition.node_by_name(name).unwrap().kind_name(),
                attempt: 1,
            },
            seq,
            timestamp_ms: seq * 1000,
            fact,
        });
    };
    push(
        206401,
        "main",
        None,
        NodeFact::Started(StartedFact {
            definition_id: definition_id(&resolved, "main"),
            root: Some(Box::new(root)),
            parent: None,
            inheritance: Default::default(),
        }),
    );
    let parent = ExecutionParentRef::sequence_child(execution_id(id(206401)));
    for fact in [
        NodeFact::Started(StartedFact {
            definition_id: definition_id(&resolved, "seed"),
            root: None,
            parent: Some(parent.clone()),
            inheritance: Default::default(),
        }),
        NodeFact::SubmitReceived(SubmitReceivedFact { request_id: None }),
        NodeFact::ArtifactProduced(ArtifactProducedFact {
            contract: None,
            request_id: None,
            value: WorkflowValue::Object(
                [(
                    "values".into(),
                    WorkflowValue::List(vec![WorkflowValue::Null; 2]),
                )]
                .into(),
            ),
        }),
        NodeFact::StopReceived(StopReceivedFact {
            activity_after_stop: Default::default(),
            result_summary: None,
            token_usage: None,
        }),
    ] {
        push(206403, "seed", Some(parent.clone()), fact);
    }
    push(
        206402,
        "groups",
        Some(parent.clone()),
        NodeFact::Started(StartedFact {
            definition_id: definition_id(&resolved, "groups"),
            root: None,
            parent: Some(parent),
            inheritance: Default::default(),
        }),
    );
    for (index, count) in [(0, 2), (1, 1)] {
        let group = 206410 + index;
        let parent =
            ExecutionParentRef::fanout_child(execution_id(id(206402)), Some(index as usize), 0);
        push(
            group,
            "group",
            Some(parent.clone()),
            NodeFact::Started(StartedFact {
                definition_id: definition_id(&resolved, "group"),
                root: None,
                parent: Some(parent),
                inheritance: Default::default(),
            }),
        );
        let parent = ExecutionParentRef::sequence_child(execution_id(id(group)));
        push(
            206420 + index,
            "producer",
            Some(parent.clone()),
            NodeFact::Started(StartedFact {
                definition_id: definition_id(&resolved, "producer"),
                root: None,
                parent: Some(parent.clone()),
                inheritance: Default::default(),
            }),
        );
        for fact in [
            NodeFact::SubmitReceived(SubmitReceivedFact { request_id: None }),
            NodeFact::ArtifactProduced(ArtifactProducedFact {
                contract: None,
                value: WorkflowValue::Object(
                    [
                        (
                            "items".into(),
                            WorkflowValue::List(
                                (0..count)
                                    .map(|n| WorkflowValue::Integer(i64::from(n).into()))
                                    .collect(),
                            ),
                        ),
                        ("body".into(), WorkflowValue::String("private".into())),
                    ]
                    .into(),
                ),
                request_id: None,
            }),
            NodeFact::StopReceived(StopReceivedFact {
                result_summary: None,
                token_usage: None,
                activity_after_stop:
                    crate::domain::agent_session::AgentSessionActivity::AwaitingInstruction,
            }),
        ] {
            push(206420 + index, "producer", Some(parent.clone()), fact);
        }
    }
    let parent = ExecutionParentRef::sequence_child(execution_id(id(206410)));
    push(
        206430,
        "inner",
        Some(parent.clone()),
        NodeFact::Started(StartedFact {
            definition_id: definition_id(&resolved, "inner"),
            root: None,
            parent: Some(parent),
            inheritance: Default::default(),
        }),
    );
    for index in 0..2 {
        let parent =
            ExecutionParentRef::fanout_child(execution_id(id(206430)), Some(index as usize), 0);
        push(
            206440 + index,
            "judge",
            Some(parent.clone()),
            NodeFact::Started(StartedFact {
                definition_id: definition_id(&resolved, "judge"),
                root: None,
                parent: Some(parent.clone()),
                inheritance: Default::default(),
            }),
        );
        for fact in [
            NodeFact::SubmitReceived(SubmitReceivedFact { request_id: None }),
            NodeFact::ArtifactProduced(ArtifactProducedFact {
                contract: None,
                value: WorkflowValue::Object(
                    [
                        ("passed".into(), WorkflowValue::Boolean(true)),
                        ("body".into(), WorkflowValue::String("private".into())),
                    ]
                    .into(),
                ),
                request_id: None,
            }),
            NodeFact::StopReceived(StopReceivedFact {
                result_summary: None,
                token_usage: None,
                activity_after_stop:
                    crate::domain::agent_session::AgentSessionActivity::AwaitingInstruction,
            }),
        ] {
            push(206440 + index, "judge", Some(parent.clone()), fact);
        }
    }
    records
}

fn composite_dynamic_fanout_definition() -> WorkflowDefinitionContent {
    use crate::domain::workflow::*;
    let mut definition = scoped_dynamic_fanout_definition();
    definition
        .nodes
        .iter_mut()
        .find(|node| node.name == "producer")
        .unwrap()
        .kind = NodeKind::Sequence(SequenceSpec {
        children: vec![SequenceChild {
            approval: false,
            isolated: false,
            name: "maker".into(),
            inputs: vec![],
            lifetime: None,
            loop_guard: None,
            next: Next::To(Target::Exit),
        }],
    });
    definition.nodes.push(NodeDefinition {
        name: "maker".into(),
        ..Default::default()
    });
    let NodeKind::Sequence(group) = &mut definition
        .nodes
        .iter_mut()
        .find(|n| n.name == "group")
        .unwrap()
        .kind
    else {
        unreachable!()
    };
    group.children[1].inputs[0].1 = ValueRef::new("producer.maker.items");
    definition
}

pub fn composite_dynamic_fanout_facts() -> Vec<crate::domain::workflow::NodeFactRecord> {
    with_item_records(composite_dynamic_fanout_records())
}

fn composite_dynamic_fanout_records() -> Vec<crate::domain::workflow::NodeFactRecord> {
    use crate::domain::workflow::*;
    let mut records = scoped_dynamic_fanout_records();
    let NodeFact::Started(started) = &mut records[0].fact else {
        unreachable!()
    };
    let resolved = load_definition(&composite_dynamic_fanout_definition());
    started.root.as_mut().unwrap().definition = Some(resolved.clone());
    let mut expanded = Vec::new();
    for mut record in records {
        if record.meta.node_name == "producer" {
            let parent = ExecutionParentRef::sequence_child(record.meta.node_execution_id.clone());
            let mut maker = record.meta.clone();
            maker.node_name = "maker".into();
            maker.node_execution_id = execution_id(format!("{}-maker", maker.node_execution_id));
            maker.parent_id = Some(parent.parent_id.clone());
            if matches!(record.fact, NodeFact::Started(_)) {
                record.meta.kind = NodeKindName::Sequence;
                expanded.push(record.clone());
                record.meta = maker;
                record.fact = NodeFact::Started(StartedFact {
                    definition_id: definition_id(&resolved, "maker"),
                    root: None,
                    parent: Some(parent),
                    inheritance: Default::default(),
                });
            } else {
                record.meta = maker;
            }
        }
        expanded.push(record);
    }
    for (index, record) in expanded.iter_mut().enumerate() {
        record.seq = index as i64 + 1;
        record.timestamp_ms = record.seq * 1000;
    }
    expanded
}

fn composite_routing_definition(fanout: bool, switch: bool) -> WorkflowDefinitionContent {
    use crate::domain::workflow::*;
    let mut definition = composite_dynamic_fanout_definition();
    let NodeKind::Sequence(group) = &mut definition
        .nodes
        .iter_mut()
        .find(|node| node.name == "group")
        .unwrap()
        .kind
    else {
        unreachable!()
    };
    group.children.push(SequenceChild {
        approval: false,
        isolated: false,
        name: "finished".into(),
        inputs: vec![],
        lifetime: None,
        loop_guard: None,
        next: Next::To(Target::Exit),
    });
    group.children[0].next = if switch {
        Next::Match {
            on: ValueRef::new("producer.maker.verdict"),
            cases: [
                ("READY".into(), Target::Node("inner".into())),
                ("HOLD".into(), Target::Node("finished".into())),
            ]
            .into(),
            default: Target::Exit,
        }
    } else {
        Next::Check {
            check: ValueRef::new("producer.maker.passed"),
            pass: Target::Node("inner".into()),
            fail: Target::Node("finished".into()),
        }
    };
    if fanout {
        definition
            .nodes
            .iter_mut()
            .find(|node| node.name == "producer")
            .unwrap()
            .kind = NodeKind::Fanout(FanoutSpec {
            children: vec![FanoutChild::reference("maker")],
        });
    }
    definition.nodes.push(NodeDefinition {
        name: "finished".into(),
        ..Default::default()
    });
    definition
}

pub fn composite_routing_facts(
    fanout: bool,
    switch: bool,
) -> Vec<crate::domain::workflow::NodeFactRecord> {
    with_item_records(composite_routing_records(fanout, switch))
}

fn composite_routing_records(
    fanout: bool,
    switch: bool,
) -> Vec<crate::domain::workflow::NodeFactRecord> {
    use crate::domain::workflow::*;
    let mut records = composite_dynamic_fanout_records();
    let NodeFact::Started(started) = &mut records[0].fact else {
        unreachable!()
    };
    let resolved = load_definition(&composite_routing_definition(fanout, switch));
    started.root.as_mut().unwrap().definition = Some(resolved.clone());
    for record in &mut records {
        if record.meta.node_name == "maker" {
            if fanout {
                if let NodeFact::Started(started) = &mut record.fact {
                    started.parent = Some(ExecutionParentRef::fanout_child(
                        record.meta.parent_id.clone().unwrap(),
                        None,
                        0,
                    ));
                }
            }
            if let NodeFact::ArtifactProduced(artifact) = &mut record.fact {
                let WorkflowValue::Object(fields) = &mut artifact.value else {
                    unreachable!()
                };
                fields.insert("verdict".into(), WorkflowValue::String("READY".into()));
                fields.insert("passed".into(), WorkflowValue::Boolean(true));
            }
        } else if fanout && record.meta.node_name == "producer" {
            record.meta.kind = NodeKindName::Fanout;
        }
    }
    records
}

fn session_timestamp_definition() -> WorkflowDefinitionContent {
    use crate::domain::workflow::*;
    let command = || NodeKind::Command {
        spec: CommandSpec {
            run: "true".into(),
            env: Default::default(),
        },
        artifact: None,
    };
    WorkflowDefinitionContent {
        entry: "outer".into(),
        nodes: vec![
            NodeDefinition {
                name: "outer".into(),
                kind: NodeKind::Fanout(FanoutSpec {
                    children: vec![
                        FanoutChild {
                            approval: true,
                            ..FanoutChild::reference("main")
                        },
                        FanoutChild::reference("side"),
                        FanoutChild::reference("verify"),
                    ],
                }),
                ..Default::default()
            },
            NodeDefinition {
                name: "main".into(),
                ..Default::default()
            },
            NodeDefinition {
                name: "verify".into(),
                kind: command(),
                ..Default::default()
            },
            NodeDefinition {
                name: "side".into(),
                kind: command(),
                ..Default::default()
            },
        ],
        ..Default::default()
    }
}

pub fn session_timestamp_facts() -> Vec<crate::domain::workflow::NodeFactRecord> {
    use crate::domain::workflow::*;
    let definition = session_timestamp_definition();
    let tree = "00000000-0000-4000-8000-000000206500";
    let id = |name: &str| execution_id(format!("node-{name}"));
    let outer = ExecutionParentRef::fanout_child(id("outer"), None, 0);
    let side = ExecutionParentRef::fanout_child(id("outer"), None, 1);
    let verify = ExecutionParentRef::fanout_child(id("outer"), None, 2);
    let resolved = load_definition(&definition);
    let root = TreeRootFact {
        repository_root: None,
        workspace_identity: "/repo".into(),
        worktree_path: "/repo".into(),
        request: String::new(),
        workflow_name: "timestamp".into(),
        launched_as: ExecutionTreeLaunch::Workflow,
        definition: Some(resolved.clone()),
    };
    let start = |name, parent| {
        NodeFact::Started(StartedFact {
            definition_id: definition_id(&resolved, name),
            parent,
            root: None,
            inheritance: Default::default(),
        })
    };
    let artifact = |value| {
        NodeFact::ArtifactProduced(ArtifactProducedFact {
            value,
            contract: None,
            request_id: None,
        })
    };
    let exit = |code| {
        NodeFact::ProcessExited(ProcessExitedFact {
            exit_code: Some(code),
            result_summary: None,
            failure_reason: None,
            failure_kind: None,
        })
    };
    let approval = || NodeFact::ApprovalGranted(ApprovalGrantedFact { comment: None });
    let facts = vec![
        (
            "outer",
            None,
            NodeFact::Started(StartedFact {
                definition_id: definition_id(&resolved, "outer"),
                root: Some(Box::new(root)),
                parent: None,
                inheritance: Default::default(),
            }),
        ),
        (
            "main",
            Some(outer.clone()),
            start("main", Some(outer.clone())),
        ),
        ("main", Some(outer.clone()), session_attached("main-agent")),
        (
            "main",
            Some(outer.clone()),
            NodeFact::SubmitReceived(SubmitReceivedFact { request_id: None }),
        ),
        (
            "main",
            Some(outer.clone()),
            artifact(WorkflowValue::Object(
                [("body".into(), WorkflowValue::String("private-main".into()))].into(),
            )),
        ),
        (
            "main",
            Some(outer.clone()),
            NodeFact::StopReceived(StopReceivedFact {
                result_summary: None,
                token_usage: None,
                activity_after_stop:
                    crate::domain::agent_session::AgentSessionActivity::AwaitingInstruction,
            }),
        ),
        (
            "verify",
            Some(verify.clone()),
            start("verify", Some(verify.clone())),
        ),
        (
            "side",
            Some(side.clone()),
            start("side", Some(side.clone())),
        ),
        (
            "side",
            Some(side.clone()),
            artifact(WorkflowValue::Object(
                [
                    ("body".into(), WorkflowValue::String("private-first".into())),
                    ("a".into(), WorkflowValue::Integer(1_i64.into())),
                    ("b".into(), WorkflowValue::Integer(2_i64.into())),
                ]
                .into(),
            )),
        ),
        (
            "side",
            Some(side.clone()),
            artifact(WorkflowValue::Object(
                [
                    ("b".into(), WorkflowValue::Integer(2_i64.into())),
                    ("a".into(), WorkflowValue::Integer(1_i64.into())),
                    ("body".into(), WorkflowValue::String("private-first".into())),
                ]
                .into(),
            )),
        ),
        (
            "side",
            Some(side.clone()),
            artifact(WorkflowValue::Object(
                [("body".into(), WorkflowValue::String("private-next".into()))].into(),
            )),
        ),
        (
            "side",
            Some(side.clone()),
            artifact(WorkflowValue::Boolean(true)),
        ),
        (
            "side",
            Some(side.clone()),
            artifact(WorkflowValue::Integer(1_i64.into())),
        ),
        (
            "side",
            Some(side.clone()),
            artifact(WorkflowValue::Number(FiniteNumber::new(1.0).unwrap())),
        ),
        ("verify", Some(verify.clone()), exit(1)),
        ("verify", Some(verify.clone()), approval()),
        ("side", Some(side.clone()), exit(1)),
        ("main", Some(outer.clone()), exit(0)),
        (
            "verify",
            Some(verify.clone()),
            artifact(WorkflowValue::Object(
                [
                    ("done".into(), WorkflowValue::Boolean(true)),
                    ("body".into(), WorkflowValue::String("private-child".into())),
                ]
                .into(),
            )),
        ),
        ("verify", Some(verify.clone()), exit(0)),
        ("main", Some(outer.clone()), approval()),
        ("main", Some(outer), approval()),
    ];
    facts
        .into_iter()
        .enumerate()
        .map(|(index, (name, parent, fact))| {
            let seq = index as i64 + 1;
            NodeFactRecord {
                seq,
                timestamp_ms: seq * 1000,
                fact,
                meta: NodeFactMeta {
                    tree_id: tree.into(),
                    node_execution_id: id(name),
                    node_name: name.into(),
                    parent_id: parent.map(|parent| parent.parent_id),
                    kind: definition.node_by_name(name).unwrap().kind_name(),
                    attempt: 1,
                },
            }
        })
        .collect()
}

fn sibling_sequence_timestamp_definition() -> WorkflowDefinitionContent {
    use crate::domain::workflow::*;
    let mut definition = session_timestamp_definition();
    let mut leaf = definition
        .nodes
        .iter()
        .find(|node| node.name == "side")
        .unwrap()
        .clone();
    leaf.name = "side-leaf".into();
    definition.nodes.push(leaf);
    let side = definition
        .nodes
        .iter_mut()
        .find(|node| node.name == "side")
        .unwrap();
    side.kind = NodeKind::Sequence(SequenceSpec {
        children: vec![SequenceChild {
            approval: false,
            isolated: false,
            name: "side-leaf".into(),
            inputs: vec![],
            lifetime: None,
            loop_guard: None,
            next: Next::To(Target::Exit),
        }],
    });
    let NodeKind::Fanout(fanout) = &mut definition.nodes[0].kind else {
        unreachable!()
    };
    fanout.children[1].approval = true;
    definition
}

pub fn sibling_sequence_timestamp_facts() -> Vec<crate::domain::workflow::NodeFactRecord> {
    use crate::domain::workflow::*;
    let mut records = session_timestamp_facts();
    records.truncate(14);
    let NodeFact::Started(started) = &mut records[0].fact else {
        unreachable!()
    };
    let resolved = load_definition(&sibling_sequence_timestamp_definition());
    started.root.as_mut().unwrap().definition = Some(resolved.clone());
    let mut expanded = Vec::new();
    let mut side_meta = None;
    let parent = ExecutionParentRef::sequence_child(execution_id("node-side"));
    for mut record in records {
        if record.meta.node_name == "side" {
            if matches!(record.fact, NodeFact::Started(_)) {
                record.meta.kind = NodeKindName::Sequence;
                side_meta = Some(record.meta.clone());
                expanded.push(record.clone());
                record.fact = NodeFact::Started(StartedFact {
                    definition_id: definition_id(&resolved, "side-leaf"),
                    root: None,
                    parent: Some(parent.clone()),
                    inheritance: Default::default(),
                });
            }
            record.meta.kind = NodeKindName::Command;
            record.meta.node_name = "side-leaf".into();
            record.meta.node_execution_id = execution_id("node-side-leaf");
            record.meta.parent_id = Some(execution_id("node-side"));
        }
        expanded.push(record);
    }
    let side = side_meta.unwrap();
    let mut leaf = side.clone();
    leaf.node_execution_id = execution_id("node-side-leaf");
    leaf.node_name = "side-leaf".into();
    leaf.parent_id = Some(execution_id("node-side"));
    leaf.kind = NodeKindName::Command;
    expanded.extend([
        NodeFactRecord {
            meta: leaf,
            seq: 0,
            timestamp_ms: 0,
            fact: NodeFact::ProcessExited(ProcessExitedFact {
                exit_code: Some(0),
                result_summary: None,
                failure_reason: None,
                failure_kind: None,
            }),
        },
        NodeFactRecord {
            meta: side,
            seq: 0,
            timestamp_ms: 0,
            fact: NodeFact::ApprovalGranted(ApprovalGrantedFact { comment: None }),
        },
    ]);
    for (index, record) in expanded.iter_mut().enumerate() {
        record.seq = index as i64 + 1;
        record.timestamp_ms = record.seq * 1000;
    }
    expanded
}

fn isolated_session_timestamp_definition() -> WorkflowDefinitionContent {
    use crate::domain::workflow::*;
    WorkflowDefinitionContent {
        entry: "outer".into(),
        nodes: vec![
            NodeDefinition {
                name: "outer".into(),
                kind: NodeKind::Fanout(FanoutSpec {
                    children: vec![FanoutChild {
                        isolated: true,
                        ..FanoutChild::reference("session")
                    }],
                }),
                ..Default::default()
            },
            NodeDefinition {
                name: "session".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    }
}

pub fn isolated_session_timestamp_facts() -> Vec<crate::domain::workflow::NodeFactRecord> {
    use crate::domain::workflow::*;
    let tree = "00000000-0000-4000-8000-000000206600";
    let node = "00000000-0000-4000-8000-000000206601";
    let worktree = IsolatedWorktree::for_attempt("/repo", &execution_id(node), 1);
    let first = WorkflowValue::Object(
        [
            ("body".into(), WorkflowValue::String("private-first".into())),
            ("verdict".into(), WorkflowValue::String("READY".into())),
        ]
        .into(),
    );
    let changed = WorkflowValue::Object(
        [
            ("body".into(), WorkflowValue::String("private-next".into())),
            ("verdict".into(), WorkflowValue::String("READY".into())),
        ]
        .into(),
    );
    let accepted = worktree.with_artifact(Some(changed.clone()));
    let artifact = |value| {
        NodeFact::ArtifactProduced(ArtifactProducedFact {
            value,
            contract: None,
            request_id: None,
        })
    };
    let definition = isolated_session_timestamp_definition();
    let resolved = load_definition(&definition);
    let root = TreeRootFact {
        repository_root: Some("/repo".into()),
        workspace_identity: "/repo".into(),
        worktree_path: "/repo".into(),
        request: String::new(),
        workflow_name: "isolated-time".into(),
        launched_as: ExecutionTreeLaunch::Workflow,
        definition: Some(resolved.clone()),
    };
    [
        NodeFact::Started(StartedFact {
            definition_id: definition_id(&resolved, "outer"),
            root: Some(Box::new(root)),
            parent: None,
            inheritance: Default::default(),
        }),
        NodeFact::Started(StartedFact {
            definition_id: definition_id(&resolved, "session"),
            root: None,
            parent: Some(ExecutionParentRef::fanout_child(
                execution_id("outer"),
                None,
                0,
            )),
            inheritance: crate::domain::workflow::value_objects::ConversationInheritance::Never {
                worktree: Some(worktree),
            },
        }),
        session_attached("isolated-agent"),
        NodeFact::SubmitReceived(SubmitReceivedFact { request_id: None }),
        artifact(first.clone()),
        NodeFact::SubmitReceived(SubmitReceivedFact { request_id: None }),
        artifact(first),
        artifact(changed),
        artifact(accepted.clone()),
        artifact(accepted),
        NodeFact::StopReceived(StopReceivedFact {
            result_summary: None,
            token_usage: None,
            activity_after_stop:
                crate::domain::agent_session::AgentSessionActivity::AwaitingInstruction,
        }),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, fact)| {
        let seq = index as i64;
        NodeFactRecord {
            seq,
            timestamp_ms: seq * 1000,
            fact,
            meta: NodeFactMeta {
                tree_id: tree.into(),
                node_execution_id: execution_id(if index == 0 { "outer" } else { node }),
                node_name: if index == 0 { "outer" } else { "session" }.into(),
                kind: if index == 0 {
                    NodeKindName::Fanout
                } else {
                    NodeKindName::Session
                },
                parent_id: (index != 0).then(|| execution_id("outer")),
                attempt: 1,
            },
        }
    })
    .collect()
}

#[cfg(test)]
pub fn completed_fanout() -> crate::domain::workflow::NodeExecution {
    use crate::domain::workflow::*;
    NodeExecution {
        worktree: None,
        id: execution_id("old"),
        execution_id: "tree".into(),
        node_name: "fan".into(),
        kind: NodeKindName::Fanout,
        attempt: 1,
        status: NodeExecutionStatus::Completed,
        superseded_by: None,
        process_presence: Default::default(),
        session_id: None,
        display_command: None,
        shell: None,
        cwd: None,
        result_summary: None,
        artifact: Some(Artifact {
            node_name: "fan".into(),
            contract: None,
            value: WorkflowValue::String("old".into()),
            produced_at: 2.0,
            request_id: None,
            submitted_at: None,
        }),
        token_usage: None,
        parent: None,
        completion_signals: Default::default(),
        started_at: 1.0,
        completed_at: Some(2.0),
    }
}

use crate::domain::workflow::{
    ExecutionParentRef, ExecutionTreeLaunch, Next, NodeDefinition, NodeFactMeta, NodeKind,
    NodeKindName, PendingNodeFact, SequenceChild, SequenceSpec, StartedFact, Target, TreeRootFact,
};
pub const TREE: &str = "00000000-0000-4000-8000-00000000e001";
pub fn definition() -> WorkflowDefinitionContent {
    WorkflowDefinitionContent {
        name: "wf".to_string(),
        description: String::new(),
        schemas: Default::default(),
        nodes: vec![
            NodeDefinition {
                name: "a".to_string(),
                ..NodeDefinition::default()
            },
            NodeDefinition {
                name: "run".to_string(),
                kind: NodeKind::Command {
                    spec: crate::domain::workflow::CommandSpec {
                        run: "true".to_string(),
                        env: [(
                            crate::domain::workflow::EnvironmentVariableName::new("DOC").unwrap(),
                            crate::domain::workflow::InputParameterRef::new("document").unwrap(),
                        )]
                        .into_iter()
                        .collect(),
                    },
                    artifact: None,
                },
                input: vec![crate::domain::workflow::InputParam {
                    name: "document".to_string(),
                    contract: None,
                }],
            },
            NodeDefinition {
                name: "main".to_string(),
                kind: NodeKind::Sequence(SequenceSpec {
                    children: vec![
                        SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "a".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: Next::To(Target::Node("run".into())),
                        },
                        SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "run".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: Next::To(Target::Exit),
                        },
                    ],
                }),
                ..NodeDefinition::default()
            },
        ],
        entry: "main".to_string(),
    }
}
pub fn node_started(
    node_execution_id: &str,
    node_name: &str,
    kind: NodeKindName,
    parent: Option<ExecutionParentRef>,
    timestamp: f64,
) -> PendingNodeFact {
    let workflow = load_definition(&definition());
    let definition_id = workflow.ids_by_display_name(node_name).pop().unwrap();
    let root = parent.is_none().then(|| {
        Box::new(TreeRootFact {
            repository_root: None,
            workspace_identity: "/repo".into(),
            worktree_path: "/repo".into(),
            request: "please".into(),
            workflow_name: workflow.name().into(),
            definition: Some(workflow),
            launched_as: ExecutionTreeLaunch::Workflow,
        })
    });
    PendingNodeFact {
        meta: NodeFactMeta {
            tree_id: TREE.into(),
            node_execution_id: NodeExecutionId::new(node_execution_id.into()).unwrap(),
            node_name: node_name.into(),
            kind,
            attempt: 1,
            parent_id: parent.as_ref().map(|parent| parent.parent_id.clone()),
        },
        timestamp,
        fact: NodeFact::Started(StartedFact {
            definition_id,
            inheritance: Default::default(),
            parent,
            root,
        }),
    }
}

#[cfg(test)]
pub(crate) mod prompts {
    use crate::domain::workflow::{
        DefinitionOrigins, NodeDefinition, NodeKind, SessionPrompts, SessionSpec,
        WorkflowDefinitionContent, WorkflowDirectory,
    };

    pub(crate) fn origins() -> DefinitionOrigins {
        DefinitionOrigins::new(WorkflowDirectory::new("/user".into()), "/builtin".into())
    }
    pub(crate) fn workflow_with_shared_prompts() -> WorkflowDefinitionContent {
        WorkflowDefinitionContent {
            nodes: ["first", "second"]
                .map(|name| NodeDefinition {
                    name: name.into(),
                    kind: NodeKind::Session {
                        spec: SessionSpec {
                            prompts: SessionPrompts {
                                system: vec!["p".into()],
                                user: vec!["ok".into(), "k".into(), "i".into()],
                            },
                            ..Default::default()
                        },
                        artifact: None,
                    },
                    ..Default::default()
                })
                .into(),
            ..Default::default()
        }
    }
}

#[cfg(test)]
pub(crate) fn push_record(
    records: &mut Vec<crate::domain::workflow::NodeFactRecord>,
    pending: PendingNodeFact,
) {
    let seq = records.len() as i64 + 1;
    records.push(crate::domain::workflow::NodeFactRecord {
        seq,
        meta: pending.meta,
        fact: pending.fact,
        timestamp_ms: (pending.timestamp * 1000.0) as i64,
    });
}

#[cfg(test)]
pub(crate) fn replay_fanout_progress(
    replayed: &mut crate::domain::workflow::entities::workflow_execution::ExecutionTree,
    facts: &[PendingNodeFact],
) {
    let mut records = Vec::new();
    for fact in facts {
        push_record(&mut records, fact.clone());
    }
    for record in &records {
        super::fact_replay::apply_record(replayed, record, false).unwrap();
    }
}
