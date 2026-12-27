use releashd::test_support::integration::platform::Fetched;
use releashd::test_support::integration::platform::GitHostError;
use releashd::test_support::integration::platform::GitHostProvider;
use releashd::test_support::integration::platform::GitHostUsecase;
use releashd::test_support::integration::platform::IssueInfo;
use releashd::test_support::integration::platform::PrInfo;
use releashd::test_support::integration::platform::PrState;
use releashd::test_support::integration::platform::PrStatus;
use releashd::test_support::integration::platform::RepoPathsUsecase;
use releashd::test_support::integration::platform::RepositoryStateService;
use releashd::test_support::integration::platform::{
    ActionsJobId, NewPullRequest, PrCommentText, PullRequest,
};
use releashd::test_support::integration::platform::{IssueCriteria, IssueOptions, IssuePage};
use releashd::test_support::integration::workspace::WorkspaceList;
use releashd::test_support::integration::workspace::WorkspaceListUsecase;
use releashd::test_support::integration::workspace::WorkspaceListWorktree;
use std::sync::Arc;

use crate::usecase_repository_state_test_helpers_runtime::CanonicalWorktreePathNormalizer;
use releashd::test_support::integration::platform::NoopRepositoryStateWatcher;
use releashd::test_support::integration::platform::TestRepositoryStateWorkerRuntime;
use releashd::test_support::integration::repository::RepoPathsRepository;
use releashd::test_support::integration::repository::{AppConfig, AppConfigRepository};
use releashd::test_support::integration::settings::{
    AppConfigError, TelemetryConfig, WorkflowConfig,
};
use releashd::test_support::integration::subscriptions::StateChangeSource;
use std::time::Duration;

#[derive(Default)]
struct Paths(parking_lot::RwLock<Vec<String>>);

impl RepoPathsRepository for Paths {
    fn get(&self) -> Vec<String> {
        self.0.read().clone()
    }
}

impl AppConfigRepository for Paths {
    fn load(&self) -> Result<AppConfig, AppConfigError> {
        Ok(AppConfig::new(
            false,
            false,
            self.0.read().clone(),
            Default::default(),
            String::new(),
            String::new(),
            TelemetryConfig {
                crash_reporting: false,
                performance_telemetry: false,
            },
            WorkflowConfig {
                approval_auto_approve: false,
            },
            std::collections::HashMap::new(),
            std::collections::HashMap::new(),
        ))
    }

    fn save(&self, config: AppConfig) -> Result<(), AppConfigError> {
        *self.0.write() = config.repo_paths().to_vec();
        Ok(())
    }
}

/// 取得を `release` まで止められる PR の取得元。
struct PullRequests {
    status: PrStatus,
    release: Option<Arc<parking_lot::Mutex<std::sync::mpsc::Receiver<()>>>>,
}

#[async_trait::async_trait]
impl GitHostProvider for PullRequests {
    async fn fetch_pull_request(&self, _: &str, _: u64) -> Result<PullRequest, GitHostError> {
        panic!("unused")
    }
    async fn create_pull_request(
        &self,
        _: &str,
        _: &str,
        _: &NewPullRequest,
    ) -> Result<(), GitHostError> {
        panic!("unused")
    }
    async fn post_pull_request_comment(
        &self,
        _: &str,
        _: u64,
        _: &PrCommentText,
    ) -> Result<(), GitHostError> {
        panic!("unused")
    }
    async fn fetch_check_log(&self, _: &str, _: ActionsJobId) -> Result<String, GitHostError> {
        panic!("unused")
    }

    async fn fetch_pr_status(&self, _: &str) -> Result<PrStatus, GitHostError> {
        if let Some(release) = &self.release {
            let release = release.clone();
            releashd::test_support::integration::platform::spawn_blocking(move || {
                release.lock().recv_timeout(Duration::from_secs(5))
            })
            .await
            .unwrap()
            .map_err(|error| {
                GitHostError::External(format!(
                    "waiting for PR release signal, receive failed: {error}"
                ))
            })?;
        }
        Ok(self.status.clone())
    }
    async fn list_open_issues(
        &self,
        _: &str,
        _: &IssueCriteria,
        _: std::num::NonZeroUsize,
    ) -> Result<IssuePage, GitHostError> {
        panic!("unused")
    }
    async fn fetch_issue(&self, _: &str, _: u64) -> Result<Option<IssueInfo>, GitHostError> {
        panic!("unused")
    }
    async fn fetch_issue_options(&self, _: &str) -> Result<IssueOptions, GitHostError> {
        panic!("unused")
    }
}

