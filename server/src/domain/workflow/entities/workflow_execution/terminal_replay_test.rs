use super::*;
use crate::domain::workflow::TreeRootFact;

fn execution() -> ExecutionTree {
    ExecutionTree::restore_without_definition(
        "tree",
        &TreeRootFact {
            repository_root: None,
            workspace_identity: "/repo".into(),
            worktree_path: "/repo".into(),
            request: String::new(),
            workflow_name: "old".into(),
            definition: None,
            launched_as: ExecutionTreeLaunch::Workflow,
        },
        1.0,
    )
}

#[test]
fn test_終端復元_完了したfanoutで置換前のattemptを除いてusageを合算する() {
    // Given
    for succeeded in [false, true] {
        let mut execution = execution();
        execution
            .begin_node_attempt(
                "fan".into(),
                NodeKindName::Fanout,
                1,
                None,
                "fan".into(),
                1.0,
            )
            .unwrap();
        for (id, attempt, usage) in [("old", 1, 100), ("new", 2, 3)] {
            execution
                .begin_node_attempt(
                    "work".into(),
                    NodeKindName::Session,
                    attempt,
                    Some(ExecutionParentRef::fanout_child("fan", None, 0)),
                    id.into(),
                    2.0,
                )
                .unwrap();
            execution.record_pending_result(
                id,
                None,
                None,
                None,
                Some(TokenUsage {
                    input_tokens: usage,
                    output_tokens: usage * 2,
                }),
                3.0,
            );
            if id == "old" {
                execution.supersede_node_execution(id, "new", 4.0);
            } else {
                execution.record_node_completion_signal(id, NodeCompletionSignal::Submit, 4.0);
                execution.record_node_completion_signal(id, NodeCompletionSignal::Stop, 5.0);
                execution.complete_node_execution(
                    id,
                    None,
                    Some(TokenUsage {
                        input_tokens: usage,
                        output_tokens: usage * 2,
                    }),
                    5.0,
                );
            }
        }
        if succeeded {
            execution.complete_node_execution("fan", None, None, 6.0);
        }

        // When
        execution.replay_terminal_fact(&NodeFact::ExecutionCompleted, 7.0);

        // Then
        assert_eq!(
            execution.node_execution("old").unwrap().status,
            RuntimeNodeExecutionStatus::Completed
        );
        assert_eq!(
            execution.node_execution("fan").unwrap().token_usage,
            Some(TokenUsage {
                input_tokens: 3,
                output_tokens: 6,
            })
        );
    }
}
