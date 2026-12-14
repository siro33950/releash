use connectrpc::ErrorCode;
use releashd::test_support::integration::persistence::LocalEventStore;
use releashd::test_support::integration::persistence::LocalEventStoreConfig;
use releashd::test_support::integration::platform::LocalEventQueryError;
use releashd::test_support::integration::sessions::locate_session;
use releashd::test_support::integration::sessions::read_session_context;
use releashd::test_support::integration::sessions::read_session_records;
use releashd::test_support::integration::sessions::AgentSessionQueryError;
use releashd::test_support::integration::sessions::AgentSessionRepositoryError;
use releashd::test_support::integration::sessions::SessionContextReadError;
use releashd::test_support::integration::sessions::SessionLocation;
use releashd::test_support::integration::transport::ConnectFailure;
use releashd::test_support::integration::workflow::seed_unavailable_definition;
use releashd::test_support::integration::workflow::FactLogReadBackend;
use releashd::test_support::integration::workflow::NodeFactMeta;
use releashd::test_support::integration::workflow::NodeKindName;

#[tokio::test]
pub async fn test_session読取_親と自身の実行定義を解釈せず接続情報を取得できる() {
    // Given
    for unavailable in ["main", "session", "unused"] {
        let directory = tempfile::tempdir().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            directory.path().into(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        seed_unavailable_definition(&store, "tree", "/repo", unavailable).await;
        let backend = FactLogReadBackend::Live(store.clone());
        let location = locate_session(&backend, "tree-session")
            .await
            .unwrap()
            .unwrap();

        // When
        read_session_context(&backend, &location).await.unwrap();
        let records = read_session_records(&backend, &location).await.unwrap();
        use releashd::test_support::integration::sessions::{
            AgentSessionRepository, LocalAgentSessionRepository,
        };
        use releashd::test_support::integration::workflow::NodeFact;
        let loaded = LocalAgentSessionRepository::new(store)
            .find("tree-session")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            loaded.session().provider(),
            releashd::test_support::integration::providers::ProviderKind::Codex
        );
        assert_eq!(loaded.session().worktree_path(), "/repo");
        assert_eq!(records.len(), 3);
        assert_eq!(records[0].meta.node_execution_id.as_str(), "tree");
        assert!(matches!(records[0].fact, NodeFact::Started(_)));
        assert_eq!(records[1].meta.node_execution_id.as_str(), "tree-session");
        assert!(matches!(records[1].fact, NodeFact::Started(_)));
        assert!(
            matches!(&records[2].fact, NodeFact::SessionAttached(fact) if fact.session_id == "tree-session")
        );
    }
}

#[tokio::test]
pub async fn test_session読取_root欠落と対象provider欠落は接続情報取得エラーになる() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().into(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let backend = FactLogReadBackend::Live(store.clone());
    let location = SessionLocation {
        tree_id: "tree".into(),
        node_execution_id: releashd::test_support::integration::workflow::NodeExecutionId::new(
            "tree-session".into(),
        )
        .unwrap(),
        parent_id: Some(
            releashd::test_support::integration::workflow::NodeExecutionId::new("tree".into())
                .unwrap(),
        ),
        node_name: "session".into(),
        attempt: 1,
    };

    // When / Then
    assert!(read_session_context(&backend, &location)
        .await
        .unwrap_err()
        .to_string()
        .contains("root is missing"));
    seed_unavailable_definition(&store, "tree", "/repo", "unused").await;
    rusqlite::Connection::open(directory.path().join("local-event-store.sqlite3")).unwrap().execute(
        "UPDATE node_events SET detail = json_remove(detail, (SELECT '$.root.definition.nodes[' || n.key || '].kind.session.provider' FROM json_each(detail, '$.root.definition.nodes') n WHERE json_extract(n.value, '$.name') = 'session')) WHERE tree_id = 'tree' AND parent_id IS NULL AND event_type = 'started'",
        [],
    ).unwrap();
    assert!(read_session_context(&backend, &location)
        .await
        .unwrap_err()
        .to_string()
        .contains("provider is unavailable"));
}

