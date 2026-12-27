use super::*;
use crate::usecase::test_helpers::*;
use parking_lot::Mutex;
#[test]
fn test_worktree作成をdtoへ合成する() {
    // Given
    let fake = Arc::new(<FakeRepo as Default>::default());
    let entry = usecase(fake.clone())
        .create_worktree("/r", "feat/issues/1302", true, Some("main"))
        // When
        .unwrap();
    // Then
    assert_eq!(entry.branch, "feat/issues/1302");
    assert_eq!(entry.path, "/r-worktrees/feat/issues/1302");

    // base 指定時は usecase が releash-base を設定する（旧 gateway 内蔵処理の引き上げ）。
    assert_eq!(
        *fake.set_branch_base_override_calls.lock(),
        vec![("feat/issues/1302".to_string(), Some("main".to_string()))]
    );
}

#[test]
fn test_worktree作成_base未指定ではbase設定しない() {
    let fake = Arc::new(<FakeRepo as Default>::default());
    usecase(fake.clone())
        .create_worktree("/r", "feat", true, None)
        .unwrap();
    assert!(fake.set_branch_base_override_calls.lock().is_empty());
}

#[test]
fn test_worktreeのbase候補_ローカルとoriginのブランチを順に並べデフォルトブランチを添える() {
    // Given
    let fake = Arc::new(FakeRepo {
        branches: vec![
            Branch::remote("origin/main"),
            Branch::local("main"),
            Branch::remote("upstream/main"),
            Branch::local("feature"),
            Branch::remote("origin/feature"),
        ],
        default_branch: Some("main".into()),
        ..<FakeRepo as Default>::default()
    });
    // When
    let bases = usecase(fake).worktree_bases("/main").unwrap();
    // Then
    assert_eq!(
        bases,
        (
            vec![
                Branch::local("feature"),
                Branch::local("main"),
                Branch::remote("origin/feature"),
                Branch::remote("origin/main"),
            ],
            Some("main".into())
        )
    );
}

#[test]
fn test_作業worktree一覧_隔離worktreeを除きmainを先頭にブランチ名順で返す() {
    // Given
    let fake = Arc::new(FakeRepo {
        worktrees: vec![
            wt("/main-worktrees/feature-b", "feature-b", false),
            wt(
                "/main-worktrees/.releash-isolated/node-a1",
                "releash/isolated/node-a1",
                false,
            ),
            wt("/main", "main", true),
            wt(
                "/main-worktrees/other-a1",
                "releash/isolated/other-a1",
                false,
            ),
            wt("/main-worktrees/feature-a", "feature-a", false),
        ],
        ..<FakeRepo as Default>::default()
    });
    // When
    let worktrees = usecase(fake).list_working_worktrees("/main").unwrap();
    // Then
    assert_eq!(
        worktrees
            .iter()
            .map(|worktree| worktree.branch.as_str())
            .collect::<Vec<_>>(),
        vec![
            "main",
            "feature-a",
            "feature-b",
            "releash/isolated/other-a1"
        ]
    );
}

#[test]
fn test_ブランチ状態_worktreeの有無を付け隔離worktreeのブランチを含めない() {
    // Given
    let fake = Arc::new(FakeRepo {
        branches: vec![
            Branch::local("feature"),
            Branch::local("main"),
            Branch::local("releash/isolated/retained-a1"),
            Branch::local("releash/isolated/hidden-a1"),
            Branch::remote("origin/main"),
        ],
        worktrees: vec![
            wt("/main", "main", true),
            wt(
                "/main-worktrees/.releash-isolated/hidden-a1",
                "releash/isolated/hidden-a1",
                false,
            ),
            wt("/main-worktrees/detached", "detached-head", false),
        ],
        ..<FakeRepo as Default>::default()
    });
    // When
    let mut branches = usecase(fake).list_branches_with_worktree("/main").unwrap();
    branches.sort_by(|(left, _), (right, _)| left.name.cmp(&right.name));
    // Then
    assert_eq!(
        branches,
        vec![
            (Branch::local("detached-head"), true),
            (Branch::local("feature"), false),
            (Branch::local("main"), true),
            (Branch::local("releash/isolated/retained-a1"), false),
        ]
    );
}

