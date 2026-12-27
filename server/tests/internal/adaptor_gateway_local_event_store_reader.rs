use connectrpc::ErrorCode;
use releashd::test_support::integration::persistence::storage_unavailable;
use releashd::test_support::integration::persistence::ReaderPool;
use releashd::test_support::integration::persistence::READ_QUEUE_MAX_DEPTH;
use releashd::test_support::integration::platform::Deadline;
use releashd::test_support::integration::platform::LocalEventQueryError;
use releashd::test_support::integration::platform::OperationContext;
use releashd::test_support::integration::transport::ConnectFailure;
use rusqlite::Connection;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

#[tokio::test]
async fn test_読み取り接続_期限超過後も同じ接続でトランザクションを開始できる() {
    use releashd::test_support::integration::platform::{scope, Deadline};
    use std::time::{Duration, Instant};

    // Given
    let pool = ReaderPool::new();
    let worker_pool = pool.clone();
    let worker = std::thread::spawn(move || {
        let connection = releashd::test_support::integration::transport::configure_busy_handler(
            Connection::open_in_memory().unwrap(),
            Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        )
        .unwrap();
        worker_pool.run_worker(connection);
    });
    let start = Instant::now();
    let end = start + Duration::from_millis(250);
    let clock = Arc::new(parking_lot::Mutex::new(start));
    let deadline = Deadline::new(end);
    let context = OperationContext::default()
        .with_deadline(deadline)
        .with_test_clock(clock.clone());

    let expired = scope(
        context,
        pool.submit(move |connection| {
            let transaction = connection.unchecked_transaction().unwrap();
            transaction
                .query_row("SELECT 1", [], |row| row.get::<_, i64>(0))
                .unwrap();
            *clock.lock() = end;
            Ok(())
        }),
    );
    let error = expired.await.unwrap_err();
    // When
    let mut results = Vec::new();
    for _ in 0..3 {
        results.push(
            pool.submit(|connection| {
                let transaction = connection
                    .unchecked_transaction()
                    .map_err(|error| storage_unavailable(&error))?;
                transaction
                    .query_row("SELECT 1", [], |row| row.get::<_, i64>(0))
                    .map_err(|error| storage_unavailable(&error))
            })
            .await,
        );
    }
    pool.close();
    worker.join().unwrap();

    // Then
    assert_eq!(error.connect_code(), ErrorCode::DeadlineExceeded);
    for result in results {
        assert_eq!(result.unwrap(), 1);
    }
}

#[tokio::test]
async fn test_読み取り接続_ロールバックの失敗を呼び出し元へ返す() {
    use rusqlite::hooks::{AuthAction, AuthContext, Authorization, TransactionOperation};

    // Given
    let pool = ReaderPool::new();
    let worker_pool = pool.clone();
    let worker = std::thread::spawn(move || {
        let mut connection =
            releashd::test_support::integration::transport::configure_busy_handler(
                Connection::open_in_memory().unwrap(),
                Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
            )
            .unwrap();
        connection
            .authorizer(Some(|context: AuthContext<'_>| match context.action {
                AuthAction::Transaction {
                    operation: TransactionOperation::Rollback,
                } => Authorization::Deny,
                _ => Authorization::Allow,
            }))
            .unwrap();
        worker_pool.run_worker(connection);
    });

    // When
    let result = pool
        .submit(|connection| {
            connection.execute_batch("BEGIN").unwrap();
            Ok(())
        })
        .await;
    pool.close();
    worker.join().unwrap();

    // Then
    assert!(matches!(
        result,
        Err(LocalEventQueryError::StorageAccessRequired { .. })
    ));
}

