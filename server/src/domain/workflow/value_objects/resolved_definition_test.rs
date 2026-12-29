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
            kind: NodeKind::Session(SessionSpec {
                prompts: crate::domain::workflow::SessionPrompts {
                    system: vec!["../outside".into()],
                    user: vec!["shared".into(), "shared".into(), "".into()],
                },
                ..Default::default()
            }),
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
fn test_定義の読み込み_同じ連続実行の外にある行き先を拒む() {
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
    assert!(result.is_err());
}
