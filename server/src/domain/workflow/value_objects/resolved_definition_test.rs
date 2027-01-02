use super::*;
use crate::domain::workflow::{FanoutChild, FanoutSpec, NodeDefinition, NodeKind, ValueRef};

fn id(number: u32) -> NodeDefinitionId {
    NodeDefinitionId::new(format!("00000000-0000-4000-8000-{number:012x}")).unwrap()
}

#[test]
fn test_入れ子の並列実行_再生後も出所と表示名を保つ() {
    // Given
    let fanout = |name: &str, child: &str| NodeDefinition {
        name: name.into(),
        kind: NodeKind::Fanout(FanoutSpec {
            children: vec![FanoutChild {
                each: Some(ValueRef::new("list")),
                ..FanoutChild::reference(child)
            }],
        }),
        ..NodeDefinition::default()
    };
    let source = WorkflowDefinitionContent {
        nodes: vec![
            fanout("main", "inner"),
            fanout("inner", "task"),
            NodeDefinition {
                name: "task".into(),
                ..NodeDefinition::default()
            },
        ],
        ..WorkflowDefinitionContent::default()
    };
    let mut sequence = (1..).map(id);
    let mut next = || sequence.next().unwrap();
    let workflow = source.load(&mut next).unwrap();
    let (outer, first) = workflow
        .with_item_definitions(workflow.entry(), &[Some(2)], &mut next)
        .unwrap();
    let [inner]: [_; 1] = outer.ids_by_display_name("inner#1").try_into().unwrap();
    let (nested, second) = outer
        .with_item_definitions(&inner, &[Some(1)], &mut next)
        .unwrap();
    // When
    let replay = workflow
        .with_restored_item_definitions(&first)
        .unwrap()
        .with_restored_item_definitions(&second)
        .unwrap();
    let task = nested.ids_by_display_name("task#1#0");
    // Then
    assert_eq!(task.len(), 1);
    let source = nested.node(&task[0]).unwrap().source.as_ref().unwrap();
    let outer_task = nested.node(source).unwrap();
    assert_eq!(outer_task.name, "task#1");
    let original = outer_task.source.as_ref().unwrap();
    assert_eq!(nested.node(original).unwrap().name, "task");
    assert_eq!(nested, replay);
    assert!(workflow.ids_by_display_name("task#1#0").is_empty());
}

#[test]
fn test_定義の復元_参照元の循環を拒否する() {
    // Given
    let workflow = ResolvedWorkflowDefinition::single_session(id(1), ProviderKind::Codex);
    let mut node = workflow.entry_node().unwrap().clone();
    node.source = Some(node.id.clone());
    // When / Then
    assert_eq!(
        ResolvedWorkflowDefinition::restore(
            "session".into(),
            String::new(),
            BTreeMap::new(),
            vec![node],
            id(1),
            true
        )
        .unwrap_err(),
        WorkflowError::Validation("cyclic definition source".into())
    );
}

#[test]
fn test_旧定義の復元_有効なprompt参照がある場合だけ拒否する() {
    // Given
    let source = WorkflowDefinitionContent {
        nodes: vec![NodeDefinition {
            name: "main".into(),
            kind: NodeKind::Session {
                spec: SessionSpec {
                    prompts: crate::domain::workflow::SessionPrompts {
                        system: vec!["../outside".into()],
                        user: vec!["shared".into(), "shared".into(), "".into()],
                    },
                    ..Default::default()
                },
                artifact: None,
            },
            ..Default::default()
        }],
        ..Default::default()
    };
    let workflow = source.load(&mut || id(1)).unwrap();
    let restore = |definition: &ResolvedWorkflowDefinition| {
        ResolvedWorkflowDefinition::restore(
            definition.name().into(),
            String::new(),
            BTreeMap::new(),
            definition.nodes().into_iter().cloned().collect(),
            id(1),
            false,
        )
    };
    // When
    let rejected = restore(&workflow);
    let standalone = restore(&ResolvedWorkflowDefinition::single_session(
        id(1),
        ProviderKind::Codex,
    ))
    .unwrap();
    // Then
    assert!(workflow.prompts_fixed());
    assert_eq!(
        workflow.referenced_prompts(),
        [PromptPath::new("shared").unwrap()].into()
    );
    assert_eq!(
        rejected.unwrap_err(),
        WorkflowError::Validation("prompts are not fixed at start".into())
    );
    assert!(!standalone.prompts_fixed());
    assert!(standalone.referenced_prompts().is_empty());
}

