use super::*;
use crate::domain::failure::{StorageFailureSource, TechnicalFailureNature};
use crate::usecase::failure::attempt_expired;
use crate::usecase::workflow::test_helpers::startup::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
#[tokio::test(start_paused = true)]
async fn test_実行木の再開_呼び出しごとに対象の木を再開する() {
    // Given
    let startup = Arc::new(Startup {
        calls: Mutex::new(Vec::new()),
        failure: None,
        conflict: false,
        temporary: false,
    });
    let usecase = WorkflowStartupUsecase::new(startup.clone(), progress(startup.clone()));
    // When
    usecase.recover_tree(FIRST).await.unwrap();
    usecase.recover_tree(FIRST).await.unwrap();
    usecase.recover_tree(FIRST).await.unwrap();
    // Then
    assert_eq!(
        *startup.calls.lock().unwrap(),
        vec![format!("reconcile:{FIRST}"); 3]
    );
}

#[tokio::test(start_paused = true)]
async fn test_起動時前進_両方の木が恒久失敗したら列挙順で最初の失敗を返す() {
    // Given
    #[derive(Default)]
    struct Failures {
        calls: Mutex<Vec<String>>,
        second_failed: tokio::sync::Notify,
    }

    #[async_trait::async_trait]
    impl RecoveryRead for Failures {
        async fn read(&self, tree: &str) -> Result<(), WorkflowError> {
            if tree == FIRST {
                self.second_failed.notified().await;
            }
            self.calls.lock().unwrap().push(tree.to_owned());
            if tree == SECOND {
                self.second_failed.notify_one();
            }
            Err(WorkflowError::technical(tree))
        }
    }

    let startup = Arc::new(Startup {
        calls: Mutex::new(Vec::new()),
        failure: None,
        conflict: false,
        temporary: false,
    });
    let failures = Arc::new(Failures::default());
    let usecase = WorkflowStartupUsecase::new(startup, progress(failures.clone()));
    // When
    let result = usecase
        .recover(&crate::test_support::retry::test_retrying())
        .await;
    // Then
    assert_eq!(result, Err(WorkflowError::technical(FIRST)));
    assert_eq!(*failures.calls.lock().unwrap(), [SECOND, FIRST]);
}

struct Trees {
    list_failures: AtomicUsize,
    block_list: bool,
    block_tree: Option<&'static str>,
    reconciled: std::sync::Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl WorkflowStartupRepository for Trees {
    async fn list_tree_ids(&self) -> Result<Vec<String>, WorkflowError> {
        if self
            .list_failures
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                (left > 0).then(|| left - 1)
            })
            .is_ok()
        {
            return Err(WorkflowError::from(
                crate::domain::local_event::CommitBatchError::QueueBusy,
            ));
        }
        if self.block_list {
            std::future::pending::<()>().await;
        }
        Ok([FIRST, SECOND].map(String::from).into())
    }
}

#[async_trait::async_trait]
impl RecoveryRead for Trees {
    async fn read(&self, tree_id: &str) -> Result<(), WorkflowError> {
        if self.block_tree == Some(tree_id) {
            std::future::pending::<()>().await;
        }
        self.reconciled.lock().unwrap().push(tree_id.into());
        Ok(())
    }
}

fn trees(list_failures: usize, block_list: bool, block_tree: Option<&'static str>) -> Arc<Trees> {
    Arc::new(Trees {
        list_failures: AtomicUsize::new(list_failures),
        block_list,
        block_tree,
        reconciled: Default::default(),
    })
}

#[tokio::test(start_paused = true)]
async fn test_起動時の再開_実行木ごとの試行に期限を掛け他の実行木を止めない() {
    // Given
    let trees = trees(0, false, Some(FIRST));
    let usecase = WorkflowStartupUsecase::new(trees.clone(), progress(trees.clone()));
    let (retrying, store) = crate::test_support::retry::test_retrying_with_store();
    let started = tokio::time::Instant::now();
    // When
    let error = usecase.recover(&retrying).await.unwrap_err();
    // Then
    let WorkflowError::Technical(crate::domain::workflow::WorkflowTechnicalFailure::Store(failure)) =
        error
    else {
        panic!("expected storage failure")
    };
    assert_eq!(failure.nature, TechnicalFailureNature::TimedOut);
    assert_eq!(started.elapsed(), ATTEMPT_LIMIT);
    assert_eq!(*trees.reconciled.lock().unwrap(), [SECOND]);
    let records = store.records(FIRST);
    assert_eq!(records.len(), 1);
    assert!(records[0].requires_attention);
    assert!(store.records(SECOND).is_empty());
}

#[tokio::test(start_paused = true)]
async fn test_起動時の再開_一覧の一時的な失敗をやり直し期限切れを直前の失敗で上書きしない() {
    // Given
    let trees = trees(1, true, None);
    let usecase = WorkflowStartupUsecase::new(trees.clone(), progress(trees.clone()));
    let (retrying, store) = crate::test_support::retry::test_retrying_with_store();
    // When
    let error = usecase.recover(&retrying).await.unwrap_err();
    // Then
    let WorkflowError::Technical(crate::domain::workflow::WorkflowTechnicalFailure::Store(failure)) =
        error
    else {
        panic!("expected storage failure")
    };
    assert_eq!(failure.nature, TechnicalFailureNature::TimedOut);
    assert!(matches!(
        failure.source,
        StorageFailureSource::Technical(error) if error.message == attempt_expired().message
    ));
    assert!(store.records("daemon").is_empty());
    assert!(trees.reconciled.lock().unwrap().is_empty());
}

