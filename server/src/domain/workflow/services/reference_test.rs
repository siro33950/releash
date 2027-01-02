use super::*;
use crate::domain::workflow::entities::workflow_execution::test_helpers::definition_fixture as fixture;

use crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id;
use crate::domain::workflow::ResolvedInputSource;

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
                            crate::domain::workflow::SequenceChild {
                                approval: false,
                                isolated: false,
                                name: "nested".into(),
                                inputs: vec![],
                                lifetime: None,
                                loop_guard: None,
                                next: crate::domain::workflow::Next::To(
                                    crate::domain::workflow::Target::Node("silent".into()),
                                ),
                            },
                            crate::domain::workflow::SequenceChild {
                                approval: false,
                                isolated: false,
                                name: "silent".into(),
                                inputs: vec![],
                                lifetime: None,
                                loop_guard: None,
                                next: crate::domain::workflow::Next::To(
                                    crate::domain::workflow::Target::Node("fan".into()),
                                ),
                            },
                            crate::domain::workflow::SequenceChild {
                                approval: false,
                                isolated: false,
                                name: "fan".into(),
                                inputs: vec![],
                                lifetime: None,
                                loop_guard: None,
                                next: crate::domain::workflow::Next::To(
                                    crate::domain::workflow::Target::Node("indexed".into()),
                                ),
                            },
                            crate::domain::workflow::SequenceChild {
                                approval: false,
                                isolated: false,
                                name: "indexed".into(),
                                inputs: vec![],
                                lifetime: None,
                                loop_guard: None,
                                next: crate::domain::workflow::Next::To(
                                    crate::domain::workflow::Target::Node("command_leaf".into()),
                                ),
                            },
                            crate::domain::workflow::SequenceChild {
                                approval: false,
                                isolated: false,
                                name: "command_leaf".into(),
                                inputs: vec![],
                                lifetime: None,
                                loop_guard: None,
                                next: crate::domain::workflow::Next::To(
                                    crate::domain::workflow::Target::Exit,
                                ),
                            },
                        ],
                    ),
                    fixture::sequence(
                        "nested",
                        vec![crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "fan".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Exit,
                            ),
                        }],
                    ),
                    fixture::fanout(
                        "fan",
                        vec![
                            crate::domain::workflow::FanoutChild::reference("writer"),
                            crate::domain::workflow::FanoutChild::reference("silent"),
                        ],
                    ),
                    fixture::fanout(
                        "indexed",
                        vec![
                            crate::domain::workflow::FanoutChild {
                                each: Some(crate::domain::workflow::ValueRef::new("list")),
                                ..crate::domain::workflow::FanoutChild::reference("writer")
                            },
                            crate::domain::workflow::FanoutChild {
                                each: Some(crate::domain::workflow::ValueRef::new("list")),
                                ..crate::domain::workflow::FanoutChild::reference("command_leaf")
                            },
                        ],
                    ),
                    fixture::with_artifact(fixture::codex_session("writer"), "result"),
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
        ("indexed", "writer.0.passed"),
        ("indexed", "writer.2.passed"),
        ("indexed", "command_leaf.1.ok"),
        ("indexed", "command_leaf.99.ok"),
        ("main", "fan.writer.passed"),
        ("main", "nested.fan.writer.outer.passed"),
        ("main", "command_leaf.ok"),
    ] {
        // When
        let resolved = resolve_node_field_path(
            &workflow,
            workflow.node_by_name(name).unwrap(),
            false,
            &FieldPath::new(path.split('.')),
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
            resolve_node_field_path(
                &workflow,
                workflow.node_by_name("main").unwrap(),
                false,
                &path
            ),
            Ok(ResolvedNodeField::Map)
        );
    }
    for path in ["writer", "writer.optional"] {
        // When
        let resolved = resolve_node_field_path(
            &workflow,
            workflow.node_by_name("fan").unwrap(),
            false,
            &FieldPath::new(path.split('.')),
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
    assert!(node_has_artifact(
        workflow.node_by_name("fan").unwrap(),
        false
    ));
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
            false,
            &FieldPath::new(path.split('.')),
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
                fixture::sequence(
                    "main",
                    vec![SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "part".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: Next::To(Target::Exit),
                    }],
                ),
                fixture::fanout(
                    "part",
                    vec![crate::domain::workflow::FanoutChild::reference("main")],
                ),
            ],
        )
    };

    // When
    let result = resolve_node_field_path(
        &workflow,
        workflow.node_by_name("main").unwrap(),
        false,
        &FieldPath::new(["part", "main", "part"]),
    );
    let errors = crate::domain::workflow::services::validation::validate_all(&workflow);

    // Then
    assert_eq!(
        result,
        Err(NodeFieldPathError::Segment(
            contract_schema::FieldPathResolutionError {
                position: 1,
                segment: "main".into(),
                kind: contract_schema::FieldPathResolutionErrorKind::MissingProperty,
            }
        ))
    );
    assert!(errors.iter().any(
        |error| error.kind == crate::domain::workflow::DefinitionErrorKind::UnresolvedReference
    ));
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
                    fixture::with_artifact(fixture::command("main", "check"), "text"),
                    fixture::codex_session("silent"),
                    fixture::with_artifact(fixture::codex_session("missing"), "missing"),
                ],
            )
        }
    };

    // When / Then
    assert_eq!(
        resolve_node_field_path(
            &workflow,
            workflow.node_by_name("main").unwrap(),
            false,
            &FieldPath::new(["passed"])
        ),
        Err(NodeFieldPathError::ArtifactNotObject)
    );
    for name in ["silent", "missing"] {
        assert_eq!(
            resolve_node_field_path(
                &workflow,
                workflow.node_by_name(name).unwrap(),
                false,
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
                    fixture::sequence(
                        "main",
                        vec![crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "part".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Exit,
                            ),
                        }],
                    ),
                    fixture::sequence(
                        "part",
                        vec![crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "bad".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Exit,
                            ),
                        }],
                    ),
                    fixture::with_artifact(fixture::command("bad", "check"), "text"),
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
            false,
            &FieldPath::new(path.split('.')),
        );

        // Then
        assert_eq!(result, Err(expected), "{name}.{path}");
    }
}