#[test]
fn test_分岐_欠損と型違いと一致しない値は失敗側か既定の行き先を選ぶ() {
    use crate::domain::workflow::WorkflowValue as V;
    // Given
    let field = FieldPath::new(["result".to_string()]);
    let next = ResolvedTarget::Node(id(1));
    let check = ResolvedNext::Check {
        field: field.clone(),
        pass: next.clone(),
        fail: ResolvedTarget::Exit,
    };
    let choice = ResolvedNext::Match {
        field,
        cases: [("ok".into(), next.clone())].into(),
        default: ResolvedTarget::Exit,
    };
    let data = |value| V::Object([("result".into(), value)].into());
    // When / Then
    for value in [
        None,
        Some(V::Object(Default::default())),
        Some(data(V::Boolean(false))),
        Some(data(V::String("other".into()))),
    ] {
        assert_eq!(check.decide(value.as_ref()), &ResolvedTarget::Exit);
        assert_eq!(choice.decide(value.as_ref()), &ResolvedTarget::Exit);
    }
    assert_eq!(check.decide(Some(&data(V::Boolean(true)))), &next);
    assert_eq!(choice.decide(Some(&data(V::String("ok".into())))), &next);
}
#[test]
fn test_定義の読み込み_子ではない行き先を拒否する() {
    use crate::domain::workflow::{Next, SequenceChild, SequenceSpec, Target};
    // Given
    let wf = WorkflowDefinitionContent {
        entry: "main".into(),
        nodes: vec![
            NodeDefinition {
                name: "main".into(),
                kind: NodeKind::Sequence(SequenceSpec {
                    children: vec![SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "step".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: Next::To(Target::Node("outside".into())),
                    }],
                }),
                ..Default::default()
            },
            NodeDefinition {
                name: "step".into(),
                ..Default::default()
            },
            NodeDefinition {
                name: "outside".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let mut n = 0;
    // When
    let result = wf.load(&mut || {
        n += 1;
        id(n)
    });
    // Then
    assert_eq!(
        result.unwrap_err(),
        WorkflowError::validation(format!(
            "target {} is not a child of sequence {}",
            id(3),
            id(1)
        ))
    );
}

#[test]
fn test_並列実行_共有する行き先を子と要素ごとに複製して再生する() {
    use crate::domain::workflow::{Next, SequenceChild, SequenceSpec, Target};
    // Given
    let seq = |name: &str, step: &str| NodeDefinition {
        name: name.into(),
        kind: NodeKind::Sequence(SequenceSpec {
            children: vec![
                SequenceChild {
                    approval: false,
                    isolated: false,
                    name: step.into(),
                    inputs: vec![],
                    lifetime: None,
                    loop_guard: None,
                    next: Next::To(Target::Node("cleanup".into())),
                },
                SequenceChild {
                    name: "cleanup".into(),
                    inputs: vec![],
                    approval: false,
                    isolated: false,
                    lifetime: None,
                    loop_guard: None,
                    next: Next::To(Target::Exit),
                },
            ],
        }),
        ..Default::default()
    };
    let leaf = |name: &str| NodeDefinition {
        name: name.into(),
        ..Default::default()
    };
    let wf = WorkflowDefinitionContent {
        nodes: vec![
            NodeDefinition {
                name: "main".into(),
                kind: NodeKind::Fanout(FanoutSpec {
                    children: ["review", "test"]
                        .into_iter()
                        .map(|name| FanoutChild {
                            each: Some(ValueRef::new("list")),
                            ..FanoutChild::reference(name)
                        })
                        .collect(),
                }),
                ..Default::default()
            },
            seq("review", "a"),
            seq("test", "b"),
            leaf("a"),
            leaf("b"),
            leaf("cleanup"),
        ],
        ..Default::default()
    };
    let mut ids = (1..).map(id);
    let mut next = || ids.next().unwrap();
    let loaded = wf.load(&mut next).unwrap();
    // When
    let (expanded, records) = loaded
        .with_item_definitions(loaded.entry(), &[Some(1), Some(1)], &mut next)
        .unwrap();
    let replay = loaded.with_restored_item_definitions(&records).unwrap();
    // Then
    assert_eq!(expanded, replay);
    assert_eq!(expanded.ids_by_display_name("cleanup#0").len(), 2);
    for (index, name) in ["review#0", "test#0"].into_iter().enumerate() {
        let seq = replay
            .node(&replay.ids_by_display_name(name)[0])
            .unwrap()
            .sequence()
            .unwrap();
        let target = records
            .iter()
            .find(|r| r.child_index == index && r.source == id(6))
            .unwrap();
        assert_eq!(
            seq.route(&seq.children[0].node, None, &Default::default())
                .unwrap(),
            RouteDecision::TransitionTo(target.id.clone())
        );
    }
    for duplicate_id in [true, false] {
        let mut invalid = records.clone();
        let mut duplicate = records[0].clone();
        if duplicate_id {
            duplicate.item_index += 1
        } else {
            duplicate.id = id(100)
        }
        invalid.push(duplicate);
        assert_eq!(
            loaded.with_restored_item_definitions(&invalid).unwrap_err(),
            WorkflowError::Validation("duplicate item definition".into())
        );
    }
}

#[test]
fn test_定義の復元_子ではない行き先とcommandの会話引き継ぎを拒否する() {
    use crate::domain::workflow::{
        entities::workflow_execution::test_helpers::definition_fixture as fixture, SessionLifetime,
    };
    // Given
    let source = fixture::placed(
        fixture::workflow(
            "test",
            vec![
                fixture::command("main", "true"),
                fixture::codex_session("outside"),
            ],
        ),
        false,
        false,
    );
    let mut ids = (1..).map(id);
    let loaded = source.load(&mut || ids.next().unwrap()).unwrap();
    let seq = loaded.entry_node().unwrap().sequence().unwrap();
    // When
    let invalid = seq.route(&id(3), None, &Default::default());
    // Then
    assert_eq!(
        invalid.unwrap_err(),
        WorkflowError::invalid_state(format!(
            "definition {} is not a child of the sequence",
            id(3)
        ))
    );
    for invalid in 0..4 {
        // Given
        let mut nodes: Vec<_> = loaded.nodes().into_iter().cloned().collect();
        let ResolvedNodeKind::Sequence(seq) = &mut nodes[0].kind else {
            unreachable!()
        };
        let child = &mut seq.children[0];
        let target = ResolvedTarget::Node(id(3));
        match invalid {
            0 => {
                child.next = ResolvedNext::Check {
                    field: FieldPath::new(["ok"]),
                    pass: ResolvedTarget::Exit,
                    fail: target,
                }
            }
            1 => {
                child.next = ResolvedNext::Match {
                    field: FieldPath::new(["state"]),
                    cases: [("done".into(), target)].into(),
                    default: ResolvedTarget::Exit,
                }
            }
            2 => {
                child.loop_guard = Some(ResolvedLoopGuard {
                    max_iterations: 1.try_into().unwrap(),
                    on_exhausted: target,
                })
            }
            _ => child.placement.lifetime = SessionLifetime::Scoped,
        }
        // When
        let result = ResolvedWorkflowDefinition::restore(
            "test".into(),
            String::new(),
            BTreeMap::new(),
            nodes,
            id(1),
            true,
        );
        // Then
        let reason = if invalid == 3 {
            format!(
                "conversation lifetime on a child that is not a session: {}",
                id(2)
            )
        } else {
            format!("target {} is not a child of sequence {}", id(3), id(1))
        };
        assert_eq!(result.unwrap_err(), WorkflowError::validation(reason));
    }
}

#[test]
fn test_会話の範囲_同じsessionを呼ぶ要素ごとに範囲を保つ() {
    use crate::domain::workflow::{
        entities::workflow_execution::test_helpers::definition_fixture as fixture, Next,
        SequenceChild, SessionLifetime, Target,
    };
    // Given
    let child = |name: &str, lifetime| SequenceChild {
        approval: false,
        isolated: false,
        name: name.into(),
        inputs: vec![],
        next: Next::To(Target::Exit),
        loop_guard: None,
        lifetime,
    };
    let workflow = fixture::workflow(
        "example",
        vec![
            fixture::sequence(
                "main",
                vec![
                    child("plan", None),
                    child("implement", Some(SessionLifetime::Scoped)),
                ],
            ),
            fixture::sequence(
                "other",
                vec![
                    child("implement", Some(SessionLifetime::Singleton)),
                    child("review", Some(SessionLifetime::Singleton)),
                ],
            ),
            fixture::codex_session("plan"),
            fixture::codex_session("implement"),
            fixture::codex_session("review"),
            fixture::codex_session("standalone"),
        ],
    );
    // When
    let mut ids = (1..).map(id);
    let loaded = workflow.load(&mut || ids.next().unwrap()).unwrap();
    // Then
    let placement = |parent, child| {
        loaded
            .node(&id(parent))
            .unwrap()
            .child_placement(loaded.node(&id(child)).unwrap(), None)
            .unwrap()
            .lifetime
    };
    assert_eq!(placement(1, 3), SessionLifetime::Transient);
    assert_eq!(placement(1, 4), SessionLifetime::Scoped);
    assert_eq!(placement(2, 4), SessionLifetime::Singleton);
}

#[test]
fn test_展開した定義の復元_要素を持つsequenceの会話の範囲を復元する() {
    use crate::domain::workflow::{
        entities::workflow_execution::test_helpers::definition_fixture as fixture, Next,
        SequenceChild, SessionLifetime, Target,
    };
    // Given
    let mut branch = FanoutChild::reference("branch");
    branch.each = Some(ValueRef::new("list"));
    let mut main = fixture::fanout("main", vec![branch]);
    main.input.push(crate::domain::workflow::InputParam {
        name: "list".into(),
        contract: None,
    });
    let workflow = fixture::workflow(
        "example",
        vec![
            main,
            fixture::sequence(
                "branch",
                vec![SequenceChild {
                    approval: false,
                    isolated: false,
                    name: "agent".into(),
                    lifetime: Some(SessionLifetime::Scoped),
                    inputs: vec![],
                    loop_guard: None,
                    next: Next::To(Target::Exit),
                }],
            ),
            fixture::codex_session("agent"),
        ],
    );
    let mut ids = (1..).map(id);
    let mut next = || ids.next().unwrap();
    let loaded = workflow.load(&mut next).unwrap();
    let (_, records) = loaded
        .with_item_definitions(loaded.entry(), &[Some(1)], &mut next)
        .unwrap();
    let agent_id = loaded.ids_by_display_name("agent")[0].clone();
    let agent = records
        .iter()
        .find(|record| record.source == agent_id)
        .unwrap();
    // When
    let replay = loaded.with_restored_item_definitions(&records).unwrap();
    // Then
    let parent = replay
        .node(&replay.ids_by_display_name("branch#0")[0])
        .unwrap();
    assert_eq!(
        parent
            .child_placement(replay.node(&agent.id).unwrap(), None)
            .unwrap()
            .lifetime,
        SessionLifetime::Scoped
    );
}

#[test]
fn test_遷移先_上限に達した子だけを辿り循環を拒む() {
    // Given
    let child = |number, other| ResolvedSequenceChild {
        node: id(number),
        name: format!("step{number}"),
        inputs: vec![],
        placement: Default::default(),
        next: ResolvedNext::To(ResolvedTarget::Node(id(number))),
        loop_guard: Some(ResolvedLoopGuard {
            max_iterations: 1.try_into().unwrap(),
            on_exhausted: ResolvedTarget::Node(id(other)),
        }),
    };
    let seq = ResolvedSequenceSpec {
        children: vec![child(1, 2), child(2, 1)],
    };
    // When
    let next = seq.route(&id(1), None, &[(id(1), 1)].into());
    let cycle = seq.route(&id(1), None, &[(id(1), 1), (id(2), 1)].into());
    // Then
    assert_eq!(next.unwrap(), RouteDecision::TransitionTo(id(2)));
    assert_eq!(
        cycle.unwrap_err(),
        WorkflowError::validation("loop_guard on_exhausted chain depth exceeded")
    );
}

#[test]
fn test_並列の子の指定_位置と定義が一致する場合だけ返す() {
    use crate::domain::workflow::{
        entities::workflow_execution::test_helpers::definition_fixture as fixture, FanoutSlot,
    };
    // Given
    let source = fixture::workflow(
        "parallel",
        vec![
            fixture::fanout(
                "main",
                vec![
                    FanoutChild {
                        approval: true,
                        ..FanoutChild::reference("first")
                    },
                    FanoutChild::reference("second"),
                ],
            ),
            fixture::codex_session("first"),
            fixture::codex_session("second"),
        ],
    );
    let mut ids = (1..).map(id);
    let workflow = source.load(&mut || ids.next().unwrap()).unwrap();
    let parent = workflow.entry_node().unwrap();
    let first = workflow.node(&id(2)).unwrap();
    let slot = |child_index| {
        Some(FanoutSlot {
            item_index: None,
            child_index,
        })
    };
    // When
    let valid = parent.child_placement(first, slot(0));
    let invalid = [None, slot(1), slot(2)].map(|pos| parent.child_placement(first, pos));
    // Then
    assert!(valid.unwrap().options.approval);
    assert_eq!(invalid, [None; 3]);
}