struct Fixture {
    usecase: WorkspaceListUsecase,
    repository_state: Arc<RepositoryStateService>,
    repositories: Arc<RepoPathsUsecase>,
    subscriptions: releashd::test_support::integration::subscriptions::StateSubscriptionUsecase,
    repo: git2::Repository,
    path: String,
    main_branch: String,
    worktrees: tempfile::TempDir,
    _repo_dir: tempfile::TempDir,
    _data_dir: tempfile::TempDir,
}

impl Fixture {
    fn new(pull_requests: PullRequests) -> Self {
        let (repo_dir, repo) = crate::test_support_git::create_test_repo();
        crate::test_support_git::create_initial_commit(&repo);
        let path = repo_dir
            .path()
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let main_branch = repo.head().unwrap().shorthand().unwrap().to_string();
        let data_dir = tempfile::tempdir().unwrap();
        let subscriptions =
            releashd::test_support::integration::subscriptions::test_subscriptions();
        let repository =
            Arc::new(releashd::test_support::integration::platform::build_repository_usecase());
        let paths = Arc::new(Paths(parking_lot::RwLock::new(vec![path.clone()])));
        let repositories = Arc::new(RepoPathsUsecase::new(
            paths.clone(),
            paths,
            subscriptions.clone(),
            Default::default(),
        ));
        let repository_state = Arc::new(RepositoryStateService::new(
            Arc::new(
                releashd::test_support::integration::repository::RepositoryStateRepositoryGateway::new(
                    repository.clone(),
                ),
            ),
            Arc::new(
                releashd::test_support::integration::repository::DefaultRepositoryScanner::new(
                    repository.clone(),
                    Arc::new(releashd::test_support::integration::settings::repository_config_usecase()),
                ),
            ),
            subscriptions.clone(),
            Arc::new(NoopRepositoryStateWatcher),
            Arc::new(TestRepositoryStateWorkerRuntime),
            Arc::new(CanonicalWorktreePathNormalizer),
            releashd::test_support::integration::subscriptions::repository_driver(),
        ));
        let workflows_dir = data_dir.path().join("workflows");
        std::fs::create_dir_all(&workflows_dir).unwrap();
        let workflow = Arc::new(
            releashd::test_support::integration::platform::build_workflow_usecase(
                data_dir.path().join("data"),
                Some(workflows_dir),
            ),
        );
        let git_host = Arc::new(
            GitHostUsecase::new(
                Arc::new(pull_requests),
                Arc::new(
                    releashd::test_support::integration::platform::LatestPrStatuses::default(),
                ),
            )
            .with_state_publisher(subscriptions.clone()),
        );
        Self {
            usecase: WorkspaceListUsecase::new(
                repositories.clone(),
                repository,
                repository_state.clone(),
                workflow,
                git_host,
            ),
            repository_state,
            repositories,
            subscriptions,
            repo,
            path,
            main_branch,
            worktrees: tempfile::tempdir().unwrap(),
            _repo_dir: repo_dir,
            _data_dir: data_dir,
        }
    }

    fn add_worktree(&self, name: &str) -> String {
        let path = self.worktrees.path().join(name);
        self.repo.worktree(name, &path, None).unwrap();
        path.canonicalize().unwrap().to_string_lossy().into_owned()
    }

    /// 一覧が求める対象を監視し、条件を満たす一覧が読めるまで待つ。
    async fn watch_until(&self, ready: impl Fn(&[WorkspaceListWorktree]) -> bool) -> WorkspaceList {
        let mut watched = std::collections::HashSet::new();
        releashd::test_support::wait_until(
            Duration::from_secs(10),
            "workspace list matches expected worktrees",
            async || {
                for path in self.usecase.watch_paths().0 {
                    if watched.insert(path.clone()) {
                        self.repository_state.start_git_dir_watching(&path).unwrap();
                    }
                }

                self.usecase.read().await.unwrap()
            },
            |list| {
                list.repositories[0]
                    .worktrees
                    .value
                    .as_deref()
                    .is_some_and(&ready)
            },
        )
        .await
    }
}

fn rows(list: &WorkspaceList) -> &[WorkspaceListWorktree] {
    list.repositories[0].worktrees.value.as_deref().unwrap()
}