#[tokio::test]
pub async fn test_読み込みキュー_混雑と期限切れとreply喪失を分類する() {
    // Given
    let pool = ReaderPool::new();
    let mut pending = Vec::new();
    for _ in 0..READ_QUEUE_MAX_DEPTH {
        let mut read = Box::pin(pool.submit(|_| Ok(())));
        assert!(futures_util::poll!(&mut read).is_pending());
        pending.push(read);
    }

    // When / Then
    assert_eq!(
        pool.submit(|_| Ok(())).await,
        Err(LocalEventQueryError::QueryBusy)
    );
    let (context, task) = pool.pop_blocking().unwrap().test_into_parts();
    releashd::test_support::integration::platform::sync_scope(
        context.with_deadline(
            releashd::test_support::integration::platform::Deadline::new(std::time::Instant::now()),
        ),
        || {
            (task)(
                &mut releashd::test_support::integration::transport::configure_busy_handler(
                    Connection::open_in_memory().unwrap(),
                    std::sync::Arc::new(
                        releashd::test_support::integration::platform::RetryLimiter::new(),
                    ),
                )
                .unwrap(),
            )
        },
    );
    assert_eq!(
        pending.remove(0).await,
        Err(LocalEventQueryError::Technical(
            releashd::test_support::integration::platform::TechnicalFailure {
                nature:
                    releashd::test_support::integration::platform::TechnicalFailureNature::TimedOut,
                message: "deadline exceeded".into()
            }
        ))
    );
    pool.close();
    assert_eq!(
        pending.remove(0).await.unwrap_err().connect_code(),
        ErrorCode::Unavailable
    );
    assert_eq!(
        pool.submit(|_| Ok(())).await.unwrap_err().connect_code(),
        ErrorCode::FailedPrecondition
    );
}

async fn wait_for_sqlite(mut observed: impl FnMut() -> bool, condition: &str) {
    let start = Instant::now();
    while !observed() {
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "waiting for {condition}, last observation=false"
        );
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
pub async fn test_読み込み実行中_期限と取り消しでsqliteを止め接続を再利用できる() {
    use releashd::test_support::integration::platform::Deadline;

    use std::time::Duration;
    for expire in [false, true] {
        // Given
        tokio::time::pause();
        let pool = ReaderPool::new();
        let worker_pool = pool.clone();
        let worker = std::thread::spawn(move || {
            worker_pool.run_worker(
                releashd::test_support::integration::transport::configure_busy_handler(
                    Connection::open_in_memory().unwrap(),
                    std::sync::Arc::new(
                        releashd::test_support::integration::platform::RetryLimiter::new(),
                    ),
                )
                .unwrap(),
            )
        });
        let token = tokio_util::sync::CancellationToken::new();
        let start = tokio::time::Instant::now().into_std();
        let clock = Arc::new(parking_lot::Mutex::new(start));
        let end = start + Duration::from_millis(30);
        let context =
            OperationContext::new(expire.then(|| Deadline::new(end)), Arc::new(token.clone()))
                .with_test_clock(clock.clone());
        let (started, mut ready) = tokio::sync::oneshot::channel();
        let query = releashd::test_support::integration::platform::scope(
            context,
            pool.submit(move |connection| {
                let mut statement = connection
                    .prepare(
                        "WITH RECURSIVE numbers(n) AS (
                            VALUES(0) UNION ALL SELECT n+1 FROM numbers WHERE n<1000000000
                        ) SELECT n FROM numbers",
                    )
                    .map_err(|error| storage_unavailable(&error))?;
                let mut rows = statement
                    .query([])
                    .map_err(|error| storage_unavailable(&error))?;
                assert!(rows.next().unwrap().is_some());
                started.send(()).unwrap();
                while rows
                    .next()
                    .map_err(|error| storage_unavailable(&error))?
                    .is_some()
                {}
                Ok(())
            }),
        );
        tokio::pin!(query);
        assert!(futures_util::poll!(&mut query).is_pending());
        wait_for_sqlite(
            || ready.try_recv().is_ok(),
            "recursive query returned its first row",
        )
        .await;
        // When
        if expire {
            *clock.lock() = end;
            tokio::time::advance(Duration::from_millis(30)).await;
        } else {
            token.cancel();
        }
        tokio::time::resume();
        let error = tokio::time::timeout(Duration::from_secs(2), query)
            .await
            .expect("waiting for SQLite interruption after first row, query still pending")
            .unwrap_err();
        // Then
        assert_eq!(
            error.connect_code(),
            if expire {
                ErrorCode::DeadlineExceeded
            } else {
                ErrorCode::Canceled
            }
        );
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(2), pool.submit(|_| Ok(42)))
                .await
                .expect("waiting for a second query after interruption, reader still unavailable")
                .unwrap(),
            42
        );
        pool.close();
        worker.join().unwrap();
    }
}

