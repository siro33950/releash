use releashd::test_support::integration::persistence::{LocalEventStore, LocalEventStoreConfig};
use releashd::test_support::integration::platform::{workflow_services, RetryLimiter};
use releashd::test_support::integration::workflow::ConversationInheritance;
use releashd::test_support::integration::workflow::{
    append_single_fact, fold_execution_tree, new_definition_id, parse_workflow_yaml,
    read_tree_records, ExecutionParentRef, ExecutionStatus, ExecutionTreeId, ExecutionTreeLaunch,
    IsolatedWorktree, NodeExecutionId, NodeFact, NodeFactMeta, NodeKindName, StartedFact,
    StopReceivedFact, SubmitReceivedFact, TreeRootFact,
};
use std::sync::Arc;

const TREE: &str = "00000000-0000-4000-8000-000000001733";

async fn seed(store: &Arc<LocalEventStore>, kind: &str) -> NodeFactMeta {
    let children = if kind == "sequence" {
        "[{work: {isolated: true, next: exit}}]"
    } else {
        "[{work: {isolated: true}}]"
    };
    let source = parse_workflow_yaml(&format!("name: test\ndescription: test\nnodes:\n  main: {{sequence: {{children: [{{stage: {{isolated: true, next: exit}}}}]}}}}\n  stage: {{{kind}: {{children: {children}}}}}\n  work: {{session: {{provider: codex}}}}")).unwrap();
    let kind_name = source.node_by_name("stage").unwrap().kind_name();
    let definition = source.load(&mut new_definition_id).unwrap();
    let child_id = definition.ids_by_display_name("work")[0].clone();
    let root = NodeFactMeta {
        tree_id: TREE.into(),
        node_name: "main".into(),
        node_execution_id: NodeExecutionId::new("main-id".into()).unwrap(),
        kind: kind_name,
        parent_id: None,
        attempt: 1,
    };
    let stage_id = definition.ids_by_display_name("stage")[0].clone();
    let outer = NodeFactMeta {
        node_execution_id: NodeExecutionId::new("outer".into()).unwrap(),
        kind: NodeKindName::Sequence,
        ..root.clone()
    };
    let root = NodeFactMeta {
        node_name: "stage".into(),
        parent_id: Some(outer.node_execution_id.clone()),
        ..root
    };
    append_single_fact(
        store,
        &outer,
        &NodeFact::Started(StartedFact {
            definition_id: definition.entry().clone(),
            inheritance: Default::default(),
            parent: None,
            root: Some(Box::new(TreeRootFact {
                launched_as: ExecutionTreeLaunch::Workflow,
                repository_root: Some("/repo".into()),
                workspace_identity: "/repo".into(),
                worktree_path: "/repo".into(),
                request: String::new(),
                workflow_name: "test".into(),
                definition: Some(definition),
            })),
        }),
        500,
    )
    .await
    .unwrap();
    append_single_fact(
        store,
        &root,
        &NodeFact::Started(StartedFact {
            definition_id: stage_id,
            inheritance: ConversationInheritance::Never {
                worktree: Some(IsolatedWorktree::for_attempt(
                    "/repo",
                    &root.node_execution_id,
                    1,
                )),
            },
            parent: Some(ExecutionParentRef::sequence_child(outer.node_execution_id)),
            root: None,
        }),
        1000,
    )
    .await
    .unwrap();
    let leaf = NodeFactMeta {
        tree_id: TREE.into(),
        node_name: "work".into(),
        node_execution_id: NodeExecutionId::new("work-id".into()).unwrap(),
        kind: NodeKindName::Session,
        parent_id: Some(root.node_execution_id.clone()),
        attempt: 2,
    };
    let parent = if kind == "sequence" {
        ExecutionParentRef::sequence_child(root.node_execution_id)
    } else {
        ExecutionParentRef::fanout_child(root.node_execution_id, None, 0)
    };
    append_single_fact(
        store,
        &leaf,
        &NodeFact::Started(StartedFact {
            definition_id: child_id,
            inheritance: ConversationInheritance::Never {
                worktree: Some(IsolatedWorktree::for_attempt(
                    "/repo",
                    &leaf.node_execution_id,
                    2,
                )),
            },
            parent: Some(parent),
            root: None,
        }),
        2000,
    )
    .await
    .unwrap();
    leaf
}

