use releashd::test_support::integration::platform::scope;
use releashd::test_support::integration::platform::Deadline;
use releashd::test_support::integration::platform::GhCommandOutput;
use releashd::test_support::integration::platform::GhCommandRunner;
use releashd::test_support::integration::platform::OperationContext;
use releashd::test_support::integration::platform::OperationStopped;
use releashd::test_support::integration::platform::SystemGhCommandRunner;
use releashd::test_support::integration::platform::GH_TIMEOUT;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

#[cfg(unix)]
#[tokio::test]
pub async fn test_gh実runner_呼出期限と資源期限の早い方で停止する() {
    // Given
    let runner = SystemGhCommandRunner::test_new(Some("/bin/sh".into()));
    for deadline in [Some(Duration::from_millis(50)), Some(GH_TIMEOUT * 3), None] {
        let start = Instant::now();
        let context = OperationContext::default();
        let context = deadline.map_or(context.clone(), |duration| {
            context.with_deadline(Deadline::new(start + duration))
        });
        // When
        let output = scope(context, async {
            runner.output(&["-c", "exec sleep 30"], "/").await
        })
        .await;
        // Then
        assert_eq!(output, GhCommandOutput::Timeout);
        let expected = deadline.unwrap_or(GH_TIMEOUT).min(GH_TIMEOUT);
        assert!(start.elapsed() >= expected);
        assert!(start.elapsed() < expected + Duration::from_secs(3));
    }
}

#[cfg(unix)]
#[tokio::test]
pub async fn test_gh実runner_実行中の取消を保持する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let started = directory.path().join("started");
    let token = tokio_util::sync::CancellationToken::new();
    let context = OperationContext::new(None, Arc::new(token.clone()));
    let runner = SystemGhCommandRunner::test_new(Some("/bin/sh".into()));
    let task = tokio::spawn(async move {
        scope(context, async {
            runner
                .output(
                    &["-c", "touch started; exec sleep 30"],
                    directory.path().to_str().unwrap(),
                )
                .await
        })
        .await
    });
    let start = Instant::now();
    while !started.exists() {
        assert!(start.elapsed() < Duration::from_secs(3));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // When
    token.cancel();
    // Then
    assert_eq!(
        task.await.unwrap(),
        GhCommandOutput::Stopped(OperationStopped::Cancelled)
    );
}

#[cfg(unix)]
#[tokio::test]
pub async fn test_gh実runner_出力と起動失敗の変換を保つ() {
    // Given
    let runner = SystemGhCommandRunner::test_new(Some("/bin/sh".into()));
    // When / Then
    assert_eq!(
        runner.output(&["-c", "printf ok"], "/").await,
        GhCommandOutput::Success("ok".into())
    );
    assert!(
        matches!(runner.output(&["-c", "printf error >&2; exit 7"], "/").await, GhCommandOutput::NonZero { stderr, .. } if stderr == "error")
    );
    assert_eq!(
        runner.output(&["-c", "printf '\\377'"], "/").await,
        GhCommandOutput::InvalidUtf8
    );
    let missing = tempfile::tempdir().unwrap();
    let runner = SystemGhCommandRunner::test_new(Some(missing.path().join("missing-gh")));
    assert!(matches!(
        runner.output(&[], "/").await,
        GhCommandOutput::SpawnFailed(_)
    ));
}
pub(crate) mod tests {

    use std::collections::HashMap;

    use releashd::test_support::integration::platform::GitHostProvider;
    use std::sync::Arc;
    use std::sync::Mutex;

    use releashd::test_support::integration::platform::GhCommandOutput;
    use releashd::test_support::integration::platform::GhCommandRunner;
    use releashd::test_support::integration::platform::GitHostError;
    use releashd::test_support::integration::platform::GitHubGitHostGateway;
    use releashd::test_support::integration::platform::PrStatus;
    use releashd::test_support::integration::platform::{IssueCriteria, IssueState};
    use std::num::NonZeroUsize;

