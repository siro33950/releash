use releashd::test_support::integration::platform::Deadline;
use releashd::test_support::integration::platform::OperationContext;
use releashd::test_support::integration::platform::OperationStopped;
use releashd::test_support::integration::repository::FileWorktreeOperationLocks;
use releashd::test_support::integration::repository::GitError;
use releashd::test_support::integration::repository::WorktreeOperationLocks;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

#[test]
fn test_registry排他_複製fdが残っても取得とcleanupの両経路で解放する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let locks = FileWorktreeOperationLocks::new(directory.path());
    let registry = locks.registry_lock().unwrap();
    let _duplicate = registry.try_clone().unwrap();
    // When
    let lease = locks.test_lease_registered(registry).unwrap();
    // Then
    let next = locks.open("registry").unwrap();
    fs2::FileExt::try_lock_exclusive(&next).unwrap();
    fs2::FileExt::unlock(&next).unwrap();
    let key = lease.test_key().to_string();
    drop(lease);
    let registry = locks.registry_lock().unwrap();
    let _duplicate = registry.try_clone().unwrap();
    // When
    locks.test_remove_idle_registered(&key, registry).unwrap();
    // Then
    fs2::FileExt::try_lock_exclusive(&next).unwrap();
}

#[test]
pub fn test_worktree変更排他_未認可pathの反復でも解放後のファイル数は増えない() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let locks = FileWorktreeOperationLocks::new(directory.path());
    // When
    for index in 0..128 {
        drop(locks.mutation(&format!("/unauthorized/{index}")).unwrap());
        assert!(locks.mutation(&format!("/invalid\0/{index}")).is_err());
    }
    // Then
    assert_eq!(
        std::fs::read_dir(&locks.test_directory()).unwrap().count(),
        1
    );
}

#[tokio::test]
pub async fn test_worktree変更排他_最後の所有者だけがファイルを削除し再取得後も排他する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let first = FileWorktreeOperationLocks::new(directory.path());
    let second = FileWorktreeOperationLocks::new(directory.path());
    let mutation = first.mutation("/repo/worktree").unwrap();
    let another = second.mutation("/repo/worktree").unwrap();
    // When
    drop(mutation);
    // Then
    assert_eq!(
        std::fs::read_dir(&first.test_directory()).unwrap().count(),
        3
    );
    assert!(futures_util::poll!(first.deletion("/repo/worktree")).is_pending());
    drop(another);
    assert_eq!(
        std::fs::read_dir(&first.test_directory()).unwrap().count(),
        1
    );
    let deletion = second.deletion("/repo/worktree").await.unwrap();
    assert!(first.mutation("/repo/worktree").is_err());
    drop(deletion);
    assert_eq!(
        std::fs::read_dir(&first.test_directory()).unwrap().count(),
        1
    );
    assert!(first.mutation("/repo/worktree").is_ok());
}

#[tokio::test]
pub async fn test_worktree削除排他_別所有者の変更を待ち削除待機中から新しい変更を拒否する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let first = FileWorktreeOperationLocks::new(directory.path());
    let second = FileWorktreeOperationLocks::new(directory.path());
    let mutation = first.mutation("/repo/worktree").unwrap();
    // When
    let deletion = second.deletion("/repo/worktree/");
    tokio::pin!(deletion);
    assert!(futures_util::poll!(&mut deletion).is_pending());
    // Then
    assert!(first.mutation("/repo/worktree").is_err());
    assert!(first.mutation("/other").is_ok());
    drop(mutation);
    let guard = deletion.await.unwrap();
    assert!(first.mutation("/repo/worktree").is_err());
    drop(guard);
    assert!(first.mutation("/repo/worktree").is_ok());
}

#[tokio::test]
pub async fn test_worktree削除排他_取消時は変更受付を戻し別表記も同じ実体として拒否する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("worktree");
    std::fs::create_dir(&path).unwrap();
    let locks = FileWorktreeOperationLocks::new(directory.path());
    let mutation = locks.mutation(path.to_str().unwrap()).unwrap();
    // When
    let alias = path.join(".");
    assert!(futures_util::poll!(locks.deletion(alias.to_str().unwrap())).is_pending());
    // Then
    assert!(locks.mutation(path.to_str().unwrap()).is_ok());
    drop(mutation);
    let guard = locks.deletion(path.to_str().unwrap()).await.unwrap();
    assert!(locks.mutation(alias.to_str().unwrap()).is_err());
    drop(guard);
}

