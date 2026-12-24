use super::*;

#[test]
fn parse_open_prs_valid_json() {
    let json = r#"[
            {"headRefName":"feat/login","number":42,"url":"https://github.com/owner/repo/pull/42"},
            {"headRefName":"fix/typo","number":7,"url":"https://github.com/owner/repo/pull/7"}
        ]"#;

    let map = parse_gh_pr_list_output(json, PrState::Open).unwrap();

    assert_eq!(map.len(), 2);
    let pr = &map
        .iter()
        .find(|(branch, _)| branch == "feat/login")
        .unwrap()
        .1;
    assert_eq!(pr.number, 42);
    assert_eq!(pr.url, "https://github.com/owner/repo/pull/42");
}

#[test]
fn parse_open_prs_empty_array() {
    let map = parse_gh_pr_list_output("[]", PrState::Open).unwrap();

    assert!(map.is_empty());
}

#[test]
fn parse_open_prs_invalid_json() {
    assert!(parse_gh_pr_list_output("not json", PrState::Open).is_err());
}

#[test]
fn parse_open_prs_missing_fields() {
    let json = r#"[{"headRefName":"feat/x"}]"#;

    let map = parse_gh_pr_list_output(json, PrState::Open).unwrap();

    assert!(map.is_empty());
}

#[test]
fn test_pr状態_draftと完了状態を保持する() {
    // Given
    let json = r#"[{"headRefName":"feat","number":1,"url":"url","isDraft":true}]"#;
    // When / Then
    for state in [PrState::Open, PrState::Merged, PrState::Closed] {
        let parsed = parse_gh_pr_list_output(json, state).unwrap();
        assert_eq!(parsed[0].1.state, state);
        assert!(parsed[0].1.draft);
    }
}

#[test]
fn parse_issue_list_valid_json() {
    // Given
    let json = serde_json::json!([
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
            "body": "Issue body"
        },
        {
            "number": 100,
            "title": "Bug fix",
            "state": "OPEN",
            "url": "https://github.com/owner/repo/issues/100",
            "author": {"login": "user2"},
            "createdAt": "2024-01-01T00:00:00Z",
            "updatedAt": "2024-01-01T00:00:00Z",
            "labels": [],
            "assignees": [],
            "body": ""
        }
    ])
    .to_string();

    // When
    let output = format!(r#"{{"has_more":false,"issues":{json}}}"#);
    let issues = parse_gh_issue_list_output(&output)
        .unwrap()
        .issues
        .into_iter()
        .map(IssueInfo::from)
        .collect::<Vec<_>>();
    // Then
    assert_eq!(issues.len(), 2);
    assert_eq!(issues[0].number, 305);
    assert_eq!(issues[0].title, "Add issue panel");
    assert_eq!(issues[0].labels.len(), 1);
    assert_eq!(issues[0].labels[0].name, "enhancement");
    assert_eq!(issues[0].assignees.len(), 1);
    assert_eq!(issues[1].number, 100);
    assert!(issues[1].labels.is_empty());
}

#[test]
fn parse_issue_list_empty_array() {
    // Given
    let json = r#"{"has_more":false,"issues":[]}"#;
    // When
    let issues = parse_gh_issue_list_output(json).unwrap().issues;
    // Then
    assert!(issues.is_empty());
}

#[test]
fn parse_issue_list_invalid_json() {
    // Given
    let json = "not json";
    // When
    let result = parse_gh_issue_list_output(json);
    // Then
    assert!(result.is_err());
}