#[tokio::test]
pub async fn test_一覧の読み取り_監視前は取得中を返す() {
    // Given
    let fixture = Fixture::new(PullRequests {
        status: PrStatus::default(),
        release: None,
    });
    std::fs::write(
        std::path::Path::new(&fixture.path).join("untracked.txt"),
        "new",
    )
    .unwrap();
    fixture.add_worktree("feature");

    // When
    let before = fixture.usecase.read().await.unwrap();

    // Then
    assert_eq!(before.repositories.len(), 1);
    assert_eq!(before.repositories[0].path, fixture.path);
    assert_eq!(before.repositories[0].worktrees, Fetched::default());
}

#[tokio::test]
pub async fn test_一覧の読み取り_走査後にworktreeと変更の数と実行木を並べる() {
    // Given
    let fixture = Fixture::new(PullRequests {
        status: PrStatus::default(),
        release: None,
    });
    std::fs::write(
        std::path::Path::new(&fixture.path).join("untracked.txt"),
        "new",
    )
    .unwrap();
    let feature = fixture.add_worktree("feature");

    // When
    let list = fixture
        .watch_until(|rows| {
            rows.len() == 2
                && rows[0].dirty_count.value == Some(1)
                && rows[1].dirty_count.value == Some(0)
        })
        .await;

    // Then
    let rows = rows(&list);
    assert!(list.repositories[0].worktrees.error.is_none());
    assert!(rows[0].worktree.is_main);
    assert_eq!(rows[0].worktree.branch, fixture.main_branch);
    assert_eq!(rows[0].worktree.path, fixture.path);
    assert_eq!(rows[1].worktree.branch, "feature");
    assert_eq!(rows[1].worktree.path, feature);
    assert_eq!(rows[1].dirty_count.value, Some(0));
    for row in rows {
        assert!(!row.deleting);
        assert!(row.state_pull_request.is_none());
        assert!(row.tree.error.is_none());
        assert!(row.tree.value.as_ref().unwrap().nodes().is_empty());
    }
}

#[tokio::test]
pub async fn test_手動更新_走査済みの一覧を保持し取得後にプルリクエストを通知して反映する() {
    // Given
    let (release, blocked) = std::sync::mpsc::channel();
    let fixture = Fixture::new(PullRequests {
        status: PrStatus {
            open_prs: Vec::from([(
                "feature".into(),
                PrInfo {
                    number: 42,
                    url: "https://example.test/pull/42".into(),
                    state: PrState::Open,
                    draft: false,
                },
            )]),
            completed_prs: Default::default(),
        },
        release: Some(Arc::new(parking_lot::Mutex::new(blocked))),
    });
    fixture.watch_until(|rows| rows.len() == 1).await;
    fixture.add_worktree("feature");
    // When
    let refreshing = tokio::spawn({
        let usecase = fixture.usecase.clone();
        async move { usecase.refresh().await }
    });
    let scanned = fixture.watch_until(|rows| rows.len() == 2).await;
    // Then
    assert!(!refreshing.is_finished());

    assert_eq!(rows(&scanned).len(), 2);
    assert_eq!(rows(&scanned)[1].worktree.branch, "feature");
    assert!(rows(&scanned)[1].state_pull_request.is_none());

    // When
    let mut changes =
        releashd::test_support::integration::subscriptions::changes(&fixture.subscriptions);

    release.send(()).unwrap();
    refreshing.await.unwrap();
    let mut last = None;
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let source = changes.recv().await.unwrap();
            if source == StateChangeSource::WorkspaceList {
                break;
            }
            last = Some(source);
        }
    })
    .await
    .unwrap_or_else(|_| panic!("waiting for WorkspaceList after PR update, last source: {last:?}"));

    let list = fixture.usecase.read().await.unwrap();
    // Then
    assert_eq!(
        rows(&list)[1].state_pull_request,
        Some(PrInfo {
            number: 42,
            url: "https://example.test/pull/42".into(),
            state: PrState::Open,
            draft: false,
        })
    );
}

#[tokio::test]
pub async fn test_repositoryの削除_一覧と監視の対象から外れる() {
    // Given
    let fixture = Fixture::new(PullRequests {
        status: PrStatus::default(),
        release: None,
    });
    fixture.watch_until(|rows| rows.len() == 1).await;

    // When
    fixture.repositories.remove(&fixture.path).unwrap();

    // Then
    assert!(fixture
        .usecase
        .read()
        .await
        .unwrap()
        .repositories
        .is_empty());
    assert!(fixture.usecase.watch_paths().0.is_empty());
}
