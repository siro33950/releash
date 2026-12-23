use super::*;
use crate::domain::workflow::{
    DefinitionOrigins, FacetRefs, NodeDefinition, NodeDefinitionId, NodeKind, SessionSpec,
    WorkflowDefinitionContent, WorkflowDirectory,
};

fn review_content() -> WorkflowDefinitionContent {
    WorkflowDefinitionContent {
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
    }
}

fn review_definition() -> WorkflowDefinition {
    use crate::domain::workflow::{
        value_objects::diagnostic::DiagnosticSpan, ParsedDefinition, WorkflowCatalog,
    };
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

const INVALID_CONTENT: &str = "{{ unknown }} {{ other }}";

fn assert_reference_errors(items: &[DiagnosticItem]) {
    assert_eq!(items.len(), 2);
    for (item, name) in items.iter().zip(["unknown", "other"]) {
        assert_eq!(item.code, "WFR003");
        assert_eq!(item.message, format!("Artifact参照 '{name}' が不正です: `{{{{ ... }}}}` references must be declared input parameter names"));
        assert_eq!(item.severity, Severity::Error);
        assert_eq!(item.workflow_name.as_deref(), Some("wf"));
        assert_eq!(item.node_name.as_deref(), Some("main"));
        assert_eq!(
            item.facet,
            Some(DiagnosticFacet {
                kind: FacetKind::Instruction,
                path: "review".into()
            })
        );
        assert_eq!(item.file, None);
        assert_eq!(item.span, None);
    }
}

#[test]
fn test_facet本文診断_不正な参照ごとに位置とファイルを持たない診断を返す() {
    // Given
    let diagnose = |body: &str| {
        facet_content_diagnostics(
            "wf",
            "main",
            &[],
            &Default::default(),
            FacetKind::Instruction,
            "review",
            body,
        )
    };
    // When
    let valid = diagnose("本文");
    let invalid = diagnose(INVALID_CONTENT);
    // Then
    assert!(valid.is_empty());
    assert_reference_errors(&invalid);
}

#[test]
fn test_facet本文の取得_定義の診断と同じ参照エラーを本文の順にすべて返す() {
    // Given
    let definition = review_definition();
    let workflow = definition
        .content()
        .unwrap()
        .load(&mut || NodeDefinitionId::new("00000000-0000-4000-8000-000000000001").unwrap())
        .unwrap();
    let facets = resolved("review", INVALID_CONTENT);
    // When
    let mut diagnostics = definition.diagnostics(&facets);
    let result = workflow_facet_contents(&workflow, &facets);
    // Then
    let WorkflowError::Diagnostics(items) = result.unwrap_err() else {
        panic!("expected diagnostics")
    };
    assert_reference_errors(&items);
    for item in &mut diagnostics {
        assert!(item.file.take().is_some());
        assert!(item.span.take().is_some());
    }
    assert_eq!(diagnostics, items);
}

#[test]
fn test_sessionが参照するfacetの本文を取得し欠損を拒む() {
    // Given
    let definition = review_content();
    let workflow = definition
        .load(&mut || NodeDefinitionId::new("00000000-0000-4000-8000-000000000001").unwrap())
        .unwrap();
    let facets = FacetLocations::new(&origins(), vec![])
        .resolve(vec![])
        .unwrap();
    // When
    let missing = workflow_facet_contents(&workflow, &facets);
    let contents = workflow_facet_contents(&workflow, &resolved("review", "本文"));
    // Then
    assert!(missing.is_err());
    assert_eq!(
        contents
            .unwrap()
            .for_node(&workflow, workflow.entry())
            .unwrap()
            .instruction
            .as_deref(),
        Some("本文")
    );
}

fn workflow_with_shared_facets() -> WorkflowDefinitionContent {
    WorkflowDefinitionContent {
        nodes: ["first", "second"]
            .map(|name| NodeDefinition {
                name: name.into(),
                kind: NodeKind::Session(SessionSpec {
                    facets: FacetRefs {
                        policy: Some("p".into()),
                        knowledge: vec!["ok".into(), "k".into()],
                        instruction: Some("i".into()),
                    },
                    ..Default::default()
                }),
                ..Default::default()
            })
            .into(),
        ..Default::default()
    }
}

#[test]
fn test_参照列挙_共有するfacetも各ノードの定義順と種類順に返す() {
    // Given
    let workflow = workflow_with_shared_facets();
    // When
    let references = facet_references(&workflow);
    // Then
    assert_eq!(
        references,
        [
            ("first", FacetKind::Policy, "p"),
            ("first", FacetKind::Knowledge, "ok"),
            ("first", FacetKind::Knowledge, "k"),
            ("first", FacetKind::Instruction, "i"),
            ("second", FacetKind::Policy, "p"),
            ("second", FacetKind::Knowledge, "ok"),
            ("second", FacetKind::Knowledge, "k"),
            ("second", FacetKind::Instruction, "i"),
        ]
    );
}

#[test]
fn test_参照検査_欠損した種類と参照元を定義順に返す() {
    // Given
    let workflow = workflow_with_shared_facets();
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
                e.facet.as_ref().unwrap().kind,
                e.facet.as_ref().unwrap().path.as_str()
            ))
            .collect::<Vec<_>>(),
        [
            ("first", FacetKind::Policy, "p"),
            ("first", FacetKind::Knowledge, "k"),
            ("first", FacetKind::Instruction, "i"),
            ("second", FacetKind::Policy, "p"),
            ("second", FacetKind::Knowledge, "k"),
            ("second", FacetKind::Instruction, "i")
        ]
    );
    assert_eq!(errors[0].code, "FAC002");
    assert_eq!(
        errors[0].message,
        "node 'first' が存在しないファセット 'p' (policy) を参照しています"
    );
}
fn origins() -> DefinitionOrigins {
    DefinitionOrigins::new(WorkflowDirectory::new("/user".into()), "/builtin".into())
}
fn resolved(path: &str, content: &str) -> ResolvedFacets {
    let path = FacetPath::new(path).unwrap();
    let file = origins().directories()[0].facet(&path);
    FacetLocations::new(&origins(), vec![(path, [file.origin()].into())])
        .resolve(vec![Facet::restore(file, content.into())])
        .unwrap()
}
#[test]
fn test_本文の解決_隠れたファイルと欠損を拒否する() {
    // Given
    let path = FacetPath::new("a").unwrap();
    let [user, builtin] = origins().directories().map(|dir| dir.facet(&path));
    let locations = FacetLocations::new(
        &origins(),
        vec![(path.clone(), [builtin.origin(), user.origin()].into())],
    );
    // When
    let missing = locations.clone().resolve(vec![]);
    let hidden = locations
        .clone()
        .resolve(vec![Facet::restore(builtin.clone(), "".into())]);
    let resolved = locations.resolve(vec![Facet::restore(user, "user".into())]);
    // Then
    assert!(missing.is_err());
    assert!(hidden.is_err());
    let resolved = resolved.unwrap();
    assert_eq!(resolved.hidden(&path), Some(&builtin));
    assert_eq!(resolved.get(&path).unwrap().content(), "user");
}