#[cfg(unix)]
#[tokio::test]
pub async fn test_worktree削除排他_フォルダ削除後も親pathの別表記からの変更を拒否する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let parent = directory.path().join("parent");
    std::fs::create_dir(&parent).unwrap();
    let alias = directory.path().join("alias");
    std::os::unix::fs::symlink(&parent, &alias).unwrap();
    let path = parent.join("worktree");
    std::fs::create_dir(&path).unwrap();
    let locks = FileWorktreeOperationLocks::new(directory.path());
    let deletion = locks.deletion(path.to_str().unwrap()).await.unwrap();
    // When
    std::fs::remove_dir(&path).unwrap();
    // Then
    assert!(locks
        .mutation(alias.join("worktree").to_str().unwrap())
        .is_err());
    drop(deletion);
    assert!(locks
        .mutation(alias.join("worktree").to_str().unwrap())
        .is_ok());
}

#[tokio::test]
pub async fn test_worktree削除排他_保存先がファイルならioエラーを返す() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("worktree-operations"), "unavailable").unwrap();
    let locks = FileWorktreeOperationLocks::new(directory.path());
    // When / Then
    assert!(matches!(
        locks.mutation("/repo"),
        Err(GitError::External(_))
    ));
    assert!(matches!(
        locks.deletion("/repo").await,
        Err(GitError::External(_))
    ));
}

#[tokio::test]
pub async fn test_worktree削除排他_registryとactive待ちを期限と取消で終了する() {
    // Given
    for registry_wait in [false, true] {
        for expire in [false, true] {
            let directory = tempfile::tempdir().unwrap();
            let locks = FileWorktreeOperationLocks::new(directory.path());
            tokio::time::pause();
            let start = tokio::time::Instant::now().into_std();
            let registry = registry_wait.then(|| locks.registry_lock().unwrap());
            let mutation = (!registry_wait).then(|| locks.mutation("/repo/worktree").unwrap());
            let token = tokio_util::sync::CancellationToken::new();
            let context = OperationContext::new(
                expire.then(|| Deadline::new(start + Duration::from_millis(50))),
                Arc::new(token.clone()),
            );
            let clock = Arc::new(parking_lot::Mutex::new(start));
            let context = context.with_test_clock(clock.clone());
            // When
            let mut deletion = Box::pin(releashd::test_support::integration::platform::scope(
                context,
                locks.deletion("/repo/worktree"),
            ));
            // Then
            assert!(futures_util::poll!(&mut deletion).is_pending());
            if expire {
                *clock.lock() = start + Duration::from_millis(50);
                tokio::time::advance(Duration::from_millis(50)).await;
            } else {
                token.cancel();
            }
            let result = tokio::time::timeout(Duration::from_secs(2), deletion)
                .await
                .unwrap_or_else(|_| {
                    panic!(
                        "deletion still waiting for {} after {}",
                        if registry_wait { "registry" } else { "active" },
                        if expire { "deadline" } else { "cancellation" }
                    )
                });
            tokio::time::resume();
            assert!(
                matches!(result, Err(GitError::Technical(error)) if error == if expire { OperationStopped::Expired.into() } else { OperationStopped::Cancelled.into() })
            );
            drop(registry);
            drop(mutation);
            assert!(locks.mutation("/repo/worktree").is_ok());
            let lease = locks.deletion("/repo/worktree").await.unwrap();
            drop(lease);
        }
    }
}

#[test]
pub fn test_worktree削除排他_複製されたfdが残ってもleaseの破棄でlockを解放する() {
    let directory = tempfile::tempdir().unwrap();
    let locks = FileWorktreeOperationLocks::new(directory.path());
    let lease = locks.lease("/repo/worktree", true).unwrap();
    fs2::FileExt::try_lock_exclusive(&lease.test_files()[1]).unwrap();
    let _duplicates: Vec<_> = lease
        .test_files()
        .iter()
        .map(|file| file.try_clone().unwrap())
        .collect();
    drop(lease);
    assert!(locks.mutation("/repo/worktree").is_ok());
}

