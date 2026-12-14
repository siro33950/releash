use super::super::test_helpers::{progress, singleton_start, Case, TREE};
use crate::domain::workflow::NodeFact;

#[tokio::test]
async fn test_会話の再利用_singletonの再呼び出しは観測に応じて継続か新規起動か失敗を記録する() {
    for case in [
        Case::Live,
        Case::Recoverable,
        Case::Lost,
        Case::Missing,
        Case::Error,
    ] {
        // Given
        let (tree, starts) = singleton_start();
        let next = tree.node_executions.last().unwrap().id.clone();
        assert_ne!(tree.node_executions[1].id, next);
        let (progress, gateway) = progress(tree, case);
        // When
        progress
            .start_nodes_once(TREE, "/repo", starts)
            .await
            .unwrap();
        // Then
        let facts = gateway.facts.lock().unwrap();
        let targets = gateway.targets.lock().unwrap();
        let calls = gateway.calls.lock().unwrap();
        match case {
            Case::Live | Case::Recoverable => {
                assert_eq!(*targets, [next]);
                assert!(calls.is_empty());
            }
            Case::Lost => {
                assert!(targets.is_empty());
                assert_eq!(*calls, ["prepare", "activate"]);
                assert!(facts.iter().any(|f| f.meta.node_execution_id == next
                    && matches!(f.fact, NodeFact::SessionAttached(_))));
            }
            Case::Missing | Case::Error => {
                assert!(targets.is_empty());
                assert!(calls.is_empty());
                let expected = if case == Case::Missing {
                    "execution worktree is unavailable"
                } else {
                    "observation failed"
                };
                let failure = facts
                    .iter()
                    .find_map(|record| match &record.fact {
                        NodeFact::RuntimeFailureObserved(error)
                            if record.meta.node_execution_id == next =>
                        {
                            Some(error)
                        }
                        _ => None,
                    })
                    .expect("起動失敗を今回の Node に記録する");
                assert!(failure.reason.contains(expected), "{failure:?}");
            }
        }
    }
}
