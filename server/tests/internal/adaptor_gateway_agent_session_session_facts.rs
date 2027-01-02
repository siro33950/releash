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
        // Then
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

    // Given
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
        // When
        releashd::test_support::integration::workflow::append_single_fact(
            &store, &root, &fact, 100,
        )
        .await
        .unwrap();
        let records = read_session_records(&backend, &location).await.unwrap();
        // Then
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

use crate::session_inheritance_fixture::TREE as ISOLATED_TREE;

async fn isolated_session(
    directory: &tempfile::TempDir,
) -> (
    std::sync::Arc<LocalEventStore>,
    releashd::test_support::integration::workflow::IsolatedWorktree,
    NodeFactMeta,
    [releashd::test_support::integration::workflow::NodeFact; 2],
) {
    session_with_prompts(directory, "").await
}

async fn session_with_prompts(
    directory: &tempfile::TempDir,
    prompts: &str,
) -> (
    std::sync::Arc<LocalEventStore>,
    releashd::test_support::integration::workflow::IsolatedWorktree,
    NodeFactMeta,
    [releashd::test_support::integration::workflow::NodeFact; 2],
) {
    use releashd::test_support::integration::workflow::{IsolatedWorktree, NodeExecutionId};
    let root = NodeExecutionId::new(ISOLATED_TREE.into()).unwrap();
    let isolated = IsolatedWorktree::for_attempt("/repo", &root, 1);
    let fixture = crate::session_inheritance_fixture::connected_session(
        directory,
        "/repo",
        "/repo",
        &format!(
            "name: workflow
description: test
nodes:
  main: {{sequence: {{children: [{{stage: {{isolated: true, next: exit}}}}]}}}}
  stage:
    sequence:
      children:
      - impl: {{next: exit, lifetime: singleton}}
  impl:
    session:
      provider: codex
      model: model-a
      permission: bypass
      {prompts}
"
        ),
        Some(isolated.clone()),
    )
    .await;
    (
        fixture.store,
        isolated,
        fixture.next,
        [fixture.started, fixture.inherited],
    )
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

#[tokio::test]
async fn test_session読取_会話を引き継いだ呼び出しの専用worktreeを復元する() {
    use releashd::test_support::integration::sessions::{
        AgentSessionRepository, LocalAgentSessionRepository,
    };
    use releashd::test_support::integration::workflow::{append_single_fact, IsolatedWorktree};
    // Given
    let directory = tempfile::tempdir().unwrap();
    let fixture = crate::session_inheritance_fixture::connected_session(
        &directory,
        "/repo",
        "/repo",
        "name: workflow
description: test
nodes:
  main:
    sequence:
      children:
      - impl: {next: exit, lifetime: singleton, isolated: true}
  impl:
    session: {provider: codex}
",
        None,
    )
    .await;
    let repository = LocalAgentSessionRepository::new(fixture.store.clone());
    let first = repository.find("agent").await.unwrap().unwrap();
    let expected = IsolatedWorktree::for_attempt(
        "/repo",
        &fixture.next.node_execution_id,
        fixture.next.attempt,
    );
    for fact in [&fixture.started, &fixture.inherited] {
        append_single_fact(&fixture.store, &fixture.next, fact, 4)
            .await
            .unwrap();
    }
    // When
    let current = repository.find("agent").await.unwrap().unwrap();
    // Then
    assert_ne!(first.session().worktree_path(), expected.path);
    assert_eq!(current.session().worktree_path(), expected.path);
}

#[tokio::test]
async fn test_再開の起動_保存した定義からモデルと権限を復元する() {
    use releashd::test_support::integration::{sessions::*, workflow::SessionPermission};
    // Given
    let dir = tempfile::tempdir().unwrap();
    let (store, _, _, _) = isolated_session(&dir).await;
    let repo = LocalAgentSessionRepository::new(store);
    let mut current = repo.find("agent").await.unwrap().unwrap();
    current
        .session_mut()
        .associate_provider_session("history", None)
        .unwrap();
    current.session_mut().observe_provider_process_exit(Some(0));
    repo.save(current, "pause").await.unwrap();
    // When
    let restored = repo.find("agent").await.unwrap().unwrap();
    let options = resume_options(restored.session());
    // Then
    assert_eq!(
        options,
        ProviderLaunchOptions::new(
            Some("model-a".into()),
            Some(SessionPermission::Bypass),
            None
        )
    );
}

#[tokio::test]
async fn test_引き継ぎ_実行木の追記後に索引から三回目の接続先を引いて停止中も記録する() {
    use releashd::test_support::integration::{sessions::*, workflow::*};
    // Given
    let dir = tempfile::tempdir().unwrap();
    let (store, _, next, inheritance) = isolated_session(&dir).await;
    let repo = LocalAgentSessionRepository::new(store.clone());
    let third = NodeFactMeta {
        node_execution_id: NodeExecutionId::new("third".into()).unwrap(),
        attempt: 3,
        ..next.clone()
    };
    let last = successor_facts(inheritance.clone(), &next.node_execution_id);
    for (meta, facts) in [(next, inheritance), (third.clone(), last)] {
        append_facts(
            &store,
            &facts.map(|fact| PendingNodeFact {
                meta: meta.clone(),
                timestamp: 4.0,
                fact,
            }),
        )
        .await
        .unwrap();
        // When
        let recording = repo.find_for_activity("agent").await.unwrap().unwrap();
        let observation = releashd::test_support::integration::sessions::observe(
            recording,
            "agent",
            AgentSessionActivity::Working,
        )
        .unwrap();
        // Then
        assert_eq!(
            observation.location(),
            &workflow_location(ISOLATED_TREE, meta.node_execution_id.as_str())
        );
        repo.save_activity(observation, meta.node_execution_id.as_str())
            .await
            .unwrap();
        let records = read_tree_records(&store, ISOLATED_TREE).await.unwrap();
        let saved = records.last().unwrap();
        assert_eq!(saved.meta, meta);
        assert!(matches!(saved.fact, NodeFact::AgentActivityObserved(_)));
    }
    let mut current = repo.find("agent").await.unwrap().unwrap();
    current.session_mut().observe_provider_process_exit(Some(0));
    repo.save(current, "pause").await.unwrap();
    // When
    let recording = repo.find_for_activity("agent").await.unwrap().unwrap();
    let observation = releashd::test_support::integration::sessions::observe(
        recording,
        "agent",
        AgentSessionActivity::AwaitingAnswer,
    )
    .unwrap();
    assert!(matches!(
        repo.save_activity(observation.clone(), " ").await,
        Err(AgentSessionRepositoryError::InvalidRequest)
    ));
    repo.save_activity(observation, "paused").await.unwrap();
    // Then
    let records = read_tree_records(&store, ISOLATED_TREE).await.unwrap();
    let tail = records.last().unwrap();
    assert_eq!(tail.meta, third);
    assert!(
        matches!(&tail.fact,NodeFact::AgentActivityObserved(event) if event.activity==AgentSessionActivity::AwaitingAnswer)
    );
    assert_eq!(
        repo.find("agent")
            .await
            .unwrap()
            .unwrap()
            .session()
            .lifecycle(),
        AgentSessionLifecycle::Paused
    );
}

fn successor_facts(
    mut last: [releashd::test_support::integration::workflow::NodeFact; 2],
    previous: &releashd::test_support::integration::workflow::NodeExecutionId,
) -> [releashd::test_support::integration::workflow::NodeFact; 2] {
    use releashd::test_support::integration::workflow::{ConversationInheritance, NodeFact};
    let NodeFact::Started(start) = &mut last[0] else {
        unreachable!()
    };
    let ConversationInheritance::Successor { source, .. } = &mut start.inheritance else {
        unreachable!()
    };
    *source = previous.clone();
    let NodeFact::SessionInherited(connection) = &mut last[1] else {
        unreachable!()
    };
    connection.source = previous.clone();
    last
}

#[tokio::test]
async fn test_再開の起動_保存した本文は指定順に復元し欠損時も表示はできる() {
    use releashd::test_support::integration::sessions::*;
    // Given
    let dir = tempfile::tempdir().unwrap();
    let (store, _, _, _) = session_with_prompts(&dir, "prompts: {system: [b.md, a.md]}").await;
    let repo = LocalAgentSessionRepository::new(store.clone());
    let backend = FactLogReadBackend::Live(store);
    let location = locate_session(&backend, "agent").await.unwrap().unwrap();
    // When / Then
    assert!(matches!(
        repo.find("agent").await,
        Err(AgentSessionRepositoryError::Corrupt)
    ));
    read_session_context(&backend, &location).await.unwrap();
    // Given
    let db =
        rusqlite::Connection::open(dir.path().join("sessions/local-event-store.sqlite3")).unwrap();
    db.execute(
        "INSERT INTO started_facets(tree_id,path,body) VALUES (?1,'a.md','A'),(?1,'b.md','B')",
        [ISOLATED_TREE],
    )
    .unwrap();
    // When
    let mut current = repo.find("agent").await.unwrap().unwrap();
    current
        .session_mut()
        .associate_provider_session("history", None)
        .unwrap();
    current.session_mut().observe_provider_process_exit(Some(0));
    // Then
    assert_eq!(
        resume_options(current.session()),
        ProviderLaunchOptions::new(
            Some("model-a".into()),
            Some(releashd::test_support::integration::workflow::SessionPermission::Bypass),
            Some("B\n\nA".into())
        )
    );
}

#[tokio::test]
async fn test_再開の起動_本文テーブルを読めないときはストレージの失敗を返す() {
    use releashd::test_support::integration::sessions::*;
    // Given
    let dir = tempfile::tempdir().unwrap();
    let (store, _, _, _) = session_with_prompts(&dir, "prompts: {system: [a.md]}").await;
    let repo = LocalAgentSessionRepository::new(store.clone());
    let backend = FactLogReadBackend::Live(store);
    let location = locate_session(&backend, "agent").await.unwrap().unwrap();
    let db =
        rusqlite::Connection::open(dir.path().join("sessions/local-event-store.sqlite3")).unwrap();
    db.execute_batch("DROP TABLE started_facets").unwrap();
    // When
    let result = repo.find("agent").await;
    // Then
    read_session_context(&backend, &location).await.unwrap();
    assert!(matches!(result, Err(AgentSessionRepositoryError::Store(_))));
}