#[test]
pub fn test_worktree変更排他_registry待ちを期限と取消で終了し再取得できる() {
    for expire in [false, true] {
        // Given
        let directory = tempfile::tempdir().unwrap();
        let locks = FileWorktreeOperationLocks::new(directory.path());
        let registry = locks.registry_lock().unwrap();
        let token = tokio_util::sync::CancellationToken::new();
        let start = Instant::now();
        let deadline = start + Duration::from_millis(200);
        let context = OperationContext::new(
            expire.then(|| Deadline::new(deadline)),
            Arc::new(token.clone()),
        )
        .with_test_lock_clock(start, move |now| {
            if expire {
                deadline
            } else {
                token.cancel();
                now
            }
        });
        // When
        let stopped = releashd::test_support::integration::platform::sync_scope(context, || {
            locks.mutation("/repo/worktree").map(drop)
        });
        drop(registry);
        // Then
        assert!(matches!(stopped, Err(GitError::Technical(error))
            if error == if expire { OperationStopped::Expired.into() } else { OperationStopped::Cancelled.into() }));
        drop(locks.mutation("/repo/worktree").unwrap());
        assert_eq!(
            std::fs::read_dir(&locks.test_directory()).unwrap().count(),
            1
        );
        drop(locks.registry_lock().unwrap());
    }
}

#[test]
pub fn test_worktree排他_停止済みscopeの破棄でも最後の所有者がファイルを掃除する() {
    for expire in [false, true] {
        for deleting in [false, true] {
            // Given
            let directory = tempfile::tempdir().unwrap();
            let locks = FileWorktreeOperationLocks::new(directory.path());
            let lease = locks.lease("/repo/worktree", deleting).unwrap();
            let another = (!deleting).then(|| locks.mutation("/repo/worktree").unwrap());
            let token = tokio_util::sync::CancellationToken::new();
            if !expire {
                token.cancel();
            }
            let context = OperationContext::new(
                expire.then(|| Deadline::new(Instant::now())),
                Arc::new(token),
            );
            // When / Then
            releashd::test_support::integration::platform::sync_scope(context, || {
                drop(lease);
                if another.is_some() {
                    assert_eq!(
                        std::fs::read_dir(&locks.test_directory()).unwrap().count(),
                        3
                    );
                }
                drop(another);
                assert_eq!(
                    std::fs::read_dir(&locks.test_directory()).unwrap().count(),
                    1
                );
            });
            assert!(locks.mutation("/repo/worktree").is_ok());
        }
    }
}

#[tokio::test]
pub async fn test_worktree排他_破棄時のregistry競合では待たずlockを解放する() {
    for expire in [false, true] {
        for deleting in [false, true] {
            // Given
            let directory = tempfile::tempdir().unwrap();
            let locks = FileWorktreeOperationLocks::new(directory.path());
            let lease = locks.lease("/repo/worktree", deleting).unwrap();
            let key = lease.test_key().to_owned();
            let registry = locks.registry_lock().unwrap();
            let token = tokio_util::sync::CancellationToken::new();
            if !expire {
                token.cancel();
            }
            let context = OperationContext::new(
                expire.then(|| Deadline::new(Instant::now())),
                Arc::new(token),
            );
            let (done, finished) = std::sync::mpsc::channel();
            // When
            let worker = std::thread::spawn(move || {
                releashd::test_support::integration::platform::sync_scope(context, || drop(lease));
                done.send(()).unwrap();
            });
            let result = finished.recv_timeout(Duration::from_secs(2));
            // Then
            for suffix in ["admission", "active"] {
                let file = locks.open(&format!("{key}.{suffix}")).unwrap();
                fs2::FileExt::try_lock_exclusive(&file).unwrap();
            }
            drop(registry);
            worker.join().unwrap();
            result.expect("waiting for lease drop while registry is held, worker has not signalled completion");
            releashd::test_support::wait_until(
                Duration::from_secs(2),
                "only registry file remains",
                async || std::fs::read_dir(locks.test_directory()).unwrap().count(),
                |count| *count == 1,
            )
            .await;
        }
    }
}
