use crate::test_support_git::add_and_commit;
use crate::test_support_git::create_initial_commit;
use releashd::test_support::integration::platform::OperationContext;
use releashd::test_support::integration::workflow::ConfiguredWorktreeGateway;
use releashd::test_support::integration::workflow::IsolatedWorktree;
use releashd::test_support::integration::workflow::IsolatedWorktreeService;
use releashd::test_support::integration::workflow::ManagedWorktreeService;
use releashd::test_support::integration::workflow::RepositoryIsolatedWorktreeGateway;
use std::sync::Arc;

fn worktree_for_attempt(root: &str, id: &str, attempt: u32) -> IsolatedWorktree {
    let id =
        releashd::test_support::integration::workflow::NodeExecutionId::new(id.into()).unwrap();
    IsolatedWorktree::for_attempt(root, &id, attempt)
}

fn repository() -> (tempfile::TempDir, git2::Repository, String) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("repository");
    let repo = git2::Repository::init(&path).unwrap();
    create_initial_commit(&repo);
    (
        directory,
        repo,
        path.canonicalize().unwrap().to_string_lossy().into_owned(),
    )
}

#[tokio::test]
pub async fn test_隔離生成_親のheadから生成し未コミット変更を継承しない() {
    // Given
    let (_directory, repo, root) = repository();
    let head = add_and_commit(&repo, "file", "committed", "parent");
    std::fs::write(repo.workdir().unwrap().join("file"), "uncommitted").unwrap();
    let worktree = worktree_for_attempt(&root, "node", 1);
    let gateway = RepositoryIsolatedWorktreeGateway;

    // When
    gateway.ensure_created(&root, &worktree).await.unwrap();
    let isolated = git2::Repository::open(&worktree.path).unwrap();

    // Then
    assert_eq!(isolated.head().unwrap().target(), Some(head));
    assert_eq!(
        isolated.head().unwrap().shorthand().unwrap(),
        worktree.branch.as_str()
    );
    assert_eq!(
        std::fs::read_to_string(format!("{}/file", worktree.path)).unwrap(),
        "committed"
    );
    assert_eq!(
        std::fs::read_to_string(format!("{root}/file")).unwrap(),
        "uncommitted"
    );
    assert!(!std::path::Path::new(&worktree.path).starts_with(&root));
    assert_eq!(gateway.repository_root(&worktree.path).await.unwrap(), root);
}

#[tokio::test]
pub async fn test_隔離生成_入れ子は直近親のheadを使いslotと再試行を独立させる() {
    // Given
    let (_directory, repo, root) = repository();
    let root_head = add_and_commit(&repo, "file", "root", "root");
    let gateway = RepositoryIsolatedWorktreeGateway;
    let parent = worktree_for_attempt(&root, "parent", 1);
    gateway.ensure_created(&root, &parent).await.unwrap();
    let parent_repo = git2::Repository::open(&parent.path).unwrap();
    let parent_head = add_and_commit(&parent_repo, "file", "parent", "parent");
    let first = worktree_for_attempt(&root, "slot-one", 1);
    let second = worktree_for_attempt(&root, "slot-two", 1);
    let retry = worktree_for_attempt(&root, "slot-retry", 2);

    // When
    gateway.ensure_created(&parent.path, &first).await.unwrap();
    std::fs::write(format!("{}/file", first.path), "attempt one").unwrap();
    gateway.ensure_created(&parent.path, &second).await.unwrap();
    gateway.ensure_created(&parent.path, &retry).await.unwrap();

    // Then
    for child in [&second, &retry] {
        let child_repo = git2::Repository::open(&child.path).unwrap();
        assert_eq!(child_repo.head().unwrap().target(), Some(parent_head));
        assert_eq!(
            std::fs::read_to_string(format!("{}/file", child.path)).unwrap(),
            "parent"
        );
    }
    assert_eq!(repo.head().unwrap().target(), Some(root_head));
    assert_eq!(
        std::fs::read_to_string(format!("{root}/file")).unwrap(),
        "root"
    );
    assert_eq!(
        std::fs::read_to_string(format!("{}/file", parent.path)).unwrap(),
        "parent"
    );
    assert_eq!(
        std::fs::read_to_string(format!("{}/file", first.path)).unwrap(),
        "attempt one"
    );
}

