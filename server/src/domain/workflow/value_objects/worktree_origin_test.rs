use super::*;
use crate::domain::workflow::services::test_helpers::execution_id as test_execution_id;
use crate::domain::workflow::WorktreeMode;

#[test]
fn test_worktree継承_省略とsharedは親を継承しisolatedは自身のattemptを使う() {
    // Given
    let root = "/repo";
    let parent_rule = WorktreeInheritance::new(Some(WorktreeMode::Isolated));
    let parent = parent_rule
        .for_attempt(Some(root), &test_execution_id("parent"), 1)
        .unwrap();
    let parent_path = "/repo-worktrees/.releash-isolated/parent-a1";
    let child_path = "/repo-worktrees/.releash-isolated/child-a2";
    for (mode, isolated, expected_path) in [
        (None, false, parent_path),
        (Some(WorktreeMode::Shared), false, parent_path),
        (Some(WorktreeMode::Isolated), true, child_path),
    ] {
        let rule = WorktreeInheritance::new(mode);
        // When
        let own = rule
            .for_attempt(Some(root), &test_execution_id("child"), 2)
            .unwrap();
        use crate::domain::workflow::value_objects::ConversationInheritance;
        let chain = [
            ConversationInheritance::Never {
                worktree: own.clone(),
            },
            ConversationInheritance::Never {
                worktree: parent.clone(),
            },
        ];
        let path = ConversationInheritance::effective_worktree_path(root, &chain);
        // Then
        assert_eq!(rule.is_isolated(), isolated);
        assert_eq!(
            own.as_ref().map(|tree| tree.path.as_str()),
            isolated.then_some(child_path)
        );
        assert_eq!(path, expected_path);
        if !isolated {
            assert_eq!(
                rule.for_attempt(None, &test_execution_id("child"), 2)
                    .unwrap(),
                None
            );
            assert_eq!(
                ConversationInheritance::effective_worktree_path(
                    root,
                    [&ConversationInheritance::default()]
                ),
                root
            );
        }
    }
    assert!(parent_rule
        .for_attempt(None, &test_execution_id("parent"), 1)
        .is_err());
}

#[test]
fn test_隔離成果_提出値の有無によらず所有attemptのworktreeを合成する() {
    // Given
    let worktree = IsolatedWorktree::for_attempt("/repo", &test_execution_id("owner"), 2);
    let owner = WorkflowValue::Object(
        [
            ("path".into(), WorkflowValue::String(worktree.path.clone())),
            (
                "branch".into(),
                WorkflowValue::String(worktree.branch.clone()),
            ),
        ]
        .into(),
    );
    let wrong =
        WorkflowValue::Object([("path".into(), WorkflowValue::String("wrong".into()))].into());
    let artifact = WorkflowValue::Object(
        [
            ("result".into(), WorkflowValue::Boolean(true)),
            ("worktree".into(), wrong),
        ]
        .into(),
    );
    assert_eq!(
        worktree.with_artifact(None),
        WorkflowValue::Object([("worktree".into(), owner.clone())].into())
    );
    assert_eq!(
        worktree.with_artifact(Some(artifact)),
        WorkflowValue::Object(
            [
                ("result".into(), WorkflowValue::Boolean(true)),
                ("worktree".into(), owner)
            ]
            .into()
        )
    );
}
pub(crate) mod tests {
    use super::super::*;
    use super::test_execution_id;

    #[test]
    fn canonical_identity_uses_sibling_isolated_directory_and_branch() {
        assert_eq!(
            isolated_worktree_path("/projects/repo", &test_execution_id("node-1"), 2),
            "/projects/repo-worktrees/.releash-isolated/node-1-a2"
        );
        assert_eq!(
            isolated_worktree_branch(&test_execution_id("node-1"), 2),
            "releash/isolated/node-1-a2"
        );
    }

    #[test]
    fn fallback_requires_matching_canonical_path_and_branch_token() {
        let canonical = WorktreeInventoryEntry::new(
            "/projects/repo",
            "/projects/repo-worktrees/.releash-isolated/node-1-a2",
            "releash/isolated/node-1-a2",
        );
        assert!(canonical.matches_isolated_identity_rule());

        let wrong_branch = WorktreeInventoryEntry::new(
            "/projects/repo",
            &canonical.worktree_path,
            "feature/node-1-a2",
        );
        assert!(!wrong_branch.matches_isolated_identity_rule());

        let wrong_path = WorktreeInventoryEntry::new(
            "/projects/repo",
            "/projects/repo-worktrees/node-1-a2",
            &canonical.branch,
        );
        assert!(!wrong_path.matches_isolated_identity_rule());
    }
}
