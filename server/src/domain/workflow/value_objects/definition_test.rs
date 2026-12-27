use super::*;

#[test]
fn test_環境変数名_形式とengine予約prefixを検証する() {
    assert_eq!(
        EnvironmentVariableName::new("DOC_2").unwrap().as_str(),
        "DOC_2"
    );
    assert_eq!(
        EnvironmentVariableName::new("_DOC").unwrap().as_str(),
        "_DOC"
    );
    assert!(matches!(
        EnvironmentVariableName::new("2DOC"),
        Err(EnvironmentVariableNameError::Invalid(_))
    ));
    assert!(matches!(
        EnvironmentVariableName::new("DOC-NAME"),
        Err(EnvironmentVariableNameError::Invalid(_))
    ));
    assert!(matches!(
        EnvironmentVariableName::new("RELEASH_WORKTREE_PATH"),
        Err(EnvironmentVariableNameError::Reserved(_))
    ));
}

#[test]
fn test_inputパラメータ参照_パラメータと多段fieldを受理する() {
    let parameter = InputParameterRef::new("document").unwrap();
    assert_eq!(parameter.parameter(), "document");
    assert!(parameter.field_path().is_empty());

    let field = InputParameterRef::new("document.body.text").unwrap();
    assert_eq!(field.parameter(), "document");
    assert_eq!(field.field_path().segments(), ["body", "text"]);
    assert_eq!(field.as_string(), "document.body.text");
    assert!(InputParameterRef::new("document bad").is_err());
}

#[test]
fn test_session_permission_4値は文字列構築で同じ値を往復する() {
    let cases = [
        ("manual", SessionPermission::Manual),
        ("auto", SessionPermission::Auto),
        ("bypass", SessionPermission::Bypass),
        ("read-only", SessionPermission::ReadOnly),
    ];

    for (serialized, expected) in cases {
        assert_eq!(serialized.parse::<SessionPermission>().unwrap(), expected);
        assert_eq!(expected.as_str(), serialized);
    }
}

#[test]
fn test_session_permission_未知値とprovider固有値は文字列構築で拒否する() {
    for invalid in [
        "unknown",
        "acceptEdits",
        "danger-full-access",
        "workspace-write",
        "bypassPermissions",
        "plan",
    ] {
        assert!(invalid.parse::<SessionPermission>().is_err());
    }
}

#[test]
fn test_node_definition_facet参照を検出する() {
    let mut node = NodeDefinition::default();
    assert!(!node.has_facet_refs());
    if let Some(session) = node.session_mut() {
        session.facets.knowledge = vec!["releash-thread-cli".to_string()];
    }
    assert!(node.has_facet_refs());
}

