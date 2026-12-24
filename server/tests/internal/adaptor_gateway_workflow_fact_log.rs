use releashd::test_support::integration::persistence::LocalEventReadStore;
use releashd::test_support::integration::persistence::LocalEventStore;
use releashd::test_support::integration::persistence::NewNodeEventRow;
use releashd::test_support::integration::platform::FailureRecordStore;
use releashd::test_support::integration::platform::LocalEventQueryError;
use releashd::test_support::integration::workflow::append_canonical_events;
use releashd::test_support::integration::workflow::append_fact_batch_for_seed;
use releashd::test_support::integration::workflow::append_pending_rows;
use releashd::test_support::integration::workflow::append_single_fact;
use releashd::test_support::integration::workflow::fold_tree_from;
use releashd::test_support::integration::workflow::pending_single_fact;
use releashd::test_support::integration::workflow::read_tree_records;
use releashd::test_support::integration::workflow::reconcile_stored_tree_for_test;
use releashd::test_support::integration::workflow::resolve_unknown_append;
use releashd::test_support::integration::workflow::FactLogReadBackend;
use releashd::test_support::integration::workflow::FactReadError;
use releashd::test_support::integration::workflow::NodeFact;
use releashd::test_support::integration::workflow::NodeFactMeta;
use releashd::test_support::integration::workflow::NodeKindName;
use releashd::test_support::integration::workflow::PendingFactRow;
use releashd::test_support::integration::workflow::ProcessExitedFact;
use releashd::test_support::integration::workflow::SessionAttachedFact;
use releashd::test_support::integration::workflow::StopReceivedFact;
use releashd::test_support::integration::workflow::SubmitReceivedFact;
use releashd::test_support::integration::workflow::{
    CommandSpawnedFact, NodeExecutionFailureKind, NodeExecutionId, PendingNodeFact,
    RuntimeFailureObservedFact,
};
use std::sync::Arc;

use releashd::test_support::integration::persistence::LocalEventStoreConfig;
use releashd::test_support::integration::workflow::fold_execution_tree;
use releashd::test_support::integration::workflow::new_definition_id;
use releashd::test_support::integration::workflow::ExecutionParentRef;
use releashd::test_support::integration::workflow::RuntimeExecutionState;
use releashd::test_support::integration::workflow::SessionExecutionTreeRootFacts;

use releashd::test_support::integration::workflow::{node_started, TREE};

fn node_id(value: &str) -> NodeExecutionId {
    NodeExecutionId::new(value.into()).unwrap()
}

fn sequence_fact(
    id: &str,
    name: &str,
    kind: NodeKindName,
    timestamp: f64,
    fact: NodeFact,
) -> PendingNodeFact {
    let parent = (name != "main").then(|| ExecutionParentRef::sequence_child(node_id("main-exec")));
    let mut pending = node_started(id, name, kind, parent, timestamp);
    pending.fact = fact;
    pending
}

fn open_fd_count() -> usize {
    std::fs::read_dir("/dev/fd").unwrap().count()
}

fn test_fact_meta(tree_id: &str, node_execution_id: &str) -> NodeFactMeta {
    NodeFactMeta {
        tree_id: tree_id.to_string(),
        node_execution_id: releashd::test_support::integration::workflow::NodeExecutionId::new(
            node_execution_id.into(),
        )
        .unwrap(),
        parent_id: None,
        node_name: "main".to_string(),
        kind: NodeKindName::Session,
        attempt: 1,
    }
}

pub(crate) mod fd_invariance_tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;
    use std::time::Instant;

    const FD_TEST_CHILD: &str = "RELEASH_FACT_LOG_FD_TEST_CHILD";

    #[cfg(unix)]
    struct NoFileSoftLimitGuard {
        original: libc::rlimit,
    }

    #[cfg(unix)]
    impl NoFileSoftLimitGuard {
        fn lower_to(soft_limit: usize) -> Self {
            let mut original = std::mem::MaybeUninit::<libc::rlimit>::uninit();
            // SAFETY: getrlimit writes one rlimit value to the valid out pointer.
            let result = unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, original.as_mut_ptr()) };
            assert_eq!(result, 0, "failed to read RLIMIT_NOFILE");
            // SAFETY: getrlimit succeeded and initialized the value.
            let original = unsafe { original.assume_init() };
            let soft_limit = soft_limit as libc::rlim_t;
            assert!(
                soft_limit < original.rlim_cur,
                "RLIMIT_NOFILE soft limit is too low to create the test condition"
            );
            let lowered = libc::rlimit {
                rlim_cur: soft_limit,
                rlim_max: original.rlim_max,
            };
            // SAFETY: lowered preserves the inherited hard limit and only lowers the soft limit.
            let result = unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &lowered) };
            assert_eq!(result, 0, "failed to lower RLIMIT_NOFILE");
            Self { original }
        }
    }

    #[cfg(unix)]
    impl Drop for NoFileSoftLimitGuard {
        fn drop(&mut self) {
            // SAFETY: restores the rlimit value read successfully by lower_to.
            let result = unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &self.original) };
            assert_eq!(result, 0, "failed to restore RLIMIT_NOFILE");
        }
    }

    fn run_in_isolated_process(child_name: &str, test_filter: &str) -> bool {
        if std::env::var(FD_TEST_CHILD).as_deref() == Ok(child_name) {
            return false;
        }
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .env(FD_TEST_CHILD, child_name)
            .arg(test_filter)
            .arg("--exact")
            .arg("--test-threads=1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed; 0 failed"));
        true
    }

    fn wait_until_pending_request_count(store: &LocalEventStore, expected: usize) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let actual = store.pending_write_request_count();
            if actual == expected {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "write queue did not reach {expected} pending requests; actual: {actual}"
            );
            std::thread::yield_now();
        }
    }

    #[tokio::test]
    pub async fn test_事実行追記_単発追記中と完了後にopen_fd数が変わらない() {
        if run_in_isolated_process(
            "single",
            "adaptor_gateway_workflow_fact_log::fd_invariance_tests::test_事実行追記_単発追記中と完了後にopen_fd数が変わらない",
        ) {
            return;
        }

        // Given: INSERT 直前で writer を停止する store と追記前の open fd 数
        let root = tempfile::TempDir::new().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            root.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        let stall = store.fault_injector().arm_node_event_append_stall();
        let meta = test_fact_meta("fd-single-tree", "fd-single-node");
        let before = open_fd_count();

        // When: caller が writer の応答待ちに入った状態で open fd 数を測る
        let worker_store = Arc::clone(&store);
        let worker = append_single_fact(&worker_store, &meta, &NodeFact::RetryRequested, 1_000);
        tokio::pin!(worker);
        assert!(futures_util::poll!(worker.as_mut()).is_pending());
        stall.wait_until_arrived();
        let in_flight = open_fd_count();
        stall.release();
        worker.await.unwrap();
        let after = open_fd_count();

        // Then: 追記中・完了後とも fd 数が増えず、事実行が記録される
        assert_eq!(in_flight, before);
        assert_eq!(after, before);
        let records = read_tree_records(&store, "fd-single-tree").await.unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].meta.node_execution_id, "fd-single-node");
        assert_eq!(records[0].fact, NodeFact::RetryRequested);
    }

    #[tokio::test]
    pub async fn test_事実行追記_全追記が並行実行中でもopen_fd数が変わらず全行を記録する() {
        const APPEND_COUNT: usize = 16;

        if run_in_isolated_process(
            "parallel",
            "adaptor_gateway_workflow_fact_log::fd_invariance_tests::test_事実行追記_全追記が並行実行中でもopen_fd数が変わらず全行を記録する",
        ) {
            return;
        }

        // Given: 1本目を INSERT 直前で停止し、同時開始を待つ追記 worker
        let root = tempfile::TempDir::new().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            root.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        let stall = store.fault_injector().arm_node_event_append_stall();
        let mut workers = (0..APPEND_COUNT)
            .map(|index| {
                let store = Arc::clone(&store);
                Box::pin(async move {
                    let meta = test_fact_meta("fd-parallel-tree", &format!("node-{index}"));
                    append_single_fact(&store, &meta, &NodeFact::RetryRequested, index as i64).await
                })
            })
            .collect::<Vec<_>>();
        let before = open_fd_count();

        // When: 1本が writer に到達し、残りすべてが queue に滞留した状態で測る
        assert!(futures_util::poll!(workers[0].as_mut()).is_pending());
        stall.wait_until_arrived();
        for worker in &mut workers[1..] {
            assert!(futures_util::poll!(worker.as_mut()).is_pending());
        }
        wait_until_pending_request_count(&store, APPEND_COUNT - 1);
        let in_flight = open_fd_count();
        stall.release();
        for worker in workers {
            worker.await.unwrap();
        }
        let after = open_fd_count();

        // Then: 全 append の実行中・完了後とも fd 数が増えず、全行が記録される
        assert_eq!(in_flight, before);
        assert_eq!(after, before);
        let records = read_tree_records(&store, "fd-parallel-tree").await.unwrap();
        assert_eq!(records.len(), APPEND_COUNT);
        let mut node_execution_ids = records
            .iter()
            .map(|record| record.meta.node_execution_id.as_str())
            .collect::<Vec<_>>();
        node_execution_ids.sort_unstable();
        let mut expected = (0..APPEND_COUNT)
            .map(|index| format!("node-{index}"))
            .collect::<Vec<_>>();
        expected.sort_unstable();
        assert_eq!(node_execution_ids, expected);
    }

    #[cfg(unix)]
    #[tokio::test]
    pub async fn test_事実行追記_fd_soft_limit直下でもsession_attachedを記録する() {
        if run_in_isolated_process(
            "soft-limit",
            "adaptor_gateway_workflow_fact_log::fd_invariance_tests::test_事実行追記_fd_soft_limit直下でもsession_attachedを記録する",
        ) {
            return;
        }

        // Given: store の fd を確保済みで、soft limit に2個だけ余裕がある子プロセス
        let root = tempfile::TempDir::new().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            root.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        let warm_up_meta = test_fact_meta("fd-warm-up-tree", "fd-warm-up-node");
        append_single_fact(&store, &warm_up_meta, &NodeFact::RetryRequested, 1_000)
            .await
            .unwrap();
        let current_open_fd_count = open_fd_count();
        let _soft_limit = NoFileSoftLimitGuard::lower_to(current_open_fd_count + 2);
        let meta = test_fact_meta("fd-soft-limit-tree", "fd-soft-limit-node");
        let fact = NodeFact::SessionAttached(SessionAttachedFact {
            session_id: "fd-soft-limit-session".to_string(),
            provider_session_id: Some("fd-soft-limit-provider-session".to_string()),
            transcript_ref: Some("fd-soft-limit-transcript".to_string()),
            initial_instruction_admitted: true,
        });

        // When: fd soft limit 直下で session_attached を追記する
        append_single_fact(&store, &meta, &fact, 2_000)
            .await
            .unwrap();

        // Then: fd を追加取得せず追記でき、同じ事実行を既存 reader から読める
        let records = read_tree_records(&store, "fd-soft-limit-tree")
            .await
            .unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].meta.node_execution_id, "fd-soft-limit-node");
        assert_eq!(records[0].fact, fact);
    }
}