#[tokio::test]
async fn test_隔離合成子の出力取得_保存されない成果を一度の読取で実行木の再構築なしに返す() {
    for kind in ["sequence", "fanout"] {
        let directory = tempfile::tempdir().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            directory.path().into(),
            Arc::new(RetryLimiter::new()),
        ))
        .unwrap();
        let leaf = seed(&store, kind).await;
        let reader = workflow_services(store.clone(), None);
        let before = store.query_count();
        assert!(without_tree_fold(reader.get_output(TREE, "stage"))
            .await
            .unwrap()
            .is_none());
        assert_eq!(store.query_count() - before, 1);
        append_single_fact(
            &store,
            &leaf,
            &NodeFact::SubmitReceived(SubmitReceivedFact { request_id: None }),
            3000,
        )
        .await
        .unwrap();
        append_single_fact(
            &store,
            &leaf,
            &NodeFact::StopReceived(StopReceivedFact {
                activity_after_stop: Default::default(),
                result_summary: None,
                token_usage: None,
            }),
            4000,
        )
        .await
        .unwrap();
        let records = read_tree_records(&store, TREE).await.unwrap();
        assert!(!records
            .iter()
            .any(|record| matches!(record.fact, NodeFact::ArtifactProduced(_))));
        let before = store.query_count();
        let output = without_tree_fold(reader.get_output(TREE, "stage"))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(store.query_count() - before, 1);
        assert_eq!(
            (
                output.contract,
                output.request_id,
                output.submitted_at,
                output.produced_at
            ),
            (None, None, None, 4.0)
        );
        let root_tree =
            IsolatedWorktree::for_attempt("/repo", &records[1].meta.node_execution_id, 1);
        let leaf_tree = IsolatedWorktree::for_attempt("/repo", &leaf.node_execution_id, 2);
        let value: serde_json::Value =
            serde_json::from_str(&output.value.to_compact_json_text()).unwrap();
        assert_eq!(
            value,
            serde_json::json!({"worktree":{"branch":root_tree.branch,"path":root_tree.path},"work":{"worktree":{"branch":leaf_tree.branch,"path":leaf_tree.path}}})
        );
    }
}

#[tokio::test]
async fn test_空の隔離fanout出力_保存事実を一度だけ読みstatusと同じ完了成果を返す() {
    // Given
    let (fixture, root) =
        crate::usecase_workflow_execution_progress_test_helpers::Fixture::with_repository();
    let id = fixture.start_empty_isolated_fanout(&root, false).await;
    let store = &fixture.store;
    let reader = workflow_services(store.clone(), None);
    let before = store.query_count();
    // When
    let output = without_tree_fold(reader.get_output(&id, "empty"))
        .await
        .unwrap()
        .unwrap();
    // Then
    assert_eq!(store.query_count() - before, 1);
    let records = read_tree_records(store, &id).await.unwrap();
    let tree = fold_execution_tree(&id, &records)
        .unwrap()
        .unwrap()
        .aggregate
        .read_model();
    assert_eq!(tree.status, ExecutionStatus::Completed);
    let empty = tree
        .node_executions
        .iter()
        .find(|node| node.node_name == "empty")
        .unwrap();
    let started = records
        .iter()
        .find(|record| {
            record.meta.node_execution_id == empty.id && matches!(record.fact, NodeFact::Started(_))
        })
        .unwrap();
    assert_eq!(output.produced_at, started.timestamp_ms as f64 / 1000.0);
    let artifact = empty.artifact.as_ref().unwrap();
    assert_eq!(output.value, artifact.value);
    assert_eq!(
        (
            output.contract,
            output.request_id,
            output.submitted_at,
            output.produced_at
        ),
        (None, None, None, artifact.produced_at)
    );
    assert_eq!(artifact.value.as_object().unwrap().len(), 2);
    assert!(artifact
        .value
        .get("work")
        .unwrap()
        .as_object()
        .unwrap()
        .is_empty());
    let worktree = IsolatedWorktree::for_attempt(&root, &empty.id, 1);
    assert_eq!(
        artifact
            .value
            .get("worktree")
            .unwrap()
            .get("branch")
            .unwrap()
            .as_str(),
        Some(worktree.branch.as_str())
    );
}

async fn without_tree_fold<T>(read: impl std::future::Future<Output = T>) -> T {
    let mut read = std::pin::pin!(read);
    std::future::poll_fn(|context| {
        releashd::test_support::integration::workflow::without_tree_fold(|| {
            read.as_mut().poll(context)
        })
    })
    .await
}

