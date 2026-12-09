use super::*;
use crate::domain::workflow::entities::workflow_execution::test_helpers::definition_fixture as fixture;

use crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id;
use crate::domain::workflow::{ChildEntry, ResolvedInputSource, ResolvedNodeDefinition};

fn resolved_node(node: NodeDefinition) -> ResolvedNodeDefinition {
    let name = node.name.clone();
    let definition = WorkflowDefinitionContent {
        entry: name,
        nodes: vec![node],
        ..Default::default()
    };
    definition
        .load(&mut new_definition_id)
        .unwrap()
        .entry_node()
        .unwrap()
        .clone()
}

fn composite_workflow() -> WorkflowDefinitionContent {
    {
        use crate::domain::workflow::*;
        WorkflowDefinitionContent {
            schemas: [
                (
                    "result".into(),
                    SchemaDef::Object {
                        properties: [
                            ("passed".into(), SchemaDef::Boolean),
                            ("optional".into(), SchemaDef::Boolean),
                            (
                                "outer".into(),
                                SchemaDef::Object {
                                    properties: [
                                        ("passed".into(), SchemaDef::Boolean),
                                        ("scalar".into(), SchemaDef::String { r#enum: None }),
                                    ]
                                    .into(),
                                    required: ["passed".into()].into(),
                                },
                            ),
                            (
                                "tasks".into(),
                                SchemaDef::Array {
                                    items: "text".into(),
                                },
                            ),
                        ]
                        .into(),
                        required: ["passed".into(), "tasks".into()].into(),
                    },
                ),
                ("text".into(), SchemaDef::String { r#enum: None }),
            ]
            .into(),
            ..fixture::workflow(
                "composite-reference",
                vec![
                    fixture::sequence(
                        "main",
                        vec![
                            ChildEntry::reference("nested"),
                            ChildEntry::reference("silent"),
                            ChildEntry::reference("fan"),
                            ChildEntry::reference("indexed"),
                            ChildEntry::reference("command_leaf"),
                        ],
                    ),
                    fixture::sequence("nested", vec![ChildEntry::reference("fan")]),
                    fixture::fanout(
                        "fan",
                        vec![
                            ChildEntry::reference("writer"),
                            ChildEntry::reference("silent"),
                        ],
                        None,
                    ),
                    fixture::fanout(
                        "indexed",
                        vec![
                            ChildEntry::reference("writer"),
                            ChildEntry::reference("command_leaf"),
                        ],
                        Some(ItemsSource::Literal(vec![])),
                    ),
                    NodeDefinition {
                        artifact: Some("result".into()),
                        ..fixture::codex_session("writer")
                    },
                    fixture::codex_session("silent"),
                    fixture::command("command_leaf", "check"),
                ],
            )
        }
    }
}

#[test]
fn test_node参照解決_合成子の名前キーと添字キーを経由してleaf契約へ届く() {
    // Given
    let workflow = composite_workflow();
    for (name, path) in [
        ("fan", "writer.passed"),
        ("indexed", "0.passed"),
        ("indexed", "2.passed"),
        ("indexed", "1.ok"),
        ("indexed", "99.ok"),
        ("main", "fan.writer.passed"),
        ("main", "nested.fan.writer.outer.passed"),
        ("main", "command_leaf.ok"),
    ] {
        // When
        let resolved = resolve_node_field_path(
            &workflow,
            workflow.node_by_name(name).unwrap(),
            &FieldPath::from_dotted(path).unwrap(),
        );

        // Then
        assert_eq!(
            resolved,
            Ok(ResolvedNodeField::Leaf {
                schema: SchemaDef::Boolean,
                required: true
            }),
            "{name}.{path}"
        );
    }
}

#[test]
fn test_node参照解決_終端がmapかleafかを区別し合成子の段はrequiredにしない() {
    // Given
    let workflow = composite_workflow();
    for path in [
        FieldPath::default(),
        FieldPath::new(["nested"]),
        FieldPath::new(["nested", "fan"]),
    ] {
        // When / Then
        assert_eq!(
            resolve_node_field_path(&workflow, workflow.node_by_name("main").unwrap(), &path),
            Ok(ResolvedNodeField::Map)
        );
    }
    for path in ["writer", "writer.optional"] {
        // When
        let resolved = resolve_node_field_path(
            &workflow,
            workflow.node_by_name("fan").unwrap(),
            &FieldPath::from_dotted(path).unwrap(),
        )
        .unwrap();

        // Then
        assert!(matches!(
            resolved,
            ResolvedNodeField::Leaf {
                required: false,
                ..
            }
        ));
    }
    assert!(node_has_artifact(workflow.node_by_name("fan").unwrap()));
}

#[test]
fn test_node参照解決_未知キーと成果のない子と非objectを絶対位置で報告する() {
    // Given
    let workflow = composite_workflow();
    for (path, position, segment, kind) in [
        (
            "fan.missing",
            1,
            "missing",
            contract_schema::FieldPathResolutionErrorKind::MissingProperty,
        ),
        (
            "fan.silent",
            1,
            "silent",
            contract_schema::FieldPathResolutionErrorKind::MissingProperty,
        ),
        (
            "indexed.007.passed",
            1,
            "007",
            contract_schema::FieldPathResolutionErrorKind::MissingProperty,
        ),
        (
            "nested.fan.writer.outer.missing",
            4,
            "missing",
            contract_schema::FieldPathResolutionErrorKind::MissingProperty,
        ),
        (
            "nested.fan.writer.outer.scalar.passed",
            5,
            "passed",
            contract_schema::FieldPathResolutionErrorKind::NonObject,
        ),
    ] {
        // When
        let result = resolve_node_field_path(
            &workflow,
            workflow.node_by_name("main").unwrap(),
            &FieldPath::from_dotted(path).unwrap(),
        );

        // Then
        assert_eq!(
            result,
            Err(NodeFieldPathError::Segment(
                contract_schema::FieldPathResolutionError {
                    position,
                    segment: segment.to_string(),
                    kind
                }
            )),
            "{path}"
        );
    }
}

#[test]
fn test_node参照解決_包含cycleへの再訪をその段で打ち切る() {
    // Given
    let workflow: WorkflowDefinitionContent = {
        use crate::domain::workflow::*;
        fixture::workflow(
            "cycle-schema",
            vec![
                fixture::sequence("main", vec![ChildEntry::reference("part")]),
                fixture::fanout("part", vec![ChildEntry::reference("main")], None),
            ],
        )
    };

    // When
    let result = resolve_node_field_path(
        &workflow,
        workflow.node_by_name("main").unwrap(),
        &FieldPath::new(["part", "main", "part"]),
    );
    let errors = crate::domain::workflow::services::validation::validate_all(&workflow);

    // Then
    assert_eq!(result, Err(missing_node_field(1, "main")));
    assert!(errors.iter().any(|error| matches!(error, crate::domain::workflow::services::validation::ValidationError::CompositeInclusionCycle { .. })));
}

#[test]
fn test_node参照解決_非objectのcommand契約と参照不能な成果を区別する() {
    // Given
    let workflow: WorkflowDefinitionContent = {
        use crate::domain::workflow::*;
        WorkflowDefinitionContent {
            schemas: [("text".into(), SchemaDef::String { r#enum: None })].into(),
            ..fixture::workflow(
                "invalid-schema",
                vec![
                    NodeDefinition {
                        artifact: Some("text".into()),
                        ..fixture::command("main", "check")
                    },
                    fixture::codex_session("silent"),
                    NodeDefinition {
                        artifact: Some("missing".into()),
                        ..fixture::codex_session("missing")
                    },
                ],
            )
        }
    };

    // When / Then
    assert_eq!(
        resolve_node_field_path(
            &workflow,
            workflow.node_by_name("main").unwrap(),
            &FieldPath::new(["passed"])
        ),
        Err(NodeFieldPathError::ArtifactNotObject)
    );
    for name in ["silent", "missing"] {
        assert_eq!(
            resolve_node_field_path(
                &workflow,
                workflow.node_by_name(name).unwrap(),
                &FieldPath::new(["passed"])
            ),
            Err(NodeFieldPathError::NoReferenceableArtifact)
        );
    }
}

#[test]
fn test_node参照解決_合成子経由の非object契約をleafの直前段に帰属させる() {
    // Given
    let workflow: WorkflowDefinitionContent = {
        use crate::domain::workflow::*;
        WorkflowDefinitionContent {
            schemas: [("text".into(), SchemaDef::String { r#enum: None })].into(),
            ..fixture::workflow(
                "nonobject-leaf",
                vec![
                    fixture::sequence("main", vec![ChildEntry::reference("part")]),
                    fixture::sequence("part", vec![ChildEntry::reference("bad")]),
                    NodeDefinition {
                        artifact: Some("text".into()),
                        ..fixture::command("bad", "check")
                    },
                ],
            )
        }
    };
    for (name, path, expected) in [
        (
            "main",
            "part.bad.ok",
            NodeFieldPathError::Segment(contract_schema::FieldPathResolutionError {
                position: 1,
                segment: "bad".to_string(),
                kind: contract_schema::FieldPathResolutionErrorKind::NonObject,
            }),
        ),
        (
            "part",
            "bad.ok",
            NodeFieldPathError::Segment(contract_schema::FieldPathResolutionError {
                position: 0,
                segment: "bad".to_string(),
                kind: contract_schema::FieldPathResolutionErrorKind::NonObject,
            }),
        ),
        ("bad", "ok", NodeFieldPathError::ArtifactNotObject),
    ] {
        // When
        let result = resolve_node_field_path(
            &workflow,
            workflow.node_by_name(name).unwrap(),
            &FieldPath::from_dotted(path).unwrap(),
        );

        // Then
        assert_eq!(result, Err(expected), "{name}.{path}");
    }
}

#[test]
fn test_node参照解決_訪問済み集合は要求されたpathごとに閉じる() {
    // Given
    let workflow: WorkflowDefinitionContent = {
        use crate::domain::workflow::*;
        fixture::workflow(
            "shared-schema",
            vec![
                fixture::sequence(
                    "main",
                    vec![
                        ChildEntry::reference("left"),
                        ChildEntry::reference("right"),
                    ],
                ),
                fixture::sequence("left", vec![ChildEntry::reference("shared")]),
                fixture::sequence("right", vec![ChildEntry::reference("shared")]),
                fixture::command("shared", "check"),
            ],
        )
    };
    for side in ["left", "right"] {
        // When
        let result = resolve_node_field_path(
            &workflow,
            workflow.node_by_name("main").unwrap(),
            &FieldPath::new([side, "shared", "ok"]),
        );

        // Then
        assert_eq!(
            result,
            Ok(ResolvedNodeField::Leaf {
                schema: SchemaDef::Boolean,
                required: true
            })
        );
    }
}

#[test]
fn test_node参照解決_fanout内のsequenceとfanoutを経由してleafへ届く() {
    // Given
    let workflow: WorkflowDefinitionContent = {
        use crate::domain::workflow::*;
        fixture::workflow(
            "nested-fanout",
            vec![
                fixture::fanout(
                    "main",
                    vec![ChildEntry::reference("seq")],
                    Some(ItemsSource::Literal(vec![])),
                ),
                fixture::sequence("seq", vec![ChildEntry::reference("fan")]),
                fixture::fanout(
                    "fan",
                    vec![
                        ChildEntry::reference("leaf"),
                        ChildEntry::reference("missing"),
                    ],
                    None,
                ),
                fixture::command("leaf", "check"),
                NodeDefinition {
                    artifact: Some("unknown".into()),
                    ..fixture::codex_session("missing")
                },
            ],
        )
    };
    let node = workflow.node_by_name("main").unwrap();

    // When
    let resolved =
        resolve_node_field_path(&workflow, node, &FieldPath::new(["0", "fan", "leaf", "ok"]));
    let missing = resolve_node_field_path(
        &workflow,
        node,
        &FieldPath::new(["0", "fan", "missing", "passed"]),
    );

    // Then
    assert_eq!(
        resolved,
        Ok(ResolvedNodeField::Leaf {
            schema: SchemaDef::Boolean,
            required: true
        })
    );
    assert_eq!(missing, Err(missing_node_field(2, "missing")));
}
pub(crate) mod tests {
    use super::super::*;
    use super::{new_definition_id, resolved_node, ResolvedInputSource};
    use crate::domain::workflow::{CommandSpec, InputParam, NodeKind};

    fn command_node_with_params(
        name: &str,
        command: &str,
        params: Vec<InputParam>,
    ) -> NodeDefinition {
        NodeDefinition {
            name: name.to_string(),
            kind: NodeKind::Command(CommandSpec {
                command: command.to_string(),
                env: Default::default(),
            }),
            artifact: None,
            input: params,
            completion: Default::default(),
            worktree: None,
        }
    }

    fn untyped(name: &str) -> InputParam {
        InputParam {
            name: name.to_string(),
            contract: None,
        }
    }

    fn command_env(
        entries: &[(&str, &str)],
    ) -> BTreeMap<EnvironmentVariableName, InputParameterRef> {
        entries
            .iter()
            .map(|(name, reference)| {
                (
                    EnvironmentVariableName::new(*name).unwrap(),
                    InputParameterRef::new(*reference).unwrap(),
                )
            })
            .collect()
    }

    #[test]
    fn test_本文検証_宣言済みパラメータ名のみ参照できる() {
        let node = command_node_with_params(
            "delete",
            "rm -f -- '{{ spec }}/behavior.md'",
            vec![untyped("spec")],
        );
        let errors =
            validate_template_references_for_node(&node, &BTreeMap::new(), node.command().unwrap());
        assert!(errors.is_empty());
    }

    #[test]
    fn test_本文検証_未宣言の参照を拒否する() {
        let node = command_node_with_params("echo", "echo '{{ item }}'", vec![untyped("task")]);
        let errors =
            validate_template_references_for_node(&node, &BTreeMap::new(), node.command().unwrap());
        assert!(errors.iter().any(|error| matches!(
            error,
            ReferenceResolveError::UnknownParameter { name } if name == "item"
        )));
    }

    #[test]
    fn test_command環境解決_stringは無変換で非stringはcompact_jsonになる() {
        let env = command_env(&[
            ("DOC", "document"),
            ("META", "metadata"),
            ("COUNT", "metadata.count"),
        ]);
        let bindings = vec![
            (
                "document".to_string(),
                WorkflowValue::String("{{ untouched }}; `still data`\n$HOME".to_string()),
            ),
            (
                "metadata".to_string(),
                WorkflowValue::Object(
                    [
                        ("count".into(), WorkflowValue::Integer(2_i64.into())),
                        ("ready".into(), WorkflowValue::Boolean(true)),
                    ]
                    .into(),
                ),
            ),
        ];

        let resolved = resolve_command_environment(&env, &bindings).unwrap();

        assert!(resolved.contains(&(
            "DOC".to_string(),
            "{{ untouched }}; `still data`\n$HOME".to_string()
        )));
        assert!(resolved.contains(&(
            "META".to_string(),
            r#"{"count":2,"ready":true}"#.to_string()
        )));
        assert!(resolved.contains(&("COUNT".to_string(), "2".to_string())));
    }

    #[test]
    fn test_command環境解決_束縛またはfieldが無ければ全体を失敗する() {
        let missing_parameter = command_env(&[("DOC", "document")]);
        assert!(matches!(
            resolve_command_environment(&missing_parameter, &[]),
            Err(CommandEnvironmentResolutionError::MissingParameter { .. })
        ));

        let missing_field = command_env(&[("DOC", "document.body")]);
        let bindings = vec![(
            "document".to_string(),
            WorkflowValue::Object([("title".into(), WorkflowValue::String("x".into()))].into()),
        )];
        assert!(matches!(
            resolve_command_environment(&missing_field, &bindings),
            Err(CommandEnvironmentResolutionError::MissingField { .. })
        ));
    }

    #[test]
    fn test_command環境参照検証_未宣言inputと型ありinputの未知fieldを拒否する() {
        let mut node = command_node_with_params(
            "main",
            "true",
            vec![InputParam {
                name: "document".to_string(),
                contract: Some("document-contract".to_string()),
            }],
        );
        let NodeKind::Command(command) = &mut node.kind else {
            unreachable!();
        };
        command.env = command_env(&[("UNKNOWN", "missing"), ("FIELD", "document.body")]);
        let workflow = WorkflowDefinitionContent {
            name: "wf".to_string(),
            description: String::new(),
            schemas: [(
                "document-contract".to_string(),
                SchemaDef::Object {
                    properties: BTreeMap::new(),
                    required: Default::default(),
                },
            )]
            .into_iter()
            .collect(),
            nodes: vec![node],
            entry: "main".to_string(),
            ..Default::default()
        };

        let errors = validate_workflow_command_environment_references(&workflow);

        assert!(errors.iter().any(|error| matches!(
            &error.source,
            ReferenceResolveError::UnknownParameter { .. }
        )));
        assert!(errors
            .iter()
            .any(|error| matches!(&error.source, ReferenceResolveError::UnknownField { .. })));
    }

    #[test]
    fn test_束縛解決_sequenceは兄弟とrequestを解決する() {
        let producer = new_definition_id();
        let entry = ResolvedChildEntry {
            node: new_definition_id(),
            name: "consume".to_string(),
            inputs: vec![
                (
                    "spec".to_string(),
                    ResolvedInputSource::NodeArtifact {
                        node: producer.clone(),
                        field_path: FieldPath::new(["spec_dir"]),
                    },
                ),
                (
                    "goal".to_string(),
                    ResolvedInputSource::Request {
                        field_path: FieldPath::default(),
                    },
                ),
            ],
            rules: Vec::new(),
        };
        let mut artifacts = HashMap::new();
        artifacts.insert(
            producer,
            WorkflowValue::Object(
                [("spec_dir".into(), WorkflowValue::String("specs/x".into()))].into(),
            ),
        );
        let request = WorkflowValue::String("build it".to_string());

        let bindings = resolve_entry_bindings(Some(&entry), &request, &HashMap::new(), &artifacts);

        assert_eq!(
            bindings,
            vec![
                (
                    "spec".to_string(),
                    WorkflowValue::String("specs/x".to_string())
                ),
                (
                    "goal".to_string(),
                    WorkflowValue::String("build it".to_string())
                ),
            ]
        );
    }

    #[test]
    fn test_束縛解決_fanout子は親パラメータとrequestとitemsを解決する() {
        let node = command_node_with_params(
            "worker",
            "echo",
            vec![untyped("thread"), untyped("spec"), untyped("goal")],
        );
        let entry = ResolvedChildEntry {
            node: new_definition_id(),
            name: "worker".to_string(),
            inputs: vec![
                (
                    "thread".to_string(),
                    ResolvedInputSource::Item {
                        field_path: FieldPath::default(),
                    },
                ),
                (
                    "spec".to_string(),
                    ResolvedInputSource::ParentParameter {
                        parameter: "context".into(),
                        field_path: FieldPath::new(["spec_dir"]),
                    },
                ),
                (
                    "goal".to_string(),
                    ResolvedInputSource::Request {
                        field_path: FieldPath::default(),
                    },
                ),
            ],
            rules: Vec::new(),
        };
        let mut parent_parameters = HashMap::new();
        parent_parameters.insert(
            "context".to_string(),
            WorkflowValue::Object(
                [("spec_dir".into(), WorkflowValue::String("specs/x".into()))].into(),
            ),
        );
        let request = WorkflowValue::String("build it".to_string());
        let item = WorkflowValue::Object(
            [("thread_id".into(), WorkflowValue::String("t-1".into()))].into(),
        );

        let bindings = resolve_fanout_child_bindings(
            Some(&entry),
            &resolved_node(node),
            &parent_parameters,
            Some(&request),
            Some(&item),
        );

        assert_eq!(
            bindings,
            vec![
                ("thread".to_string(), item.clone()),
                (
                    "spec".to_string(),
                    WorkflowValue::String("specs/x".to_string())
                ),
                (
                    "goal".to_string(),
                    WorkflowValue::String("build it".to_string())
                ),
            ]
        );
    }

    #[test]
    fn test_束縛解決_fanout子は兄弟nodeを直接参照できない() {
        let node = command_node_with_params("worker", "echo", vec![untyped("spec")]);
        let producer = new_definition_id();
        let entry = ResolvedChildEntry {
            node: new_definition_id(),
            name: "worker".to_string(),
            inputs: vec![(
                "spec".to_string(),
                ResolvedInputSource::NodeArtifact {
                    node: producer.clone(),
                    field_path: FieldPath::default(),
                },
            )],
            rules: Vec::new(),
        };

        let bindings = resolve_fanout_child_bindings(
            Some(&entry),
            &resolved_node(node),
            &HashMap::new(),
            None,
            None,
        );

        assert!(bindings.is_empty());
    }

    #[test]
    fn test_束縛解決_単一パラメータへのitems自動束縛() {
        let node = command_node_with_params("worker", "echo", vec![untyped("task")]);
        let item =
            WorkflowValue::Object([("task_id".into(), WorkflowValue::String("T1".into()))].into());

        let bindings = resolve_fanout_child_bindings(
            None,
            &resolved_node(node),
            &HashMap::new(),
            None,
            Some(&item),
        );

        assert_eq!(bindings, vec![("task".to_string(), item)]);
    }

    #[test]
    fn test_束縛解決_解決できない供給元は束縛から除かれる() {
        let entry = ResolvedChildEntry {
            node: new_definition_id(),
            name: "consume".to_string(),
            inputs: vec![(
                "spec".to_string(),
                ResolvedInputSource::NodeArtifact {
                    node: new_definition_id(),
                    field_path: FieldPath::default(),
                },
            )],
            rules: Vec::new(),
        };

        let bindings = resolve_entry_bindings(
            Some(&entry),
            &WorkflowValue::Null,
            &HashMap::new(),
            &HashMap::new(),
        );

        assert!(bindings.is_empty());
    }
}

mod reference_path_test {
    use super::super::*;
    use super::{new_definition_id, resolved_node, ResolvedInputSource};

    fn path(reference: &str) -> FieldPath {
        FieldPath::from_reference(reference).unwrap().1
    }

    #[test]
    fn test_実行時path解決_多段の終端値を返す() {
        // Given
        let value = WorkflowValue::Object(
            [(
                "outer".into(),
                WorkflowValue::Object(
                    [(
                        "inner".into(),
                        WorkflowValue::Object(
                            [("leaf".into(), WorkflowValue::Integer(42_i64.into()))].into(),
                        ),
                    )]
                    .into(),
                ),
            )]
            .into(),
        );

        // When
        let resolved = resolve_value_at_path(&value, &path("root.outer.inner.leaf"));

        // Then
        assert_eq!(resolved, Some(&WorkflowValue::Integer(42_i64.into())));
    }

    #[test]
    fn test_実行時path解決_非objectと存在しないkeyは未解決になる() {
        // Given
        let value = WorkflowValue::Object(
            [
                ("scalar".into(), WorkflowValue::String("text".into())),
                ("object".into(), WorkflowValue::empty_object()),
            ]
            .into(),
        );

        // When / Then
        assert_eq!(
            resolve_value_at_path(&value, &path("root.scalar.leaf")),
            None
        );
        assert_eq!(
            resolve_value_at_path(&value, &path("root.object.missing")),
            None
        );
    }

    #[test]
    fn test_実行時path解決_段0個と1段の値を従来通り返す() {
        // Given
        let value = WorkflowValue::Object([("leaf".into(), WorkflowValue::Boolean(true))].into());

        // When / Then
        assert_eq!(
            resolve_value_at_path(&value, &FieldPath::default()),
            Some(&value)
        );
        assert_eq!(
            resolve_value_at_path(&value, &path("root.leaf")),
            Some(&WorkflowValue::Boolean(true))
        );
    }

    #[test]
    fn test_実行時path解決_多段の配線とenvを解決する() {
        // Given
        let producer = new_definition_id();
        let entry = ResolvedChildEntry {
            node: new_definition_id(),
            name: "consume".to_string(),
            inputs: vec![(
                "value".to_string(),
                ResolvedInputSource::NodeArtifact {
                    node: producer.clone(),
                    field_path: FieldPath::new(["outer", "leaf"]),
                },
            )],
            rules: Vec::new(),
        };
        let artifacts = HashMap::from([(
            producer,
            WorkflowValue::Object(
                [(
                    "outer".into(),
                    WorkflowValue::Object(
                        [("leaf".into(), WorkflowValue::String("wired".into()))].into(),
                    ),
                )]
                .into(),
            ),
        )]);
        let env = BTreeMap::from([(
            EnvironmentVariableName::new("VALUE").unwrap(),
            InputParameterRef::new("input.outer.leaf").unwrap(),
        )]);
        let bindings = vec![(
            "input".to_string(),
            WorkflowValue::Object(
                [(
                    "outer".into(),
                    WorkflowValue::Object(
                        [(
                            "leaf".into(),
                            WorkflowValue::Object(
                                [("ok".into(), WorkflowValue::Boolean(true))].into(),
                            ),
                        )]
                        .into(),
                    ),
                )]
                .into(),
            ),
        )];

        // When
        let wired = resolve_entry_bindings(
            Some(&entry),
            &WorkflowValue::Null,
            &HashMap::new(),
            &artifacts,
        );
        let environment = resolve_command_environment(&env, &bindings).unwrap();

        // Then
        assert_eq!(
            wired,
            vec![("value".to_string(), WorkflowValue::String("wired".into()))]
        );
        assert_eq!(
            environment,
            vec![("VALUE".to_string(), r#"{"ok":true}"#.to_string())]
        );
    }

    #[test]
    fn test_実行時path解決_多段の未解決配線は束縛から除く() {
        // Given
        let producer = new_definition_id();
        let entry = ResolvedChildEntry {
            node: new_definition_id(),
            name: "consume".to_string(),
            inputs: vec![(
                "value".to_string(),
                ResolvedInputSource::NodeArtifact {
                    node: producer.clone(),
                    field_path: FieldPath::new(["outer", "missing"]),
                },
            )],
            rules: Vec::new(),
        };
        let artifacts = HashMap::from([(
            producer,
            WorkflowValue::Object([("outer".into(), WorkflowValue::empty_object())].into()),
        )]);

        // When
        let wired = resolve_entry_bindings(
            Some(&entry),
            &WorkflowValue::Null,
            &HashMap::new(),
            &artifacts,
        );

        // Then
        assert!(wired.is_empty());
    }

    #[test]
    fn test_実行時path解決_fanout子とtemplateで多段を解決する() {
        // Given
        let node = NodeDefinition {
            name: "worker".to_string(),
            input: vec![crate::domain::workflow::InputParam {
                name: "value".to_string(),
                contract: None,
            }],
            ..Default::default()
        };
        let entry = ResolvedChildEntry {
            node: new_definition_id(),
            name: "worker".to_string(),
            inputs: vec![(
                "value".to_string(),
                ResolvedInputSource::ParentParameter {
                    parameter: "context".into(),
                    field_path: FieldPath::new(["outer", "leaf"]),
                },
            )],
            rules: Vec::new(),
        };
        let parameters = HashMap::from([(
            "context".to_string(),
            WorkflowValue::Object(
                [(
                    "outer".into(),
                    WorkflowValue::Object(
                        [("leaf".into(), WorkflowValue::String("resolved".into()))].into(),
                    ),
                )]
                .into(),
            ),
        )]);

        // When
        let bindings = resolve_fanout_child_bindings(
            Some(&entry),
            &resolved_node(node),
            &parameters,
            None,
            None,
        );
        let template = resolve_template_value("context", &path("root.outer.leaf"), &parameters);

        // Then
        assert_eq!(
            bindings,
            vec![(
                "value".to_string(),
                WorkflowValue::String("resolved".into())
            )]
        );
        assert_eq!(template, Some(&WorkflowValue::String("resolved".into())));
        assert_eq!(
            resolve_template_value("context", &path("root.outer.missing"), &parameters),
            None
        );
    }

    fn command_with_env(
        parameters: Vec<crate::domain::workflow::InputParam>,
        references: &[(&str, &str)],
    ) -> NodeDefinition {
        NodeDefinition {
            name: "main".to_string(),
            kind: crate::domain::workflow::NodeKind::Command(
                crate::domain::workflow::CommandSpec {
                    command: "true".to_string(),
                    env: references
                        .iter()
                        .map(|(variable, reference)| {
                            (
                                EnvironmentVariableName::new(*variable).unwrap(),
                                InputParameterRef::new(*reference).unwrap(),
                            )
                        })
                        .collect(),
                },
            ),
            input: parameters,
            ..Default::default()
        }
    }

    fn nested_parameter_schema() -> SchemaDef {
        SchemaDef::Object {
            properties: BTreeMap::from([
                (
                    "outer".to_string(),
                    SchemaDef::Object {
                        properties: BTreeMap::from([(
                            "leaf".to_string(),
                            SchemaDef::String { r#enum: None },
                        )]),
                        required: Default::default(),
                    },
                ),
                ("scalar".to_string(), SchemaDef::Boolean),
            ]),
            required: Default::default(),
        }
    }

    #[test]
    fn test_command_env参照検証_型ありinputの多段fieldが通る() {
        // Given
        let workflow = WorkflowDefinitionContent {
            name: "wf".to_string(),
            schemas: BTreeMap::from([("document".to_string(), nested_parameter_schema())]),
            nodes: vec![command_with_env(
                vec![crate::domain::workflow::InputParam {
                    name: "doc".to_string(),
                    contract: Some("document".to_string()),
                }],
                &[("VALUE", "doc.outer.leaf")],
            )],
            ..Default::default()
        };

        // When
        let errors = validate_workflow_command_environment_references(&workflow);

        // Then
        assert!(errors.is_empty(), "{errors:?}");
    }

    #[test]
    fn test_command_env参照検証_存在しない段と非object中間段を拒否する() {
        // Given
        let workflow = WorkflowDefinitionContent {
            name: "wf".to_string(),
            schemas: BTreeMap::from([("document".to_string(), nested_parameter_schema())]),
            nodes: vec![command_with_env(
                vec![crate::domain::workflow::InputParam {
                    name: "doc".to_string(),
                    contract: Some("document".to_string()),
                }],
                &[
                    ("MISSING", "doc.outer.missing"),
                    ("NON_OBJECT", "doc.scalar.leaf"),
                ],
            )],
            ..Default::default()
        };

        // When
        let errors = validate_workflow_command_environment_references(&workflow);

        // Then
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert!(errors
            .iter()
            .all(|error| matches!(error.source, ReferenceResolveError::UnknownField { .. })));
    }

    #[test]
    fn test_command_env参照検証_型なしinputの多段は静的検査しない() {
        // Given
        let workflow = WorkflowDefinitionContent {
            name: "wf".to_string(),
            nodes: vec![command_with_env(
                vec![crate::domain::workflow::InputParam {
                    name: "doc".to_string(),
                    contract: None,
                }],
                &[
                    ("WHOLE", "doc"),
                    ("ONE", "doc.field"),
                    ("DEEP", "doc.any.depth"),
                ],
            )],
            ..Default::default()
        };

        // When
        let errors = validate_workflow_command_environment_references(&workflow);

        // Then
        assert!(errors.is_empty(), "{errors:?}");
    }

    #[test]
    fn test_template参照検証_型ありinputの多段fieldを解決する() {
        // Given
        let node = command_with_env(
            vec![crate::domain::workflow::InputParam {
                name: "doc".to_string(),
                contract: Some("document".to_string()),
            }],
            &[],
        );
        let schemas = BTreeMap::from([("document".to_string(), nested_parameter_schema())]);

        // When
        let valid =
            validate_template_references_for_node(&node, &schemas, "command {{ doc.outer.leaf }}");
        let invalid = validate_template_references_for_node(
            &node,
            &schemas,
            "{{ doc.outer.missing }} {{ doc.scalar.leaf }}",
        );

        // Then
        assert!(valid.is_empty(), "{valid:?}");
        assert_eq!(invalid.len(), 2, "{invalid:?}");
        assert!(invalid
            .iter()
            .all(|error| matches!(error, ReferenceResolveError::UnknownField { .. })));
    }

    #[test]
    fn test_template参照検証_型なしinputの多段は静的検査しない() {
        // Given
        let node = command_with_env(
            vec![crate::domain::workflow::InputParam {
                name: "doc".to_string(),
                contract: None,
            }],
            &[],
        );

        // When
        let errors = validate_template_references_for_node(
            &node,
            &BTreeMap::new(),
            "{{ doc }} {{ doc.field }} {{ doc.any.depth }}",
        );

        // Then
        assert!(errors.is_empty(), "{errors:?}");
    }
}

#[test]
fn test_node参照解決_委任先の成果と隔離worktreeを正しいnodeから解決する() {
    // Given
    let workflow: WorkflowDefinitionContent = {
        use crate::domain::workflow::*;
        WorkflowDefinitionContent {
            schemas: [(
                "result".into(),
                SchemaDef::Object {
                    properties: [("passed".into(), SchemaDef::Boolean)].into(),
                    required: ["passed".into()].into(),
                },
            )]
            .into(),
            ..fixture::workflow(
                "delegated-reference",
                vec![
                    NodeDefinition {
                        worktree: Some(WorktreeMode::Isolated),
                        completion: NodeCompletion {
                            delegate: Some(SessionDelegate {
                                child: "group".into(),
                                inputs: vec![],
                                when: Predicate::Ref("child.worker.passed".into()),
                                max_iterations: 1,
                            }),
                            ..Default::default()
                        },
                        ..fixture::codex_session("main")
                    },
                    fixture::sequence("group", vec![ChildEntry::reference("worker")]),
                    NodeDefinition {
                        artifact: Some("result".into()),
                        completion: NodeCompletion {
                            delegate: Some(SessionDelegate {
                                child: "isolated".into(),
                                inputs: vec![],
                                when: Predicate::Ref("passed".into()),
                                max_iterations: 1,
                            }),
                            ..Default::default()
                        },
                        ..fixture::codex_session("worker")
                    },
                    NodeDefinition {
                        worktree: Some(WorktreeMode::Isolated),
                        ..fixture::codex_session("isolated")
                    },
                ],
            )
        }
    };
    for (name, path, schema) in [
        ("main", "child.worker.passed", SchemaDef::Boolean),
        ("main", "worktree.path", SchemaDef::String { r#enum: None }),
        (
            "main",
            "child.worker.child.worktree.path",
            SchemaDef::String { r#enum: None },
        ),
        (
            "worker",
            "child.worktree.branch",
            SchemaDef::String { r#enum: None },
        ),
    ] {
        // When
        let result = resolve_node_field_path(
            &workflow,
            workflow.node_by_name(name).unwrap(),
            &FieldPath::from_dotted(path).unwrap(),
        );
        // Then
        assert_eq!(
            result,
            Ok(ResolvedNodeField::Leaf {
                schema,
                required: true
            }),
            "{name}.{path}"
        );
    }
    // When / Then
    assert_eq!(
        resolve_node_field_path(
            &workflow,
            workflow.node_by_name("worker").unwrap(),
            &FieldPath::from_dotted("worktree.path").unwrap()
        ),
        Err(missing_node_field(0, "worktree"))
    );
    assert_eq!(
        resolve_node_field_path(
            &workflow,
            workflow.node_by_name("main").unwrap(),
            &FieldPath::from_dotted("child.worktree.path").unwrap()
        ),
        Err(missing_node_field(1, "worktree"))
    );
}

#[test]
fn test_node参照解決_委任先の欠落と成果なしと循環を絶対位置で拒否する() {
    // Given
    let mut workflow = composite_workflow();
    workflow.nodes.push(NodeDefinition {
        name: "delegator".into(),
        artifact: Some("result".into()),
        completion: crate::domain::workflow::NodeCompletion {
            delegate: Some(crate::domain::workflow::SessionDelegate {
                child: "writer".into(),
                when: crate::domain::workflow::Predicate::Ref("passed".into()),
                max_iterations: 1,
                inputs: vec![],
            }),
            ..Default::default()
        },
        ..Default::default()
    });
    workflow.nodes.push(NodeDefinition {
        name: "missing_contract".into(),
        artifact: Some("missing".into()),
        ..Default::default()
    });
    for (child, path, position) in [
        ("missing", "child.passed", 0),
        ("silent", "child.passed", 0),
        ("missing_contract", "child.passed", 0),
        ("delegator", "child.passed", 0),
        ("main", "child.delegator.child", 1),
    ] {
        workflow
            .nodes
            .iter_mut()
            .find(|node| node.name == "delegator")
            .unwrap()
            .completion
            .delegate
            .as_mut()
            .unwrap()
            .child = child.into();
        if child == "main" {
            let NodeKind::Sequence(sequence) = &mut workflow
                .nodes
                .iter_mut()
                .find(|node| node.name == "main")
                .unwrap()
                .kind
            else {
                panic!("sequence")
            };
            sequence.children = vec![ChildEntry::reference("delegator")];
        }
        // When
        let result = resolve_node_field_path(
            &workflow,
            workflow.node_by_name("delegator").unwrap(),
            &FieldPath::from_dotted(path).unwrap(),
        );
        // Then
        assert_eq!(
            result,
            Err(missing_node_field(
                position,
                if position == 0 { "child" } else { "delegator" }
            )),
            "{child}.{path}"
        );
    }
}
