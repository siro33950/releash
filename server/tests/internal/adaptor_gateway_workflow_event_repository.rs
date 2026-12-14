pub(crate) mod tests {

    use releashd::test_support::integration::persistence::LocalEventStore;
    use releashd::test_support::integration::workflow::ExecutionTreeId;
    use releashd::test_support::integration::workflow::{
        append_fact_batch_for_seed, append_single_fact, new_definition_id, read_tree_records,
        ExecutionTreeLaunch, NodeExecutionId, NodeFact, NodeFactMeta, StartedFact, TreeRootFact,
        WorkflowError,
    };

    use tempfile::TempDir;

    use releashd::test_support::integration::persistence::LocalEventStoreConfig;
    use releashd::test_support::integration::workflow::NodeCompletion;
    use releashd::test_support::integration::workflow::NodeDefinition;
    use releashd::test_support::integration::workflow::NodeKind;
    use releashd::test_support::integration::workflow::NodeKindName;
    use releashd::test_support::integration::workflow::SessionSpec;
    use releashd::test_support::integration::workflow::WorkflowDefinitionContent;

    fn definition() -> WorkflowDefinitionContent {
        WorkflowDefinitionContent {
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
    }

    fn seed_root(
        store: &std::sync::Arc<LocalEventStore>,
        execution_id: &ExecutionTreeId,
    ) -> NodeFactMeta {
        let definition = definition().load(&mut new_definition_id).unwrap();
        let meta = NodeFactMeta {
            tree_id: execution_id.to_string(),
            node_execution_id: NodeExecutionId::new(format!("{execution_id}-root")).unwrap(),
            node_name: "main".into(),
            kind: NodeKindName::Session,
            attempt: 1,
            parent_id: None,
        };
        let fact = NodeFact::Started(StartedFact {
            definition_id: definition.entry().clone(),
            parent: None,
            inheritance: Default::default(),
            root: Some(Box::new(TreeRootFact {
                repository_root: None,
                workspace_identity: "/repo".into(),
                worktree_path: "/repo".into(),
                workflow_name: "wf".into(),
                request: "ship it".into(),
                definition: Some(definition),
                launched_as: ExecutionTreeLaunch::Workflow,
            })),
        });
        append_fact_batch_for_seed(store, &[(meta.clone(), fact)], 1000, "root").unwrap();
        meta
    }

    #[tokio::test]
    pub async fn test_実行履歴読取_readとread_pageで失敗分類を保持する() {
        use releashd::test_support::integration::persistence::ReadFailure;
        use releashd::test_support::integration::transport::classified_error;
        // Given
        let directory = TempDir::new().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            directory.path().into(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        let id = ExecutionTreeId::new("00000000-0000-4000-8000-000000000001").unwrap();
        for (failure, expected) in ReadFailure::cases() {
            store.fail_next_read(failure.clone());
            // When
            let result = read_tree_records(&store, id.as_str()).await;
            // Then
            assert_eq!(
                classified_error(WorkflowError::from(result.unwrap_err())).code,
                expected
            );
        }
    }

    #[tokio::test]
    pub async fn read_returns_fact_rows_with_unified_vocabulary() {
        let tmp = TempDir::new().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            tmp.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        let execution_id = ExecutionTreeId::new("00000000-0000-4000-8000-000000000001").unwrap();
        seed_root(&store, &execution_id);
        let events = read_tree_records(&store, execution_id.as_str())
            .await
            .unwrap();
        let NodeFact::Started(started) = &events[0].fact else {
            panic!("expected started")
        };
        let root = started.root.as_ref().unwrap();
        assert_eq!(root.definition.as_ref().unwrap().name(), "wf");
        assert_eq!(root.launched_as, ExecutionTreeLaunch::Workflow);
        assert_eq!(root.request, "ship it");
    }

    #[tokio::test]
    pub async fn read_after_cached_read_observes_incremental_append() {
        // Given
        let tmp = TempDir::new().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            tmp.path().to_path_buf(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        let execution_id = ExecutionTreeId::new("00000000-0000-4000-8000-000000000002").unwrap();
        let meta = seed_root(&store, &execution_id);
        let first = read_tree_records(&store, execution_id.as_str())
            .await
            .unwrap();
        assert_eq!(first.len(), 1);
        assert!(matches!(first[0].fact, NodeFact::Started(_)));
        append_single_fact(&store, &meta, &NodeFact::ExecutionCompleted, 2000)
            .await
            .unwrap();
        let second = read_tree_records(&store, execution_id.as_str())
            .await
            .unwrap();
        assert_eq!(second.len(), 2);
        assert_eq!(second[0], first[0]);
        assert_eq!(second[1].fact, NodeFact::ExecutionCompleted);
        assert_eq!(second[1].timestamp_ms, 2000);
    }

    #[tokio::test]
    pub async fn test_実行履歴_未対応定義を落とさず保存されたpayloadをページでも返す() {
        // Given
        let directory = TempDir::new().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            directory.path().into(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        let id = ExecutionTreeId::new("00000000-0000-4000-8000-000000001744").unwrap();
        let definition = serde_json::json!({
            "name": "stored workflow", "description": "", "entry": "main",
            "nodes": {
                "main": { "sequence": { "children": ["session"], "output": "session" } },
                "session": { "session": { "provider": "codex" } }
            }
        });
        let detail = serde_json::json!({
            "definitionId": "00000000-0000-4000-8000-000000000001",
            "root": { "workspaceIdentity": "/repo", "worktreePath": "/repo",
                "request": "work", "launchedAs": "workflow", "definition": definition }
        });
        store
            .append_node_event(
                releashd::test_support::integration::persistence::NewNodeEventRow {
                    tree_id: id.as_str().into(),
                    node_execution_id: id.as_str().into(),
                    parent_id: None,
                    node_name: "main".into(),
                    kind: "sequence".into(),
                    attempt: 1,
                    event_type: "started".into(),
                    session_id: None,
                    detail: detail.to_string(),
                },
                Some(1),
            )
            .await
            .unwrap();
        let records = store
            .submit_query(move |connection| {
                Ok(releashd::test_support::integration::persistence::read_tree(
                    connection,
                    id.as_str(),
                )
                .unwrap())
            })
            .await
            .unwrap();
        let detail: serde_json::Value = serde_json::from_str(&records[0].detail).unwrap();
        assert_eq!(
            detail["root"]["definition"]["nodes"]["main"]["sequence"]["output"],
            "session"
        );
    }
}
