use super::*;
use crate::usecase::test_helpers::state_subscription::*;

impl StateSubscriptionUsecase {
    async fn refresh_for_test(
        &self,
        target: &SubscriptionTarget,
        signal: ReadSignal,
        changes: &mut tokio::sync::broadcast::Receiver<StateChange>,
    ) {
        let publishing = self
            .workers
            .lock()
            .entry(target.clone())
            .or_insert_with(|| TargetWorker {
                _cancel: tokio::sync::oneshot::channel().0,
                publishing: Default::default(),
            })
            .publishing
            .clone();
        self.refresh_read(target, &publishing, signal, changes)
            .await;
    }
}

#[tokio::test]
async fn test_購読手順_通知を取りこぼしたときは変更を反映してから読む() {
    // Given
    struct Reads(Mutex<Vec<&'static str>>);
    #[async_trait::async_trait]
    impl StateSubscriptionRead for Reads {
        async fn refresh_changed(&self, _: &SubscriptionTarget) -> Result<(), StateReadError> {
            self.0.lock().push("refresh_changed");
            Ok(())
        }
        async fn refresh_external(&self, _: &SubscriptionTarget) -> Result<(), StateReadError> {
            self.0.lock().push("refresh_external");
            Ok(())
        }
        async fn read(&self, _: &SubscriptionTarget) -> Result<StateValue, StateReadError> {
            self.0.lock().push("read");
            Ok(StateValue::TerminalStartupCommand(String::new()))
        }
        fn repositories(&self) -> Vec<String> {
            vec![]
        }
    }
    let reads = Arc::new(Reads(Mutex::new(vec![])));
    let usecase = StateSubscriptionUsecase::new_with_output(
        Arc::new(RecordingOutput::default()),
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(reads.clone(), None, vec![], String::new());
    let target = SubscriptionTarget::TerminalStartupCommand;
    usecase.open_client("client".into()).unwrap();
    usecase.start("client", &target).unwrap();
    let mut changes = usecase.changes.subscribe();

    // When
    usecase
        .refresh_for_test(&target, ReadSignal::Lagged, &mut changes)
        .await;

    // Then
    assert_eq!(*reads.0.lock(), vec!["refresh_changed", "read"]);
}

#[tokio::test]
async fn test_購読手順_開始と停止で購読状態と出力を更新する() {
    // Given
    let output = Arc::new(RecordingOutput::default());
    let usecase = StateSubscriptionUsecase::new_with_output(
        output.clone(),
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(
        Arc::new(RecordingReads {
            calls: Default::default(),
        }),
        None,
        vec![],
        String::new(),
    );
    let target = SubscriptionTarget::TerminalStartupCommand;
    usecase.open_client("client".into()).unwrap();
    // When
    usecase
        .start_subscription("client", &target, &FakeDelivery)
        .await
        .unwrap();
    assert!(usecase.active_targets().contains(&target));
    usecase
        .stop_subscription("client", &target, &FakeDelivery)
        .await
        .unwrap();
    // Then
    assert!(usecase.active_targets().is_empty());
    assert_eq!(*output.initial.lock(), vec![target]);
}

#[tokio::test]
async fn test_購読手順_初期配信の失敗時にclientの対象を戻す() {
    // Given
    let output = Arc::new(RecordingOutput::default());
    output
        .fail_initial
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let usecase = StateSubscriptionUsecase::new_with_output(
        output,
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(
        Arc::new(RecordingReads {
            calls: Default::default(),
        }),
        None,
        vec![],
        String::new(),
    );
    let target = SubscriptionTarget::TerminalStartupCommand;
    usecase.open_client("client".into()).unwrap();
    // When
    let result = usecase
        .start_subscription("client", &target, &FakeDelivery)
        .await;
    // Then
    assert!(matches!(result, Err(StateReadError {
        source: StateReadFailure::Subscription(error), ..
    }) if *error == SubscriptionError::EncodingFailed));
    assert!(usecase.active_targets().is_empty());
}

#[tokio::test]
async fn test_購読手順_streamが無いと開始できない() {
    // Given
    let usecase = StateSubscriptionUsecase::new_with_output(
        Arc::new(RecordingOutput::default()),
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(
        Arc::new(RecordingReads {
            calls: Default::default(),
        }),
        None,
        vec![],
        String::new(),
    );
    let target = SubscriptionTarget::TerminalStartupCommand;
    // When
    let result = usecase
        .start_subscription("client", &target, &FakeDelivery)
        .await;
    // Then
    assert!(matches!(
        result,
        Err(StateReadError {
            source: StateReadFailure::Subscription(error),
            ..
        }) if *error == SubscriptionError::StreamEnded
    ));
    assert!(usecase.active_targets().is_empty());
}

#[test]
fn test_購読手順_対象を検証してclient状態を更新する() {
    let output = Arc::new(RecordingOutput::default());
    let usecase = StateSubscriptionUsecase::new_with_output(
        output.clone(),
        crate::test_support::state_subscription::pending_read_driver(),
    );

    usecase.open_client("client".into()).unwrap();

    assert_eq!(
        usecase.start("missing", &SubscriptionTarget::TerminalStartupCommand),
        Err(SubscriptionError::StreamEnded)
    );
    usecase
        .start("client", &SubscriptionTarget::TerminalStartupCommand)
        .unwrap();
    assert!(usecase
        .active_targets()
        .contains(&SubscriptionTarget::TerminalStartupCommand));
    usecase
        .stop("client", &SubscriptionTarget::TerminalStartupCommand)
        .unwrap();

    assert!(usecase.active_targets().is_empty());
}

#[test]
fn test_監視後始末_停止失敗は保持して次のreconcileで止め直す() {
    let files = Arc::new(crate::usecase::test_helpers::watcher::SubscriptionFiles::default());
    let subscriptions = StateSubscriptionUsecase::new_with_output(
        Arc::new(RecordingOutput::default()),
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(
        Arc::new(RecordingReads {
            calls: Default::default(),
        }),
        Some(Arc::new(crate::usecase::watcher::WatcherUsecase::new(
            None,
            files.clone(),
        ))),
        vec![],
        String::new(),
    );
    let target = SubscriptionTarget::FileThreads("/repo".into(), "file.rs".into());
    subscriptions.open_client("client".into()).unwrap();
    subscriptions.start("client", &target).unwrap();
    assert!(subscriptions.reconcile_watches().is_empty());
    assert_eq!(subscriptions.test_watches().len(), 1);
    files
        .fail_stop
        .store(true, std::sync::atomic::Ordering::SeqCst);
    subscriptions.stop("client", &target).unwrap();
    assert_eq!(subscriptions.test_watches().len(), 1);
    files
        .fail_stop
        .store(false, std::sync::atomic::Ordering::SeqCst);
    assert!(subscriptions.reconcile_watches().is_empty());
    assert!(subscriptions.test_watches().is_empty());
    assert!(files.active.lock().unwrap().is_empty());
}

#[tokio::test]
async fn test_監視失敗_読めたrepositoryを残し対象要素だけ失敗にする() {
    use crate::usecase::fetched::Fetched;
    use crate::usecase::workspace_tree::{WorkspaceList, WorkspaceListRepository};
    let output = Arc::new(RecordingOutput::default());
    let subscriptions = StateSubscriptionUsecase::new_with_output(
        output.clone(),
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(
        Arc::new(RecordingReads {
            calls: Default::default(),
        }),
        None,
        vec![],
        String::new(),
    );
    let list = WorkspaceList {
        repositories: vec![
            WorkspaceListRepository {
                path: "/failed".into(),
                name: "repository".into(),
                worktrees: Fetched::ready(vec![]),
            },
            WorkspaceListRepository {
                path: "/healthy".into(),
                name: "repository".into(),
                worktrees: Fetched::ready(vec![]),
            },
        ],
    };
    subscriptions
        .apply_watch_failures(
            &SubscriptionTarget::Workspaces,
            vec![(
                WatchRequirement::Git("/failed".into()),
                StateReadError::from_error(crate::usecase::watcher::UsecaseError::File(
                    "watch failed".into(),
                )),
            )],
        )
        .await;
    subscriptions
        .publish_read(
            &SubscriptionTarget::Workspaces,
            Ok(StateValue::Workspaces(list)),
            false,
        )
        .unwrap();
    let values = output.update_values.lock();
    let StateValue::Workspaces(list) = &values[0] else {
        panic!("workspaces expected")
    };
    assert!(list.repositories[0].worktrees.value.is_some());
    assert!(list.repositories[0]
        .worktrees
        .error
        .as_ref()
        .unwrap()
        .message
        .contains("watch failed"));
    assert!(list.repositories[1].worktrees.error.is_none());
    drop(values);
    subscriptions
        .apply_watch_failures(&SubscriptionTarget::Workspaces, vec![])
        .await;
    subscriptions
        .publish_read(
            &SubscriptionTarget::Workspaces,
            Ok(StateValue::Workspaces(WorkspaceList {
                repositories: vec![WorkspaceListRepository {
                    path: "/failed".into(),
                    name: "repository".into(),
                    worktrees: Fetched::ready(vec![]),
                }],
            })),
            false,
        )
        .unwrap();
    let values = output.update_values.lock();
    let StateValue::Workspaces(list) = values.last().unwrap() else {
        panic!("workspaces expected")
    };
    assert!(list.repositories[0].worktrees.error.is_none());
}

#[tokio::test]
async fn test_購読手順_初回読取を共有し変化で再読取して最後の停止でworkerを解放する() {
    // Given
    let output = Arc::new(RecordingOutput::default());
    let reads = Arc::new(RecordingReads {
        calls: std::sync::atomic::AtomicUsize::new(0),
    });
    let usecase = StateSubscriptionUsecase::new_with_output(
        output.clone(),
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(reads.clone(), None, vec![], String::new());
    let target = SubscriptionTarget::NodeDetail("/repo".into(), "node".into());
    usecase.open_client("first".into()).unwrap();
    usecase.open_client("second".into()).unwrap();

    // When
    usecase
        .start_subscription("first", &target, &FakeDelivery)
        .await
        .unwrap();
    usecase
        .start_subscription("second", &target, &FakeDelivery)
        .await
        .unwrap();
    // Then
    assert_eq!(reads.calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(*output.initial.lock(), vec![target.clone()]);

    // When
    usecase.notify(StateChangeSource::Worktree("/repo".into()));
    tokio::time::timeout(std::time::Duration::from_secs(1), output.updated.notified())
        .await
        .unwrap();
    // Then
    assert_eq!(reads.calls.load(std::sync::atomic::Ordering::SeqCst), 2);
    assert_eq!(*output.updates.lock(), vec![target.clone()]);

    // When
    usecase
        .stop_subscription("first", &target, &FakeDelivery)
        .await
        .unwrap();
    // Then
    assert_eq!(usecase.test_worker_count(), 1);
    // When
    usecase
        .stop_subscription("second", &target, &FakeDelivery)
        .await
        .unwrap();
    // Then
    assert_eq!(usecase.test_worker_count(), 0);
}

#[tokio::test]
async fn test_定義購読_作業ツリー全体の通知では読まず対象の層の変更で読み直す() {
    // Given
    let reads = Arc::new(RecordingReads {
        calls: Default::default(),
    });
    let usecase = StateSubscriptionUsecase::new_with_output(
        Arc::new(RecordingOutput::default()),
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(reads.clone(), None, vec![], String::new());
    let target = SubscriptionTarget::Diagnostics(Some("/wt".into()));
    usecase.open_client("client".into()).unwrap();
    usecase.start("client", &target).unwrap();
    let mut changes = usecase.changes.subscribe();

    // When / Then
    for (source, expected) in [
        (StateChangeSource::Worktree("/wt".into()), 0),
        (StateChangeSource::RepositoryLayer("/other".into()), 0),
        (StateChangeSource::RepositoryLayer("/wt".into()), 1),
        (StateChangeSource::WorkflowDefinitions, 2),
    ] {
        usecase
            .refresh_for_test(
                &target,
                ReadSignal::Change(StateChange { source }),
                &mut changes,
            )
            .await;
        assert_eq!(
            reads.calls.load(std::sync::atomic::Ordering::SeqCst),
            expected
        );
    }
    usecase.close_client("client");
}

async fn notify_while_reading(
    target: SubscriptionTarget,
    first: StateChangeSource,
    changes: Vec<StateChangeSource>,
) -> (Arc<GatedReads>, Arc<RecordingOutput>) {
    let output = Arc::new(RecordingOutput::default());
    let reads = Arc::new(GatedReads::default());
    let usecase = StateSubscriptionUsecase::new_with_output(
        output.clone(),
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(reads.clone(), None, vec![], String::new());
    usecase.open_client("client".into()).unwrap();
    usecase
        .start_subscription("client", &target, &FakeDelivery)
        .await
        .unwrap();
    usecase.notify(first);
    tokio::time::timeout(std::time::Duration::from_secs(2), reads.blocked.notified())
        .await
        .unwrap();
    for change in changes {
        usecase.notify(change);
    }
    reads.release.notify_one();
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while output.updates.lock().len() < 2 {
            output.updated.notified().await;
        }
    })
    .await
    .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    (reads, output)
}

#[tokio::test]
async fn test_購読手順_読み取り中に溜まった知らせを一回の読み取りにまとめる() {
    // Given / When: 読み取りの間に同じ対象の変化が 5 回届く
    let target = SubscriptionTarget::Workspaces;
    let (reads, output) = notify_while_reading(
        target.clone(),
        StateChangeSource::Worktree("/repo".into()),
        vec![StateChangeSource::Worktree("/repo".into()); 5],
    )
    .await;

    // Then: 初回・止めていた読み取り・まとめた 1 回だけ読み、外部の情報は取り直さない
    assert_eq!(reads.reads(), 3);
    assert_eq!(*output.updates.lock(), vec![target.clone(), target]);
    assert_eq!(reads.external(), 1);
}

#[tokio::test]
async fn test_購読手順_知らせを取りこぼしても読み直すだけで外部の情報は取り直さない() {
    // Given / When: 読み取りの間に、知らせの保持数を超える変化が届く
    let target = SubscriptionTarget::Workspaces;
    let (reads, output) = notify_while_reading(
        target.clone(),
        StateChangeSource::Worktree("/repo".into()),
        vec![StateChangeSource::Worktree("/repo".into()); 200],
    )
    .await;

    // Then
    assert_eq!(reads.reads(), 3);
    assert_eq!(output.updates.lock().len(), 2);
    assert_eq!(reads.external(), 1);
}

#[tokio::test]
async fn test_購読手順_repositoryの増減がまとめた知らせにあれば外部の情報を取り直す() {
    // Given / When: 読み取りの間に、Repository の増減とほかの変化が届く
    let (reads, output) = notify_while_reading(
        SubscriptionTarget::Workspaces,
        StateChangeSource::Worktree("/repo".into()),
        vec![
            StateChangeSource::Repositories,
            StateChangeSource::Worktree("/repo".into()),
        ],
    )
    .await;

    // Then: 開始時の 1 回に加えて、もう 1 回だけ取り直す
    assert_eq!(reads.reads(), 3);
    assert_eq!(output.updates.lock().len(), 2);
    assert_eq!(reads.external(), 2);
}

#[tokio::test]
async fn test_購読読取_初回失敗後も登録を残す() {
    // Given
    let output = Arc::new(RecordingOutput::default());
    let reads = Arc::new(FailingReads {
        fail_read: true.into(),
        fail_refresh: false.into(),
    });
    let usecase = StateSubscriptionUsecase::new_with_output(
        output.clone(),
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(reads.clone(), None, vec![], String::new());
    let target = SubscriptionTarget::TerminalStartupCommand;
    usecase.open_client("client".into()).unwrap();
    // When
    usecase
        .start_subscription("client", &target, &FakeDelivery)
        .await
        .unwrap();
    // Then
    assert!(usecase.active_targets().contains(&target));
    assert_eq!(output.failures.lock().len(), 1);
}

#[tokio::test]
async fn test_購読読取_初回失敗から回復した値を配信する() {
    // Given
    let output = Arc::new(RecordingOutput::default());
    let reads = Arc::new(FailingReads {
        fail_read: true.into(),
        fail_refresh: false.into(),
    });
    let usecase = StateSubscriptionUsecase::new_with_output(
        output.clone(),
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(reads.clone(), None, vec![], String::new());
    let target = SubscriptionTarget::TerminalStartupCommand;
    usecase.open_client("client".into()).unwrap();
    usecase
        .start_subscription("client", &target, &FakeDelivery)
        .await
        .unwrap();
    // When
    reads
        .fail_read
        .store(false, std::sync::atomic::Ordering::SeqCst);
    output.updated.notified().await;
    usecase.notify(StateChangeSource::AppConfig);
    tokio::time::timeout(std::time::Duration::from_secs(2), output.updated.notified())
        .await
        .unwrap();
    usecase.close_client("client");
    // Then
    assert_eq!(output.updates.lock().len(), 1);
}

#[tokio::test]
async fn test_購読読取_回復後の再失敗を配信する() {
    // Given
    let output = Arc::new(RecordingOutput::default());
    let reads = Arc::new(FailingReads {
        fail_read: true.into(),
        fail_refresh: false.into(),
    });
    let usecase = StateSubscriptionUsecase::new_with_output(
        output.clone(),
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(reads.clone(), None, vec![], String::new());
    let target = SubscriptionTarget::TerminalStartupCommand;
    usecase.open_client("client".into()).unwrap();
    usecase
        .start_subscription("client", &target, &FakeDelivery)
        .await
        .unwrap();
    reads
        .fail_read
        .store(false, std::sync::atomic::Ordering::SeqCst);
    output.updated.notified().await;
    usecase.notify(StateChangeSource::AppConfig);
    tokio::time::timeout(std::time::Duration::from_secs(2), output.updated.notified())
        .await
        .unwrap();
    // When
    reads
        .fail_read
        .store(true, std::sync::atomic::Ordering::SeqCst);
    usecase.notify(StateChangeSource::AppConfig);
    tokio::time::timeout(std::time::Duration::from_secs(2), output.updated.notified())
        .await
        .unwrap();
    usecase.close_client("client");
    // Then
    assert_eq!(output.failures.lock().len(), 2);
}

#[tokio::test]
async fn test_notion購読_同じ対象の2つ目の開始では取り直さない() {
    // Given
    let output = Arc::new(RecordingOutput::default());
    let reads = Arc::new(GatedReads::default());
    let subscriptions = StateSubscriptionUsecase::new_with_output(
        output.clone(),
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(reads.clone(), None, vec![], String::new());
    let target = notion_target();
    subscriptions.open_client("a".into()).unwrap();
    subscriptions.open_client("b".into()).unwrap();
    subscriptions
        .start_subscription("a", &target, &FakeDelivery)
        .await
        .unwrap();
    // When
    subscriptions
        .start_subscription("b", &target, &FakeDelivery)
        .await
        .unwrap();
    subscriptions.close_client("a");
    let worker_count = subscriptions.test_worker_count();
    subscriptions.close_client("b");
    // Then
    assert_eq!(reads.external(), 1);
    assert_eq!(reads.reads(), 1);
    assert_eq!(*output.initial.lock(), vec![target]);
    assert_eq!(worker_count, 1);
}

#[tokio::test]
async fn test_notion購読_対象repoの設定変更で取り直す() {
    // Given
    let output = Arc::new(RecordingOutput::default());
    let reads = Arc::new(GatedReads::default());
    let subscriptions = StateSubscriptionUsecase::new_with_output(
        output.clone(),
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(reads.clone(), None, vec![], String::new());
    let target = notion_target();
    subscriptions.open_client("a".into()).unwrap();
    subscriptions
        .start_subscription("a", &target, &FakeDelivery)
        .await
        .unwrap();
    // When
    subscriptions.notify(StateChangeSource::NotionConfig("/repo".into()));
    tokio::time::timeout(std::time::Duration::from_secs(2), reads.blocked.notified())
        .await
        .unwrap();
    reads.release.notify_one();
    tokio::time::timeout(std::time::Duration::from_secs(2), output.updated.notified())
        .await
        .unwrap();
    subscriptions.close_client("a");
    // Then
    assert_eq!(reads.external(), 2);
    assert_eq!(*output.updates.lock(), vec![target]);
}

#[tokio::test]
async fn test_notion購読_最後のclientが閉じたらworkerを止める() {
    // Given
    let reads = Arc::new(GatedReads::default());
    let subscriptions = StateSubscriptionUsecase::new_with_output(
        Arc::new(RecordingOutput::default()),
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(reads, None, vec![], String::new());
    let target = notion_target();
    subscriptions.open_client("a".into()).unwrap();
    subscriptions.open_client("b".into()).unwrap();
    subscriptions
        .start_subscription("a", &target, &FakeDelivery)
        .await
        .unwrap();
    subscriptions
        .start_subscription("b", &target, &FakeDelivery)
        .await
        .unwrap();
    subscriptions.close_client("a");
    let before = subscriptions.test_worker_count();
    // When
    subscriptions.close_client("b");
    // Then
    assert_eq!(before, 1);
    assert_eq!(subscriptions.test_worker_count(), 0);
}

#[derive(Default)]
struct RetainingReads {
    retained: Mutex<std::collections::HashSet<SubscriptionTarget>>,
    releases: Mutex<Vec<SubscriptionTarget>>,
    pause: std::sync::atomic::AtomicBool,
    entered: tokio::sync::Notify,
    resume: tokio::sync::Notify,
}

#[async_trait::async_trait]
impl StateSubscriptionRead for RetainingReads {
    fn acquire_external(&self, target: &SubscriptionTarget) {
        self.retained.lock().insert(target.clone());
    }
    async fn refresh_external(&self, target: &SubscriptionTarget) -> Result<(), StateReadError> {
        if self.pause.load(std::sync::atomic::Ordering::SeqCst) {
            self.entered.notify_one();
            self.resume.notified().await;
        }
        assert!(self.retained.lock().contains(target));
        Ok(())
    }
    async fn read(&self, _: &SubscriptionTarget) -> Result<StateValue, StateReadError> {
        Ok(StateValue::NodeDetail(None))
    }
    fn release_external(&self, target: &SubscriptionTarget) {
        self.retained.lock().remove(target);
        self.releases.lock().push(target.clone());
    }
    fn repositories(&self) -> Vec<String> {
        vec![]
    }
    fn review_comments_dir(&self) -> String {
        "/missing".into()
    }
}

#[tokio::test]
async fn test_notion購読_別のclientの開始が失敗しても購読中の対象は解放しない() {
    // Given
    let output = Arc::new(RecordingOutput::default());
    let reads = Arc::new(RetainingReads::default());
    let subscriptions = StateSubscriptionUsecase::new_with_output(
        output.clone(),
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(reads.clone(), None, vec![], String::new());
    let target = notion_target();
    subscriptions.open_client("a".into()).unwrap();
    subscriptions.open_client("b".into()).unwrap();
    subscriptions
        .start_subscription("a", &target, &FakeDelivery)
        .await
        .unwrap();
    subscriptions.close_client("b");
    // When
    let result = subscriptions
        .start_subscription("b", &target, &FakeDelivery)
        .await;
    let retained = reads.retained.lock().contains(&target);
    let released = reads.releases.lock().clone();
    let workers = subscriptions.test_worker_count();
    subscriptions.close_client("a");
    subscriptions.close_client("b");
    // Then
    assert!(result.is_err());
    assert!(retained);
    assert!(released.is_empty());
    assert_eq!(workers, 1);
}

#[tokio::test]
async fn test_購読開始_初回取得のtaskが中断されても開始中の保有と結果を解放する() {
    // Given
    let target = notion_target();
    let reads = Arc::new(RetainingReads::default());
    reads.pause.store(true, std::sync::atomic::Ordering::SeqCst);
    let subscriptions = StateSubscriptionUsecase::new_with_output(
        Arc::new(RecordingOutput::default()),
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(reads.clone(), None, vec![], String::new());
    subscriptions.open_client("client".into()).unwrap();
    let starting = subscriptions.clone();
    let start_target = target.clone();
    // When
    let task = tokio::spawn(async move {
        starting
            .start_subscription("client", &start_target, &FakeDelivery)
            .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(2), reads.entered.notified())
        .await
        .unwrap();
    task.abort();
    let result = task.await;
    let retained = reads.retained.lock().contains(&target);
    let starting = subscriptions.starting_target.lock().clone();
    let releases = reads.releases.lock().clone();
    subscriptions.close_client("client");
    // Then
    assert!(result.unwrap_err().is_cancelled());
    assert!(!retained);
    assert!(starting.is_none());
    assert_eq!(releases, vec![target]);
}

struct InitialGatedReads {
    entered: tokio::sync::Notify,
    release: tokio::sync::Notify,
    calls: std::sync::atomic::AtomicUsize,
}

#[async_trait::async_trait]
impl StateSubscriptionRead for InitialGatedReads {
    async fn read(&self, _: &SubscriptionTarget) -> Result<StateValue, StateReadError> {
        let call = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if call == 0 {
            self.entered.notify_one();
            self.release.notified().await;
        }
        Ok(StateValue::TerminalStartupCommand(call.to_string()))
    }
    fn repositories(&self) -> Vec<String> {
        Vec::new()
    }
}

#[tokio::test]
async fn test_購読開始_初回読取り中の変化をcontrollerへ引き継いで配信する() {
    // Given
    let reads = Arc::new(InitialGatedReads {
        entered: Default::default(),
        release: Default::default(),
        calls: Default::default(),
    });
    let output = Arc::new(RecordingOutput::default());
    let usecase = StateSubscriptionUsecase::new_with_output(
        output.clone(),
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(reads.clone(), None, vec![], String::new());
    usecase.open_client("client".into()).unwrap();
    let started = tokio::spawn({
        let usecase = usecase.clone();
        async move {
            usecase
                .start_subscription(
                    "client",
                    &SubscriptionTarget::TerminalStartupCommand,
                    &FakeDelivery,
                )
                .await
                .unwrap();
        }
    });
    reads.entered.notified().await;
    // When
    usecase.notify(StateChangeSource::AppConfig);
    reads.release.notify_one();
    started.await.unwrap();
    output.updated.notified().await;
    // Then
    assert_eq!(
        *output.initial_values.lock(),
        vec![StateValue::TerminalStartupCommand("0".into())]
    );
    assert_eq!(
        *output.update_values.lock(),
        vec![StateValue::TerminalStartupCommand("1".into())]
    );
    usecase.close_client("client");
}

#[tokio::test]
async fn test_購読開始_駆動部が終了したら登録を戻して失敗を返す() {
    // Given
    let (driver, requests) = tokio::sync::mpsc::unbounded_channel();
    drop(requests);
    let usecase =
        StateSubscriptionUsecase::new_with_output(Arc::new(RecordingOutput::default()), driver)
            .with_reads(
                Arc::new(RecordingReads {
                    calls: Default::default(),
                }),
                None,
                vec![],
                String::new(),
            );
    usecase.open_client("client".into()).unwrap();
    // When
    let error = usecase
        .start_subscription(
            "client",
            &SubscriptionTarget::TerminalStartupCommand,
            &FakeDelivery,
        )
        .await
        .unwrap_err();
    // Then
    assert!(matches!(error.source, StateReadFailure::Subscription(error)
        if *error == SubscriptionError::StreamEnded));
    assert!(usecase.active_targets().is_empty());
    assert_eq!(usecase.test_worker_count(), 0);
}

#[tokio::test]
async fn test_購読共有_同じclientの片方を停止しても取得とworkerを保持する() {
    // Given
    let output = Arc::new(RecordingOutput::default());
    let reads = Arc::new(RetainingReads::default());
    let usecase = StateSubscriptionUsecase::new_with_output(
        output.clone(),
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(reads.clone(), None, vec![], String::new());
    let target = notion_target();
    usecase.open_client("client".into()).unwrap();
    usecase
        .start_subscription("client", &target, &FakeDelivery)
        .await
        .unwrap();
    usecase
        .start_subscription("client", &target, &FakeDelivery)
        .await
        .unwrap();
    assert_eq!(output.initial.lock().len(), 1);
    // When
    usecase
        .stop_subscription("client", &target, &FakeDelivery)
        .await
        .unwrap();
    // Then
    assert!(usecase.active_targets().contains(&target));
    assert!(reads.retained.lock().contains(&target));
    assert!(reads.releases.lock().is_empty());
    assert_eq!(usecase.test_worker_count(), 1);
    usecase
        .stop_subscription("client", &target, &FakeDelivery)
        .await
        .unwrap();
    assert!(!usecase.active_targets().contains(&target));
    assert!(!reads.retained.lock().contains(&target));
    assert_eq!(usecase.test_worker_count(), 0);
}

#[tokio::test]
async fn test_購読連携_usecaseが配信開始と失敗時の読取停止を行う() {
    // Given
    struct Delivery {
        usecase: StateSubscriptionUsecase,
        output: Arc<RecordingOutput>,
        fail: bool,
        calls: Mutex<Vec<&'static str>>,
    }
    impl StateSubscriptionDelivery for Delivery {
        fn start(&self) -> Result<Option<usize>, StateReadError> {
            assert!(!self.usecase.active_targets().is_empty());
            assert_eq!(self.output.initial.lock().len(), 1);
            self.calls.lock().push("start");
            if self.fail {
                Err(StateReadError::from_error(SubscriptionError::UnknownTarget))
            } else {
                Ok(None)
            }
        }
        fn claim(&self) -> bool {
            self.calls.lock().push("claim");
            true
        }
        fn finish(
            &self,
            active: &std::collections::HashSet<SubscriptionTarget>,
        ) -> Result<(), SubscriptionError> {
            assert!(active.is_empty());
            self.calls.lock().push("finish");
            Ok(())
        }
    }
    for fail in [false, true] {
        let output = Arc::new(RecordingOutput::default());
        let usecase = StateSubscriptionUsecase::new_with_output(
            output.clone(),
            crate::test_support::state_subscription::read_driver(),
        )
        .with_reads(
            Arc::new(RecordingReads {
                calls: Default::default(),
            }),
            None,
            vec![],
            String::new(),
        );
        usecase.open_client("client".into()).unwrap();
        let delivery = Delivery {
            usecase: usecase.clone(),
            output,
            fail,
            calls: Default::default(),
        };
        let target = SubscriptionTarget::TerminalStartupCommand;
        // When
        let result = usecase
            .start_subscription("client", &target, &delivery)
            .await;
        // Then
        if fail {
            assert!(
                matches!(result, Err(StateReadError { source: StateReadFailure::Subscription(error), .. }) if *error == SubscriptionError::UnknownTarget)
            );
        } else {
            result.unwrap();
            usecase
                .stop_subscription("client", &target, &delivery)
                .await
                .unwrap();
        }
        assert_eq!(*delivery.calls.lock(), vec!["start", "claim", "finish"]);
        assert!(usecase.active_targets().is_empty());
        assert_eq!(usecase.test_worker_count(), 0);
    }
}

struct WatchFailureReads(crate::usecase::workspace_tree::WorkspaceList);

#[async_trait::async_trait]
impl StateSubscriptionRead for WatchFailureReads {
    async fn read(&self, target: &SubscriptionTarget) -> Result<StateValue, StateReadError> {
        Ok(match target {
            SubscriptionTarget::Workspaces => StateValue::Workspaces(self.0.clone()),
            SubscriptionTarget::Workflows(None) => StateValue::Workflows(vec![]),
            _ => StateValue::ReleashBase(Some("main".into())),
        })
    }
    fn repositories(&self) -> Vec<String> {
        vec!["/failed".into(), "/healthy".into()]
    }
    fn workflows_dir(&self) -> String {
        "/workflows".into()
    }
}

#[tokio::test]
async fn test_監視失敗_別購読で検出してもworkspacesの要素へ届け成功で解く() {
    use crate::usecase::fetched::Fetched;
    use crate::usecase::workspace_tree::{
        WorkspaceList, WorkspaceListRepository, WorkspaceListWorktree,
    };
    // Given
    let list = WorkspaceList {
        repositories: vec![
            WorkspaceListRepository {
                path: "/failed".into(),
                name: "repository".into(),
                worktrees: Fetched::ready(vec![WorkspaceListWorktree {
                    worktree: crate::domain::git::Worktree::being_deleted(
                        "/failed/linked",
                        "branch".into(),
                    ),
                    deleting: false,
                    dirty_count: Fetched::ready(42),
                    state_pull_request: None,
                    tree: Fetched::default(),
                    pull_request_error: None,
                }]),
            },
            WorkspaceListRepository {
                path: "/healthy".into(),
                name: "repository".into(),
                worktrees: Fetched::ready(vec![]),
            },
        ],
    };
    let output = Arc::new(RecordingOutput::default());
    let subscriptions = StateSubscriptionUsecase::new_with_output(
        output.clone(),
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(
        Arc::new(WatchFailureReads(list.clone())),
        None,
        vec![],
        String::new(),
    );
    let branch = SubscriptionTarget::ReleashBase("/failed/linked".into());
    subscriptions.open_client("client".into()).unwrap();
    for target in [
        &SubscriptionTarget::Workspaces,
        &branch,
        &SubscriptionTarget::Workflows(None),
    ] {
        subscriptions.start("client", target).unwrap();
    }
    // When
    subscriptions
        .apply_watch_failures(
            &branch,
            vec![
                (
                    WatchRequirement::Git("/failed".into()),
                    StateReadError::from_error(crate::usecase::watcher::UsecaseError::File(
                        "root failed".into(),
                    )),
                ),
                (
                    WatchRequirement::Git("/failed/linked".into()),
                    StateReadError::from_error(crate::usecase::watcher::UsecaseError::File(
                        "linked failed".into(),
                    )),
                ),
            ],
        )
        .await;
    subscriptions
        .publish_read(
            &branch,
            Ok(StateValue::ReleashBase(Some("main".into()))),
            false,
        )
        .unwrap();
    // Then
    assert!(output
        .failures
        .lock()
        .iter()
        .any(|(target, _)| target == &branch));
    let values = output.update_values.lock();
    let StateValue::Workspaces(failed) = &values[0] else {
        panic!("workspace list must remain a value")
    };
    assert_eq!(failed.repositories[1], list.repositories[1]);
    assert!(failed.repositories[0].worktrees.error.is_some());
    let linked = &failed.repositories[0].worktrees.value.as_ref().unwrap()[0];
    assert_eq!(linked.dirty_count.value, Some(42));
    assert!(linked.dirty_count.error.is_some());
    assert!(linked.tree.error.is_some());
    drop(values);
    assert!(output
        .failures
        .lock()
        .iter()
        .all(|(target, _)| *target != SubscriptionTarget::Workspaces));
    // When
    subscriptions.apply_watch_failures(&branch, vec![]).await;
    // Then
    assert_eq!(
        output.update_values.lock().last(),
        Some(&StateValue::Workspaces(list.clone()))
    );
    // When
    let files =
        WatchRequirement::Files("/workflows".into(), StateChangeSource::WorkflowDefinitions);
    subscriptions
        .apply_watch_failures(
            &branch,
            vec![(
                files,
                StateReadError::from_error(crate::usecase::watcher::UsecaseError::File(
                    "definitions failed".into(),
                )),
            )],
        )
        .await;
    // Then
    assert_eq!(
        output.failures.lock().last().unwrap().0,
        SubscriptionTarget::Workflows(None)
    );
    // When
    subscriptions.apply_watch_failures(&branch, vec![]).await;
    // Then
    assert_eq!(
        output.update_values.lock().last(),
        Some(&StateValue::Workflows(vec![]))
    );
}

#[tokio::test]
async fn test_監視対象読み取り失敗_reconcileから該当repositoryだけに載せる() {
    use crate::usecase::fetched::Fetched;
    use crate::usecase::workspace_tree::{WorkspaceList, WorkspaceListRepository};
    struct Reads(WorkspaceList);
    #[async_trait::async_trait]
    impl StateSubscriptionRead for Reads {
        async fn read(&self, _: &SubscriptionTarget) -> Result<StateValue, StateReadError> {
            Ok(StateValue::Workspaces(self.0.clone()))
        }
        fn repositories(&self) -> Vec<String> {
            vec!["/failed".into(), "/healthy".into()]
        }
        fn watch_paths(
            &self,
        ) -> (
            Vec<String>,
            Vec<(String, crate::domain::failure::WorkFailure)>,
        ) {
            (
                vec![],
                vec![(
                    "/failed".into(),
                    crate::domain::failure::WorkFailure::from_error(
                        &crate::usecase::watcher::UsecaseError::File("root read failed".into()),
                    ),
                )],
            )
        }
    }
    struct Files;
    impl crate::domain::git::file_watcher::FileWatchGateway for Files {
        fn start_tree(
            &self,
            _: &str,
            _: crate::domain::git::file_watcher::WatchChangeHandler,
        ) -> Result<u64, String> {
            unreachable!()
        }
        fn stop(&self, _: u64) -> Result<(), String> {
            unreachable!()
        }
    }
    let list = WorkspaceList {
        repositories: vec![
            WorkspaceListRepository {
                path: "/failed".into(),
                name: "repository".into(),
                worktrees: Fetched::ready(vec![]),
            },
            WorkspaceListRepository {
                path: "/healthy".into(),
                name: "repository".into(),
                worktrees: Fetched::ready(vec![]),
            },
        ],
    };
    let output = Arc::new(RecordingOutput::default());
    let subscriptions = StateSubscriptionUsecase::new_with_output(
        output.clone(),
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(
        Arc::new(Reads(list.clone())),
        Some(Arc::new(crate::usecase::watcher::WatcherUsecase::new(
            None,
            Arc::new(Files),
        ))),
        vec![],
        String::new(),
    );
    subscriptions.open_client("client".into()).unwrap();
    subscriptions
        .start("client", &SubscriptionTarget::Workspaces)
        .unwrap();
    let mut changes = subscriptions.changes.subscribe();
    // When
    subscriptions
        .refresh_for_test(
            &SubscriptionTarget::Workspaces,
            ReadSignal::Lagged,
            &mut changes,
        )
        .await;
    // Then
    let updates = output.update_values.lock();
    let StateValue::Workspaces(failed) = &updates[0] else {
        panic!("workspace value required")
    };
    assert_eq!(failed.repositories[1], list.repositories[1]);
    assert_eq!(
        failed.repositories[0].worktrees.value,
        list.repositories[0].worktrees.value
    );
    assert!(failed.repositories[0]
        .worktrees
        .error
        .as_ref()
        .unwrap()
        .message
        .contains("root read failed"));
}

#[tokio::test]
async fn test_ファイル監視_読取中の失敗は張り直し成功まで解除しない() {
    use crate::domain::git::file_watcher::{FileWatchGateway, WatchChangeHandler};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    #[derive(Default)]
    struct Files {
        callbacks: Mutex<Vec<WatchChangeHandler>>,
        attempts: AtomicUsize,
        fail_start: AtomicBool,
    }
    impl FileWatchGateway for Files {
        fn start_tree(&self, _: &str, callback: WatchChangeHandler) -> Result<u64, String> {
            let id = self.attempts.fetch_add(1, Ordering::SeqCst) + 1;
            if self.fail_start.load(Ordering::SeqCst) {
                return Err("restart failed".into());
            }
            self.callbacks.lock().push(callback);
            Ok(id as u64)
        }
        fn stop(&self, _: u64) -> Result<(), String> {
            Ok(())
        }
    }
    struct Reads {
        block: AtomicBool,
        started: tokio::sync::Notify,
        release: tokio::sync::Notify,
    }
    #[async_trait::async_trait]
    impl StateSubscriptionRead for Reads {
        async fn read(&self, target: &SubscriptionTarget) -> Result<StateValue, StateReadError> {
            match target {
                SubscriptionTarget::Workflows(None) => {
                    if self.block.swap(false, Ordering::SeqCst) {
                        self.started.notify_one();
                        self.release.notified().await;
                    }
                    Ok(StateValue::Workflows(vec![]))
                }
                SubscriptionTarget::Workflow(None, _) => {
                    Ok(StateValue::TerminalStartupCommand("source".into()))
                }
                _ => panic!("unexpected target"),
            }
        }
        fn repositories(&self) -> Vec<String> {
            vec![]
        }
        fn workflows_dir(&self) -> String {
            "/workflows".into()
        }
    }
    // Given
    let files = Arc::new(Files::default());
    let reads = Arc::new(Reads {
        block: AtomicBool::new(true),
        started: Default::default(),
        release: Default::default(),
    });
    let output = Arc::new(RecordingOutput::default());
    let subscriptions = StateSubscriptionUsecase::new_with_output(
        output.clone(),
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(
        reads.clone(),
        Some(Arc::new(crate::usecase::watcher::WatcherUsecase::new(
            None,
            files.clone(),
        ))),
        vec![],
        String::new(),
    );
    subscriptions.open_client("client".into()).unwrap();
    let target = SubscriptionTarget::Workflows(None);
    let source = SubscriptionTarget::Workflow(None, "workflow".into());
    subscriptions.start("client", &target).unwrap();
    subscriptions.start("client", &source).unwrap();
    assert!(subscriptions.reconcile_watches().is_empty());
    let refreshing = subscriptions.clone();
    let pending = tokio::spawn(async move {
        let mut changes = refreshing.changes.subscribe();
        refreshing
            .refresh_for_test(
                &SubscriptionTarget::Workflows(None),
                ReadSignal::Lagged,
                &mut changes,
            )
            .await;
    });
    // When
    tokio::time::timeout(std::time::Duration::from_secs(1), reads.started.notified())
        .await
        .unwrap();
    files.callbacks.lock()[0].clone()(Err("runtime watch failed".into()));
    reads.release.notify_one();
    tokio::time::timeout(std::time::Duration::from_secs(1), pending)
        .await
        .unwrap()
        .unwrap();
    // Then
    assert_eq!(files.attempts.load(Ordering::SeqCst), 1);
    assert!(subscriptions.watches.lock().is_empty());
    assert_eq!(subscriptions.watch_failures.lock().len(), 1);
    assert!(output.update_values.lock().is_empty());
    for affected in [&target, &source] {
        assert!(output.failures.lock().iter().any(|(reported, message)| {
            reported == affected && message.contains("runtime watch failed")
        }));
    }
    // When
    files.fail_start.store(true, Ordering::SeqCst);
    let mut changes = subscriptions.changes.subscribe();
    subscriptions
        .refresh_for_test(&target, ReadSignal::Periodic, &mut changes)
        .await;
    // Then
    assert_eq!(files.attempts.load(Ordering::SeqCst), 2);
    assert!(subscriptions.watches.lock().is_empty());
    assert_eq!(subscriptions.watch_failures.lock().len(), 1);
    assert!(output.update_values.lock().is_empty());
    for affected in [&target, &source] {
        assert!(output.failures.lock().iter().any(|(reported, message)| {
            reported == affected && message.contains("restart failed")
        }));
    }
    // When
    files.fail_start.store(false, Ordering::SeqCst);
    subscriptions
        .refresh_for_test(&target, ReadSignal::Periodic, &mut changes)
        .await;
    // Then
    assert_eq!(files.attempts.load(Ordering::SeqCst), 3);
    assert_eq!(subscriptions.watches.lock().len(), 1);
    assert!(subscriptions.watch_failures.lock().is_empty());
    assert_eq!(*output.updates.lock(), vec![source.clone(), target.clone()]);
    assert_eq!(
        *output.update_values.lock(),
        vec![
            StateValue::TerminalStartupCommand("source".into()),
            StateValue::Workflows(vec![]),
        ]
    );
    // When
    files.callbacks.lock().last().unwrap().clone()(Err("runtime failed again".into()));
    subscriptions.stop("client", &source).unwrap();
    subscriptions.stop("client", &target).unwrap();
    subscriptions.apply_watch_failures(&target, vec![]).await;
    // Then
    assert!(subscriptions.watch_failures.lock().is_empty());
}

#[tokio::test]
async fn test_ファイル監視_稼働中の失敗を配信し張り直しで値へ戻す() {
    use crate::domain::git::file_watcher::{FileWatchGateway, WatchChangeHandler};
    #[derive(Default)]
    struct Files {
        callbacks: Mutex<Vec<WatchChangeHandler>>,
        stopped: Mutex<Vec<u64>>,
        fail_stop: std::sync::atomic::AtomicBool,
    }
    impl FileWatchGateway for Files {
        fn start_tree(&self, _: &str, callback: WatchChangeHandler) -> Result<u64, String> {
            let mut callbacks = self.callbacks.lock();
            callbacks.push(callback);
            Ok(callbacks.len() as u64)
        }
        fn stop(&self, id: u64) -> Result<(), String> {
            self.stopped.lock().push(id);
            if self
                .fail_stop
                .swap(false, std::sync::atomic::Ordering::SeqCst)
            {
                Err("stop failed".into())
            } else {
                Ok(())
            }
        }
    }
    for fail_stop in [false, true] {
        let files = Arc::new(Files::default());
        files
            .fail_stop
            .store(fail_stop, std::sync::atomic::Ordering::SeqCst);
        let output = Arc::new(RecordingOutput::default());
        let subscriptions = StateSubscriptionUsecase::new_with_output(
            output.clone(),
            crate::test_support::state_subscription::pending_read_driver(),
        )
        .with_reads(
            Arc::new(WatchFailureReads(
                crate::usecase::workspace_tree::WorkspaceList {
                    repositories: vec![],
                },
            )),
            Some(Arc::new(crate::usecase::watcher::WatcherUsecase::new(
                None,
                files.clone(),
            ))),
            vec![],
            String::new(),
        );
        subscriptions.open_client("client".into()).unwrap();
        let target = SubscriptionTarget::Workflows(None);
        subscriptions.start("client", &target).unwrap();
        assert!(subscriptions.reconcile_watches().is_empty());
        let callback = files.callbacks.lock()[0].clone();
        callback(Err("runtime watch failed".into()));
        assert_eq!(
            output.failures.lock().last().unwrap(),
            &(
                target.clone(),
                crate::domain::failure::WorkFailure::from_error(
                    &crate::usecase::watcher::UsecaseError::File("runtime watch failed".into())
                )
                .message
            )
        );
        assert!(subscriptions.watches.lock().is_empty());
        assert_eq!(*files.stopped.lock(), vec![1]);
        assert_eq!(subscriptions.watch_failures.lock().len(), 1);
        let first_message = output.failures.lock().last().unwrap().1.clone();
        subscriptions
            .publish_read(&target, Ok(StateValue::Workflows(vec![])), false)
            .unwrap();
        assert_eq!(output.failures.lock().last().unwrap().1, first_message);
        let mut changes = subscriptions.changes.subscribe();
        subscriptions
            .refresh_for_test(&target, ReadSignal::Periodic, &mut changes)
            .await;
        assert_eq!(files.callbacks.lock().len(), 2);
        assert!(subscriptions.watch_failures.lock().is_empty());
        assert_eq!(
            output.update_values.lock().last(),
            Some(&StateValue::Workflows(vec![]))
        );
        let failure_count = output.failures.lock().len();
        callback(Err("late old failure".into()));
        assert_eq!(subscriptions.watches.lock().len(), 1);
        assert!(subscriptions.watch_failures.lock().is_empty());
        assert_eq!(output.failures.lock().len(), failure_count);
        assert!(subscriptions.pending_watch_stops.lock().is_empty());
        assert_eq!(
            *files.stopped.lock(),
            if fail_stop { vec![1, 1] } else { vec![1] }
        );
    }
}

#[test]
fn test_ファイル監視_失敗と張り直しの配信順序を排他で保つ() {
    use crate::domain::git::file_watcher::{FileWatchGateway, WatchChangeHandler};
    use std::sync::mpsc;
    use std::time::Duration;

    #[derive(Default)]
    struct Files(Mutex<Vec<WatchChangeHandler>>);
    impl FileWatchGateway for Files {
        fn start_tree(&self, _: &str, callback: WatchChangeHandler) -> Result<u64, String> {
            let mut callbacks = self.0.lock();
            callbacks.push(callback);
            Ok(callbacks.len() as u64)
        }
        fn stop(&self, _: u64) -> Result<(), String> {
            Ok(())
        }
    }
    struct Output {
        publications: Mutex<Vec<bool>>,
        gate: Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
    }
    impl Output {
        fn record(&self, failed: bool) -> Result<(), SubscriptionError> {
            let gate = self.gate.lock().take();
            if let Some((started, release)) = gate {
                started.send(()).unwrap();
                release.recv_timeout(Duration::from_secs(5)).unwrap();
            }
            self.publications.lock().push(failed);
            Ok(())
        }
    }
    impl StateSubscriptionOutput for Output {
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn publish_failure(
            &self,
            _: &SubscriptionTarget,
            _: StateReadError,
        ) -> Result<(), SubscriptionError> {
            self.record(true)
        }
        fn publish_initial(
            &self,
            _: &SubscriptionTarget,
            _: StateValue,
        ) -> Result<(), SubscriptionError> {
            self.record(false)
        }
        fn publish(
            &self,
            _: &SubscriptionTarget,
            _: StateValue,
            _: Option<StateValue>,
        ) -> Result<(), SubscriptionError> {
            self.record(false)
        }
    }

    for failure_first in [true, false] {
        // Given
        let (started, started_rx) = mpsc::channel();
        let (release, release_rx) = mpsc::channel();
        let output = Arc::new(Output {
            publications: Default::default(),
            gate: Mutex::new(Some((started, release_rx))),
        });
        let files = Arc::new(Files::default());
        let subscriptions = StateSubscriptionUsecase::new_with_output(
            output.clone(),
            crate::test_support::state_subscription::pending_read_driver(),
        )
        .with_reads(
            Arc::new(WatchFailureReads(
                crate::usecase::workspace_tree::WorkspaceList {
                    repositories: vec![],
                },
            )),
            Some(Arc::new(crate::usecase::watcher::WatcherUsecase::new(
                None,
                files.clone(),
            ))),
            vec![],
            String::new(),
        );
        let target = SubscriptionTarget::Workflows(None);
        subscriptions.open_client("client".into()).unwrap();
        subscriptions.start("client", &target).unwrap();
        assert!(subscriptions.reconcile_watches().is_empty());
        let callback = files.0.lock()[0].clone();

        // When
        let first_subscriptions = subscriptions.clone();
        let first_callback = callback.clone();
        let first = std::thread::spawn(move || {
            if failure_first {
                first_callback(Err("runtime watch failed".into()));
            } else {
                first_subscriptions
                    .publish_read(
                        &SubscriptionTarget::Workflows(None),
                        Ok(StateValue::Workflows(vec![])),
                        false,
                    )
                    .unwrap();
            }
        });
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let excluded = subscriptions.watch_failures.try_lock().is_none();
        let (attempted, attempted_rx) = mpsc::channel();
        let second_subscriptions = subscriptions.clone();
        let second = std::thread::spawn(move || {
            attempted.send(()).unwrap();
            if failure_first {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap()
                    .block_on(async {
                        let mut changes = second_subscriptions.changes.subscribe();
                        second_subscriptions
                            .refresh_for_test(
                                &SubscriptionTarget::Workflows(None),
                                ReadSignal::Periodic,
                                &mut changes,
                            )
                            .await;
                    });
            } else {
                callback(Err("runtime watch failed".into()));
            }
        });
        attempted_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        release.send(()).unwrap();
        first.join().unwrap();
        second.join().unwrap();

        // Then
        assert!(excluded, "失敗の参照から配信の完了まで排他を保つ");
        assert_eq!(
            *output.publications.lock(),
            vec![failure_first, !failure_first]
        );
        assert_eq!(
            subscriptions.watch_failures.lock().is_empty(),
            failure_first
        );
        assert_eq!(
            subscriptions.watches.lock().len(),
            usize::from(failure_first)
        );
    }
}

#[tokio::test]
async fn test_実行概要購読_失敗中だけ定期再取得し配信成功と購読終了で解除する() {
    // Given
    struct Reads(std::sync::atomic::AtomicBool);
    #[async_trait::async_trait]
    impl StateSubscriptionRead for Reads {
        async fn read(&self, _: &SubscriptionTarget) -> Result<StateValue, StateReadError> {
            if self.0.load(std::sync::atomic::Ordering::SeqCst) {
                Err(StateReadError::from_error(SubscriptionError::UnknownTarget))
            } else {
                Ok(StateValue::ExecutionOverview((vec![], vec![])))
            }
        }
        fn repositories(&self) -> Vec<String> {
            vec![]
        }
    }
    let output = Arc::new(RecordingOutput::default());
    let reads = Arc::new(Reads(true.into()));
    let (driver, mut workers) = tokio::sync::mpsc::unbounded_channel();
    let usecase = StateSubscriptionUsecase::new_with_output(output.clone(), driver).with_reads(
        reads.clone(),
        None,
        vec![],
        String::new(),
    );
    let target = SubscriptionTarget::ExecutionOverview;
    usecase.open_client("client".into()).unwrap();
    usecase
        .start_subscription("client", &target, &FakeDelivery)
        .await
        .unwrap();
    let worker = workers.recv().await.unwrap();
    let mut changes = usecase.changes.subscribe();
    assert_eq!(output.failures.lock().len(), 1);
    // When / Then
    usecase
        .refresh_read(
            &target,
            &worker.publishing,
            ReadSignal::Periodic,
            &mut changes,
        )
        .await;
    assert_eq!(output.failures.lock().len(), 2);
    reads.0.store(false, std::sync::atomic::Ordering::SeqCst);
    output
        .fail_initial
        .store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(usecase
        .publish_read(
            &target,
            Ok(StateValue::ExecutionOverview((vec![], vec![]))),
            true
        )
        .is_err());
    usecase
        .refresh_read(
            &target,
            &worker.publishing,
            ReadSignal::Periodic,
            &mut changes,
        )
        .await;
    assert_eq!(
        *output.update_values.lock(),
        vec![StateValue::ExecutionOverview((vec![], vec![]))]
    );
    usecase
        .refresh_read(
            &target,
            &worker.publishing,
            ReadSignal::Periodic,
            &mut changes,
        )
        .await;
    assert_eq!(output.update_values.lock().len(), 1);
    reads.0.store(true, std::sync::atomic::Ordering::SeqCst);
    usecase
        .refresh_read(
            &target,
            &worker.publishing,
            ReadSignal::Lagged,
            &mut changes,
        )
        .await;
    usecase
        .refresh_read(
            &target,
            &worker.publishing,
            ReadSignal::Periodic,
            &mut changes,
        )
        .await;
    assert_eq!(output.failures.lock().len(), 4);
    usecase
        .stop_subscription("client", &target, &FakeDelivery)
        .await
        .unwrap();
    assert!(!*usecase.execution_overview_read_failed.lock());
    usecase
        .refresh_read(
            &target,
            &worker.publishing,
            ReadSignal::Periodic,
            &mut changes,
        )
        .await;
    assert_eq!(output.failures.lock().len(), 4);
}

#[tokio::test]
async fn test_実行概要購読_部分失敗も定期再取得し全件回復後に停止する() {
    // Given
    struct Reads(std::sync::atomic::AtomicUsize);
    #[async_trait::async_trait]
    impl StateSubscriptionRead for Reads {
        async fn read(&self, _: &SubscriptionTarget) -> Result<StateValue, StateReadError> {
            let failures = if self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                vec![(
                    "broken".into(),
                    crate::domain::workflow::WorkflowError::technical("read failed"),
                )]
            } else {
                vec![]
            };
            Ok(StateValue::ExecutionOverview((vec![], failures)))
        }
        fn repositories(&self) -> Vec<String> {
            vec![]
        }
    }
    let output = Arc::new(RecordingOutput::default());
    let reads = Arc::new(Reads(0.into()));
    let (driver, mut workers) = tokio::sync::mpsc::unbounded_channel();
    let usecase = StateSubscriptionUsecase::new_with_output(output.clone(), driver).with_reads(
        reads.clone(),
        None,
        vec![],
        String::new(),
    );
    let target = SubscriptionTarget::ExecutionOverview;
    usecase.open_client("client".into()).unwrap();
    usecase
        .start_subscription("client", &target, &FakeDelivery)
        .await
        .unwrap();
    let worker = workers.recv().await.unwrap();
    let mut changes = usecase.changes.subscribe();
    // When / Then
    assert!(
        matches!(&output.initial_values.lock()[0], StateValue::ExecutionOverview((_, failures)) if failures.len() == 1)
    );
    for _ in 0..2 {
        usecase
            .refresh_read(
                &target,
                &worker.publishing,
                ReadSignal::Periodic,
                &mut changes,
            )
            .await;
    }
    assert_eq!(reads.0.load(std::sync::atomic::Ordering::SeqCst), 2);
    assert_eq!(
        *output.update_values.lock(),
        vec![StateValue::ExecutionOverview((vec![], vec![]))]
    );
    usecase.close_client("client");
}

#[tokio::test]
async fn test_notion購読_初回取得中にclientが閉じたら開始の対象だけ解放する() {
    // Given
    let reads = Arc::new(RetainingReads::default());
    reads.pause.store(true, std::sync::atomic::Ordering::SeqCst);
    let subscriptions = StateSubscriptionUsecase::new_with_output(
        Arc::new(RecordingOutput::default()),
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(reads.clone(), None, vec![], String::new());
    let target = notion_target();
    let other =
        SubscriptionTarget::NotionTasks(crate::usecase::notion::usecase::NotionTaskListRequest {
            cursor: None,
            path: "/other".into(),
            count: 20,
            title: None,
            labels: Default::default(),
        });
    reads.retained.lock().insert(other.clone());
    subscriptions.open_client("client".into()).unwrap();
    let starting = subscriptions.clone();
    let start_target = target.clone();
    // When
    let task = tokio::spawn(async move {
        starting
            .start_subscription("client", &start_target, &FakeDelivery)
            .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(2), reads.entered.notified())
        .await
        .unwrap();
    subscriptions.close_client("client");
    reads.resume.notify_one();
    let result = task.await.unwrap();
    // Then
    assert!(
        matches!(result, Err(StateReadError { source: StateReadFailure::Subscription(error), .. }) if *error == SubscriptionError::StreamEnded)
    );
    assert!(!reads.retained.lock().contains(&target));
    assert!(reads.retained.lock().contains(&other));
    assert_eq!(*reads.releases.lock(), vec![target]);
    assert_eq!(subscriptions.test_worker_count(), 0);
}

use crate::domain::agent_session::aggregates::{AgentSessionAccess, AgentSessionAvailability};
use crate::usecase::agent_session::AgentSessionOpeningUsecase;

struct SessionReads {
    openings: Arc<AgentSessionOpeningUsecase>,
    gate: Option<GatedReads>,
}

#[async_trait::async_trait]
impl StateSubscriptionRead for SessionReads {
    async fn read(&self, target: &SubscriptionTarget) -> Result<StateValue, StateReadError> {
        let SubscriptionTarget::SessionTab(id) = target else {
            panic!("expected session tab")
        };
        let mut availability = AgentSessionAvailability::Paused;
        if let Some(gate) = &self.gate {
            availability = match gate.reads() {
                0 => AgentSessionAvailability::Paused,
                1 => AgentSessionAvailability::Open,
                _ => AgentSessionAvailability::Archived,
            };
            gate.read(target).await?;
        }
        let item = crate::usecase::agent_session::test_helpers::session_item(id);
        Ok(StateValue::SessionTab {
            session: Some(SessionTabSession::observed(
                item,
                availability,
                &self.openings,
            )),
            node: None,
        })
    }
    fn repositories(&self) -> Vec<String> {
        vec![]
    }
}

fn session_subscriptions(
    output: Arc<RecordingOutput>,
    gate: Option<GatedReads>,
) -> (StateSubscriptionUsecase, Arc<SessionReads>) {
    let subscriptions = StateSubscriptionUsecase::new_with_output(
        output,
        crate::test_support::state_subscription::pending_read_driver(),
    );
    let openings = Arc::new(crate::usecase::agent_session::test_helpers::failed_opening(
        subscriptions.clone(),
    ));
    let reads = Arc::new(SessionReads {
        openings: openings.clone(),
        gate,
    });
    (
        subscriptions.with_session_openings(openings).with_reads(
            reads.clone(),
            None,
            vec![],
            String::new(),
        ),
        reads,
    )
}

#[tokio::test]
async fn test_session購読_登録失敗で取り消し登録できたら試みを走らせる() {
    // Given
    let output = Arc::new(RecordingOutput::default());
    let (subscriptions, reads) = session_subscriptions(output.clone(), None);
    let openings = &reads.openings;
    let target = SubscriptionTarget::SessionTab("agent".into());
    subscriptions.open_client("a".into()).unwrap();
    output
        .fail_initial
        .store(true, std::sync::atomic::Ordering::SeqCst);
    // When
    let failed = subscriptions
        .start_subscription("a", &target, &FakeDelivery)
        .await;
    // Then
    assert!(failed.is_err());
    assert_eq!(
        openings.access("agent", AgentSessionAvailability::Paused),
        AgentSessionAccess::Unopened
    );
    // Given
    output
        .fail_initial
        .store(false, std::sync::atomic::Ordering::SeqCst);
    let mut changes = subscriptions.changes();
    // When
    subscriptions
        .start_subscription("a", &target, &FakeDelivery)
        .await
        .unwrap();
    let change = tokio::time::timeout(std::time::Duration::from_secs(2), changes.recv())
        .await
        .unwrap()
        .unwrap();
    // Then
    assert!(matches!(change, StateChangeSource::SessionOpening(id) if id == "agent"));
    assert!(matches!(
        openings.access("agent", AgentSessionAvailability::Paused),
        AgentSessionAccess::Failed(_)
    ));
}

#[tokio::test]
async fn test_session購読_合流時に読み直し同じworkerが残るときだけ配信する() {
    for replace in [false, true] {
        // Given
        let output = Arc::new(RecordingOutput::default());
        let (subscriptions, reader) =
            session_subscriptions(output.clone(), Some(GatedReads::default()));
        let reads = reader.gate.as_ref().unwrap();
        let target = SubscriptionTarget::SessionTab("agent".into());
        for client in ["a", "b", "c"] {
            subscriptions.open_client(client.into()).unwrap();
        }
        subscriptions
            .start_subscription("a", &target, &FakeDelivery)
            .await
            .unwrap();
        assert!(matches!(
            output.initial_values.lock().as_slice(),
            [StateValue::SessionTab { session: Some(session), .. }] if session.access() == &AgentSessionAccess::Opening
        ));
        // When
        let join = subscriptions.start_subscription("b", &target, &FakeDelivery);
        tokio::pin!(join);
        tokio::select! {
            result = &mut join => panic!("early join: {result:?}"),
            _ = reads.blocked.notified() => {}
        }
        if replace {
            for client in ["a", "b"] {
                subscriptions
                    .stop_subscription(client, &target, &FakeDelivery)
                    .await
                    .unwrap();
            }
            subscriptions
                .start_subscription("c", &target, &FakeDelivery)
                .await
                .unwrap();
        }
        reads.release.notify_one();
        join.await.unwrap();
        // Then
        assert_eq!(reads.reads(), if replace { 3 } else { 2 });
        if replace {
            assert!(output.update_values.lock().is_empty());
        } else {
            assert!(matches!(
                output.update_values.lock().as_slice(),
                [StateValue::SessionTab { session: Some(session), .. }] if session.access() == &AgentSessionAccess::Ready
            ));
        }
    }
}

#[tokio::test]
async fn test_session購読_読み直しの後に合流を配信し交代したworkerの値は捨てる() {
    for replace in [false, true] {
        // Given
        let output = Arc::new(RecordingOutput::default());
        let (mut subscriptions, reader) =
            session_subscriptions(output.clone(), Some(GatedReads::default()));
        let (driver, mut workers) = tokio::sync::mpsc::unbounded_channel();
        subscriptions.driver = driver;
        let gate = reader.gate.as_ref().unwrap();
        let target = SubscriptionTarget::SessionTab("agent".into());
        for client in ["a", "b"] {
            subscriptions.open_client(client.into()).unwrap();
        }
        subscriptions
            .start_subscription("a", &target, &FakeDelivery)
            .await
            .unwrap();
        let mut worker = workers.try_recv().unwrap();
        // When
        let refresh = worker.usecase.refresh_read(
            &worker.target,
            &worker.publishing,
            ReadSignal::Lagged,
            &mut worker.changes,
        );
        tokio::pin!(refresh);
        tokio::select! {
            _ = &mut refresh => panic!("refresh finished before read"),
            _ = gate.blocked.notified() => {}
        }
        if replace {
            subscriptions
                .stop_subscription("a", &target, &FakeDelivery)
                .await
                .unwrap();
        }
        let join = subscriptions.start_subscription("b", &target, &FakeDelivery);
        tokio::pin!(join);
        let joined = futures_util::poll!(&mut join);
        let pending = joined.is_pending();
        gate.release.notify_one();
        refresh.await;
        match joined {
            std::task::Poll::Ready(result) => result.unwrap(),
            std::task::Poll::Pending => join.await.unwrap(),
        }
        // Then
        assert_eq!(pending, !replace);
        assert_eq!(gate.reads(), 3);
        let updates = output.update_values.lock();
        if replace {
            assert!(updates.is_empty());
        } else {
            assert!(matches!(updates.as_slice(), [
                StateValue::SessionTab { session: Some(first), .. },
                StateValue::SessionTab { session: Some(last), .. }
            ] if first.access() == &AgentSessionAccess::Ready && last.access() == &AgentSessionAccess::Archived));
        }
    }
}

#[tokio::test]
async fn test_session購読_合流の配信開始に失敗したら合流分だけを一度取り消す() {
    #[derive(Default)]
    struct Rejected(Mutex<Vec<&'static str>>);
    impl StateSubscriptionDelivery for Rejected {
        fn start(&self) -> Result<Option<usize>, StateReadError> {
            self.0.lock().push("start");
            Err(StateReadError::from_error(SubscriptionError::UnknownTarget))
        }
        fn claim(&self) -> bool {
            let mut calls = self.0.lock();
            let available = !calls.contains(&"claim");
            calls.push("claim");
            available
        }
        fn finish(
            &self,
            _: &std::collections::HashSet<SubscriptionTarget>,
        ) -> Result<(), SubscriptionError> {
            self.0.lock().push("finish");
            Ok(())
        }
    }
    for stop_first in [false, true] {
        // Given
        let (mut subscriptions, reader) =
            session_subscriptions(Arc::default(), Some(GatedReads::default()));
        let (driver, _workers) = tokio::sync::mpsc::unbounded_channel();
        subscriptions.driver = driver;
        let gate = reader.gate.as_ref().unwrap();
        let target = SubscriptionTarget::SessionTab("agent".into());
        subscriptions.open_client("a".into()).unwrap();
        subscriptions
            .start_subscription("a", &target, &FakeDelivery)
            .await
            .unwrap();
        let delivery = Rejected::default();
        // When
        let join = subscriptions.start_subscription("a", &target, &delivery);
        tokio::pin!(join);
        tokio::select! {
            result = &mut join => panic!("early join: {result:?}"),
            _ = gate.blocked.notified() => {}
        }
        if stop_first {
            subscriptions
                .stop_subscription("a", &target, &delivery)
                .await
                .unwrap();
        }
        let before_failure = subscriptions.clients.lock()["a"][&target];
        gate.release.notify_one();
        let result = join.await;
        // Then
        assert!(result.is_err());
        if stop_first {
            assert_eq!(before_failure, 1);
            assert_eq!(*delivery.0.lock(), ["claim", "finish", "start", "claim"]);
        } else {
            assert_eq!(before_failure, 2);
            assert_eq!(*delivery.0.lock(), ["start", "claim", "finish"]);
        }
        assert_eq!(subscriptions.clients.lock()["a"][&target], 1);
        assert!(subscriptions.workers.lock().contains_key(&target));
        // When
        subscriptions
            .stop_subscription("a", &target, &FakeDelivery)
            .await
            .unwrap();
        // Then
        assert!(!subscriptions.workers.lock().contains_key(&target));
    }
}

#[tokio::test]
async fn test_session購読_停止したworkerは登録の空白中も交代後も読み直さない() {
    // Given
    let output = Arc::new(RecordingOutput::default());
    let (mut subscriptions, reader) =
        session_subscriptions(output.clone(), Some(GatedReads::default()));
    let gate = reader.gate.as_ref().unwrap();
    let (driver, mut workers) = tokio::sync::mpsc::unbounded_channel();
    subscriptions.driver = driver;
    let target = SubscriptionTarget::SessionTab("agent".into());
    subscriptions.open_client("a".into()).unwrap();
    subscriptions
        .start_subscription("a", &target, &FakeDelivery)
        .await
        .unwrap();
    let mut old = workers.try_recv().unwrap();
    subscriptions
        .stop_subscription("a", &target, &FakeDelivery)
        .await
        .unwrap();
    gate.release.notify_one();
    // When
    subscriptions.start("a", &target).unwrap();
    subscriptions
        .refresh_read(
            &target,
            &old.publishing,
            ReadSignal::Lagged,
            &mut old.changes,
        )
        .await;
    subscriptions.stop("a", &target).unwrap();
    subscriptions
        .start_subscription("a", &target, &FakeDelivery)
        .await
        .unwrap();
    let current = workers.try_recv().unwrap();
    let held = current.publishing.lock().await;
    let stale = subscriptions.refresh_read(
        &target,
        &old.publishing,
        ReadSignal::Lagged,
        &mut old.changes,
    );
    let completed = futures_util::poll!(Box::pin(stale)).is_ready();
    drop(held);
    // Then
    assert!(completed);
    assert_eq!(gate.reads(), 2);
    assert!(output.update_values.lock().is_empty());
}

#[tokio::test]
async fn test_層の初回読取失敗_登録を確認できなければ購読と監視を開始しない() {
    // Given
    let files = Arc::new(crate::usecase::test_helpers::watcher::SubscriptionFiles::default());
    let usecase = StateSubscriptionUsecase::new_with_output(
        Arc::new(RecordingOutput::default()),
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(
        Arc::new(FailingReads {
            fail_read: true.into(),
            fail_refresh: false.into(),
        }),
        Some(Arc::new(crate::usecase::watcher::WatcherUsecase::new(
            None,
            files.clone(),
        ))),
        vec![],
        String::new(),
    );
    usecase.open_client("client".into()).unwrap();
    for target in [
        SubscriptionTarget::RepositoryLayer("/missing".into()),
        SubscriptionTarget::Diagnostics(Some("/missing".into())),
    ] {
        // When
        let result = usecase
            .start_subscription("client", &target, &FakeDelivery)
            .await;
        // Then
        assert!(result.is_err());
        assert_eq!(files.next.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert!(!usecase.active_targets().contains(&target));
    }
}

#[tokio::test]
async fn test_層の初回読取失敗_登録済みなら同じ層の変更で回復した値を配信する() {
    // Given
    struct Reads(std::sync::atomic::AtomicBool);
    #[async_trait::async_trait]
    impl StateSubscriptionRead for Reads {
        async fn ensure_managed_worktree(&self, path: &str) -> Result<(), StateReadError> {
            assert_eq!(path, "/wt");
            Ok(())
        }
        async fn read(&self, _: &SubscriptionTarget) -> Result<StateValue, StateReadError> {
            if self.0.swap(false, std::sync::atomic::Ordering::SeqCst) {
                return Err(StateReadError::from_error(
                    crate::domain::workflow::WorkflowError::technical("directory unavailable"),
                ));
            }
            Ok(StateValue::WorkflowNames(vec!["flow".into()]))
        }
        fn repositories(&self) -> Vec<String> {
            vec![]
        }
    }
    let output = Arc::new(RecordingOutput::default());
    let usecase = StateSubscriptionUsecase::new_with_output(
        output.clone(),
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(Arc::new(Reads(true.into())), None, vec![], String::new());
    let target = SubscriptionTarget::WorkflowNames("/wt".into());
    usecase.open_client("client".into()).unwrap();
    // When
    usecase
        .start_subscription("client", &target, &FakeDelivery)
        .await
        .unwrap();
    assert_eq!(output.failures.lock().len(), 1);
    output.updated.notified().await;
    usecase.notify(StateChangeSource::RepositoryLayer("/wt".into()));
    tokio::time::timeout(std::time::Duration::from_secs(2), output.updated.notified())
        .await
        .unwrap();
    // Then
    assert!(
        matches!(output.update_values.lock().last(), Some(StateValue::WorkflowNames(names)) if names == &["flow"])
    );
    usecase.close_client("client");
}
