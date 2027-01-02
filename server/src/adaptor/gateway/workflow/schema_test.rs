use crate::domain::workflow as domain;
#[test]
fn test_定義の変換_新しい構文の配線と遷移と指示順を保存復元する() {
    // Given
    let source = r#"
description: test
nodes:
  main:
    sequence:
      children:
      - run: {next: {check: run.ok, pass: batch, fail: run}, loop_guard: {max_iterations: 2, on_exhausted: exit}}
      - batch: {next: exit, inputs: {jobs: run.stdout}}
  run:
    command: {run: echo}
  batch:
    fanout:
      children:
      - worker: {isolated: true, approval: true, each: jobs.tasks, inputs: {task: item}}
    input: [jobs]
  worker:
    session:
      provider: claude
      prompts: {system: [a, b], user: [c, a, c]}
    input: [task]
"#;
    // When
    let definition: super::WorkflowDefinitionYaml = serde_saphyr::from_str(source).unwrap();
    let encoded = serde_json::to_vec(&definition).unwrap();
    let decoded: super::WorkflowDefinitionYaml = serde_json::from_slice(&encoded).unwrap();
    // Then
    let worker = &decoded.nodes[3];
    let entry = &decoded.nodes[2].fanout().unwrap().children[0];
    assert!(entry.isolated && entry.approval);
    let prompts = &worker.session().unwrap().prompts;
    assert_eq!(prompts.system, ["a", "b"]);
    assert_eq!(prompts.user, ["c", "a", "c"]);
    assert_eq!(decoded.nodes, definition.nodes);
}

#[test]
fn test_定義の読み込み_削除したfieldと重複したfieldと不正な値は拒む() {
    // Given
    for node in ["command: true","command: {run: echo}, approval: true, approval: false","command: {run: echo}, input: [], input: []","command: {run: echo}, env: {}","session: {provider: claude, facets: {}}","session: {provider: claude, prompts: {user: text}}","sequence: {entry: x, children: [x]}","sequence: {children: [{x: {rules: []}}]}","fanout: {items: [], children: [x]}","fanout: {children: [{x: {next: exit}}]}","sequence: {children: [{x: {next: exit, loop_guard: {max_iterations: 0, on_exhausted: exit}}}]}"]{
        // When
        let source=format!("description: test\nnodes:\n  main: {{{node}}}");
        let result=serde_saphyr::from_str::<super::WorkflowDefinitionYaml>(&source);
        // Then
        assert!(result.is_err(),"{node}");
    }
}
#[test]
fn test_command_env_空mapを省略し既存snapshotを空mapとして読む() {
    let snapshot = r#"{
            "description":"",
            "nodes":{"main":{"command":{"run":"true"}}}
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
    assert_eq!(serialized["nodes"]["main"]["command"]["run"], "true");
    assert!(serialized["nodes"]["main"]["command"].get("env").is_none());
}