#[test]
fn test_worktree作成はunc_repo_pathから意味保存でpathを導出する() {
    let fake = Arc::new(<FakeRepo as Default>::default());

    let entry = usecase(fake)
        .create_worktree(r"\\server\share\repo", "feat/issues/1302", true, None)
        .unwrap();

    assert_eq!(entry.path, "//server/share/repo-worktrees/feat/issues/1302");
}

#[test]
fn test_worktree作成エラーをusecaseエラーへ変換する() {
    let fake = Arc::new(FakeRepo {
        fail_create_worktree: true,
        ..<FakeRepo as Default>::default()
    });
    let err = usecase(fake)
        .create_worktree("/r", "feat", true, None)
        .unwrap_err();
    assert_eq!(err.to_string(), "boom");
}

#[tokio::test]
pub async fn test_worktree削除_対応ブランチのbaseを後始末する() {
    // Given
    let fake = Arc::new(FakeRepo {
        removed_branch: Some("feat".to_string()),
        ..<FakeRepo as Default>::default()
    });
    // When
    usecase(fake.clone())
        .remove_worktree(fake.as_ref(), "/r", "/wt", false)
        .await
        .unwrap();
    // Then
    assert!(fake.operations.mutate("/wt").is_ok());
    assert_eq!(
        *fake.set_branch_base_override_calls.lock(),
        vec![("feat".to_string(), None)]
    );
}
#[tokio::test]
pub async fn test_削除中worktree_管理情報が消えても対象だけ残しguard終了で消す() {
    // Given
    let fake = Arc::new(<FakeRepo as Default>::default());
    let repository = usecase(fake.clone());
    let mut deletion = fake
        .operations
        .delete("/main-worktrees/feature")
        .await
        .unwrap();
    deletion
        .accept(
            crate::domain::git::worktree_operation::WorktreeDeletionTarget {
                repository_root: "/main".into(),
                path: "/main-worktrees/feature".into(),
                branch: Some("feature".into()),
            },
        )
        .unwrap();
    for path in [
        Some("/main-worktrees/feature"),
        Some("/alias/feature"),
        None,
    ] {
        let scanned = std::iter::once(wt("/main", "main", true))
            .chain(path.map(|path| wt(path, "feature", false)))
            .collect();
        // When
        let rows = repository.with_deleting_worktrees("/main", scanned);
        // Then
        assert_eq!(rows.len(), 2);
        assert!(!rows[0].1);
        assert!(rows[1].1);
        assert_eq!(rows[1].0.branch, "feature");
        assert_eq!(rows[1].0.path, path.unwrap_or("/main-worktrees/feature"));
    }
    drop(deletion);
    let rows = repository.with_deleting_worktrees("/main", vec![wt("/main", "main", true)]);
    assert_eq!(rows.len(), 1);
    assert!(!rows[0].1);
    assert!(fake.operations.mutate("/main-worktrees/feature").is_ok());
}
#[tokio::test]
pub async fn test_削除中worktree_ブランチ名が不明でもパスごとに対象を残す() {
    // Given
    let fake = Arc::new(<FakeRepo as Default>::default());
    let repository = usecase(fake.clone());
    let mut deletions = Vec::new();
    for path in ["/main-worktrees/one", "/main-worktrees/two"] {
        let mut deletion = fake.operations.delete(path).await.unwrap();
        deletion
            .accept(
                crate::domain::git::worktree_operation::WorktreeDeletionTarget {
                    repository_root: "/main".into(),
                    path: path.into(),
                    branch: None,
                },
            )
            .unwrap();
        deletions.push(deletion);
    }
    // When
    let rows = repository.with_deleting_worktrees(
        "/main",
        vec![
            wt("/main-worktrees/other", "unknown", false),
            wt("/main-worktrees/one", "feature", false),
        ],
    );
    // Then
    assert_eq!(rows.len(), 3);
    assert!(!rows[0].1);
    assert_eq!(rows[1].0.branch, "feature");
    assert!(rows[1].1);
    assert_eq!(rows[2].0.branch, "/main-worktrees/two");
    assert_eq!(rows[2].0.path, "/main-worktrees/two");
    assert!(rows[2].1);
    drop(deletions);
    assert!(deleting_rows(&repository).is_empty());
}
#[tokio::test]
pub async fn test_worktree削除_base後始末の失敗を返し削除中を解いて通知する() {
    let fake = Arc::new(FakeRepo {
        removed_branch: Some("feature".into()),
        fail_cleanup: true,
        ..Default::default()
    });
    let subscriptions = crate::test_support::state_subscription::test_subscriptions();
    let mut changes = subscriptions.changes();
    let repository = usecase(fake.clone()).with_state_publisher(subscriptions);
    let error = repository
        .remove_worktree(fake.as_ref(), "/repo", "/wt", false)
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), "cleanup failed");
    assert!(deleting_rows(&repository).is_empty());
    assert!(fake.operations.mutate("/wt").is_ok());
    assert_eq!(
        changes.try_recv().unwrap(),
        crate::usecase::state_subscription::target::StateChangeSource::Repository(vec![
            "/repo".into()
        ])
    );
    assert_eq!(
        changes.try_recv().unwrap(),
        crate::usecase::state_subscription::target::StateChangeSource::Repository(vec![
            "/repo".into()
        ])
    );
}
#[tokio::test]
pub async fn test_worktree削除_紐づくterminal_surfaceを先に停止する() {
    // Given
    let fake = Arc::new(<FakeRepo as Default>::default());
    // When
    usecase(fake.clone())
        .remove_worktree(fake.as_ref(), "/r", "/wt", false)
        .await
        .unwrap();
    // Then
    assert!(fake.operations.mutate("/wt").is_ok());
    // worktree 本体の削除（removed 0 件時点）より前に停止が呼ばれる。
    assert_eq!(
        *fake.killed_worktree_terminals.lock(),
        vec![("/wt".to_string(), 0)]
    );
    assert_eq!(
        *fake.removed_worktrees.lock(),
        vec![("/wt".to_string(), false)]
    );
}
#[tokio::test]
pub async fn test_worktree削除_削除失敗を返しterminal停止は実行する() {
    // Given
    let fake = Arc::new(FakeRepo {
        fail_remove_worktree: true,
        ..<FakeRepo as Default>::default()
    });
    // When
    usecase(fake.clone())
        .remove_worktree(fake.as_ref(), "/r", "/wt", false)
        .await
        .unwrap_err();
    // Then
    assert!(fake.operations.mutate("/wt").is_ok());
    assert_eq!(
        *fake.killed_worktree_terminals.lock(),
        vec![("/wt".to_string(), 0)]
    );
    // 削除に失敗した場合は releash-base の後始末を行わない。
    assert!(fake.set_branch_base_override_calls.lock().is_empty());
}
#[tokio::test]
pub async fn test_worktree削除_archive失敗ではterminalとフォルダを削除しない() {
    // Given
    let fake = Arc::new(FakeRepo {
        fail_archive: true,
        ..Default::default()
    });
    // When
    let error = usecase(fake.clone())
        .remove_worktree(fake.as_ref(), "/repo", "/wt", false)
        .await
        .unwrap_err();
    // Then
    assert_eq!(error.to_string(), "archive failed");
    assert!(fake.removed_worktrees.lock().is_empty());
    assert!(fake.killed_worktree_terminals.lock().is_empty());
}
#[tokio::test]
pub async fn test_worktree削除_archiveがフォルダ削除に先行する() {
    // Given
    let fake = Arc::new(<FakeRepo as Default>::default());
    // When
    usecase(fake.clone())
        .remove_worktree(fake.as_ref(), "/repo", "/wt", false)
        .await
        .unwrap();
    assert!(fake.operations.mutate("/wt").is_ok());
    // Then
    assert_eq!(
        *fake.archived_worktrees.lock(),
        vec![("/wt".to_string(), 0)]
    );
    assert_eq!(fake.removed_worktrees.lock().len(), 1);
}
#[tokio::test]
pub async fn test_worktree削除_所属不一致とlockedとdirtyではarchiveしない() {
    for (invalid, locked, dirty) in [(true, false, 0), (false, true, 0), (false, false, 1)] {
        // Given
        let mut worktree = wt("/wt", "feature", false);
        worktree.is_locked = locked;
        let fake = Arc::new(FakeRepo {
            fail_validate_removal: invalid,
            dirty,
            worktrees: vec![worktree],
            ..Default::default()
        });
        // When
        let result = usecase(fake.clone())
            .remove_worktree(fake.as_ref(), "/repo", "/wt", false)
            .await;
        // Then
        assert!(result.is_err());
        assert!(fake.archived_worktrees.lock().is_empty());
        assert!(fake.killed_worktree_terminals.lock().is_empty());
        assert!(fake.removed_worktrees.lock().is_empty());
    }
}
#[tokio::test]
pub async fn test_worktree削除_受理後も削除終了まで一覧と排他を保つ() {
    for fail in [false, true] {
        // Given
        let (release, blocked) = std::sync::mpsc::channel();
        let fake = Arc::new(FakeRepo {
            current_branch: "feature".into(),
            removed_branch: Some("feature".into()),
            fail_remove_worktree: fail,
            remove_continue: Some(Mutex::new(blocked)),
            ..Default::default()
        });
        let repository = usecase(fake.clone());
        // When
        let mut deletion = tokio::spawn({
            let repository = repository.clone();
            let fake = fake.clone();
            async move {
                repository
                    .remove_worktree(fake.as_ref(), "/repo", "/wt", false)
                    .await
            }
        });
        tokio::select! {
           _ = fake.remove_started.notified() => {}
           result = &mut deletion => panic!("remove_started の前に削除が終了した {result:?}"),
        }
        // Then
        assert_eq!(*fake.archived_worktrees.lock(), vec![("/wt".into(), 0)]);
        assert!(fake.operations.mutate("/wt").is_err());
        assert!(fake.operations.mutate("/other").is_ok());
        assert!(repository.get_repository_status_scan("/wt").is_ok());
        assert!(repository
            .remove_worktree(fake.as_ref(), "/repo", "/wt", false)
            .await
            .is_err());
        let rows = deleting_rows(&repository);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0.branch, "feature");
        assert_eq!(rows[0].0.path, "/wt");
        assert!(rows[0].1);
        assert!(fake.removed_worktrees.lock().is_empty());
        assert!(fake.set_branch_base_override_calls.lock().is_empty());
        assert!(!deletion.is_finished());
        release.send(()).unwrap();
        assert_eq!(deletion.await.unwrap().is_err(), fail);
        assert!(fake.operations.mutate("/wt").is_ok());
        assert!(deleting_rows(&repository).is_empty());
        assert_eq!(fake.removed_worktrees.lock().len(), usize::from(!fail));
        assert_eq!(
            fake.set_branch_base_override_calls.lock().len(),
            usize::from(!fail)
        );
    }
}
#[tokio::test]
pub async fn test_worktree削除_base設定の後始末が終わるまで一覧と排他を保つ() {
    // Given
    let (release, blocked) = std::sync::mpsc::channel();
    let fake = Arc::new(FakeRepo {
        current_branch: "feature".into(),
        removed_branch: Some("feature".into()),
        cleanup_continue: Some(Mutex::new(blocked)),
        ..Default::default()
    });
    let repository = usecase(fake.clone());
    // When
    let mut deletion = tokio::spawn({
        let repository = repository.clone();
        let fake = fake.clone();
        async move {
            repository
                .remove_worktree(fake.as_ref(), "/repo", "/wt", false)
                .await
        }
    });
    tokio::select! {
       _ = fake.cleanup_started.notified() => {}
       result = &mut deletion => panic!("cleanup_started の前に削除が終了した {result:?}"),
    }
    // Then
    assert_eq!(fake.removed_worktrees.lock().len(), 1);
    let rows = deleting_rows(&repository);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].1);
    assert!(fake.operations.mutate("/wt").is_err());
    assert!(repository.get_repository_status_scan("/wt").is_ok());
    assert!(!deletion.is_finished());
    release.send(()).unwrap();
    deletion.await.unwrap().unwrap();
    assert!(fake.operations.mutate("/wt").is_ok());
    assert!(deleting_rows(&repository).is_empty());
}
#[tokio::test]
pub async fn test_worktree削除_archive完了前には受理も背景削除も一覧追加もしない() {
    // Given
    let fake = Arc::new(FakeRepo {
        archive_continue: Some(tokio::sync::Notify::new()),
        ..Default::default()
    });
    let repository = usecase(fake.clone());
    let removal = repository.remove_worktree(fake.as_ref(), "/repo", "/wt", false);
    tokio::pin!(removal);
    // When
    assert!(futures_util::poll!(&mut removal).is_pending());
    // Then
    assert!(fake.removed_worktrees.lock().is_empty());
    assert!(fake.killed_worktree_terminals.lock().is_empty());
    assert!(deleting_rows(&repository).is_empty());
    fake.archive_continue.as_ref().unwrap().notify_one();
    removal.await.unwrap();
    assert!(fake.operations.mutate("/wt").is_ok());
    assert_eq!(fake.removed_worktrees.lock().len(), 1);
}
#[tokio::test]
pub async fn test_worktree削除_ブランチ取得の停止を保持し後続操作へ進まない() {
    use crate::common::operation_context::OperationStopped;
    for stopped in [OperationStopped::Expired, OperationStopped::Cancelled] {
        for force in [false, true] {
            // Given
            let fake = Arc::new(FakeRepo {
                stop_current_branch: Some(stopped),
                ..Default::default()
            });
            let publisher = crate::test_support::state_subscription::test_subscriptions();
            let mut changes = crate::test_support::state_subscription::changes(&publisher);
            let repository = usecase(fake.clone()).with_state_publisher(publisher);
            // When
            let error = repository
                .remove_worktree(fake.as_ref(), "/repo", "/wt", force)
                .await
                .unwrap_err();
            // Then
            assert!(
                matches!(error, UsecaseError::Repository(crate::domain::git::error::GitError::Technical(ref actual)) if *actual == stopped.into())
            );
            assert!(fake.archived_worktrees.lock().is_empty());
            assert!(fake.killed_worktree_terminals.lock().is_empty());
            assert!(fake.removed_worktrees.lock().is_empty());
            assert!(fake.set_branch_base_override_calls.lock().is_empty());
            assert_eq!(
                changes.try_recv(),
                Err(tokio::sync::broadcast::error::TryRecvError::Empty)
            );
            assert!(deleting_rows(&repository).is_empty());
            assert!(fake.operations.mutate("/wt").is_ok());
        }
    }
}
#[tokio::test]
pub async fn test_worktree削除_ブランチ名を取得できなくてもarchive後に受理する() {
    for force in [false, true] {
        // Given
        let (release, blocked) = std::sync::mpsc::channel();
        let fake = Arc::new(FakeRepo {
            fail_current_branch: true,
            remove_continue: Some(Mutex::new(blocked)),
            ..Default::default()
        });
        let repository = usecase(fake.clone());
        // When
        let mut deletion = tokio::spawn({
            let repository = repository.clone();
            let fake = fake.clone();
            async move {
                repository
                    .remove_worktree(fake.as_ref(), "/repo", "/wt", force)
                    .await
            }
        });
        tokio::select! {
           _ = fake.remove_started.notified() => {}
           result = &mut deletion => panic!("remove_started の前に削除が終了した {result:?}"),
        }
        // Then
        assert_eq!(*fake.archived_worktrees.lock(), vec![("/wt".into(), 0)]);
        assert_eq!(
            *fake.killed_worktree_terminals.lock(),
            vec![("/wt".into(), 0)]
        );
        assert!(fake.removed_worktrees.lock().is_empty());
        assert!(fake.operations.mutate("/wt").is_err());
        let rows = deleting_rows(&repository);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0.branch, "/wt");
        assert_eq!(rows[0].0.path, "/wt");
        assert!(rows[0].1);
        assert!(!deletion.is_finished());
        release.send(()).unwrap();
        deletion.await.unwrap().unwrap();
        assert!(fake.operations.mutate("/wt").is_ok());
        assert_eq!(*fake.removed_worktrees.lock(), vec![("/wt".into(), force)]);
        assert!(deleting_rows(&repository).is_empty());
    }
}
#[tokio::test]
pub async fn test_worktree削除_リポジトリ識別情報を取得できないときarchive前に拒否する() {
    // Given
    let fake = Arc::new(FakeRepo {
        fail_main_repo_path: true,
        ..Default::default()
    });
    let repository = usecase(fake.clone());
    // When
    assert!(repository
        .remove_worktree(fake.as_ref(), "/repo", "/wt", false)
        .await
        .is_err());
    // Then
    assert!(fake.archived_worktrees.lock().is_empty());
    assert!(fake.removed_worktrees.lock().is_empty());
    assert!(fake.operations.mutate("/wt").is_ok());
}
#[tokio::test]
pub async fn test_repository更新_操作成功後だけ購読へ通知する() {
    use crate::usecase::state_subscription::StateChangeSource;
    // Given
    let fake = Arc::new(FakeRepo::default());
    let publisher = crate::test_support::state_subscription::test_subscriptions();
    let mut changes = publisher.changes();
    let repository = usecase(fake.clone()).with_state_publisher(publisher.clone());
    // When
    repository
        .create_worktree("/repo", "feature", true, None)
        .unwrap();
    // Then
    assert_eq!(
        changes.try_recv().unwrap(),
        StateChangeSource::Repository(vec!["/repo".into()])
    );
    assert_eq!(
        changes.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    );

    // When
    repository
        .remove_worktree(fake.as_ref(), "/repo", "/wt", false)
        .await
        .unwrap();
    assert!(fake.operations.mutate("/wt").is_ok());
    // Then
    for _ in 0..2 {
        assert_eq!(
            changes.try_recv().unwrap(),
            StateChangeSource::Repository(vec!["/repo".into()])
        );
    }
    assert_eq!(
        changes.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    );

    // Given
    let failed = Arc::new(FakeRepo {
        fail_create_worktree: true,
        fail_validate_removal: true,
        ..Default::default()
    });
    let repository = usecase(failed.clone()).with_state_publisher(publisher);
    // When
    assert!(repository
        .create_worktree("/repo", "feature", true, None)
        .is_err());
    assert!(repository
        .remove_worktree(failed.as_ref(), "/repo", "/wt", false)
        .await
        .is_err());
    // Then
    assert_eq!(
        changes.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    );
}

