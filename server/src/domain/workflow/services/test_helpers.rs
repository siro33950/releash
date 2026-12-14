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

fn retried_delegate_parent_definition() -> WorkflowDefinitionContent {
    use crate::domain::workflow::*;
    WorkflowDefinitionContent {
        entry: "main".into(),
        nodes: vec![
            NodeDefinition {
                name: "main".into(),
                completion: NodeCompletion {
                    delegate: Some(SessionDelegate {
                        child: "judge".into(),
                        inputs: Vec::new(),
                        when: Predicate::Ref("child.passed".into()),
                        max_iterations: 2,
                    }),
                    ..NodeCompletion::require_approval()
                },
                ..Default::default()
            },
            NodeDefinition {
                name: "judge".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    }
}

pub fn retried_delegate_parent_facts() -> Vec<crate::domain::workflow::NodeFactRecord> {
    use crate::domain::workflow::*;
    let definition = retried_delegate_parent_definition();
    let resolved = load_definition(&definition);
    let root = TreeRootFact {
        repository_root: None,
        workspace_identity: "/repo".into(),
        worktree_path: "/repo".into(),
        request: String::new(),
        workflow_name: "retry-parent".into(),
        launched_as: ExecutionTreeLaunch::Workflow,
        definition: Some(resolved.clone()),
    };
    let tree = "00000000-0000-4000-8000-000000206300";
    let parent = "00000000-0000-4000-8000-000000206301";
    let next = "00000000-0000-4000-8000-000000206302";
    let child = "00000000-0000-4000-8000-000000206303";
    let mut records = Vec::new();
    let mut push = |id: &str, name: &str, parent: Option<&str>, attempt, fact| {
        let seq = records.len() as i64 + 1;
        records.push(NodeFactRecord {
            meta: NodeFactMeta {
                tree_id: tree.into(),
                node_execution_id: execution_id(id),
                node_name: name.into(),
                parent_id: parent.map(execution_id),
                kind: NodeKindName::Session,
                attempt,
            },
            seq,
            timestamp_ms: seq * 1000,
            fact,
        });
    };
    push(
        parent,
        "main",
        None,
        1,
        NodeFact::Started(StartedFact {
            definition_id: definition_id(&resolved, "main"),
            root: Some(Box::new(root)),
            parent: None,
            inheritance: Default::default(),
        }),
    );
    push(parent, "main", None, 1, session_attached("parent-agent"));
    push(
        parent,
        "main",
        None,
        1,
        NodeFact::SubmitReceived(SubmitReceivedFact { request_id: None }),
    );
    push(
        parent,
        "main",
        None,
        1,
        NodeFact::ArtifactProduced(ArtifactProducedFact {
            contract: None,
            value: WorkflowValue::Object(
                [
                    ("round".into(), WorkflowValue::Integer(1_i64.into())),
                    ("body".into(), WorkflowValue::String("private".into())),
                ]
                .into(),
            ),
            request_id: None,
        }),
    );
    push(
        parent,
        "main",
        None,
        1,
        NodeFact::StopReceived(StopReceivedFact {
            result_summary: None,
            token_usage: None,
        }),
    );
    push(
        child,
        "judge",
        Some(parent),
        1,
        NodeFact::Started(StartedFact {
            definition_id: definition_id(&resolved, "judge"),
            root: None,
            parent: Some(ExecutionParentRef::delegate_child(execution_id(parent))),
            inheritance: Default::default(),
        }),
    );
    push(
        child,
        "judge",
        Some(parent),
        1,
        session_attached("judge-agent"),
    );
    push(
        child,
        "judge",
        Some(parent),
        1,
        NodeFact::AgentActivityObserved(AgentActivityObservedFact {
            activity: crate::domain::agent_session::AgentSessionActivity::Working,
        }),
    );
    push(parent, "main", None, 1, NodeFact::RetryRequested);
    push(
        next,
        "main",
        None,
        2,
        NodeFact::Started(StartedFact {
            definition_id: definition_id(&resolved, "main"),
            root: None,
            parent: None,
            inheritance: Default::default(),
        }),
    );
    push(next, "main", None, 2, session_attached("next-parent-agent"));
    push(
        child,
        "judge",
        Some(parent),
        1,
        NodeFact::SubmitReceived(SubmitReceivedFact { request_id: None }),
    );
    push(
        child,
        "judge",
        Some(parent),
        1,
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
    );
    push(
        child,
        "judge",
        Some(parent),
        1,
        NodeFact::StopReceived(StopReceivedFact {
            result_summary: None,
            token_usage: None,
        }),
    );
    records
}

fn scoped_dynamic_fanout_definition() -> WorkflowDefinitionContent {
    use crate::domain::workflow::*;
    WorkflowDefinitionContent {
        entry: "main".into(),
        nodes: vec![
            NodeDefinition {
                name: "main".into(),
                completion: NodeCompletion {
                    delegate: Some(SessionDelegate {
                        child: "groups".into(),
                        inputs: Vec::new(),
                        when: Predicate::Ref("done".into()),
                        max_iterations: 2,
                    }),
                    ..Default::default()
                },
                ..Default::default()
            },
            NodeDefinition {
                name: "groups".into(),
                kind: NodeKind::Fanout(FanoutSpec {
                    children: vec![ChildEntry::reference("group")],
                    items: Some(ItemsSource::Literal(vec![
                        WorkflowValue::Integer(0_i64.into()),
                        WorkflowValue::Integer(1_i64.into()),
                    ])),
                }),
                ..Default::default()
            },
            NodeDefinition {
                name: "group".into(),
                kind: NodeKind::Sequence(SequenceSpec {
                    entry: None,
                    children: vec![
                        ChildEntry::reference("producer"),
                        ChildEntry::reference("inner"),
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
                kind: NodeKind::Fanout(FanoutSpec {
                    children: vec![ChildEntry::reference("judge")],
                    items: Some(ItemsSource::ArtifactField {
                        node: "producer".into(),
                        field_path: FieldPath::from_dotted("items").unwrap(),
                    }),
                }),
                completion: NodeCompletion::require_approval(),
                ..Default::default()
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
                    .with_item_definitions(&start.definition_id, *count, &mut || {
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
    push(
        206401,
        "main",
        None,
        session_attached("dynamic-parent-agent"),
    );
    push(
        206401,
        "main",
        None,
        NodeFact::SubmitReceived(SubmitReceivedFact { request_id: None }),
    );
    push(
        206401,
        "main",
        None,
        NodeFact::ArtifactProduced(ArtifactProducedFact {
            contract: None,
            value: WorkflowValue::Object(
                [("body".into(), WorkflowValue::String("private".into()))].into(),
            ),
            request_id: None,
        }),
    );
    push(
        206401,
        "main",
        None,
        NodeFact::StopReceived(StopReceivedFact {
            result_summary: None,
            token_usage: None,
        }),
    );
    let parent = ExecutionParentRef::delegate_child(execution_id(id(206401)));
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
        entry: None,
        children: vec![ChildEntry::reference("maker")],
    });
    definition.nodes.push(NodeDefinition {
        name: "maker".into(),
        ..Default::default()
    });
    let NodeKind::Fanout(fanout) = &mut definition
        .nodes
        .iter_mut()
        .find(|node| node.name == "inner")
        .unwrap()
        .kind
    else {
        unreachable!()
    };
    fanout.items = Some(ItemsSource::ArtifactField {
        node: "producer".into(),
        field_path: FieldPath::from_dotted("maker.items").unwrap(),
    });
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
    group.children[0].rules = Some(vec![if switch {
        Rule::Switch {
            on: "maker.verdict".into(),
            cases: [
                ("READY".into(), "inner".into()),
                ("HOLD".into(), "finished".into()),
            ]
            .into(),
            next: None,
        }
    } else {
        Rule::When {
            on: Predicate::Ref("maker.passed".into()),
            then: "inner".into(),
            next: "finished".into(),
        }
    }]);
    if fanout {
        definition
            .nodes
            .iter_mut()
            .find(|node| node.name == "producer")
            .unwrap()
            .kind = NodeKind::Fanout(FanoutSpec {
            items: None,
            children: vec![ChildEntry::reference("maker")],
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

fn delegated_routing_definition(switch: bool) -> WorkflowDefinitionContent {
    use crate::domain::workflow::*;
    let mut definition = composite_routing_definition(false, switch);
    let group = definition
        .nodes
        .iter_mut()
        .find(|node| node.name == "group")
        .unwrap();
    let NodeKind::Sequence(group) = &mut group.kind else {
        unreachable!()
    };
    match &mut group.children[0].rules.as_mut().unwrap()[0] {
        Rule::Switch { on, .. } => *on = "child.verdict".into(),
        Rule::When { on, .. } => *on = Predicate::Ref("child.passed".into()),
        _ => unreachable!(),
    }
    let producer = definition
        .nodes
        .iter_mut()
        .find(|node| node.name == "producer")
        .unwrap();
    producer.kind = NodeKind::Session(Default::default());
    producer.completion.delegate = Some(SessionDelegate {
        child: "maker".into(),
        inputs: Vec::new(),
        max_iterations: 2,
        when: Predicate::Ref("child.passed".into()),
    });
    let inner = definition
        .nodes
        .iter_mut()
        .find(|node| node.name == "inner")
        .unwrap();
    let NodeKind::Fanout(inner) = &mut inner.kind else {
        unreachable!()
    };
    inner.items = Some(ItemsSource::ArtifactField {
        node: "producer".into(),
        field_path: FieldPath::from_dotted("child.items").unwrap(),
    });
    definition
}

pub fn delegated_routing_facts(switch: bool) -> Vec<crate::domain::workflow::NodeFactRecord> {
    with_item_records(delegated_routing_records(switch))
}

fn delegated_routing_records(switch: bool) -> Vec<crate::domain::workflow::NodeFactRecord> {
    use crate::domain::workflow::*;
    let mut records = composite_routing_records(false, switch);
    let NodeFact::Started(started) = &mut records[0].fact else {
        unreachable!()
    };
    let resolved = load_definition(&delegated_routing_definition(switch));
    started.root.as_mut().unwrap().definition = Some(resolved.clone());
    let mut expanded = Vec::new();
    for mut record in records {
        if record.meta.node_name == "producer" && matches!(record.fact, NodeFact::Started(_)) {
            record.meta.kind = NodeKindName::Session;
            expanded.push(record.clone());
            for fact in [
                NodeFact::SubmitReceived(SubmitReceivedFact { request_id: None }),
                NodeFact::ArtifactProduced(ArtifactProducedFact {
                    value: WorkflowValue::Object(
                        [(
                            "body".into(),
                            WorkflowValue::String("private-worker".into()),
                        )]
                        .into(),
                    ),
                    contract: None,
                    request_id: None,
                }),
                NodeFact::StopReceived(StopReceivedFact {
                    result_summary: None,
                    token_usage: None,
                }),
            ] {
                let mut submission = record.clone();
                submission.fact = fact;
                expanded.push(submission);
            }
            continue;
        }
        if record.meta.node_name == "maker" {
            if let NodeFact::Started(started) = &mut record.fact {
                started.parent = Some(ExecutionParentRef::delegate_child(
                    record.meta.parent_id.clone().unwrap(),
                ));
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

pub fn stop_first_delegate_facts() -> Vec<crate::domain::workflow::NodeFactRecord> {
    let mut records = retried_delegate_parent_facts();
    let end = records.len();
    records[end - 3..].rotate_right(1);
    for (index, record) in records.iter_mut().enumerate() {
        record.seq = index as i64 + 1;
        record.timestamp_ms = record.seq * 1000;
    }
    records
}

fn session_timestamp_definition() -> WorkflowDefinitionContent {
    use crate::domain::workflow::*;
    let command = || {
        NodeKind::Command(CommandSpec {
            command: "true".into(),
            env: Default::default(),
        })
    };
    WorkflowDefinitionContent {
        entry: "outer".into(),
        nodes: vec![
            NodeDefinition {
                name: "outer".into(),
                kind: NodeKind::Fanout(FanoutSpec {
                    items: None,
                    children: vec![ChildEntry::reference("main"), ChildEntry::reference("side")],
                }),
                ..Default::default()
            },
            NodeDefinition {
                name: "main".into(),
                completion: NodeCompletion {
                    delegate: Some(SessionDelegate {
                        child: "verify".into(),
                        inputs: vec![],
                        max_iterations: 2,
                        when: Predicate::Ref("child.done".into()),
                    }),
                    ..NodeCompletion::require_approval()
                },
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
    let delegate = ExecutionParentRef::delegate_child(id("main"));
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
            }),
        ),
        (
            "verify",
            Some(delegate.clone()),
            start("verify", Some(delegate.clone())),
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
        ("verify", Some(delegate.clone()), exit(1)),
        ("main", Some(outer.clone()), approval()),
        ("side", Some(side.clone()), exit(1)),
        ("main", Some(outer.clone()), exit(0)),
        (
            "verify",
            Some(delegate.clone()),
            artifact(WorkflowValue::Object(
                [
                    ("done".into(), WorkflowValue::Boolean(true)),
                    ("body".into(), WorkflowValue::String("private-child".into())),
                ]
                .into(),
            )),
        ),
        ("verify", Some(delegate.clone()), exit(0)),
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
        entry: None,
        children: vec![ChildEntry::reference("side-leaf")],
    });
    side.completion = NodeCompletion::require_approval();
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
        entry: "session".into(),
        nodes: vec![NodeDefinition {
            name: "session".into(),
            worktree: Some(WorktreeMode::Isolated),
            ..Default::default()
        }],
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
            definition_id: definition_id(&resolved, "session"),
            root: Some(Box::new(root)),
            parent: None,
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
        }),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, fact)| {
        let seq = index as i64 + 1;
        NodeFactRecord {
            seq,
            timestamp_ms: seq * 1000,
            fact,
            meta: NodeFactMeta {
                tree_id: tree.into(),
                node_execution_id: execution_id(node),
                node_name: "session".into(),
                kind: NodeKindName::Session,
                parent_id: None,
                attempt: 1,
            },
        }
    })
    .collect()
}

fn isolated_delegate_definition(submitted: bool) -> WorkflowDefinitionContent {
    use crate::domain::workflow::*;
    let mut definition = retried_delegate_parent_definition();
    let main = definition
        .nodes
        .iter_mut()
        .find(|node| node.name == "main")
        .unwrap();
    main.artifact = Some("result".into());
    main.completion = NodeCompletion {
        delegate: Some(SessionDelegate {
            child: "judge".into(),
            inputs: vec![],
            when: if submitted {
                Predicate::And(vec![
                    Predicate::Ref("done".into()),
                    Predicate::Ref("child.passed".into()),
                ])
            } else {
                Predicate::Ref("done".into())
            },
            max_iterations: 1,
        }),
        ..Default::default()
    };
    definition.schemas.insert(
        "result".into(),
        SchemaDef::Object {
            properties: [("done".into(), SchemaDef::Boolean)].into(),
            required: ["done".into()].into(),
        },
    );
    let judge = definition
        .nodes
        .iter_mut()
        .find(|node| node.name == "judge")
        .unwrap();
    judge.worktree = Some(WorktreeMode::Isolated);
    if submitted {
        judge.artifact = Some("judgment".into());
        definition.schemas.insert(
            "judgment".into(),
            SchemaDef::Object {
                properties: [("passed".into(), SchemaDef::Boolean)].into(),
                required: ["passed".into()].into(),
            },
        );
    }
    definition
}

pub fn isolated_delegate_facts(submitted: bool) -> Vec<crate::domain::workflow::NodeFactRecord> {
    use crate::domain::workflow::*;
    let mut records = retried_delegate_parent_facts();
    records.retain(|record| {
        record.meta.attempt == 1
            && !matches!(record.fact, NodeFact::RetryRequested)
            && (submitted
                || record.meta.node_name != "judge"
                || !matches!(record.fact, NodeFact::ArtifactProduced(_)))
    });
    let NodeFact::Started(started) = &mut records[0].fact else {
        unreachable!()
    };
    let root = started.root.as_mut().unwrap();
    root.repository_root = Some("/repo".into());
    let resolved = load_definition(&isolated_delegate_definition(submitted));
    started.root.as_mut().unwrap().definition = Some(resolved.clone());
    for (index, record) in records.iter_mut().enumerate() {
        if let NodeFact::ArtifactProduced(artifact) = &mut record.fact {
            if record.meta.node_name == "main" {
                artifact.value =
                    WorkflowValue::Object([("done".into(), WorkflowValue::Boolean(false))].into());
            }
        }
        if record.meta.node_name == "judge" {
            if let NodeFact::Started(started) = &mut record.fact {
                started.inheritance =
                    crate::domain::workflow::value_objects::ConversationInheritance::Never {
                        worktree: Some(IsolatedWorktree::for_attempt(
                            "/repo",
                            &record.meta.node_execution_id,
                            1,
                        )),
                    };
            }
        }
        record.seq = index as i64 + 1;
        record.timestamp_ms = record.seq * 1000;
    }
    records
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
    ChildEntry, ExecutionParentRef, ExecutionTreeLaunch, NodeDefinition, NodeFactMeta, NodeKind,
    NodeKindName, PendingNodeFact, SequenceSpec, StartedFact, TreeRootFact,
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
                kind: NodeKind::Command(crate::domain::workflow::CommandSpec {
                    command: "true".to_string(),
                    env: [(
                        crate::domain::workflow::EnvironmentVariableName::new("DOC").unwrap(),
                        crate::domain::workflow::InputParameterRef::new("document").unwrap(),
                    )]
                    .into_iter()
                    .collect(),
                }),
                input: vec![crate::domain::workflow::InputParam {
                    name: "document".to_string(),
                    contract: None,
                }],
                ..NodeDefinition::default()
            },
            NodeDefinition {
                name: "main".to_string(),
                kind: NodeKind::Sequence(SequenceSpec {
                    entry: None,
                    children: vec![ChildEntry::reference("a"), ChildEntry::reference("run")],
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