#[tokio::test]
pub async fn test_読み込み取消_短い文の間で取り消しても次の文を実行しない() {
    use std::sync::atomic::AtomicBool;
    use std::sync::atomic::Ordering;
    // Given
    let pool = ReaderPool::new();
    let worker_pool = pool.clone();
    let worker = std::thread::spawn(move || {
        worker_pool.run_worker(
            releashd::test_support::integration::transport::configure_busy_handler(
                Connection::open_in_memory().unwrap(),
                std::sync::Arc::new(
                    releashd::test_support::integration::platform::RetryLimiter::new(),
                ),
            )
            .unwrap(),
        )
    });
    let token = tokio_util::sync::CancellationToken::new();
    let context = OperationContext::new(None, Arc::new(token.clone()));
    let second_ran = Arc::new(AtomicBool::new(false));
    let observed = second_ran.clone();
    // When
    let result = releashd::test_support::integration::platform::scope(
        context,
        pool.submit(move |connection| {
            connection
                .query_row("SELECT 1", [], |row| row.get::<_, i64>(0))
                .unwrap();
            token.cancel();
            let second = connection.query_row("SELECT 2", [], |row| row.get::<_, i64>(0));
            observed.store(second.is_ok(), Ordering::SeqCst);
            second.map_err(|error| storage_unavailable(&error))
        }),
    )
    .await;
    pool.close();
    worker.join().unwrap();
    // Then
    assert_eq!(result.unwrap_err().connect_code(), ErrorCode::Canceled);
    assert!(!second_ran.load(Ordering::SeqCst));
}

#[tokio::test]
pub async fn test_reader_busy待ち_実際のdb競合で期限と取消を引き継ぐ() {
    for expire in [false, true] {
        // Given
        tokio::time::pause();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("busy.db");
        let blocker = Connection::open(&path).unwrap();
        blocker
            .execute_batch("CREATE TABLE value(n); INSERT INTO value VALUES(1);")
            .unwrap();
        let limiter = Arc::new(releashd::test_support::integration::platform::RetryLimiter::new());
        let connection =
            releashd::test_support::integration::transport::open_reader(&path, limiter.clone())
                .unwrap();
        blocker.execute_batch("BEGIN EXCLUSIVE").unwrap();
        let pool = ReaderPool::new();
        let worker_pool = pool.clone();
        let worker = std::thread::spawn(move || worker_pool.run_worker(connection));
        let token = tokio_util::sync::CancellationToken::new();
        let start = tokio::time::Instant::now().into_std();
        let clock = Arc::new(parking_lot::Mutex::new(start));
        let end = start + Duration::from_millis(100);
        let context =
            OperationContext::new(expire.then(|| Deadline::new(end)), Arc::new(token.clone()))
                .with_test_clock(clock.clone());
        let (finished, completion) = tokio::sync::oneshot::channel();
        let mut query = Box::pin(releashd::test_support::integration::platform::scope(
            context,
            pool.submit(move |connection| {
                let result =
                    connection.query_row("SELECT n FROM value", [], |row| row.get::<_, i64>(0));
                finished
                    .send(
                        result
                            .as_ref()
                            .err()
                            .and_then(|error| error.sqlite_error_code()),
                    )
                    .unwrap();
                result.map_err(|error| storage_unavailable(&error))
            }),
        ));
        assert!(futures_util::poll!(&mut query).is_pending());
        wait_for_sqlite(
            || limiter.test_retry_started(),
            "SQLite busy handler started a retry",
        )
        .await;
        // When
        if expire {
            *clock.lock() = end;
            tokio::time::advance(Duration::from_millis(100)).await;
        } else {
            token.cancel();
        }
        tokio::time::resume();
        // Then
        let error = tokio::time::timeout(Duration::from_secs(1), query)
            .await
            .expect("waiting for busy query to stop, retry started but query still pending")
            .unwrap_err();
        assert_eq!(
            error.connect_code(),
            if expire {
                ErrorCode::DeadlineExceeded
            } else {
                ErrorCode::Canceled
            }
        );
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(1), completion)
                .await
                .expect("waiting for DatabaseBusy, query stopped but worker has not reported SQLite result")
                .unwrap(),
            Some(rusqlite::ErrorCode::DatabaseBusy)
        );
        blocker.execute_batch("ROLLBACK").unwrap();
        pool.close();
        worker.join().unwrap();
    }
}