#[test]
fn test_origin取得_指定パスを渡しurlの有無を返す() {
    // Given
    for origin_url in [Some("git@github.com:user/repo.git".to_string()), None] {
        let fake = Arc::new(FakeRepo {
            origin_url: origin_url.clone(),
            ..Default::default()
        });
        // When
        let result = usecase(fake.clone()).origin_url("/requested");
        // Then
        assert_eq!(result.unwrap(), origin_url);
        assert_eq!(*fake.origin_url_calls.lock(), ["/requested"]);
    }
}

#[test]
fn test_origin取得_取得失敗を呼び出し元へ返す() {
    // Given
    let fake = Arc::new(FakeRepo {
        origin_error: Some(crate::domain::git::GitError::External(
            "origin read failed".into(),
        )),
        ..Default::default()
    });
    // When
    let result = usecase(fake.clone()).origin_url("/requested");
    // Then
    assert!(
        matches!(result, Err(UsecaseError::Repository(crate::domain::git::GitError::External(message))) if message == "origin read failed")
    );
    assert_eq!(*fake.origin_url_calls.lock(), ["/requested"]);
}

fn source_fake(failure: Option<&'static str>) -> Arc<FakeRepo> {
    use crate::domain::git::{BranchState, FileStatus, Tracking, WorktreeBranch};
    Arc::new(FakeRepo {
        source_branch: Some(WorktreeBranch {
            name: "feature".into(),
            state: BranchState::Tracking(Tracking {
                upstream: "origin/feature".into(),
                ahead: 1,
                behind: 1,
            }),
        }),
        source_files: vec![
            FileStatus {
                path: "a".into(),
                index_status: "modified".into(),
                worktree_status: "modified".into(),
                conflict: None,
            },
            FileStatus {
                path: "new".into(),
                index_status: "none".into(),
                worktree_status: "new".into(),
                conflict: None,
            },
        ],
        git_failure: failure,
        ..Default::default()
    })
}