#[test]
fn test_node参照解決_訪問済み集合は要求されたpathごとに閉じる() {
    // Given
    let workflow: WorkflowDefinitionContent = {
        fixture::workflow(
            "shared-schema",
            vec![
                fixture::sequence(
                    "main",
                    vec![
                        crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "left".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Node("right".into()),
                            ),
                        },
                        crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "right".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Exit,
                            ),
                        },
                    ],
                ),
                fixture::sequence(
                    "left",
                    vec![crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "shared".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Exit,
                        ),
                    }],
                ),
                fixture::sequence(
                    "right",
                    vec![crate::domain::workflow::SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "shared".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: crate::domain::workflow::Next::To(
                            crate::domain::workflow::Target::Exit,
                        ),
                    }],
                ),
                fixture::command("shared", "check"),
            ],
        )
    };
    for side in ["left", "right"] {
        // When
        let result = resolve_node_field_path(
            &workflow,
            workflow.node_by_name("main").unwrap(),
            false,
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
                    vec![crate::domain::workflow::FanoutChild {
                        each: Some(crate::domain::workflow::ValueRef::new("list")),
                        ..crate::domain::workflow::FanoutChild::reference("seq")
                    }],
                ),
                fixture::sequence(
                    "seq",
                    vec![SequenceChild {
                        approval: false,
                        isolated: false,
                        name: "fan".into(),
                        inputs: vec![],
                        lifetime: None,
                        loop_guard: None,
                        next: Next::To(Target::Exit),
                    }],
                ),
                fixture::fanout(
                    "fan",
                    vec![
                        crate::domain::workflow::FanoutChild::reference("leaf"),
                        crate::domain::workflow::FanoutChild::reference("missing"),
                    ],
                ),
                fixture::command("leaf", "check"),
                fixture::with_artifact(fixture::codex_session("missing"), "unknown"),
            ],
        )
    };
    let node = workflow.node_by_name("main").unwrap();

    // When
    let resolved = resolve_node_field_path(
        &workflow,
        node,
        false,
        &FieldPath::new(["seq", "0", "fan", "leaf", "ok"]),
    );
    let missing = resolve_node_field_path(
        &workflow,
        node,
        false,
        &FieldPath::new(["seq", "0", "fan", "missing", "passed"]),
    );

    // Then
    assert_eq!(
        resolved,
        Ok(ResolvedNodeField::Leaf {
            schema: SchemaDef::Boolean,
            required: true
        })
    );
    assert_eq!(
        missing,
        Err(NodeFieldPathError::Segment(
            contract_schema::FieldPathResolutionError {
                position: 3,
                segment: "missing".into(),
                kind: contract_schema::FieldPathResolutionErrorKind::MissingProperty,
            }
        ))
    );
}
pub(crate) mod tests {
    use super::super::*;
    use super::{new_definition_id, ResolvedInputSource};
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

