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
                    knowledge: vec![
                        "knowledge-a".to_string(),
                        "knowledge-b".to_string(),
                        "knowledge-a".to_string(),
                    ],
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
        vec!["knowledge-a", "knowledge-b", "knowledge-a"]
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

#[test]
fn test_workflow定義の変換_loop_guardとfanoutのitemと子を往復する() {
    // Given
    let source = serde_json::json!({
         "description": "",
        "nodes": {
            "main": {"sequence":{"children":[{"fix":{"rules":[{"loop_guard":{"max_iterations":2,"on_exhausted":"done"}}]}}]}},
            "fix": {"fanout":{"children":["worker"],"items":[{"path":"src/lib.rs"}]}},
            "worker": {"command":"true"},
            "done": {"command":"true"}
        }
    });
    // When
    let definition: super::WorkflowDefinitionYaml = serde_json::from_value(source.clone()).unwrap();
    let encoded = serde_json::to_value(&definition).unwrap();
    // Then
    assert_eq!(encoded, source);
    let content = definition.into_content();
    let rules = content
        .node_by_name("main")
        .unwrap()
        .sequence()
        .unwrap()
        .children[0]
        .rules
        .as_ref()
        .unwrap();
    assert!(
        matches!(rules.as_slice(), [domain::Rule::LoopGuard {max_iterations: 2,on_exhausted}] if on_exhausted == "done")
    );
    let fanout = content.node_by_name("fix").unwrap().fanout().unwrap();
    assert_eq!(
        fanout.children,
        vec![domain::ChildEntry::reference("worker")]
    );
    assert_eq!(
        fanout.items,
        Some(domain::ItemsSource::Literal(vec![
            domain::WorkflowValue::Object(
                [(
                    "path".into(),
                    domain::WorkflowValue::String("src/lib.rs".into())
                )]
                .into()
            )
        ]))
    );
}

#[test]
fn test_workflow定義の変換_contract付き入力とfacetを既存の形式で保存する() {
    // Given
    let source = serde_json::json!({"description":"desc","schemas":{"plan":{"type":"object"}},"nodes":{"implement":{"session":{"provider":"claude","facets":{"instruction":"inst"}},"artifact":"plan","input":[{"item":"plan"}]}}});
    // When
    let definition: super::WorkflowDefinitionYaml = serde_json::from_value(source.clone()).unwrap();
    // Then
    assert_eq!(serde_json::to_value(definition).unwrap(), source);
}

#[test]
fn test_command_env_空mapを省略し既存snapshotを空mapとして読む() {
    let snapshot = r#"{
            "description":"",
            "nodes":{"main":{"command":"true"}}
        }"#;

    let workflow = serde_json::from_str::<super::WorkflowDefinitionYaml>(snapshot)
        .unwrap()
        .into_content();
    let command = workflow.nodes[0].command_spec().unwrap();
    assert!(command.env.is_empty());

    let serialized = serde_json::to_value(super::WorkflowDefinitionYaml {
        name: workflow.name.clone(),
        description: workflow.description.clone(),
        schemas: workflow.schemas.clone(),
        nodes: workflow.nodes.clone(),
    })
    .unwrap();
    assert_eq!(serialized["nodes"]["main"]["command"], "true");
    assert!(serialized["nodes"]["main"].get("env").is_none());
}

#[test]
fn test_command_env_宣言をdefinition_snapshotで往復する() {
    let workflow = crate::adaptor::gateway::workflow::test_helpers::parse_workflow_yaml(
        r#"
description: test
nodes:
  main:
    command: printf
    env:
      DOC: document.body
    input:
      - document
"#,
    )
    .unwrap();

    let serialized = serde_json::to_string(&super::WorkflowDefinitionYaml {
        name: workflow.name.clone(),
        description: workflow.description.clone(),
        schemas: workflow.schemas.clone(),
        nodes: workflow.nodes.clone(),
    })
    .unwrap();
    let mut restored = serde_json::from_str::<super::WorkflowDefinitionYaml>(&serialized).unwrap();
    restored.name = workflow.name.clone();
    let restored = restored.into_content();

    assert_eq!(restored, workflow);
    assert_eq!(
        restored.nodes[0]
            .command_spec()
            .unwrap()
            .env
            .get(&domain::EnvironmentVariableName::new("DOC").unwrap())
            .map(domain::InputParameterRef::as_string),
        Some("document.body".to_string())
    );
}

#[test]
fn test_述語定義の保存_workflow全体の現在形式を再読込できる() {
    // Given
    let source = include_str!("fixtures/valid/predicate-routing.yml");
    for on in [
        "passed",
        "{and: [passed, details.passed]}",
        "{or: [clean, skipped]}",
        "{and: [passed, {or: [clean, skipped]}]}",
    ] {
        let workflow: domain::WorkflowDefinitionContent =
            crate::adaptor::gateway::workflow::test_helpers::parse_workflow_yaml(
                &source.replace("{and: [passed, {or: [clean, skipped]}]}", on),
            )
            .unwrap();
        // When
        let serialized = serde_json::to_string(&super::WorkflowDefinitionYaml {
            name: workflow.name.clone(),
            description: workflow.description.clone(),
            schemas: workflow.schemas.clone(),
            nodes: workflow.nodes.clone(),
        })
        .unwrap();
        let mut restored =
            serde_json::from_str::<super::WorkflowDefinitionYaml>(&serialized).unwrap();
        restored.name = workflow.name.clone();
        let restored = restored.into_content();
        // Then
        assert_eq!(restored, workflow);
    }
}

