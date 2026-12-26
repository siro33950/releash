use super::*;

#[test]
fn test_commandの環境変数_定義順の値に実行idと作業場所を順に加える() {
    // Given
    use crate::domain::workflow::{CommandLaunch, ExecutionTreeId, NodeExecutionId};
    let input = CommandLaunch {
        execution_tree_id: ExecutionTreeId::new("00000000-0000-4000-8000-000000000001").unwrap(),
        node_execution_id: NodeExecutionId::new("node-execution-1".into()).unwrap(),
        worktree_path: "/repo/worktree".into(),
        command: "true".into(),
        definition_env: vec![
            ("DOC".into(), "document".into()),
            (
                "RELEASH_WORKTREE_PATH".into(),
                "/definition/attempted-override".into(),
            ),
        ],
    };

    // When
    let env = command_env(&input);

    // Then
    assert_eq!(
        env,
        [
            ("DOC".into(), "document".into()),
            (
                "RELEASH_WORKTREE_PATH".into(),
                "/definition/attempted-override".into(),
            ),
            (
                "RELEASH_WORKFLOW_EXECUTION_ID".into(),
                "00000000-0000-4000-8000-000000000001".into(),
            ),
            (
                "RELEASH_NODE_EXECUTION_ID".into(),
                "node-execution-1".into()
            ),
            ("RELEASH_WORKTREE_PATH".into(), "/repo/worktree".into()),
        ]
    );
}
