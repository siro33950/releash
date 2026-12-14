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
    // When / Then
    assert_eq!(
        StartedWorkplace::of_chain([Ok::<_, ()>(&plain)]),
        StartedWorkplace::Root
    );
    assert_eq!(
        StartedWorkplace::of_chain([Ok::<_, ()>(&plain), Ok(&parent)]),
        StartedWorkplace::Isolated(&isolated)
    );
    assert_eq!(
        StartedWorkplace::of_chain([Ok(&plain), Err(())]),
        StartedWorkplace::Unknown
    );
}