#[tokio::test]
pub async fn test_隔離生成_衝突時は既存branchとworktreeを削除しない() {
    // Given
    let (_directory, _repo, root) = repository();
    let gateway = RepositoryIsolatedWorktreeGateway;
    let first = worktree_for_attempt(&root, "node", 1);
    gateway.ensure_created(&root, &first).await.unwrap();
    std::fs::write(format!("{}/keep", first.path), "keep").unwrap();

    // When
    let isolated = git2::Repository::open(&first.path).unwrap();
    isolated
        .set_head_detached(isolated.head().unwrap().target().unwrap())
        .unwrap();
    let error = gateway.ensure_created(&root, &first).await.unwrap_err();

    // Then
    assert!(!error.to_string().is_empty());
    assert_eq!(
        std::fs::read_to_string(format!("{}/keep", first.path)).unwrap(),
        "keep"
    );
    assert!(git2::Repository::open(&first.path).is_ok());
}

#[tokio::test]
pub async fn test_隔離生成_headが未生成のrepositoryは失敗する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("empty");
    git2::Repository::init(&root).unwrap();
    let root = root.to_str().unwrap();
    let worktree = worktree_for_attempt(root, "node", 1);

    // When
    let result = RepositoryIsolatedWorktreeGateway
        .ensure_created(root, &worktree)
        .await;

    // Then
    assert!(result.is_err());
    assert!(!std::path::Path::new(&worktree.path).exists());
}

#[tokio::test]
pub async fn test_隔離生成確認_同じattemptの登録とbranchとpathが揃えば変更を保って再利用できる() {
    // Given
    let (_directory, repo, root) = repository();
    let gateway = RepositoryIsolatedWorktreeGateway;
    let worktree = worktree_for_attempt(&root, "node", 1);
    assert!(!gateway.exists(&worktree.path).await.unwrap());
    gateway.ensure_created(&root, &worktree).await.unwrap();
    let isolated = git2::Repository::open(&worktree.path).unwrap();
    let head = add_and_commit(&isolated, "file", "isolated", "isolated");
    std::fs::write(format!("{}/keep", worktree.path), "uncommitted").unwrap();
    add_and_commit(&repo, "file", "parent advanced", "parent");

    // When / Then
    gateway.ensure_created(&root, &worktree).await.unwrap();
    gateway
        .ensure_created(&worktree.path, &worktree)
        .await
        .unwrap();
    assert_eq!(isolated.head().unwrap().target(), Some(head));
    assert_eq!(
        std::fs::read_to_string(format!("{}/keep", worktree.path)).unwrap(),
        "uncommitted"
    );
    assert!(!gateway
        .exists(&worktree_for_attempt(&root, "node", 2).path)
        .await
        .unwrap());
}

#[tokio::test]
pub async fn test_隔離生成確認_branchだけが存在する場合は生成済みと扱わない() {
    // Given
    let (_directory, repo, root) = repository();
    let gateway = RepositoryIsolatedWorktreeGateway;
    let worktree = worktree_for_attempt(&root, "node", 1);
    repo.branch(
        &worktree.branch,
        &repo.head().unwrap().peel_to_commit().unwrap(),
        false,
    )
    .unwrap();

    // When / Then
    assert!(!gateway.exists(&worktree.path).await.unwrap());
    assert!(gateway.ensure_created(&root, &worktree).await.is_err());
    assert!(!std::path::Path::new(&worktree.path).exists());
}

#[tokio::test]
pub async fn test_隔離生成確認_branch不一致と実体喪失は再利用せず失敗する() {
    // Given
    let (_directory, _repo, root) = repository();
    let gateway = RepositoryIsolatedWorktreeGateway;
    let worktree = worktree_for_attempt(&root, "node", 1);
    gateway.ensure_created(&root, &worktree).await.unwrap();
    let isolated = git2::Repository::open(&worktree.path).unwrap();
    isolated
        .set_head_detached(isolated.head().unwrap().target().unwrap())
        .unwrap();

    // When / Then
    assert!(gateway.ensure_created(&root, &worktree).await.is_err());
    std::fs::remove_dir_all(&worktree.path).unwrap();
    assert!(gateway.ensure_created(&root, &worktree).await.is_err());
    assert!(!std::path::Path::new(&worktree.path).exists());
}