mod recovery_scenarios {
    use super::*;
    async fn execute(usecase: &WorkflowStartupUsecase) -> Result<(), WorkflowError> {
        usecase
            .recover(&crate::test_support::retry::test_retrying())
            .await
    }
    #[tokio::test(start_paused = true)]
    async fn test_起動時復旧_列挙した実行木をそれぞれ再開する() {
        // Given
        let startup = Arc::new(Startup {
            calls: Mutex::new(Vec::new()),
            failure: None,
            conflict: false,
            temporary: false,
        });
        let usecase = WorkflowStartupUsecase::new(startup.clone(), progress(startup.clone()));

        // When
        execute(&usecase).await.unwrap();

        // Then
        let calls = startup.calls.lock().unwrap();
        assert_eq!(calls.first().unwrap(), "list");
        let mut resumed = calls[1..].to_vec();
        resumed.sort();
        assert_eq!(
            resumed,
            [format!("reconcile:{FIRST}"), format!("reconcile:{SECOND}")]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn test_起動時復旧_前進失敗後も後続を処理し競合なら再試行する() {
        for conflict in [false, true] {
            {
                let failure = "reconcile:00000000-0000-4000-8000-000000000001";
                // Given
                let startup = Arc::new(Startup {
                    calls: Mutex::new(Vec::new()),
                    failure: Some(failure),
                    conflict,
                    temporary: false,
                });
                let usecase =
                    WorkflowStartupUsecase::new(startup.clone(), progress(startup.clone()));

                // When
                let result = execute(&usecase).await;

                // Then
                if conflict {
                    result.unwrap();
                } else {
                    assert!(result.unwrap_err().to_string().contains(failure));
                }
                let calls = startup.calls.lock().unwrap();
                assert!(calls.contains(&"reconcile:00000000-0000-4000-8000-000000000002".into()));
                assert_eq!(
                    calls
                        .iter()
                        .filter(|call| call.as_str()
                            == "reconcile:00000000-0000-4000-8000-000000000001")
                        .count(),
                    if conflict { 2 } else { 1 }
                );
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn test_起動時復旧_列挙失敗は後続操作を呼ばず返す() {
        // Given
        let startup = Arc::new(Startup {
            calls: Mutex::new(Vec::new()),
            failure: Some("list"),
            conflict: false,
            temporary: false,
        });
        let usecase = WorkflowStartupUsecase::new(startup.clone(), progress(startup.clone()));
        // When / Then
        assert!(execute(&usecase)
            .await
            .unwrap_err()
            .to_string()
            .contains("list"));
        assert_eq!(*startup.calls.lock().unwrap(), ["list"]);
    }

    #[tokio::test(start_paused = true)]
    async fn test_起動時前進_競合後に読み直して再試行する() {
        for conflicts in [1, 5] {
            // Given
            let repository = Arc::new(Repository);
            let runtime = Arc::new(ConflictingStartup {
                conflicts,
                calls: Default::default(),
            });
            let usecase =
                WorkflowStartupUsecase::new(repository.clone(), progress(runtime.clone()));
            // When
            execute(&usecase).await.unwrap();
            // Then
            assert_eq!(
                runtime.calls.load(std::sync::atomic::Ordering::SeqCst),
                conflicts + 1
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn test_起動時復旧_前進失敗を要対応として記録する() {
        {
            // Given
            let repository = Arc::new(Repository);
            let runtime = Arc::new(FailedStartup::default());
            let usecase =
                WorkflowStartupUsecase::new(repository.clone(), progress(runtime.clone()));

            // When
            let (retrying, store) = crate::test_support::retry::test_retrying_with_store();
            let error = usecase.recover(&retrying).await.unwrap_err();
            // Then
            assert!(
                matches!(error, WorkflowError::Technical(message) if message.to_string() == "advancement failed")
            );
            assert_eq!(runtime.0.load(std::sync::atomic::Ordering::SeqCst), 1);
            let observations = store.records(FIRST);
            assert_eq!(observations.len(), 1);
            assert!(observations[0].requires_attention);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn test_起動時復旧_一覧の一時的失敗を再試行して各実行木を再開する() {
        // Given
        let startup = Arc::new(Startup {
            calls: Mutex::new(Vec::new()),
            failure: Some("list"),
            conflict: false,
            temporary: true,
        });
        let usecase = WorkflowStartupUsecase::new(startup.clone(), progress(startup.clone()));
        // When
        execute(&usecase).await.unwrap();
        let calls = startup.calls.lock().unwrap();
        // Then
        assert_eq!(&calls[..2], &["list", "list"]);
        for tree in [FIRST, SECOND] {
            assert_eq!(
                calls
                    .iter()
                    .filter(|call| **call == format!("reconcile:{tree}"))
                    .count(),
                1
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn test_起動復旧_作業列を通しても元のstore失敗を保持する() {
        use crate::domain::local_event::LocalEventQueryError;
        for source in [
            LocalEventQueryError::Corrupt {
                correlation_id: "corrupt".into(),
            },
            LocalEventQueryError::ResponseTooLarge,
            LocalEventQueryError::CanonicalWriterRequired,
            LocalEventQueryError::InvalidRequest,
        ] {
            // Given
            let source = crate::domain::failure::StorageFailure::from(source);
            let startup = WorkflowStartupUsecase::new(
                Arc::new(FailingStartupList(WorkflowError::Technical(
                    crate::domain::workflow::WorkflowTechnicalFailure::Store(source.clone()),
                ))),
                progress(Arc::new(Startup {
                    calls: Default::default(),
                    failure: None,
                    conflict: false,
                    temporary: false,
                })),
            );
            // When
            let error = execute(&startup).await.unwrap_err();
            // Then
            assert!(
                matches!(error, WorkflowError::Technical(crate::domain::workflow::WorkflowTechnicalFailure::Store(failure)) if failure.source == source.source)
            );
        }
    }
}