    #[derive(Default)]
    struct FakeGhRunner {
        outputs: Mutex<HashMap<Vec<String>, GhCommandOutput>>,
        output_calls: Mutex<Vec<FakeOutputCall>>,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct FakeOutputCall {
        args: Vec<String>,
        repo_path: String,
    }

    impl FakeGhRunner {
        fn new() -> Self {
            Self::default()
        }

        fn with_output(mut self, args: &[&str], output: GhCommandOutput) -> Self {
            self.outputs
                .get_mut()
                .unwrap()
                .insert(args_key(args), output);
            self
        }

        fn output_calls(&self) -> Vec<FakeOutputCall> {
            self.output_calls.lock().unwrap().clone()
        }
    }

    #[async_trait::async_trait]
    impl GhCommandRunner for FakeGhRunner {
        async fn output_with_timeout(
            &self,
            args: &[&str],
            repo_path: &str,
            _: std::time::Duration,
        ) -> GhCommandOutput {
            let key = if args.starts_with(&issue_list_args()) {
                assert!(args.iter().any(|arg| arg.contains("states:[OPEN]")));
                args_key(&issue_list_args())
            } else {
                args_key(args)
            };
            self.output_calls.lock().unwrap().push(FakeOutputCall {
                args: key.clone(),
                repo_path: repo_path.to_string(),
            });
            self.outputs
                .lock()
                .unwrap()
                .get(&key)
                .cloned()
                .unwrap_or_else(|| GhCommandOutput::SpawnFailed("unexpected gh call".to_string()))
        }
    }

    fn args_key(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| (*arg).to_string()).collect()
    }

    fn github_repo() -> tempfile::TempDir {
        let dir = tempfile::TempDir::new().unwrap();
        let repo = git2::Repository::init(dir.path()).unwrap();
        repo.remote("origin", "https://github.com/user/repo.git")
            .unwrap();
        dir
    }

