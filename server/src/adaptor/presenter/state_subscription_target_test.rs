use super::*;

#[test]
fn test_引数なしの購読_実行木一覧とデーモン情報を往復し余分な引数を拒否する() {
    // Given
    for (name, target, extra) in [
        (
            "execution-overview",
            SubscriptionTarget::ExecutionOverview,
            "/repo",
        ),
        ("daemon-info", SubscriptionTarget::DaemonInfo, "unexpected"),
    ] {
        // When
        let parsed = SubscriptionTarget::from_parts(name, &[]);
        // Then
        assert_eq!(parsed, Ok(target.clone()));
        assert_eq!(target.parts(), (name, vec![]));
        assert_eq!(target.to_string(), name);
        assert_eq!(SubscriptionTarget::parse(&target.to_string()), Ok(target));
        assert!(SubscriptionTarget::from_parts(name, &[extra]).is_err());
    }
}

#[test]
fn test_購読対象_空の引数と不正な件数と未知の名前を拒否する() {
    // Given / When / Then
    for value in [
        "branches:0:",
        "branches:8:/repo",
        "session-history:5:/repo1:0",
        "session-history:5:/repo2:-1",
        "missing",
    ] {
        assert!(SubscriptionTarget::parse(value).is_err(), "{value}");
    }
    for count in [1, 100, 120, 402, 420] {
        let target = SubscriptionTarget::SessionHistory("/repo".into(), count, None);
        assert_eq!(SubscriptionTarget::parse(&target.to_string()), Ok(target));
    }
}

#[test]
fn test_購読対象_日本語と区切りを含む引数を往復し不正な構造を拒否する() {
    // Given
    let args = ["/作業:repo", "feat/test"];
    // When
    let target = SubscriptionTarget::from_parts("branches", &args).unwrap();
    // Then
    assert_eq!(
        target,
        SubscriptionTarget::Branches(args[0].into(), Some(args[1].into()))
    );
    assert_eq!(
        target.parts(),
        ("branches", args.map(String::from).to_vec())
    );
    assert_eq!(SubscriptionTarget::parse(&target.to_string()), Ok(target));
    for (name, args) in [
        ("branches", vec![""]),
        ("branches", vec![" "]),
        ("branches", vec!["/repo\0"]),
        ("session-history", vec!["/repo", "0"]),
        ("session-history", vec!["/repo", "invalid"]),
        ("session-history", vec!["/repo", "020"]),
        ("session-history", vec!["/repo", "+20"]),
        ("providers", vec!["extra"]),
        ("unknown", vec![]),
    ] {
        assert!(SubscriptionTarget::from_parts(name, &args).is_err());
    }
}

#[test]
fn test_automation購読対象_prompt種別を検証して往復する() {
    use crate::domain::workflow::PromptKind;
    // Given / When / Then
    for (name, args, target) in [
        ("workflows", vec![], SubscriptionTarget::Workflows(None)),
        (
            "workflows",
            vec!["/wt"],
            SubscriptionTarget::Workflows(Some("/wt".into())),
        ),
        (
            "workflow",
            vec!["dev", "/wt"],
            SubscriptionTarget::Workflow(Some("/wt".into()), "dev".into()),
        ),
        (
            "prompts",
            vec!["system", "/wt"],
            SubscriptionTarget::Prompts(Some("/wt".into()), PromptKind::System),
        ),
        (
            "prompt",
            vec!["system", "rules/coding.md", "/wt"],
            SubscriptionTarget::PromptFile(
                Some("/wt".into()),
                PromptKind::System,
                "rules/coding.md".into(),
            ),
        ),
        (
            "diagnostics",
            vec!["/wt"],
            SubscriptionTarget::Diagnostics(Some("/wt".into())),
        ),
        (
            "repository-layer",
            vec!["/wt"],
            SubscriptionTarget::RepositoryLayer("/wt".into()),
        ),
        (
            "repository-trust",
            vec!["/repo"],
            SubscriptionTarget::RepositoryTrust("/repo".into()),
        ),
        (
            "workflow-names",
            vec!["/wt"],
            SubscriptionTarget::WorkflowNames("/wt".into()),
        ),
        (
            "workflow",
            vec!["dev"],
            SubscriptionTarget::Workflow(None, "dev".into()),
        ),
        (
            "prompts",
            vec!["system"],
            SubscriptionTarget::Prompts(None, PromptKind::System),
        ),
        (
            "prompt",
            vec!["system", "rules/coding.md"],
            SubscriptionTarget::PromptFile(None, PromptKind::System, "rules/coding.md".into()),
        ),
        ("diagnostics", vec![], SubscriptionTarget::Diagnostics(None)),
    ] {
        let parsed = SubscriptionTarget::from_parts(name, &args).unwrap();
        assert_eq!(parsed, target);
        assert_eq!(
            parsed.parts(),
            (
                name,
                args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>()
            )
        );
        assert_eq!(SubscriptionTarget::parse(&parsed.to_string()), Ok(parsed));
    }
    for (name, args) in [
        ("workflows", vec!["/wt", "extra"]),
        ("workflow-names", vec![]),
        ("workflow", vec![]),
        ("prompts", vec!["policy"]),
        ("prompts", vec!["policies"]),
        ("prompts", vec!["Policy"]),
        ("prompt", vec!["policy"]),
        ("prompt", vec!["unknown", "key"]),
        ("diagnostics", vec!["/wt", "extra"]),
    ] {
        assert!(
            SubscriptionTarget::from_parts(name, &args).is_err(),
            "{name} {args:?}"
        );
    }
}