#[tokio::test]
pub async fn test_隔離生成確認_同名登録でもpathまたはrepositoryが違えば再利用しない() {
    // Given
    let (_directory, _repo, root) = repository();
    let (_other_directory, _other_repo, other_root) = repository();
    let gateway = RepositoryIsolatedWorktreeGateway;
    let worktree = worktree_for_attempt(&root, "node", 1);
    let other = worktree_for_attempt(&other_root, "node", 1);
    gateway.ensure_created(&root, &worktree).await.unwrap();
    gateway.ensure_created(&other_root, &other).await.unwrap();

    // When / Then
    assert!(gateway.ensure_created(&root, &other).await.is_err());
    std::fs::copy(
        format!("{}/.git", other.path),
        format!("{}/.git", worktree.path),
    )
    .unwrap();
    assert!(gateway.ensure_created(&root, &worktree).await.is_err());
}

#[tokio::test]
pub async fn test_隔離worktree_全入口で期限切れと取り消しの分類を保持する() {
    use connectrpc::ErrorCode;
    use releashd::test_support::integration::platform::Deadline;
    use releashd::test_support::integration::platform::OperationContext;
    use releashd::test_support::integration::transport::ConnectFailure;

    use std::time::Instant;
    // Given
    let (_directory, repo, root) = repository();
    let gateway = RepositoryIsolatedWorktreeGateway;
    let worktree = worktree_for_attempt(&root, "stopped", 1);
    let token = tokio_util::sync::CancellationToken::new();
    token.cancel();
    for (context, expected) in [
        (
            OperationContext::new(None, Arc::new(token)),
            ErrorCode::Canceled,
        ),
        (
            OperationContext::default().with_deadline(Deadline::new(Instant::now())),
            ErrorCode::DeadlineExceeded,
        ),
    ] {
        // When / Then
        releashd::test_support::integration::platform::scope(context, async {
            assert_eq!(
                gateway
                    .repository_root(&root)
                    .await
                    .unwrap_err()
                    .connect_code(),
                expected
            );
            assert_eq!(
                gateway
                    .ensure_created(&root, &worktree)
                    .await
                    .unwrap_err()
                    .connect_code(),
                expected
            );
        })
        .await;
        assert!(!std::path::Path::new(&worktree.path).exists());
        assert!(repo
            .find_branch(&worktree.branch, git2::BranchType::Local)
            .is_err());
    }
}

#[test]
pub fn test_managed_worktree解決_各操作の停止で別repositoryへ進まない() {
    use crate::adaptor_gateway_repository_test_helpers::assert_stops_at_each_checkpoint;
    // Given
    let (_directory, _repo, root) = repository();
    let (_second_directory, _second_repo, second_root) = repository();
    let gateway = ConfiguredWorktreeGateway::new(
        Arc::new(releashd::test_support::integration::platform::build_repository_usecase()),
        vec![root.clone(), second_root],
    );
    // When / Then
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    assert_stops_at_each_checkpoint(|| runtime.block_on(gateway.resolve(&root)));
}

#[tokio::test]
pub async fn test_隔離生成確認_validateの停止を後続のパス検証エラーへ変えない() {
    use releashd::test_support::integration::platform::Cancellation;

    use std::sync::atomic::AtomicUsize;
    use std::sync::atomic::Ordering;
    struct CancelAfterValidate(AtomicUsize);
    impl Cancellation for CancelAfterValidate {
        fn is_cancelled(&self) -> bool {
            self.0.fetch_add(1, Ordering::SeqCst) >= 5
        }
    }
    // Given
    let (_directory, _repo, root) = repository();
    let gateway = RepositoryIsolatedWorktreeGateway;
    let mut worktree = worktree_for_attempt(&root, "validate", 1);
    gateway.ensure_created(&root, &worktree).await.unwrap();
    let name = std::path::Path::new(&worktree.path).file_name().unwrap();
    worktree.path = std::path::Path::new(&root)
        .join("missing")
        .join(name)
        .to_string_lossy()
        .into_owned();
    let cancellation = Arc::new(CancelAfterValidate(AtomicUsize::new(0)));
    // When
    let result = releashd::test_support::integration::platform::scope(
        OperationContext::new(None, cancellation.clone()),
        gateway.ensure_created(&root, &worktree),
    )
    .await;
    // Then
    use releashd::test_support::integration::transport::ConnectFailure;
    assert_eq!(
        result.unwrap_err().connect_code(),
        connectrpc::ErrorCode::Canceled
    );
    assert_eq!(cancellation.0.load(Ordering::SeqCst), 6);
}
pub(crate) mod tests {