#[test]
fn test_command_env_宣言をdefinition_snapshotで往復する() {
    let workflow = crate::adaptor::gateway::workflow::test_helpers::parse_workflow_yaml(
        r#"
description: test
nodes:
  main:
    command: {run: printf, env: {DOC: document.body}}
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
fn test_子の配線_重複パラメータと空の供給元を拒否する() {
    // Given
    for inputs in ["{task: request, task: request}", "{task: ' '}"] {
        let source = format!("\ndescription: test\nnodes:\n  main: {{sequence: {{children: [{{check: {{inputs: {inputs}, next: exit}}}}]}}}}\n  check: {{input: [task], command: {{run: check}}}}");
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
    let source = "\ndescription: test\nnodes:\n  main:\n    sequence:\n      children:\n        - parent: {next: exit, inputs: {zebra: request, apple: request, middle: request}}\n  parent:\n    session: {provider: codex}\n    input: [zebra, apple, middle]\n";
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

mod definition {
    use super::super::WorkflowDefinitionYaml;
    use crate::adaptor::gateway::workflow::schema::schema_def_from_json;
    use crate::domain::workflow::{CommandSpec, SchemaDef};

    #[test]
    fn test_session_lifetimeの省略値と明示値をyamlで往復する() {
        use crate::domain::workflow::value_objects::SessionLifetime;
        // Given
        for (field, expected) in [
            ("", None),
            ("lifetime: transient", Some(SessionLifetime::Transient)),
            ("lifetime: scoped", Some(SessionLifetime::Scoped)),
            ("lifetime: singleton", Some(SessionLifetime::Singleton)),
        ] {
            let yaml=format!("description: example\nnodes:\n  main:\n    sequence:\n      children:\n        - step:\n            next: exit\n            {field}\n  step: {{session: {{provider: codex}}}}");
            // When
            let definition: WorkflowDefinitionYaml = serde_saphyr::from_str(&yaml).unwrap();
            let serialized = serde_saphyr::to_string(&definition).unwrap();
            // Then
            assert_eq!(
                definition.nodes[0].sequence().unwrap().children[0].lifetime,
                expected
            );
            let restored: WorkflowDefinitionYaml = serde_saphyr::from_str(&serialized).unwrap();
            assert_eq!(
                restored.nodes[0].sequence().unwrap().children[0].lifetime,
                expected
            );
        }
    }

    #[test]
    fn test_workflow_session_providerを必須とする() {
        // Given
        let with_provider = r#"

description: Provider session
nodes:
  main:
    session:
      provider: codex
"#;
        let missing_provider = r#"

description: Missing Provider
nodes:
  main:
    session:
      model: opus
"#;

        // When / Then
        assert!(serde_saphyr::from_str::<WorkflowDefinitionYaml>(with_provider).is_ok());
        assert!(serde_saphyr::from_str::<WorkflowDefinitionYaml>(missing_provider).is_err());
    }

    #[test]
    fn test_ノード定義_種類の指定がない場合と複数ある場合を拒否する() {
        // Given
        for yaml in [
            r#"

description: invalid
nodes:
  main:
    artifact: review
"#,
            r#"

description: invalid
nodes:
  main:
    command: {run: "echo hi"}
    session:
      provider: claude
"#,
        ] {
            // When
            let err = serde_saphyr::from_str::<WorkflowDefinitionYaml>(yaml)
                .map(WorkflowDefinitionYaml::into_content)
                .unwrap_err();
            // Then
            assert!(err.to_string().contains("exactly one kind block"));
        }
    }

    #[test]
    fn test_契約の定義_stringの省略記法を読み取る() {
        // Given
        let yaml = r#"

description: valid
schemas:
  request_text: string
nodes:
  main:
    session:
      provider: claude
    input:
      - item: request_text
"#;
        // When
        let workflow = serde_saphyr::from_str::<WorkflowDefinitionYaml>(yaml).unwrap();
        // Then
        assert!(matches!(
            workflow.schemas.get("request_text"),
            Some(SchemaDef::String { r#enum: None })
        ));
    }

    #[test]
    fn test_契約の変換_各形式を対応する型に読み込み同じjsonに戻す() {
        use serde_json::json;
        // Given
        for (value, expected) in [
            (json!("string"), SchemaDef::String { r#enum: None }),
            (json!({"type":"boolean"}), SchemaDef::Boolean),
            (json!({"type":"integer"}), SchemaDef::Integer),
            (json!({"type":"number"}), SchemaDef::Number),
            (
                json!({"type":"string","enum":["LGTM","NEEDS_FIX"]}),
                SchemaDef::String {
                    r#enum: Some(vec!["LGTM".into(), "NEEDS_FIX".into()]),
                },
            ),
            (
                json!({"type":"array","items":"thread"}),
                SchemaDef::Array {
                    items: "thread".into(),
                },
            ),
            (
                json!({"type":"array","items":"review-item"}),
                SchemaDef::Array {
                    items: "review-item".into(),
                },
            ),
            (
                json!({"type":"object","properties":{"verdict":{"type":"string","enum":["LGTM"]}},"required":["verdict"]}),
                SchemaDef::Object {
                    properties: [(
                        "verdict".into(),
                        SchemaDef::String {
                            r#enum: Some(vec!["LGTM".into()]),
                        },
                    )]
                    .into(),
                    required: ["verdict".into()].into(),
                },
            ),
        ] {
            // When
            let parsed = schema_def_from_json(&value).unwrap();
            let restored: SchemaDef = serde_json::from_value(value.clone()).unwrap();
            // Then
            assert_eq!(parsed, expected);
            assert_eq!(restored, expected);
            assert_eq!(serde_json::to_value(expected).unwrap(), value);
        }
    }

    #[test]
    fn test_定義の読み込み_未知の項目とキーワードを拒否する() {
        // Given
        let known = r#"

description: known values
schemas:
  review:
    type: object
    properties:
      verdict:
        type: string
        enum:
          - LGTM
          - NEEDS_FIX
    required:
      - verdict
nodes:
  main:
    sequence:
      children:
      - build:
          next:
            check: build.ok
            pass: review
            fail: review
      - review:
          next:
            match: review.verdict
            cases:
              LGTM: dispatch
              NEEDS_FIX: build
            default: dispatch
          loop_guard:
            max_iterations: 2
            on_exhausted: dispatch
      - dispatch: {next: exit}
  build:
    command: {run: cargo build}
    artifact: review
  review:
    session:
      provider: claude
      prompts:
        system: [coding]
        user: [workflow, review]
    artifact: review
  dispatch:
    fanout:
      children: [{worker: {approval: true}}]
  worker:
    session:
      provider: codex
"#;
        // When / Then
        assert!(serde_saphyr::from_str::<WorkflowDefinitionYaml>(known).is_ok());

        for (label, anchor, indent) in [
            ("root", "description: known values", ""),
            ("node", "    command: {run: cargo build}", "    "),
            ("session", "      provider: claude", "      "),
            ("session prompts", "        system: [coding]", "        "),
            (
                "fanout",
                "      children: [{worker: {approval: true}}]",
                "      ",
            ),
            ("when rule", "            pass: review", "            "),
            (
                "rule element",
                "            on_exhausted: dispatch",
                "          ",
            ),
            (
                "switch rule",
                "            default: dispatch",
                "            ",
            ),
            (
                "loop_guard rule",
                "            on_exhausted: dispatch",
                "            ",
            ),
            ("schema", "    type: object", "    "),
        ] {
            let source = known.replace(anchor, &format!("{anchor}\n{indent}future_field: ignored"));
            assert_ne!(source, known, "{label} anchor is missing");
            assert!(
                serde_saphyr::from_str::<serde_json::Value>(&source).is_ok(),
                "{label} source must stay syntactically valid YAML"
            );
            let error = serde_saphyr::from_str::<WorkflowDefinitionYaml>(&source)
                .map(WorkflowDefinitionYaml::into_content)
                .unwrap_err();
            assert!(
                error.to_string().contains("future_field"),
                "unknown field at {label} must be rejected: {error}"
            );
        }

        assert!(serde_saphyr::from_str::<CommandSpec>("run: cargo build").is_ok());
        assert!(
            serde_saphyr::from_str::<CommandSpec>("run: cargo build\nfuture_field: ignored\n")
                .is_err()
        );
    }

    #[test]
    fn test_schema_def_from_jsonは不正構文を固定する() {
        // Given
        for (value, expected) in [
            (
                serde_json::json!(true),
                "schema must be an object or scalar 'string'",
            ),
            (
                serde_json::json!("number"),
                "scalar schema supports only 'string', got 'number'",
            ),
            (
                serde_json::json!({"type": "array", "items": ""}),
                "array.items must be a non-empty Contract name",
            ),
            (
                serde_json::json!({"type": "string", "enum": "LGTM"}),
                "enum must be an array",
            ),
            (
                serde_json::json!({"type": "object", "items": "x"}),
                "object schema supports only properties and required",
            ),
            (
                serde_json::json!({"type": "object", "future_keyword": false}),
                "object schema supports only properties and required",
            ),
            (
                serde_json::json!({"type": "boolean", "enum": ["yes"]}),
                "boolean, integer, and number schemas do not support extra keywords",
            ),
            (
                serde_json::json!({"type": "unknown"}),
                "unsupported schema type 'unknown'",
            ),
        ] {
            // When / Then
            assert_eq!(
                schema_def_from_json(&value).unwrap_err().to_string(),
                expected
            );
        }
    }

    #[test]
    fn test_schema_def_from_jsonは全型の未知keywordを拒否する() {
        // Given
        for value in [
            serde_json::json!({"type": "object", "properties": {}, "future_keyword": "x"}),
            serde_json::json!({"type": "array", "items": "review", "future_keyword": "x"}),
            serde_json::json!({"type": "string", "enum": ["LGTM"], "future_keyword": "x"}),
            serde_json::json!({"type": "boolean", "future_keyword": "x"}),
            serde_json::json!({"type": "integer", "future_keyword": "x"}),
            serde_json::json!({"type": "number", "future_keyword": "x"}),
        ] {
            // When / Then
            assert!(
                schema_def_from_json(&value).is_err(),
                "unknown keyword must be rejected: {value}"
            );
        }
    }
}

mod sample_routing {
    use crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id;
    use crate::domain::workflow::services::reference::resolve_entry_bindings;
    use crate::domain::workflow::{WorkflowDefinitionContent, WorkflowValue};
    use std::collections::HashMap;
    #[test]
    fn test_正本サンプルのfanout配線_統合と整合確認と修正統合へ同じslot集合を渡す() {
        // Given
        let workflow: WorkflowDefinitionContent =
            crate::adaptor::gateway::workflow::test_helpers::parse_workflow_yaml(include_str!(
                concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../workflows/examples/full-cycle-development.yml"
                )
            ))
            .unwrap();
        let resolved = workflow.load(&mut new_definition_id).unwrap();
        let id = |name| resolved.ids_by_display_name(name)[0].clone();
        let implementations = WorkflowValue::Object(
            [
                (
                    "0".into(),
                    WorkflowValue::Object(
                        [(
                            "verify_task".into(),
                            WorkflowValue::Object(
                                [
                                    ("task_id".into(), WorkflowValue::String("one".into())),
                                    ("complete".into(), WorkflowValue::Boolean(true)),
                                ]
                                .into(),
                            ),
                        )]
                        .into(),
                    ),
                ),
                (
                    "1".into(),
                    WorkflowValue::Object(
                        [(
                            "verify_task".into(),
                            WorkflowValue::Object(
                                [
                                    ("task_id".into(), WorkflowValue::String("two".into())),
                                    ("complete".into(), WorkflowValue::Boolean(false)),
                                ]
                                .into(),
                            ),
                        )]
                        .into(),
                    ),
                ),
            ]
            .into(),
        );
        let fixes = WorkflowValue::Object(
            [
                (
                    "0".into(),
                    WorkflowValue::Object(
                        [(
                            "verify_fix".into(),
                            WorkflowValue::Object(
                                [("complete".into(), WorkflowValue::Boolean(true))].into(),
                            ),
                        )]
                        .into(),
                    ),
                ),
                (
                    "2".into(),
                    WorkflowValue::Object(
                        [(
                            "verify_fix".into(),
                            WorkflowValue::Object(
                                [("complete".into(), WorkflowValue::Boolean(false))].into(),
                            ),
                        )]
                        .into(),
                    ),
                ),
            ]
            .into(),
        );
        let artifacts = HashMap::from([
            (id("implement_all"), implementations.clone()),
            (id("fix_all"), fixes.clone()),
        ]);
        for (scope, target, expected) in [
            ("implementation", "merge_implementations", &implementations),
            ("implementation", "check_integration", &implementations),
            ("fix_round", "merge_fixes", &fixes),
        ] {
            let sequence = resolved.node(&id(scope)).unwrap().sequence().unwrap();
            let entry = sequence.child(&id(target)).unwrap();

            // When
            let bindings = resolve_entry_bindings(
                Some(entry),
                &WorkflowValue::Null,
                &HashMap::new(),
                &artifacts,
            );

            // Then
            assert_eq!(
                workflow
                    .node_by_name(target)
                    .unwrap()
                    .input_parameter("results")
                    .unwrap()
                    .contract,
                None
            );
            assert_eq!(
                bindings
                    .iter()
                    .find(|(name, _)| name == "results")
                    .map(|(_, value)| value),
                Some(expected)
            );
        }
    }
}

mod sample_execution {
    use crate::adaptor::gateway::workflow::fact_codec::workflow_value_from_json;
    use crate::adaptor::gateway::workflow::test_helpers::parse_workflow_yaml;
    use crate::domain::workflow::entities::workflow_execution::{
        mod_tests::{finish_leaf as finish_domain_leaf, next_leaf, start_fanout},
        test_helpers::*,
        *,
    };
    use serde_json::json;
    fn finish_leaf(
        tree: &mut ExecutionTree,
        leaf: &LeafStart,
        value: Option<serde_json::Value>,
        ids: &mut dyn FnMut() -> crate::domain::workflow::NodeExecutionId,
    ) -> AppliedAdvance {
        finish_domain_leaf(tree, leaf, value.map(workflow_value_from_json), ids)
    }
    fn expect_leaf(start: &NodeStart) -> &LeafStart {
        match start {
            NodeStart::Leaf(leaf) => leaf,
            _ => panic!("expected leaf"),
        }
    }
    fn launch_env(
        tree: &ExecutionTree,
        leaf: &LeafStart,
    ) -> std::collections::BTreeMap<String, String> {
        let Some(LeafLaunch::Command { definition_env, .. }) = tree.leaf_launch(leaf).unwrap()
        else {
            panic!("command")
        };
        definition_env
            .into_iter()
            .map(|(k, v)| (k.as_str().to_string(), v))
            .collect()
    }

    #[test]

    fn test_sequenceの多段参照_配線と辺とfanout展開へ統合mapの値を渡す() {
        // Given
        let source = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/adaptor/gateway/workflow/fixtures/valid/sequence-merged-references.yml"
        ));
        for (has_open_threads, status) in [(false, "READY"), (true, "HOLD"), (true, "READY")] {
            assert!(crate::domain::workflow::services::validation::validate_all(
                &crate::adaptor::gateway::workflow::test_helpers::parse_workflow_yaml(source)
                    .unwrap(),
            )
            .is_empty());

            let mut execution = execution_from_definition(parse_workflow_yaml(&source).unwrap());
            let mut new_id = id_source();
            let leaf = next_leaf(
                execution
                    .start_root(&mut new_id, &mut definition_id_source(), 1.0)
                    .unwrap()
                    .decision,
            );
            let scan = json!({"ok": true, "has_open_threads": has_open_threads, "status": status, "tasks": ["first", "second"]});

            // When
            let leaf = next_leaf(
                finish_leaf(&mut execution, &leaf, Some(scan.clone()), &mut new_id).decision,
            );

            // Then
            if !has_open_threads {
                assert_eq!(leaf.node_name(), "finished");
                continue;
            }
            assert_eq!(leaf.node_name(), "consume");
            let expected = vec![
                (
                    "all".to_string(),
                    workflow_value_from_json(json!({"check_full_review_threads": scan.clone()})),
                ),
                ("scan".to_string(), workflow_value_from_json(scan.clone())),
                ("flag".to_string(), workflow_value_from_json(json!(true))),
            ];
            assert_eq!(
                launch_env(&execution, &leaf),
                expected
                    .into_iter()
                    .map(|(k, v)| (k.to_uppercase(), v.to_reference_text()))
                    .collect()
            );
            let leaf = next_leaf(finish_leaf(&mut execution, &leaf, None, &mut new_id).decision);
            assert_eq!(leaf.node_name(), "classify");
            let completed = finish_leaf(&mut execution, &leaf, Some(scan), &mut new_id);
            if status == "HOLD" {
                assert_eq!(next_leaf(completed.decision).node_name(), "finished");
                continue;
            }
            let ExecutionAdvanceDecision::StartNodes(leaves) = completed.decision else {
                panic!("fanout must expand");
            };
            assert_eq!(leaves.len(), 2);
            for (index, (leaf, item)) in leaves.iter().zip(["first", "second"]).enumerate() {
                assert_eq!(leaf.node_name(), format!("worker#{index}"));
                assert_eq!(launch_env(&execution, expect_leaf(leaf))["TASK"], item);
            }
        }
    }

    #[test]

    fn test_fanoutの多段参照_名前と添字とsequence経由で入力束縛とitems展開へ値を渡す() {
        // Given
        let source = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/adaptor/gateway/workflow/fixtures/valid/fanout-map-references.yml"
        ));
        assert!(crate::domain::workflow::services::validation::validate_all(
            &crate::adaptor::gateway::workflow::test_helpers::parse_workflow_yaml(source).unwrap(),
        )
        .is_empty());

        let mut execution = execution_from_definition(parse_workflow_yaml(&source).unwrap());
        let mut new_id = id_source();
        let leaf = next_leaf(
            execution
                .start_root(&mut new_id, &mut definition_id_source(), 1.0)
                .unwrap()
                .decision,
        );
        let named = json!({"passed": true, "tasks": ["first", "second"]});
        let indexed = json!({"passed": false, "tasks": []});
        let nested = json!({"passed": true, "tasks": ["third", "fourth"]});

        // When
        let completed = finish_leaf(&mut execution, &leaf, Some(named.clone()), &mut new_id);
        let ExecutionAdvanceDecision::StartNodes(leaves) = completed.decision else {
            panic!("expected items expansion");
        };

        // Then
        assert_eq!(leaves.len(), 2);
        for (leaf, item) in leaves.iter().zip(["first", "second"]) {
            assert_eq!(launch_env(&execution, expect_leaf(leaf))["TASK"], item);
        }
        finish_leaf(
            &mut execution,
            expect_leaf(&leaves[0]),
            Some(indexed.clone()),
            &mut new_id,
        );
        let leaf = next_leaf(
            finish_leaf(
                &mut execution,
                expect_leaf(&leaves[1]),
                Some(indexed),
                &mut new_id,
            )
            .decision,
        );
        assert_eq!(leaf.node_name(), "nested_a");
        let leaf =
            next_leaf(finish_leaf(&mut execution, &leaf, Some(nested), &mut new_id).decision);
        assert_eq!(leaf.node_name(), "consume");
        let expected = vec![
            (
                "all".to_string(),
                workflow_value_from_json(json!({"a": named.clone()})),
            ),
            ("slot".to_string(), workflow_value_from_json(named)),
            ("named".to_string(), workflow_value_from_json(json!(true))),
            (
                "indexed".to_string(),
                workflow_value_from_json(json!(false)),
            ),
            ("nested".to_string(), workflow_value_from_json(json!(true))),
        ];
        assert_eq!(
            launch_env(&execution, &leaf),
            expected
                .into_iter()
                .map(|(k, v)| (k.to_uppercase(), v.to_reference_text()))
                .collect()
        );
        let completed = finish_leaf(&mut execution, &leaf, None, &mut new_id);
        let ExecutionAdvanceDecision::StartNodes(leaves) = completed.decision else {
            panic!("expected nested items expansion");
        };
        assert_eq!(leaves.len(), 2);
        for (index, (leaf, item)) in leaves.iter().zip(["third", "fourth"]).enumerate() {
            assert_eq!(leaf.node_name(), format!("worker#{index}"));
            assert_eq!(launch_env(&execution, expect_leaf(leaf))["TASK"], item);
        }
    }

    #[test]

    fn test_fanoutの辺_確定したmapのwhenとswitchとsequence経由で次のleafを起動する() {
        // Given
        for (passed, verdict, nested_passed, target) in [
            (false, "READY", true, "finished"),
            (true, "HOLD", true, "finished"),
            (true, "READY", false, "finished"),
            (true, "READY", true, "ready"),
        ] {
            let source = include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/src/adaptor/gateway/workflow/fixtures/valid/fanout-map-routing.yml"
            ));
            assert!(crate::domain::workflow::services::validation::validate_all(
                &crate::adaptor::gateway::workflow::test_helpers::parse_workflow_yaml(source)
                    .unwrap(),
            )
            .is_empty());
            let mut execution = execution_from_definition(parse_workflow_yaml(source).unwrap());
            let mut new_id = id_source();
            let mut leaf = next_leaf(
                execution
                    .start_root(&mut new_id, &mut definition_id_source(), 1.0)
                    .unwrap()
                    .decision,
            );

            // When
            assert_eq!(leaf.node_name(), "a");
            leaf = next_leaf(
                finish_leaf(
                    &mut execution,
                    &leaf,
                    Some(json!({"passed": passed, "verdict": verdict,"tasks":["one"]})),
                    &mut new_id,
                )
                .decision,
            );
            if passed {
                assert_eq!(leaf.node_name(), "indexed_worker#0");
                leaf = next_leaf(
                    finish_leaf(
                        &mut execution,
                        &leaf,
                        Some(json!({"passed": true, "verdict": "READY"})),
                        &mut new_id,
                    )
                    .decision,
                );
                assert_eq!(leaf.node_name(), "classify");
                leaf = next_leaf(
                    finish_leaf(
                        &mut execution,
                        &leaf,
                        Some(json!({"passed": true, "verdict": verdict})),
                        &mut new_id,
                    )
                    .decision,
                );
                if verdict == "READY" {
                    assert_eq!(leaf.node_name(), "nested_a");
                    leaf = next_leaf(
                        finish_leaf(
                            &mut execution,
                            &leaf,
                            Some(json!({"passed": nested_passed, "verdict": verdict})),
                            &mut new_id,
                        )
                        .decision,
                    );
                }
            }

            // Then
            assert_eq!(leaf.node_name(), target);
        }
    }

    #[test]

    fn test_fanout集約node_commandとsessionが同じslot集合のmapを型なしinputで受ける() {
        // Given
        for source in [
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/src/adaptor/gateway/workflow/fixtures/valid/fanout-command-reducer.yml"
            )),
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/src/adaptor/gateway/workflow/fixtures/valid/fanout-session-reducer.yml"
            )),
        ] {
            for all_lgtm in [true, false] {
                assert!(crate::domain::workflow::services::validation::validate_all(
                    &crate::adaptor::gateway::workflow::test_helpers::parse_workflow_yaml(source)
                        .unwrap(),
                )
                .is_empty());
                let mut execution = execution_from_definition(parse_workflow_yaml(source).unwrap());
                execution.id = "00000000-0000-4000-8000-000000000001".into();
                let mut new_id = id_source();
                let leaves = start_fanout(&mut execution, &mut new_id);
                let review_a = json!({"lgtm": true});
                let review_b = json!({"lgtm": all_lgtm});

                // When
                finish_leaf(
                    &mut execution,
                    &leaves[0],
                    Some(review_a.clone()),
                    &mut new_id,
                );
                let judge = next_leaf(
                    finish_leaf(
                        &mut execution,
                        &leaves[1],
                        Some(review_b.clone()),
                        &mut new_id,
                    )
                    .decision,
                );

                // Then
                assert_eq!(judge.node_name(), "judge");
                let reviews =
                    workflow_value_from_json(json!({"review-a": review_a, "review-b": review_b}));
                let judgment = match execution.leaf_launch(&judge).unwrap().unwrap() {
                    LeafLaunch::Command {
                        command,
                        definition_env,
                        ..
                    } => {
                        assert_eq!(
                            command,
                            r#"echo "$REVIEWS" | jq '{all_lgtm: all(.[]; .lgtm)}'"#
                        );
                        assert_eq!(
                            definition_env.values().next().unwrap(),
                            &reviews.to_reference_text()
                        );
                        json!({"ok": true, "all_lgtm": all_lgtm})
                    }
                    LeafLaunch::Session(candidate) => {
                        let launch = instruction_for(&execution)
                            .session_leaf_launch(&candidate)
                            .unwrap();
                        assert!(launch.initial_instruction().contains(&format!(
                            "## input: reviews\n```json\n{}\n```",
                            reviews.to_pretty_json_text()
                        )));
                        json!({"verdict": if all_lgtm {"READY"} else {"NEEDS_FIX"}})
                    }
                    _ => panic!("judge launch"),
                };
                let target = next_leaf(
                    finish_leaf(&mut execution, &judge, Some(judgment), &mut new_id).decision,
                );
                assert_eq!(target.node_name(), if all_lgtm { "ready" } else { "fix" });
            }
        }
    }
}

