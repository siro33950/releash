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
    assert!(parameter.field_path().segments().is_empty());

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
fn test_node_definition_prompt参照を検出する() {
    let mut node = NodeDefinition::default();
    assert!(!node.session().is_some_and(|s| !s.prompts.user.is_empty()));
    if let Some(session) = node.session_mut() {
        session.prompts.user = vec!["releash-thread-cli".to_string()];
    }
    assert!(node.session().is_some_and(|s| !s.prompts.user.is_empty()));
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
fn test_名前の規則_宣言位置ごとの予約語を識別子の誤りと区別する() {
    // Given
    for site in [
        NameSite::Node,
        NameSite::InputParameter,
        NameSite::Workflow,
        NameSite::Contract,
        NameSite::FieldPathSegment,
        NameSite::ContractProperty,
    ] {
        // When / Then
        for invalid in ["", "-a", "_a", "x.y", "字", "a b"] {
            assert_eq!(site.check(invalid), Err(NameViolation::NotIdentifier))
        }
        for valid in ["1", "1-a_b", "run", "check", "default", "system"] {
            assert_eq!(site.check(valid), Ok(()))
        }
        assert_eq!(site.check("exit").is_err(), site == NameSite::Node);
        assert_eq!(
            site.check("item").is_err(),
            site == NameSite::InputParameter
        );
        assert_eq!(
            site.check("request").is_err(),
            matches!(
                site,
                NameSite::Node | NameSite::InputParameter | NameSite::Contract
            )
        );
    }
    for name in [
        "sequence",
        "command",
        "session",
        "fanout",
        "artifact",
        "approval",
        "isolated",
        "children",
        "input",
        "inputs",
        "each",
        "next",
        "loop_guard",
        "request",
        "worktree",
    ] {
        assert_eq!(NameSite::Node.check(name), Err(NameViolation::Reserved))
    }
}

#[test]
fn test_fanoutキー_通常の子と反復する子と空配列の子をまとめて不正な座標を拒む() {
    // Given
    use crate::domain::workflow::WorkflowValue as V;
    let keys = FanoutArtifactKeys::new([("a", false), ("b", true), ("c", true)].into_iter());
    let slot = |child_index, item_index| FanoutSlot {
        child_index,
        item_index,
    };
    // When
    let result = keys.assemble(
        [
            (slot(0, None), Some(V::Boolean(true))),
            (slot(1, Some(0)), None),
        ]
        .into_iter(),
    );
    // Then
    assert_eq!(
        result,
        Some(V::Object(
            [
                ("a".into(), V::Boolean(true)),
                ("b".into(), V::Object([("0".into(), V::Null)].into())),
                ("c".into(), V::Object(Default::default()))
            ]
            .into()
        ))
    );
    assert_eq!(keys.child_index("b"), Some(1));
    assert_eq!(keys.expands(1), Some(true));
    assert_eq!(keys.child_index("0"), None);
    for bad in [slot(0, Some(0)), slot(1, None), slot(3, None)] {
        assert_eq!(keys.assemble([(bad, None)].into_iter()), None)
    }
}
#[test]
fn test_会話の範囲_指定できる値だけを受け付ける() {
    // Given
    for (name, lifetime) in [
        ("transient", SessionLifetime::Transient),
        ("scoped", SessionLifetime::Scoped),
        ("singleton", SessionLifetime::Singleton),
    ] {
        // When
        let parsed = name.parse();
        // Then
        assert_eq!(lifetime.as_str(), name);
        assert_eq!(parsed, Ok(lifetime));
    }
    assert_eq!(
        "Singleton"
            .parse::<SessionLifetime>()
            .unwrap_err()
            .to_string(),
        "invalid session lifetime 'Singleton'; expected one of: transient, scoped, singleton"
    );
}

#[test]
fn test_会話の範囲_scopedとsingletonだけが会話を引き継ぐ() {
    // Given
    for (lifetime, expected) in [
        (SessionLifetime::Transient, false),
        (SessionLifetime::Scoped, true),
        (SessionLifetime::Singleton, true),
    ] {
        // When
        let actual = lifetime.reuses_conversation();
        // Then
        assert_eq!(actual, expected, "{lifetime}");
    }
}

#[test]
fn test_名前空間_重複したラベルには登録済みの接尾辞を避けた名前を割り当てる() {
    // Given
    let mut names = NodeNamespace::default();
    names.register_distinct("work-2");
    // When
    let first = names.register_distinct("work");
    let second = names.register_distinct("work");
    names.register_distinct("work-4");
    let third = names.register_distinct("work");
    let duplicate = names.register_distinct("work-3");
    let explicit_duplicate = names.register_distinct("work-5");
    let children = names.register_distinct("children");
    // Then
    assert_eq!(first, "work");
    assert_eq!(second, "work-3");
    assert_eq!(third, "work-5");
    assert_eq!(duplicate, "work-3-2");
    assert_eq!(explicit_duplicate, "work-5-2");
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
                    children: vec![crate::domain::workflow::FanoutChild::reference("child")],
                }),
                ..Default::default()
            },
            NodeDefinition {
                name: "child".to_string(),
                kind: NodeKind::Session {
                    spec: SessionSpec {
                        prompts: SessionPrompts {
                            user: vec!["review".to_string()],
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    artifact: Some("review".to_string()),
                },
                ..Default::default()
            },
        ],
        entry: "fanout".to_string(),
    };
    // When / Then
    assert_eq!(
        workflow.node_by_name("child").unwrap().artifact(),
        Some("review")
    );
}

#[test]
fn test_パラメータ配線_供給元参照のroot分解() {
    // Given — 供給元の参照
    // When
    let source = ValueRef::new("collect_inputs.spec_dir");
    // Then
    assert_eq!(source.root(), "collect_inputs");
    assert_eq!(source.raw(), "collect_inputs.spec_dir");
    assert_eq!(source.field_path(), Some(FieldPath::new(["spec_dir"])));
}
