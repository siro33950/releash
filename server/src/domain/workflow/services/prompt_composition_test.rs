use crate::domain::workflow::entities::workflow_execution::test_helpers::definition_fixture as fixture;
pub(crate) mod tests {
    use super::super::*;

    #[test]
    fn composes_policy_and_user_facet_parts() {
        let contents = FacetContents {
            policy: Some("policy".into()),
            knowledge: vec!["knowledge".into()],
            instruction: Some("instruction".into()),
        };
        let composed = compose_facets(Some(&contents));
        assert_eq!(composed.system_prompt.as_deref(), Some("policy"));
        assert_eq!(composed.user_message, "knowledge\n\ninstruction");
    }

    #[test]
    fn test_provider_tui初期指示_policyとuser_messageを各一度だけ連結する() {
        let instruction =
            provider_tui_initial_instruction(Some("policy"), "knowledge\ninstruction");

        assert_eq!(instruction, "policy\n\nknowledge\ninstruction");
        assert_eq!(instruction.matches("policy").count(), 1);
        assert_eq!(instruction.matches("instruction").count(), 1);
    }
}

use super::*;
use crate::domain::workflow::entities::workflow_execution::test_helpers::definition_id_source;
use crate::domain::workflow::{NodeDefinition, WorkflowDefinitionContent};

#[test]
fn test_delegate_起動指示は同一sessionでの再提出とturn終了と予約キーを説明する() {
    // Given
    let workflow = {
        use crate::domain::workflow::*;
        WorkflowDefinitionContent {
            schemas: [(
                "result".into(),
                SchemaDef::Object {
                    properties: [("done".into(), SchemaDef::Boolean)].into(),
                    required: ["done".into()].into(),
                },
            )]
            .into(),
            ..fixture::workflow(
                "test",
                vec![
                    NodeDefinition {
                        name: "main".into(),
                        kind: NodeKind::Session(SessionSpec {
                            provider: crate::domain::provider_lifecycle::ProviderKind::Codex,
                            facets: FacetRefs {
                                instruction: Some("implement".into()),
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                        artifact: Some("result".into()),
                        completion: NodeCompletion {
                            delegate: Some(SessionDelegate {
                                child: "check".into(),
                                inputs: vec![],
                                when: Predicate::Ref("child.ok".into()),
                                max_iterations: 2,
                            }),
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    fixture::command("check", "check"),
                ],
            )
        }
    }
    .load(&mut definition_id_source())
    .unwrap();
    let facets = crate::domain::workflow::FacetContents {
        instruction: Some("implement".into()),
        ..Default::default()
    };
    // When
    let (_, prompt) = leaf_prompt(
        workflow.node(workflow.entry()).unwrap(),
        Some(&facets),
        &NodeExecutionId::new("node-1".into()).unwrap(),
        &[],
        workflow.schemas(),
    )
    .unwrap();
    // Then
    assert!(prompt.contains("同じnode-executionへArtifactを再提出"));
    assert!(prompt.contains("childキーはengineが管理"));
    assert!(prompt.contains("turnを終了"));
    assert!(prompt.contains("--node-execution node-1"));
    assert!(prompt.contains("--type result"));
}

#[test]
fn test_commandテンプレート_既存のparameterとfield展開を維持する() {
    let bindings = vec![
        (
            "document".to_string(),
            WorkflowValue::String("it's {{ literal }}".to_string()),
        ),
        (
            "metadata".to_string(),
            WorkflowValue::Object([("count".into(), WorkflowValue::Integer(2_i64.into()))].into()),
        ),
    ];

    let rendered = render_parameter_references(
        "printf '%s' '{{ document }}'; printf '%s' '{{ metadata.count }}'",
        &bindings,
    );

    assert_eq!(
        rendered,
        "printf '%s' 'it's {{ literal }}'; printf '%s' '2'"
    );
}

#[test]
fn test_commandテンプレート_未解決参照を従来どおり残す() {
    assert_eq!(
        render_parameter_references("echo '{{ missing }}'", &[]),
        "echo '{{ missing }}'"
    );
}

#[test]
fn test_commandテンプレート_多段fieldを終端値へ展開する() {
    // Given
    let bindings = vec![(
        "document".to_string(),
        WorkflowValue::Object(
            [(
                "outer".into(),
                WorkflowValue::Object(
                    [(
                        "inner".into(),
                        WorkflowValue::Object(
                            [("text".into(), WorkflowValue::String("rendered".into()))].into(),
                        ),
                    )]
                    .into(),
                ),
            )]
            .into(),
        ),
    )];

    // When
    let rendered = render_parameter_references("echo '{{ document.outer.inner.text }}'", &bindings);

    // Then
    assert_eq!(rendered, "echo 'rendered'");
}

#[test]
fn test_sessionファセット_システムとユーザー本文の多段fieldを展開する() {
    // Given
    let node = NodeDefinition {
        name: "main".to_string(),
        kind: crate::domain::workflow::NodeKind::Session(crate::domain::workflow::SessionSpec {
            facets: crate::domain::workflow::FacetRefs {
                policy: Some("policy".to_string()),
                instruction: Some("instruction".to_string()),
                ..Default::default()
            },
            ..Default::default()
        }),
        input: vec![crate::domain::workflow::InputParam {
            name: "context".to_string(),
            contract: None,
        }],
        ..Default::default()
    };
    let facets = FacetContents {
        policy: Some("Policy {{ context.outer.value }}".to_string()),
        instruction: Some("Do {{ context.outer.value }}".to_string()),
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
    let (system, user) = leaf_prompt(
        workflow.node(workflow.entry()).unwrap(),
        Some(&facets),
        &NodeExecutionId::new("00000000-0000-4000-8000-000000000001".into()).unwrap(),
        &bindings,
        &BTreeMap::new(),
    )
    .unwrap();

    // Then
    assert!(system.unwrap().contains("Policy nested"));
    assert!(user.contains("Do nested"));
}

#[test]
fn test_継続指示_今回の入力と提出先だけを渡す() {
    // Given
    let mut node = fixture::codex_session("main");
    let crate::domain::workflow::NodeKind::Session(spec) = &mut node.kind else {
        unreachable!()
    };
    spec.facets.instruction = Some("initial".into());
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
    let facets = FacetContents {
        instruction: Some("initial-only".into()),
        ..Default::default()
    };
    let (_, first) = leaf_prompt(node, Some(&facets), &id, &bindings, &BTreeMap::new()).unwrap();
    // When
    let text = super::session_continuation_instruction(node, &id, &bindings, &BTreeMap::new());
    // Then
    assert!(first.contains("initial-only"));
    assert!(!text.contains("initial-only"));
    assert!(text.contains("current-value"));
    assert!(text.contains("releash workflow output submit"));
    assert!(text.contains("--node-execution current"));
}
