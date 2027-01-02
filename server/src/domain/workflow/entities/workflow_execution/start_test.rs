use super::super::test_helpers::{execution_from_definition, id_source, new_definition_id};
use super::*;
use crate::domain::workflow::services::prompt_loading::PromptLocations;
use crate::domain::workflow::SessionPrompts;
use crate::domain::workflow::{
    DefinitionOrigins, NodeDefinition, NodeKind, PromptFile, SessionSpec,
    WorkflowDefinitionContent, WorkflowDirectory,
};

fn origins() -> DefinitionOrigins {
    DefinitionOrigins::new(WorkflowDirectory::new("/user".into()), "/builtin".into())
}

fn review_tree() -> ExecutionTree {
    execution_from_definition(WorkflowDefinitionContent {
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
    })
}

#[test]
fn test_実行開始_参照先の欠損では木を変えず参照外の本文は記録しない() {
    // Given
    let mut tree = review_tree();
    let before = tree.clone();
    let missing = PromptLocations::new(&origins(), vec![])
        .resolve(vec![])
        .unwrap();
    let paths = ["review", "unused"].map(|path| PromptPath::new(path).unwrap());
    let files = paths
        .each_ref()
        .map(|path| origins().directories()[0].prompt(path));
    let prompts = PromptLocations::new(
        &origins(),
        paths
            .into_iter()
            .map(|p| (p, [files[0].origin()].into()))
            .collect(),
    )
    .resolve(
        files
            .map(|file| PromptFile::restore(file, "本文".into()))
            .into(),
    )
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
        .start(&mut id_source(), &mut new_definition_id, &prompts, 1.0)
        .unwrap();
    // Then
    assert_eq!(
        start.prompts().contents(),
        &[(PromptPath::new("review").unwrap(), "本文".into())].into()
    );
    assert_eq!(start.facts().len(), 1);
}

#[test]
fn test_開始時の本文の復元_参照先が記録にないと破損を返す() {
    // Given
    let tree = review_tree();
    // When
    let result = tree.started_prompts(BTreeMap::new());
    // Then
    assert!(matches!(result, Err(WorkflowError::CorruptStoredState(_))));
}

#[test]
fn test_本文の割当_親とfanoutの各子に三種類を割り当てknowledgeの指定順を保つ() {
    use crate::domain::workflow::{FanoutSpec, SequenceSpec};
    // Given
    let session = |name: &str, prefix: &str| NodeDefinition {
        name: name.into(),
        kind: NodeKind::Session {
            spec: SessionSpec {
                prompts: SessionPrompts {
                    system: vec![format!("{prefix}/policy.md")],
                    user: vec![
                        format!("{prefix}/z.md"),
                        format!("{prefix}/a.md"),
                        format!("{prefix}/instruction.md"),
                    ],
                },
                ..Default::default()
            },
            artifact: None,
        },
        ..Default::default()
    };
    let definition = WorkflowDefinitionContent {
        nodes: vec![
            NodeDefinition {
                name: "main".into(),
                kind: NodeKind::Sequence(SequenceSpec {
                    children: vec![
                        crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "lead".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Node("par".into()),
                            ),
                        },
                        crate::domain::workflow::SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "par".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: crate::domain::workflow::Next::To(
                                crate::domain::workflow::Target::Exit,
                            ),
                        },
                    ],
                }),
                ..Default::default()
            },
            session("lead", "lead"),
            NodeDefinition {
                name: "par".into(),
                kind: NodeKind::Fanout(FanoutSpec {
                    children: vec![
                        crate::domain::workflow::FanoutChild::reference("c1"),
                        crate::domain::workflow::FanoutChild::reference("c2"),
                    ],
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
            let path = PromptPath::new(format!("{folder}/{name}.md")).unwrap();
            let file = origins().directories()[0].prompt(&path);
            files.push((path, [file.origin()].into()));
            used.push(PromptFile::restore(file, format!("{prefix}{body}")));
        }
    }
    let prompts = PromptLocations::new(&origins(), files)
        .resolve(used)
        .unwrap();
    // When
    let (start, _) = tree
        .start(&mut id_source(), &mut new_definition_id, &prompts, 1.0)
        .unwrap();
    let resolved = start.prompts();
    let workflow = resolved.tree.workflow_definition().unwrap();

    // Then
    assert_eq!(resolved.contents().len(), 8);
    for (name, prefix) in [("lead", ""), ("c1", "CHILD_"), ("c2", "CHILD_")] {
        let prompts = &workflow
            .node(&workflow.ids_by_display_name(name)[0])
            .unwrap()
            .session()
            .unwrap()
            .prompts;
        let body = |key: &String| resolved.contents()[&PromptPath::new(key).unwrap()].clone();
        assert_eq!(
            prompts.system.iter().map(body).collect::<Vec<_>>(),
            [format!("{prefix}POLICY")]
        );
        assert_eq!(
            prompts.user.iter().map(body).collect::<Vec<_>>(),
            ["KNOWLEDGE_1", "KNOWLEDGE_2", "INSTRUCTION"].map(|suffix| format!("{prefix}{suffix}"))
        );
    }
}