#[tokio::test]
pub async fn test_session読取_sql障害とroot欠損を区別する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().into(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let backend = FactLogReadBackend::Live(store);
    let location = SessionLocation {
        tree_id: "missing".into(),
        node_execution_id: releashd::test_support::integration::workflow::NodeExecutionId::new(
            "missing".into(),
        )
        .unwrap(),
        parent_id: None,
        node_name: "session".into(),
        attempt: 1,
    };

    // When / Then
    let error = read_session_context(&backend, &location).await.unwrap_err();
    assert_eq!(
        AgentSessionRepositoryError::from(error),
        AgentSessionRepositoryError::Corrupt
    );
    rusqlite::Connection::open(directory.path().join("local-event-store.sqlite3"))
        .unwrap()
        .execute("DROP TABLE node_events", [])
        .unwrap();
    let error = read_session_context(&backend, &location).await.unwrap_err();
    assert!(matches!(
        &error,
        SessionContextReadError::Read(LocalEventQueryError::Internal { .. })
    ));
    let repository_error = AgentSessionRepositoryError::from(error);
    assert_eq!(repository_error.connect_code(), ErrorCode::Internal);
    assert!(
        matches!(repository_error, AgentSessionRepositoryError::Store(failure)
        if failure.nature == releashd::test_support::integration::platform::TechnicalFailureNature::Other
        && matches!(failure.source, releashd::test_support::integration::platform::StorageFailureSource::Query(LocalEventQueryError::Internal { .. })))
    );
    let query_error =
        AgentSessionQueryError::from(read_session_context(&backend, &location).await.unwrap_err());
    assert_eq!(query_error.connect_code(), ErrorCode::Internal);
    assert!(matches!(query_error, AgentSessionQueryError::Store(failure)
        if failure.nature == releashd::test_support::integration::platform::TechnicalFailureNature::Other
        && matches!(failure.source, releashd::test_support::integration::platform::StorageFailureSource::Query(LocalEventQueryError::Internal { .. }))));
}

