use super::*;
use crate::domain::workflow::{
    ChildEntry, FanoutSpec, ItemsSource, NodeDefinition, NodeKind, WorkflowValue,
};

fn id(number: u32) -> NodeDefinitionId {
    NodeDefinitionId::new(format!("00000000-0000-4000-8000-{number:012x}")).unwrap()
}

#[test]
fn nested_fanout_item_definitions_keep_their_source_and_display_name_after_replay() {
    let fanout = |name: &str, child: &str| NodeDefinition {
        name: name.into(),
        kind: NodeKind::Fanout(FanoutSpec {
            children: vec![ChildEntry::reference(child)],
            items: Some(ItemsSource::Literal(vec![WorkflowValue::Null])),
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
        .with_item_definitions(workflow.entry(), 2, &mut next)
        .unwrap();
    let inner = outer.ids_by_display_name("inner#1").pop().unwrap();
    let (nested, second) = outer.with_item_definitions(&inner, 1, &mut next).unwrap();
    let replay = workflow
        .with_restored_item_definitions(&first)
        .unwrap()
        .with_restored_item_definitions(&second)
        .unwrap();
    let task = nested.ids_by_display_name("task#1#0");
    assert_eq!(task.len(), 1);
    let source = nested.node(&task[0]).unwrap().source.as_ref().unwrap();
    let original = nested.node(source).unwrap().source.as_ref().unwrap();
    assert_eq!(nested.node(original).unwrap().name, "task");
    assert_eq!(nested, replay);
    assert!(workflow.ids_by_display_name("task#1#0").is_empty());
}

#[test]
fn restore_rejects_a_cycle_of_definition_sources() {
    let workflow = ResolvedWorkflowDefinition::single_session(id(1), ProviderKind::Codex);
    let mut node = workflow.entry_node().unwrap().clone();
    node.source = Some(node.id.clone());
    assert!(ResolvedWorkflowDefinition::restore(
        "session".into(),
        String::new(),
        BTreeMap::new(),
        vec![node],
        id(1),
        true
    )
    .is_err());
}

#[test]
fn test_旧定義の復元_有効なfacet参照がある場合だけ拒否する() {
    // Given
    let source = WorkflowDefinitionContent {
        nodes: vec![NodeDefinition {
            name: "main".into(),
            kind: NodeKind::Session(SessionSpec {
                facets: crate::domain::workflow::FacetRefs {
                    policy: Some("../outside".into()),
                    knowledge: vec!["shared".into(), "shared".into()],
                    instruction: Some("".into()),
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
    assert!(workflow.facets_fixed());
    assert_eq!(
        workflow.referenced_facets(),
        [FacetPath::new("shared").unwrap()].into()
    );
    assert_eq!(
        rejected.unwrap_err(),
        WorkflowError::Validation("facets are not fixed at start".into())
    );
    assert!(!standalone.facets_fixed());
    assert!(standalone.referenced_facets().is_empty());
}