        assert_eq!(
            resolved[&EnvironmentVariableName::new("DOC").unwrap()],
            "{{ untouched }}; `still data`\n$HOME"
        );
        assert_eq!(
            resolved[&EnvironmentVariableName::new("META").unwrap()],
            r#"{"count":2,"ready":true}"#
        );
        assert_eq!(
            resolved[&EnvironmentVariableName::new("COUNT").unwrap()],
            "2"
        );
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
    fn test_束縛解決_sequenceは兄弟とrequestを解決する() {
        let producer = new_definition_id();
        let entry = ResolvedSequenceChild {
            placement: Default::default(),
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
            next: crate::domain::workflow::ResolvedNext::To(
                crate::domain::workflow::ResolvedTarget::Exit,
            ),
            loop_guard: None,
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
        let entry = crate::domain::workflow::ResolvedFanoutChild {
            options: Default::default(),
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
            each: None,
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
        let producer = new_definition_id();
        let entry = crate::domain::workflow::ResolvedFanoutChild {
            options: Default::default(),
            node: new_definition_id(),
            name: "worker".to_string(),
            inputs: vec![(
                "spec".to_string(),
                ResolvedInputSource::NodeArtifact {
                    node: producer.clone(),
                    field_path: FieldPath::default(),
                },
            )],
            each: None,
        };

        let bindings = resolve_fanout_child_bindings(Some(&entry), &HashMap::new(), None, None);

        assert!(bindings.is_empty());
    }

    #[test]
    fn test_束縛解決_解決できない供給元は束縛から除かれる() {
        let entry = ResolvedSequenceChild {
            placement: Default::default(),
            node: new_definition_id(),
            name: "consume".to_string(),
            inputs: vec![(
                "spec".to_string(),
                ResolvedInputSource::NodeArtifact {
                    node: new_definition_id(),
                    field_path: FieldPath::default(),
                },
            )],
            next: crate::domain::workflow::ResolvedNext::To(
                crate::domain::workflow::ResolvedTarget::Exit,
            ),
            loop_guard: None,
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
    use super::{new_definition_id, ResolvedInputSource};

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
        let entry = ResolvedSequenceChild {
            placement: Default::default(),
            node: new_definition_id(),
            name: "consume".to_string(),
            inputs: vec![(
                "value".to_string(),
                ResolvedInputSource::NodeArtifact {
                    node: producer.clone(),
                    field_path: FieldPath::new(["outer", "leaf"]),
                },
            )],
            next: crate::domain::workflow::ResolvedNext::To(
                crate::domain::workflow::ResolvedTarget::Exit,
            ),
            loop_guard: None,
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
            [(
                EnvironmentVariableName::new("VALUE").unwrap(),
                r#"{"ok":true}"#.to_string()
            )]
            .into()
        );
    }

    #[test]
    fn test_実行時path解決_多段の未解決配線は束縛から除く() {
        // Given
        let producer = new_definition_id();
        let entry = ResolvedSequenceChild {
            placement: Default::default(),
            node: new_definition_id(),
            name: "consume".to_string(),
            inputs: vec![(
                "value".to_string(),
                ResolvedInputSource::NodeArtifact {
                    node: producer.clone(),
                    field_path: FieldPath::new(["outer", "missing"]),
                },
            )],
            next: crate::domain::workflow::ResolvedNext::To(
                crate::domain::workflow::ResolvedTarget::Exit,
            ),
            loop_guard: None,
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
        let entry = crate::domain::workflow::ResolvedFanoutChild {
            options: Default::default(),
            node: new_definition_id(),
            name: "worker".to_string(),
            inputs: vec![(
                "value".to_string(),
                ResolvedInputSource::ParentParameter {
                    parameter: "context".into(),
                    field_path: FieldPath::new(["outer", "leaf"]),
                },
            )],
            each: None,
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
        let bindings = resolve_fanout_child_bindings(Some(&entry), &parameters, None, None);

        // Then
        assert_eq!(
            bindings,
            vec![(
                "value".to_string(),
                WorkflowValue::String("resolved".into())
            )]
        );
    }
}