    fn open_pr_list_args() -> Vec<&'static str> {
        vec![
            "pr",
            "list",
            "--state",
            "open",
            "--json",
            "headRefName,number,url,isDraft",
            "--limit",
            "100",
        ]
    }

    fn closed_pr_list_args() -> Vec<&'static str> {
        vec![
            "pr",
            "list",
            "--state",
            "closed",
            "--json",
            "headRefName,number,url,isDraft",
            "--limit",
            "100",
        ]
    }

    fn merged_pr_list_args() -> Vec<&'static str> {
        vec![
            "pr",
            "list",
            "--state",
            "merged",
            "--json",
            "headRefName,number,url,isDraft",
            "--limit",
            "100",
        ]
    }

    fn issue_list_args() -> Vec<&'static str> {
        vec![
            "api",
            "graphql",
            "--hostname",
            "github.com",
            "-F",
            "owner={owner}",
            "-F",
            "name={repo}",
            "-F",
            "size=100",
        ]
    }

    #[tokio::test]
    pub async fn fetch_pr_status_returns_empty_for_non_github_repo() {
        let dir = tempfile::TempDir::new().unwrap();
        let repo = git2::Repository::init(dir.path()).unwrap();
        repo.remote("origin", "https://gitlab.com/user/repo.git")
            .unwrap();

        let status = GitHubGitHostGateway::default()
            .fetch_pr_status(dir.path().to_str().unwrap())
            .await;

        assert_eq!(status, Ok(PrStatus::default()));
    }

    #[tokio::test]
    pub async fn list_issues_returns_empty_for_non_github_repo() {
        let dir = tempfile::TempDir::new().unwrap();
        let repo = git2::Repository::init(dir.path()).unwrap();
        repo.remote("origin", "https://gitlab.com/user/repo.git")
            .unwrap();

        let issues = GitHubGitHostGateway::default()
            .list_open_issues(
                dir.path().to_str().unwrap(),
                &IssueCriteria::default(),
                std::num::NonZeroUsize::new(100).unwrap(),
            )
            .await
            .unwrap();

        assert!(issues.issues.is_empty());
        assert!(!issues.has_more);
    }

    #[tokio::test]
    pub async fn fetch_pr_status_combines_open_and_merged_runner_outputs() {
        let dir = github_repo();
        let runner = Arc::new(
            FakeGhRunner::new()
                .with_output(
                    &open_pr_list_args(),
                    GhCommandOutput::Success(
                        r#"[
                            {"headRefName":"feat/login","number":42,"url":"https://github.com/owner/repo/pull/42"}
                        ]"#
                        .to_string(),
                    ),
                )
                .with_output(
                    &merged_pr_list_args(),
                    GhCommandOutput::Success(r#"[{"headRefName":"feat/done","number":43,"url":"merged-url","isDraft":false}]"#.to_string()),
                ).with_output(&closed_pr_list_args(), GhCommandOutput::Success(r#"[{"headRefName":"feat/closed","number":44,"url":"closed-url","isDraft":false}]"#.to_string())),
        );

        let status = GitHubGitHostGateway::with_runner(runner.clone())
            .fetch_pr_status(dir.path().to_str().unwrap())
            .await
            .unwrap();

        assert_eq!(status.open_prs.len(), 1);
        assert_eq!(status.open_for_branch("feat/login").unwrap().number, 42);
        assert_eq!(
            status.open_for_branch("feat/login").unwrap().url,
            "https://github.com/owner/repo/pull/42"
        );
        assert_eq!(status.for_branch("feat/closed").unwrap().number, 44);
        assert_eq!(
            runner.output_calls(),
            vec![
                FakeOutputCall {
                    args: args_key(&open_pr_list_args()),
                    repo_path: dir.path().to_string_lossy().to_string(),
                },
                FakeOutputCall {
                    args: args_key(&merged_pr_list_args()),
                    repo_path: dir.path().to_string_lossy().to_string(),
                },
                FakeOutputCall {
                    args: args_key(&closed_pr_list_args()),
                    repo_path: dir.path().to_string_lossy().to_string()
                },
            ]
        );
    }

    #[tokio::test]
    pub async fn list_issues_returns_runner_output_as_issue_info() {
        let dir = github_repo();
        let runner = Arc::new(
            FakeGhRunner::new().with_output(
                &issue_list_args(),
                GhCommandOutput::Success(
                    serde_json::json!({"has_more":false,"issues":[
                        {
                            "number": 305,
                            "title": "Add issue panel",
                            "state": "OPEN",
                            "url": "https://github.com/owner/repo/issues/305",
                            "author": {"login": "user1"},
                            "createdAt": "2024-01-01T00:00:00Z",
                            "updatedAt": "2024-01-02T00:00:00Z",
                            "labels": [{"name": "enhancement", "color": "a2eeef"}],
                            "assignees": [{"login": "user1"}],
                            "body": "Issue body",
                            "milestone": null
                        }
                    ]})
                    .to_string(),
                ),
            ),
        );

        let issues = GitHubGitHostGateway::with_runner(runner.clone())
            .list_open_issues(
                dir.path().to_str().unwrap(),
                &IssueCriteria::default(),
                std::num::NonZeroUsize::new(100).unwrap(),
            )
            .await
            .unwrap();

        let issues = issues.issues;
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].number, 305);
        assert_eq!(issues[0].title, "Add issue panel");
        assert_eq!(issues[0].url, "https://github.com/owner/repo/issues/305");
        assert_eq!(
            runner.output_calls(),
            vec![FakeOutputCall {
                args: args_key(&issue_list_args()),
                repo_path: dir.path().to_string_lossy().to_string(),
            }]
        );
    }

    struct LimitedIssueRunner {
        open: u64,
    }

    #[async_trait::async_trait]
    impl GhCommandRunner for LimitedIssueRunner {
        async fn output_with_timeout(
            &self,
            args: &[&str],
            _: &str,
            _: std::time::Duration,
        ) -> GhCommandOutput {
            let limit = args
                .iter()
                .find_map(|arg| arg.strip_prefix("size="))
                .unwrap()
                .parse::<usize>()
                .unwrap();
            let start = args
                .iter()
                .find_map(|arg| arg.strip_prefix("after="))
                .map(|value| value.parse::<usize>().unwrap())
                .unwrap_or(0);
            let issues = (1..=self.open)
                .rev()
                .skip(start)
                .take(limit)
                .map(|number| {
                    serde_json::json!({
                        "number": number,
                        "title": format!("Issue {number}"),
                        "state": "OPEN",
                        "url": format!("https://github.com/owner/repo/issues/{number}"),
                        "author": {"login": "user1"},
                        "createdAt": "2024-01-01T00:00:00Z",
                        "updatedAt": "2024-01-02T00:00:00Z",
                        "labels": [],
                        "assignees": [],
                        "body": "",
                        "milestone": null
                    })
                })
                .collect::<Vec<_>>();
            GhCommandOutput::Success(serde_json::json!({"issues":issues,"cursor":(start+limit).to_string(),"has_more":start+limit < self.open as usize}).to_string())
        }
    }

    #[tokio::test]
    async fn test_issue一覧_指定件数の先にあるときだけ続きを示す() {
        // Given
        let dir = github_repo();
        for open in [100, 101] {
            let gateway = GitHubGitHostGateway::with_runner(Arc::new(LimitedIssueRunner { open }));
            // When
            let page = gateway
                .list_open_issues(
                    dir.path().to_str().unwrap(),
                    &IssueCriteria::default(),
                    NonZeroUsize::new(100).unwrap(),
                )
                .await
                .unwrap();
            // Then
            assert_eq!(page.issues.len(), 100);
            assert_eq!(page.issues[0].number, open);
            assert_eq!(page.has_more, open == 101);
        }
    }

    #[cfg(unix)]
    fn gateway_with_gh(dir: &tempfile::TempDir, script: &str) -> GitHubGitHostGateway {
        use std::os::unix::fs::PermissionsExt;
        let program = dir.path().join("gh");
        std::fs::write(&program, format!("#!/bin/sh\nset -eu\n{script}\n")).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        GitHubGitHostGateway::with_runner(Arc::new(super::SystemGhCommandRunner::test_new(Some(
            program,
        ))))
    }

    #[cfg(unix)]
    fn gateway_with_github_api(dir: &tempfile::TempDir, script: &str) -> GitHubGitHostGateway {
        gateway_with_gh(
            dir,
            &format!(
                r#"
test "$#" -eq 4
test "$1" = api
test "$3" = --hostname
test "$4" = github.com
{script}
"#
            ),
        )
    }

    #[tokio::test]
    async fn test_issue一覧_二ページ目の購読で前のページの行を返さない() {
        // Given
        let dir = github_repo();
        let path = dir.path().to_str().unwrap();
        let gateway = GitHubGitHostGateway::with_runner(Arc::new(LimitedIssueRunner { open: 101 }));
        let count = NonZeroUsize::new(100).unwrap();
        let first = gateway
            .list_open_issues(path, &IssueCriteria::default(), count)
            .await
            .unwrap();
        let criteria = IssueCriteria {
            cursor: first.next_cursor,
            ..Default::default()
        };
        // When
        let page = gateway
            .list_open_issues(path, &criteria, count)
            .await
            .unwrap();
        // Then
        assert_eq!(page.issues.len(), 1);
        assert_eq!(page.issues[0].number, 1);
        assert!(page.next_cursor.is_none());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn test_issue一覧_絞り込みをgithubの検索に渡す() {
        // Given
        let dir = github_repo();
        let gateway = gateway_with_github_api(
            &dir,
            r#"
test "$2" = 'search/issues?q=repo:{owner}/{repo}+is%3Aissue+is%3Aopen+label%3A%22bug%22&sort=created&order=desc&per_page=100&page=1'
echo '{"total_count":1,"incomplete_results":false,"items":[{"number":42,"title":"fix","state":"open","url":"api","created_at":"created","updated_at":"updated"}]}'
"#,
        );
        let criteria = IssueCriteria {
            cursor: None,
            labels: vec!["bug".into()],
            ..Default::default()
        };
        // When
        let page = gateway
            .list_open_issues(dir.path().to_str().unwrap(), &criteria, NonZeroUsize::MIN)
            .await
            .unwrap();
        // Then
        assert_eq!(page.issues[0].number, 42);
        assert!(!page.has_more);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn test_issue番号_originがないかgithub以外ならghを呼ばない() {
        // Given
        let dir = tempfile::tempdir().unwrap();
        let repo = git2::Repository::init(dir.path()).unwrap();
        let gateway = gateway_with_gh(&dir, "touch called\nexit 1");
        let path = dir.path().to_str().unwrap();
        // When
        let missing = gateway.fetch_issue(path, 42).await;
        // Then
        assert_eq!(missing, Ok(None));
        assert!(!dir.path().join("called").exists());

        // Given
        repo.remote("origin", "https://example.com/user/repo.git")
            .unwrap();
        // When
        let other = gateway.fetch_issue(path, 42).await;
        // Then
        assert_eq!(other, Ok(None));
        assert!(!dir.path().join("called").exists());
    }

    #[cfg(unix)]
    fn issue_gateway(dir: &tempfile::TempDir) -> GitHubGitHostGateway {
        gateway_with_github_api(
            dir,
            r#"
case "$2" in
  'repos/{owner}/{repo}/issues/42') cat issue.json ;;
  'repos/{owner}/{repo}') cat repository.json ;;
  *) exit 1 ;;
esac
"#,
        )
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn test_issue番号_originとghの既定が異なっても一覧と同じ上流のissueを返す() {
        // Given
        let dir = github_repo();
        let path = dir.path().to_str().unwrap();
        std::fs::write(dir.path().join("default-repo"), "upstream/repo").unwrap();
        let gateway = gateway_with_gh(
            &dir,
            r#"
repo=$(cat default-repo)
if test "$2" = graphql; then
    test "$1" = api
    test "$3" = --hostname
    test "$4" = github.com
    test "$6" = 'owner={owner}'
    test "$8" = 'name={repo}'
    printf '{"has_more":false,"issues":[{"number":1846,"title":"upstream","state":"OPEN","url":"https://github.com/%s/issues/1846","createdAt":"created","updatedAt":"updated"}]}' "$repo"
    exit 0
fi
test "$#" -eq 4
test "$1" = api
test "$3" = --hostname
test "$4" = github.com
case "$2" in
    'repos/{owner}/{repo}/issues/1846')
        printf '{"number":1846,"title":"upstream","state":"open","url":"https://api.github.com/repos/%s/issues/1846","html_url":"https://github.com/%s/issues/1846","created_at":"created","updated_at":"updated"}' "$repo" "$repo" ;;
    'repos/{owner}/{repo}') printf '{"url":"https://api.github.com/repos/%s"}' "$repo" ;;
    *) exit 1 ;;
