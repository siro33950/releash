use super::*;
use crate::domain::git_host::{GitHostError, IssueCriteria, IssueInfo, IssueOptions, IssuePage};
use crate::domain::git_host::{PrInfo, PrStatus};

fn worktree(path: &str, branch: &str) -> Worktree {
    Worktree {
        name: branch.to_string(),
        path: path.to_string(),
        branch: branch.to_string(),
        is_main: false,
        is_locked: false,
    }
}

fn values(path: &str, branch: &str) -> WorktreeValues {
    WorktreeValues {
        worktree: worktree(path, branch),
        deleting: false,
        dirty_count: Fetched::ready(0),
    }
}

fn failed_tree(message: &str) -> Fetched<WorkspaceTree> {
    Fetched {
        value: None,
        error: Some(failure(message)),
    }
}

fn failure(message: &str) -> crate::domain::failure::WorkFailure {
    crate::domain::failure::WorkFailure {
        kind: crate::domain::failure::Failure::Technical(
            crate::domain::failure::TechnicalFailureNature::Other,
        ),
        message: message.into(),
    }
}

#[test]
fn test_一覧の合成_各ブランチにopenと完了済みのprを対応させる() {
    // Given
    for state in [
        crate::domain::git_host::PrState::Merged,
        crate::domain::git_host::PrState::Closed,
    ] {
        let completed = PrInfo {
            number: 42,
            url: "https://example.test/42".into(),
            state,
            draft: false,
        };
        let repository = RepositoryValues {
            path: "/a".into(),
            name: "repository".into(),
            worktrees: Fetched::ready(vec![
                values("/a", "open"),
                values("/a/merged", "merged"),
                values("/a/no-pr", "no-pr"),
            ]),
            pull_requests: Fetched::ready(PrStatus {
                open_prs: Vec::from([(
                    "open".into(),
                    PrInfo {
                        number: 42,
                        url: "https://example.test/pull/42".into(),
                        state: crate::domain::git_host::PrState::Open,
                        draft: false,
                    },
                )]),
                completed_prs: vec!["open".into(), "merged".into()]
                    .into_iter()
                    .map(|name: String| {
                        (
                            name,
                            PrInfo {
                                number: 1,
                                url: "merged-url".into(),
                                state: crate::domain::git_host::PrState::Merged,
                                draft: false,
                            },
                        )
                    })
                    .collect(),
            }),
        };

        // When
        let list = compose(
            vec![
                repository,
                RepositoryValues {
                    path: "/repo".into(),
                    name: "repository".into(),
                    worktrees: Fetched::ready(vec![values("/repo", "feature")]),
                    pull_requests: Fetched::ready(PrStatus {
                        open_prs: Default::default(),
                        completed_prs: [("feature".into(), completed.clone())].into(),
                    }),
                },
            ],
            vec![Fetched::default(); 4],
        );
        // Then
        let rows = list.repositories[0].worktrees.value.as_ref().unwrap();
        assert_eq!(
            rows[0].state_pull_request,
            Some(PrInfo {
                number: 42,
                url: "https://example.test/pull/42".into(),
                state: crate::domain::git_host::PrState::Open,
                draft: false,
            })
        );
        assert!(rows[2].state_pull_request.is_none());
        assert_eq!(
            rows[1].state_pull_request.as_ref().unwrap().state,
            crate::domain::git_host::PrState::Merged
        );
        let row = &list.repositories[1].worktrees.value.as_ref().unwrap()[0];
        assert_eq!(row.state_pull_request, Some(completed));
    }
}

#[test]
fn test_一覧の合成_prが未取得ならpr情報を未設定にする() {
    // Given
    let repositories = vec![RepositoryValues {
        path: "/a".into(),
        name: "repository".into(),
        worktrees: Fetched::ready(vec![values("/a", "main")]),
        pull_requests: Fetched::default(),
    }];

    // When
    let list = compose(repositories, vec![Fetched::default()]);

    // Then
    let rows = list.repositories[0].worktrees.value.as_ref().unwrap();
    assert!(rows.iter().all(|row| row.state_pull_request.is_none()));
}

