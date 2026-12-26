use super::*;
use crate::domain::workflow::{
    services::facet_loading::FacetLocations, DefinitionOrigins, WorkflowCatalog, WorkflowDirectory,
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
    let facets = FacetLocations::new(&origins, vec![])
        .resolve(vec![])
        .unwrap();
    for entry in catalog.entries() {
        // When
        let definition = WorkflowDefinition::restore(entry.clone(), |_| panic!("invalid entry"));
        // Then
        assert_eq!(
            definition.startable_content(&facets),
            Err(WorkflowError::Diagnostics(entry.diagnostics()))
        );
        assert_eq!(definition.diagnostics(&facets), entry.diagnostics());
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
    let facets = FacetLocations::new(&origins, vec![])
        .resolve(vec![])
        .unwrap();
    // When
    let selected = WorkflowDefinition::restore(catalog.get("simple").unwrap().clone(), |_| {
        ParsedDefinition::Invalid(vec![DiagnosticItem {
            code: "WFS002".into(),
            severity: Severity::Error,
            stage: DiagnosticStage::ParseShape,
            span: None,
            message: "unknown field".into(),
            workflow_name: None,
            node_name: None,
            facet: None,
            field: None,
            file: None,
        }])
    });
    let hidden = WorkflowDefinition::restore(catalog.entries()[1].clone(), |_| {
        ParsedDefinition::Invalid(vec![DiagnosticItem {
            code: "WFS001".into(),
            severity: Severity::Error,
            stage: DiagnosticStage::ParseShape,
            span: None,
            message: "ワークフロー 'simple' の読み込みに失敗: read failed".into(),
            workflow_name: None,
            node_name: None,
            facet: None,
            field: None,
            file: None,
        }])
    });
    // Then
    let items = selected.diagnostics(&facets);
    assert_eq!(items[0].workflow_name.as_deref(), Some("simple"));
    assert_eq!(items[0].file.as_ref(), Some(&file));
    assert_eq!(
        selected.startable_content(&facets),
        Err(WorkflowError::Diagnostics(items))
    );
    let items = hidden.diagnostics(&facets);
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].code, "WFI000");
    assert_eq!(items[1].code, "WFS001");
    assert_eq!(items[1].severity, Severity::Error);
    assert_eq!(items[1].stage, DiagnosticStage::ParseShape);
    assert_eq!(items[1].workflow_name.as_deref(), Some("simple"));
    assert_eq!(items[1].file, Some(builtin.child("simple.lua").unwrap()));
    assert_eq!(
        items[1].message,
        "ワークフロー 'simple' の読み込みに失敗: read failed"
    );
    assert!(matches!(
        hidden.startable_content(&facets),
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
fn test_起動判定_facetの未定義参照と欠損を定義ファイル付きの診断で拒む() {
    // Given
    use crate::domain::workflow::{Facet, FacetRefs, NodeDefinition, NodeKind, SessionSpec};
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
                    kind: NodeKind::Session(SessionSpec {
                        facets: FacetRefs {
                            instruction: Some("review".into()),
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
                    ..Default::default()
                }],
                ..Default::default()
            },
            node_spans: Default::default(),
        });
    let path = FacetPath::new("review").unwrap();
    let facet = Facet::restore(user.facet(&path), "{{ unknown }}".into());
    let invalid = FacetLocations::new(&origins, vec![(path, [DefinitionOrigin::User].into())])
        .resolve(vec![facet])
        .unwrap();
    let missing = FacetLocations::new(&origins, vec![])
        .resolve(vec![])
        .unwrap();
    for (facets, code) in [(invalid, "WFR003"), (missing, "FAC002")] {
        // When
        let result = definition.startable_content(&facets);
        // Then
        let WorkflowError::Diagnostics(items) = result.unwrap_err() else {
            panic!("expected diagnostics")
        };
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].code, code);
        assert_eq!(items[0].file.as_ref(), Some(&file));
    }
}