#[tokio::test]
pub async fn test_execution読取_実経路で失敗分類を保持する() {
    use releashd::test_support::integration::persistence::ReadFailure;
    use releashd::test_support::integration::transport::classified_error;
    // Given
    let directory = tempfile::tempdir().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().into(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let reader = workflow_services(store.clone(), None);
    let id = ExecutionTreeId::new("00000000-0000-4000-8000-000000000001").unwrap();
    for (failure, expected) in ReadFailure::cases() {
        store.fail_next_read(failure);
        // When
        let error = reader.get_execution_state(id.as_str()).await.unwrap_err();
        // Then
        assert_eq!(classified_error(error).code, expected);
    }
}

#[tokio::test]
pub async fn test_node_artifact購読_同名の周回と再提出をnode実行idで分離する() {
    use releashd::test_support::integration::workflow::{
        ArtifactProducedFact, WorkflowExecutionProjectionLogRepository, WorkflowOutputUsecase,
        WorkflowValue,
    };
    // Given
    let directory = tempfile::tempdir().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().into(),
        Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let meta = |id: &str| NodeFactMeta {
        tree_id: "tree".into(),
        node_execution_id: NodeExecutionId::new(id.into()).unwrap(),
        parent_id: Some(NodeExecutionId::new("root".into()).unwrap()),
        node_name: "loop".into(),
        kind: NodeKindName::Session,
        attempt: 1,
    };
    for (id, value, timestamp) in [
        ("first", "old", 1000),
        ("second", "second", 2000),
        ("first", "first", 3000),
    ] {
        append_single_fact(
            &store,
            &meta(id),
            &NodeFact::ArtifactProduced(ArtifactProducedFact {
                contract: Some("result".into()),
                value: WorkflowValue::Object(
                    [("value".into(), WorkflowValue::String(value.into()))].into(),
                ),
                request_id: Some(value.into()),
            }),
            timestamp,
        )
        .await
        .unwrap();
    }
    let query = WorkflowOutputUsecase::new(Arc::new(
        WorkflowExecutionProjectionLogRepository::new(store.clone()),
    ));
    // When / Then
    for (id, expected) in [("first", "first"), ("second", "second")] {
        let artifact = query.get_node_execution_output(id).await.unwrap().unwrap();
        assert_eq!(
            artifact.value,
            WorkflowValue::Object(
                [("value".into(), WorkflowValue::String(expected.into()))].into()
            )
        );
        assert_eq!(artifact.contract.as_deref(), Some("result"));
        assert_eq!(artifact.request_id.as_deref(), Some(expected));
    }
    assert_eq!(
        query.get_node_execution_output("missing").await.unwrap(),
        None
    );
    let connection =
        rusqlite::Connection::open(directory.path().join("local-event-store.sqlite3")).unwrap();
    connection.execute("UPDATE node_events SET detail = 'broken' WHERE node_execution_id = 'first' AND event_type = 'artifact_produced'", []).unwrap();
    assert!(matches!(
        query.get_node_execution_output("first").await,
        Err(releashd::test_support::integration::workflow::WorkflowError::CorruptStoredState(_))
    ));
}

#[tokio::test]
async fn test_定義を読めない完了済み実行木の表示名から記録済みの成果を返す() {
    use releashd::test_support::integration::workflow::{
        seed_unavailable_definition, WorkflowExecutionProjectionLogRepository,
        WorkflowOutputUsecase, WorkflowValue,
    };
    let directory = tempfile::tempdir().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().into(),
        Arc::new(RetryLimiter::new()),
    ))
    .unwrap();
    seed_unavailable_definition(&store, TREE, "/repo", "unused").await;
    let root = NodeFactMeta {
        tree_id: TREE.into(),
        node_execution_id: NodeExecutionId::new(TREE.into()).unwrap(),
        parent_id: None,
        node_name: "main".into(),
        kind: NodeKindName::Sequence,
        attempt: 1,
    };
    append_single_fact(&store, &root, &NodeFact::ExecutionCompleted, 10000)
        .await
        .unwrap();
    let query = WorkflowOutputUsecase::new(Arc::new(
        WorkflowExecutionProjectionLogRepository::new(store),
    ));
    let artifact = query.get_output(TREE, "command").await.unwrap().unwrap();
    assert_eq!(
        artifact.value.get("stdout"),
        Some(&WorkflowValue::String("kept".into()))
    );
    assert!(query.get_output(TREE, "missing").await.unwrap().is_none());
}
