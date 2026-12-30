use super::*;
use crate::domain::workflow::entities::workflow_execution::test_helpers::definition_fixture as fixture;
use crate::domain::workflow::entities::workflow_execution::test_helpers::definition_id_source;
use crate::domain::workflow::{NodeDefinition, WorkflowDefinitionContent};
#[test]
fn test_初期指示_本文の波括弧を残して入力を別に渡す() {
    // Given
    let node = NodeDefinition {
        name: "main".to_string(),
        kind: crate::domain::workflow::NodeKind::Session {
            spec: crate::domain::workflow::SessionSpec {
                prompts: crate::domain::workflow::SessionPrompts {
                    system: vec!["policy".into()],
                    user: vec!["instruction".to_string()],
                    ..Default::default()
                },
                ..Default::default()
            },
            artifact: None,
        },
        input: vec![crate::domain::workflow::InputParam {
            name: "context".to_string(),
            contract: None,
        }],
        ..Default::default()
    };
    let bindings = vec![(
        "context".to_string(),
        WorkflowValue::Object(
            [(
                "outer".into(),
                WorkflowValue::Object(
                    [("value".into(), WorkflowValue::String("nested".into()))].into(),
                ),
            )]
            .into(),
        ),
    )];

    // When
    let workflow = WorkflowDefinitionContent {
        nodes: vec![node],
        ..Default::default()
    }
    .load(&mut definition_id_source())
    .unwrap();

    let user = session_initial_instruction(
        workflow.node(workflow.entry()).unwrap(),
        Some("Do {{ context.outer.value }}"),
        &NodeExecutionId::new("run".into()).unwrap(),
        &bindings,
        &BTreeMap::new(),
    );
    // Then
    assert!(user.starts_with("Do {{ context.outer.value }}"));
    assert!(user.contains("## input: context"));
    assert!(user.contains("nested"));
}

#[test]
fn test_継続指示_今回の入力と提出先だけを渡す() {
    // Given
    let mut node = fixture::codex_session("main");
    let crate::domain::workflow::NodeKind::Session { spec, .. } = &mut node.kind else {
        unreachable!()
    };
    spec.prompts.user = vec!["initial".into()];
    node.input = vec![crate::domain::workflow::InputParam {
        name: "context".into(),
        contract: None,
    }];
    let workflow = WorkflowDefinitionContent {
        nodes: vec![node],
        ..Default::default()
    }
    .load(&mut definition_id_source())
    .unwrap();
    let node = workflow.node(workflow.entry()).unwrap();
    let id = NodeExecutionId::new("current".into()).unwrap();
    let bindings = [(
        "context".into(),
        WorkflowValue::String("current-value".into()),
    )];

    let first =
        session_initial_instruction(node, Some("initial-only"), &id, &bindings, &BTreeMap::new());
    // When
    let text = super::session_continuation_instruction(node, &id, &bindings, &BTreeMap::new());
    // Then
    assert!(first.contains("initial-only"));
    assert!(!text.contains("initial-only"));
    assert!(text.contains("current-value"));
    assert!(text.contains("releash workflow output submit"));
    assert!(text.contains("--node-execution current"));
}