#[test]
fn test_一覧の合成_読めているworktreeの並び順に実行木を割り当て失敗と削除中を保つ() {
    // Given
    let mut deleting = values("/a/two", "two");
    deleting.deleting = true;
    deleting.dirty_count = Fetched::ready(3);
    let repositories = vec![
        RepositoryValues {
            path: "/a".into(),
            name: "owner/a".into(),
            worktrees: Fetched {
                value: Some(vec![values("/a", "one"), deleting]),
                error: Some(failure("scan failed")),
            },
            pull_requests: Fetched::default(),
        },
        RepositoryValues {
            path: "/b".into(),
            name: "b".into(),
            worktrees: Fetched {
                value: None,
                error: Some(failure("not a repository")),
            },
            pull_requests: Fetched::default(),
        },
        RepositoryValues {
            path: "/c".into(),
            name: "c".into(),
            worktrees: Fetched::ready(vec![values("/c", "three")]),
            pull_requests: Fetched::default(),
        },
    ];

    // When
    let list = compose(
        repositories,
        vec![failed_tree("one"), failed_tree("two"), failed_tree("three")],
    );

    // Then
    assert_eq!(
        list.repositories
            .iter()
            .map(|repository| (repository.path.as_str(), repository.name.as_str()))
            .collect::<Vec<_>>(),
        [("/a", "owner/a"), ("/b", "b"), ("/c", "c")]
    );
    let first = &list.repositories[0];
    assert_eq!(
        first
            .worktrees
            .error
            .as_ref()
            .map(|failure| failure.message.as_str()),
        Some("scan failed")
    );
    let rows = first.worktrees.value.as_ref().unwrap();
    assert_eq!(rows[0].tree, failed_tree("one"));
    assert_eq!(rows[1].tree, failed_tree("two"));
    assert!(rows[1].deleting);
    assert_eq!(rows[1].dirty_count, Fetched::ready(3));
    assert_eq!(
        list.repositories[1].worktrees,
        Fetched {
            value: None,
            error: Some(failure("not a repository")),
        }
    );
    let rows = list.repositories[2].worktrees.value.as_ref().unwrap();
    assert_eq!(rows[0].tree, failed_tree("three"));
}

#[test]
fn test_一覧の合成_未コミット数とprの読取失敗を未設定と区別する() {
    // Given
    let mut row = values("/repo", "main");
    row.dirty_count = Fetched {
        value: None,
        error: Some(failure("scan failed")),
    };
    let repositories = vec![RepositoryValues {
        path: "/repo".into(),
        name: "repository".into(),
        worktrees: Fetched::ready(vec![row]),
        pull_requests: Fetched {
            value: None,
            error: Some(failure("PR failed")),
        },
    }];
    // When
    let list = compose(repositories, vec![Fetched::default()]);
    // Then
    let row = &list.repositories[0].worktrees.value.as_ref().unwrap()[0];
    assert_eq!(row.dirty_count.value, None);
    assert_eq!(
        row.dirty_count
            .error
            .as_ref()
            .map(|failure| failure.message.as_str()),
        Some("scan failed")
    );
    assert_eq!(
        row.pull_request_error
            .as_ref()
            .map(|failure| failure.message.as_str()),
        Some("PR failed")
    );
}

struct RegisteredPaths(Vec<String>);

impl crate::domain::git::RepoPathsRepository for RegisteredPaths {
    fn get(&self) -> Vec<String> {
        self.0.clone()
    }
}

impl crate::domain::app_config::AppConfigRepository for RegisteredPaths {
    fn load(
        &self,
    ) -> Result<crate::domain::app_config::AppConfig, crate::domain::app_config::AppConfigError>
    {
        panic!("listing repositories must not load configuration")
    }

    fn save(
        &self,
        _: crate::domain::app_config::AppConfig,
    ) -> Result<(), crate::domain::app_config::AppConfigError> {
        panic!("listing repositories must not save configuration")
    }
}

struct UnusedGitHostProvider;

#[async_trait::async_trait]
impl crate::domain::git_host::GitHostProvider for UnusedGitHostProvider {
    async fn fetch_pull_request(
        &self,
        _: &str,
        _: u64,
    ) -> Result<crate::domain::git_host::PullRequest, crate::domain::git_host::GitHostError> {
        panic!("unused")
    }
    async fn create_pull_request(
        &self,
        _: &str,
        _: &str,
        _: &crate::domain::git_host::NewPullRequest,
    ) -> Result<(), crate::domain::git_host::GitHostError> {
        panic!("unused")
    }
    async fn post_pull_request_comment(
        &self,
        _: &str,
        _: u64,
        _: &crate::domain::git_host::PrCommentText,
    ) -> Result<(), crate::domain::git_host::GitHostError> {
        panic!("unused")
    }
    async fn fetch_check_log(
        &self,
        _: &str,
        _: crate::domain::git_host::ActionsJobId,
    ) -> Result<String, crate::domain::git_host::GitHostError> {
        panic!("unused")
    }