#[test]
fn test_git複合操作_順に実行し失敗した段階で後続を打ち切る() {
    use crate::domain::git::Push;
    for operation in ["commit", "commit_push", "commit_sync", "sync"] {
        for failure in [None, Some("commit"), Some("pull"), Some("push")] {
            // Given
            let fake = source_fake(failure);
            let service = usecase(fake.clone());
            let steps = match operation {
                "commit" => vec![GitCall::Commit("message".into())],
                "commit_push" => vec![
                    GitCall::Commit("message".into()),
                    GitCall::Push(Push::ToUpstream),
                ],
                "commit_sync" => vec![
                    GitCall::Commit("message".into()),
                    GitCall::Pull,
                    GitCall::Push(Push::ToUpstream),
                ],
                _ => vec![GitCall::Pull, GitCall::Push(Push::ToUpstream)],
            };
            let stop = steps.iter().position(|call| match call {
                GitCall::Commit(_) => failure == Some("commit"),
                GitCall::Pull => failure == Some("pull"),
                GitCall::Push(_) => failure == Some("push"),
                _ => false,
            });
            // When
            let result = match operation {
                "commit" => service.commit("/r", " message "),
                "commit_push" => service.commit_and_push("/r", " message "),
                "commit_sync" => service.commit_and_sync("/r", " message "),
                _ => service.sync("/r"),
            };
            // Then
            let expected = &steps[..stop.map_or(steps.len(), |index| index + 1)];
            assert_eq!(*fake.git_calls.lock(), expected, "{operation}/{failure:?}");
            assert_eq!(result.is_err(), stop.is_some());
            if stop.is_some() {
                assert_eq!(
                    matches!(&result, Err(UsecaseError::AfterCommit(_))),
                    matches!(operation, "commit_push" | "commit_sync") && failure != Some("commit")
                );
                assert!(result
                    .unwrap_err()
                    .to_string()
                    .contains(&format!("{} failed", failure.unwrap())));
            }
        }
    }
}