#[tokio::test(start_paused = true)]
pub async fn test_読み込み資源期限_親が無期限でも長い期限でも二秒で待ちを終える() {
    // Given
    let pool = ReaderPool::new();
    let start = tokio::time::Instant::now().into_std();
    let clock = Arc::new(parking_lot::Mutex::new(start));
    let contexts = [
        OperationContext::default(),
        OperationContext::default().with_deadline(Deadline::new(start + Duration::from_secs(10))),
    ];
    let mut queries = Vec::new();
    for context in contexts {
        let mut query = Box::pin(releashd::test_support::integration::platform::scope(
            context.with_test_clock(clock.clone()),
            pool.submit(|_| -> Result<(), LocalEventQueryError> {
                panic!("expired queued query must not run")
            }),
        ));
        assert!(futures_util::poll!(&mut query).is_pending());
        queries.push(query);
    }
    // When
    *clock.lock() = start + Duration::from_millis(1999);
    tokio::time::advance(Duration::from_millis(1999)).await;
    for query in &mut queries {
        assert!(futures_util::poll!(query.as_mut()).is_pending());
    }
    *clock.lock() = start + Duration::from_secs(2);
    tokio::time::advance(Duration::from_millis(1)).await;
    // Then
    for query in queries {
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(4), query)
                .await
                .expect("waiting for queued read timeout, worker absent and result pending"),
            Err(LocalEventQueryError::Technical(
                releashd::test_support::integration::platform::TechnicalFailure {
                    nature: releashd::test_support::integration::platform::TechnicalFailureNature::TimedOut,
                    message: "deadline exceeded".into()
                }
            ))
        );
    }
    assert_eq!(
        tokio::time::Instant::now().into_std() - start,
        Duration::from_secs(2)
    );
    let mut connection = releashd::test_support::integration::transport::configure_busy_handler(
        Connection::open_in_memory().unwrap(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    )
    .unwrap();
    for _ in 0..2 {
        let (context, task) = pool.pop_blocking().unwrap().test_into_parts();
        releashd::test_support::integration::platform::sync_scope(context, || {
            (task)(&mut connection)
        });
    }
    pool.close();
}
pub(crate) mod canonical_runtime_owner_snapshot_tests {

    use releashd::test_support::integration::transport::classified_error;

