pub(crate) mod tests {
    use super::super::*;
    use crate::adaptor::gateway::workflow::schema::schema_def_from_json;
    use crate::domain::workflow::{
        CommandSpec, FacetRefs, ItemsSource, NodeCompletion, NodeDefinition, NodeKind,
        NodeKindName, Rule, SchemaDef, SessionSpec,
    };

    #[test]
    fn test_session_lifetimeの省略値と明示値をyamlで往復する() {
        use crate::domain::workflow::value_objects::SessionLifetime;
        // Given
        for (field, expected) in [
            ("", SessionLifetime::Transient),
            ("lifetime: singleton", SessionLifetime::Singleton),
            ("lifetime: transient", SessionLifetime::Transient),
        ] {
            let yaml = format!("name: example\ndescription: example\nnodes:\n  main:\n    session:\n      provider: codex\n      {field}\n");
            // When
            let definition: WorkflowDefinitionYaml = serde_saphyr::from_str(&yaml).unwrap();
            let serialized = serde_saphyr::to_string(&definition).unwrap();
            // Then
            assert_eq!(definition.nodes[0].session().unwrap().lifetime, expected);
            let restored: WorkflowDefinitionYaml = serde_saphyr::from_str(&serialized).unwrap();
            assert_eq!(restored.nodes[0].session().unwrap().lifetime, expected);
        }
    }

    #[test]
    fn test_workflow_session_providerを必須とする() {
        let with_provider = r#"
name: provider-session
description: Provider session
nodes:
  main:
    session:
      provider: codex
"#;
        let missing_provider = r#"
name: missing-provider
description: Missing Provider
nodes:
  main:
    session:
      model: opus
"#;

        assert!(serde_saphyr::from_str::<WorkflowDefinitionYaml>(with_provider).is_ok());
        assert!(serde_saphyr::from_str::<WorkflowDefinitionYaml>(missing_provider).is_err());
    }

    #[test]
    fn parse_session_node() {
        let yaml = r#"
name: session-only
description: 単一セッション
nodes:
  main:
    session:
      provider: claude
      facets:
        instruction: implement
        policy: coding
"#;
        let wf: WorkflowDefinitionYaml = serde_saphyr::from_str(yaml).unwrap();
        let node = &wf.nodes[0];
        assert_eq!(node.kind_name(), NodeKindName::Session);
        let session = node.session().unwrap();
        assert_eq!(session.facets.instruction.as_deref(), Some("implement"));
        assert_eq!(session.facets.policy.as_deref(), Some("coding"));
        assert_eq!(node.completion, NodeCompletion::default());
    }

    #[test]
    fn session_knowledge_accepts_scalar_and_sequence_and_preserves_order() {
        let yaml = r#"
name: knowledge-shapes
description: knowledge scalar and sequence
nodes:
  main:
    session:
      provider: claude
      facets:
        knowledge: releash-thread-cli
  many:
    session:
      provider: claude
      facets:
        knowledge:
          - releash-thread-cli
          - requirements-design
"#;

        let workflow = serde_saphyr::from_str::<WorkflowDefinitionYaml>(yaml).unwrap();

        assert_eq!(
            workflow.nodes[0].session().unwrap().facets.knowledge,
            vec!["releash-thread-cli"]
        );
        assert_eq!(
            workflow.nodes[1].session().unwrap().facets.knowledge,
            vec!["releash-thread-cli", "requirements-design"]
        );
    }