    use releashd::test_support::integration::platform::GitUsecase;
    use releashd::test_support::integration::workflow::canonicalize_managed_worktree_path_inner;

    fn test_usecase() -> GitUsecase {
        releashd::test_support::integration::platform::build_repository_usecase()
    }

    #[test]
    pub fn canonicalize_managed_worktree_path_accepts_configured_git_worktree_only() {
        let (repo_dir, repo) = crate::test_support_git::create_test_repo();
        crate::test_support_git::create_initial_commit(&repo);
        let worktree_parent = tempfile::TempDir::new().unwrap();
        let worktree_path = worktree_parent.path().join("managed-wt");
        repo.worktree("managed-wt", &worktree_path, None).unwrap();

        let usecase = test_usecase();
        let canonical = worktree_path.canonicalize().unwrap();
        let accepted = canonicalize_managed_worktree_path_inner(
            &usecase,
            vec![repo_dir.path().to_string_lossy().to_string()],
            worktree_path.join(".").to_string_lossy().to_string(),
        )
        .unwrap();
        assert_eq!(std::path::PathBuf::from(accepted), canonical);

        let outside = tempfile::TempDir::new().unwrap();
        std::fs::create_dir_all(outside.path()).unwrap();
        let err = canonicalize_managed_worktree_path_inner(
            &usecase,
            vec![repo_dir.path().to_string_lossy().to_string()],
            outside.path().to_string_lossy().to_string(),
        )
        .unwrap_err();
        assert!(err.to_string().contains("not a configured git worktree"));
    }
}

mod managed_worktrees {
    use releashd::test_support::integration::platform::Deadline;
    use releashd::test_support::integration::platform::OperationContext;
    use releashd::test_support::integration::platform::OperationStopped;
    use releashd::test_support::integration::repository::AppConfig;
    use releashd::test_support::integration::repository::AppConfigRepository;
    use releashd::test_support::integration::settings::AppConfigError;
    use releashd::test_support::integration::transport::ConnectFailure;
    use releashd::test_support::integration::workflow::AppConfigManagedWorktreeResolver;
    use releashd::test_support::integration::workflow::ManagedWorktreeService;
    use releashd::test_support::integration::workflow::WorkflowError;
    use releashd::test_support::integration::workflow::WorkflowTechnicalFailure;
    use std::sync::Arc;

    struct Config(AppConfig);
    impl AppConfigRepository for Config {
        fn load(&self) -> Result<AppConfig, AppConfigError> {
            Ok(self.0.clone())
        }
        fn save(&self, _: AppConfig) -> Result<(), AppConfigError> {
            unreachable!()
        }
    }

    #[tokio::test]
    pub async fn test_managed_worktree非同期解決_期限と取消の分類をruntimeまで保持する() {
        // Given
        let (dir, repo) = crate::test_support_git::create_test_repo();
        crate::test_support_git::create_initial_commit(&repo);
        let root = dir.path().to_str().unwrap().to_string();
        let mut config = releashd::test_support::integration::settings::config_to_domain(
            &releashd::test_support::integration::settings::ReleashConfig::default(),
        );
        assert!(config.add_repo_path(&root));
        let resolver = AppConfigManagedWorktreeResolver::new(
            Arc::new(releashd::test_support::integration::platform::build_repository_usecase()),
            Arc::new(Config(config)),
        );
        for expire in [false, true] {
            let token = tokio_util::sync::CancellationToken::new();
            if !expire {
                token.cancel();
            }
            let context = OperationContext::new(
                expire.then(|| Deadline::new(std::time::Instant::now())),
                Arc::new(token),
            );
            // When
            let error = releashd::test_support::integration::platform::scope(
                context,
                resolver.resolve(&root),
            )
            .await
            .unwrap_err();
            // Then
            let stopped = if expire {
                OperationStopped::Expired
            } else {
                OperationStopped::Cancelled
            };
            assert_eq!(
                error.connect_code(),
                releashd::test_support::integration::platform::TechnicalFailure::from(stopped)
                    .connect_code()
            );
            assert!(
                matches!(error, WorkflowError::Technical(WorkflowTechnicalFailure::Failure(value)) if value == stopped.into())
            );
        }
        assert!(resolver.resolve(&root).await.is_ok());
        assert!(matches!(
            resolver
                .resolve(&dir.path().join("missing").to_string_lossy())
                .await,
            Err(WorkflowError::Validation(_))
        ));
    }

