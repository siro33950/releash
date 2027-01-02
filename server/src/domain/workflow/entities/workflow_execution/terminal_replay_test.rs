use super::*;
use crate::domain::workflow::services::test_helpers::execution_id as test_execution_id;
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
        let work_definition = super::test_helpers::new_definition_id();
        execution
            .begin_node_attempt(
                super::test_helpers::new_definition_id(),
                "fan".into(),
                NodeKindName::Fanout,
                1,
                None,
                test_execution_id("fan"),
                Default::default(),
                Some(Default::default()),
                1.0,
            )
            .unwrap();
        for (id, attempt, usage) in [("old", 1, 100), ("new", 2, 3)] {
            let id = test_execution_id(id);
            execution
                .begin_node_attempt(
                    work_definition.clone(),
                    "work".into(),
                    NodeKindName::Session,
                    attempt,
                    Some(ExecutionParentRef::fanout_child(
                        test_execution_id("fan"),
                        None,
                        0,
                    )),
                    id.clone(),
                    Default::default(),
                    Some(Default::default()),
                    2.0,
                )
                .unwrap();
            execution.record_pending_result(
                &id,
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
                execution.supersede_node_execution(&id, &test_execution_id("new"), 4.0);
            } else {
                execution.record_node_completion_signal(&id, NodeCompletionSignal::Submit, 4.0);
                execution.record_node_completion_signal(&id, NodeCompletionSignal::Stop, 5.0);
                execution.complete_node_execution(
                    &id,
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
            assert_eq!(
                execution.complete_node_execution(&test_execution_id("fan"), None, None, 6.0),
                TransitionOutcome::Applied
            );
        }
        assert_eq!(
            execution
                .node_execution(&test_execution_id("old"))
                .unwrap()
                .token_usage,
            Some(TokenUsage {
                input_tokens: 100,
                output_tokens: 200
            })
        );

        // When
        execution.replay_terminal_fact(&NodeFact::ExecutionCompleted, 7.0);

        // Then
        assert_eq!(
            execution
                .node_execution(&test_execution_id("old"))
                .unwrap()
                .status,
            RuntimeNodeExecutionStatus::Completed
        );
        assert_eq!(
            execution
                .node_execution(&test_execution_id("fan"))
                .unwrap()
                .token_usage,
            Some(TokenUsage {
                input_tokens: 3,
                output_tokens: 6,
            })
        );
    }
}