esac
"#,
        );
        // When
        let page = gateway
            .list_open_issues(path, &IssueCriteria::default(), NonZeroUsize::MIN)
            .await
            .unwrap();
        let numbered = gateway.fetch_issue(path, 1846).await.unwrap().unwrap();
        // Then
        assert_eq!(numbered.url, "https://github.com/upstream/repo/issues/1846");
        assert_eq!(page.issues, vec![numbered]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn test_issue番号_ghの既定リポジトリの改名後も取得し別リポジトリへの移管は除く() {
        // Given
        let dir = github_repo();
        let path = dir.path().to_str().unwrap();
        let gateway = issue_gateway(&dir);
        let repository = dir.path().join("repository.json");
        std::fs::write(dir.path().join("issue.json"),r#"{"number":42,"title":"fix","url":"https://api.github.com/repos/upstream/new/issues/42","state":"open","created_at":"created","updated_at":"updated"}"#).unwrap();
        // When
        let failed = gateway.fetch_issue(path, 42).await;
        // Then
        assert!(failed.is_err());

        // Given
        std::fs::write(
            &repository,
            r#"{"url":"https://api.github.com/repos/upstream/other"}"#,
        )
        .unwrap();
        // When
        let transferred = gateway.fetch_issue(path, 42).await;
        // Then
        assert_eq!(transferred, Ok(None));

        // Given
        std::fs::write(
            &repository,
            r#"{"url":"https://api.github.com/repos/Upstream/New"}"#,
        )
        .unwrap();
        // When
        let renamed = gateway.fetch_issue(path, 42).await.unwrap().unwrap();
        // Then
        assert_eq!(renamed.number, 42);
        assert_eq!(renamed.state, IssueState::Open);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn test_issue番号_閉じた状態も返しprは除く() {
        // Given
        let dir = github_repo();
        let path = dir.path().to_str().unwrap();
        let gateway = issue_gateway(&dir);
        let file = dir.path().join("issue.json");
        let mut issue = serde_json::json!({
            "number":42,"title":"title","url":"https://api.github.com/repos/user/repo/issues/42","html_url":"web",
            "state":"closed","user":null,"body":null,"created_at":"created","updated_at":"updated"
        });
        std::fs::write(
            dir.path().join("repository.json"),
            r#"{"url":"https://api.github.com/repos/user/repo"}"#,
        )
        .unwrap();
        std::fs::write(&file, issue.to_string()).unwrap();
        // When
        let closed = gateway.fetch_issue(path, 42).await.unwrap().unwrap();
        // Then
        assert_eq!(closed.state, IssueState::Closed);
        assert_eq!(closed.url, "web");
        assert_eq!(closed.author.login, "ghost");

        // Given
        issue["pull_request"] = serde_json::json!({});
        std::fs::write(&file, issue.to_string()).unwrap();
        // When
        let pr = gateway.fetch_issue(path, 42).await;
        // Then
        assert_eq!(pr, Ok(None));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn test_issue番号_不在は除き認証失敗は伝える() {
        // Given
        let dir = github_repo();
        let path = dir.path().to_str().unwrap();
        let gateway = gateway_with_gh(&dir, "cat error >&2\nexit 1");
        for status in [404, 410, 403] {
            // Given
            std::fs::write(
                dir.path().join("error"),
                format!("gh: failed (HTTP {status})"),
            )
            .unwrap();
            // When
            let result = gateway.fetch_issue(path, 42).await;
            // Then
            if status == 403 {
                assert!(result.is_err());
            } else {
                assert_eq!(result, Ok(None));
            }
        }
    }

    #[tokio::test]
    async fn test_issue選択肢_全ページのlabelとopenのmilestoneを読む() {
        // Given
        let dir = github_repo();
        let runner = FakeGhRunner::new()
            .with_output(
                &[
                    "api",
                    "repos/{owner}/{repo}/labels?per_page=100",
                    "--paginate",
                    "--slurp",
                ],
                GhCommandOutput::Success(
                    r#"[[{"name":"z","color":"fff"}],[{"name":"a","color":"fff"}]]"#.into(),
                ),
            )
            .with_output(
                &[
                    "api",
                    "repos/{owner}/{repo}/milestones?state=open&per_page=100",
                    "--paginate",
                    "--slurp",
                ],
                GhCommandOutput::Success(r#"[[{"title":"v1"}],[{"title":"v2"}]]"#.into()),
            );
        // When
        let options = GitHubGitHostGateway::with_runner(Arc::new(runner))
            .fetch_issue_options(dir.path().to_str().unwrap())
            .await
            .unwrap();
        // Then
        assert_eq!(options.labels(), ["a", "z"]);
        assert_eq!(options.milestones(), ["v1", "v2"]);
    }

    // issues-2280 の再現
    #[tokio::test]
    pub async fn test_issue一覧_openが100件を超えても最も古いissueが届く() {
        // Given
        let dir = github_repo();
        let gateway = GitHubGitHostGateway::with_runner(Arc::new(LimitedIssueRunner { open: 101 }));
        // When
        let page = gateway
            .list_open_issues(
                dir.path().to_str().unwrap(),
                &IssueCriteria::default(),
                std::num::NonZeroUsize::new(101).unwrap(),
            )
            .await
            .unwrap();
        // Then
        assert!(
            page.issues.iter().any(|issue| issue.number == 1),
            "open の Issue 101 件のうち {} 件だけが届き、最も古い #1 が無い",
            page.issues.len()
        );
    }

    #[tokio::test]
    pub async fn test_gh出力_起動失敗をprとissueの空に変換しない() {
        // Given
        let failure = GhCommandOutput::SpawnFailed("gh is missing".to_string());
        let dir = github_repo();
        let runner = Arc::new(
            FakeGhRunner::new()
                .with_output(&open_pr_list_args(), failure.clone())
                .with_output(&merged_pr_list_args(), failure.clone())
                .with_output(&issue_list_args(), failure),
        );
        let gateway = GitHubGitHostGateway::with_runner(runner);
        // When
        let pr = gateway.fetch_pr_status(dir.path().to_str().unwrap()).await;
        let issues = gateway
            .list_open_issues(
                dir.path().to_str().unwrap(),
                &IssueCriteria::default(),
                std::num::NonZeroUsize::new(100).unwrap(),
            )
            .await;
        // Then
        assert!(pr.is_err());
        assert!(issues.is_err());
    }

    #[tokio::test]
    pub async fn test_gh出力_異常終了をprとissueの空に変換しない() {
        // Given
        let failure = GhCommandOutput::NonZero {
            status: "exit status: 1".to_string(),
            stderr: "x".repeat(70 * 1024),
        };
        let dir = github_repo();
        let runner = Arc::new(
            FakeGhRunner::new()
                .with_output(&open_pr_list_args(), failure.clone())
                .with_output(&merged_pr_list_args(), failure.clone())
                .with_output(&issue_list_args(), failure),
        );
        let gateway = GitHubGitHostGateway::with_runner(runner);
        // When
        let pr = gateway.fetch_pr_status(dir.path().to_str().unwrap()).await;
        let issues = gateway
            .list_open_issues(
                dir.path().to_str().unwrap(),
                &IssueCriteria::default(),
                std::num::NonZeroUsize::new(100).unwrap(),
            )
            .await;
        // Then
        assert!(pr.is_err());
        assert!(issues.is_err());
    }

    #[tokio::test]
    pub async fn test_gh出力_タイムアウトをprとissueの空に変換しない() {
        // Given
        let failure = GhCommandOutput::Timeout;
        let dir = github_repo();
        let runner = Arc::new(
            FakeGhRunner::new()
                .with_output(&open_pr_list_args(), failure.clone())
                .with_output(&merged_pr_list_args(), failure.clone())
                .with_output(&issue_list_args(), failure),
        );
        let gateway = GitHubGitHostGateway::with_runner(runner);
        // When
        let pr = gateway.fetch_pr_status(dir.path().to_str().unwrap()).await;
        let issues = gateway
            .list_open_issues(
                dir.path().to_str().unwrap(),
                &IssueCriteria::default(),
                std::num::NonZeroUsize::new(100).unwrap(),
            )
            .await;
        // Then
        assert!(pr.is_err());
        assert!(matches!(
            issues,
            Err(GitHostError::Technical(
                releashd::test_support::integration::platform::TechnicalFailure {
                    nature: releashd::test_support::integration::platform::TechnicalFailureNature::TimedOut,
                    ..
                }
            ))
        ));
    }

    #[tokio::test]
    pub async fn test_gh出力_json破損をprとissueの空に変換しない() {
        // Given
        let failure = GhCommandOutput::Success("not json".to_string());
        let dir = github_repo();
        let runner = Arc::new(
            FakeGhRunner::new()
                .with_output(&open_pr_list_args(), failure.clone())
                .with_output(&merged_pr_list_args(), failure.clone())
                .with_output(&issue_list_args(), failure),
        );
        let gateway = GitHubGitHostGateway::with_runner(runner);
        // When
        let pr = gateway.fetch_pr_status(dir.path().to_str().unwrap()).await;
        let issues = gateway
            .list_open_issues(
                dir.path().to_str().unwrap(),
                &IssueCriteria::default(),
                std::num::NonZeroUsize::new(100).unwrap(),
            )
            .await;
        // Then
        assert!(pr.is_err());
        assert!(issues.is_err());
    }
}

#[cfg(unix)]
#[tokio::test]
pub async fn test_gh実runner_checkの失敗と実行中のjsonを読み認証失敗は返す() {
    use std::os::unix::fs::PermissionsExt;
    // Given
    let directory = tempfile::tempdir().unwrap();
    let program = directory.path().join("gh");
    let runner = SystemGhCommandRunner::test_new(Some(program.clone()));
    for (status, body, success) in [
        (1, "[]", true),
        (8, "[]", true),
        (4, "[]", false),
        (1, "unauthorized", false),
    ] {
        std::fs::write(
            &program,
            format!("#!/bin/sh\nprintf '%s' '{body}'\nexit {status}\n"),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        // When
        let output = runner
            .output(
                &["pr", "checks", "42", "--json", "bucket"],
                directory.path().to_str().unwrap(),
            )
            .await;
        // Then
        assert_eq!(matches!(output, GhCommandOutput::Success(_)), success);
    }
}

#[cfg(unix)]
#[tokio::test]
pub async fn test_pr取得_check無しの非json終了でも本文とcommentを返す() {
    use releashd::test_support::integration::platform::{GitHostProvider, GitHubGitHostGateway};
    use std::os::unix::fs::PermissionsExt;
    // Given
    let directory = tempfile::tempdir().unwrap();
    let program = directory.path().join("gh");
    let script = r#"#!/bin/sh
case "$1 $2" in
  'pr view') printf '%s' '{"number":42,"url":"url","state":"OPEN","isDraft":false,"title":"title","body":"body"}' ;;
  'pr checks') printf "no checks reported on the 'topic' branch\n" >&2; exit 1 ;;
  *) printf '%s' '[[{"user":{"login":"author","type":"User"},"body":"comment","created_at":"2026-01-01T00:00:00Z","submitted_at":"2026-01-01T00:00:00Z"}]]' ;;
esac
"#;
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    let gateway = GitHubGitHostGateway::with_runner(Arc::new(SystemGhCommandRunner::test_new(
        Some(program.clone()),
    )));
    // When
    let pr = gateway
        .fetch_pull_request(directory.path().to_str().unwrap(), 42)
        .await
        .unwrap();
    // Then
    assert_eq!(pr.title, "title");
    assert_eq!(pr.body, "body");
    assert!(pr.checks.listed().is_empty());
    assert!(pr.checks.passed_names().is_empty());
    assert!(pr.checks.skipped_names().is_empty());
    assert_eq!(pr.conversation.entries()[0].body, "comment");
    // Given / When / Then
    for message in ["authentication required", "GraphQL request failed"] {
        std::fs::write(
            &program,
            script.replace("no checks reported on the 'topic' branch", message),
        )
        .unwrap();
        assert!(gateway
            .fetch_pull_request(directory.path().to_str().unwrap(), 42)
            .await
            .is_err());
    }
    std::fs::write(
        &program,
        "#!/bin/sh\nprintf \"no checks reported on the 'topic' branch\\n\" >&2\nexit 1\n",
    )
    .unwrap();
    let runner = SystemGhCommandRunner::test_new(Some(program));
    assert!(matches!(
        runner
            .output(&["pr", "create"], directory.path().to_str().unwrap())
            .await,
        GhCommandOutput::NonZero { .. }
    ));
}