    use releashd::test_support::integration::fixtures::session_attached;
    use releashd::test_support::integration::persistence::canonical_runtime_owner_snapshot;
    use releashd::test_support::integration::persistence::initialize_schema;
    use releashd::test_support::integration::persistence::FaultInjector;
    use releashd::test_support::integration::persistence::InitialStoreMetadata;
    use releashd::test_support::integration::persistence::MAX_CANONICAL_RUNTIME_OWNER_SNAPSHOT;
    use releashd::test_support::integration::platform::CanonicalRuntimeOwnerView;
    use releashd::test_support::integration::platform::LocalEventQueryError;
    use releashd::test_support::integration::providers::ProviderKind;
    use releashd::test_support::integration::workflow::ExecutionTreeLaunch;
    use releashd::test_support::integration::workflow::NodeCompletion;
    use releashd::test_support::integration::workflow::NodeDefinition;
    use releashd::test_support::integration::workflow::NodeFact;
    use releashd::test_support::integration::workflow::NodeKind;
    use releashd::test_support::integration::workflow::SessionExecutionTreeRootFacts;
    use releashd::test_support::integration::workflow::SessionSpec;
    use releashd::test_support::integration::workflow::StartedFact;
    use releashd::test_support::integration::workflow::TreeRootFact;
    use releashd::test_support::integration::workflow::WorkflowDefinitionContent;
    use rusqlite::params;
    use rusqlite::Connection;

    fn connection_with_node_events() -> Connection {
        let connection = Connection::open_in_memory().expect("in-memory SQLite");
        initialize_schema(
            &connection,
            &InitialStoreMetadata {
                installation_id: "00000000-0000-4000-8000-000000000001",
                created_at_ms: 1,
            },
            &FaultInjector::new(),
        )
        .expect("initialize schema");
        connection
    }