    #[tokio::test]
    async fn test_作業ツリー解決_実体とリンクの登録で先に登録した実体の信用を使う() {
        use releashd::test_support::integration::workflow::RepositoryTrust;
        // Given
        let (dir, repo) = crate::test_support_git::create_test_repo();
        crate::test_support_git::create_initial_commit(&repo);
        let root = dir.path().to_str().unwrap();
        let parent = tempfile::tempdir().unwrap();
        let alias = parent.path().join("alias");
        std::os::unix::fs::symlink(root, &alias).unwrap();
        let linked = alias.to_str().unwrap();
        let mut config = releashd::test_support::integration::settings::config_to_domain(
            &releashd::test_support::integration::settings::ReleashConfig::default(),
        );
        assert!(config.add_repo_path(root));
        assert!(config.add_repo_path(linked));
        config.decide_repository_trust(linked, true).unwrap();
        let resolver = AppConfigManagedWorktreeResolver::new(
            Arc::new(releashd::test_support::integration::platform::build_repository_usecase()),
            Arc::new(Config(config)),
        );
        // When
        let resolved = resolver.resolve(linked).await.unwrap();
        // Then
        assert_eq!(resolved.repository(), root);
        assert_eq!(resolved.trust(), RepositoryTrust::Undecided);
    }

    #[tokio::test]
    async fn test_managed_worktree非同期解決_登録済みrepositoryのworktreeだけを解決する() {
        // Given
        let (registered_dir, registered_repo) = crate::test_support_git::create_test_repo();
        crate::test_support_git::create_initial_commit(&registered_repo);
        let (_unregistered_dir, unregistered_repo) = crate::test_support_git::create_test_repo();
        crate::test_support_git::create_initial_commit(&unregistered_repo);
        let worktree_parent = tempfile::TempDir::new().unwrap();
        let registered = worktree_parent.path().join("registered-wt");
        registered_repo
            .worktree("registered-wt", &registered, None)
            .unwrap();
        let unregistered = worktree_parent.path().join("unregistered-wt");
        unregistered_repo
            .worktree("unregistered-wt", &unregistered, None)
            .unwrap();
        let mut config = releashd::test_support::integration::settings::config_to_domain(
            &releashd::test_support::integration::settings::ReleashConfig::default(),
        );
        let registered_path = registered_dir.path().to_string_lossy();
        assert!(config.add_repo_path(&registered_path));
        config
            .decide_repository_trust(&registered_path, true)
            .unwrap();
        let resolver = AppConfigManagedWorktreeResolver::new(
            Arc::new(releashd::test_support::integration::platform::build_repository_usecase()),
            Arc::new(Config(config)),
        );

        // When
        let accepted = resolver
            .resolve(&registered.join(".").to_string_lossy())
            .await
            .unwrap();
        assert_eq!(accepted.repository(), registered_path);
        assert_eq!(
            accepted.trust(),
            releashd::test_support::integration::workflow::RepositoryTrust::Trusted
        );
        assert!(!resolver.has_repository_layer(&accepted).await.unwrap());
        std::fs::write(registered.join(".releash"), "file").unwrap();
        assert!(!resolver.has_repository_layer(&accepted).await.unwrap());
        std::fs::remove_file(registered.join(".releash")).unwrap();
        std::fs::create_dir(registered.join(".releash")).unwrap();
        assert!(resolver.has_repository_layer(&accepted).await.unwrap());
        // Given
        std::fs::remove_dir(registered.join(".releash")).unwrap();
        std::os::unix::fs::symlink(".releash", registered.join(".releash")).unwrap();
        // When
        let layer = resolver.has_repository_layer(&accepted).await;
        // Then
        assert!(matches!(layer, Err(WorkflowError::Technical(_))));
        // When
        let rejected = resolver.resolve(&unregistered.to_string_lossy()).await;

        // Then
        assert_eq!(
            std::path::PathBuf::from(accepted.path()),
            registered.canonicalize().unwrap()
        );
        assert!(matches!(
            rejected,
            Err(WorkflowError::Validation(message))
                if message.contains("not a configured git worktree")
        ));
    }
}
