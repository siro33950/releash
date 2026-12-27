use releashd::test_support::integration::fixtures::repository_state_CountingScanner as CountingScanner;
use releashd::test_support::integration::fixtures::repository_state_TestRepositoryStateRepository as TestRepositoryStateRepository;
pub(crate) mod tests {
    fn test_service_with_notifier(
        scanner: Arc<EmptyScanner>,
        subscriptions: releashd::test_support::integration::subscriptions::StateSubscriptionUsecase,
    ) -> RepositoryStateService {
        RepositoryStateService::new(
            Arc::new(TestRepositoryStateRepository),
            scanner,
            subscriptions,
            Arc::new(NoopRepositoryStateWatcher),
            Arc::new(TestRepositoryStateWorkerRuntime),
            Arc::new(CanonicalWorktreePathNormalizer),
            releashd::test_support::integration::subscriptions::repository_driver(),
        )
    }
    use super::*;
    use releashd::test_support::integration::fixtures::repository_state_EmptyScanner as EmptyScanner;

    use releashd::test_support::integration::platform::RepositoryStateService;
    use std::sync::Arc;

    use crate::usecase_repository_state_test_helpers_runtime::CanonicalWorktreePathNormalizer;
    use releashd::test_support::integration::platform::IdentityWorktreePathNormalizer;
    use releashd::test_support::integration::platform::InvalidateReason;
    use releashd::test_support::integration::platform::NoopRepositoryStateWatcher;
    use releashd::test_support::integration::platform::TestRepositoryStateWorkerRuntime;
    use std::time::Duration;

    use releashd::test_support::integration::subscriptions::CapturingNotifier;

    #[test]
    pub fn real_repo_dirty_count_matches_legacy_count_for_untracked_rename_and_typechange() {
        let (dir, repo) = crate::test_support_git::create_test_repo();
        crate::test_support_git::create_initial_commit(&repo);
        crate::test_support_git::add_and_commit(&repo, "rename-old.txt", "old", "add old");
        crate::test_support_git::add_and_commit(&repo, "typechange", "file", "add typechange");

        std::fs::create_dir_all(dir.path().join("untracked-dir").join("nested")).unwrap();
        std::fs::write(
            dir.path()
                .join("untracked-dir")
                .join("nested")
                .join("file.txt"),
            "new",
        )
        .unwrap();
        std::fs::rename(
            dir.path().join("rename-old.txt"),
            dir.path().join("rename-new.txt"),
        )
        .unwrap();
        std::fs::remove_file(dir.path().join("typechange")).unwrap();
        std::fs::create_dir(dir.path().join("typechange")).unwrap();
        std::fs::write(dir.path().join("typechange").join("child.txt"), "child").unwrap();

        let path = dir.path().to_str().unwrap();
        let status = releashd::test_support::integration::repository::get_git_status(path).unwrap();
        let scanner = Arc::new(CountingScanner::with_status(
            status.into_iter().map(Into::into).collect(),
        ));
        let service = RepositoryStateService::new(
            Arc::new(TestRepositoryStateRepository),
            scanner,
            releashd::test_support::integration::subscriptions::test_subscriptions(),
            Arc::new(NoopRepositoryStateWatcher),
            Arc::new(TestRepositoryStateWorkerRuntime),
            Arc::new(IdentityWorktreePathNormalizer),
            releashd::test_support::integration::subscriptions::repository_driver(),
        );

        let legacy =
            releashd::test_support::integration::repository::get_worktree_dirty_count(path)
                .unwrap();
        let snapshot_count = service.get_snapshot(path).unwrap().status.len() as u32;

        assert_eq!(snapshot_count, legacy);
    }

    #[cfg(unix)]
    #[tokio::test]
    pub async fn canonical_state_notifies_each_subscriber_path_alias() {
        let scanner = Arc::new(EmptyScanner);
        let subscriptions =
            releashd::test_support::integration::subscriptions::test_subscriptions();
        let notifier = Arc::new(CapturingNotifier::repositories(&subscriptions));
        let service = test_service_with_notifier(scanner, subscriptions);
        let dir = tempfile::TempDir::new().unwrap();
        let alias_parent = tempfile::TempDir::new().unwrap();
        let alias = alias_parent.path().join("alias");
        std::os::unix::fs::symlink(dir.path(), &alias).unwrap();

        let original_path = dir.path().to_str().unwrap();
        let alias_path = alias.to_str().unwrap();
        service.subscribe(original_path).unwrap();
        service.subscribe(alias_path).unwrap();
        let state = service.ensure_watching(original_path).unwrap();
        notifier.take();

        state.invalidate(InvalidateReason::change());

        releashd::test_support::wait_until(
            Duration::from_secs(1),
            "alias notification",
            async || notifier.take(),
            |events| {
                events.iter().any(|paths| {
                    paths.iter().any(|path| path == original_path)
                        && paths.iter().any(|path| path == alias_path)
                })
            },
        )
        .await;
    }
}