#[test]
fn test_worktree作成元の購読対象_検索語の有無と候補の対象が往復する() {
    // Given
    let cases = [
        ("available-branches", vec!["/repo"]),
        ("available-branches", vec!["/repo", "search=fix/side bar"]),
        ("worktree-bases", vec!["/repo"]),
        ("notion-label-options", vec!["/repo"]),
    ];
    // When
    let results: Vec<_> = cases
        .iter()
        .map(|(name, args)| SubscriptionTarget::from_parts(name, args).unwrap())
        .collect();
    // Then
    for ((name, args), target) in cases.iter().zip(&results) {
        assert_eq!(
            target.parts(),
            (*name, args.iter().map(|arg| arg.to_string()).collect())
        );
        assert_eq!(
            &SubscriptionTarget::parse(&target.to_string()).unwrap(),
            target
        );
    }
    assert_eq!(
        results[1],
        SubscriptionTarget::AvailableBranches(
            "/repo".into(),
            crate::domain::search_term::SearchTerm::new("fix/side bar")
        )
    );
    for bad in [
        vec!["/repo", "search="],
        vec!["/repo", "fix"],
        vec!["/repo", "search=a", "search=b"],
    ] {
        assert!(
            SubscriptionTarget::from_parts("available-branches", &bad).is_err(),
            "{bad:?}"
        );
    }
}

#[test]
fn test_notion購読対象_絞り込み無しの引数は往復で同じ対象になる() {
    // Given
    let args = ["/repo", "20"];
    // When
    let plain = SubscriptionTarget::from_parts("notion-tasks", &args).unwrap();
    let parsed = SubscriptionTarget::parse(&plain.to_string()).unwrap();
    // Then
    assert_eq!(
        plain.parts(),
        ("notion-tasks", args.map(String::from).to_vec())
    );
    assert_eq!(parsed, plain);
}

#[test]
fn test_notion購読対象_ラベルの並び順と重複だけが違う引数は同じ対象と同じ文字列になる() {
    // Given
    let first = [
        "/repo",
        "40",
        "title=Task",
        r#"labels={"Tags":["z","a","a"],"Status":["Todo"]}"#,
    ];
    let second = [
        "/repo",
        "40",
        r#"labels={"Status":["Todo"],"Tags":["a","z"]}"#,
        "title=Task",
    ];
    // When
    let a = SubscriptionTarget::from_parts("notion-tasks", &first).unwrap();
    let b = SubscriptionTarget::from_parts("notion-tasks", &second).unwrap();
    let parsed = SubscriptionTarget::parse(&a.to_string()).unwrap();
    // Then
    assert_eq!(a, b);
    assert_eq!(a.to_string(), b.to_string());
    assert_eq!(
        a.parts(),
        (
            "notion-tasks",
            vec![
                "/repo".into(),
                "40".into(),
                "title=Task".into(),
                r#"labels={"Status":["Todo"],"Tags":["a","z"]}"#.into()
            ]
        )
    );
    assert_eq!(parsed, b);
}