mod sample_worktree {
    use crate::adaptor::gateway::workflow::{
        fact_codec::workflow_value_from_json, test_helpers::parse_workflow_yaml,
    };
    use crate::domain::workflow::entities::workflow_execution::{
        test_helpers::new_definition_id,
        worktree::worktree_tests::{complete, ids, leaves},
        *,
    };
    use crate::domain::workflow::services::test_helpers::execution_id as test_execution_id;
    use crate::domain::workflow::{ExecutionParentRef, NodeKindName};
    use serde_json::json;
    #[test]
    fn test_隔離実行_正本のfix_allはfix_and_verifyをslotごとに隔離し修正と検証が継承する() {
        // Given
        let workflow = parse_workflow_yaml(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../workflows/examples/full-cycle-development.yml"
        )))
        .unwrap();
        let mut execution = ExecutionTree::restore_runtime(ExecutionTreeRestore {
            worktree_path: "/repo".into(),
            repository_root: Some("/repo".into()),
            ..ExecutionTreeRestore::started(
                "canonical-fix-execution".into(),
                workflow.load(&mut new_definition_id).unwrap(),
            )
        });
        assert!(execution
            .workflow
            .as_ref()
            .unwrap()
            .nodes()
            .iter()
            .filter_map(|node| node.fanout())
            .flat_map(|fan| &fan.children)
            .any(|c| c.name == "fix_and_verify" && c.options.isolated));
        for (id, name, kind, parent, timestamp) in [
            ("main", "main", NodeKindName::Sequence, None, 1.0),
            (
                "review",
                "review",
                NodeKindName::Sequence,
                Some("main"),
                1.5,
            ),
            (
                "fix-round",
                "fix_round",
                NodeKindName::Sequence,
                Some("review"),
                2.0,
            ),
            (
                "plan",
                "create_fix_plan",
                NodeKindName::Session,
                Some("fix-round"),
                3.0,
            ),
        ] {
            let definition_id = execution
                .workflow
                .as_ref()
                .unwrap()
                .ids_by_display_name(name)[0]
                .clone();
            let parent = parent.map(test_execution_id);
            execution
                .replay_started_fact(
                    &crate::domain::workflow::NodeFactMeta {
                        tree_id: "canonical-fix-execution".into(),
                        node_execution_id: test_execution_id(id),
                        node_name: name.into(),
                        kind,
                        attempt: 1,
                        parent_id: parent.clone(),
                    },
                    &crate::domain::workflow::StartedFact {
                        definition_id,
                        parent: parent.map(ExecutionParentRef::sequence_child),
                        inheritance: Default::default(),
                        root: None,
                    },
                    timestamp,
                )
                .unwrap();
        }
        let plan = execution
            .leaf_start_for(&test_execution_id("plan"))
            .unwrap();
        let tasks = (1..=2)
            .map(|index| {
                json!({
                    "task_id": format!("task-{index}"),
                    "thread_id": format!("thread-{index}"),
                    "target_files": [],
                    "implementation_steps": [],
                    "acceptance_criteria": [],
                    "non_goals": [],
                    "source_policy": "policy"
                })
            })
            .collect::<Vec<_>>();
        let mut ids = ids();

        // When
        let slots = leaves(complete(
            &mut execution,
            &NodeStart::Leaf(plan),
            Some(workflow_value_from_json(
                json!({"tasks": tasks, "summary": "two fixes"}),
            )),
            &mut ids,
        ));

        // Then
        assert_eq!(slots.len(), 2);
        let worktrees = slots
            .iter()
            .enumerate()
            .map(|(index, slot)| {
                assert_eq!(slot.node_name(), format!("fix_and_verify#{index}"));
                let node = execution.node_execution(slot.node_execution_id()).unwrap();
                let parent = node.parent.as_ref().unwrap();
                assert_eq!(
                    execution
                        .node_execution(&parent.parent_id)
                        .unwrap()
                        .node_name,
                    "fix_all"
                );
                assert!(parent.fanout_slot().is_some());
                assert_eq!(execution.parent_worktree_path(&node.id), Some("/repo"));
                node.inheritance.own_worktree().cloned().unwrap()
            })
            .collect::<Vec<_>>();
        assert_ne!(worktrees[0].path, worktrees[1].path);
        assert_ne!(worktrees[0].branch, worktrees[1].branch);
        for (index, (slot, worktree)) in slots.iter().zip(worktrees).enumerate() {
            let fixes = leaves(
                execution
                    .start_prepared_composite(
                        slot.node_execution_id(),
                        &mut ids,
                        &mut new_definition_id,
                        4.0,
                    )
                    .unwrap(),
            );
            assert_eq!(fixes.len(), 1);
            assert_eq!(fixes[0].node_name(), format!("fix_task#{index}"));
            assert_eq!(
                execution.execution_worktree_path(fixes[0].node_execution_id()),
                Some(worktree.path.as_str())
            );
            let verifies = leaves(complete(&mut execution, &fixes[0], None, &mut ids));
            assert_eq!(verifies.len(), 1);
            assert_eq!(verifies[0].node_name(), format!("verify_fix#{index}"));
            assert_eq!(
                execution.execution_worktree_path(verifies[0].node_execution_id()),
                Some(worktree.path.as_str())
            );
        }
    }
}

