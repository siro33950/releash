use super::super::test_helpers::{execution_from_definition, id_source, new_definition_id};
use super::*;
use crate::domain::workflow::services::facet_loading::FacetLocations;
use crate::domain::workflow::{
    DefinitionOrigins, Facet, NodeDefinition, NodeKind, SessionSpec, WorkflowDefinitionContent,
    WorkflowDirectory,
};

fn origins() -> DefinitionOrigins {
    DefinitionOrigins::new(WorkflowDirectory::new("/user".into()), "/builtin".into())
}

fn review_tree() -> ExecutionTree {
    execution_from_definition(WorkflowDefinitionContent {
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
    })
}

#[test]
fn test_実行開始_参照先の欠損では木を変えず参照外の本文は記録しない() {
    // Given
    let mut tree = review_tree();
    let before = tree.clone();
    let missing = FacetLocations::new(&origins(), vec![])
        .resolve(vec![])
        .unwrap();
    let paths = ["review", "unused"].map(|path| FacetPath::new(path).unwrap());
    let files = paths
        .each_ref()
        .map(|path| origins().directories()[0].facet(path));
    let facets = FacetLocations::new(
        &origins(),
        paths
            .into_iter()
            .map(|p| (p, [files[0].origin()].into()))
            .collect(),
    )
    .resolve(files.map(|file| Facet::restore(file, "本文".into())).into())
    .unwrap();
    // When
    let error = tree
        .start(&mut id_source(), &mut new_definition_id, &missing, 1.0)
        .unwrap_err();
    // Then
    assert_eq!(error, WorkflowError::NotFound("review".into()));
    assert_eq!(tree, before);
    // When
    let (start, _) = tree
        .start(&mut id_source(), &mut new_definition_id, &facets, 1.0)
        .unwrap();
    // Then
    assert_eq!(
        start.facets().contents(),
        &[(FacetPath::new("review").unwrap(), "本文".into())].into()
    );
    assert_eq!(start.facts().len(), 1);
}

#[test]
fn test_開始時の本文の復元_参照先が記録にないと破損を返す() {
    // Given
    let tree = review_tree();
    // When
    let result = tree.started_facets(BTreeMap::new());
    // Then
    assert!(matches!(result, Err(WorkflowError::CorruptStoredState(_))));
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
    let mut tree = execution_from_definition(definition);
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
    let (start, _) = tree
        .start(&mut id_source(), &mut new_definition_id, &facets, 1.0)
        .unwrap();
    let resolved = start.facets();
    let workflow = resolved.tree.workflow_definition().unwrap();
    let contents = |name: &str| {
        resolved
            .contents_for(
                &workflow
                    .node(&workflow.ids_by_display_name(name)[0])
                    .unwrap()
                    .session()
                    .unwrap()
                    .facets,
            )
            .unwrap()
    };
    let lead_contents = contents("lead");
    // Then
    assert_eq!(resolved.contents().len(), 8);
    assert_eq!(lead_contents.policy, Some("POLICY"));
    assert_eq!(
        lead_contents.knowledge,
        vec!["KNOWLEDGE_1".to_string(), "KNOWLEDGE_2".to_string()]
    );
    assert_eq!(lead_contents.instruction, Some("INSTRUCTION"));

    for child_name in ["c1", "c2"] {
        let child_contents = contents(child_name);
        assert_eq!(child_contents.policy, Some("CHILD_POLICY"));
        assert_eq!(
            child_contents.knowledge,
            vec![
                "CHILD_KNOWLEDGE_1".to_string(),
                "CHILD_KNOWLEDGE_2".to_string()
            ]
        );
        assert_eq!(child_contents.instruction, Some("CHILD_INSTRUCTION"));
    }
}
