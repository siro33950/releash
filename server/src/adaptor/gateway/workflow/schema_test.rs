use super::RawChildBody;

// serde_json の直接デシリアライズ（イベント payload 復元経路）は上流に
// 重複キー拒否が無いため、children エントリ本体の全フィールドが
// 自前の重複検出で守られていることを検証する。
#[test]
fn test_子エントリ本体は重複completionキーを拒否する() {
    let error = serde_json::from_str::<RawChildBody>(
        r#"{"command":"echo hi","completion":{"require":"approval"},"completion":{"require":"approval"}}"#,
    )
    .unwrap_err();
    assert!(error.to_string().contains("duplicate field `completion`"));
}

#[test]
fn test_子エントリ本体は空リスト後の重複inputキーを拒否する() {
    let error = serde_json::from_str::<RawChildBody>(
        r#"{"command":"echo hi","input":[],"input":["spec"]}"#,
    )
    .unwrap_err();
    assert!(error.to_string().contains("duplicate field `input`"));
}

use crate::domain::workflow as domain;
#[test]
fn workflow_definition_yaml_preserves_facet_refs_without_runtime_contents() {
    let workflow = super::WorkflowDefinitionYaml {
        name: "wf".to_string(),
        description: "desc".to_string(),
        schemas: Default::default(),
        nodes: vec![domain::NodeDefinition {
            name: "implement".to_string(),
            kind: domain::NodeKind::Session(domain::SessionSpec {
                facets: domain::FacetRefs {
                    knowledge: vec!["knowledge-a".to_string(), "knowledge-b".to_string()],
                    instruction: Some("inst".to_string()),
                    ..Default::default()
                },
                ..Default::default()
            }),
            ..Default::default()
        }],
    };

    let mapped = workflow.into_content();

    assert_eq!(
        mapped.nodes[0].session().unwrap().facets.knowledge,
        vec!["knowledge-a", "knowledge-b"]
    );
    assert_eq!(
        mapped.nodes[0]
            .session()
            .unwrap()
            .facets
            .instruction
            .as_deref(),
        Some("inst")
    );
}

#[test]
fn workflow_definition_yaml_preserves_fanout_child_and_items() {
    let workflow = super::WorkflowDefinitionYaml {
        name: "wf".to_string(),
        description: "desc".to_string(),
        schemas: Default::default(),
        nodes: vec![domain::NodeDefinition {
            name: "main".to_string(),
            kind: domain::NodeKind::Fanout(domain::FanoutSpec {
                children: vec![
                    domain::ChildEntry::reference("lint"),
                    domain::ChildEntry::reference("test"),
                ],
                items: Some(domain::ItemsSource::ArtifactField {
                    node: "plan".to_string(),
                    field_path: domain::FieldPath::new(["targets"]),
                }),
            }),
            ..Default::default()
        }],
    };

    let mapped = workflow.into_content();
    let fanout = mapped.nodes[0].fanout().unwrap();

    assert_eq!(
        fanout.children,
        vec![
            domain::ChildEntry::reference("lint"),
            domain::ChildEntry::reference("test"),
        ]
    );
    assert_eq!(
        fanout.items,
        Some(domain::ItemsSource::ArtifactField {
            node: "plan".to_string(),
            field_path: domain::FieldPath::new(["targets"]),
        })
    );
}
