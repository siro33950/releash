#[test]
fn test_session起動要求_workspaceと隔離cwdをそれぞれの項目に写す() {
    // Given
    let spec = crate::domain::workflow::SessionSpec {
        provider: crate::domain::provider_lifecycle::ProviderKind::Codex,
        model: Some("model".into()),
        permission: Some(crate::domain::workflow::SessionPermission::Auto),
        ..Default::default()
    };
    let tree = "00000000-0000-4000-8000-000000000001";
    // When
    let request = super::NodeSessionLaunch::new(
        &spec,
        "/repo-worktrees/development",
        "/repo-worktrees/.releash-isolated/node-a1",
        crate::domain::workflow::ExecutionTreeId::new(tree).unwrap(),
        &crate::domain::workflow::NodeExecutionId::new("node".to_owned()).unwrap(),
        None,
        "implement".to_owned(),
    );
    // Then
    assert_eq!(
        request.workspace_worktree_path(),
        "/repo-worktrees/development"
    );
    assert_eq!(
        request.worktree_path(),
        "/repo-worktrees/.releash-isolated/node-a1"
    );
    assert_eq!(request.provider(), spec.provider);
    assert_eq!(request.model(), spec.model.as_deref());
    assert_eq!(request.permission(), spec.permission);
    assert_eq!(request.execution_tree_id().as_str(), tree);
    assert_eq!(request.node_execution_id().as_str(), "node");
    assert_eq!(request.initial_instruction(), "implement");
}
