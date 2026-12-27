pub(crate) mod tests {

    use releashd::test_support::integration::platform::FileStatusDto;
    use releashd::test_support::integration::platform::RepositoryScanner;
    use releashd::test_support::integration::repository::DefaultRepositoryScanner;
    use std::sync::Arc;

    #[test]
    pub fn default_scanner_matches_existing_usecase_read_models_for_real_repo() {
        let (dir, repo) = crate::test_support_git::create_test_repo();
        crate::test_support_git::create_initial_commit(&repo);
        crate::test_support_git::add_and_commit(&repo, "staged.txt", "before\n", "add staged");
        crate::test_support_git::add_and_commit(&repo, "unstaged.txt", "before\n", "add unstaged");
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("feature", &head, false).unwrap();

        std::fs::write(dir.path().join("staged.txt"), "before\nafter\n").unwrap();
        {
            let mut index = repo.index().unwrap();
            index.add_path(std::path::Path::new("staged.txt")).unwrap();
            index.write().unwrap();
        }
        std::fs::write(dir.path().join("unstaged.txt"), "changed\n").unwrap();
        std::fs::write(dir.path().join("untracked.txt"), "new\n").unwrap();

        let repository =
            Arc::new(releashd::test_support::integration::platform::build_repository_usecase());
        let scanner = DefaultRepositoryScanner::new(
            repository.clone(),
            Arc::new(releashd::test_support::integration::settings::repository_config_usecase()),
        );
        let repo_path = dir.path().to_str().unwrap();

        releashd::test_support::integration::repository::reset_status_walk_count_for_tests();
        let snapshot = scanner.scan(repo_path).unwrap();
        assert_eq!(
            releashd::test_support::integration::repository::status_walk_count_for_tests(),
            1
        );

        let expected_status: Vec<FileStatusDto> =
            releashd::test_support::integration::repository::get_git_status(repo_path)
                .unwrap()
                .into_iter()
                .map(Into::into)
                .collect();
        assert_eq!(snapshot.status, expected_status);
        assert_eq!(snapshot.dirty_count, 3);
        assert_eq!(
            scanner.scan_worktrees(repo_path).unwrap(),
            repository.list_working_worktrees(repo_path).unwrap()
        );
    }

    #[tokio::test]
    pub async fn default_scanner_prunes_stale_branch_bases_after_committed_cold_start_scan() {
        let (dir, repo) = crate::test_support_git::create_test_repo();
        crate::test_support_git::create_initial_commit(&repo);
        let branch_name = repo.head().unwrap().shorthand().unwrap().to_string();
        {
            let mut config = repo.config().unwrap();
            config
                .set_str(&format!("branch.{branch_name}.releash-base"), "main")
                .unwrap();
            config
                .set_str("branch.deleted.releash-base", "main")
                .unwrap();
        }

        let repository =
            Arc::new(releashd::test_support::integration::platform::build_repository_usecase());
        let config = Arc::new(
            releashd::test_support::integration::settings::AppConfig::new(
                Default::default(),
                dir.path().join("releash.toml"),
            ),
        );
        let settings = Arc::new(
            releashd::test_support::integration::settings::RepositoryConfigUsecase::new(
                config.clone(),
                Arc::new(releashd::test_support::integration::repository::GitGateway::new(config)),
                Default::default(),
            ),
        );
        let scanner = Arc::new(DefaultRepositoryScanner::new(repository, settings));
        let state = releashd::test_support::integration::platform::WorktreeState::new(
            dir.path().to_str().unwrap().to_string(),
            true,
            scanner,
            releashd::test_support::integration::subscriptions::test_subscriptions(),
            Arc::new(
                releashd::test_support::integration::platform::TestRepositoryStateWorkerRuntime,
            ),
            releashd::test_support::integration::subscriptions::scan_driver(
                std::time::Duration::ZERO,
            ),
        );

        state.invalidate(releashd::test_support::integration::platform::InvalidateReason::change());
        // Then
        let current = format!("branch.{branch_name}.releash-base");
        let (_, base, _) = releashd::test_support::wait_until(
            std::time::Duration::from_secs(10),
            "initial scan committed and branch.deleted.releash-base removed",
            async || {
                let config = repo.config().unwrap().snapshot().unwrap();
                (
                    state.snapshot_for_read().version,
                    config.get_string(&current),
                    config.get_string("branch.deleted.releash-base"),
                )
            },
            |(version, _, deleted)| {
                *version >= 1
                    && matches!(deleted, Err(error) if error.code() == git2::ErrorCode::NotFound)
            },
        )
        .await;
        assert_eq!(base.unwrap(), "main");
    }
}
