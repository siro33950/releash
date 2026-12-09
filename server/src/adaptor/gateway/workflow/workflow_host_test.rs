use super::*;

#[test]
fn command_env_includes_worktree_path() {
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
        session_id: None,
    };
    let env = command_env(&input);

    assert!(env.contains(&("DOC".to_string(), "document".to_string())));
    assert!(env.contains(&(
        "RELEASH_WORKTREE_PATH".to_string(),
        "/repo/worktree".to_string()
    )));
    assert_eq!(
        env.iter()
            .rev()
            .find(|(name, _)| name == "RELEASH_WORKTREE_PATH")
            .map(|(_, value)| value.as_str()),
        Some("/repo/worktree")
    );
}