pub(crate) mod append_contract_tests {

    use super::*;
    use releashd::test_support::integration::persistence::NORMAL_LANE_MAX_BYTES;

    pub(crate) async fn read_raw_rows(
        store: &Arc<LocalEventStore>,
        tree_id: &str,
    ) -> Vec<releashd::test_support::integration::persistence::NodeEventRow> {
        let tree_id = tree_id.to_string();
        store
            .submit_query(move |connection| {
                releashd::test_support::integration::persistence::read_tree(connection, &tree_id)
                    .map_err(|_| LocalEventQueryError::InvalidRequest)
            })
            .await
            .unwrap()
    }

    #[tokio::test]
    pub async fn test_事実行追記_asyncで記録され結果が返る() {
        // Given: async で利用する file-backed store と単独の事実
        let root = tempfile::TempDir::new().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            root.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        let meta = test_fact_meta("sync-context-tree", "sync-context-node");

        // When: 事実行を追記する
        let result = append_single_fact(&store, &meta, &NodeFact::RetryRequested, 1_000).await;

        // Then: 結果が返り、事実行が記録される
        assert_eq!(result, Ok(()));
        let records = read_tree_records(&store, "sync-context-tree")
            .await
            .unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].fact, NodeFact::RetryRequested);
    }

    #[tokio::test(flavor = "current_thread")]
    pub async fn test_事実行追記_async_runtime上でpanicせず記録され結果が返る() {
        // Given: current-thread tokio runtime 上で利用する file-backed store と単独の事実
        let root = tempfile::TempDir::new().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            root.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        let meta = test_fact_meta("async-context-tree", "async-context-node");

        // When: runtime worker 上から async append を呼ぶ
        let result = append_single_fact(&store, &meta, &NodeFact::ResumeRequested, 2_000).await;

        // Then: 呼び出しが停止せず結果が返り、事実行が記録される
        assert_eq!(result, Ok(()));
        let records = read_tree_records(&store, "async-context-tree")
            .await
            .unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].fact, NodeFact::ResumeRequested);
    }

    #[tokio::test]
    pub async fn test_事実行追記_同一nodeの内容とseqが入力順に記録される() {
        // Given: 同一 node に順に発生した、全 field を同定できる3つの事実行
        let root = tempfile::TempDir::new().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            root.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        let meta = NodeFactMeta {
            tree_id: "ordering-tree".to_string(),
            node_execution_id: node_id("ordering-node"),
            parent_id: Some(node_id("ordering-parent")),
            node_name: "worker".to_string(),
            kind: NodeKindName::Session,
            attempt: 2,
        };
        let facts = [
            NodeFact::SessionAttached(SessionAttachedFact {
                session_id: "session-1".to_string(),
                provider_session_id: Some("provider-session-1".to_string()),
                transcript_ref: Some("transcript-1".to_string()),
                initial_instruction_admitted: true,
            }),
            NodeFact::RetryRequested,
            NodeFact::ResumeRequested,
        ];
        let rows = facts
            .iter()
            .enumerate()
            .map(|(index, fact)| pending_single_fact(&meta, fact, 1_000 + index as i64))
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let expected = rows.clone();

        // When: 3行を1行ずつ async append する
        append_pending_rows(&store, rows).await.unwrap();

        // Then: NewNodeEventRow の全 field・timestamp・払い出し seq が入力順と一致する
        let stored = read_raw_rows(&store, "ordering-tree").await;
        assert_eq!(stored.len(), expected.len());
        for (index, (stored, expected)) in stored.iter().zip(expected.iter()).enumerate() {
            assert_eq!(stored.tree_id, expected.row.tree_id);
            assert_eq!(stored.seq, index as i64 + 1);
            assert_eq!(stored.node_execution_id, expected.row.node_execution_id);
            assert_eq!(stored.parent_id, expected.row.parent_id);
            assert_eq!(stored.node_name, expected.row.node_name);
            assert_eq!(stored.kind, expected.row.kind);
            assert_eq!(stored.attempt, expected.row.attempt);
            assert_eq!(stored.event_type, expected.row.event_type);
            assert_eq!(stored.session_id, expected.row.session_id);
            assert_eq!(stored.detail, expected.row.detail);
            assert_eq!(stored.timestamp_ms, expected.timestamp_ms);
        }
    }

    #[tokio::test]
    pub async fn test_事実行追記_利用不能な追記先の失敗が呼び出し元へ返る() {
        // Given: write queue が閉じた store
        let root = tempfile::TempDir::new().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            root.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        store.close_write_queue_for_tests();
        let meta = test_fact_meta("unavailable-tree", "unavailable-node");

        // When: 事実行を追記する
        let error = append_single_fact(&store, &meta, &NodeFact::ExecutionCompleted, 1_000)
            .await
            .unwrap_err();

        // Then: 失敗が握りつぶされず呼び出し元へ返り、行は記録されない
        assert_eq!(
            error,
            releashd::test_support::integration::workflow::WorkflowError::Technical(releashd::test_support::integration::workflow::WorkflowTechnicalFailure::Store(releashd::test_support::integration::platform::StorageFailure::from(
                    releashd::test_support::integration::platform::CommitBatchError::AppendOutcomeUnknown
                )
                .with_message("node fact append failed: node event write outcome is unknown")))
        );
        assert!(read_raw_rows(&store, "unavailable-tree").await.is_empty());
    }

    #[tokio::test]
    pub async fn test_事実行追記_複数行の途中失敗で前の行だけが記録される() {
        // Given: 正常行、batch 容量を超える行、未投入で終わる正常行の順の入力
        let root = tempfile::TempDir::new().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            root.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        let before_meta = test_fact_meta("partial-tree", "before-failure");
        let after_meta = test_fact_meta("partial-tree", "after-failure");
        let before = pending_single_fact(&before_meta, &NodeFact::RetryRequested, 1_000).unwrap();
        let failed = PendingFactRow {
            row: NewNodeEventRow {
                tree_id: "partial-tree".to_string(),
                node_execution_id: "failed-row".to_string(),
                parent_id: None,
                node_name: "main".to_string(),
                kind: "session".to_string(),
                attempt: 1,
                event_type: "retry_requested".to_string(),
                session_id: None,
                detail: "x".repeat(NORMAL_LANE_MAX_BYTES),
            },
            timestamp_ms: 2_000,
        };
        let after = pending_single_fact(&after_meta, &NodeFact::ResumeRequested, 3_000).unwrap();

        // When: 3行を順に追記する
        let error = append_pending_rows(&store, vec![before, failed, after])
            .await
            .unwrap_err();

        // Then: 容量拒否が返り、成功済みの1行だけが durable のまま残る
        assert_eq!(
            error,
            releashd::test_support::integration::workflow::WorkflowError::Technical(releashd::test_support::integration::workflow::WorkflowTechnicalFailure::Store(releashd::test_support::integration::platform::StorageFailure::from(
                    releashd::test_support::integration::platform::CommitBatchError::CapacityExceeded
                )
                .with_message("node fact append failed: batch capacity exceeded")))
        );
        let stored = read_raw_rows(&store, "partial-tree").await;
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].seq, 1);
        assert_eq!(stored[0].node_execution_id, "before-failure");
    }
}

pub(crate) mod reconciliation_tests {
    use super::*;
    use releashd::test_support::integration::sessions::AgentSession;
    use releashd::test_support::integration::sessions::AgentSessionRepository;
    use releashd::test_support::integration::sessions::AgentSessionTreeLocation;
    use releashd::test_support::integration::sessions::LocalAgentSessionRepository;
    use releashd::test_support::integration::workflow::NodeExecutionStatus as RuntimeNodeExecutionStatus;
    use releashd::test_support::integration::workflow::RuntimeExecutionState;
    use releashd::test_support::integration::workspace::SqliteWorkspaceTreeRepository;
    use releashd::test_support::integration::workspace::WorkspaceIdentity;
    use releashd::test_support::integration::workspace::WorkspaceNodeStatusClassification;
    use releashd::test_support::integration::workspace::WorkspaceTreeRepository;

    fn open_store() -> (tempfile::TempDir, std::sync::Arc<LocalEventStore>) {
        let root = tempfile::TempDir::new().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            root.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        (root, store)
    }

    use releashd::test_support::integration::persistence::{
        StoreLayout, MAX_BATCH_DECODED_BYTES, MAX_BATCH_EVENTS,
    };
    use releashd::test_support::integration::workflow::{
        self as wf, ExecutionTreeArchiveRepository, ExecutionTreeRepository,
    };

    async fn start_review(
        store: &Arc<LocalEventStore>,
        dir: &std::path::Path,
    ) -> Result<wf::ExecutionTreeId, wf::WorkflowError> {
        let workflow = wf::parse_workflow_yaml("name: review\ndescription: test\nnodes:\n  main: {session: {provider: codex, facets: {instruction: review.md}}}").unwrap();
        let origins = wf::DefinitionOrigins::new(
            wf::WorkflowDirectory::new(dir.to_owned()),
            wf::builtin_directory(),
        );
        let tree =
            wf::persist_started_workflow_from(store, workflow, "/repo", "/repo".into(), &origins)
                .await?;
        Ok(wf::ExecutionTreeId::new(&tree.id).unwrap())
    }