#[test]
fn test_entry解決_mainを位置によらず検索し不在なら解決しない() {
    // Given
    for (names, index, entry) in [
        (vec!["helper", "main", "done"], Some(1), Some("main")),
        (vec!["helper"], None, None),
    ] {
        let workflow = WorkflowDefinitionContent {
            nodes: names
                .into_iter()
                .map(|name| NodeDefinition {
                    name: name.to_string(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        // When / Then
        assert_eq!(workflow.entry_index(), index);
        assert_eq!(workflow.entry_node().map(|n| n.name.as_str()), entry);
    }
}

#[test]
fn test_実効辺_rules省略は隣接辺で末尾は終端() {
    let sequence = SequenceSpec {
        entry: None,
        children: vec![
            ChildEntry::reference("first"),
            ChildEntry::reference("second"),
        ],
    };

    assert_eq!(
        sequence.effective_rules("first"),
        EffectiveRules::AdjacentNext("second")
    );
    assert_eq!(sequence.effective_rules("second"), EffectiveRules::Terminal);
    assert_eq!(
        sequence.effective_rules("unlisted"),
        EffectiveRules::Terminal
    );
}

#[test]
fn test_実効辺_明示rulesが隣接辺より優先され空rulesは終端() {
    let sequence = SequenceSpec {
        entry: None,
        children: vec![
            ChildEntry {
                name: "first".to_string(),
                inputs: Vec::new(),
                rules: Some(vec![Rule::Next("third".to_string())]),
            },
            ChildEntry {
                name: "second".to_string(),
                inputs: Vec::new(),
                rules: Some(Vec::new()),
            },
            ChildEntry::reference("third"),
        ],
    };

    assert_eq!(
        sequence.effective_rules("first"),
        EffectiveRules::Rules(&[Rule::Next("third".to_string())][..])
    );
    assert_eq!(
        sequence.effective_rules("second"),
        EffectiveRules::Rules(&[][..])
    );
}

#[test]
fn test_entry解決_sequenceのentry省略時はリスト先頭() {
    let sequence = SequenceSpec {
        entry: None,
        children: vec![
            ChildEntry::reference("first"),
            ChildEntry::reference("second"),
        ],
    };
    assert_eq!(sequence.entry_child_name(), Some("first"));

    let explicit = SequenceSpec {
        entry: Some("second".to_string()),
        ..sequence
    };
    assert_eq!(explicit.entry_child_name(), Some("second"));
}

#[test]
fn test_node名前空間_明示名と入れ子の自動生成名を同じ空間で一意にする() {
    // Given
    let mut namespace = NodeNamespace::default();

    // When / Then
    assert_eq!(namespace.register_explicit("prepare").unwrap(), "prepare");
    assert_eq!(namespace.register_explicit("worker").unwrap(), "worker");
    let inline = namespace.register_synthesized("main", 0).unwrap();
    assert_eq!(inline, "main#0");
    assert_eq!(
        namespace.register_synthesized(&inline, 1).unwrap(),
        "main#0#1"
    );
    assert!(namespace.contains("prepare"));
    assert!(namespace.contains("main#0"));
    assert_eq!(
        namespace.register("main#0"),
        Err(NodeNamespaceError::Duplicate("main#0".to_string()))
    );
}

#[test]
fn test_node名前空間_明示名では予約語を拒否する() {
    let mut namespace = NodeNamespace::default();

    assert_eq!(
        namespace.register_explicit("children"),
        Err(NodeNamespaceError::Reserved("children".to_string()))
    );
    assert!(!namespace.contains("children"));
    assert_eq!(
        namespace.register_explicit("artifact"),
        Err(NodeNamespaceError::Reserved("artifact".to_string()))
    );
    assert!(!namespace.contains("artifact"));
    assert!(namespace.register_explicit("output").is_ok());
    assert!(namespace.contains("output"));
}

#[test]
fn test_fanoutキー_itemsなしではエントリ名で相互解決する() {
    // Given
    let spec = FanoutSpec {
        children: vec![ChildEntry::reference("a"), ChildEntry::reference("b")],
        items: None,
    };

    for (child_index, name) in ["a", "b"].into_iter().enumerate() {
        // When
        let key = spec.artifact_keys().key(FanoutSlot {
            item_index: None,
            child_index,
        });
        let entry = spec.artifact_keys().child_index(name);

        // Then
        assert_eq!(key.as_deref(), Some(name));
        assert_eq!(entry, Some(child_index));
    }
    assert_eq!(spec.artifact_keys().child_index("unknown"), None);
    assert_eq!(spec.artifact_keys().child_index("0"), None);
}

#[test]
fn test_fanoutキー_itemsありでは単一と複数childrenをフラットな添字で相互解決する() {
    // Given
    for (names, keys) in [
        (vec!["a"], vec![vec!["0"], vec!["1"], vec!["2"]]),
        (
            vec!["a", "b"],
            vec![vec!["0", "1"], vec!["2", "3"], vec!["4", "5"]],
        ),
    ] {
        let spec = FanoutSpec {
            children: names.into_iter().map(ChildEntry::reference).collect(),
            items: Some(ItemsSource::Literal(vec![])),
        };
        for (item_index, row) in keys.into_iter().enumerate() {
            for (child_index, expected) in row.into_iter().enumerate() {
                // When
                let key = spec
                    .artifact_keys()
                    .key(FanoutSlot {
                        item_index: Some(item_index),
                        child_index,
                    })
                    .unwrap();
                let entry = spec.artifact_keys().child_index(&key);

                // Then
                assert_eq!(key, expected);
                assert_eq!(entry, Some(child_index));
            }
        }
    }
}

#[test]
fn test_fanoutキー_非正準な添字は解決しない() {
    // Given
    let spec = FanoutSpec {
        children: vec![ChildEntry::reference("a")],
        items: Some(ItemsSource::Literal(vec![])),
    };
    for key in [
        "007",
        "00",
        "+1",
        "1.0",
        " 1",
        "1 ",
        "-1",
        "",
        "a",
        "18446744073709551616",
    ] {
        // When
        let entry = spec.artifact_keys().child_index(key);

        // Then
        assert_eq!(entry, None, "{key}");
    }
}

#[test]
fn test_fanoutキー_空childrenと不正な座標は解決しない() {
    // Given
    for items in [None, Some(ItemsSource::Literal(vec![]))] {
        let spec = FanoutSpec {
            children: vec![],
            items,
        };

        // When / Then
        assert_eq!(
            spec.artifact_keys().key(FanoutSlot {
                item_index: Some(0),
                child_index: 0
            }),
            None
        );
        assert_eq!(spec.artifact_keys().child_index("0"), None);
    }
    let spec = FanoutSpec {
        children: vec![ChildEntry::reference("a"), ChildEntry::reference("b")],
        items: Some(ItemsSource::Literal(vec![])),
    };
    for slot in [
        FanoutSlot {
            item_index: None,
            child_index: 0,
        },
        FanoutSlot {
            item_index: Some(0),
            child_index: 2,
        },
        FanoutSlot {
            item_index: Some(usize::MAX),
            child_index: 0,
        },
    ] {
        // When / Then
        assert_eq!(spec.artifact_keys().key(slot), None);
    }
}

#[test]
fn test_completion要求_省略時は要求なしで承認要求だけが完了を保留する() {
    // Given
    for (completion, requires_approval) in [
        (NodeCompletion::default(), false),
        (NodeCompletion::require_approval(), true),
    ] {
        let node = NodeDefinition {
            completion: completion.clone(),
            ..Default::default()
        };
        // When / Then
        assert_eq!(completion.is_empty(), !requires_approval);
        assert_eq!(node.completion.requires_approval(), requires_approval);
    }
}

#[test]
fn test_session_lifetimeは指定できる値だけを受け付ける() {
    // Given
    for (name, lifetime) in [
        ("transient", SessionLifetime::Transient),
        ("singleton", SessionLifetime::Singleton),
    ] {
        // When
        let parsed = name.parse();
        assert_eq!(lifetime.as_str(), name);
        // Then
        assert_eq!(parsed, Ok(lifetime));
    }
    assert_eq!(
        "Singleton"
            .parse::<SessionLifetime>()
            .unwrap_err()
            .to_string(),
        "invalid session lifetime 'Singleton'; expected one of: transient, singleton"
    );
}

#[test]
fn test_名前空間_重複したラベルには登録済みの接尾辞を避けた名前を割り当てる() {
    // Given
    let mut names = NodeNamespace::default();
    names.register("work-2").unwrap();
    // When
    let first = names.register_distinct("work");
    let second = names.register_distinct("work");
    names.register_explicit("work-4").unwrap();
    let third = names.register_distinct("work");
    let duplicate = names.register("work-3");
    let explicit_duplicate = names.register_explicit("work-5");
    let children = names.register_distinct("children");
    // Then
    assert_eq!(first, "work");
    assert_eq!(second, "work-3");
    assert_eq!(third, "work-5");
    assert!(duplicate.is_err());
    assert!(explicit_duplicate.is_err());
    assert!(names.contains(&second));
    assert_eq!(children, "children");
}

#[test]
fn test_lookup_node_contract_top_level_fanout_childも探索する() {
    // Given
    let workflow = WorkflowDefinitionContent {
        name: "wf".to_string(),
        description: String::new(),
        schemas: BTreeMap::from([(
            "review".to_string(),
            SchemaDef::Object {
                properties: BTreeMap::from([(
                    "verdict".to_string(),
                    SchemaDef::String {
                        r#enum: Some(vec!["LGTM".to_string(), "FIX".to_string()]),
                    },
                )]),
                required: BTreeSet::from(["verdict".to_string()]),
            },
        )]),
        nodes: vec![
            NodeDefinition {
                name: "fanout".to_string(),
                kind: NodeKind::Fanout(FanoutSpec {
                    children: vec![crate::domain::workflow::ChildEntry::reference("child")],
                    items: None,
                }),
                ..Default::default()
            },
            NodeDefinition {
                name: "child".to_string(),
                kind: NodeKind::Session(SessionSpec {
                    facets: FacetRefs {
                        instruction: Some("review".to_string()),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
                artifact: Some("review".to_string()),
                ..Default::default()
            },
        ],
        entry: "fanout".to_string(),
    };
    // When / Then
    assert_eq!(
        workflow.node_by_name("child").unwrap().artifact.as_deref(),
        Some("review")
    );
}

#[test]
fn test_パラメータ配線_供給元参照のroot分解() {
    // Given — 供給元の参照
    // When
    let source = InputSourceRef::new("collect_inputs.spec_dir");
    // Then
    assert_eq!(source.root(), "collect_inputs");
    assert_eq!(source.raw(), "collect_inputs.spec_dir");
    assert_eq!(source.field_path(), Some(FieldPath::new(["spec_dir"])));
}
