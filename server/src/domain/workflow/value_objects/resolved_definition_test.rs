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
fn test_定義の読み込み_子ではない行き先の定義idに解決する() {
    use crate::domain::workflow::{Next, SequenceChild, SequenceSpec, Target};
    // Given
    let wf = WorkflowDefinitionContent {
        entry: "main".into(),
        nodes: vec![
            NodeDefinition {
                name: "main".into(),
                kind: NodeKind::Sequence(SequenceSpec {
                    children: vec![SequenceChild {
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
    let loaded = result.unwrap();
    let seq = loaded.entry_node().unwrap().sequence().unwrap();
    assert_eq!(
        seq.route(&id(2), None, &Default::default()).unwrap(),
        RouteDecision::TransitionTo(id(3))
    );
    assert_eq!(
        seq.route(&id(3), None, &Default::default()).unwrap(),
        RouteDecision::Completed
    );
}

#[test]
fn test_並列実行_共有する行き先を子と要素ごとに複製して再生する() {
    use crate::domain::workflow::{Next, SequenceChild, SequenceSpec, Target};
    // Given
    let seq = |name: &str, step: &str| NodeDefinition {
        name: name.into(),
        kind: NodeKind::Sequence(SequenceSpec {
            children: vec![SequenceChild {
                name: step.into(),
                inputs: vec![],
                lifetime: None,
                loop_guard: None,
                next: Next::To(Target::Node("cleanup".into())),
            }],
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
fn test_定義の復元_sequenceの子ではないsessionの会話引き継ぎを拒否する() {
    use crate::domain::workflow::SessionLifetime;
    // Given
    let workflow = ResolvedWorkflowDefinition::single_session(id(1), ProviderKind::Codex);
    let mut node = workflow.entry_node().unwrap().clone();
    let ResolvedNodeKind::Session {
        conversation_lifetime,
        ..
    } = &mut node.kind
    else {
        unreachable!()
    };
    *conversation_lifetime = SessionLifetime::Scoped;
    // When
    let result = ResolvedWorkflowDefinition::restore(
        "session".into(),
        String::new(),
        BTreeMap::new(),
        vec![node],
        id(1),
        true,
    );
    // Then
    assert_eq!(
        result.unwrap_err(),
        WorkflowError::validation(format!(
            "conversation lifetime on a session outside a sequence: {}",
            id(1)
        ))
    );
}

#[test]
fn test_会話の範囲_複数の要素が同じ名前を指すときは省略も含めて最初の値を使う() {
    use crate::domain::workflow::{
        entities::workflow_execution::test_helpers::definition_fixture as fixture, Next,
        SequenceChild, SessionLifetime, Target,
    };
    // Given
    let child = |name: &str, lifetime| SequenceChild {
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
                    child("plan", Some(SessionLifetime::Scoped)),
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
    let lifetimes = workflow.call_lifetimes();
    // Then
    assert_eq!(
        lifetimes,
        BTreeMap::from([
            ("plan", SessionLifetime::Transient),
            ("implement", SessionLifetime::Scoped),
            ("review", SessionLifetime::Singleton),
        ])
    );
}

#[test]
fn test_展開した定義の復元_scopedのsessionだけが残り親のsequenceが欠けた記録を拒否する() {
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
    let result = loaded.with_restored_item_definitions(std::slice::from_ref(agent));
    // Then
    assert_eq!(
        result.unwrap_err(),
        WorkflowError::validation(format!(
            "conversation lifetime on a session outside a sequence: {}",
            agent.id
        ))
    );
}
