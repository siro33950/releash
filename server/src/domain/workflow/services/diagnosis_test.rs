use super::*;
use crate::domain::workflow::value_objects::diagnostic::{DiagnosticFacet, Severity};
use crate::domain::workflow::{
    services::facet_loading::FacetLocations, DefinitionOrigins, DiagnosticsDirectory, Facet,
    FacetKind, FacetPath, FacetRefs, NodeDefinition, NodeKind, ParsedDefinition, SessionSpec,
    WorkflowDefinitionContent, WorkflowDirectory,
};

#[test]
fn test_ファセット診断_同梱情報と不正な変数の診断に参照欄の種類と対象ファイルを付ける() {
    // Given
    let origins = DefinitionOrigins::new(WorkflowDirectory::new("/user".into()), "/builtin".into());
    let [user, builtin]: [_; 2] = origins.directories().try_into().unwrap();
    let catalog = WorkflowCatalog::new(vec![user.child("sample.yml").unwrap()]);
    let path = FacetPath::new("facets/policies/coding.md").unwrap();
    let file = builtin.facet(&path);
    let definitions = [WorkflowDefinition::restore(
        catalog.get("sample").unwrap().clone(),
        |_| ParsedDefinition::Valid {
            content: WorkflowDefinitionContent {
                name: "sample".into(),
                nodes: vec![NodeDefinition {
                    name: "main".into(),
                    kind: NodeKind::Session(SessionSpec {
                        facets: FacetRefs {
                            instruction: Some(path.as_str().into()),
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
                    ..Default::default()
                }],
                ..Default::default()
            },
            node_spans: Default::default(),
        },
    )];
    let facets = FacetLocations::new(&origins, vec![(path, [file.origin()].into())])
        .resolve(vec![Facet::restore(file.clone(), "{{spec..b}}".into())])
        .unwrap();

    // When
    let result = report(
        &WorkflowDiagnosticsTarget::AppliedConfigDirectory,
        &origins,
        false,
        &catalog,
        &definitions,
        &facets,
    );

    // Then
    let expected = DiagnosticFacet {
        kind: FacetKind::Instruction,
        path: "facets/policies/coding.md".into(),
    };
    for (code, severity) in [("FAC000", Severity::Info), ("FAC003", Severity::Error)] {
        let item = result
            .items
            .iter()
            .find(|item| item.code == code)
            .expect(code);
        assert_eq!(item.severity, severity);
        assert_eq!(item.facet.as_ref(), Some(&expected));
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
    let facets = FacetLocations::new(&origins, vec![])
        .resolve(vec![])
        .unwrap();
    // When
    let applied = report(
        &WorkflowDiagnosticsTarget::AppliedConfigDirectory,
        &origins,
        false,
        &catalog,
        &definitions,
        &facets,
    );
    let specified = report(
        &WorkflowDiagnosticsTarget::Directory(DiagnosticsDirectory::new("/user".into()).unwrap()),
        &origins,
        false,
        &catalog,
        &definitions,
        &facets,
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
        let facets = FacetLocations::new(&origins, vec![])
            .resolve(vec![])
            .unwrap();
        // When
        let result = report(
            &WorkflowDiagnosticsTarget::Worktree("/wt".into()),
            &origins,
            present,
            &WorkflowCatalog::new(vec![]),
            &[],
            &facets,
        );
        // Then
        assert_eq!(result.total().info_count, infos);
        if infos == 1 {
            assert_eq!(result.items[0].code, "WFI001");
            assert_eq!(result.items[0].message,"リポジトリ '/repo' を信用していないため、'/wt/.releash' の定義とファセットを読んでいません");
        }
    }
}