#[test]
fn test_git単独操作_pushの指定とpullとfetchの失敗を呼び出し元へ返す() {
    use crate::domain::git::Push;
    for (operation, expected) in [
        ("push", GitCall::Push(Push::ForceWithLease)),
        ("pull", GitCall::Pull),
        ("fetch", GitCall::Fetch),
    ] {
        for failure in [None, Some(operation)] {
            // Given
            let fake = source_fake(failure);
            let service = usecase(fake.clone());
            // When
            let result = match operation {
                "push" => service.push("/r", true),
                "pull" => service.pull("/r"),
                _ => service.fetch("/r"),
            };
            // Then
            assert_eq!(*fake.git_calls.lock(), [expected.clone()]);
            assert_eq!(result.is_err(), failure.is_some());
        }
    }
}

#[test]
fn test_破棄_追跡ファイルを復元してから未追跡を捨て復元失敗時は捨てない() {
    for failure in [None, Some("restore"), Some("trash")] {
        // Given
        let fake = source_fake(failure);
        // When
        let result = usecase(fake.clone()).discard("/r", &["a".into(), "new".into()]);
        // Then
        let mut expected = vec![GitCall::Restore(vec!["a".into()])];
        if failure != Some("restore") {
            expected.push(GitCall::Trash(vec!["new".into()]));
        }
        assert_eq!(*fake.git_calls.lock(), expected);
        assert_eq!(result.is_err(), failure.is_some());
    }
}

