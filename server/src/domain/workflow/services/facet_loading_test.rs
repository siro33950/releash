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
