use super::*;
use crate::domain::workflow::entities::workflow_execution::test_helpers::definition_fixture as fixture;
use crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id;

#[test]
fn test_成果提出_schemaを満たす成果の値を保持する() {
    // Given
    let workflow = {
        use crate::domain::workflow::*;
        WorkflowDefinitionContent {
            schemas: [(
                "spec-directory".into(),
                SchemaDef::Object {
                    properties: [
                        ("spec_dir".into(), SchemaDef::String { r#enum: None }),
                        ("design".into(), SchemaDef::String { r#enum: None }),
                    ]
                    .into(),
                    required: ["spec_dir".into(), "design".into()].into(),
                },
            )]
            .into(),
            ..fixture::workflow(
                "wf",
                vec![NodeDefinition {
                    artifact: Some("spec-directory".into()),
                    ..fixture::codex_session("main")
                }],
            )
        }
    }
    .load(&mut new_definition_id)
    .unwrap();
    let value = WorkflowValue::Object(
        [
            (
                "spec_dir".into(),
                WorkflowValue::String("docs/specs/feat-token".into()),
            ),
            ("design".into(), WorkflowValue::String("design.md".into())),
        ]
        .into_iter()
        .collect(),
    );
    // When
    let output = SubmittedOutput::validate(
        &workflow,
        workflow.entry(),
        "spec-directory".into(),
        value.clone(),
        &["SECRET_TOKEN".into()],
    )
    .unwrap();
    // Then
    assert_eq!(output.artifact, value);
}

#[test]
fn test_異常終了_再生した回数で待機を決め通常の起動再試行では回数を保ち手動で数え直す() {
    use crate::domain::workflow::entities::workflow_execution::test_helpers::{
        execution_from_definition, id_source,
    };
    use crate::domain::workflow::{NodeFactRecord, NodeProcessPresence::ConfirmedAbsent};
    for (previous, wait) in [
        (0, Some(1)),
        (1, Some(2)),
        (2, Some(4)),
        (3, Some(8)),
        (4, None),
    ] {
        // Given
        let mut tree = execution_from_definition(fixture::workflow(
            "wf",
            vec![fixture::codex_session("main")],
        ));
        let mut ids = id_source();
        tree.start_root(&mut ids, &mut new_definition_id, 1.)
            .unwrap();
        let node = tree.node_executions()[0].id.clone();
        let id = &node;
        let attached = tree
            .attach_node_session(id, "agent".into(), 3.)
            .unwrap()
            .unwrap();
        let count = AbnormalExitRestartCount::new(previous);
        if let Some(count) = count {
            tree.record_replayed_fact(&NodeFactRecord {
                meta: attached.meta,
                seq: 2,
                timestamp_ms: 2000,
                fact: NodeFact::AbnormalExitRestartCounted(count),
            });
        }
        // When
        let delay = tree.abnormal_exit_restart_wait(id);
        let StartupRetryRestart::Restarted(startup) = tree
            .clone()
            .restart_for_startup_retry(id, ConfirmedAbsent, &mut ids, 4.)
            .unwrap()
        else {
            panic!()
        };
        let manual = tree
            .restart_attempt(
                id,
                AttemptRestartGrounds::UnresumableSession {
                    presence: ConfirmedAbsent,
                    continuity: ConversationContinuity::ConversationLost,
                },
                ids(),
                4.,
            )
            .unwrap();
        // Then
        assert_eq!(delay, wait.map(std::time::Duration::from_secs));
        assert_eq!(
            startup.facts.iter().find_map(|record| match record.fact {
                NodeFact::AbnormalExitRestartCounted(value) => Some(value),
                _ => None,
            }),
            count
        );
        assert!(!manual
            .facts
            .iter()
            .any(|record| matches!(record.fact, NodeFact::AbnormalExitRestartCounted(_))));
        assert_eq!(tree.abnormal_exit_restart_wait(id), None);
    }
}

#[test]
fn test_異常終了_接続先の終了だけを受け付け新しい試行に回数を記録し四回で打ち切る() {
    use crate::domain::agent_session::test_helpers::abnormal_exit;
    use crate::domain::workflow::entities::workflow_execution::test_helpers::{
        execution_from_definition, id_source,
    };
    use crate::domain::workflow::{NodeFactRecord, NodeProcessPresence};

    // Given
    let mut tree = execution_from_definition(fixture::workflow(
        "wf",
        vec![fixture::codex_session("main")],
    ));
    let mut ids = id_source();
    tree.start_root(&mut ids, &mut new_definition_id, 1.)
        .unwrap();
    let mut node = tree.node_executions()[0].id.clone();
    let grounds = |session: &str| AttemptRestartGrounds::AbnormalExitBeforeConversation {
        exit: abnormal_exit("execution", session),
        presence: NodeProcessPresence::ConfirmedAbsent,
        continuity: ConversationContinuity::ConversationLost,
    };
    let rejected = |id: &NodeExecutionId| {
        WorkflowError::invalid_state(format!(
            "node execution '{id}' is not restarted after an abnormal exit"
        ))
    };
    tree.attach_node_session(&node, "agent-0".into(), 2.)
        .unwrap()
        .unwrap();
    // When
    let mismatch = tree.restart_attempt(&node, grounds("other"), ids(), 3.);
    // Then
    assert_eq!(mismatch.err(), Some(rejected(&node)));

    for count in 1..=4 {
        // Given
        let session = format!("agent-{}", count - 1);
        let next = ids();
        let timestamp = 2. + f64::from(count) * 2.;
        // When
        let restarted = tree
            .restart_attempt(&node, grounds(&session), next.clone(), timestamp)
            .unwrap();
        // Then
        let record = restarted.facts.last().unwrap();
        assert_eq!(record.meta.node_execution_id, next);
        assert!(
            matches!(record.fact, NodeFact::AbnormalExitRestartCounted(value) if value.get() == count)
        );

        // Given
        tree.record_replayed_fact(&NodeFactRecord {
            meta: record.meta.clone(),
            fact: record.fact.clone(),
            seq: i64::from(count),
            timestamp_ms: (timestamp * 1000.) as i64,
        });
        node = next;
        tree.attach_node_session(&node, format!("agent-{count}"), timestamp + 1.)
            .unwrap()
            .unwrap();
    }
    // When
    let fifth = tree.restart_attempt(&node, grounds("agent-4"), ids(), 12.);
    // Then
    assert_eq!(fifth.err(), Some(rejected(&node)));
}

#[test]
fn test_コマンド起動_入力名を二重波括弧で囲んだ文字列をそのまま渡す() {
    use crate::domain::workflow::entities::workflow_execution::test_helpers::{
        execution_from_definition, execution_id_of, id_source,
    };
    use crate::domain::workflow::{InputParam, WorkflowValue};
    // Given
    let mut node = fixture::command("main", "echo {{ data }}");
    node.input.push(InputParam {
        name: "data".into(),
        contract: None,
    });
    let mut tree = execution_from_definition(fixture::workflow("test", vec![node]));
    tree.start_root(&mut id_source(), &mut new_definition_id, 1.0)
        .unwrap();
    let mut leaf = tree
        .leaf_start_for(&execution_id_of(&tree, "main"))
        .unwrap();
    leaf.bindings = vec![("data".into(), WorkflowValue::String("replaced".into()))];
    // When
    let result = tree.leaf_launch(&leaf).unwrap();
    // Then
    let Some(LeafLaunch::Command { command, .. }) = result else {
        panic!("expected command")
    };
    assert_eq!(command, "echo {{ data }}");
}