#[test]
fn test_fanout_items_多段artifact参照を直列化表記で往復する() {
    // Given
    let source = "plan.payload.targets";

    // When
    let items = serde_json::from_value::<domain::ItemsSource>(serde_json::Value::String(
        source.to_string(),
    ))
    .unwrap();
    let serialized = serde_json::to_value(&items).unwrap();

    // Then
    assert_eq!(
        items,
        domain::ItemsSource::ArtifactField {
            node: "plan".to_string(),
            field_path: domain::FieldPath::new(["payload", "targets"]),
        }
    );
    assert_eq!(serialized, serde_json::Value::String(source.to_string()));
}

#[test]
fn test_session_permission_4値はserdeで同じ値を往復する() {
    let cases = [
        ("manual", domain::SessionPermission::Manual),
        ("auto", domain::SessionPermission::Auto),
        ("bypass", domain::SessionPermission::Bypass),
        ("read-only", domain::SessionPermission::ReadOnly),
    ];

    for (serialized, expected) in cases {
        assert_eq!(
            serde_json::to_string(&expected).unwrap(),
            format!("\"{serialized}\"")
        );
        assert_eq!(
            serde_json::from_str::<domain::SessionPermission>(&format!("\"{serialized}\""))
                .unwrap(),
            expected
        );
        assert_eq!(
            serde_saphyr::from_str::<domain::SessionPermission>(serialized).unwrap(),
            expected
        );
    }
}

#[test]
fn test_session_permission_未知値とprovider固有値はserdeで拒否する() {
    for invalid in [
        "unknown",
        "acceptEdits",
        "danger-full-access",
        "workspace-write",
        "bypassPermissions",
        "plan",
    ] {
        assert!(
            serde_json::from_str::<domain::SessionPermission>(&format!("\"{invalid}\"")).is_err()
        );
        assert!(serde_saphyr::from_str::<domain::SessionPermission>(invalid).is_err());
    }
}

#[test]
fn test_述語定義の保存_単一参照と合成とネストの構造と遷移先を保持する() {
    // Given
    for on in [
        serde_json::json!("passed"),
        serde_json::json!({"and": ["passed", "details.passed"]}),
        serde_json::json!({"or": ["passed"]}),
        serde_json::json!({"and": ["passed", {"or": ["clean", "skipped"]}]}),
    ] {
        let value = serde_json::json!({"when": {"on": on, "then": "done"}, "next": "fix"});
        let rule: domain::Rule = serde_json::from_value(value.clone()).unwrap();
        // When
        let encoded = serde_json::to_value(&rule).unwrap();
        let decoded: domain::Rule =
            serde_saphyr::from_str(&serde_saphyr::to_string(&rule).unwrap()).unwrap();
        // Then
        assert_eq!(encoded, value);
        assert_eq!(decoded, rule);
    }
}

#[test]
fn test_子の配線_重複パラメータと空の供給元を拒否する() {
    // Given
    for inputs in ["{task: request, task: request}", "{task: ' '}"] {
        let source = format!("\ndescription: test\nnodes:\n  main: {{sequence: {{children: [{{check: {{inputs: {inputs}}}}}]}}}}\n  check: {{command: check}}");
        // When / Then
        assert!(
            crate::adaptor::gateway::workflow::test_helpers::parse_workflow_yaml(&source).is_err(),
            "{source}"
        );
    }
}

#[test]
fn test_子の配線_保存復元後も宣言順で指示に含める() {
    // Given
    let source = "\ndescription: test\nnodes:\n  main:\n    sequence:\n      children:\n        - parent: {inputs: {zebra: request, apple: request, middle: request}}\n  parent:\n    session: {provider: codex}\n    input: [zebra, apple, middle]\n";
    // When
    let definition: super::WorkflowDefinitionYaml = serde_saphyr::from_str(source).unwrap();
    let serialized = serde_json::to_string(&definition).unwrap();
    let restored: super::WorkflowDefinitionYaml = serde_json::from_str(&serialized).unwrap();
    // Then
    for definition in [definition.into_content(), restored.into_content()] {
        let children_inputs = &definition
            .node_by_name("main")
            .unwrap()
            .sequence()
            .unwrap()
            .children[0]
            .inputs;
        let resolved = definition
            .load(&mut crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id)
            .unwrap();
        let parent_entry = &resolved.entry_node().unwrap().sequence().unwrap().children[0];
        let bindings = crate::domain::workflow::services::reference::resolve_entry_bindings(
            Some(parent_entry),
            &crate::domain::workflow::WorkflowValue::String("requested".into()),
            &Default::default(),
            &Default::default(),
        );
        let prompt = crate::domain::workflow::services::prompt_composition::inject_input_parameters(
            "check",
            resolved.node(&parent_entry.node).unwrap(),
            &bindings,
        );
        assert!(prompt.find("## input: zebra").unwrap() < prompt.find("## input: apple").unwrap());
        assert!(prompt.find("## input: apple").unwrap() < prompt.find("## input: middle").unwrap());
        assert_eq!(
            children_inputs
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>(),
            ["zebra", "apple", "middle"]
        );
    }
}
