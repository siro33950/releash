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
    let [user, builtin] = origins.directories();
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
    let [user, builtin] = origins.directories();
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
        &catalog,
        &definitions,
        &facets,
    );
    let specified = report(
        &WorkflowDiagnosticsTarget::Directory(DiagnosticsDirectory::new("/user".into()).unwrap()),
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