#[test]
fn test_notion購読対象_不正な引数はinvalid_idにする() {
    // Given
    let cases = [
        vec!["/repo", "0"],
        vec!["/repo", "020"],
        vec!["/repo", "+20"],
        vec!["/repo", "20", "title="],
        vec!["/repo", "20", "labels={}"],
        vec!["/repo", "20", "labels=invalid"],
        vec!["/repo", "20", "labels={\"Status\":[]}"],
        vec!["/repo", "20", "title=a", "title=b"],
        vec![
            "/repo",
            "20",
            r#"labels={"Status":["Todo"]}"#,
            r#"labels={"Status":["Done"]}"#,
        ],
        vec!["/repo", "20", r#"labels={"":["Todo"]}"#],
        vec!["/repo", "20", r#"labels={"Status":[""]}"#],
        vec!["/repo", "20", "unknown=a"],
    ];
    // When
    let results: Vec<_> = cases
        .iter()
        .map(|args| SubscriptionTarget::from_parts("notion-tasks", args))
        .collect();
    // Then
    for (args, result) in cases.iter().zip(results) {
        assert_eq!(result, Err(SubscriptionError::InvalidId), "{args:?}");
    }
}

#[test]
fn test_cli購読対象_絞り込みの正規順序とpathで使える軸を守る() {
    // Given
    let valid = [
        "session",
        "file=src/a.rs",
        "state=open",
        "author=self",
        "unread=true",
        "thread=a",
        "thread=b",
    ];
    // When
    let target = SubscriptionTarget::from_parts("review-session-threads", &valid).unwrap();
    // Then
    assert_eq!(
        SubscriptionTarget::parse(&target.to_string()).unwrap(),
        target
    );
    for args in [
        vec!["session", "state=open", "file=src/a.rs"],
        vec!["session", "thread=b", "thread=a"],
        vec!["session", "thread=a", "thread=a"],
        vec!["session", "unread=1"],
        vec!["session", "state=unknown"],
    ] {
        assert!(SubscriptionTarget::from_parts("review-session-threads", &args).is_err());
    }
    for filters in [
        vec!["file="],
        vec!["state=unknown"],
        vec!["file=a", "file=b"],
        vec!["state=open", "file=a"],
        vec!["thread=b", "thread=a"],
        vec!["thread=a", "thread=a"],
    ] {
        let mut args = vec!["/repo"];
        args.extend(filters);
        assert_eq!(
            SubscriptionTarget::from_parts("review-worktree-threads", &args),
            Err(SubscriptionError::InvalidId)
        );
    }
    for filter in ["author=self", "unread=false"] {
        assert!(
            SubscriptionTarget::from_parts("review-worktree-threads", &["/repo", filter]).is_err()
        );
    }
    for (name, args) in [
        ("workflow-execution", vec!["id"]),
        ("workflow-output", vec!["id", "node"]),
        ("review-session-thread", vec!["id", "thread"]),
        ("review-session-thread-history", vec!["id", "thread"]),
        ("review-worktree-threads", vec!["/repo", "state=resolved"]),
    ] {
        let target = SubscriptionTarget::from_parts(name, &args).unwrap();
        assert_eq!(
            SubscriptionTarget::parse(&target.to_string()).unwrap(),
            target
        );
    }
}

#[test]
fn test_terminal購読_タブ用所有者をsessionと区別して往復する() {
    // Given
    let target =
        SubscriptionTarget::from_parts("workspace-terminal", &["/作業:repo", "tab:first"]).unwrap();
    // When / Then
    assert_eq!(
        SubscriptionTarget::parse(&target.to_string()),
        Ok(target.clone())
    );
    assert_ne!(
        target,
        SubscriptionTarget::from_parts("terminal", &["/作業:repo", "tab:first"]).unwrap()
    );
    assert!(SubscriptionTarget::from_parts("workspace-terminal", &["/repo", " "]).is_err());
    assert_eq!(
        SubscriptionTarget::parse("terminal-startup-command"),
        Ok(SubscriptionTarget::TerminalStartupCommand)
    );
}

#[test]
fn test_terminal購読対象_三種の持ち主の名前と引数が往復する() {
    use crate::domain::terminal_surface::TerminalSurfaceOwner;
    use crate::domain::workspace_tree::WorkspaceIdentity;
    // Given
    let workspace = WorkspaceIdentity::new("/作業:repo");
    let owners = [
        (
            TerminalSurfaceOwner::workspace(workspace.clone()).unwrap(),
            "terminal",
            vec!["/作業:repo"],
        ),
        (
            TerminalSurfaceOwner::session(workspace.clone(), "session").unwrap(),
            "terminal",
            vec!["/作業:repo", "session"],
        ),
        (
            TerminalSurfaceOwner::workspace_terminal(workspace, "tab").unwrap(),
            "workspace-terminal",
            vec!["/作業:repo", "tab"],
        ),
    ];
    // When / Then
    for (owner, name, args) in owners {
        let target = SubscriptionTarget::Terminal(owner);
        assert_eq!(
            target.parts(),
            (name, args.iter().map(|arg| (*arg).into()).collect())
        );
        assert_eq!(SubscriptionTarget::from_parts(name, &args), Ok(target));
    }
}

#[test]
fn test_ファイル購読_境界外の相対pathを受け付けない() {
    // Given / When / Then
    for target in ["directory", "file-tab", "file-threads"] {
        for path in ["../file", "/outside", ".git/config"] {
            let mut args = vec!["/repo", path];
            if target == "file-tab" {
                args.push("head");
            }
            assert!(SubscriptionTarget::from_parts(target, &args).is_err());
        }
    }
}

#[test]
fn test_node_artifact購読_node実行idだけを保持する() {
    // Given / When
    let target = SubscriptionTarget::from_parts("node-artifact", &["node-1"]);
    // Then
    assert_eq!(
        target.unwrap(),
        SubscriptionTarget::NodeArtifact("node-1".into())
    );
}

#[test]
fn test_絞込購読_条件と区切り文字を含む名前が往復する() {
    // Given
    for filters in [
        vec!["name=main"],
        vec!["changed=true"],
        vec!["name=main", "changed=true"],
        vec!["name=日本語/:= changed=true", "changed=true"],
        vec!["name=changed=true"],
        vec!["name= "],
    ] {
        let mut args = vec!["/作業:repo"];
        args.extend(filters);
        // When
        let target = SubscriptionTarget::from_parts("filtered-files", &args).unwrap();
        let (name, parts) = target.parts();
        let restored = SubscriptionTarget::parse(&target.to_string());
        // Then
        assert_eq!(name, "filtered-files");
        assert_eq!(parts, args);
        assert_eq!(restored, Ok(target.clone()));
        assert_eq!(
            SubscriptionTarget::from_parts(
                name,
                &parts.iter().map(String::as_str).collect::<Vec<_>>()
            ),
            Ok(target)
        );
    }
}

#[test]
fn test_絞込購読_空条件と不正な順序と重複と未知の条件を拒否する() {
    // Given
    for filters in [
        vec![],
        vec!["name="],
        vec!["name=\0"],
        vec!["changed=true", "name=main"],
        vec!["changed=false"],
        vec!["unknown=true"],
        vec!["name=main", "name=other"],
        vec!["changed=true", "changed=true"],
        vec!["name=main", "changed=true", "changed=true"],
    ] {
        let mut args = vec!["/repo"];
        args.extend(filters);
        // When
        let result = SubscriptionTarget::from_parts("filtered-files", &args);
        // Then
        assert_eq!(result, Err(SubscriptionError::InvalidId), "{args:?}");
    }
}

#[test]
fn test_thread一覧購読対象_基準と差分を添えるthreadを正規の順で受け取る() {
    // Given
    let args = ["/repo", "branch-base", "thread=b", "thread=a", "thread=b"];
    // When
    let target = SubscriptionTarget::from_parts("review-threads", &args).unwrap();
    // Then
    assert_eq!(
        target,
        SubscriptionTarget::ReviewThreads(
            "/repo".into(),
            ReviewBase::BranchBase,
            vec!["a".into(), "b".into()]
        )
    );
    assert_eq!(
        target.parts(),
        (
            "review-threads",
            vec![
                "/repo".to_string(),
                "branch-base".into(),
                "thread=a".into(),
                "thread=b".into()
            ]
        )
    );
    assert_eq!(
        SubscriptionTarget::parse(&target.to_string()).unwrap(),
        target
    );
    for invalid in [
        &["/repo"][..],
        &["/repo", "index"],
        &["/repo", "head", "thread="],
        &["/repo", "head", "file=a.rs"],
    ] {
        assert!(SubscriptionTarget::from_parts("review-threads", invalid).is_err());
    }
}

#[test]
fn test_履歴購読_検索語を往復し不正な件数を拒否する() {
    // Given / When / Then
    for target in [
        SubscriptionTarget::SessionHistory(
            "/repo".into(),
            20,
            crate::domain::search_term::SearchTerm::new("Thread"),
        ),
        SubscriptionTarget::ArchivedHistory("/repo".into(), None),
        SubscriptionTarget::ArchivedHistory(
            "/repo".into(),
            crate::domain::search_term::SearchTerm::new("名前"),
        ),
    ] {
        assert_eq!(
            SubscriptionTarget::parse(&target.to_string()).unwrap(),
            target
        );
    }
    for args in [
        vec!["/repo", "0", "search=term"],
        vec!["/repo", "01", "search=term"],
    ] {
        assert!(SubscriptionTarget::from_parts("session-history", &args).is_err());
    }
    assert!(SubscriptionTarget::from_parts("archived-history", &["/repo", "name=term"]).is_err());
}

#[test]
fn test_履歴購読_空検索を拒否し前後の空白を無視する() {
    // Given / When / Then
    for input in ["search=", "search=  "] {
        assert!(matches!(
            SubscriptionTarget::from_parts("session-history", &["/repo", "20", input]),
            Err(SubscriptionError::InvalidId)
        ));
        assert!(matches!(
            SubscriptionTarget::from_parts("archived-history", &["/repo", input]),
            Err(SubscriptionError::InvalidId)
        ));
    }
    let input = "search= Thread ";
    let expected = crate::domain::search_term::SearchTerm::new("Thread");
    let raw = format!("session-history:5:/repo2:20{}:{input}", input.len());
    assert!(SubscriptionTarget::parse(&raw).is_err());
    assert_eq!(
        SubscriptionTarget::from_parts("session-history", &["/repo", "20", input]).unwrap(),
        SubscriptionTarget::SessionHistory("/repo".into(), 20, expected.clone())
    );
    let raw = format!("archived-history:5:/repo{}:{input}", input.len());
    assert!(SubscriptionTarget::parse(&raw).is_err());
    assert_eq!(
        SubscriptionTarget::from_parts("archived-history", &["/repo", input]).unwrap(),
        SubscriptionTarget::ArchivedHistory("/repo".into(), expected)
    );
    assert!(SubscriptionTarget::parse("archived-history:05:/repo").is_err());
}

#[test]
fn test_pr購読_対象を往復し不正なjob番号を拒む() {
    // Given / When / Then
    for target in [
        SubscriptionTarget::PullRequest("/repo".into()),
        SubscriptionTarget::PullRequestBases("/repo".into()),
        SubscriptionTarget::CheckLog("/repo".into(), crate::domain::git_host::ActionsJobId(42)),
    ] {
        assert_eq!(SubscriptionTarget::parse(&target.to_string()), Ok(target));
    }
    for job in ["0", "-1", "01", "a"] {
        assert!(SubscriptionTarget::from_parts("check-log", &["/repo", job]).is_err());
    }
}

#[test]
fn test_一覧購読_開始位置を往復し重複と空を拒否する() {
    for name in ["issues", "notion-tasks"] {
        // Given
        let args = ["/repo", "100", "cursor=abc:123=="];
        // When
        let target = SubscriptionTarget::from_parts(name, &args).unwrap();
        // Then
        assert_eq!(target.parts().1, args);
        assert_eq!(
            SubscriptionTarget::parse(&target.to_string()).unwrap(),
            target
        );
        assert!(SubscriptionTarget::from_parts(name, &["/repo", "100", "cursor="]).is_err());
        assert!(
            SubscriptionTarget::from_parts(name, &["/repo", "100", "cursor=a", "cursor=b"])
                .is_err()
        );
    }
}

#[test]
fn test_一覧購読_メタ情報を型ごと往復し不正な指定を拒否する() {
    // Given
    for name in ["review-session-threads", "review-worktree-threads"] {
        let args = [
            "id",
            "state=open",
            r#"metadata={ "z":false, "n":9223372036854775807, "a":"値=3", "zero":-0 }"#,
            "thread=x",
        ];
        let invalid = [
            vec!["id", "metadata=[]"],
            vec!["id", "metadata={}", "metadata={}"],
            vec!["id", "thread=a", "metadata={}"],
            vec!["id", r#"metadata={"a":null}"#],
        ];
        // When
        let target = SubscriptionTarget::from_parts(name, &args).unwrap();
        let parts = target.parts();
        let restored = SubscriptionTarget::parse(&target.to_string());
        let empty = SubscriptionTarget::from_parts(name, &["id", "metadata={}"]).unwrap();
        let omitted = SubscriptionTarget::from_parts(name, &["id"]).unwrap();
        let rejected = invalid.map(|bad| SubscriptionTarget::from_parts(name, &bad));
        // Then
        assert_eq!(
            parts.1[2],
            r#"metadata={"a":"値=3","n":9223372036854775807,"z":false,"zero":0}"#
        );
        assert_eq!(restored, Ok(target));
        assert_eq!(empty, omitted);
        for result in rejected {
            assert_eq!(result, Err(SubscriptionError::InvalidId));
        }
    }
}

#[test]
fn test_sessionタブ購読_idだけを受け取り往復する() {
    // Given
    let args = ["agent-session"];
    // When
    let target = SubscriptionTarget::from_parts("session-tab", &args).unwrap();
    // Then
    assert_eq!(
        SubscriptionTarget::parse(&target.to_string()).unwrap(),
        target
    );
    assert_eq!(
        target,
        SubscriptionTarget::SessionTab("agent-session".into())
    );
    assert!(SubscriptionTarget::from_parts("session-tab", &[]).is_err());
    assert!(SubscriptionTarget::from_parts("session-tab", &["/repo", "agent-session"]).is_err());
    assert!(SubscriptionTarget::from_parts("session-tab", &[" "]).is_err());
}

#[test]
fn test_issue絞り込み対象_件数と条件を正規化して往復する() {
    // Given / When
    let target = SubscriptionTarget::from_parts(
        "issues",
        &[
            "/repo",
            "100",
            "label=z",
            "search=Fix",
            "milestone=release",
            "label=a",
            "label=z",
        ],
    )
    .unwrap();
    let expected = SubscriptionTarget::Issues(
        crate::usecase::git_host::git_host_usecase::IssueListRequest {
            cursor: None,
            repo_path: "/repo".into(),
            count: std::num::NonZeroUsize::new(100).unwrap(),
            filter: crate::domain::git_host::IssueFilter {
                labels: vec!["a".into(), "z".into()],
                milestone: Some("release".into()),
                search: crate::domain::search_term::SearchTerm::new("Fix"),
            },
        },
    );
    // Then
    assert_eq!(target, expected);
    assert_eq!(
        SubscriptionTarget::parse(&target.to_string()).unwrap(),
        target
    );
    let options = SubscriptionTarget::from_parts("issue-options", &["/repo"]).unwrap();
    assert_eq!(
        SubscriptionTarget::parse(&options.to_string()).unwrap(),
        SubscriptionTarget::IssueOptions("/repo".into())
    );
    for count in ["0", "01", "+1", "no"] {
        assert!(SubscriptionTarget::from_parts("issues", &["/repo", count]).is_err());
    }
    assert_eq!(
        target.parts().1,
        [
            "/repo",
            "100",
            "label=a",
            "label=z",
            "milestone=release",
            "search=Fix"
        ]
    );
    for bad in ["label=", "state=open", "milestone=", "search=", "search= "] {
        assert!(SubscriptionTarget::from_parts("issues", &["/repo", "100", bad]).is_err());
    }
    assert!(SubscriptionTarget::from_parts(
        "issues",
        &["/repo", "100", "milestone=a", "milestone=b"]
    )
    .is_err());
    assert!(
        SubscriptionTarget::from_parts("issues", &["/repo", "100", "search=a", "search=b"])
            .is_err()
    );
}
