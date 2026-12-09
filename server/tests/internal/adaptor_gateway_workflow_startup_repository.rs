use releashd::test_support::integration::persistence::LocalEventStore;
use releashd::test_support::integration::persistence::LocalEventStoreConfig;
use releashd::test_support::integration::persistence::NewNodeEventRow;
use releashd::test_support::integration::persistence::ReadFailure;
use releashd::test_support::integration::providers::ProviderKind;
use releashd::test_support::integration::transport::ConnectFailure;
use releashd::test_support::integration::workflow::NodeFact;
use releashd::test_support::integration::workflow::NodeFactMeta;
use releashd::test_support::integration::workflow::RuntimeExecutionState;
use releashd::test_support::integration::workflow::SessionExecutionTreeRootFacts;
use releashd::test_support::integration::workflow::StoredWorkflowStartupRepository;
use releashd::test_support::integration::workflow::WorkflowError;
use releashd::test_support::integration::workflow::WorkflowStartupRepository;

use releashd::test_support::integration::workflow::{fold_tree_from, FactLogReadBackend};
#[tokio::test]
pub async fn test_起動時判定_終端の前に壊れた事実がある木は所属を保ち読み込めない() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        dir.path().into(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let root = SessionExecutionTreeRootFacts::new(
        "tree",
        releashd::test_support::integration::workflow::new_definition_id(),
        "/repo",
        "/repo",
        ProviderKind::Codex,
        None,
    )
    .unwrap();
    releashd::test_support::integration::workflow::append_single_fact(
        &store,
        &root.meta,
        &root.started,
        1_000,
    )
    .await
    .unwrap();
    store
        .append_node_event(
            NewNodeEventRow {
                tree_id: "tree".into(),
                node_execution_id: "tree".into(),
                parent_id: None,
                node_name: "session".into(),
                kind: "session".into(),
                attempt: 1,
                event_type: "submit_received".into(),
                session_id: None,
                detail: "{".into(),
            },
            Some(2_000),
        )
        .await
        .unwrap();
    let retried_root = NodeFactMeta {
        node_execution_id: releashd::test_support::integration::workflow::NodeExecutionId::new(
            "retried-root".into(),
        )
        .unwrap(),
        attempt: 2,
        ..root.meta.clone()
    };
    releashd::test_support::integration::workflow::append_single_fact(
        &store,
        &retried_root,
        &NodeFact::ExecutionCompleted,
        3_000,
    )
    .await
    .unwrap();
    releashd::test_support::integration::workflow::append_single_fact(
        &store,
        &root.meta,
        &NodeFact::ExecutionCompleted,
        4_000,
    )
    .await
    .unwrap();
    let repository = StoredWorkflowStartupRepository(store.clone());

    // When
    let record = fold_tree_from(&FactLogReadBackend::Live(store.clone()), "tree")
        .await
        .unwrap()
        .unwrap();

    // Then
    assert!(matches!(
        record.aggregate.state(),
        RuntimeExecutionState::Unreadable(_)
    ));
    assert_eq!(record.aggregate.started_at, 1.0);
    assert!(record.aggregate.node_executions.is_empty());
    assert!(record.aggregate.workflow.is_none());
    assert_eq!(repository.list_tree_ids().await.unwrap(), ["tree"]);
    assert!(
        fold_tree_from(&FactLogReadBackend::Live(store.clone()), "missing")
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
pub async fn test_起動時判定_壊れた終端を読み込めない状態として返す() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        dir.path().into(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let root = SessionExecutionTreeRootFacts::new(
        "tree",
        releashd::test_support::integration::workflow::new_definition_id(),
        "/repo",
        "/repo",
        ProviderKind::Codex,
        None,
    )
    .unwrap();
    releashd::test_support::integration::workflow::append_single_fact(
        &store,
        &root.meta,
        &root.started,
        1_000,
    )
    .await
    .unwrap();
    store
        .append_node_event(
            NewNodeEventRow {
                tree_id: "tree".into(),
                node_execution_id: "tree".into(),
                parent_id: None,
                node_name: "session".into(),
                kind: "session".into(),
                attempt: 1,
                event_type: "abort_requested".into(),
                session_id: None,
                detail: "{".into(),
            },
            Some(2_000),
        )
        .await
        .unwrap();
    // When / Then
    assert!(matches!(
        fold_tree_from(&FactLogReadBackend::Live(store), "tree")
            .await
            .unwrap()
            .unwrap()
            .aggregate
            .state(),
        RuntimeExecutionState::Unreadable(_)
    ));
}

#[tokio::test]
pub async fn test_起動時判定_読取後に追記された最新の終端状態を読み直す() {
    for concurrent in [
        NodeFact::ExecutionCompleted,
        NodeFact::StopReceived(
            releashd::test_support::integration::workflow::StopReceivedFact {
                result_summary: None,
                token_usage: None,
            },
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            dir.path().into(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        let root = SessionExecutionTreeRootFacts::new(
            "tree",
            releashd::test_support::integration::workflow::new_definition_id(),
            "/repo",
            "/repo",
            ProviderKind::Codex,
            None,
        )
        .unwrap();
        releashd::test_support::integration::workflow::append_single_fact(
            &store,
            &root.meta,
            &root.started,
            1_000,
        )
        .await
        .unwrap();
        assert!(
            fold_tree_from(&FactLogReadBackend::Live(store.clone()), "tree")
                .await
                .unwrap()
                .unwrap()
                .aggregate
                .is_active()
        );
        releashd::test_support::integration::workflow::append_single_fact(
            &store,
            &root.meta,
            &concurrent,
            2_000,
        )
        .await
        .unwrap();
        let before =
            releashd::test_support::integration::workflow::read_tree_records(&store, "tree")
                .await
                .unwrap();
        fold_tree_from(&FactLogReadBackend::Live(store.clone()), "tree")
            .await
            .unwrap();
        let latest = fold_tree_from(&FactLogReadBackend::Live(store.clone()), "tree")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            latest.aggregate.is_active(),
            concurrent.terminal_state().is_none()
        );
        assert_eq!(
            releashd::test_support::integration::workflow::read_tree_records(&store, "tree")
                .await
                .unwrap(),
            before
        );
    }
}

#[tokio::test]
pub async fn test_起動時判定_書込口を閉じても保存済み終端を読み重複追記しない() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        dir.path().into(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let root = SessionExecutionTreeRootFacts::new(
        "tree",
        releashd::test_support::integration::workflow::new_definition_id(),
        "/repo",
        "/repo",
        ProviderKind::Codex,
        None,
    )
    .unwrap();
    releashd::test_support::integration::workflow::append_single_fact(
        &store,
        &root.meta,
        &root.started,
        1_000,
    )
    .await
    .unwrap();
    releashd::test_support::integration::workflow::append_single_fact(
        &store,
        &root.meta,
        &NodeFact::ExecutionCompleted,
        2_000,
    )
    .await
    .unwrap();
    let before = releashd::test_support::integration::workflow::read_tree_records(&store, "tree")
        .await
        .unwrap();
    store.close_write_queue_for_tests();
    for _ in 0..2 {
        fold_tree_from(&FactLogReadBackend::Live(store.clone()), "tree")
            .await
            .unwrap();
        // When / Then
        assert_eq!(
            fold_tree_from(&FactLogReadBackend::Live(store.clone()), "tree")
                .await
                .unwrap()
                .unwrap()
                .aggregate
                .state(),
            &RuntimeExecutionState::Completed
        );
        assert_eq!(
            releashd::test_support::integration::workflow::read_tree_records(&store, "tree")
                .await
                .unwrap(),
            before
        );
    }
}

#[tokio::test]
pub async fn test_起動時判定_書込口を閉じても未終端と異なる終端の内容を変更しない() {
    // Given
    for terminal in [None, Some(NodeFact::ExecutionCompleted)] {
        let dir = tempfile::tempdir().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            dir.path().into(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        let root = SessionExecutionTreeRootFacts::new(
            "tree",
            releashd::test_support::integration::workflow::new_definition_id(),
            "/repo",
            "/repo",
            ProviderKind::Codex,
            None,
        )
        .unwrap();
        releashd::test_support::integration::workflow::append_single_fact(
            &store,
            &root.meta,
            &root.started,
            1_000,
        )
        .await
        .unwrap();
        if let Some(fact) = &terminal {
            releashd::test_support::integration::workflow::append_single_fact(
                &store, &root.meta, fact, 2_000,
            )
            .await
            .unwrap();
        }
        let before =
            releashd::test_support::integration::workflow::read_tree_records(&store, "tree")
                .await
                .unwrap();
        store.close_write_queue_for_tests();
        fold_tree_from(&FactLogReadBackend::Live(store.clone()), "tree")
            .await
            .unwrap();
        // When / Then
        assert_eq!(
            fold_tree_from(&FactLogReadBackend::Live(store.clone()), "tree")
                .await
                .unwrap()
                .unwrap()
                .aggregate
                .is_active(),
            terminal.is_none()
        );
        assert_eq!(
            releashd::test_support::integration::workflow::read_tree_records(&store, "tree")
                .await
                .unwrap(),
            before
        );
    }
}

#[tokio::test]
pub async fn test_起動時判定_読取失敗を成功や競合に変換しない() {
    use connectrpc::ErrorCode;
    use releashd::test_support::integration::persistence::ReadFailure;
    let dir = tempfile::tempdir().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        dir.path().into(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    store.fail_next_read(ReadFailure::Query(
        releashd::test_support::integration::platform::LocalEventQueryError::QueryBusy,
    ));
    let error = StoredWorkflowStartupRepository(store)
        .list_tree_ids()
        .await
        .err()
        .unwrap();
    assert_eq!(error.connect_code(), ErrorCode::Unavailable);
    assert!(!matches!(error, WorkflowError::Conflict(_)));
}

#[tokio::test]
pub async fn test_起動時判定_存在しない実行木の確認で追記しない() {
    let dir = tempfile::tempdir().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        dir.path().into(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let repository = StoredWorkflowStartupRepository(store.clone());
    fold_tree_from(&FactLogReadBackend::Live(store.clone()), "missing")
        .await
        .unwrap();
    assert!(repository.list_tree_ids().await.unwrap().is_empty());
}

#[tokio::test]
pub async fn test_起動時読取_実経路で失敗分類を保持する() {
    use releashd::test_support::integration::transport::classified_error;
    // Given
    let directory = tempfile::tempdir().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().into(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let repository = StoredWorkflowStartupRepository(store.clone());
    for (failure, expected) in ReadFailure::cases() {
        store.fail_next_read(failure);
        // When
        let error = repository
            .list_tree_ids()
            .await
            .err()
            .expect("read must fail");
        // Then
        assert_eq!(classified_error(error).code, expected);
    }
}