    async fn start_parallel_review(
        store: &Arc<LocalEventStore>,
        dir: &std::path::Path,
    ) -> Result<(), wf::WorkflowError> {
        let workflow = wf::parse_workflow_yaml(
            "name: review
description: test
nodes:
  main: {fanout: {children: [one, two]}}
  one: {session: {provider: codex, facets: {instruction: one.md}}}
  two: {session: {provider: codex, facets: {instruction: two.md}}}",
        )
        .unwrap();
        let origins = wf::DefinitionOrigins::new(
            wf::WorkflowDirectory::new(dir.to_owned()),
            wf::builtin_directory(),
        );
        wf::persist_started_workflow_from(store, workflow, "/repo", "/repo".into(), &origins)
            .await
            .map(|_| ())
    }

    async fn stored_launch(
        repository: &wf::ExecutionTreeFactRepository,
        id: &wf::ExecutionTreeId,
    ) -> wf::NodeSessionLaunch {
        let (tree, _) = repository.find(id).await.unwrap().unwrap();
        assert!(tree.is_active());
        assert!(tree.archive_record().is_none());
        let leaf = tree.leaf_start_for(&tree.node_executions[0].id).unwrap();
        let Some(wf::LeafLaunch::Session(candidate)) = tree.leaf_launch(&leaf).unwrap() else {
            panic!("expected review session")
        };
        repository
            .find_started_facets(&tree)
            .await
            .unwrap()
            .session_leaf_launch(&candidate)
            .unwrap()
    }

    #[tokio::test]
    async fn test_facetの固定_編集後の実行と削除後に復元した実行で開始時の本文を使い分ける() {
        // Given
        let (dir, store) = open_store();
        let archives = wf::ExecutionTreeArchiveFactRepository::new(store.clone());
        let path = dir.path().join("review.md");
        std::fs::write(&path, "before edit").unwrap();
        let first = start_review(&store, dir.path()).await.unwrap();
        archives
            .archive(&first, wf::current_timestamp())
            .await
            .unwrap();

        // When
        std::fs::write(&path, "after edit").unwrap();
        let second = start_review(&store, dir.path()).await.unwrap();
        std::fs::remove_file(&path).unwrap();
        archives
            .restore(&first, wf::current_timestamp())
            .await
            .unwrap();

        // Then
        let repository = wf::ExecutionTreeFactRepository::new(Some(store));
        assert!(stored_launch(&repository, &second)
            .await
            .initial_instruction()
            .starts_with("after edit\n"));
        assert!(stored_launch(&repository, &first)
            .await
            .initial_instruction()
            .starts_with("before edit\n"));
    }

