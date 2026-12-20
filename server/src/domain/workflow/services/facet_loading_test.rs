use super::*;
use crate::domain::workflow::{
    FacetKey, FacetRefs, NodeDefinition, NodeDefinitionId, NodeKind, SessionSpec,
    WorkflowDefinitionContent, WorkflowSource,
};

#[test]
fn test_sessionが参照するfacetの本文と欠損と未定義の参照() {
    let definition = WorkflowDefinitionContent {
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
    };
    let workflow = definition
        .load(&mut || NodeDefinitionId::new("00000000-0000-4000-8000-000000000001").unwrap())
        .unwrap();
    let mut facets = HashMap::new();
    assert!(workflow_facet_contents(&workflow, &facets).is_err());
    for content in ["本文", "{{ unknown }}"] {
        facets.insert(
            (FacetKind::Instruction, "review"),
            Facet::restore(
                FacetKind::Instruction,
                FacetKey::new("review").unwrap(),
                Default::default(),
                WorkflowSource::Builtin,
                content.to_owned(),
            ),
        );
        let result = workflow_facet_contents(&workflow, &facets);
        if content == "本文" {
            assert_eq!(
                result
                    .unwrap()
                    .for_node(&workflow, workflow.entry())
                    .unwrap()
                    .instruction
                    .as_deref(),
                Some("本文")
            );
        } else {
            assert!(result.is_err());
        }
    }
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
    let errors = missing_facet_references(&workflow, |kind, key| {
        (kind, key) == (FacetKind::Knowledge, "ok")
    });
    // Then
    assert_eq!(
        errors
            .iter()
            .map(|e| (e.node.as_str(), e.kind, e.key.as_str()))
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
    assert_eq!(errors[0].diagnostic_code(), "FAC002");
    assert_eq!(
        errors[0].to_string(),
        "node 'first' が存在しないファセット 'p' (policy) を参照しています"
    );
}
