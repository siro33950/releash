use super::*;
use crate::domain::workflow::value_objects::diagnostic::DiagnosticStage;
use crate::domain::workflow::{
    services::prompt_loading::PromptLocations, DefinitionOrigins, WorkflowCatalog,
    WorkflowDirectory,
};

#[test]
fn test_定義の復元_重複と不正な名前を解釈せず起動時も同じ診断を返す() {
    // Given
    let origins = DefinitionOrigins::new(WorkflowDirectory::new("/user".into()), "/builtin".into());
    let [user, _]: [_; 2] = origins.directories().try_into().unwrap();
    let catalog = WorkflowCatalog::new(
        ["bad name.yml", "dup.yml", "dup.lua"]
            .map(|name| user.child(name).unwrap())
            .into(),
    );
    let prompts = PromptLocations::new(&origins, vec![])
        .resolve(vec![])
        .unwrap();
    for entry in catalog.entries() {
        // When
        let definition = WorkflowDefinition::restore(entry.clone(), |_| panic!("invalid entry"));
        // Then
        assert_eq!(
            definition.startable_content(&prompts),
            Err(WorkflowError::Diagnostics(entry.diagnostics()))
        );
        assert_eq!(definition.diagnostics(&prompts), entry.diagnostics());
        assert_eq!(
            definition.editor_paths().is_ok(),
            entry.name() == "bad name"
        );
    }
}

#[test]
fn test_定義の復元_不正な利用者定義と読めない同梱定義の失敗を保つ() {
    // Given
    let origins = DefinitionOrigins::new(WorkflowDirectory::new("/user".into()), "/builtin".into());
    let [user, builtin]: [_; 2] = origins.directories().try_into().unwrap();
    let file = user.child("simple.yml").unwrap();
    let catalog = WorkflowCatalog::new(vec![file.clone(), builtin.child("simple.lua").unwrap()]);
    let prompts = PromptLocations::new(&origins, vec![])
        .resolve(vec![])
        .unwrap();
    // When
    let selected = WorkflowDefinition::restore(catalog.get("simple").unwrap().clone(), |_| {
        ParsedDefinition::Invalid(vec![DiagnosticItem {
            kind: DefinitionErrorKind::UnknownField.into(),
            span: None,
            message: "unknown field".into(),
            workflow_name: None,
            node_name: None,
            prompt: None,
            field: None,
            file: None,
        }])
    });
    let hidden = WorkflowDefinition::restore(catalog.entries()[1].clone(), |_| {
        ParsedDefinition::Invalid(vec![DiagnosticItem {
            kind: DiagnosticKind::Syntax,
            span: None,
            message: "ワークフロー 'simple' の読み込みに失敗: read failed".into(),
            workflow_name: None,
            node_name: None,
            prompt: None,
            field: None,
            file: None,
        }])
    });
    // Then
    let items = selected.diagnostics(&prompts);
    assert_eq!(items[0].workflow_name.as_deref(), Some("simple"));
    assert_eq!(items[0].file.as_ref(), Some(&file));
    assert_eq!(
        selected.startable_content(&prompts),
        Err(WorkflowError::Diagnostics(items))
    );
    let items = hidden.diagnostics(&prompts);
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].code(), "WFI000");
    assert_eq!(items[1].code(), "WFS001");
    assert_eq!(items[1].severity(), Severity::Error);
    assert_eq!(items[1].stage(), DiagnosticStage::ParseShape);
    assert_eq!(items[1].workflow_name.as_deref(), Some("simple"));
    assert_eq!(items[1].file, Some(builtin.child("simple.lua").unwrap()));
    assert_eq!(
        items[1].message,
        "ワークフロー 'simple' の読み込みに失敗: read failed"
    );
    assert!(matches!(
        hidden.startable_content(&prompts),
        Err(WorkflowError::Diagnostics(errors)) if errors==items[1..]
    ));
    assert!(matches!(
        hidden.editor_paths(),
        Err(WorkflowError::Validation(_))
    ));
}

#[test]
fn test_実行中_同名でも隠れた定義と別名の定義には印を付けない() {
    // Given
    use crate::domain::workflow::ExecutionStatus;
    let [user, builtin]: [_; 2] =
        DefinitionOrigins::new(WorkflowDirectory::new("/user".into()), "/builtin".into())
            .directories()
            .try_into()
            .unwrap();
    let catalog = WorkflowCatalog::new(vec![
        user.child("wf.yml").unwrap(),
        builtin.child("wf.yml").unwrap(),
        user.child("other.yml").unwrap(),
    ]);
    let executions = vec![WorkflowExecutionSummary {
        execution_id: "00000000-0000-4000-8000-000000000001".into(),
        workflow_name: "wf".into(),
        status: ExecutionStatus::Running,
        worktree_path: "/repo".into(),
        current_node: None,
        started_at: 1.0,
        updated_at: 1.0,
        completed_at: None,
        total_token_usage: Default::default(),
    }];

    for entry in catalog.entries() {
        let definition = WorkflowDefinition::restore(entry.clone(), |_| ParsedDefinition::Valid {
            content: WorkflowDefinitionContent {
                name: entry.name().into(),
                ..Default::default()
            },
            node_spans: Default::default(),
        });
        // When
        let running = definition.is_running(&executions);
        // Then
        assert_eq!(
            running,
            entry.name() == "wf" && entry.origin() == DefinitionOrigin::User
        );
    }
}

