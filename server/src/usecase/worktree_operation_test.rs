use super::*;

#[tokio::test]
async fn test_worktree削除_先行変更を待ち新規変更を拒否し中断後は解放する() {
    // Given
    let operations = WorktreeOperations::default();
    let mutation = operations.mutate("/worktree").unwrap();
    // When
    let deletion = operations.delete("/worktree");
    tokio::pin!(deletion);
    assert!(futures_util::poll!(&mut deletion).is_pending());
    // Then
    assert!(operations.mutate("/worktree").is_err());
    assert!(operations.mutate("/other").is_ok());
    assert!(operations.delete("/worktree").await.is_err());
    drop(mutation);
    let guard = deletion.await.unwrap();
    assert!(operations.mutate("/worktree").is_err());
    drop(guard);
    assert!(operations.mutate("/worktree").is_ok());
}

#[tokio::test]
async fn test_worktree削除_待機中のキャンセルで変更受付を復旧する() {
    let operations = WorktreeOperations::default();
    let mutation = operations.mutate("/worktree").unwrap();
    {
        let deletion = operations.delete("/worktree");
        tokio::pin!(deletion);
        assert!(futures_util::poll!(&mut deletion).is_pending());
    }
    assert!(operations.mutate("/worktree").is_ok());
    drop(mutation);
}

#[tokio::test]
async fn test_worktree削除_lease解放中も一覧を読め排他終了で対象を消す() {
    struct Locks {
        releasing: Arc<tokio::sync::Notify>,
        released: Arc<Mutex<std::sync::mpsc::Receiver<()>>>,
    }
    struct Lease;
    impl WorktreeOperationLease for Lease {}
    impl WorktreeOperationLease for Locks {}
    impl Drop for Locks {
        fn drop(&mut self) {
            self.releasing.notify_one();
            self.released
                .lock()
                .recv()
                .expect("lease解放を確認する側が終了した");
        }
    }
    struct Backend(
        Arc<tokio::sync::Notify>,
        Arc<Mutex<std::sync::mpsc::Receiver<()>>>,
    );
    #[async_trait::async_trait]
    impl WorktreeOperationLocks for Backend {
        fn mutation(&self, _: &str) -> Result<Box<dyn WorktreeOperationLease>, GitError> {
            Ok(Box::new(Lease))
        }
        async fn deletion(&self, _: &str) -> Result<Box<dyn WorktreeOperationLease>, GitError> {
            Ok(Box::new(Locks {
                releasing: self.0.clone(),
                released: self.1.clone(),
            }))
        }
    }
    // Given
    let (release, released) = std::sync::mpsc::channel();
    let releasing = Arc::new(tokio::sync::Notify::new());
    let operations = Arc::new(WorktreeOperations::new(Arc::new(Backend(
        releasing.clone(),
        Arc::new(Mutex::new(released)),
    ))));
    let deleting = |operations: &WorktreeOperations| {
        let mut paths = Vec::new();
        operations.for_each_deleting_worktree(|worktree| paths.push(worktree.path.clone()));
        paths
    };
    let mut guard = operations
        .delete_many(&["/worktree".into(), "workspace-state:worktree".into()])
        .await
        .unwrap();
    guard
        .accept(WorktreeDeletionTarget {
            repository_root: "/repo".into(),
            path: "/worktree".into(),
            branch: None,
        })
        .unwrap();
    // When
    let mut task = tokio::task::spawn_blocking(move || drop(guard));
    for _ in 0..2 {
        tokio::select! {
            _ = releasing.notified() => {},
            result = &mut task => panic!("lease解放の通知前に終了した: {result:?}"),
        }
        {
            let slots = operations
                .worktrees
                .try_lock()
                .expect("lease解放中に一覧がロックされている");
            for slot in slots.values().filter_map(Weak::upgrade) {
                assert!(slot.state.try_lock().is_some());
            }
        }
        // Then
        assert_eq!(deleting(&operations), vec!["/worktree"]);
        assert!(operations.mutate("/worktree").is_err());
        assert!(operations.mutate("workspace-state:worktree").is_err());
        release.send(()).unwrap();
    }
    task.await.unwrap();
    assert!(deleting(&operations).is_empty());
    assert!(operations.mutate("/worktree").is_ok());
    assert!(operations.mutate("workspace-state:worktree").is_ok());
}

#[tokio::test]
async fn test_worktree削除待ち_取り消しで予約を解放する() {
    use crate::common::operation_context::{OperationContext, OperationStopped};
    // Given
    let operations = WorktreeOperations::default();
    let mutation = operations.mutate("/worktree").unwrap();
    let token = tokio_util::sync::CancellationToken::new();
    let context = OperationContext::new(None, Arc::new(token.clone()));
    let deletion = crate::common::operation_context::wait(&context, operations.delete("/worktree"));
    tokio::pin!(deletion);
    assert!(futures_util::poll!(&mut deletion).is_pending());
    // When
    token.cancel();
    let result = deletion.await;
    // Then
    assert!(matches!(result, Err(OperationStopped::Cancelled)));
    assert!(operations.mutate("/worktree").is_ok());
    drop(mutation);
    assert!(operations.delete("/worktree").await.is_ok());
}

#[tokio::test(start_paused = true)]
async fn test_worktree削除待ち_期限切れで全対象の予約を解放する() {
    use crate::common::operation_context::{Deadline, OperationContext, OperationStopped};
    use std::time::Duration;
    // Given
    let operations = WorktreeOperations::default();
    let mutation = operations.mutate("/worktree").unwrap();
    let identities = ["/worktree".to_string(), "/other".to_string()];
    let context = OperationContext::default().with_deadline(Deadline::new(
        tokio::time::Instant::now().into_std() + Duration::from_millis(100),
    ));
    let deletion =
        crate::common::operation_context::wait(&context, operations.delete_many(&identities));
    tokio::pin!(deletion);
    assert!(futures_util::poll!(&mut deletion).is_pending());
    for identity in &identities {
        assert!(operations.mutate(identity).is_err());
    }
    // When
    let result = tokio::time::timeout(Duration::from_secs(2), deletion)
        .await
        .expect("timed out waiting for deletion");
    // Then
    assert!(matches!(result, Err(OperationStopped::Expired)));
    for identity in &identities {
        assert!(operations.mutate(identity).is_ok());
    }
    drop(mutation);
    assert!(operations.delete_many(&identities).await.is_ok());
}