#[test]
fn test_本文の割当_親とfanoutの各子に三種類を割り当てknowledgeの指定順を保つ() {
    use crate::domain::workflow::{ChildEntry, FanoutSpec, SequenceSpec};
    // Given
    let session = |name: &str, prefix: &str| NodeDefinition {
        name: name.into(),
        kind: NodeKind::Session(SessionSpec {
            facets: FacetRefs {
                policy: Some(format!("{prefix}/policy.md")),
                knowledge: vec![format!("{prefix}/z.md"), format!("{prefix}/a.md")],
                instruction: Some(format!("{prefix}/instruction.md")),
            },
            ..Default::default()
        }),
        ..Default::default()
    };
    let definition = WorkflowDefinitionContent {
        nodes: vec![
            NodeDefinition {
                name: "main".into(),
                kind: NodeKind::Sequence(SequenceSpec {
                    entry: None,
                    children: vec![ChildEntry::reference("lead"), ChildEntry::reference("par")],
                }),
                ..Default::default()
            },
            session("lead", "lead"),
            NodeDefinition {
                name: "par".into(),
                kind: NodeKind::Fanout(FanoutSpec {
                    children: vec![ChildEntry::reference("c1"), ChildEntry::reference("c2")],
                    items: None,
                }),
                ..Default::default()
            },
            session("c1", "child"),
            session("c2", "child"),
        ],
        ..Default::default()
    };
    let workflow=definition.load(&mut crate::domain::workflow::entities::workflow_execution::test_helpers::definition_id_source()).unwrap();
    let mut files = vec![];
    let mut used = vec![];
    for (folder, prefix) in [("lead", ""), ("child", "CHILD_")] {
        for (name, body) in [
            ("policy", "POLICY"),
            ("z", "KNOWLEDGE_1"),
            ("a", "KNOWLEDGE_2"),
            ("instruction", "INSTRUCTION"),
        ] {
            let path = FacetPath::new(format!("{folder}/{name}.md")).unwrap();
            let file = origins().directories()[0].facet(&path);
            files.push((path, [file.origin()].into()));
            used.push(Facet::restore(file, format!("{prefix}{body}")));
        }
    }
    let facets = FacetLocations::new(&origins(), files)
        .resolve(used)
        .unwrap();
    // When
    let resolved = workflow_facet_contents(&workflow, &facets).unwrap();
    let contents = |name: &str| {
        resolved
            .for_node(&workflow, &workflow.ids_by_display_name(name)[0])
            .unwrap()
    };
    let lead_contents = contents("lead");
    // Then
    assert_eq!(lead_contents.policy.as_deref(), Some("POLICY"));
    assert_eq!(
        lead_contents.knowledge,
        vec!["KNOWLEDGE_1".to_string(), "KNOWLEDGE_2".to_string()]
    );
    assert_eq!(lead_contents.instruction.as_deref(), Some("INSTRUCTION"));

    for child_name in ["c1", "c2"] {
        let child_contents = contents(child_name);
        assert_eq!(child_contents.policy.as_deref(), Some("CHILD_POLICY"));
        assert_eq!(
            child_contents.knowledge,
            vec![
                "CHILD_KNOWLEDGE_1".to_string(),
                "CHILD_KNOWLEDGE_2".to_string()
            ]
        );
        assert_eq!(
            child_contents.instruction.as_deref(),
            Some("CHILD_INSTRUCTION")
        );
    }
}

#[test]
fn test_ファセット検索_別の組の同じパスでも利用者のファイルを優先する() {
    // Given
    let path = FacetPath::new("a").unwrap();
    let [user, builtin] = origins().directories().map(|dir| dir.facet(&path));
    // When
    let locations = FacetLocations::new(
        &origins(),
        vec![
            (path.clone(), [user.origin()].into()),
            (path.clone(), [user.origin()].into()),
            (path.clone(), [builtin.origin()].into()),
        ],
    );
    // Then
    assert_eq!(locations.used(), vec![&user]);
    let resolved = locations
        .resolve(vec![Facet::restore(user, "user".into())])
        .unwrap();
    assert_eq!(resolved.hidden(&path), Some(&builtin));
}
