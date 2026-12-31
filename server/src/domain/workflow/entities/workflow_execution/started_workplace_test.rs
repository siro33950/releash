use super::StartedWorkplace;

#[test]
fn test_開始の事実_祖先の専用worktreeと木のrootと不明を区別する() {
    use crate::domain::workflow::value_objects::{ConversationInheritance, IsolatedWorktree};
    // Given
    let plain = ConversationInheritance::Never { worktree: None };
    let isolated = IsolatedWorktree {
        branch: "topic".into(),
        path: "/repo-topic".into(),
    };
    let parent = ConversationInheritance::Never {
        worktree: Some(isolated.clone()),
    };
    // When
    let root = StartedWorkplace::of_chain([Ok::<_, ()>(&plain)]);
    let inherited = StartedWorkplace::of_chain([Ok::<_, ()>(&plain), Ok(&parent)]);
    let unknown = StartedWorkplace::of_chain([Ok(&plain), Err(())]);
    // Then
    assert_eq!(root, StartedWorkplace::Root);
    assert_eq!(inherited, StartedWorkplace::Isolated(&isolated));
    assert_eq!(unknown, StartedWorkplace::Unknown);
}
