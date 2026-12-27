#![cfg(unix)]

use releashd::test_support::integration::persistence::{LocalEventStore, LocalEventStoreConfig};
use releashd::test_support::integration::workflow::{
    append_single_fact, read_tree_records, NodeFact, NodeFactMeta, NodeKindName,
    SessionAttachedFact,
};
use std::sync::Arc;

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

struct NoFileSoftLimitGuard {
    original: libc::rlimit,
}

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

impl Drop for NoFileSoftLimitGuard {
    fn drop(&mut self) {
        // SAFETY: restores the rlimit value read successfully by lower_to.
        let result = unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &self.original) };
        assert_eq!(result, 0, "failed to restore RLIMIT_NOFILE");
    }
}

#[tokio::test]
async fn test_事実行追記_単発と並行で記述子を増やさず上限直下でも保存する() {
    // Given
    let root = tempfile::TempDir::new().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        root.path().to_path_buf(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();

    {
        // Given: INSERT 直前で writer を停止する store と追記前の open fd 数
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

    {
        // Given: 1本目を INSERT 直前で停止し、同時開始を待つ追記 worker
        const APPEND_COUNT: usize = 16;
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
        assert_eq!(store.pending_write_request_count(), APPEND_COUNT - 1);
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

    {
        // Given: store の fd を確保済みで、soft limit に2個だけ余裕があるテストプロセス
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
