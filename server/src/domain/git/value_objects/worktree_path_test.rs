pub(crate) mod tests {
    use super::super::*;

    #[test]
    fn test_作業場所_区切りを正規化し共有名を保って親とリポジトリ名からディレクトリを決める() {
        // Given
        for (input, expected) in [
            (
                "/home/user/projects/my-repo",
                "/home/user/projects/my-repo-worktrees",
            ),
            (
                "/home/user/projects/my-repo/",
                "/home/user/projects/my-repo-worktrees",
            ),
            (r"C:\Users\test\my-repo", "C:/Users/test/my-repo-worktrees"),
            (
                r"\\server\share\my-repo",
                "//server/share/my-repo-worktrees",
            ),
        ] {
            // When
            let actual = worktree_dir(input);
            // Then
            assert_eq!(actual, expected, "{input:?}");
        }
    }

    #[test]
    fn test_worktreeパス_共有名を保ちブランチの階層とハイフンを区別する() {
        // Given
        for (repo, branch, expected) in [
            ("/repo", "feature/a", "/repo-worktrees/feature/a"),
            ("/repo", "feature-a", "/repo-worktrees/feature-a"),
            (
                "/home/user/projects/my-repo",
                "feat/issues/1302",
                "/home/user/projects/my-repo-worktrees/feat/issues/1302",
            ),
            (
                r"\\server\share\my-repo",
                "feat/issues/1302",
                "//server/share/my-repo-worktrees/feat/issues/1302",
            ),
        ] {
            // When
            let actual = worktree_path(repo, branch);
            // Then
            assert_eq!(actual, expected, "{repo:?} {branch:?}");
        }
    }
}

#[test]
fn test_worktree名_既存名と重ならない最初の名前を選ぶ() {
    use super::unique_worktree_name;
    assert_eq!(unique_worktree_name("a", &[]), "a");
    assert_eq!(unique_worktree_name("a", &["a"]), "a1");
    assert_eq!(unique_worktree_name("a", &["a", "a1"]), "a2");
}