    async fn fetch_pr_status(
        &self,
        _: &str,
    ) -> Result<PrStatus, crate::domain::git_host::GitHostError> {
        panic!("listing repositories must not fetch pull requests")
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

fn repository_list(
    paths: &[&str],
    git: Arc<crate::usecase::test_helpers::FakeRepo>,
) -> WorkspaceListUsecase {
    use crate::usecase::git_host::test_helpers::FakePrCache;
    use crate::usecase::repository_state::test_helpers::{counting_service, CountingScanner};
    use crate::usecase::repository_state::worktree::NoopRepositoryStateWatcher;

    let paths = Arc::new(RegisteredPaths(
        paths.iter().map(|path| (*path).into()).collect(),
    ));
    WorkspaceListUsecase::new(
        Arc::new(RepoPathsUsecase::new(
            paths.clone(),
            paths,
            crate::test_support::state_subscription::test_subscriptions(),
            Default::default(),
        )),
        Arc::new(crate::usecase::test_helpers::usecase(git)),
        Arc::new(counting_service(
            Arc::new(CountingScanner::default()),
            Arc::new(NoopRepositoryStateWatcher),
        )),
        Arc::new(crate::usecase::workflow::mod_tests::empty_usecase()),
        Arc::new(GitHostUsecase::new(
            Arc::new(UnusedGitHostProvider),
            Arc::new(FakePrCache::default()),
        )),
    )
}

#[tokio::test]
async fn test_repository一覧_登録順にoriginを読み一覧全体で決めた名前を対応させる() {
    // Given
    let paths = ["/z-local", "/a-local", "/middle"];
    let git = Arc::new(crate::usecase::test_helpers::FakeRepo {
        origins: [
            (
                "/z-local".into(),
                Ok(Some("git@github.com:first/shared.git".into())),
            ),
            (
                "/a-local".into(),
                Ok(Some("https://github.com/second/unique.git".into())),
            ),
            (
                "/middle".into(),
                Ok(Some("https://github.com/third/shared.git".into())),
            ),
        ]
        .into(),
        ..Default::default()
    });
    let usecase = repository_list(&paths, git.clone());
    // When
    let repositories = usecase.read().await.unwrap().repositories;
    // Then
    assert_eq!(*git.origin_url_calls.lock(), paths);
    assert_eq!(
        repositories
            .iter()
            .map(|repository| (repository.path.as_str(), repository.name.as_str()))
            .collect::<Vec<_>>(),
        [
            ("/z-local", "first/shared"),
            ("/a-local", "unique"),
            ("/middle", "third/shared"),
        ]
    );
}

#[tokio::test]
async fn test_repository一覧_originがなければフォルダ名にして後続も返す() {
    // Given
    let paths = ["/z-local", "/work/shared", "/a-local", "/work/articles"];
    let git = Arc::new(crate::usecase::test_helpers::FakeRepo {
        origins: [
            (
                "/z-local".into(),
                Ok(Some("https://github.com/first/shared.git".into())),
            ),
            ("/work/shared".into(), Ok(None)),
            (
                "/a-local".into(),
                Ok(Some("git@github.com:second/unique.git".into())),
            ),
            ("/work/articles".into(), Ok(None)),
        ]
        .into(),
        ..Default::default()
    });
    let usecase = repository_list(&paths, git.clone());
    // When
    let repositories = usecase.read().await.unwrap().repositories;
    // Then
    assert_eq!(*git.origin_url_calls.lock(), paths);
    assert_eq!(
        repositories
            .iter()
            .map(|repository| (repository.path.as_str(), repository.name.as_str()))
            .collect::<Vec<_>>(),
        [
            ("/z-local", "first/shared"),
            ("/work/shared", "shared"),
            ("/a-local", "unique"),
            ("/work/articles", "articles"),
        ]
    );
}

#[tokio::test]
async fn test_repository一覧_origin読取失敗をそのまま返す() {
    // Given
    let git = Arc::new(crate::usecase::test_helpers::FakeRepo {
        origins: [
            ("/work/first".into(), Ok(None)),
            (
                "/work/failed".into(),
                Err(GitError::External("origin read failed".into())),
            ),
        ]
        .into(),
        ..Default::default()
    });
    let usecase = repository_list(&["/work/first", "/work/failed"], git);
    // When
    let result = usecase.read().await;
    // Then
    assert!(matches!(
        result,
        Err(UsecaseError::Repository(GitError::External(message)))
            if message == "origin read failed"
    ));
}

#[tokio::test]
async fn test_一覧の読取_収集処理の失敗を空の一覧に変えない() {
    // Given
    struct PanickingPaths;
    impl crate::domain::git::RepoPathsRepository for PanickingPaths {
        fn get(&self) -> Vec<String> {
            panic!("repository collection failed")
        }
    }
    impl crate::domain::app_config::AppConfigRepository for PanickingPaths {
        fn load(
            &self,
        ) -> Result<crate::domain::app_config::AppConfig, crate::domain::app_config::AppConfigError>
        {
            unreachable!()
        }
        fn save(
            &self,
            _: crate::domain::app_config::AppConfig,
        ) -> Result<(), crate::domain::app_config::AppConfigError> {
            unreachable!()
        }
    }
    let mut usecase = repository_list(&[], Arc::default());
    usecase.repositories = Arc::new(RepoPathsUsecase::new(
        Arc::new(PanickingPaths),
        Arc::new(PanickingPaths),
        crate::test_support::state_subscription::test_subscriptions(),
        Default::default(),
    ));
    // When
    let error = usecase.read().await.unwrap_err();
    // Then
    let UsecaseError::Repository(GitError::Technical(error)) = error else {
        panic!("expected repository technical failure: {error:?}");
    };
    assert_eq!(
        error.nature,
        crate::domain::failure::TechnicalFailureNature::Other
    );
    assert!(error.message.contains("repository collection failed"));
}

#[tokio::test]
async fn test_監視対象_一覧とルートの読取失敗をリポジトリに対応させる() {
    use crate::usecase::repository_state::{
        scanner::RepositoryScanner,
        service::RepositoryStateRepository,
        snapshot::RepositorySnapshotParts,
        test_helpers::tests_support::{
            IdentityWorktreePathNormalizer, TestRepositoryStateWorkerRuntime,
        },
        worktree::NoopRepositoryStateWatcher,
        RepositoryStateError,
    };
    struct Root(bool);
    impl RepositoryStateRepository for Root {
        fn main_repo_path(&self, path: &str) -> Result<String, RepositoryStateError> {
            if self.0 {
                Err(RepositoryStateError::Watcher("root failed".into()))
            } else {
                Ok(path.into())
            }
        }
    }
    struct Scan;
    #[async_trait::async_trait]
    impl RepositoryScanner for Scan {
        fn scan(&self, _: &str) -> Result<RepositorySnapshotParts, RepositoryStateError> {
            Ok(RepositorySnapshotParts {
                status: vec![],
                dirty_count: 0,
            })
        }
        async fn scan_async(
            &self,
            path: &str,
        ) -> Result<RepositorySnapshotParts, RepositoryStateError> {
            self.scan(path)
        }
        fn scan_worktrees(&self, _: &str) -> Result<Vec<Worktree>, RepositoryStateError> {
            Err(RepositoryStateError::Watcher("list failed".into()))
        }
        fn prune_stale_branch_bases(&self, _: &str) -> Result<(), RepositoryStateError> {
            Ok(())
        }
    }
    for root_failed in [false, true] {
        // Given
        let path = String::from("/repo");
        let mut usecase = repository_list(&[&path], Arc::default());
        let state = Arc::new(RepositoryStateService::new(
            Arc::new(Root(root_failed)),
            Arc::new(Scan),
            crate::test_support::state_subscription::test_subscriptions(),
            Arc::new(NoopRepositoryStateWatcher),
            Arc::new(TestRepositoryStateWorkerRuntime),
            Arc::new(IdentityWorktreePathNormalizer),
            crate::test_support::state_subscription::repository_driver(),
        ));
        usecase.repository_state = state.clone();
        if !root_failed {
            state.start_git_dir_watching(&path).unwrap();
            state.rescan(&path).await.unwrap();
            assert!(state.worktrees(&path).error.is_some());
        }
        // When
        let (paths, failures) = usecase.watch_paths();
        // Then
        assert!(paths.contains(&path));
        assert!(!failures.is_empty());
        assert!(failures.iter().all(|(failed, _)| failed == &path));
        assert!(failures
            .iter()
            .any(|(_, failure)| failure.message.contains(if root_failed {
                "root failed"
            } else {
                "list failed"
            })));
    }
}