#[test]
fn test_git進行操作_続行と中止に操作種別とメッセージを渡し失敗を返す() {
    use crate::domain::git::{BranchState, Operation, OperationKind, RebaseProgress};
    for kind in [
        OperationKind::Merge,
        OperationKind::Rebase(RebaseProgress {
            onto: "main".into(),
            step: 2,
            total: 3,
        }),
    ] {
        for action in ["continue", "abort"] {
            for failure in [None, Some(action)] {
                // Given
                let mut fake = source_fake(failure);
                Arc::get_mut(&mut fake)
                    .unwrap()
                    .source_branch
                    .as_mut()
                    .unwrap()
                    .state = BranchState::Operating(Operation {
                    kind: kind.clone(),
                    message: Some("original".into()),
                });
                // When
                let result = if action == "continue" {
                    usecase(fake.clone()).continue_operation("/r", " edited ")
                } else {
                    usecase(fake.clone()).abort_operation("/r")
                };
                // Then
                let expected = if action == "continue" {
                    GitCall::Continue(match kind {
                        OperationKind::Merge => crate::domain::git::Continuation::Merge(
                            crate::domain::git::CommitMessage::new("edited").unwrap(),
                        ),
                        OperationKind::Rebase(_) => crate::domain::git::Continuation::Rebase(Some(
                            crate::domain::git::CommitMessage::new("edited").unwrap(),
                        )),
                    })
                } else {
                    GitCall::Abort(kind.clone())
                };
                assert_eq!(*fake.git_calls.lock(), [expected]);
                assert_eq!(result.is_err(), failure.is_some());
            }
        }
    }
}