#[tokio::test]
pub async fn test_session読取_子sessionにもrootのarchiveとrestoreを反映する() {
    use releashd::test_support::integration::sessions::AgentSessionLifecycle;
    use releashd::test_support::integration::workflow::NodeFact;
    use releashd::test_support::integration::workflow::{
        seed_workflow_session_facts, WorkflowSessionFactSeed,
    };

    let directory = tempfile::tempdir().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().into(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    seed_workflow_session_facts(
        &store,
        WorkflowSessionFactSeed {
            workflow_name: "workflow",
            request: "test",
            worktree_path: "/repo",
            provider: releashd::test_support::integration::providers::ProviderKind::Codex,
            workflow_execution_id: "tree",
            node_execution_id: "child",
            session_id: "tree-session",
            initial_instruction_admitted: true,
        },
    )
    .await
    .unwrap();
    let backend = FactLogReadBackend::Live(store.clone());
    let location = locate_session(&backend, "tree-session")
        .await
        .unwrap()
        .unwrap();
    let root = NodeFactMeta {
        tree_id: "tree".into(),
        node_execution_id: releashd::test_support::integration::workflow::NodeExecutionId::new(
            "tree".into(),
        )
        .unwrap(),
        parent_id: None,
        node_name: "main".into(),
        kind: NodeKindName::Sequence,
        attempt: 1,
    };
    for fact in [
        NodeFact::ArchiveRequested(
            releashd::test_support::integration::workflow::ArchiveRequestedFact {
                archived_at: 0.0,
            },
        ),
        NodeFact::RestoreRequested,
    ] {
        releashd::test_support::integration::workflow::append_single_fact(
            &store, &root, &fact, 100,
        )
        .await
        .unwrap();
        let records = read_session_records(&backend, &location).await.unwrap();
        assert!(records.iter().any(|record| record.fact == fact));
        use releashd::test_support::integration::sessions::{
            AgentSessionRepository, LocalAgentSessionRepository,
        };
        let loaded = LocalAgentSessionRepository::new(store.clone())
            .find("tree-session")
            .await
            .unwrap()
            .unwrap();
        let expected = if matches!(fact, NodeFact::ArchiveRequested(_)) {
            AgentSessionLifecycle::Archived
        } else {
            AgentSessionLifecycle::Paused
        };
        assert_eq!(loaded.session().lifecycle(), expected);
    }
}

const ISOLATED_TREE: &str = "00000000-0000-4000-8000-000000001916";

async fn isolated_session(
    directory: &tempfile::TempDir,
) -> (
    std::sync::Arc<LocalEventStore>,
    releashd::test_support::integration::workflow::IsolatedWorktree,
    NodeFactMeta,
    [releashd::test_support::integration::workflow::NodeFact; 2],
) {
    use releashd::test_support::integration::workflow::{
        append_single_fact, read_tree_records, seed_workflow_session_facts,
        ConversationInheritance, InheritedWorktree, IsolatedWorktree, NodeExecutionId, NodeFact,
        SessionInheritedFact, StartedFact, WorkflowSessionFactSeed,
    };
    let open = |name: &str| {
        LocalEventStore::open(LocalEventStoreConfig::production(
            directory.path().join(name),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap()
    };
    let template = open("template");
    seed_workflow_session_facts(
        &template,
        WorkflowSessionFactSeed {
            workflow_name: "workflow",
            request: "test",
            worktree_path: "/repo",
            provider: releashd::test_support::integration::providers::ProviderKind::Codex,
            workflow_execution_id: ISOLATED_TREE,
            node_execution_id: "child",
            session_id: "agent",
            initial_instruction_admitted: true,
        },
    )
    .await
    .unwrap();
    let store = open("sessions");
    let mut records = read_tree_records(&template, ISOLATED_TREE).await.unwrap();
    let isolated = IsolatedWorktree::for_attempt("/repo", &records[0].meta.node_execution_id, 1);
    let NodeFact::Started(root) = &mut records[0].fact else {
        panic!("missing root start")
    };
    use releashd::test_support::integration::workflow::{new_definition_id, parse_workflow_yaml};
    let definition = parse_workflow_yaml(
        "name: workflow
description: test
nodes:
  main:
    worktree: isolated
    sequence:
      children:
      - impl
  impl:
    session:
      provider: codex
      lifetime: singleton
",
    )
    .unwrap()
    .load(&mut new_definition_id)
    .unwrap();
    root.definition_id = definition.entry().clone();
    let child_id = definition.ids_by_display_name("impl")[0].clone();
    let header = root.root.as_mut().unwrap();
    header.repository_root = Some("/repo".into());
    header.definition = Some(definition);
    root.inheritance = ConversationInheritance::Never {
        worktree: Some(isolated.clone()),
    };
    let NodeFact::Started(child) = &mut records[1].fact else {
        panic!("missing child start")
    };
    child.definition_id = child_id;
    child.inheritance = ConversationInheritance::Fresh { worktree: None };
    let child = child.clone();
    for record in &records {
        append_single_fact(&store, &record.meta, &record.fact, record.timestamp_ms)
            .await
            .unwrap();
    }
    let next = NodeFactMeta {
        node_execution_id: NodeExecutionId::new("next".into()).unwrap(),
        attempt: 2,
        ..records[1].meta.clone()
    };
    let source = records[1].meta.node_execution_id.clone();
    let inheritance = [
        NodeFact::Started(StartedFact {
            inheritance: ConversationInheritance::Successor {
                source: source.clone(),
                worktree: InheritedWorktree::Ancestor(isolated.clone()),
            },
            ..child
        }),
        NodeFact::SessionInherited(SessionInheritedFact {
            session_id: "agent".into(),
            source,
        }),
    ];
    (store, isolated, next, inheritance)
}

pub(super) async fn rejected_session_inheritance(
    directory: &tempfile::TempDir,
) -> (std::sync::Arc<LocalEventStore>, NodeFactMeta) {
    use releashd::test_support::integration::workflow::{append_single_fact, NodeExecutionId};

    let (store, _, next, inheritance) = isolated_session(directory).await;
    for fact in &inheritance {
        append_single_fact(&store, &next, fact, 4).await.unwrap();
    }
    let rejected = NodeFactMeta {
        node_execution_id: NodeExecutionId::new("rejected".into()).unwrap(),
        attempt: 3,
        ..next.clone()
    };
    for fact in &inheritance {
        append_single_fact(&store, &rejected, fact, 5)
            .await
            .unwrap();
    }
    (store, next)
}

#[tokio::test]
pub async fn test_session読取_専用worktreeを持つ親の下で接続したsessionは引き継ぎ後も同じ作業場所を使う(
) {
    use releashd::test_support::integration::sessions::{
        workflow_location, AgentSessionRepository, LocalAgentSessionRepository,
    };
    use releashd::test_support::integration::workflow::append_single_fact;

    // Given
    let directory = tempfile::tempdir().unwrap();
    let (store, isolated, next, inheritance) = isolated_session(&directory).await;
    let repository = LocalAgentSessionRepository::new(store.clone());
    // When
    let first = repository.find("agent").await.unwrap().unwrap();
    // Then
    assert_eq!(first.session().worktree_path(), isolated.path);
    // Given
    for fact in &inheritance {
        append_single_fact(&store, &next, fact, 4).await.unwrap();
    }
    // When
    let inherited = repository.find("agent").await.unwrap().unwrap();
    // Then
    assert_eq!(
        inherited.session().tree_location(),
        &workflow_location(ISOLATED_TREE, "next")
    );
    assert_eq!(inherited.session().worktree_path(), isolated.path);
}