#[test]
fn test_起動判定_本文の波括弧を許し欠損は定義ファイル付きで拒む() {
    // Given
    use crate::domain::workflow::{
        NodeDefinition, NodeKind, PromptFile, SessionPrompts, SessionSpec,
    };
    let origins = DefinitionOrigins::new(WorkflowDirectory::new("/user".into()), "/builtin".into());
    let [user, _]: [_; 2] = origins.directories().try_into().unwrap();
    let file = user.child("wf.yml").unwrap();
    let catalog = WorkflowCatalog::new(vec![file.clone()]);
    let definition =
        WorkflowDefinition::restore(catalog.entries()[0].clone(), |_| ParsedDefinition::Valid {
            content: WorkflowDefinitionContent {
                name: "wf".into(),
                nodes: vec![NodeDefinition {
                    name: "main".into(),
                    kind: NodeKind::Session {
                        spec: SessionSpec {
                            prompts: SessionPrompts {
                                user: vec!["review".into()],
                                ..Default::default()
                            },
                            ..Default::default()
                        },
                        artifact: None,
                    },
                    ..Default::default()
                }],
                ..Default::default()
            },
            node_spans: Default::default(),
        });
    let path = PromptPath::new("review").unwrap();
    let prompt = PromptFile::restore(user.prompt(&path), "{{ unknown }}".into());
    let invalid = PromptLocations::new(&origins, vec![(path, [DefinitionOrigin::User].into())])
        .resolve(vec![prompt])
        .unwrap();
    let missing = PromptLocations::new(&origins, vec![])
        .resolve(vec![])
        .unwrap();
    assert!(definition.startable_content(&invalid).is_ok());
    let prompts = missing;
    let code = "WFR001";
    {
        // When
        let result = definition.startable_content(&prompts);
        // Then
        let WorkflowError::Diagnostics(items) = result.unwrap_err() else {
            panic!("expected diagnostics")
        };
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].code(), code);
        assert_eq!(items[0].file.as_ref(), Some(&file));
    }
}

mod prompts {
    use super::*;
    use crate::domain::workflow::{
        services::test_helpers::prompts::{origins, workflow_with_shared_prompts},
        NodeDefinition, NodeKind, PromptFile, PromptKind, SessionPrompts, SessionSpec,
    };

    fn review_content() -> WorkflowDefinitionContent {
        WorkflowDefinitionContent {
            name: "wf".into(),
            nodes: vec![NodeDefinition {
                name: "main".into(),
                kind: NodeKind::Session {
                    spec: SessionSpec {
                        prompts: SessionPrompts {
                            user: vec!["../file".into()],
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    artifact: None,
                },
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    fn review_definition() -> WorkflowDefinition {
        let file = origins().directories()[0].child("wf.yml").unwrap();
        let entry = WorkflowCatalog::new(vec![file]).entries()[0].clone();
        let span = DiagnosticSpan {
            source: Some("wf.yml".into()),
            start_line: 1,
            start_col: 1,
            end_line: 1,
            end_col: 10,
        };
        WorkflowDefinition::restore(entry, |_| ParsedDefinition::Valid {
            content: review_content(),
            node_spans: [("main".into(), span)].into(),
        })
    }

    fn resolved(path: &str, content: &str) -> ResolvedPrompts {
        let path = PromptPath::new(path).unwrap();
        let file = origins().directories()[0].prompt(&path);
        PromptLocations::new(&origins(), vec![(path, [file.origin()].into())])
            .resolve(vec![PromptFile::restore(file, content.into())])
            .unwrap()
    }

    #[test]
    fn test_promptの診断_層の外を指す指定をファイルと位置付きで拒む() {
        // Given
        let definition = review_definition();
        let prompts = resolved("review", "本文");
        // When
        let diagnostics = definition.diagnostics(&prompts);
        // Then
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].code(), "WFS004");
        assert!(diagnostics[0].file.is_some());
        assert!(diagnostics[0].span.is_some());
        assert_eq!(
            definition.startable_content(&prompts).unwrap_err(),
            WorkflowError::Diagnostics(diagnostics)
        );
    }
    #[test]
    fn test_参照検査_欠損した種類と参照元を定義順に返す() {
        // Given
        let workflow = workflow_with_shared_prompts();
        // When
        let file = origins().directories()[0].child("wf.yml").unwrap();
        let entry = crate::domain::workflow::WorkflowCatalog::new(vec![file]).entries()[0].clone();
        let definition = WorkflowDefinition::restore(entry, |_| {
            crate::domain::workflow::ParsedDefinition::Valid {
                content: workflow,
                node_spans: Default::default(),
            }
        });
        let errors = definition.diagnostics(&resolved("ok", "本文"));
        // Then
        assert_eq!(
            errors
                .iter()
                .map(|e| (
                    e.node_name.as_deref().unwrap(),
                    e.prompt.as_ref().unwrap().kind,
                    e.prompt.as_ref().unwrap().path.as_str()
                ))
                .collect::<Vec<_>>(),
            [
                ("first", PromptKind::System, "p"),
                ("first", PromptKind::User, "k"),
                ("first", PromptKind::User, "i"),
                ("second", PromptKind::System, "p"),
                ("second", PromptKind::User, "k"),
                ("second", PromptKind::User, "i")
            ]
        );
        assert_eq!(errors[0].code(), "WFR001");
        assert_eq!(
            errors[0].message,
            "node 'first' の prompts の system に書いたファイル 'p' が、どの層にもありません"
        );
    }
}
