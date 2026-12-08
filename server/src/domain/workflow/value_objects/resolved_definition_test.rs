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
    assert_eq!(nested.loaded_node(&task[0]).unwrap().name, "task");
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
        id(1)
    )
    .is_err());
}
