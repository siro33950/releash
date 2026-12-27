use releashd::test_support::integration::repository::get_current_branch;
use releashd::test_support::integration::repository::git_create_branch;
use releashd::test_support::integration::repository::list_branches;

use crate::adaptor_gateway_repository_test_helpers::assert_stops_at_each_checkpoint;
use crate::test_support_git::create_initial_commit;
use crate::test_support_git::create_test_repo;

#[test]
pub fn test_ブランチ参照_各操作で停止を保持する() {
    // Given
    let (dir, repo) = create_test_repo();
    create_initial_commit(&repo);
    let path = dir.path().to_str().unwrap();
    // When / Then
    assert_stops_at_each_checkpoint(|| list_branches(path));
    assert_stops_at_each_checkpoint(|| get_current_branch(path));
}

#[test]
pub fn test_ブランチ変更_各操作の停止で後続へ進まない() {
    // Given / When / Then
    assert_stops_at_each_checkpoint(|| {
        let (dir, repo) = create_test_repo();
        create_initial_commit(&repo);
        git_create_branch(dir.path().to_str().unwrap(), "feature")
    });
}
pub(crate) mod branch_gateway_tests {
    use super::*;

    use git2::build::CheckoutBuilder;
    use git2::BranchType;
    use releashd::test_support::integration::platform::detect_default_branch;
    use releashd::test_support::integration::repository::get_current_branch;
    use releashd::test_support::integration::repository::git_create_branch;

    use std::path::Path;

    fn path_str(p: &Path) -> String {
        p.to_str().unwrap().to_string()
    }

    #[test]
    pub fn test_現在ブランチ取得_初回コミット前後と切り離したheadを区別する() {
        // Given
        let (dir, repo) = create_test_repo();
        let path = path_str(dir.path());
        repo.set_head("refs/heads/main").unwrap();
        // When / Then
        assert_eq!(get_current_branch(&path).unwrap(), "(no commits)");
        let oid = create_initial_commit(&repo);
        assert_eq!(get_current_branch(&path).unwrap(), "main");
        repo.set_head_detached(oid).unwrap();
        assert_eq!(
            get_current_branch(&path).unwrap(),
            format!("({})", &oid.to_string()[..7])
        );
    }

    #[test]
    pub fn test_ブランチ作成_新しいブランチに切り替え同名の再作成を拒否する() {
        // Given
        let (dir, repo) = create_test_repo();
        create_initial_commit(&repo);
        let path = path_str(dir.path());
        // When
        git_create_branch(&path, "feature").unwrap();
        // Then
        assert_eq!(get_current_branch(&path).unwrap(), "feature");
        assert!(git_create_branch(&path, "feature").is_err());
    }

    #[test]
    pub fn test_ブランチ一覧_ローカルとリモート追跡のブランチを名前のまま返す() {
        // Given
        let (dir, repo) = create_test_repo();
        create_initial_commit(&repo);
        let path = path_str(dir.path());
        let current = get_current_branch(&path).unwrap();
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        for name in [current.as_str(), "feature"] {
            repo.reference(
                &format!("refs/remotes/origin/{name}"),
                head.id(),
                true,
                "test remote branch",
            )
            .unwrap();
        }
        repo.reference_symbolic(
            "refs/remotes/origin/HEAD",
            &format!("refs/remotes/origin/{current}"),
            true,
            "test remote HEAD",
        )
        .unwrap();
        // When
        let mut branches: Vec<_> = list_branches(&path)
            .unwrap()
            .into_iter()
            .map(|branch| (branch.is_remote, branch.name))
            .collect();
        branches.sort();
        // Then
        let mut expected = vec![
            (false, current.clone()),
            (true, "origin/feature".to_string()),
            (true, format!("origin/{current}")),
        ];
        expected.sort();
        assert_eq!(branches, expected);
    }

    #[test]
    pub fn test_既定ブランチ取得_mainの削除後はmasterを返す() {
        let (_dir, repo) = create_test_repo();
        repo.set_head("refs/heads/main").unwrap();
        create_initial_commit(&repo);

        let branch = detect_default_branch(&repo).unwrap().unwrap();
        assert_eq!(branch, "main");

        let head_commit = repo.head().unwrap().peel_to_commit().unwrap();
        let other = "master";
        repo.branch(other, &head_commit, false).unwrap();
        repo.set_head(&format!("refs/heads/{other}")).unwrap();
        repo.checkout_head(Some(CheckoutBuilder::new().force()))
            .unwrap();
        let mut old_branch = repo.find_branch(&branch, BranchType::Local).unwrap();
        old_branch.delete().unwrap();

        let new_default = detect_default_branch(&repo).unwrap().unwrap();
        assert_eq!(new_default, other);
    }

    #[test]
    pub fn test_既定ブランチ検出_remote_head() {
        let (_dir, repo) = create_test_repo();
        repo.set_head("refs/heads/main").unwrap();
        create_initial_commit(&repo);

        let head = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("develop", &head, false).unwrap();

        repo.reference(
            "refs/remotes/origin/develop",
            head.id(),
            true,
            "test remote branch",
        )
        .unwrap();
        repo.reference_symbolic(
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/develop",
            true,
            "test remote HEAD",
        )
        .unwrap();

        repo.set_head("refs/heads/develop").unwrap();
        repo.checkout_head(Some(CheckoutBuilder::new().force()))
            .unwrap();
        repo.find_branch("main", BranchType::Local)
            .unwrap()
            .delete()
            .unwrap();

        let result = detect_default_branch(&repo).unwrap();
        assert_eq!(result, Some("develop".to_string()));
    }
}