#[test]
fn test_commit_メッセージかstage済み変更が無ければgitを呼ばない() {
    for (staged, message) in [(true, " \n"), (false, "message")] {
        // Given
        let mut fake = source_fake(None);
        if !staged {
            Arc::get_mut(&mut fake).unwrap().source_files.clear();
        }
        // When
        let result = usecase(fake.clone()).commit("/r", message);
        // Then
        assert!(result.is_err());
        assert!(fake.git_calls.lock().is_empty());
    }
}

#[test]
fn test_続行_commitを作らないときはメッセージ無しで委譲する() {
    use crate::domain::git::{BranchState, Operation, OperationKind, RebaseProgress};
    // Given
    let mut fake = source_fake(None);
    let kind = OperationKind::Rebase(RebaseProgress {
        onto: "main".into(),
        step: 1,
        total: 2,
    });
    Arc::get_mut(&mut fake)
        .unwrap()
        .source_branch
        .as_mut()
        .unwrap()
        .state = BranchState::Operating(Operation {
        kind: kind.clone(),
        message: None,
    });
    // When
    usecase(fake.clone()).continue_operation("/r", "").unwrap();
    // Then
    assert_eq!(
        *fake.git_calls.lock(),
        [GitCall::Continue(crate::domain::git::Continuation::Rebase(
            None
        ))]
    );
}

