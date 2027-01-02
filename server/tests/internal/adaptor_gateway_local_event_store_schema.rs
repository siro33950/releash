use releashd::test_support::integration::persistence::table_columns;

use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

use releashd::test_support::integration::persistence::LocalEventStore;
use releashd::test_support::integration::persistence::LocalEventStoreConfig;

use releashd::test_support::integration::persistence::StoreLayout;

use releashd::test_support::integration::transport::open_existing_writer;

fn open_store(root: &Path) -> Arc<LocalEventStore> {
    LocalEventStore::open(LocalEventStoreConfig::production(
        root.to_path_buf(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .expect("file-backed local event store")
}

fn database_path(root: &Path) -> PathBuf {
    StoreLayout::new(root).database_path()
}

#[test]
pub fn test_スキーマ検査_v9の新規storeと再起動で用途を失ったmetadataを持たない() {
    // Given
    let root = tempfile::tempdir().unwrap();
    // When / Then
    for _ in 0..2 {
        drop(open_store(root.path()));
        let connection = open_existing_writer(
            &database_path(root.path()),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        )
        .unwrap();
        assert_eq!(
            table_columns(&connection, "store_metadata").unwrap(),
            [
                "id",
                "schema_version",
                "installation_id",
                "created_at_ms",
                "next_global_sequence",
                "health",
            ]
        );
        releashd::test_support::integration::persistence::validate_current_schema(&connection)
            .unwrap();
    }
}

fn downgrade_to_v8(db: &rusqlite::Connection) {
    db.execute_batch("DROP TABLE started_facets;
        UPDATE node_events SET detail = json_remove(detail, '$.root.definition.prompts_fixed') WHERE seq = 1;
        ALTER TABLE store_metadata RENAME TO newer;
        CREATE TABLE store_metadata (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            schema_version INTEGER NOT NULL CHECK (schema_version = 8),
            installation_id TEXT NOT NULL,
            created_at_ms INTEGER NOT NULL CHECK (created_at_ms >= 0),
            next_global_sequence INTEGER NOT NULL CHECK (next_global_sequence >= 1),
            health TEXT NOT NULL CHECK (health = 'ok'));
        INSERT INTO store_metadata SELECT id,8,installation_id,created_at_ms,next_global_sequence,health FROM newer;
        DROP TABLE newer;
        PRAGMA user_version = 8;").unwrap();
}

async fn append_event(store: &LocalEventStore, key: &str) {
    use releashd::test_support::integration::{
        platform::{
            CommitIdentity, CommitOperationKind, ExpectedStreamHead, IdempotencyBinding,
            LocalAtomicBatch, LocalDomainEvent, StreamId, StreamVersion, UncommittedDomainEvent,
        },
        providers::ProviderLifecycleEvent,
        repository::LocalEventTransactionRepository,
    };
    let stream_id = StreamId::provider_lifecycle(key).unwrap();
    store
        .commit_batch(LocalAtomicBatch {
            commit_id: CommitIdentity::parse(key).unwrap(),
            idempotency: IdempotencyBinding {
                installation_id: store.installation_id().into(),
                operation_kind: CommitOperationKind::Projection,
                idempotency_key: key.into(),
                payload_hash: [15; 32],
            },
            expected_heads: vec![ExpectedStreamHead {
                stream_id: stream_id.clone(),
                expected: StreamVersion::zero(),
            }],
            events: vec![UncommittedDomainEvent {
                stream_id,
                event: LocalDomainEvent::ProviderLifecycle(ProviderLifecycleEvent::StopObserved {
                    binding_id: key.into(),
                }),
                occurred_at_ms: 1000,
            }],
            state_mutations: Vec::new(),
        })
        .await
        .unwrap();
}

#[test]
fn test_スキーマ移行_v8の不整合を拒否し移行途中の失敗では旧版を保つ() {
    use releashd::test_support::integration::persistence::LocalEventStoreOpenError::{
        SchemaEvolutionFailed, StoreValidationFailed,
    };
    for (setup, expected) in [
        (
            "CREATE TABLE started_facets(id INTEGER)",
            StoreValidationFailed,
        ),
        (
            "CREATE VIEW started_facets AS SELECT 1",
            SchemaEvolutionFailed,
        ),
    ] {
        // Given
        let root = tempfile::tempdir().unwrap();
        drop(open_store(root.path()));
        let db = rusqlite::Connection::open(database_path(root.path())).unwrap();
        downgrade_to_v8(&db);
        db.execute_batch(setup).unwrap();
        // When
        let result = LocalEventStore::open(LocalEventStoreConfig::production(
            root.path().into(),
            Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ));
        // Then
        assert_eq!(result.err(), Some(expected));
        assert_eq!(
            db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
                .unwrap(),
            8
        );
        assert_eq!(
            db.query_row("SELECT schema_version FROM store_metadata", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            8
        );
        assert!(table_columns(&db, "store_metadata_v8").unwrap().is_empty());
    }
}

#[tokio::test]
async fn test_スキーマ移行_v8の移行後も既存の実行と識別子を保ち開始時の本文を記録できる() {
    use releashd::test_support::integration::workflow::{self as wf, ExecutionTreeRepository};
    // Given
    let root = tempfile::tempdir().unwrap();
    let old_store = open_store(root.path());
    let command = wf::parse_workflow_yaml(
        "name: old\ndescription: test\nnodes:\n  main: {command: {run: echo}}",
    )
    .unwrap();
    let old = wf::persist_started_workflow(&old_store, command, "/repo", "/repo".into()).await;
    let old_id = wf::ExecutionTreeId::new(&old.id).unwrap();
    append_event(&old_store, "before-migration").await;
    drop(old_store);
    let db = rusqlite::Connection::open(database_path(root.path())).unwrap();
    downgrade_to_v8(&db);
    let installation: String = db
        .query_row("SELECT installation_id FROM store_metadata", [], |r| {
            r.get(0)
        })
        .unwrap();
    drop(db);
    let path = "prompts/instructions/policy-confirmation.md";
    let workflow = wf::parse_workflow_yaml(&format!("name: review\ndescription: test\nnodes:\n  main: {{session: {{provider: codex, prompts: {{user: [{path}]}}}}}}")).unwrap();

    // When
    let store = open_store(root.path());
    let started = wf::persist_started_workflow(&store, workflow, "/repo", "/repo".into()).await;
    append_event(&store, "after-migration").await;
    drop(store);
    let repo = wf::ExecutionTreeFactRepository::new(Some(open_store(root.path())));
    let prompts = repo.find_started_prompts(&started).await.unwrap();
    let (restored, _) = repo.find(&old_id).await.unwrap().unwrap();

    // Then
    assert!(restored.is_active());
    assert_eq!(restored.node_executions[0].id, old.node_executions[0].id);
    assert_eq!(
        prompts.contents()[&wf::PromptPath::new(path).unwrap()],
        std::fs::read_to_string(wf::builtin_directory().join(path)).unwrap()
    );
    let db = rusqlite::Connection::open(database_path(root.path())).unwrap();
    assert_eq!(
        db.query_row(
            "SELECT global_sequence FROM events WHERE commit_id = 'after-migration'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        2
    );
    assert_eq!(
        db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
            .unwrap(),
        9
    );
    assert_eq!(
        db.query_row(
            "SELECT installation_id,schema_version FROM store_metadata",
            [],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        )
        .unwrap(),
        (installation, 9)
    );
}

#[test]
fn test_スキーマ検査_v9の本文テーブルの欠損を再作成せず起動を拒否する() {
    use releashd::test_support::integration::persistence::LocalEventStoreOpenError;
    // Given
    let root = tempfile::tempdir().unwrap();
    drop(open_store(root.path()));
    let db = rusqlite::Connection::open(database_path(root.path())).unwrap();
    db.execute_batch("DROP TABLE started_facets").unwrap();
    // When
    let result = LocalEventStore::open(LocalEventStoreConfig::production(
        root.path().into(),
        Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ));
    // Then
    assert!(matches!(
        result,
        Err(LocalEventStoreOpenError::StoreValidationFailed)
    ));
    assert!(table_columns(&db, "started_facets").unwrap().is_empty());
}