    #[tokio::test]
    async fn test_実行開始_開始事実と本文の合計が上限を超えると何も記録しない() {
        use releashd::test_support::integration::transport::ConnectFailure;
        for size in [MAX_BATCH_DECODED_BYTES + 1, MAX_BATCH_DECODED_BYTES - 1] {
            // Given
            let (dir, store) = open_store();
            std::fs::write(dir.path().join("review.md"), "a".repeat(size)).unwrap();
            let db =
                rusqlite::Connection::open(StoreLayout::new(dir.path()).database_path()).unwrap();
            // When
            let error = start_review(&store, dir.path()).await.unwrap_err();
            // Then
            assert_eq!(
                error.connect_code(),
                connectrpc::ErrorCode::ResourceExhausted
            );
            assert_eq!(db.query_row("SELECT (SELECT count(*) FROM node_events), (SELECT count(*) FROM started_facets)", [], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))).unwrap(), (0, 0));
        }
    }

    #[tokio::test]
    async fn test_実行開始_各本文が上限内でも合計が上限を超えると何も記録しない() {
        use releashd::test_support::integration::transport::ConnectFailure;
        // Given
        let (dir, store) = open_store();
        for (path, text) in [("one.md", "a"), ("two.md", "b")] {
            std::fs::write(dir.path().join(path), text.repeat(9 * 1024 * 1024)).unwrap();
        }
        let db = rusqlite::Connection::open(StoreLayout::new(dir.path()).database_path()).unwrap();
        // When
        let error = start_parallel_review(&store, dir.path()).await.unwrap_err();
        // Then
        assert_eq!(
            error.connect_code(),
            connectrpc::ErrorCode::ResourceExhausted
        );
        assert_eq!(
            db.query_row(
                "SELECT (SELECT count(*) FROM node_events), (SELECT count(*) FROM started_facets)",
                [],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
            )
            .unwrap(),
            (0, 0)
        );
    }

    #[tokio::test]
    async fn test_実行開始_待機中の本文を含めて通常車線の容量を超える後続要求を拒否する() {
        use releashd::test_support::integration::persistence::{WriteJob, NORMAL_LANE_MAX_BYTES};
        // Given
        let (dir, store) = open_store();
        let body_bytes = 1024 * 1024;
        std::fs::write(dir.path().join("review.md"), "a".repeat(body_bytes)).unwrap();
        let stall = store.fault_injector().arm_node_event_append_stall();
        let first = {
            let store = store.clone();
            let path = dir.path().to_owned();
            tokio::spawn(async move { start_review(&store, &path).await })
        };
        let stall = tokio::task::spawn_blocking(move || {
            stall.wait_until_arrived();
            stall
        })
        .await
        .unwrap();
        let second = start_review(&store, dir.path());
        tokio::pin!(second);
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while store.pending_write_request_count() == 0 {
                assert!(futures_util::poll!(&mut second).is_pending());
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        // When
        let result = store.test_queue().admit(WriteJob {
            critical: false,
            bytes: NORMAL_LANE_MAX_BYTES - body_bytes / 2,
            run: Box::new(|_| {}),
        });
        stall.release();
        // Then
        assert!(result.is_err());
        first.await.unwrap().unwrap();
        second.await.unwrap();
    }

    #[tokio::test]
    async fn test_実行開始_受付後に呼び出しを中断しても事実と本文を記録する() {
        // Given
        let (dir, store) = open_store();
        std::fs::write(dir.path().join("review.md"), "saved").unwrap();
        let stall = store.fault_injector().arm_node_event_append_stall();
        let first = {
            let store = store.clone();
            let path = dir.path().to_owned();
            tokio::spawn(async move { start_review(&store, &path).await })
        };
        let stall = tokio::task::spawn_blocking(move || {
            stall.wait_until_arrived();
            stall
        })
        .await
        .unwrap();
        let second = {
            let store = store.clone();
            let path = dir.path().to_owned();
            tokio::spawn(async move { start_review(&store, &path).await })
        };
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while store.pending_write_request_count() == 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        // When
        second.abort();
        assert!(second.await.unwrap_err().is_cancelled());
        stall.release();
        first.await.unwrap().unwrap();
        start_review(&store, dir.path()).await.unwrap();
        // Then
        let db = rusqlite::Connection::open(StoreLayout::new(dir.path()).database_path()).unwrap();
        assert_eq!(db.query_row("SELECT count(*) FROM started_facets JOIN node_events USING(tree_id) WHERE seq = 1 AND body = 'saved'", [], |r| r.get::<_, i64>(0)).unwrap(), 3);
    }

    #[tokio::test]
    async fn test_実行開始_開始事実のサイズ超過をキュー投入前に容量不足として拒否する() {
        use releashd::test_support::integration::transport::ConnectFailure;
        // Given
        let (dir, store) = open_store();
        let mut workflow = wf::parse_workflow_yaml(
            "name: large\ndescription: test\nnodes:\n  main: {command: echo}",
        )
        .unwrap();
        let wf::NodeKind::Command(spec) = &mut workflow.nodes[0].kind else {
            unreachable!()
        };
        spec.command = "x".repeat(MAX_BATCH_DECODED_BYTES);
        let origins = wf::DefinitionOrigins::new(
            wf::WorkflowDirectory::new(dir.path().to_owned()),
            wf::builtin_directory(),
        );
        store.close_write_queue_for_tests();

        // When
        let result =
            wf::persist_started_workflow_from(&store, workflow, "/repo", "/repo".into(), &origins)
                .await;

        // Then
        assert_eq!(
            result.unwrap_err().connect_code(),
            connectrpc::ErrorCode::ResourceExhausted
        );
    }

    #[tokio::test]
    async fn test_実行開始_fanoutの事実の合計が追記の上限を超えても全件記録する() {
        for (count, description_bytes) in [
            (MAX_BATCH_EVENTS - 1, 4),
            (MAX_BATCH_EVENTS - 2, MAX_BATCH_DECODED_BYTES - 512 * 1024),
            (MAX_BATCH_EVENTS - 1, MAX_BATCH_DECODED_BYTES - 512 * 1024),
        ] {
            // Given
            let (_dir, store) = open_store();
            let items = vec!["item"; count].join(", ");
            let mut workflow = wf::parse_workflow_yaml(&format!(
                "name: many\ndescription: test\nnodes:\n  main: {{fanout: {{items: [{items}], children: [work]}}}}\n  work: {{input: [item], command: echo}}"
            )).unwrap();
            workflow.description = "x".repeat(description_bytes);
            // When
            let tree =
                wf::persist_started_workflow(&store, workflow, "/repo", "/repo".into()).await;
            // Then
            let records = read_tree_records(&store, &tree.id).await.unwrap();
            assert_eq!(records.len(), count + 2);
            assert_eq!(
                records
                    .iter()
                    .filter(|record| matches!(record.fact, NodeFact::Started(_)))
                    .count(),
                count + 1
            );
        }
    }

    #[tokio::test]
    async fn test_実行開始_即時完了の件数超過で先頭の事実と本文だけが残る() {
        use releashd::test_support::integration::transport::ConnectFailure;
        // Given
        let (dir, store) = open_store();
        std::fs::write(dir.path().join("review.md"), "review").unwrap();
        let items = vec!["item"; MAX_BATCH_EVENTS].join(", ");
        let workflow = wf::parse_workflow_yaml(&format!(
            "name: many\ndescription: test\nnodes:\n  main: {{fanout: {{items: [{items}], children: [empty]}}}}\n  empty: {{input: [item], fanout: {{items: [], children: [work]}}}}\n  work: {{input: [item], session: {{provider: codex, facets: {{instruction: review.md}}}}}}"
        )).unwrap();
        let origins = wf::DefinitionOrigins::new(
            wf::WorkflowDirectory::new(dir.path().to_owned()),
            wf::builtin_directory(),
        );
        let db = rusqlite::Connection::open(StoreLayout::new(dir.path()).database_path()).unwrap();
        // When
        let result =
            wf::persist_started_workflow_from(&store, workflow, "/repo", "/repo".into(), &origins)
                .await;

        // Then
        assert_eq!(
            result.unwrap_err().connect_code(),
            connectrpc::ErrorCode::ResourceExhausted
        );
        assert_eq!(
            db.query_row("SELECT count(*) FROM node_events", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
        let body: String = db
            .query_row(
                "SELECT body FROM started_facets JOIN node_events USING(tree_id)
             WHERE seq = 1 AND path = 'review.md'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(body, "review");
    }

    #[tokio::test]
    async fn test_実行開始_即時完了の記録が失敗すると先頭の事実と本文だけが残る() {
        // Given
        let (dir, store) = open_store();
        std::fs::write(dir.path().join("review.md"), "review").unwrap();
        let workflow = wf::parse_workflow_yaml(
            "name: review\ndescription: test\nnodes:\n  main: {fanout: {items: [], children: [work]}}\n  work: {input: [item], session: {provider: codex, facets: {instruction: review.md}}}",
        ).unwrap();
        let origins = wf::DefinitionOrigins::new(
            wf::WorkflowDirectory::new(dir.path().to_owned()),
            wf::builtin_directory(),
        );
        let db = rusqlite::Connection::open(StoreLayout::new(dir.path()).database_path()).unwrap();
        db.execute_batch(
            "CREATE TRIGGER fail_completion BEFORE INSERT ON node_events
             WHEN NEW.event_type = 'execution_completed' AND NEW.seq > 2
             BEGIN SELECT RAISE(ABORT, 'completion failure'); END;",
        )
        .unwrap();

        // When
        let result =
            wf::persist_started_workflow_from(&store, workflow, "/repo", "/repo".into(), &origins)
                .await;

        // Then
        assert!(matches!(result, Err(wf::WorkflowError::Technical(_))));
        assert_eq!(
            db.query_row("SELECT count(*) FROM node_events", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
        assert_eq!(
            db.query_row(
                "SELECT body FROM started_facets JOIN node_events USING(tree_id)
             WHERE seq = 1 AND path = 'review.md'",
                [],
                |row| row.get::<_, String>(0),
            )
            .unwrap(),
            "review"
        );
    }

    #[tokio::test]
    async fn test_実行開始_後続の追記が失敗しても開始事実と本文は残る() {
        // Given
        let (dir, store) = open_store();
        std::fs::write(dir.path().join("review.md"), "review").unwrap();
        let db = rusqlite::Connection::open(StoreLayout::new(dir.path()).database_path()).unwrap();
        db.execute_batch("CREATE TRIGGER fail_child BEFORE INSERT ON node_events WHEN NEW.seq = 2 BEGIN SELECT RAISE(ABORT, 'child failure'); END;").unwrap();
        let workflow = wf::parse_workflow_yaml("name: review\ndescription: test\nnodes:\n  main: {fanout: {children: [work]}}\n  work: {session: {provider: codex, facets: {instruction: review.md}}}").unwrap();
        let origins = wf::DefinitionOrigins::new(
            wf::WorkflowDirectory::new(dir.path().to_owned()),
            wf::builtin_directory(),
        );
        // When
        let result =
            wf::persist_started_workflow_from(&store, workflow, "/repo", "/repo".into(), &origins)
                .await;
        // Then
        assert!(matches!(result, Err(wf::WorkflowError::Technical(_))));
        assert_eq!(db.query_row("SELECT count(*) FROM node_events JOIN started_facets USING(tree_id) WHERE seq = 1 AND body = 'review'", [], |row| row.get::<_, i64>(0)).unwrap(), 1);
    }

    #[tokio::test]
    async fn test_実行開始_二つ目の子の追記が失敗しても最初の子までの事実と全本文が残る() {
        // Given
        let (dir, store) = open_store();
        std::fs::write(dir.path().join("one.md"), "first").unwrap();
        std::fs::write(dir.path().join("two.md"), "second").unwrap();
        let db = rusqlite::Connection::open(StoreLayout::new(dir.path()).database_path()).unwrap();
        db.execute_batch(
            "CREATE TRIGGER fail_second_child BEFORE INSERT ON node_events
             WHEN NEW.seq = 3 BEGIN SELECT RAISE(ABORT, 'second child failure'); END;",
        )
        .unwrap();
        // When
        let result = start_parallel_review(&store, dir.path()).await;
        // Then
        assert!(matches!(result, Err(wf::WorkflowError::Technical(_))));
        let events = db
            .prepare("SELECT seq, node_name FROM node_events ORDER BY seq")
            .unwrap()
            .query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(events, [(1, "main".to_owned()), (2, "one".to_owned())]);
        let facets = db
            .prepare("SELECT path, body FROM started_facets ORDER BY path")
            .unwrap()
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(
            facets,
            [
                ("one.md".to_owned(), "first".to_owned()),
                ("two.md".to_owned(), "second".to_owned())
            ]
        );
    }

    #[tokio::test]
    async fn test_facetの固定_旧定義の木だけを読み込めない実行としてアーカイブできる() {
        // Given
        let (dir, store) = open_store();
        std::fs::write(dir.path().join("review.md"), "current").unwrap();
        let old = start_review(&store, dir.path()).await.unwrap();
        let current = start_review(&store, dir.path()).await.unwrap();
        let db = rusqlite::Connection::open(StoreLayout::new(dir.path()).database_path()).unwrap();
        db.execute("UPDATE node_events SET detail = json_remove(detail, '$.root.definition.facets_fixed') WHERE tree_id = ?1 AND seq = 1", [old.as_str()]).unwrap();
        db.execute(
            "DELETE FROM started_facets WHERE tree_id = ?1",
            [old.as_str()],
        )
        .unwrap();

        // When
        let repository = wf::ExecutionTreeFactRepository::new(Some(store.clone()));
        let (restored, _) = repository.find(&old).await.unwrap().unwrap();
        let launch = stored_launch(&repository, &current).await;

        // Then
        assert!(matches!(
            restored.unreadable_reason(),
            Some(wf::UnreadableReason::DefinitionUnreadable { .. })
        ));
        assert!(launch.initial_instruction().starts_with("current\n"));
        // When
        wf::ExecutionTreeArchiveFactRepository::new(store)
            .archive(&old, wf::current_timestamp())
            .await
            .unwrap();
        // Then
        assert!(repository
            .find(&old)
            .await
            .unwrap()
            .unwrap()
            .0
            .archive_record()
            .is_some());
    }

    #[tokio::test]
    async fn test_facetの固定_本文の記録に失敗すると開始の事実も残らない() {
        // Given
        let (dir, store) = open_store();
        std::fs::write(dir.path().join("review.md"), "review").unwrap();
        let db = rusqlite::Connection::open(StoreLayout::new(dir.path()).database_path()).unwrap();
        db.execute_batch("CREATE TRIGGER fail_facets BEFORE INSERT ON started_facets BEGIN SELECT RAISE(ABORT, 'facet failure'); END;").unwrap();

        // When
        let result = start_review(&store, dir.path()).await;

        // Then
        assert!(matches!(result, Err(wf::WorkflowError::Technical(_))));
        assert_eq!(
            db.query_row("SELECT count(*) FROM node_events", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }

    fn test_id_source() -> impl FnMut() -> String {
        let mut counter = 0usize;
        move || {
            counter += 1;
            format!("reconciled-{counter}")
        }
    }

    #[tokio::test]
    pub async fn test_復旧_起動失敗済みleafは再起動せず起動済みprocessの喪失も記録しない() {
        // Given
        let (_root, store) = open_store();
        append_canonical_events(
            &store,
            &[
                node_started("main-exec", "main", NodeKindName::Sequence, None, 1.0),
                node_started(
                    "a-exec",
                    "a",
                    NodeKindName::Session,
                    Some(ExecutionParentRef::sequence_child(node_id("main-exec"))),
                    1.0,
                ),
                sequence_fact(
                    "a-exec",
                    "a",
                    NodeKindName::Session,
                    2.0,
                    NodeFact::RuntimeFailureObserved(RuntimeFailureObservedFact {
                        reason: "prepare failed".into(),
                        failure_kind: NodeExecutionFailureKind::InfrastructureCrash,
                    }),
                ),
            ],
        )
        .await
        .unwrap();
        // When
        let recovered = reconcile_stored_tree_for_test(&store, TREE, 3.0, test_id_source())
            .await
            .unwrap()
            .unwrap();
        // Then
        assert!(recovered.1.is_empty());
        assert_eq!(
            recovered
                .0
                .node_execution(&node_id("a-exec"))
                .unwrap()
                .status,
            RuntimeNodeExecutionStatus::Running
        );
        assert!(!read_tree_records(&store, TREE)
            .await
            .unwrap()
            .iter()
            .any(|record| matches!(record.fact, NodeFact::ProcessExited(_))));
        // Given
        append_canonical_events(
            &store,
            &[sequence_fact(
                "a-exec",
                "a",
                NodeKindName::Session,
                4.0,
                NodeFact::SessionAttached(SessionAttachedFact {
                    session_id: "agent".into(),
                    provider_session_id: None,
                    transcript_ref: None,
                    initial_instruction_admitted: false,
                }),
            )],
        )
        .await
        .unwrap();
        // When
        let recovered = reconcile_stored_tree_for_test(&store, TREE, 5.0, test_id_source())
            .await
            .unwrap()
            .unwrap();
        // Then
        assert!(recovered.1.is_empty());
        let records = read_tree_records(&store, TREE).await.unwrap();
        assert_eq!(
            records
                .iter()
                .filter(|record| matches!(record.fact, NodeFact::ProcessExited(_)))
                .count(),
            0
        );
    }

    async fn row_count(store: &std::sync::Arc<LocalEventStore>) -> usize {
        read_tree_records(store, TREE).await.unwrap().len()
    }

    #[tokio::test]
    pub async fn test_session起動由来の完了済みnodeはstop事実後のreconcileでもidleを維持する() {
        // Given
        let (_root, store) = open_store();
        let session_id = "agent-session-00000000000000000000000000000001";
        LocalAgentSessionRepository::new(store.clone())
            .create(
                AgentSession::create(
                    session_id,
                    WorkspaceIdentity::new("/repo"),
                    "/repo",
                    releashd::test_support::integration::providers::ProviderKind::Codex,
                    Default::default(),
                    AgentSessionTreeLocation::session_tree_root(session_id).unwrap(),
                )
                .unwrap(),
                "create-restart-session",
            )
            .await
            .unwrap();
        append_canonical_events(
            &store,
            &[PendingNodeFact {
                meta: read_tree_records(&store, session_id).await.unwrap()[0]
                    .meta
                    .clone(),
                timestamp: 2.0,
                fact: NodeFact::StopReceived(StopReceivedFact {
                    result_summary: None,
                    token_usage: None,
                }),
            }],
        )
        .await
        .unwrap();
        assert!(!read_tree_records(&store, session_id)
            .await
            .unwrap()
            .iter()
            .any(|record| matches!(record.fact, NodeFact::ProcessExited(_))));

        let new_id = test_id_source();
        // When
        let reconciliation = reconcile_stored_tree_for_test(&store, session_id, 10.0, new_id)
            .await
            .unwrap()
            .unwrap();

        // Then
        assert!(reconciliation.1.is_empty());
        assert_eq!(
            reconciliation
                .0
                .node_execution(&node_id(session_id))
                .unwrap()
                .completion_signals,
            releashd::test_support::integration::workflow::NodeCompletionSignalState::Pending
        );
        assert!(!read_tree_records(&store, session_id)
            .await
            .unwrap()
            .iter()
            .any(|record| matches!(record.fact, NodeFact::ProcessExited(_))));
        let node = SqliteWorkspaceTreeRepository::new(
            store,
            std::sync::Arc::new(FailureRecordStore::default()),
        )
        .load_node(&WorkspaceIdentity::new("/repo"), session_id)
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            node.status_classification,
            WorkspaceNodeStatusClassification::Idle
        );
    }

    /// ISSUE 受け入れ基準: 任意の時点で kill しても、再起動後の reconciliation が
    /// 未実行の行動を検出して継続し、行動の二重実行が起きない。
    /// kill 点: 子の完了導出（stop 事実）と次の子の started の間。
    #[tokio::test]
    pub async fn test_再入_完了と次の開始の間でkillされた前進を検出して継続する() {
        let (_root, store) = open_store();
        // Given: a の完了二信号まで（次の run の started が無い = kill 点）
        append_canonical_events(
            &store,
            &[
                node_started("main-exec", "main", NodeKindName::Sequence, None, 1.0),
                node_started(
                    "a-exec",
                    "a",
                    NodeKindName::Session,
                    Some(ExecutionParentRef::sequence_child(node_id("main-exec"))),
                    1.0,
                ),
                sequence_fact(
                    "a-exec",
                    "a",
                    NodeKindName::Session,
                    2.0,
                    NodeFact::SubmitReceived(SubmitReceivedFact { request_id: None }),
                ),
                sequence_fact(
                    "a-exec",
                    "a",
                    NodeKindName::Session,
                    3.0,
                    NodeFact::StopReceived(StopReceivedFact {
                        result_summary: None,
                        token_usage: None,
                    }),
                ),
            ],
        )
        .await
        .unwrap();
        let before = row_count(&store).await;

        // When: reconciliation パスを実行する
        let new_id = test_id_source();
        let outcome = reconcile_stored_tree_for_test(&store, TREE, 10.0, new_id)
            .await
            .unwrap()
            .unwrap();

        // Then: 次の子（run command）の started が追記され、起動対象として返る
        assert_eq!(outcome.1.len(), 1);
        assert_eq!(outcome.1[0].node_name(), "run");
        let records = read_tree_records(&store, TREE).await.unwrap();
        assert_eq!(records.len(), before + 1);
        let last = records.last().unwrap();
        assert_eq!(
            releashd::test_support::integration::workflow::event_type(&last.fact),
            "started"
        );
        assert_eq!(last.meta.node_name, "run");

        // Then: started だけが永続化された kill 点では同じ leaf を再び起動対象に返し、
        // started を重複して追記しない。
        let new_id = test_id_source();
        let second = reconcile_stored_tree_for_test(&store, TREE, 11.0, new_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(second.1, outcome.1);
        let started_rows =
            |records: &[releashd::test_support::integration::workflow::NodeFactRecord]| {
                records
                    .iter()
                    .filter(|record| {
                        releashd::test_support::integration::workflow::event_type(&record.fact)
                            == "started"
                    })
                    .count()
            };
        let after_second = read_tree_records(&store, TREE).await.unwrap();
        assert_eq!(after_second.len(), records.len());
        assert_eq!(started_rows(&after_second), started_rows(&records));

        // spawn 済みなら、次回起動でも喪失を追記せず再起動しない。
        append_canonical_events(
            &store,
            &[sequence_fact(
                outcome.1[0].node_execution_id().as_str(),
                "run",
                NodeKindName::Command,
                11.5,
                NodeFact::CommandSpawned(CommandSpawnedFact {
                    display_command: "true".into(),
                    shell: None,
                    cwd: None,
                }),
            )],
        )
        .await
        .unwrap();
        let new_id = test_id_source();
        let third = reconcile_stored_tree_for_test(&store, TREE, 12.0, new_id)
            .await
            .unwrap()
            .unwrap();
        assert!(third.1.is_empty());
        let after_third = read_tree_records(&store, TREE).await.unwrap();
        assert_eq!(
            releashd::test_support::integration::workflow::event_type(
                &after_third.last().unwrap().fact
            ),
            "command_spawned"
        );

        // 以後の読み取りでも記録は変わらない。
        let count_after_third = after_third.len();
        let new_id = test_id_source();
        reconcile_stored_tree_for_test(&store, TREE, 13.0, new_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row_count(&store).await, count_after_third);
    }

    /// kill 点: 合成子の started と実効 entry の子の started の間。
    #[tokio::test]
    pub async fn test_再入_entry未開始のsequenceに実効entryの開始を補完する() {
        let (_root, store) = open_store();
        append_canonical_events(
            &store,
            &[node_started(
                "main-exec",
                "main",
                NodeKindName::Sequence,
                None,
                1.0,
            )],
        )
        .await
        .unwrap();

        let new_id = test_id_source();
        let outcome = reconcile_stored_tree_for_test(&store, TREE, 10.0, new_id)
            .await
            .unwrap()
            .unwrap();

        // Then: entry の子 a が開始される
        assert_eq!(outcome.1.len(), 1);
        assert_eq!(outcome.1[0].node_name(), "a");
        let records = read_tree_records(&store, TREE).await.unwrap();
        assert_eq!(records.last().unwrap().meta.node_name, "a");

        // provider lifecycle の準備は node_events 上の外部実行成立事実ではない。
        // attach 前に kill された場合、2周目も同じ leaf を返し、started は増やさない。
        let before_second = read_tree_records(&store, TREE).await.unwrap();
        let expected_record_count = before_second.len();
        let started_count = before_second
            .iter()
            .filter(|record| {
                releashd::test_support::integration::workflow::event_type(&record.fact) == "started"
            })
            .count();
        let new_id = test_id_source();
        let second = reconcile_stored_tree_for_test(&store, TREE, 11.0, new_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(second.1, outcome.1);
        let after_second = read_tree_records(&store, TREE).await.unwrap();
        assert_eq!(after_second.len(), expected_record_count);
        assert_eq!(
            after_second
                .iter()
                .filter(
                    |record| releashd::test_support::integration::workflow::event_type(
                        &record.fact
                    ) == "started"
                )
                .count(),
            started_count
        );

        append_canonical_events(
            &store,
            &[sequence_fact(
                outcome.1[0].node_execution_id().as_str(),
                "a",
                NodeKindName::Session,
                11.5,
                NodeFact::SessionAttached(SessionAttachedFact {
                    session_id: "session-1".to_string(),
                    provider_session_id: None,
                    transcript_ref: None,
                    initial_instruction_admitted: false,
                }),
            )],
        )
        .await
        .unwrap();
        let new_id = test_id_source();
        let third = reconcile_stored_tree_for_test(&store, TREE, 12.0, new_id)
            .await
            .unwrap()
            .unwrap();
        assert!(third.1.is_empty());
        let after_third = read_tree_records(&store, TREE).await.unwrap();
        assert_eq!(
            releashd::test_support::integration::workflow::event_type(
                &after_third.last().unwrap().fact
            ),
            "session_attached"
        );

        let count_after_third = after_third.len();
        let new_id = test_id_source();
        reconcile_stored_tree_for_test(&store, TREE, 13.0, new_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row_count(&store).await, count_after_third);
    }

    /// kill 点: 実行中プロセスごと落ちた場合。記録と Running を維持する。
    #[tokio::test]
    pub async fn test_再入_実行中プロセスの喪失を追記せずrunningを維持する() {
        let (_root, store) = open_store();
        append_canonical_events(
            &store,
            &[
                node_started("main-exec", "main", NodeKindName::Sequence, None, 1.0),
                node_started(
                    "a-exec",
                    "a",
                    NodeKindName::Session,
                    Some(ExecutionParentRef::sequence_child(node_id("main-exec"))),
                    1.0,
                ),
                sequence_fact(
                    "a-exec",
                    "a",
                    NodeKindName::Session,
                    2.0,
                    NodeFact::SessionAttached(SessionAttachedFact {
                        session_id: "session-1".to_string(),
                        provider_session_id: None,
                        transcript_ref: None,
                        initial_instruction_admitted: false,
                    }),
                ),
            ],
        )
        .await
        .unwrap();

        let new_id = test_id_source();
        let outcome = reconcile_stored_tree_for_test(&store, TREE, 10.0, new_id)
            .await
            .unwrap()
            .unwrap();

        // Then: 起動時にはプロセス喪失を記録せず、node と木は Running
        assert!(outcome.1.is_empty());
        let records = read_tree_records(&store, TREE).await.unwrap();
        assert_eq!(
            releashd::test_support::integration::workflow::event_type(
                &records.last().unwrap().fact
            ),
            "session_attached"
        );
        assert_eq!(
            outcome
                .0
                .node_execution(&node_id("a-exec"))
                .map(|node| node.status),
            Some(RuntimeNodeExecutionStatus::Running)
        );
        assert_eq!(*outcome.0.state(), RuntimeExecutionState::Running);

        // 冪等: 2周目にも追記しない
        let count = row_count(&store).await;
        let new_id = test_id_source();
        reconcile_stored_tree_for_test(&store, TREE, 11.0, new_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row_count(&store).await, count);
    }
}

pub(crate) mod round_trip_tests {

    use super::*;
    use releashd::test_support::integration::workflow::NodeExecutionStatus as RuntimeNodeExecutionStatus;

    #[tokio::test]
    pub async fn test_session起動由来seedはrootとattachmentを同じdurable_batchで記録する() {
        // Given: Session 起動由来の木を構成する root と attachment
        let root = tempfile::TempDir::new().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            root.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        let session_id = "agent-session-seed-atomic";
        let facts = SessionExecutionTreeRootFacts::new(
            session_id,
            releashd::test_support::integration::workflow::new_definition_id(),
            "workspace-1",
            "/repo/.worktrees/feature",
            releashd::test_support::integration::providers::ProviderKind::Codex,
            None,
        )
        .unwrap()
        .into_facts();
        store.fault_injector().arm_fail_after_participant_write(1);

        // When: root 書き込み直後に batch を失敗させる
        let failed = append_fact_batch_for_seed(&store, &facts, 1, "session-seed-atomic");

        // Then: root だけの中間状態は durable にならず、同じ batch を再試行できる
        assert!(failed.is_err());
        assert!(read_tree_records(&store, session_id)
            .await
            .unwrap()
            .is_empty());
        append_fact_batch_for_seed(&store, &facts, 1, "session-seed-atomic").unwrap();
        let records = read_tree_records(&store, session_id).await.unwrap();
        assert_eq!(records.len(), 3);
        assert_eq!(
            releashd::test_support::integration::workflow::event_type(&records[0].fact),
            "started"
        );
        assert_eq!(
            releashd::test_support::integration::workflow::event_type(&records[1].fact),
            "session_attached"
        );
        assert_eq!(
            releashd::test_support::integration::workflow::event_type(&records[2].fact),
            "standalone_session_node_completed"
        );
    }

    /// エンジンが発するイベント列を写像して append した事実ログが、
    /// fold で同じ実行木として導出されることの統合確認。
    #[tokio::test]
    pub async fn test_store経由_写像した事実ログをfoldすると実行木が導出される() {
        let root = tempfile::TempDir::new().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            root.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();

        // Given: 起動 → a(session) 完了 → run(command) 完了 の live イベント列
        let batches: Vec<Vec<PendingNodeFact>> = vec![
            vec![
                node_started("main-exec", "main", NodeKindName::Sequence, None, 1.0),
                node_started(
                    "a-exec",
                    "a",
                    NodeKindName::Session,
                    Some(ExecutionParentRef::sequence_child(node_id("main-exec"))),
                    1.0,
                ),
            ],
            vec![sequence_fact(
                "a-exec",
                "a",
                NodeKindName::Session,
                2.0,
                NodeFact::SessionAttached(SessionAttachedFact {
                    session_id: "session-1".to_string(),
                    provider_session_id: None,
                    transcript_ref: None,
                    initial_instruction_admitted: false,
                }),
            )],
            vec![sequence_fact(
                "a-exec",
                "a",
                NodeKindName::Session,
                3.0,
                NodeFact::SubmitReceived(SubmitReceivedFact { request_id: None }),
            )],
            vec![
                sequence_fact(
                    "a-exec",
                    "a",
                    NodeKindName::Session,
                    4.0,
                    NodeFact::StopReceived(StopReceivedFact {
                        result_summary: None,
                        token_usage: None,
                    }),
                ),
                // 完了と次 node の開始（engine の advance が出す形）
                node_started(
                    "run-exec",
                    "run",
                    NodeKindName::Command,
                    Some(ExecutionParentRef::sequence_child(node_id("main-exec"))),
                    4.0,
                ),
            ],
            vec![sequence_fact(
                "run-exec",
                "run",
                NodeKindName::Command,
                5.0,
                NodeFact::CommandSpawned(CommandSpawnedFact {
                    display_command: "true".into(),
                    shell: None,
                    cwd: None,
                }),
            )],
            vec![
                sequence_fact(
                    "run-exec",
                    "run",
                    NodeKindName::Command,
                    6.0,
                    NodeFact::ProcessExited(ProcessExitedFact {
                        exit_code: Some(0),
                        result_summary: Some("ok".into()),
                        failure_reason: None,
                        failure_kind: None,
                    }),
                ),
                sequence_fact(
                    "main-exec",
                    "main",
                    NodeKindName::Sequence,
                    6.0,
                    NodeFact::ExecutionCompleted,
                ),
            ],
        ];

        // When: バッチごとに写像して append し、fold する
        for batch in &batches {
            append_canonical_events(&store, batch).await.unwrap();
        }
        let records = read_tree_records(&store, TREE).await.unwrap();
        let tree = fold_execution_tree(TREE, &records).unwrap().unwrap();

        // Then: 遷移イベントなしの事実ログから同じ完了状態が導出される
        assert_eq!(*tree.aggregate.state(), RuntimeExecutionState::Completed);
        assert_eq!(
            tree.aggregate
                .node_execution(&node_id("a-exec"))
                .map(|node| node.status),
            Some(RuntimeNodeExecutionStatus::Completed)
        );
        assert_eq!(
            tree.aggregate
                .node_execution(&node_id("run-exec"))
                .map(|node| node.status),
            Some(RuntimeNodeExecutionStatus::Completed)
        );
        assert!(tree.root.definition.is_some());
        let NodeFact::Started(started) = releashd::test_support::integration::workflow::decode(
            "started",
            &super::append_contract_tests::read_raw_rows(&store, TREE).await[0].detail,
        )
        .unwrap() else {
            panic!()
        };
        let root = started.root.unwrap();
        assert_eq!(
            root.definition.as_ref().and_then(|workflow| {
                let id = workflow.ids_by_display_name("run").pop()?;
                workflow.node(&id)?.command_spec()
            })
                .and_then(|command| {
                    command
                        .env
                        .get(&releashd::test_support::integration::workflow::EnvironmentVariableName::new("DOC").unwrap())
                })
                .map(releashd::test_support::integration::workflow::InputParameterRef::as_string),
            Some("document".to_string())
        );
        assert_eq!(
            tree.aggregate
                .node_execution(&node_id("run-exec"))
                .and_then(|node| node.display_command.clone()),
            Some("true".to_string())
        );

        // Then: ログの event_type はすべて純粋事実の語彙
        for record in &records {
            assert!(matches!(
                releashd::test_support::integration::workflow::event_type(&record.fact),
                "started"
                    | "session_attached"
                    | "command_spawned"
                    | "process_exited"
                    | "submit_received"
                    | "submit_rejected"
                    | "stop_received"
                    | "artifact_produced"
                    | "approval_granted"
                    | "retry_requested"
                    | "resume_requested"
                    | "execution_completed"
                    | "abort_requested"
                    | "archive_requested"
                    | "restore_requested"
            ));
        }
    }
}

pub(crate) mod terminal_fact_tests {

    use super::append_contract_tests::read_raw_rows;
    use super::*;
    use releashd::test_support::integration::persistence::StoreLayout;
    use releashd::test_support::integration::workflow::ExecutionStatus;

    fn started_root(source: &str, kind: NodeKindName) -> (NodeFactMeta, NodeFact) {
        use releashd::test_support::integration::workflow::{
            new_definition_id, parse_workflow_yaml,
        };
        let definition = parse_workflow_yaml(source)
            .unwrap()
            .load(&mut new_definition_id)
            .unwrap();
        let mut pending = node_started("root", "main", kind, None, 1.0);
        let NodeFact::Started(started) = &mut pending.fact else {
            unreachable!()
        };
        started.definition_id = definition.entry().clone();
        let root = started.root.as_mut().unwrap();
        root.workflow_name = definition.name().into();
        root.definition = Some(definition);
        (pending.meta, pending.fact)
    }

    #[tokio::test]
    pub async fn test_完了記録_終端行の保存失敗で完了信号も巻き戻り再試行で両方が残る() {
        // Given
        let dir = tempfile::tempdir().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            dir.path().into(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        let root = started_root(
            "name: command\ndescription: test\nnodes:\n  main: {command: 'true'}\n",
            NodeKindName::Command,
        );
        append_fact_batch_for_seed(&store, &[root], 1000, "start-root").unwrap();

        let meta = read_tree_records(&store, TREE).await.unwrap()[0]
            .meta
            .clone();
        let completed = [
            NodeFact::ProcessExited(ProcessExitedFact {
                exit_code: Some(0),
                result_summary: None,
                failure_reason: None,
                failure_kind: None,
            }),
            NodeFact::ExecutionCompleted,
        ]
        .map(|fact| PendingNodeFact {
            meta: meta.clone(),
            fact,
            timestamp: 2.0,
        });
        let before = read_raw_rows(&store, TREE).await;
        let connection =
            rusqlite::Connection::open(StoreLayout::new(dir.path()).database_path()).unwrap();
        connection
            .execute_batch(
                "CREATE TRIGGER fail_completion BEFORE INSERT ON node_events
                 WHEN NEW.event_type = 'execution_completed'
                 BEGIN SELECT RAISE(ABORT, 'injected completion failure'); END;",
            )
            .unwrap();

        // When
        assert!(append_canonical_events(&store, &completed).await.is_err());
        assert_eq!(read_raw_rows(&store, TREE).await, before);
        drop(store);
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            dir.path().into(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();

        // Then
        let folded = fold_tree_from(&FactLogReadBackend::Live(store.clone()), TREE)
            .await
            .unwrap()
            .unwrap();
        assert!(folded.aggregate.is_active());
        connection
            .execute_batch("DROP TRIGGER fail_completion;")
            .unwrap();
        append_canonical_events(&store, &completed).await.unwrap();
        drop(store);
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            dir.path().into(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        let rows = read_raw_rows(&store, TREE).await;
        assert_eq!(rows.len(), before.len() + 2);
        assert_eq!(rows[before.len()].event_type, "process_exited");
        assert_eq!(rows[before.len() + 1].event_type, "execution_completed");
        assert_eq!(rows[before.len()].timestamp_ms, 2_000);
        assert_eq!(rows[before.len() + 1].timestamp_ms, 2_000);
        let recovered =
            reconcile_stored_tree_for_test(&store, TREE, 3.0, || panic!("must not start"))
                .await
                .unwrap()
                .unwrap();
        assert_eq!(recovered.0.state(), &RuntimeExecutionState::Completed);
        assert_eq!(read_raw_rows(&store, TREE).await, rows);
    }

    #[tokio::test]
    pub async fn test_完了seed_完了事実を保存して再seedでも重複しない() {
        use releashd::test_support::integration::workflow::seed_canonical_execution;
        use releashd::test_support::integration::workflow::WorkflowExecutionSummary as WorkflowExecutionMetadata;

        // Given
        let dir = tempfile::tempdir().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            dir.path().into(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        let execution = WorkflowExecutionMetadata {
            execution_id: TREE.into(),
            workflow_name: "completed-seed".into(),
            status: ExecutionStatus::Completed,
            worktree_path: "/repo".into(),
            current_node: None,
            started_at: 1.0,
            updated_at: 2.0,
            completed_at: Some(2.0),
            total_token_usage: Default::default(),
        };

        // When
        seed_canonical_execution(&store, &execution, &[]).await;
        seed_canonical_execution(&store, &execution, &[]).await;

        // Then
        let rows = read_raw_rows(&store, TREE).await;
        assert_eq!(
            rows.iter()
                .map(|row| row.event_type.as_str())
                .collect::<Vec<_>>(),
            [
                "started",
                "submit_received",
                "stop_received",
                "execution_completed"
            ]
        );
        assert_eq!(rows.last().unwrap().timestamp_ms, 2_000);
        let folded = fold_tree_from(&FactLogReadBackend::Live(store), TREE)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(folded.aggregate.state(), &RuntimeExecutionState::Completed);
    }

    #[tokio::test]
    pub async fn test_終端復元_保存定義の承認待ちnodeをwriterとreadonlyで同じに復元する() {
        // Given
        let dir = tempfile::tempdir().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            dir.path().into(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        let root = started_root("name: wf\ndescription: test\nnodes:\n  main:\n    session: {provider: codex}\n    completion: {require: approval}\n", NodeKindName::Session);
        append_fact_batch_for_seed(&store, &[root], 1000, "start-root").unwrap();

        let root = read_tree_records(&store, TREE).await.unwrap()[0]
            .meta
            .clone();
        for (timestamp, fact) in [
            (
                2_000,
                NodeFact::SubmitReceived(SubmitReceivedFact { request_id: None }),
            ),
            (
                3_000,
                NodeFact::StopReceived(StopReceivedFact {
                    result_summary: Some("done".into()),
                    token_usage: None,
                }),
            ),
        ] {
            append_single_fact(&store, &root, &fact, timestamp)
                .await
                .unwrap();
        }
        let mut expected = fold_tree_from(&FactLogReadBackend::Live(store.clone()), TREE)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            expected
                .aggregate
                .node_execution(&node_id("root"))
                .unwrap()
                .status,
            releashd::test_support::integration::workflow::NodeExecutionStatus::WaitingApproval
        );
        expected
            .aggregate
            .replay_terminal_fact(&NodeFact::ExecutionCompleted, 4.0);
        let expected = expected.aggregate.read_model();
        append_single_fact(&store, &root, &NodeFact::ExecutionCompleted, 4_000)
            .await
            .unwrap();
        let before = read_raw_rows(&store, TREE).await;
        let readonly = releashd::test_support::integration::persistence::LocalEventReadStore::open(
            dir.path(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        )
        .unwrap();

        // When / Then
        for backend in [
            FactLogReadBackend::Live(store.clone()),
            FactLogReadBackend::ReadOnly(readonly),
        ] {
            let tree = fold_tree_from(&backend, TREE).await.unwrap().unwrap();
            assert!(tree.root.definition.is_some());
            assert_eq!(tree.aggregate.read_model(), expected);
        }
        assert_eq!(read_raw_rows(&store, TREE).await, before);
    }

    async fn legacy_tree(store: &Arc<LocalEventStore>, completed_signals: bool) -> NodeFactMeta {
        let meta = NodeFactMeta {
            tree_id: TREE.into(),
            node_execution_id: node_id(TREE),
            parent_id: None,
            node_name: "main".into(),
            kind: NodeKindName::Command,
            attempt: 1,
        };
        store
            .append_node_event(
                NewNodeEventRow {
                    tree_id: TREE.into(),
                    node_execution_id: TREE.into(),
                    parent_id: None,
                    node_name: "main".into(),
                    kind: "command".into(),
                    attempt: 1,
                    event_type: "started".into(),
                    session_id: None,
                    detail: serde_json::json!({"definitionId": new_definition_id().as_str(), "root": {
                        "workspaceIdentity": "/repo", "worktreePath": "/repo",
                        "request": "", "launchedAs": "workflow",
                        "definition": {"name": "old", "description": "", "entry": "main", "nodes": {
                            "main": {"command": "true", "completion": "auto"}
                        }}
                    }})
                    .to_string(),
                },
                Some(1_000),
            )
            .await
            .unwrap();
        if completed_signals {
            append_single_fact(
                store,
                &meta,
                &NodeFact::ProcessExited(ProcessExitedFact {
                    exit_code: Some(0),
                    result_summary: Some("done".into()),
                    failure_reason: None,
                    failure_kind: None,
                }),
                2_000,
            )
            .await
            .unwrap();
        }
        meta
    }

    #[tokio::test]
    pub async fn test_起動時定義確認_書込が失敗する状態でもabortを保存しない() {
        use releashd::test_support::integration::workflow::UnreadableReason;
        let dir = tempfile::tempdir().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            dir.path().into(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        legacy_tree(&store, true).await;
        let connection =
            rusqlite::Connection::open(StoreLayout::new(dir.path()).database_path()).unwrap();
        connection.execute_batch("CREATE TRIGGER fail_startup_abort BEFORE INSERT ON node_events WHEN NEW.event_type = 'abort_requested' BEGIN SELECT RAISE(ABORT, 'injected abort failure'); END;").unwrap();
        let before = read_raw_rows(&store, TREE).await;
        for _ in 0..2 {
            let result = reconcile_stored_tree_for_test(&store, TREE, 3.0, || "unused".into())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                result.0.unreadable_reason(),
                Some(&UnreadableReason::DefinitionUnreadable {
                    fact_type: "started".into()
                })
            );
            assert!(result.1.is_empty());
            assert_eq!(read_raw_rows(&store, TREE).await, before);
        }
    }

    #[tokio::test]
    pub async fn test_起動時定義確認_旧定義の未完了と完了事実のない過去完了をabortしない() {
        use releashd::test_support::integration::workflow::UnreadableReason;
        for completed_signals in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let store = LocalEventStore::open(LocalEventStoreConfig::production(
                dir.path().into(),
                std::sync::Arc::new(
                    releashd::test_support::integration::platform::RetryLimiter::new(),
                ),
            ))
            .unwrap();
            legacy_tree(&store, completed_signals).await;
            let backend = FactLogReadBackend::Live(store.clone());
            let before = read_raw_rows(&store, TREE).await;
            for _ in 0..2 {
                let result = reconcile_stored_tree_for_test(&store, TREE, 3.0, || "unused".into())
                    .await
                    .unwrap()
                    .unwrap();
                assert!(result.1.is_empty());
                assert_eq!(
                    fold_tree_from(&backend, TREE)
                        .await
                        .unwrap()
                        .unwrap()
                        .aggregate
                        .unreadable_reason(),
                    Some(&UnreadableReason::DefinitionUnreadable {
                        fact_type: "started".into()
                    })
                );
                assert_eq!(read_raw_rows(&store, TREE).await, before);
            }
        }
    }

    #[tokio::test]
    pub async fn test_終端復元_旧定義でも完了を保持し起動時に事実を追加しない() {
        // Given
        {
            let terminal = NodeFact::ExecutionCompleted;
            let dir = tempfile::tempdir().unwrap();
            let store = LocalEventStore::open(LocalEventStoreConfig::production(
                dir.path().into(),
                std::sync::Arc::new(
                    releashd::test_support::integration::platform::RetryLimiter::new(),
                ),
            ))
            .unwrap();
            let meta = legacy_tree(&store, true).await;
            append_single_fact(&store, &meta, &terminal, 3_000)
                .await
                .unwrap();
            let before = read_raw_rows(&store, TREE).await.len();
            let readonly =
                releashd::test_support::integration::persistence::LocalEventReadStore::open(
                    dir.path(),
                    std::sync::Arc::new(
                        releashd::test_support::integration::platform::RetryLimiter::new(),
                    ),
                )
                .unwrap();
            // When / Then
            for backend in [
                FactLogReadBackend::Live(store.clone()),
                FactLogReadBackend::ReadOnly(readonly),
            ] {
                let folded = fold_tree_from(&backend, TREE).await.unwrap().unwrap();
                assert_eq!(
                    folded.aggregate.state(),
                    &terminal.terminal_state().unwrap()
                );
                assert_eq!(folded.aggregate.updated_at, 3.0);
            }
            let recovered =
                reconcile_stored_tree_for_test(&store, TREE, 4.0, || panic!("must not start"))
                    .await
                    .unwrap()
                    .unwrap();
            assert_eq!(recovered.0.state(), &terminal.terminal_state().unwrap());
            assert_eq!(read_raw_rows(&store, TREE).await.len(), before);
        }
    }

    #[tokio::test]
    pub async fn test_終端復元_現行形式の定義でも再生規則が一致しなければ完了事実を優先する() {
        // Given
        let dir = tempfile::tempdir().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            dir.path().into(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        let (mut meta, mut fact) = started_root(
            "name: wf\ndescription: test\nnodes:\n  main: {command: true}",
            NodeKindName::Command,
        );
        meta.node_name = "renamed".into();
        let NodeFact::Started(started) = &mut fact else {
            unreachable!()
        };
        started.definition_id = releashd::test_support::integration::workflow::new_definition_id();
        // When
        append_fact_batch_for_seed(&store, &[(meta.clone(), fact)], 1000, "start-root").unwrap();
        append_single_fact(&store, &meta, &NodeFact::ExecutionCompleted, 2000)
            .await
            .unwrap();
        let folded = fold_tree_from(&FactLogReadBackend::Live(store.clone()), TREE)
            .await
            .unwrap()
            .unwrap();
        // Then
        assert_eq!(folded.aggregate.state(), &RuntimeExecutionState::Completed);
        assert_eq!(
            read_raw_rows(&store, TREE).await.last().unwrap().event_type,
            "execution_completed"
        );
        assert_eq!(
            folded
                .aggregate
                .node_execution(&node_id("root"))
                .unwrap()
                .status,
            releashd::test_support::integration::workflow::NodeExecutionStatus::Completed
        );
    }
}

#[tokio::test]
pub async fn test_起動時前進_head競合を失敗と区別し最新記録から再評価できる() {
    for (abort, drop_reply) in [(false, false), (true, false), (false, true), (true, true)] {
        // Given
        let directory = tempfile::tempdir().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            directory.path().into(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        append_canonical_events(
            &store,
            &[node_started(
                "main-exec",
                "main",
                NodeKindName::Sequence,
                None,
                1.0,
            )],
        )
        .await
        .unwrap();
        let meta = read_tree_records(&store, TREE).await.unwrap()[0]
            .meta
            .clone();
        let mut injected = false;
        let concurrent_store = store.clone();
        // When
        let result = reconcile_stored_tree_for_test(&store, TREE, 2.0, move || {
            let store = &concurrent_store;
            assert!(!injected);
            injected = true;
            let runtime = tokio::runtime::Handle::current();
            std::thread::scope(|scope| {
                scope
                    .spawn(|| {
                        runtime.block_on(async {
                            append_single_fact(
                                &store,
                                &meta,
                                &if abort {
                                    NodeFact::ExecutionCompleted
                                } else {
                                    NodeFact::ResumeRequested
                                },
                                2000,
                            )
                            .await
                            .unwrap();
                        })
                    })
                    .join()
                    .unwrap();
            });
            if drop_reply {
                store.fault_injector().arm_drop_reply();
            }
            "conflicting-child".into()
        })
        .await;
        // Then
        assert!(matches!(
            result,
            Err(releashd::test_support::integration::workflow::WorkflowError::Conflict(_))
        ));
        assert!(!read_tree_records(&store, TREE)
            .await
            .unwrap()
            .iter()
            .any(|record| record.meta.node_execution_id == "conflicting-child"));
        let recovered = reconcile_stored_tree_for_test(&store, TREE, 3.0, || "fresh-child".into())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(recovered.1.len(), usize::from(!abort));
        assert_eq!(recovered.0.is_active(), !abort);
    }
}

#[tokio::test]
pub async fn test_追記結果確認_全行一致と競合と未保存を共通の判定で区別する() {
    use releashd::test_support::integration::platform::CommitBatchError;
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
        releashd::test_support::integration::providers::ProviderKind::Codex,
        None,
    )
    .unwrap();
    let first = pending_single_fact(&root.meta, &root.started, -1).unwrap();
    let second = pending_single_fact(&root.meta, &NodeFact::ExecutionCompleted, 2000).unwrap();
    let rows = vec![first, second];
    // When / Then
    assert_eq!(
        resolve_unknown_append(&store, rows.clone(), Some(0))
            .await
            .unwrap(),
        Err(CommitBatchError::AppendOutcomeUnknown)
    );
    append_pending_rows(&store, rows.clone()).await.unwrap();
    assert_eq!(
        resolve_unknown_append(&store, rows.clone(), Some(0))
            .await
            .unwrap(),
        Ok(vec![1, 2])
    );
    for field in 0..10 {
        let mut changed = rows.clone();
        let pending = &mut changed[1];
        match field {
            0 => pending.row.tree_id.push_str("other"),
            1 => pending.row.node_execution_id.push_str("other"),
            2 => pending.row.parent_id = Some("parent".into()),
            3 => pending.row.node_name.push_str("other"),
            4 => pending.row.kind = "command".into(),
            5 => pending.row.attempt += 1,
            6 => pending.row.event_type = "stop_received".into(),
            7 => pending.row.session_id = Some("session".into()),
            8 => pending.row.detail.push(' '),
            9 => pending.timestamp_ms += 1,
            _ => unreachable!(),
        }
        assert!(
            resolve_unknown_append(&store, changed, Some(0))
                .await
                .unwrap()
                .is_err(),
            "field {field}"
        );
    }
    let mut partial = rows;
    partial.push(partial[1].clone());
    assert_eq!(
        resolve_unknown_append(&store, partial, Some(0))
            .await
            .unwrap(),
        Err(CommitBatchError::TreeHeadConflict)
    );
}

#[tokio::test]
pub async fn test_fact読み出し_liveとread_onlyでsql失敗をdomainへ分類する() {
    use releashd::test_support::integration::persistence::storage_unavailable;
    // Given
    let directory = tempfile::tempdir().unwrap();
    let live = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().into(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let read_only = LocalEventReadStore::open(
        directory.path(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    )
    .unwrap();
    for backend in [
        FactLogReadBackend::Live(live),
        FactLogReadBackend::ReadOnly(read_only),
    ] {
        for code in [
            rusqlite::ffi::SQLITE_BUSY,
            rusqlite::ffi::SQLITE_LOCKED,
            rusqlite::ffi::SQLITE_IOERR,
            rusqlite::ffi::SQLITE_CORRUPT,
            rusqlite::ffi::SQLITE_NOTADB,
        ] {
            // When
            let error = backend
                .run_indexed::<(), _>(move |_| {
                    Err(storage_unavailable(&rusqlite::Error::SqliteFailure(
                        rusqlite::ffi::Error::new(code),
                        None,
                    )))
                })
                .await
                .unwrap_err();
            assert!(match code {
                rusqlite::ffi::SQLITE_BUSY | rusqlite::ffi::SQLITE_LOCKED =>
                    matches!(&error, LocalEventQueryError::QueryBusy),
                rusqlite::ffi::SQLITE_IOERR =>
                    matches!(&error, LocalEventQueryError::StorageAccessRequired { .. }),
                rusqlite::ffi::SQLITE_CORRUPT | rusqlite::ffi::SQLITE_NOTADB =>
                    matches!(&error, LocalEventQueryError::Corrupt { .. }),
                _ => unreachable!(),
            });
            let fact = FactReadError::Query(error.clone());
            let workflow = releashd::test_support::integration::workflow::WorkflowError::from(fact);
            // Then
            assert!(
                matches!(workflow, releashd::test_support::integration::workflow::WorkflowError::Technical(releashd::test_support::integration::workflow::WorkflowTechnicalFailure::Store(failure))
                if matches!(&failure.source, releashd::test_support::integration::platform::StorageFailureSource::Query(value) if value == &error))
            );
        }
    }
}

#[tokio::test]
pub async fn test_reconciliation読取_復元不能な事実列はdata_lossになる() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().into(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    append_single_fact(
        &store,
        &test_fact_meta(TREE, "root"),
        &NodeFact::ExecutionCompleted,
        1000,
    )
    .await
    .unwrap();

    // When
    let result =
        reconcile_stored_tree_for_test(&store, TREE, 2.0, || panic!("must not start")).await;
    let error = match result {
        Err(error) => error,
        Ok(_) => panic!("invalid stored facts must fail reconciliation"),
    };

    // Then
    assert!(
        matches!(&error, releashd::test_support::integration::workflow::WorkflowError::CorruptStoredState(message) if message.contains("does not begin with a started fact"))
    );
}

#[tokio::test]
async fn test_facetの固定_再接続後も本文は専用の読取だけで取得し不正なパスを拒否する() {
    use releashd::test_support::integration::persistence::StoreLayout;
    use releashd::test_support::integration::workflow::{self as wf, ExecutionTreeRepository};
    // Given
    let directory = tempfile::tempdir().unwrap();
    let open = || {
        LocalEventStore::open(LocalEventStoreConfig::production(
            directory.path().into(),
            Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap()
    };
    let store = open();
    let path = "facets/instructions/policy-confirmation.md";
    let workflow = wf::parse_workflow_yaml(&format!("name: review\ndescription: test\nnodes:\n  main: {{session: {{provider: codex, facets: {{instruction: {path}}}}}}}")).unwrap();
    let started = wf::persist_started_workflow(&store, workflow, "/repo", "/repo".into()).await;
    let id = wf::ExecutionTreeId::new(&started.id).unwrap();
    drop(store);

    // When
    let reopened = open();
    let repository = wf::ExecutionTreeFactRepository::new(Some(reopened.clone()));
    let queries = reopened.query_count();
    let (tree, _) = repository.find(&id).await.unwrap().unwrap();
    // Then
    assert_eq!(reopened.query_count(), queries + 1);
    // When
    let facets = repository.find_started_facets(&tree).await.unwrap();

    // Then
    let body = std::fs::read_to_string(wf::builtin_directory().join(path)).unwrap();
    assert_eq!(facets.contents()[&wf::FacetPath::new(path).unwrap()], body);
    let db =
        rusqlite::Connection::open(StoreLayout::new(directory.path()).database_path()).unwrap();
    let detail: String = db
        .query_row("SELECT detail FROM node_events WHERE seq = 1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert!(!detail.contains(&serde_json::to_string(&body).unwrap()));

    // When
    db.execute("UPDATE started_facets SET path = '../bad'", [])
        .unwrap();
    let (tree, _) = repository.find(&id).await.unwrap().unwrap();

    // Then
    assert!(tree.is_active());
    assert!(matches!(
        repository.find_started_facets(&tree).await,
        Err(wf::WorkflowError::Technical(_))
    ));

    // When
    db.execute_batch("DROP TABLE started_facets").unwrap();
    let result = repository.find(&id).await;
    // Then
    assert!(result.unwrap().unwrap().0.is_active());
}