#[test]
fn test_作業状態_走査結果とブランチを合成し取得失敗を返す() {
    // Given
    for failure in [None, Some("branch")] {
        let fake = source_fake(failure);
        let scan = crate::domain::git::RepositoryStatusScan {
            status: fake.source_files.clone(),
            dirty_count: 2,
        };
        // When
        let result = usecase(fake.clone()).worktree_status("/r", scan);
        // Then
        if failure.is_some() {
            assert!(
                matches!(result, Err(UsecaseError::Repository(GitError::External(message))) if message == "branch failed")
            );
        } else {
            let status = result.unwrap();
            assert_eq!(status.branch(), fake.source_branch.as_ref().unwrap());
            assert_eq!(status.changed_file_count(), 2);
            assert_eq!(status.staged().len(), 1);
            assert_eq!(status.staged()[0].path, "a");
            assert_eq!(status.unstaged().len(), 2);
        }
        assert!(fake.git_calls.lock().is_empty());
    }
}

#[test]
fn test_表示行数_取得結果と失敗を返す() {
    // Given
    for failure in [None, Some("lines")] {
        let fake = source_fake(failure);
        // When
        let result = usecase(fake.clone()).line_changes("/r");
        // Then
        if failure.is_some() {
            assert!(
                matches!(result, Err(UsecaseError::Repository(GitError::External(message))) if message == "lines failed")
            );
        } else {
            assert_eq!(result.unwrap(), Default::default());
        }
        assert_eq!(*fake.git_calls.lock(), [GitCall::Lines]);
    }
}
