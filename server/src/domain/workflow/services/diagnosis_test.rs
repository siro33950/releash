use super::*;
use crate::domain::workflow::value_objects::diagnostic::{DiagnosticPrompt, Severity};
use crate::domain::workflow::{
    services::prompt_loading::PromptLocations, DefinitionOrigins, DiagnosticsDirectory,
    NodeDefinition, NodeKind, ParsedDefinition, PromptFile, PromptKind, PromptPath, SessionPrompts,
    SessionSpec, WorkflowDefinitionContent, WorkflowDirectory,
};

#[test]
fn test_指示の診断_波括弧を許し同梱情報に種類とファイルを付ける() {
    // Given
    let origins = DefinitionOrigins::new(WorkflowDirectory::new("/user".into()), "/builtin".into());
    let [user, builtin]: [_; 2] = origins.directories().try_into().unwrap();
    let catalog = WorkflowCatalog::new(vec![user.child("sample.yml").unwrap()]);
    let path = PromptPath::new("prompts/policies/coding.md").unwrap();
    let file = builtin.prompt(&path);
    let definitions = [WorkflowDefinition::restore(
        catalog.get("sample").unwrap().clone(),
        |_| ParsedDefinition::Valid {
            content: WorkflowDefinitionContent {
                name: "sample".into(),
                nodes: vec![NodeDefinition {
                    name: "main".into(),
                    kind: NodeKind::Session {
                        spec: SessionSpec {
                            prompts: SessionPrompts {
                                user: vec![path.as_str().into()],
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
        },
    )];
    let prompts = PromptLocations::new(&origins, vec![(path, [file.origin()].into())])
        .resolve(vec![PromptFile::restore(
            file.clone(),
            "{{spec..b}}".into(),
        )])
        .unwrap();

    // When
    let result = report(
        &WorkflowDiagnosticsTarget::AppliedConfigDirectory,
        &origins,
        false,
        &catalog,
        &definitions,
        &prompts,
    );

    // Then
    let expected = DiagnosticPrompt {
        kind: PromptKind::User,
        path: "prompts/policies/coding.md".into(),
    };
    assert!(!result
        .items
        .iter()
        .any(|item| item.severity() == Severity::Error));
    {
        let (code, severity) = ("WFI002", Severity::Info);
        let item = result
            .items
            .iter()
            .find(|item| item.code() == code)
            .expect(code);
        assert_eq!(item.severity(), severity);
        assert_eq!(item.prompt.as_ref(), Some(&expected));
        assert_eq!(item.file.as_ref(), Some(&file));
    }
}

#[test]
fn test_診断対象_隠れた同梱定義の重複はアプリだけで数える() {
    // Given
    let origins = DefinitionOrigins::new(WorkflowDirectory::new("/user".into()), "/builtin".into());
    let [user, builtin]: [_; 2] = origins.directories().try_into().unwrap();
    let catalog = WorkflowCatalog::new(vec![
        user.child("sample.yml").unwrap(),
        builtin.child("sample.yml").unwrap(),
        builtin.child("sample.lua").unwrap(),
    ]);
    let definitions = [WorkflowDefinition::restore(
        catalog.get("sample").unwrap().clone(),
        |_| ParsedDefinition::Valid {
            content: WorkflowDefinitionContent {
                name: "sample".into(),
                ..Default::default()
            },
            node_spans: Default::default(),
        },
    )];
    let prompts = PromptLocations::new(&origins, vec![])
        .resolve(vec![])
        .unwrap();
    // When
    let applied = report(
        &WorkflowDiagnosticsTarget::AppliedConfigDirectory,
        &origins,
        false,
        &catalog,
        &definitions,
        &prompts,
    );
    let specified = report(
        &WorkflowDiagnosticsTarget::Directory(DiagnosticsDirectory::new("/user".into()).unwrap()),
        &origins,
        false,
        &catalog,
        &definitions,
        &prompts,
    );
    // Then
    for result in [&applied, &specified] {
        assert_eq!(result.workflows.len(), 2);
        assert_eq!(result.workflows[1].hidden_by, result.workflows[0].files);
        assert_eq!(result.workflows[0].summary.error_count, 0);
    }
    assert_eq!(applied.workflows[1].summary.error_count, 2);
    assert_eq!(applied.total().error_count, 2);
    assert_eq!(specified.workflows[1].summary.error_count, 0);
    assert!(specified.items.is_empty());
}

#[test]
fn test_信用の診断_読まない層があるときだけ理由を示す() {
    use crate::domain::workflow::{ManagedWorktree, RepositoryTrust as Trust};
    // Given
    let base = DefinitionOrigins::new(WorkflowDirectory::new("/user".into()), "/builtin".into());
    for (trust, present, infos) in [
        (Trust::Undecided, true, 1),
        (Trust::Declined, true, 1),
        (Trust::Trusted, true, 0),
        (Trust::Undecided, false, 0),
    ] {
        let tree = ManagedWorktree::new("/wt".into(), "/repo".into(), trust);
        let origins = base.for_worktree(&tree);
        let prompts = PromptLocations::new(&origins, vec![])
            .resolve(vec![])
            .unwrap();
        // When
        let result = report(
            &WorkflowDiagnosticsTarget::Worktree("/wt".into()),
            &origins,
            present,
            &WorkflowCatalog::new(vec![]),
            &[],
            &prompts,
        );
        // Then
        assert_eq!(result.total().info_count, infos);
        if infos == 1 {
            assert_eq!(result.items[0].code(), "WFI001");
            assert_eq!(result.items[0].message,"リポジトリ '/repo' を信用していないため、'/wt/.releash' の定義と prompts のファイルを読んでいません");
        }
    }
}