#[test]
fn parse_issue_list_missing_optional_fields() {
    // Given
    let json = serde_json::json!([
        {
            "number": 1,
            "title": "Test",
            "state": "OPEN",
            "url": "https://github.com/owner/repo/issues/1",
            "author": {"login": "user"},
            "createdAt": "2024-01-01T00:00:00Z",
            "updatedAt": "2024-01-01T00:00:00Z"
        }
    ])
    .to_string();

    // When
    let output = format!(r#"{{"has_more":false,"issues":{json}}}"#);
    let issues = parse_gh_issue_list_output(&output)
        .unwrap()
        .issues
        .into_iter()
        .map(IssueInfo::from)
        .collect::<Vec<_>>();
    // Then
    assert_eq!(issues.len(), 1);
    assert!(issues[0].labels.is_empty());
    assert!(issues[0].assignees.is_empty());
    assert!(issues[0].body.is_empty());
}

#[test]
fn parse_issue_list_real_gh_output() {
    // Given
    let json = serde_json::json!([
            {
                "assignees": [],
                "author": {"id": "MDQ6VXNlcjMwNjAxMTM2", "is_bot": false, "login": "user1", "name": "User One"},
                "body": "Issue body",
                "createdAt": "2026-02-17T18:05:54Z",
                "labels": [],
                "milestone": {"number": 11, "title": "Milestone", "description": "", "dueOn": null},
                "number": 313,
                "state": "OPEN",
                "title": "Persist pty sessions",
                "updatedAt": "2026-02-17T18:05:54Z",
                "url": "https://github.com/owner/repo/issues/313"
            },
            {
                "assignees": [],
                "author": {"id": "MDQ6VXNlcjMwNjAxMTM2", "is_bot": false, "login": "user1", "name": "User One"},
                "body": "",
                "createdAt": "2026-02-17T17:46:06Z",
                "labels": [{"id": "LA_kwDORH7BOc8AAAACW7Y17Q", "name": "enhancement", "description": "New feature or request", "color": "a2eeef"}],
                "milestone": null,
                "number": 312,
                "state": "OPEN",
                "title": "Add Notion task panel",
                "updatedAt": "2026-02-17T17:56:51Z",
                "url": "https://github.com/owner/repo/issues/312"
            }
        ])
        .to_string();

    // When
    let output = format!(r#"{{"has_more":false,"issues":{json}}}"#);
    let issues = parse_gh_issue_list_output(&output)
        .unwrap()
        .issues
        .into_iter()
        .map(IssueInfo::from)
        .collect::<Vec<_>>();
    // Then
    assert_eq!(issues.len(), 2, "deserialization failed: got empty vec");
    assert_eq!(issues[0].number, 313);
    assert!(issues[0].milestone.is_some());
    assert_eq!(issues[0].milestone.as_ref().unwrap().title, "Milestone");
    assert_eq!(issues[1].number, 312);
    assert!(issues[1].milestone.is_none());
    assert_eq!(issues[1].labels.len(), 1);
}

#[test]
fn list_issue_parse_empty_log_message_omits_raw_payload() {
    // Given
    let stdout = serde_json::json!({
        "title": "Sensitive title",
        "url": "https://github.com/owner/repo/issues/1",
        "body": "Sensitive body"
    })
    .to_string();

    // When
    let message = parse_gh_issue_list_output(&stdout).unwrap_err().to_string();
    // Then
    assert!(message.contains(&format!("stdout_bytes={}", stdout.len())));
    assert!(!message.contains("Sensitive title"));
    assert!(!message.contains("https://github.com/owner/repo/issues/1"));
    assert!(!message.contains("Sensitive body"));
    assert!(!message.contains(&stdout));
}

mod cancellation_contract {
    use crate::domain::git_host::{GitHostError, GitHostProvider, IssueCriteria};
    use crate::usecase::git_host::git_host_usecase::GitHostUsecase;
    use crate::usecase::git_host::test_helpers::FakePrCache;
    use std::sync::Arc;
    #[tokio::test]
    async fn test_github検出_停止時に既定pr状態を保存しない() {
        // Given
        use crate::common::operation_context::{OperationContext, OperationStopped};
        let pr_cache = Arc::new(FakePrCache::default());
        let host = Arc::new(super::GitHubGitHostGateway::default());
        let uc = GitHostUsecase::new(host.clone(), pr_cache.clone());
        let token = tokio_util::sync::CancellationToken::new();
        token.cancel();
        let context = OperationContext::new(None, Arc::new(token));
        // When
        let (pr, issues) = crate::common::operation_context::scope(context, async {
            (
                uc.refresh_pr_status("/missing").await,
                host.list_open_issues(
                    "/missing",
                    &IssueCriteria::default(),
                    std::num::NonZeroUsize::MIN,
                )
                .await,
            )
        })
        .await;
        // Then
        assert!(
            matches!(pr, Err(GitHostError::Technical(error)) if error == OperationStopped::Cancelled.into())
        );
        assert!(
            matches!(issues, Err(GitHostError::Technical(error)) if error == OperationStopped::Cancelled.into())
        );
        assert!(pr_cache.stored_values().is_empty());
    }

    #[tokio::test]
    async fn test_github検出_期限切れ時に既定pr状態を保存しない() {
        // Given
        use crate::common::operation_context::{Deadline, OperationContext, OperationStopped};
        let pr_cache = Arc::new(FakePrCache::default());
        let host = Arc::new(super::GitHubGitHostGateway::default());
        let uc = GitHostUsecase::new(host.clone(), pr_cache.clone());
        let token = tokio_util::sync::CancellationToken::new();
        token.cancel();
        let context = OperationContext::new(
            Some(Deadline::new(std::time::Instant::now())),
            Arc::new(token),
        );
        // When
        let (pr, issues) = crate::common::operation_context::scope(context, async {
            (
                uc.refresh_pr_status("/missing").await,
                host.list_open_issues(
                    "/missing",
                    &IssueCriteria::default(),
                    std::num::NonZeroUsize::MIN,
                )
                .await,
            )
        })
        .await;
        // Then
        assert!(
            matches!(pr, Err(GitHostError::Technical(error)) if error == OperationStopped::Expired.into())
        );
        assert!(
            matches!(issues, Err(GitHostError::Technical(error)) if error == OperationStopped::Expired.into())
        );
        assert!(pr_cache.stored_values().is_empty());
    }
}

#[tokio::test]
async fn test_pr取得_状態ごとに百件を取得し全件を順序どおり渡す() {
    struct Runner(parking_lot::Mutex<Vec<Vec<String>>>);
    #[async_trait::async_trait]
    impl GhCommandRunner for Runner {
        async fn output_with_timeout(
            &self,
            args: &[&str],
            repo: &str,
            _: std::time::Duration,
        ) -> GhCommandOutput {
            assert_eq!(repo, "/repo");
            self.0
                .lock()
                .push(args.iter().map(|arg| arg.to_string()).collect());
            GhCommandOutput::Success(if args[3] == "open" {
                "[]".into()
            } else {
                r#"[{"headRefName":"same","number":1,"url":"url","isDraft":false}]"#.into()
            })
        }
    }
    let runner = Arc::new(Runner(Default::default()));
    let gateway = GitHubGitHostGateway::with_runner(runner.clone());
    let status = gateway.fetch_github_prs("/repo").await.unwrap();
    assert_eq!(
        *runner.0.lock(),
        ["open", "merged", "closed"].map(|state| vec![
            "pr",
            "list",
            "--state",
            state,
            "--json",
            "headRefName,number,url,isDraft",
            "--limit",
            "100"
        ]
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>())
    );
    assert_eq!(
        status
            .completed_prs
            .iter()
            .map(|(_, pr)| pr.state)
            .collect::<Vec<_>>(),
        [PrState::Merged, PrState::Closed]
    );
}

#[test]
fn test_pr解析_同じbranchの同状態prを取得順のまま残す() {
    // Given / When
    let parsed = parse_gh_pr_list_output(r#"[{"headRefName":"same","number":1,"url":"first"},{"headRefName":"same","number":2,"url":"last"}]"#, PrState::Open).unwrap();
    // Then
    assert_eq!(
        parsed.iter().map(|(_, pr)| pr.number).collect::<Vec<_>>(),
        [1, 2]
    );
}

#[tokio::test]
async fn test_pr操作_headを明示し入力を別引数で渡す() {
    // Given
    struct Runner(parking_lot::Mutex<Vec<Vec<String>>>);
    #[async_trait::async_trait]
    impl GhCommandRunner for Runner {
        async fn output_with_timeout(
            &self,
            args: &[&str],
            _: &str,
            _: std::time::Duration,
        ) -> GhCommandOutput {
            self.0
                .lock()
                .push(args.iter().map(|arg| (*arg).into()).collect());
            GhCommandOutput::Success("".into())
        }
    }
    let runner = Arc::new(Runner(Default::default()));
    let gateway = GitHubGitHostGateway::with_runner(runner.clone());
    let new = crate::domain::git_host::NewPullRequest::new(
        "title".into(),
        "body; command".into(),
        "main".into(),
        true,
    )
    .unwrap();
    // When
    gateway
        .create_pull_request("/repo", "topic", &new)
        .await
        .unwrap();
    gateway
        .post_pull_request_comment(
            "/repo",
            42,
            &crate::domain::git_host::PrCommentText::new("comment".into()).unwrap(),
        )
        .await
        .unwrap();
    gateway
        .fetch_check_log("/repo", crate::domain::git_host::ActionsJobId(7))
        .await
        .unwrap();
    // Then
    let calls = runner.0.lock();
    assert_eq!(
        calls[0],
        [
            "pr",
            "create",
            "--head",
            "topic",
            "--base",
            "main",
            "--title",
            "title",
            "--body",
            "body; command",
            "--draft"
        ]
    );
    assert_eq!(calls[1], ["pr", "comment", "42", "--body", "comment"]);
    assert_eq!(calls[2], ["run", "view", "--job", "7", "--log"]);
}

#[tokio::test]
async fn test_pr取得_本文とcheckとcommentを読み取る() {
    // Given
    struct Runner;
    #[async_trait::async_trait]
    impl GhCommandRunner for Runner {
        async fn output_with_timeout(
            &self,
            args: &[&str],
            _: &str,
            _: std::time::Duration,
        ) -> GhCommandOutput {
            let value = if args[0..2] == ["pr", "view"] {
                r#"{"number":42,"url":"url","state":"OPEN","isDraft":true,"title":"title","body":"body"}"#
            } else if args[0..2] == ["pr", "checks"] {
                r#"[{"name":"test","bucket":"fail","startedAt":"2026-01-01T00:00:00Z","completedAt":"2026-01-01T00:04:00Z","link":"https://github.com/a/b/actions/runs/1/job/7"},{"name":"running","bucket":"pending","startedAt":"2026-01-01T00:00:00Z","completedAt":"0001-01-01T00:00:00Z","link":""},{"name":"external","bucket":"fail","startedAt":"0001-01-01T00:00:00Z","completedAt":"0001-01-01T00:00:00Z","link":"https://example.com/check"}]"#
            } else if args[1].ends_with("/reviews") {
                r#"[[{"user":{"login":"reviewer","type":"User"},"body":"review","submitted_at":"2026-01-01T00:02:00Z"},{"user":{"login":"empty","type":"User"},"body":"pending review","submitted_at":null}]]"#
            } else {
                r#"[[{"user":{"login":"bot","type":"Bot"},"body":"comment","created_at":"2026-01-01T00:01:00Z"}]]"#
            };
            GhCommandOutput::Success(value.into())
        }
    }
    // When
    let pr = GitHubGitHostGateway::with_runner(Arc::new(Runner))
        .fetch_pull_request("/repo", 42)
        .await
        .unwrap();
    // Then
    assert_eq!(pr.title, "title");
    assert!(pr.info.draft);
    assert_eq!(pr.body, "body");
    assert_eq!(pr.checks.listed()[1].started_at, None);
    assert_eq!(pr.checks.listed()[1].completed_at, None);
    assert_eq!(pr.checks.listed()[1].failure_seconds(), None);
    assert!(pr.checks.listed()[2].running_since().is_some());
    assert_eq!(pr.checks.listed()[2].completed_at, None);
    assert_eq!(pr.checks.listed()[0].failure_seconds(), Some(240));
    assert_eq!(
        pr.checks.listed()[0].log_job(),
        Some(crate::domain::git_host::ActionsJobId(7))
    );
    assert_eq!(pr.conversation.entries().len(), 2);
    assert!(pr.conversation.entries()[0].author.is_bot);
    assert_eq!(pr.conversation.entries()[0].author.login, "bot");
    assert!(!pr.conversation.entries()[1].author.is_bot);
    assert_eq!(pr.conversation.entries()[1].author.login, "reviewer");
}

#[tokio::test]
async fn test_pr取得_書き手がnullのcommentと提出済みreviewをghostとして読み取る() {
    // Given
    struct Runner;
    #[async_trait::async_trait]
    impl GhCommandRunner for Runner {
        async fn output_with_timeout(
            &self,
            args: &[&str],
            _: &str,
            _: std::time::Duration,
        ) -> GhCommandOutput {
            let value = match args {
                ["pr", "view", ..] => {
                    r#"{"number":42,"url":"url","state":"OPEN","isDraft":false,"title":"title","body":"body"}"#
                }
                ["pr", "checks", ..] => r#"[{"name":"test","bucket":"fail","link":""}]"#,
                ["api", endpoint, "--paginate", "--slurp"] if endpoint.ends_with("/comments") => {
                    r#"[[{"user":null,"body":"comment","created_at":"2026-01-01T00:00:00Z"},{"user":{"login":"bot","type":"Bot"},"body":"other comment","created_at":"2026-01-01T00:02:00Z"}]]"#
                }
                ["api", endpoint, "--paginate", "--slurp"] if endpoint.ends_with("/reviews") => {
                    r#"[[{"user":null,"body":"review","submitted_at":"2026-01-01T00:01:00Z"}]]"#
                }
                _ => panic!("unexpected arguments: {args:?}"),
            };
            GhCommandOutput::Success(value.into())
        }
    }
    // When
    let pr = GitHubGitHostGateway::with_runner(Arc::new(Runner))
        .fetch_pull_request("/repo", 42)
        .await
        .unwrap();
    // Then
    assert_eq!(pr.title, "title");
    assert_eq!(pr.body, "body");
    assert_eq!(pr.checks.listed().len(), 1);
    assert_eq!(pr.checks.listed()[0].name, "test");
    let entries = pr.conversation.entries();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].body, "comment");
    assert_eq!(entries[1].body, "review");
    for entry in &entries[..2] {
        assert_eq!(entry.author.login, "ghost");
        assert!(!entry.author.is_bot);
    }
    assert_eq!(entries[2].body, "other comment");
    assert_eq!(entries[2].author.login, "bot");
    assert!(entries[2].author.is_bot);
}

#[tokio::test]
async fn test_pr取得_不正な応答を失敗として返す() {
    struct Runner(&'static str, &'static str, &'static str);
    #[async_trait::async_trait]
    impl GhCommandRunner for Runner {
        async fn output_with_timeout(
            &self,
            args: &[&str],
            _: &str,
            _: std::time::Duration,
        ) -> GhCommandOutput {
            GhCommandOutput::Success(
                if args[0..2] == ["pr", "view"] {
                    self.0
                } else if args[0..2] == ["pr", "checks"] {
                    self.1
                } else {
                    self.2
                }
                .into(),
            )
        }
    }
    let valid =
        r#"{"number":42,"url":"url","state":"OPEN","isDraft":false,"title":"title","body":""}"#;
    // Given
    for runner in [
        Runner("not json", "[]", "[]"),
        Runner(
            r#"{"number":42,"url":"url","state":"UNKNOWN","isDraft":false,"title":"title","body":""}"#,
            "[]",
            "[]",
        ),
        Runner(
            valid,
            r#"[{"name":"test","bucket":"unknown","link":""}]"#,
            "[]",
        ),
        Runner(
            valid,
            r#"[{"name":"test","bucket":"fail","link":"","startedAt":"invalid"}]"#,
            "[]",
        ),
        Runner(
            valid,
            r#"[{"name":"test","bucket":"fail","link":"","startedAt":"1969-12-31T23:59:59Z"}]"#,
            "[]",
        ),
        Runner(
            valid,
            "[]",
            r#"[[{"user":{"login":"user","type":"User"},"body":"comment"}]]"#,
        ),
    ] {
        // When
        let result = GitHubGitHostGateway::with_runner(Arc::new(runner))
            .fetch_pull_request("/repo", 42)
            .await;
        // Then
        assert!(matches!(result, Err(GitHostError::External(_))));
    }
}

#[tokio::test]
async fn test_pr操作_外部コマンドの失敗理由を返す() {
    // Given
    struct Runner;
    #[async_trait::async_trait]
    impl GhCommandRunner for Runner {
        async fn output_with_timeout(
            &self,
            _: &[&str],
            _: &str,
            _: std::time::Duration,
        ) -> GhCommandOutput {
            GhCommandOutput::NonZero {
                status: "1".into(),
                stderr: "permission denied".into(),
            }
        }
    }
    let gateway = GitHubGitHostGateway::with_runner(Arc::new(Runner));
    let new = crate::domain::git_host::NewPullRequest::new(
        "title".into(),
        "".into(),
        "main".into(),
        false,
    )
    .unwrap();
    let comment = crate::domain::git_host::PrCommentText::new("comment".into()).unwrap();
    // When / Then
    assert!(gateway
        .fetch_pull_request("/repo", 42)
        .await
        .unwrap_err()
        .to_string()
        .contains("permission denied"));
    assert!(gateway
        .create_pull_request("/repo", "topic", &new)
        .await
        .unwrap_err()
        .to_string()
        .contains("permission denied"));
    assert!(gateway
        .post_pull_request_comment("/repo", 42, &comment)
        .await
        .unwrap_err()
        .to_string()
        .contains("permission denied"));
    assert!(gateway
        .fetch_check_log("/repo", crate::domain::git_host::ActionsJobId(7))
        .await
        .unwrap_err()
        .to_string()
        .contains("permission denied"));
}

#[tokio::test]
async fn test_pr取得_複数ページのcommentと提出済みreviewだけを返す() {
    // Given
    struct Runner;
    #[async_trait::async_trait]
    impl GhCommandRunner for Runner {
        async fn output_with_timeout(
            &self,
            args: &[&str],
            _: &str,
            _: std::time::Duration,
        ) -> GhCommandOutput {
            let value = match args {
                ["pr", "view", ..] => {
                    r#"{"number":42,"url":"url","state":"OPEN","isDraft":false,"title":"title","body":""}"#
                }
                ["pr", "checks", ..] => "[]",
                ["api", endpoint, "--paginate", "--slurp"]
                    if endpoint.ends_with("/issues/42/comments") =>
                {
                    r#"[[{"user":{"login":"alice","type":"User"},"body":"first","created_at":"2026-01-01T00:00:00Z"}],[{"user":{"login":"bot","type":"Bot"},"body":"last","created_at":"2026-01-01T00:02:00Z"}]]"#
                }
                ["api", endpoint, "--paginate", "--slurp"]
                    if endpoint.ends_with("/pulls/42/reviews") =>
                {
                    r#"[[{"user":{"login":"alice","type":"User"},"body":"pending","submitted_at":null}],[{"user":{"login":"bob","type":"User"},"body":"review","submitted_at":"2026-01-01T00:01:00Z"},{"user":{"login":"EmptyReviewer","type":"User"},"body":"","submitted_at":"2026-01-01T00:01:30Z"}]]"#
                }
                _ => panic!("unexpected arguments: {args:?}"),
            };
            GhCommandOutput::Success(value.into())
        }
    }
    // When
    let pr = GitHubGitHostGateway::with_runner(Arc::new(Runner))
        .fetch_pull_request("/repo", 42)
        .await
        .unwrap();
    // Then
    assert_eq!(
        pr.conversation
            .entries()
            .iter()
            .map(|entry| entry.body.as_str())
            .collect::<Vec<_>>(),
        ["first", "review", "last"]
    );
    assert!(pr.conversation.entries()[2].author.is_bot);
    assert!(!pr
        .conversation
        .entries()
        .iter()
        .any(|entry| entry.author.login == "EmptyReviewer"));
}

#[tokio::test]
async fn test_pr取得_reviewの不正な時刻を失敗として返す() {
    // Given
    struct Runner;
    #[async_trait::async_trait]
    impl GhCommandRunner for Runner {
        async fn output_with_timeout(
            &self,
            args: &[&str],
            _: &str,
            _: std::time::Duration,
        ) -> GhCommandOutput {
            GhCommandOutput::Success(if args[0..2] == ["pr", "view"] {
                r#"{"number":42,"url":"url","state":"OPEN","isDraft":false,"title":"title","body":""}"#
            } else if args[1].ends_with("/reviews") {
                r#"[[{"user":{"login":"alice","type":"User"},"body":"review","submitted_at":"invalid"}]]"#
            } else { "[]" }.into())
        }
    }
    // When
    let result = GitHubGitHostGateway::with_runner(Arc::new(Runner))
        .fetch_pull_request("/repo", 42)
        .await;
    // Then
    assert!(
        matches!(result, Err(GitHostError::External(message)) if message.contains("Invalid GitHub timestamp"))
    );
}

#[test]
fn test_issue検索_修飾子を含む入力をタイトルの語として引用する() {
    // Given
    let criteria = IssueCriteria {
        cursor: None,
        title: crate::domain::search_term::SearchTerm::new("a\" is:closed"),
        labels: vec!["bug".into(), "ui fix".into()],
        milestone: Some("v1".into()),
    };
    // When / Then
    assert_eq!(
        issue_query(&criteria),
        r#"is:issue is:open "a\" is:closed" in:title label:"bug" label:"ui fix" milestone:"v1""#
    );
}

#[tokio::test]
async fn test_issue検索_千件の境界で同じ秒の重複を除いて続ける() {
    // Given
    struct Runner;
    #[async_trait::async_trait]
    impl GhCommandRunner for Runner {
        async fn output_with_timeout(
            &self,
            args: &[&str],
            _: &str,
            _: std::time::Duration,
        ) -> GhCommandOutput {
            let endpoint = args[1];
            assert!(endpoint.starts_with(
                "search/issues?q=repo:{owner}/{repo}+is%3Aissue+is%3Aopen+label%3A%22bug%22"
            ));
            let (query, page) = endpoint
                .split_once("&sort=created&order=desc&per_page=100&page=")
                .unwrap();
            let (total, range) = if query.ends_with("created%3A%3C%3D2024-01-01T00%3A00%3A00Z") {
                assert_eq!(page, "1");
                (2, 1..=2)
            } else {
                let first = 1002 - page.parse::<usize>().unwrap() * 100;
                (1001, first..=first + 99)
            };
            let items = range
                .rev()
                .map(|number| {
                    let created = if number <= 2 {
                        "2024-01-01T00:00:00Z"
                    } else {
                        "2024-02-01T00:00:00Z"
                    };
                    serde_json::json!({
                        "number": number, "title": "title", "state": "open", "url": "api",
                        "user": {"login": "author"}, "created_at": created, "updated_at": "updated"
                    })
                })
                .collect::<Vec<_>>();
            GhCommandOutput::Success(
                serde_json::json!({"total_count":total,"incomplete_results":false,"items":items})
                    .to_string(),
            )
        }
    }
    let gateway = GitHubGitHostGateway::with_runner(Arc::new(Runner));
    // When
    let result = gateway
        .search_issues(
            "/repo",
            &IssueCriteria {
                labels: vec!["bug".into()],
                ..Default::default()
            },
            1002,
        )
        .await
        .unwrap();
    // Then
    assert!(!result.has_more);
    assert!(result
        .issues
        .iter()
        .map(|issue| issue.number)
        .eq((1..=1001).rev()));
}

#[tokio::test]
async fn test_issue検索_件数の先に続くときと検索が完了しないときを区別する() {
    // Given
    struct Runner(bool);
    #[async_trait::async_trait]
    impl GhCommandRunner for Runner {
        async fn output_with_timeout(
            &self,
            _: &[&str],
            _: &str,
            _: std::time::Duration,
        ) -> GhCommandOutput {
            let item = serde_json::json!({"number":1,"title":"fix","state":"open","url":"api","user":null,"created_at":"created","updated_at":"updated"});
            GhCommandOutput::Success(
                serde_json::json!({
                    "total_count":101, "incomplete_results":self.0, "items":[item]
                })
                .to_string(),
            )
        }
    }
    let criteria = IssueCriteria {
        title: crate::domain::search_term::SearchTerm::new("fix"),
        ..Default::default()
    };
    // When / Then
    for incomplete in [false, true] {
        let gateway = GitHubGitHostGateway::with_runner(Arc::new(Runner(incomplete)));
        let result = gateway.search_issues("/repo", &criteria, 1).await;
        if incomplete {
            assert!(result.is_err());
        } else {
            assert!(result.unwrap().has_more);
        }
    }
}

#[tokio::test]
async fn test_issue検索_同じ秒の千件から進めないときは打ち切る() {
    // Given
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Runner(AtomicUsize);
    #[async_trait::async_trait]
    impl GhCommandRunner for Runner {
        async fn output_with_timeout(
            &self,
            _: &[&str],
            _: &str,
            _: std::time::Duration,
        ) -> GhCommandOutput {
            let call = self.0.fetch_add(1, Ordering::SeqCst);
            assert!(call < 20, "同じ境界で検索を繰り返している");
            let first = call % 10 * 100 + 1;
            let items = (first..first + 100)
                .map(|number| {
                    serde_json::json!({
                        "number":number,"title":"fix","state":"open","url":"api","user":null,
                        "created_at":"2024-01-01T00:00:00Z","updated_at":"updated"
                    })
                })
                .collect::<Vec<_>>();
            GhCommandOutput::Success(
                serde_json::json!({
                    "total_count":1001,"incomplete_results":false,"items":items
                })
                .to_string(),
            )
        }
    }
    let runner = Arc::new(Runner(AtomicUsize::new(0)));
    let gateway = GitHubGitHostGateway::with_runner(runner.clone());
    let criteria = IssueCriteria {
        labels: vec!["bug".into()],
        ..Default::default()
    };
    // When
    let result = gateway.search_issues("/repo", &criteria, 1001).await;
    // Then
    assert!(
        matches!(result, Err(GitHostError::External(message)) if message.contains("cannot advance"))
    );
    assert_eq!(runner.0.load(Ordering::SeqCst), 20);
}

#[tokio::test]
async fn test_issue検索_次の購読では二ページ目だけを読む() {
    // Given
    #[derive(Default)]
    struct Runner(parking_lot::Mutex<Vec<String>>);
    #[async_trait::async_trait]
    impl GhCommandRunner for Runner {
        async fn output_with_timeout(
            &self,
            args: &[&str],
            _: &str,
            _: std::time::Duration,
        ) -> GhCommandOutput {
            let page = args[1].rsplit_once("&page=").unwrap().1;
            self.0.lock().push(page.to_owned());
            let range = match page {
                "1" => 2..=101,
                "2" => 1..=1,
                _ => panic!("unexpected page"),
            };
            let items = range
                .rev()
                .map(|number| {
                    serde_json::json!({
                        "number":number,"title":"fix","state":"open","url":"api",
                        "created_at":"2024-01-01T00:00:00Z","updated_at":"updated"
                    })
                })
                .collect::<Vec<_>>();
            GhCommandOutput::Success(
                serde_json::json!({"total_count":101,"incomplete_results":false,"items":items})
                    .to_string(),
            )
        }
    }
    let runner = Arc::new(Runner::default());
    let gateway = GitHubGitHostGateway::with_runner(runner.clone());
    let mut criteria = IssueCriteria {
        labels: vec!["bug".into()],
        ..Default::default()
    };
    let first = gateway
        .search_issues("/repo", &criteria, 100)
        .await
        .unwrap();
    criteria.cursor = first.next_cursor;
    // When
    let page = gateway
        .search_issues("/repo", &criteria, 100)
        .await
        .unwrap();
    // Then
    assert_eq!(*runner.0.lock(), ["1", "2"]);
    assert_eq!(page.issues.len(), 1);
    assert_eq!(page.issues[0].number, 1);
    assert!(page.next_cursor.is_none());
}