#[test]
fn test_定義診断_各ブロックの項目名と必須の区別が復号時と一致する() {
    use serde::de::{DeserializeOwned, Visitor};
    use serde_json::{json, Value};

    struct Fields<'a>(&'a mut &'static [&'static str]);

    impl<'de> serde::Deserializer<'de> for Fields<'_> {
        type Error = serde::de::value::Error;

        fn deserialize_struct<V: Visitor<'de>>(
            self,
            _: &'static str,
            fields: &'static [&'static str],
            visitor: V,
        ) -> Result<V::Value, Self::Error> {
            *self.0 = fields;
            self.deserialize_any(visitor)
        }

        fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Self::Error> {
            Err(serde::de::Error::custom("field names only"))
        }

        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
            bytes byte_buf option unit unit_struct newtype_struct seq tuple
            tuple_struct map enum identifier ignored_any
        }
    }

    fn check<T: DeserializeOwned>(kind: &str, example: Value) {
        // Given
        let expected = example
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>();
        let mut names = &[][..];

        // When
        let capture = T::deserialize(Fields(&mut names));
        let complete = T::deserialize(&example);
        let mut actual = names.to_vec();
        actual.sort_unstable();

        // Then
        assert!(capture.is_err());
        assert!(complete.is_ok(), "{kind}");
        assert_eq!(expected, actual, "{kind}");

        for name in names {
            // Given
            let mut partial = example.clone();
            partial.as_object_mut().unwrap().remove(*name).unwrap();
            let required = match kind {
                "session" => *name == "provider",
                "prompts" => false,
                "command" => *name == "run",
                _ => true,
            };

            // When
            let result = T::deserialize(&partial);

            // Then
            assert_eq!(result.is_err(), required, "{kind}.{name}");
        }
    }

    check::<super::SessionSpec>(
        "session",
        json!({"provider":"codex","model":"a","permission":"manual","prompts":{}}),
    );
    check::<super::SessionPrompts>("prompts", json!({"system":[],"user":[]}));
    check::<super::CommandSpec>("command", json!({"run":"echo","env":{}}));
    check::<super::Guard>(
        "loop_guard",
        json!({"max_iterations":1,"on_exhausted":"exit"}),
    );
    check::<super::Check>(
        "check",
        json!({"check":"step.ok","pass":"exit","fail":"exit"}),
    );
    check::<super::Match>(
        "match",
        json!({"match":"step.status","cases":{"ok":"exit"},"default":"exit"}),
    );
}