    #[test]
    fn session_knowledge_serializes_one_as_scalar_and_many_as_sequence() {
        let workflow = WorkflowDefinitionYaml {
            name: "knowledge-shapes".to_string(),
            description: String::new(),
            nodes: vec![
                NodeDefinition {
                    name: "main".to_string(),
                    kind: NodeKind::Session(SessionSpec {
                        facets: FacetRefs {
                            knowledge: vec!["releash-thread-cli".to_string()],
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                NodeDefinition {
                    name: "many".to_string(),
                    kind: NodeKind::Session(SessionSpec {
                        facets: FacetRefs {
                            knowledge: vec![
                                "releash-thread-cli".to_string(),
                                "requirements-design".to_string(),
                            ],
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            ],
            schemas: Default::default(),
        };

        let serialized = serde_saphyr::to_string(&workflow).unwrap();
        let value = serde_saphyr::from_str::<Value>(&serialized).unwrap();

        assert_eq!(
            value["nodes"]["main"]["session"]["facets"]["knowledge"],
            Value::String("releash-thread-cli".to_string())
        );
        assert_eq!(
            value["nodes"]["many"]["session"]["facets"]["knowledge"],
            serde_json::json!(["releash-thread-cli", "requirements-design"])
        );
    }

    #[test]
    fn session_knowledge_rejects_non_string_sequence_elements() {
        let yaml = r#"
name: invalid-knowledge
description: invalid knowledge element
nodes:
  main:
    session:
      provider: claude
      facets:
        knowledge:
          - releash-thread-cli
          - 42
"#;

        assert!(serde_saphyr::from_str::<WorkflowDefinitionYaml>(yaml).is_err());
    }

    #[test]
    fn test_schema契約_completion承認のsession_nodeをパースする() {
        let yaml = r#"
name: approval-only
description: 承認セッション
nodes:
  main:
    session:
      provider: claude
      facets:
        instruction: approve
        policy: planning
    completion:
      require: approval
"#;
        let wf: WorkflowDefinitionYaml = serde_saphyr::from_str(yaml).unwrap();
        let node = &wf.nodes[0];
        assert!(node.completion.requires_approval());
        assert_eq!(
            node.session().unwrap().facets.instruction.as_deref(),
            Some("approve")
        );
    }

    #[test]
    fn parse_command_node() {
        let yaml = r#"
name: command-only
description: command node
nodes:
  main:
    command: "cargo build"
"#;
        let wf: WorkflowDefinitionYaml = serde_saphyr::from_str(yaml).unwrap();
        let node = &wf.nodes[0];
        assert_eq!(node.kind_name(), NodeKindName::Command);
        match &node.kind {
            NodeKind::Command(spec) => assert_eq!(spec.command, "cargo build"),
            other => panic!("expected command node, got {other:?}"),
        }
    }

    #[test]
    fn 純直列_無名commandエントリは合成内部名でカタログへ正規化され隣接辺で進む() {
        let yaml = r#"
name: pure-serial
description: unnamed command entries
nodes:
  main:
    sequence:
      children:
      - command: "cargo test --workspace"
      - command: "cargo clippy -- -D warnings"
"#;
        let wf: WorkflowDefinitionYaml = serde_saphyr::from_str(yaml).unwrap();

        let names: Vec<&str> = wf.nodes.iter().map(|node| node.name.as_str()).collect();
        assert_eq!(names, vec!["main", "main#0", "main#1"]);
        assert_eq!(
            wf.nodes[0].sequence().unwrap().children,
            vec![
                crate::domain::workflow::ChildEntry::reference("main#0"),
                crate::domain::workflow::ChildEntry::reference("main#1"),
            ]
        );
        assert_eq!(wf.nodes[1].command(), Some("cargo test --workspace"));
        let wf = wf.into_content();
        assert!(crate::domain::workflow::validation::validate(&wf).is_ok());

        // 隣接辺: 先頭 → 次 → 終端。
        assert_eq!(
            wf.initial_execution_node().map(|node| node.name.as_str()),
            Some("main#0")
        );
        let resolved = wf.load(&mut crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id).unwrap();
        let id = |name: &str| resolved.ids_by_display_name(name)[0].clone();
        let sequence = resolved.entry_node().unwrap().sequence().unwrap();
        let route = |name: &str| {
            crate::domain::workflow::services::routing::route_in_scope(
                &resolved,
                sequence,
                &id(name),
                None,
                &Default::default(),
            )
            .unwrap()
        };
        use crate::domain::workflow::services::routing::RouteDecision;
        assert_eq!(route("main#0"), RouteDecision::TransitionTo(id("main#1")));
        assert_eq!(route("main#1"), RouteDecision::Completed);
    }

    #[test]
    fn 無名エントリ入り定義は正規形serializeを経てroundtripする() {
        let yaml = r#"
name: unnamed-roundtrip
description: unnamed entries survive the event wire shape
nodes:
  main:
    sequence:
      children:
      - command: "cargo test --workspace"
      - command: "cargo clippy -- -D warnings"
"#;
        let wf: WorkflowDefinitionYaml = serde_saphyr::from_str(yaml).unwrap();

        // ExecutionStarted と同じ経路: 正規形を serialize → deserialize で同値。
        let json = serde_json::to_value(&wf).unwrap();
        let restored: WorkflowDefinitionYaml = serde_json::from_value(json).unwrap();
        assert_eq!(
            restored.into_content(),
            serde_saphyr::from_str::<WorkflowDefinitionYaml>(yaml)
                .unwrap()
                .into_content()
        );

        let yaml_normal_form = serde_saphyr::to_string(&wf).unwrap();
        let reparsed: WorkflowDefinitionYaml = serde_saphyr::from_str(&yaml_normal_form).unwrap();
        assert_eq!(reparsed.into_content(), wf.into_content());
    }

    #[test]
    fn インライン宣言はカタログ参照へ正規化され直書きと同じ正規形になる() {
        let inline = r#"
name: inline-sugar
description: inline declaration
nodes:
  main:
    sequence:
      children:
      - quick_check:
          command: "cargo check"
"#;
        let expanded = r#"
name: inline-sugar
description: inline declaration
nodes:
  main:
    sequence:
      children:
      - quick_check
  quick_check:
    command: "cargo check"
"#;
        let inline_wf: WorkflowDefinitionYaml = serde_saphyr::from_str(inline).unwrap();
        let expanded_wf: WorkflowDefinitionYaml = serde_saphyr::from_str(expanded).unwrap();

        assert_eq!(inline_wf.nodes, expanded_wf.nodes);
        assert_eq!(
            serde_saphyr::to_string(&inline_wf).unwrap(),
            serde_saphyr::to_string(&expanded_wf).unwrap()
        );
    }

    #[test]
    fn インライン宣言の名前がカタログと衝突したら拒否される() {
        let yaml = r#"
name: inline-collision
description: duplicate inline name
nodes:
  main:
    sequence:
      children:
      - quick_check:
          command: "cargo check"
  quick_check:
    command: "cargo build"
"#;
        let error = serde_saphyr::from_str::<WorkflowDefinitionYaml>(yaml)
            .map(WorkflowDefinitionYaml::into_content)
            .unwrap_err();
        assert!(error.to_string().contains("is duplicated"), "{error}");
    }

    #[test]
    fn 再帰カウント_インライン宣言もノード数上限ガードに数える() {
        use crate::domain::workflow::validation;
        use crate::domain::workflow::value_objects::MAX_NODES_PER_WORKFLOW;

        // カタログ直書きは main の1つだけで、残りは全てインライン宣言。
        // 正規化がカタログへ登録するため、総数 = 1 + インライン数で上限を超える。
        let mut yaml = String::from(
            "name: inline-bomb\ndescription: inline nodes exceed the guard\nnodes:\n  main:\n    sequence:\n      children:\n",
        );
        for index in 0..MAX_NODES_PER_WORKFLOW {
            yaml.push_str(&format!(
                "      - inline_{index}:\n          command: \"echo {index}\"\n"
            ));
        }

        let wf: WorkflowDefinitionYaml = serde_saphyr::from_str(&yaml).unwrap();
        assert_eq!(wf.nodes.len(), MAX_NODES_PER_WORKFLOW + 1);
        assert!(validation::validate_all(&wf.into_content())
            .iter()
            .any(|error| matches!(error, validation::ValidationError::TooManyNodes { .. })));
    }

    #[test]
    fn parse_fanout_node_with_artifact_items() {
        let yaml = r#"
name: fanout
description: fanout test
nodes:
  main:
    fanout:
      children:
      - arch-review
      - security-review
      items: plan.targets
"#;
        let wf: WorkflowDefinitionYaml = serde_saphyr::from_str(yaml).unwrap();
        let fanout = wf.nodes[0].fanout().unwrap();
        assert_eq!(
            fanout.children,
            vec![
                crate::domain::workflow::ChildEntry::reference("arch-review"),
                crate::domain::workflow::ChildEntry::reference("security-review"),
            ]
        );
        assert_eq!(
            fanout.items,
            Some(ItemsSource::ArtifactField {
                node: "plan".to_string(),
                field_path: crate::domain::workflow::FieldPath::new(["targets"]),
            })
        );
        let serialized = serde_saphyr::to_string(&wf).unwrap();
        let serialized_value: Value = serde_saphyr::from_str(&serialized).unwrap();
        assert_eq!(
            serialized_value["nodes"]["main"]["fanout"]["children"],
            serde_json::json!(["arch-review", "security-review"])
        );
        assert_eq!(
            serialized_value["nodes"]["main"]["fanout"]["items"],
            Value::String("plan.targets".to_string())
        );
    }

    #[test]
    fn parse_fanout_children_and_literal_items() {
        let yaml = r#"
name: fanout
description: fanout test
nodes:
  main:
    fanout:
      children:
      - reviewer
      items:
      - api
      - cli
"#;

        let wf: WorkflowDefinitionYaml = serde_saphyr::from_str(yaml).unwrap();
        let fanout = wf.nodes[0].fanout().unwrap();

        assert_eq!(
            fanout.children,
            vec![crate::domain::workflow::ChildEntry::reference("reviewer")]
        );
        assert_eq!(
            fanout.items,
            Some(ItemsSource::Literal(vec![
                crate::domain::workflow::WorkflowValue::String("api".to_string()),
                crate::domain::workflow::WorkflowValue::String("cli".to_string()),
            ]))
        );
        let serialized = serde_saphyr::to_string(&wf).unwrap();
        let serialized_value: Value = serde_saphyr::from_str(&serialized).unwrap();
        assert_eq!(
            serialized_value["nodes"]["main"]["fanout"]["children"],
            serde_json::json!(["reviewer"])
        );
    }

    #[test]
    fn rejects_fanout_items_outside_literal_array_or_node_field_reference() {
        for items in ["source", "source.", "source..nested", "request"] {
            let yaml = format!(
                r#"
name: invalid-items
description: invalid
nodes:
  main:
    fanout:
      children:
      - reviewer
      items: {items}
"#
            );

            let error = serde_saphyr::from_str::<WorkflowDefinitionYaml>(&yaml)
                .map(WorkflowDefinitionYaml::into_content)
                .unwrap_err();
            assert!(
                error.to_string().contains("fanout.items"),
                "{items}: {error}"
            );
        }
    }

    #[test]
    fn parse_rules_tagged_enum_shapes() {
        let yaml = r#"
name: rules
description: rules test
nodes:
  main:
    sequence:
      children:
      - check:
          rules:
          - when:
              on: ok
              then: done
            next: fix
          - loop_guard:
              max_iterations: 3
              on_exhausted: give_up
      - triage:
          rules:
          - switch:
              on: verdict
              cases:
                LGTM: done
                NEEDS_FIX: fix
            next: give_up
          - next: done
  check:
    session:
      provider: claude
  triage:
    session:
      provider: claude
"#;
        let wf = serde_saphyr::from_str::<WorkflowDefinitionYaml>(yaml).unwrap();

        let sequence = wf.nodes[0].sequence().unwrap();
        let check_rules = sequence.children[0].rules.as_deref().unwrap();
        let triage_rules = sequence.children[1].rules.as_deref().unwrap();
        assert!(matches!(
            &check_rules[0],
            Rule::When { on, then, next }
                if *on == crate::domain::workflow::Predicate::Ref("ok".to_string()) && then == "done" && next == "fix"
        ));
        assert!(matches!(
            &check_rules[1],
            Rule::LoopGuard {
                max_iterations: 3,
                on_exhausted,
            } if on_exhausted == "give_up"
        ));
        assert!(matches!(
            &triage_rules[0],
            Rule::Switch { on, cases, next }
                if on == "verdict"
                    && cases.get("LGTM").map(String::as_str) == Some("done")
                    && cases.get("NEEDS_FIX").map(String::as_str) == Some("fix")
                    && next.as_deref() == Some("give_up")
        ));
        assert!(matches!(
            &triage_rules[1],
            Rule::Next(next) if next == "done"
        ));
    }

    #[test]
    fn rejects_rule_with_multiple_discriminators() {
        let yaml = r#"
name: invalid-rule
description: invalid
nodes:
  main:
    sequence:
      children:
      - work:
          rules:
          - when:
              on: ok
              then: done
            switch:
              on: verdict
              cases:
                LGTM: done
            next: fix
  work:
    session:
      provider: claude
"#;
        let err = serde_saphyr::from_str::<WorkflowDefinitionYaml>(yaml)
            .map(WorkflowDefinitionYaml::into_content)
            .unwrap_err();
        assert!(err
            .to_string()
            .contains("discriminator keys when, switch, and loop_guard are mutually exclusive"));
    }

    #[test]
    fn rejects_when_without_sibling_next() {
        let yaml = r#"
name: invalid-when
description: invalid
nodes:
  main:
    sequence:
      children:
      - work:
          rules:
          - when:
              on: ok
              then: done
  work:
    session:
      provider: claude
"#;
        let err = serde_saphyr::from_str::<WorkflowDefinitionYaml>(yaml)
            .map(WorkflowDefinitionYaml::into_content)
            .unwrap_err();
        assert!(err.to_string().contains("when rule requires sibling next"));
    }

    #[test]
    fn rejects_missing_kind_block() {
        let yaml = r#"
name: invalid
description: invalid
nodes:
  main:
    artifact: review
"#;
        let err = serde_saphyr::from_str::<WorkflowDefinitionYaml>(yaml)
            .map(WorkflowDefinitionYaml::into_content)
            .unwrap_err();
        assert!(err.to_string().contains("exactly one kind block"));
    }

    #[test]
    fn rejects_multiple_kind_blocks() {
        let yaml = r#"
name: invalid
description: invalid
nodes:
  main:
    command: "echo hi"
    session:
      provider: claude
"#;
        let err = serde_saphyr::from_str::<WorkflowDefinitionYaml>(yaml)
            .map(WorkflowDefinitionYaml::into_content)
            .unwrap_err();
        assert!(err.to_string().contains("exactly one kind block"));
    }

    #[test]
    fn schemas_accept_scalar_string_contract() {
        let yaml = r#"
name: scalar-schema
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
        let workflow = serde_saphyr::from_str::<WorkflowDefinitionYaml>(yaml).unwrap();
        assert!(matches!(
            workflow.schemas.get("request_text"),
            Some(SchemaDef::String { r#enum: None })
        ));
    }

    #[test]
    fn test_schemaの読み書き_対応する各形式を往復する() {
        for value in [
            serde_json::json!("string"),
            serde_json::json!({"type": "string", "enum": ["LGTM", "NEEDS_FIX"]}),
            serde_json::json!({"type": "array", "items": "review-item"}),
            serde_json::json!({"type": "boolean"}),
            serde_json::json!({"type": "integer"}),
            serde_json::json!({"type": "number"}),
            serde_json::json!({
                "type": "object",
                "properties": {"verdict": {"type": "string", "enum": ["LGTM"]}},
                "required": ["verdict"]
            }),
        ] {
            let gateway_schema: SchemaDef = serde_json::from_value(value.clone()).unwrap();
            assert_eq!(serde_json::to_value(gateway_schema).unwrap(), value);
        }
    }

    #[test]
    fn deserializeは未知fieldとkeywordを拒否する() {
        let known = r#"
name: strict-grammar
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
          rules:
          - when:
              on: verdict
              then: review
            next: review
      - review:
          rules:
          - switch:
              on: verdict
              cases:
                LGTM: dispatch
                NEEDS_FIX: build
            next: dispatch
      - dispatch:
          rules:
          - loop_guard:
              max_iterations: 2
              on_exhausted: review
  build:
    command: cargo build
    artifact: review
  review:
    session:
      provider: claude
      facets:
        policy: coding
        knowledge:
          - workflow
        instruction: review
    artifact: review
  dispatch:
    fanout:
      children:
      - worker
      items:
        - api
        - cli
  worker:
    session:
      provider: codex
    input:
    - item
    completion:
      require: approval
"#;
        assert!(serde_saphyr::from_str::<WorkflowDefinitionYaml>(known).is_ok());

        for (label, anchor, indent) in [
            ("root", "description: known values", ""),
            ("node", "    command: cargo build", "    "),
            ("session", "      provider: claude", "      "),
            ("session facets", "        policy: coding", "        "),
            ("fanout", "      items:", "      "),
            ("when rule", "              then: review", "              "),
            ("rule element", "            next: review", "            "),
            (
                "switch rule",
                "                NEEDS_FIX: build",
                "              ",
            ),
            (
                "loop_guard rule",
                "              on_exhausted: review",
                "              ",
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

        assert!(serde_saphyr::from_str::<CommandSpec>("command: cargo build").is_ok());
        assert!(serde_saphyr::from_str::<CommandSpec>(
            "command: cargo build\nfuture_field: ignored\n"
        )
        .is_err());
    }
    #[test]
    fn test_schema_def_from_jsonは全type分岐を構築する() {
        assert_eq!(
            schema_def_from_json(&serde_json::json!("string")).unwrap(),
            SchemaDef::String { r#enum: None }
        );
        assert_eq!(
            schema_def_from_json(&serde_json::json!({"type": "boolean"})).unwrap(),
            SchemaDef::Boolean
        );
        assert_eq!(
            schema_def_from_json(&serde_json::json!({"type": "integer"})).unwrap(),
            SchemaDef::Integer
        );
        assert_eq!(
            schema_def_from_json(&serde_json::json!({"type": "number"})).unwrap(),
            SchemaDef::Number
        );
        assert_eq!(
            schema_def_from_json(&serde_json::json!({"type": "array", "items": "thread"})).unwrap(),
            SchemaDef::Array {
                items: "thread".to_string()
            }
        );
        assert_eq!(
            schema_def_from_json(&serde_json::json!({
                "type": "string",
                "enum": ["LGTM", "NEEDS_FIX"]
            }))
            .unwrap(),
            SchemaDef::String {
                r#enum: Some(vec!["LGTM".to_string(), "NEEDS_FIX".to_string()])
            }
        );

        let object_schema = schema_def_from_json(&serde_json::json!({
            "type": "object",
            "properties": {"verdict": {"type": "string", "enum": ["LGTM"]}},
            "required": ["verdict"]
        }))
        .unwrap();
        assert!(matches!(object_schema, SchemaDef::Object { .. }));
    }

    #[test]
    fn test_schema_def_from_jsonは不正構文を固定する() {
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
            assert_eq!(schema_def_from_json(&value).unwrap_err(), expected);
        }
    }

    #[test]
    fn test_schema_def_from_jsonは全型の未知keywordを拒否する() {
        for value in [
            serde_json::json!({"type": "object", "properties": {}, "future_keyword": "x"}),
            serde_json::json!({"type": "array", "items": "review", "future_keyword": "x"}),
            serde_json::json!({"type": "string", "enum": ["LGTM"], "future_keyword": "x"}),
            serde_json::json!({"type": "boolean", "future_keyword": "x"}),
            serde_json::json!({"type": "integer", "future_keyword": "x"}),
            serde_json::json!({"type": "number", "future_keyword": "x"}),
        ] {
            assert!(
                schema_def_from_json(&value).is_err(),
                "unknown keyword must be rejected: {value}"
            );
        }
    }

    #[test]
    fn test_schema_def_to_json_valueは単一renderを行う() {
        let schema = SchemaDef::Object {
            properties: std::collections::BTreeMap::from([(
                "verdict".to_string(),
                SchemaDef::String {
                    r#enum: Some(vec!["LGTM".to_string()]),
                },
            )]),
            required: std::collections::BTreeSet::from(["verdict".to_string()]),
        };

        assert_eq!(
            serde_json::to_value(&schema).unwrap(),
            serde_json::json!({
                "type": "object",
                "properties": {
                    "verdict": {"type": "string", "enum": ["LGTM"]}
                },
                "required": ["verdict"]
            })
        );
    }
}

#[cfg(test)]
mod sample_routing {
    use crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id;
    use crate::domain::workflow::services::{
        contract_schema::RoutingFieldKind, reference::resolve_entry_bindings, routing::*,
    };
    use crate::domain::workflow::{
        NodeDefinitionId, ResolvedWorkflowDefinition, WorkflowDefinitionContent, WorkflowError,
        WorkflowValue,
    };
    use std::collections::HashMap;
    fn definition_id(workflow: &ResolvedWorkflowDefinition, name: &str) -> NodeDefinitionId {
        workflow
            .ids_by_display_name(name)
            .into_iter()
            .next()
            .unwrap()
    }

    fn artifact_value(value: &serde_json::Value) -> WorkflowValue {
        crate::adaptor::gateway::workflow::fact_codec::workflow_value_from_json(value.clone())
    }

    #[test]
    fn test_review_scanの辺_正本サンプルの統合mapで既存の遷移先を維持する() {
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
        let sequence = resolved
            .node(&definition_id(&resolved, "review"))
            .unwrap()
            .sequence()
            .unwrap();

        // When / Then
        assert!(validate_rules(&workflow).is_empty());
        for (has_open_threads, target) in
            [(true, "fix_round"), (false, "implementation_confirmation")]
        {
            let decision = route_in_scope(
                &resolved,
                sequence,
                &definition_id(&resolved, "review_scan"),
                Some(&artifact_value(&serde_json::json!({
                    "check_full_review_threads": {"ok": true, "has_open_threads": has_open_threads}
                }))),
                &HashMap::new(),
            )
            .unwrap();
            assert_eq!(
                decision,
                RouteDecision::TransitionTo(definition_id(&resolved, target))
            );
        }
    }

    #[test]
    fn test_fanoutの辺_名前と添字とsequence経由の値に従って遷移する() {
        // Given
        let workflow: WorkflowDefinitionContent =
            crate::adaptor::gateway::workflow::test_helpers::parse_workflow_yaml(include_str!(
                concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/src/adaptor/gateway/workflow/fixtures/valid/fanout-map-routing.yml"
                )
            ))
            .unwrap();
        let resolved = workflow.load(&mut new_definition_id).unwrap();
        let sequence = resolved
            .node(&definition_id(&resolved, "main"))
            .unwrap()
            .sequence()
            .unwrap();
        assert!(validate_rules(&workflow).is_empty());
        for (node, artifact, target) in [
            ("fan", serde_json::json!({"a": {"passed": true}}), "indexed"),
            (
                "fan",
                serde_json::json!({"a": {"passed": false}}),
                "finished",
            ),
            ("fan", serde_json::json!({}), "finished"),
            (
                "indexed",
                serde_json::json!({"0": {"verdict": "READY"}}),
                "classifier",
            ),
            (
                "indexed",
                serde_json::json!({"0": {"verdict": "HOLD"}}),
                "finished",
            ),
            (
                "classifier",
                serde_json::json!({"classify": {"verdict": "READY"}}),
                "seq",
            ),
            (
                "classifier",
                serde_json::json!({"classify": {"verdict": "HOLD"}}),
                "finished",
            ),
            (
                "seq",
                serde_json::json!({"nested_fan": {"nested_a": {"passed": true}}}),
                "ready",
            ),
            (
                "seq",
                serde_json::json!({"nested_fan": {"nested_a": {"passed": false}}}),
                "finished",
            ),
            ("seq", serde_json::json!({"nested_fan": {}}), "finished"),
        ] {
            // When
            let decision = route_in_scope(
                &resolved,
                sequence,
                &definition_id(&resolved, node),
                Some(&artifact_value(&artifact)),
                &HashMap::new(),
            )
            .unwrap();

            // Then
            assert_eq!(
                decision,
                RouteDecision::TransitionTo(definition_id(&resolved, target)),
                "{node}: {artifact}"
            );
        }
    }

    #[test]
    fn test_fanoutの辺_switchのslot欠番は網羅ならエラーで非網羅ならnextへ遷移する() {
        // Given
        let workflow: WorkflowDefinitionContent =
            crate::adaptor::gateway::workflow::test_helpers::parse_workflow_yaml(include_str!(
                concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/src/adaptor/gateway/workflow/fixtures/valid/fanout-map-routing.yml"
                )
            ))
            .unwrap();
        let resolved = workflow.load(&mut new_definition_id).unwrap();
        let sequence = resolved
            .node(&definition_id(&resolved, "main"))
            .unwrap()
            .sequence()
            .unwrap();
        let artifact = serde_json::json!({});
        assert!(validate_rules(&workflow).is_empty());
        for node in ["indexed", "classifier"] {
            // When
            let decision = route_in_scope(
                &resolved,
                sequence,
                &definition_id(&resolved, node),
                Some(&artifact_value(&artifact)),
                &HashMap::new(),
            );

            // Then
            assert_eq!(
                decision,
                Err(ScopeRoutingError::Rule(WorkflowError::validation(format!(
                    "No matching switch case for node '{node}' and no next catch-all"
                )))),
                "{node}"
            );
        }

        // When
        let decision = route_in_scope(
            &resolved,
            sequence,
            &definition_id(&resolved, "partial_classifier"),
            Some(&artifact_value(&artifact)),
            &HashMap::new(),
        );

        // Then
        assert_eq!(
            decision,
            Ok(RouteDecision::TransitionTo(definition_id(
                &resolved, "finished"
            )))
        );
    }

    #[test]
    fn test_fanoutの辺_未知段と非objectとmap終端の診断messageを維持する() {
        // Given
        let workflow: WorkflowDefinitionContent =
            crate::adaptor::gateway::workflow::test_helpers::parse_workflow_yaml(include_str!(
                concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/src/adaptor/gateway/workflow/fixtures/valid/fanout-map-routing.yml"
                )
            ))
            .unwrap();
        for (field, reason) in [
        ("nested_fan.missing", "routing field 'nested_fan.missing' has undeclared segment 2 ('missing')"),
        ("nested_fan.nested_a.passed.field", "routing field 'nested_fan.nested_a.passed.field' cannot resolve segment 4 ('field') from a non-object value"),
        ("nested_fan", "routing field 'nested_fan' must be boolean or string enum"),
    ] {
        // When
        let result = validate_routing_field(&workflow, workflow.node_by_name("seq").unwrap(), field, RoutingFieldKind::Boolean);

        // Then
        assert_eq!(result, Err(reason.to_string()));
    }
    }

    #[test]
    fn test_正本サンプルのfanout集約後の辺_整合確認の判断で既存の遷移先を維持する() {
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
        let sequence = resolved
            .node(&definition_id(&resolved, "implementation"))
            .unwrap()
            .sequence()
            .unwrap();
        for (complete, target) in [(true, "implementation_report"), (false, "fix_integration")] {
            // When
            let decision = route_in_scope(
                &resolved,
                sequence,
                &definition_id(&resolved, "check_integration"),
                Some(&artifact_value(&serde_json::json!({"complete": complete}))),
                &HashMap::new(),
            )
            .unwrap();

            // Then
            assert_eq!(
                decision,
                RouteDecision::TransitionTo(definition_id(&resolved, target))
            );
        }
    }

    #[test]
    fn test_述語の辺_合成子のmapを経由して単一参照と同じ値を読む() {
        // Given
        for (source, field, node, artifact, target, fallback) in [
            (
                include_str!("fixtures/valid/sequence-merged-references.yml"),
                "check_full_review_threads.has_open_threads",
                "review_scan",
                serde_json::json!({"check_full_review_threads": {"has_open_threads": true}}),
                "consume",
                "finished",
            ),
            (
                include_str!("fixtures/valid/fanout-map-routing.yml"),
                "a.passed",
                "fan",
                serde_json::json!({"a": {"passed": true}}),
                "indexed",
                "finished",
            ),
            (
                include_str!("fixtures/valid/fanout-map-routing.yml"),
                "nested_fan.nested_a.passed",
                "seq",
                serde_json::json!({"nested_fan": {"nested_a": {"passed": true}}}),
                "ready",
                "finished",
            ),
        ] {
            let source = source.replace(
                &format!("on: {field}"),
                &format!("on: {{and: [{field}, {{or: [{field}]}}]}}"),
            );
            let workflow: WorkflowDefinitionContent =
                crate::adaptor::gateway::workflow::test_helpers::parse_workflow_yaml(&source)
                    .unwrap();
            let resolved = workflow.load(&mut new_definition_id).unwrap();
            let sequence = resolved.entry_node().unwrap().sequence().unwrap();
            // When / Then
            assert!(validate_rules(&workflow).is_empty());
            for (artifact, expected) in
                [(Some(&artifact_value(&artifact)), target), (None, fallback)]
            {
                assert_eq!(
                    route_in_scope(
                        &resolved,
                        sequence,
                        &definition_id(&resolved, node),
                        artifact,
                        &HashMap::new()
                    )
                    .unwrap(),
                    RouteDecision::TransitionTo(definition_id(&resolved, expected))
                );
            }
        }
    }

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
            let entry = sequence.child_entry(&id(target)).unwrap();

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
    fn launch_command(tree: &ExecutionTree, leaf: &LeafStart) -> String {
        let Some(LeafLaunch::Command { command, .. }) = tree.leaf_launch(leaf).unwrap() else {
            panic!("command")
        };
        command
    }

    #[test]

    fn test_sequenceの多段参照_配線と辺とfanout展開へ統合mapの値を渡す() {
        // Given
        let source = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/adaptor/gateway/workflow/fixtures/valid/sequence-merged-references.yml"
        ));
        for (has_open_threads, status) in [(false, "READY"), (true, "HOLD"), (true, "READY")] {
            crate::domain::workflow::services::validation::validate(
                &crate::adaptor::gateway::workflow::test_helpers::parse_workflow_yaml(source)
                    .unwrap(),
            )
            .unwrap();
            let source = source
                .replace("command: work", "command: 'work {{ item }}'")
                .replace(
                    "command: consume",
                    "command: 'consume {{ all }} {{ scan }} {{ flag }}'",
                );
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
                launch_command(&execution, &leaf),
                format!(
                    "consume {}",
                    expected
                        .iter()
                        .map(|(_, value)| value.to_reference_text())
                        .collect::<Vec<_>>()
                        .join(" ")
                )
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
                assert_eq!(
                    launch_command(&execution, expect_leaf(leaf)),
                    format!("work {item}")
                );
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
        crate::domain::workflow::services::validation::validate(
            &crate::adaptor::gateway::workflow::test_helpers::parse_workflow_yaml(source).unwrap(),
        )
        .unwrap();
        let source = source
            .replace("command: work", "command: 'work {{ item }}'")
            .replace(
                "command: consume",
                "command: 'consume {{ all }} {{ slot }} {{ named }} {{ indexed }} {{ nested }}'",
            );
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
            assert_eq!(
                launch_command(&execution, expect_leaf(leaf)),
                format!("work {item}")
            );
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
            launch_command(&execution, &leaf),
            format!(
                "consume {}",
                expected
                    .iter()
                    .map(|(_, value)| value.to_reference_text())
                    .collect::<Vec<_>>()
                    .join(" ")
            )
        );
        let completed = finish_leaf(&mut execution, &leaf, None, &mut new_id);
        let ExecutionAdvanceDecision::StartNodes(leaves) = completed.decision else {
            panic!("expected nested items expansion");
        };
        assert_eq!(leaves.len(), 2);
        for (index, (leaf, item)) in leaves.iter().zip(["third", "fourth"]).enumerate() {
            assert_eq!(leaf.node_name(), format!("worker#{index}"));
            assert_eq!(
                launch_command(&execution, expect_leaf(leaf)),
                format!("work {item}")
            );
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
            crate::domain::workflow::services::validation::validate(
                &crate::adaptor::gateway::workflow::test_helpers::parse_workflow_yaml(source)
                    .unwrap(),
            )
            .unwrap();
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
                    Some(json!({"passed": passed, "verdict": verdict})),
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
                crate::domain::workflow::services::validation::validate(
                    &crate::adaptor::gateway::workflow::test_helpers::parse_workflow_yaml(source)
                        .unwrap(),
                )
                .unwrap();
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
                    LeafLaunch::Command { command, .. } => {
                        assert_eq!(
                            command,
                            format!(
                                "echo '{}' | jq '{{all_lgtm: all(.[]; .lgtm)}}'",
                                reviews.to_reference_text()
                            )
                        );
                        json!({"ok": true, "all_lgtm": all_lgtm})
                    }
                    LeafLaunch::Session(candidate) => {
                        let launch = execution
                            .session_leaf_launch(
                                &candidate,
                                &instruction_for(
                                    &execution
                                        .node_execution(judge.node_execution_id())
                                        .unwrap()
                                        .definition_id,
                                ),
                            )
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
            .node(
                &execution
                    .workflow
                    .as_ref()
                    .unwrap()
                    .ids_by_display_name("fix_and_verify")[0]
            )
            .unwrap()
            .is_isolated());
        for (id, name, kind, parent, timestamp) in [
            ("main", "main", NodeKindName::Sequence, None, 1.0),
            (
                "fix-round",
                "fix_round",
                NodeKindName::Sequence,
                Some("main"),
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