    fn insert_root(connection: &Connection, tree_id: &str, fact: &NodeFact) {
        let node_name = match fact {
            NodeFact::Started(StartedFact {
                root: Some(root), ..
            }) => root.definition.as_ref().unwrap().entry().as_str(),
            _ => panic!("root fact must contain a definition"),
        };
        connection
            .execute(
                "INSERT INTO node_events (
                    tree_id, seq, node_execution_id, parent_id, node_name, kind,
                    attempt, event_type, detail, timestamp
                 ) VALUES (?1, 1, ?1, NULL, ?2, 'session', 1, ?3, ?4, 1)",
                params![
                    tree_id,
                    node_name,
                    releashd::test_support::integration::workflow::event_type(fact),
                    releashd::test_support::integration::workflow::encode_detail(fact).unwrap()
                ],
            )
            .expect("insert root fact");
    }

    fn insert_second_fact(connection: &Connection, tree_id: &str, fact: &NodeFact) {
        connection
            .execute(
                "INSERT INTO node_events (
                    tree_id, seq, node_execution_id, parent_id, node_name, kind,
                    attempt, event_type, detail, timestamp
                 ) VALUES (?1, 2, ?1, NULL, 'session', 'session', 1, ?2, ?3, 2)",
                params![
                    tree_id,
                    releashd::test_support::integration::workflow::event_type(fact),
                    releashd::test_support::integration::workflow::encode_detail(fact).unwrap()
                ],
            )
            .expect("insert second fact");
    }

    fn insert_third_fact(connection: &Connection, tree_id: &str, fact: &NodeFact) {
        connection
            .execute(
                "INSERT INTO node_events (
                    tree_id, seq, node_execution_id, parent_id, node_name, kind,
                    attempt, event_type, detail, timestamp
                 ) VALUES (?1, 3, ?1, NULL, 'session', 'session', 1, ?2, ?3, 3)",
                params![
                    tree_id,
                    releashd::test_support::integration::workflow::event_type(fact),
                    releashd::test_support::integration::workflow::encode_detail(fact).unwrap()
                ],
            )
            .expect("insert third fact");
    }

    fn session_root(session_id: &str, workspace_identity: &str, worktree_path: &str) -> NodeFact {
        SessionExecutionTreeRootFacts::new(
            session_id,
            releashd::test_support::integration::workflow::new_definition_id(),
            workspace_identity,
            worktree_path,
            ProviderKind::Codex,
            None,
        )
        .unwrap()
        .started
    }

    fn workflow_root(worktree_path: &str) -> NodeFact {
        let definition = WorkflowDefinitionContent {
            name: "wf".to_string(),
            description: String::new(),
            schemas: Default::default(),
            nodes: vec![NodeDefinition {
                name: "main".to_string(),
                kind: NodeKind::Session(SessionSpec::default()),
                artifact: None,
                input: Vec::new(),
                completion: NodeCompletion::default(),
                worktree: None,
            }],
            entry: "main".to_string(),
        }
        .load(&mut releashd::test_support::integration::workflow::new_definition_id)
        .unwrap();
        let root_id = definition.entry().clone();
        NodeFact::Started(StartedFact {
            definition_id: root_id.clone(),
            inheritance: Default::default(),
            parent: None,
            root: Some(Box::new(TreeRootFact {
                repository_root: None,
                workspace_identity: worktree_path.to_string(),
                worktree_path: worktree_path.to_string(),
                request: String::new(),
                workflow_name: "wf".to_string(),
                definition: Some(definition),
                launched_as: ExecutionTreeLaunch::Workflow,
            })),
        })
    }

    fn connection_with_active_workflow_owners(count: usize) -> Connection {
        let connection = connection_with_node_events();
        for index in 0..count {
            insert_root(
                &connection,
                &format!("execution-{index}"),
                &workflow_root(&format!("/snapshot/worktree-{index}")),
            );
        }
        connection
    }

    #[test]
    pub fn test_owner一覧_decodeとfoldの破損を実行中のownerから除く() {
        for decode_failure in [true, false] {
            // Given
            let connection = connection_with_active_workflow_owners(1);
            if decode_failure {
                connection
                    .execute("UPDATE node_events SET detail = '{'", [])
                    .unwrap();
            } else {
                insert_second_fact(
                    &connection,
                    "execution-0",
                    &NodeFact::RepositoryRootObserved("/first".into()),
                );
                insert_third_fact(
                    &connection,
                    "execution-0",
                    &NodeFact::RepositoryRootObserved("/conflicting".into()),
                );
            }

            // When
            let owners = canonical_runtime_owner_snapshot(&connection, 1).unwrap();

            // Then
            assert!(owners.is_empty());
        }
    }

    #[test]
    pub fn test_owner一覧_limit範囲外はinvalid_argumentを維持する() {
        // Given
        let connection = connection_with_node_events();
        for limit in [0, MAX_CANONICAL_RUNTIME_OWNER_SNAPSHOT + 1] {
            // When
            let error = canonical_runtime_owner_snapshot(&connection, limit).unwrap_err();
            // Then
            assert_eq!(
                classified_error(error).code,
                connectrpc::ErrorCode::InvalidArgument
            );
        }
    }

    #[test]
    pub fn test_所有者一覧_上限と同数なら実行中のワークフローをすべて返す() {
        // Given
        let connection = connection_with_active_workflow_owners(2);

        // When
        let owners =
            canonical_runtime_owner_snapshot(&connection, 2).expect("complete owner snapshot");

        // Then
        assert_eq!(owners.len(), 2);
        assert!(owners
            .iter()
            .all(|owner| matches!(owner, CanonicalRuntimeOwnerView::ActiveWorkflow { .. })));
    }

    #[test]
    pub fn test_owner一覧_旧定義の完了を除外してactiveだけを返す() {
        // Given
        let connection = connection_with_active_workflow_owners(1);
        {
            let tree_id = "completed";
            let terminal = NodeFact::ExecutionCompleted;
            let fact = workflow_root("/snapshot/legacy");
            insert_root(&connection, tree_id, &fact);
            let mut detail: serde_json::Value = serde_json::from_str(
                &releashd::test_support::integration::workflow::encode_detail(&fact).unwrap(),
            )
            .unwrap();
            detail["root"]["definition"]["nodes"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|node| node["name"] == "main")
                .unwrap()["completion"] = serde_json::json!("approval");
            assert!(releashd::test_support::integration::workflow::decode(
                "started",
                &detail.to_string()
            )
            .is_err());
            connection
                .execute(
                    "UPDATE node_events SET detail = ?1 WHERE tree_id = ?2 AND seq = 1",
                    params![detail.to_string(), tree_id],
                )
                .unwrap();
            insert_second_fact(&connection, tree_id, &terminal);
        }

        // When
        let owners = canonical_runtime_owner_snapshot(&connection, 1).unwrap();

        // Then
        assert_eq!(
            owners,
            vec![CanonicalRuntimeOwnerView::ActiveWorkflow {
                worktree_path: "/snapshot/worktree-0".into(),
            }]
        );
    }

    #[test]
    pub fn test_所有者一覧_開いているセッションの作業場所を返す() {
        // Given
        let connection = connection_with_node_events();
        insert_root(
            &connection,
            "agent-session-1",
            &session_root(
                "agent-session-1",
                "/snapshot/worktree-a",
                "/snapshot/worktree-a",
            ),
        );
        insert_second_fact(
            &connection,
            "agent-session-1",
            &session_attached("agent-session-1"),
        );

        // When
        let owners =
            canonical_runtime_owner_snapshot(&connection, 8).expect("complete owner snapshot");

        // Then
        assert_eq!(
            owners,
            vec![CanonicalRuntimeOwnerView::AgentSession {
                worktree_path: "/snapshot/worktree-a".to_string(),
                active: true,
            }]
        );
    }

    #[test]
    pub fn test_所有者一覧_上限を一件超えたら一部を返さず失敗する() {
        // Given
        let connection = connection_with_active_workflow_owners(2);

        // When / Then
        assert_eq!(
            canonical_runtime_owner_snapshot(&connection, 1),
            Err(LocalEventQueryError::ResponseTooLarge)
        );
    }

    #[test]
    pub fn test_所有者一覧_閉じたセッションを除いてから上限を判定する() {
        // Given
        let connection = connection_with_active_workflow_owners(1);
        for session_id in ["closed-session-1", "closed-session-2"] {
            insert_root(
                &connection,
                session_id,
                &session_root(session_id, "/snapshot", &format!("/snapshot/{session_id}")),
            );
            insert_second_fact(&connection, session_id, &session_attached(session_id));
            insert_third_fact(
                &connection,
                session_id,
                &NodeFact::ArchiveRequested(
                    releashd::test_support::integration::workflow::ArchiveRequestedFact {
                        archived_at: 0.0,
                    },
                ),
            );
        }

        // When
        let owners = canonical_runtime_owner_snapshot(&connection, 1).unwrap();

        // Then
        assert_eq!(owners.len(), 1);
        assert!(matches!(
            owners[0],
            CanonicalRuntimeOwnerView::ActiveWorkflow { .. }
        ));
    }
}

#[tokio::test(flavor = "current_thread")]
pub async fn test_読み込み待ち_同じruntimeの別処理が先に完了する() {
    // Given
    let pool = ReaderPool::new();
    let mut read = Box::pin(pool.submit(|_| Ok(42)));
    assert!(futures_util::poll!(&mut read).is_pending());

    // When
    let other = tokio::spawn(async { 7 }).await.unwrap();

    // Then
    assert_eq!(other, 7);
    assert!(futures_util::poll!(&mut read).is_pending());
    let worker_pool = pool.clone();
    let worker = std::thread::spawn(move || {
        worker_pool.run_worker(
            releashd::test_support::integration::transport::configure_busy_handler(
                Connection::open_in_memory().unwrap(),
                std::sync::Arc::new(
                    releashd::test_support::integration::platform::RetryLimiter::new(),
                ),
            )
            .unwrap(),
        );
    });
    assert_eq!(read.await.unwrap(), 42);
    pool.close();
    worker.join().unwrap();
}
