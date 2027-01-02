use crate::domain::workflow::entities::workflow_execution::test_helpers::definition_fixture as fixture;
pub(crate) mod tests {
    use super::super::*;

    use crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id;

    fn sequence_scope() -> SequenceScopeRuntime {
        SequenceScopeRuntime::default()
    }

    #[test]
    fn record_child_start_counts_from_one_and_increases_monotonically() {
        let mut scope = sequence_scope();
        let fix = new_definition_id();

        assert_eq!(scope.record_child_start(&fix), 1);
        assert_eq!(scope.record_child_start(&fix), 2);
        assert_eq!(scope.record_child_start(&new_definition_id()), 1);
        assert_eq!(scope.record_child_start(&fix), 3);
    }

    #[test]
    fn raise_child_count_to_never_lowers_the_count() {
        let mut scope = sequence_scope();
        let fix = new_definition_id();
        scope.raise_child_count_to(&fix, 3);
        assert_eq!(scope.record_child_start(&fix), 4);

        scope.raise_child_count_to(&fix, 2);
        assert_eq!(scope.record_child_start(&fix), 5);
    }
}

use super::super::{
    test_helpers::execution_from_definition as execution, RuntimeNodeExecutionStatus as S,
};
use super::*;
use crate::domain::workflow::{ExecutionParentRef, NodeKindName};

#[test]
fn test_合成子の成果_再試行前の子を除き開始順と最新成果を保つ() {
    // Given
    let mut aggregate = execution({
        use crate::domain::workflow::*;
        fixture::workflow(
            "scope-test",
            vec![
                fixture::sequence(
                    "main",
                    vec![
                        SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "a".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: Next::To(Target::Node("b".into())),
                        },
                        SequenceChild {
                            approval: false,
                            isolated: false,
                            name: "b".into(),
                            inputs: vec![],
                            lifetime: None,
                            loop_guard: None,
                            next: Next::To(Target::Exit),
                        },
                    ],
                ),
                fixture::codex_session("a"),
                fixture::codex_session("b"),
            ],
        )
    });
    let workflow = aggregate.workflow.clone().unwrap();
    let execution_id = |id: &str| NodeExecutionId::new(id.to_owned()).unwrap();
    let scope_id = execution_id("scope");
    for (id, name, status, value) in [
        ("old", "a", S::Completed, "old"),
        ("other", "b", S::Completed, "other"),
        ("new", "a", S::Completed, "new"),
    ] {
        aggregate
            .runtime
            .node_executions
            .push(RuntimeNodeExecution {
                placement: Default::default(),
                superseded_by: (id == "old").then(|| execution_id("new")),
                inheritance: Default::default(),
                id: execution_id(id),
                definition_id: workflow.ids_by_display_name(name).pop().unwrap(),
                execution_id: "tree".into(),
                node_name: name.into(),
                kind: NodeKindName::Session,
                attempt: 1,
                status,
                display_command: None,
                shell: None,
                cwd: None,
                artifact: Some(WorkflowValue::String(value.into())),
                result_summary: None,
                token_usage: None,
                parent: Some(ExecutionParentRef::sequence_child(scope_id.clone())),
                completion_signals: Default::default(),
                started_at: 0.0,
                completed_at: Some(2.0),
            });
    }
    let node = workflow.entry_node().unwrap();
    // When / Then
    assert_eq!(
        aggregate
            .scope_children(&scope_id)
            .iter()
            .map(|node| node.id.as_str())
            .collect::<Vec<_>>(),
        ["other", "new"]
    );
    assert_eq!(
        aggregate
            .finish_composite(&scope_id, node, S::Running, false, None)
            .unwrap(),
        Some((
            S::Completed,
            Some(WorkflowValue::Object(
                [
                    ("a".into(), WorkflowValue::String("new".into())),
                    ("b".into(), WorkflowValue::String("other".into()))
                ]
                .into()
            ))
        ))
    );
}
