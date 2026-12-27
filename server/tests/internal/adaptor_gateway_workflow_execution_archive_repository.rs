use releashd::test_support::integration::workflow::ExecutionTreeArchiveRepository;

use releashd::test_support::integration::persistence::LocalEventStore;
use releashd::test_support::integration::persistence::LocalEventStoreConfig;
use releashd::test_support::integration::workflow::ExecutionTreeArchiveFactRepository;
use releashd::test_support::integration::workflow::ExecutionTreeArchiveRecord;
use releashd::test_support::integration::workflow::ExecutionTreeId;
use releashd::test_support::integration::workflow::FactLogReadBackend;
use releashd::test_support::integration::workflow::NodeFact;
use releashd::test_support::integration::workflow::WorkflowError;
use std::sync::Arc;

use releashd::test_support::integration::providers::ProviderKind;
use releashd::test_support::integration::workflow::NodeFactMeta;
use releashd::test_support::integration::workflow::SessionExecutionTreeRootFacts;

fn fixture() -> (
    tempfile::TempDir,
    Arc<LocalEventStore>,
    ExecutionTreeArchiveFactRepository,
    NodeFactMeta,
) {
    let directory = tempfile::tempdir().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().into(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let facts = SessionExecutionTreeRootFacts::new(
        "00000000-0000-4000-8000-000000000001",
        releashd::test_support::integration::workflow::new_definition_id(),
        "/repo",
        "/repo",
        ProviderKind::Codex,
        None,
    )
    .unwrap();
    let meta = facts.meta.clone();
    let facts = facts.into_facts();
    releashd::test_support::integration::workflow::append_fact_batch_for_seed(
        &store,
        &facts[..2],
        1,
        "seed-archive",
    )
    .unwrap();
    let repository = ExecutionTreeArchiveFactRepository::new(store.clone());
    (directory, store, repository, meta)
}

#[tokio::test]
pub async fn test_実行木archive_未完了の木をアーカイブして時刻を事実から読む() {
    // Given
    let (directory, _store, repository, meta) = fixture();
    let id = ExecutionTreeId::new(meta.tree_id.clone()).unwrap();
    // When / Then
    repository.archive(&id, 123.456789).await.unwrap();
    let records = repository
        .archive_snapshot_for(std::slice::from_ref(&meta.tree_id))
        .await
        .unwrap()
        .records;
    assert_eq!(
        records,
        vec![ExecutionTreeArchiveRecord {
            execution_id: meta.tree_id.clone(),
            archived_at: 123.456789,
        }]
    );
    repository.archive(&id, 200.0).await.unwrap();
    assert_eq!(
        repository
            .archive_snapshot_for(&[meta.tree_id])
            .await
            .unwrap()
            .records,
        records
    );
    assert!(!directory
        .path()
        .join("workflow_execution_archives.json")
        .exists());
}

#[tokio::test]
pub async fn test_実行木restore_終了状態を保ちsessionはpausedになる() {
    // Given
    let (_directory, store, repository, meta) = fixture();
    let id = ExecutionTreeId::new(meta.tree_id.clone()).unwrap();
    releashd::test_support::integration::workflow::append_single_fact(
        &store,
        &meta,
        &NodeFact::ExecutionCompleted,
        2,
    )
    .await
    .unwrap();
    repository.archive(&id, 3.0).await.unwrap();
    // When
    repository.restore(&id, 4.0).await.unwrap();
    // Then
    assert!(repository
        .archive_snapshot_for(std::slice::from_ref(&meta.tree_id))
        .await
        .unwrap()
        .records
        .is_empty());
    let records =
        releashd::test_support::integration::workflow::read_tree_records(&store, &meta.tree_id)
            .await
            .unwrap();
    let (_, folded) =
        releashd::test_support::integration::workflow::ExecutionTreeFold::from_records(
            &meta.tree_id,
            &records,
        )
        .unwrap()
        .unwrap();
    assert_eq!(
        folded.sessions()["00000000-0000-4000-8000-000000000001"].lifecycle(),
        releashd::test_support::integration::sessions::AgentSessionLifecycle::Paused
    );
    assert!(!records
        .iter()
        .any(|record| matches!(record.fact, NodeFact::ResumeRequested)));
}

#[tokio::test]
pub async fn test_実行木restore_archiveされていない実行に終了事実を追加しない() {
    // Given
    let (_directory, store, repository, meta) = fixture();
    let before =
        releashd::test_support::integration::workflow::read_tree_records(&store, &meta.tree_id)
            .await
            .unwrap();
    // When
    repository
        .restore(&ExecutionTreeId::new(meta.tree_id.clone()).unwrap(), 2.0)
        .await
        .unwrap();
    // Then
    assert_eq!(
        releashd::test_support::integration::workflow::read_tree_records(&store, &meta.tree_id)
            .await
            .unwrap(),
        before
    );
}

#[tokio::test]
pub async fn test_実行木archive対象_消失pathでも末尾スラッシュを正規化する() {
    // Given
    let (_directory, _store, repository, meta) = fixture();
    // When / Then
    assert_eq!(
        repository
            .worktree_target_page("/repo/", None)
            .await
            .unwrap()[0]
            .execution_id,
        meta.tree_id
    );
    assert!(repository
        .worktree_target_page("/repo-other", None)
        .await
        .unwrap()
        .is_empty());
}

#[cfg(unix)]
#[tokio::test]
pub async fn test_実行木archive対象_git削除と同じ実体のpathとworkspace表記を照合する() {
    // Given
    let (directory, store, repository, _) = fixture();
    let worktree = directory.path().join("worktree");
    std::fs::create_dir(&worktree).unwrap();
    let alias = directory.path().join("alias");
    std::os::unix::fs::symlink(&worktree, &alias).unwrap();
    for (id, workspace, path) in [
        (
            "session-path",
            "/workspace".to_string(),
            worktree.to_string_lossy().into_owned(),
        ),
        (
            "session-workspace",
            worktree.to_string_lossy().into_owned(),
            "/isolated".to_string(),
        ),
        (
            "session-alias",
            "/workspace".to_string(),
            alias.to_string_lossy().into_owned(),
        ),
    ] {
        let facts = SessionExecutionTreeRootFacts::new(
            id,
            releashd::test_support::integration::workflow::new_definition_id(),
            workspace,
            path,
            ProviderKind::Codex,
            None,
        )
        .unwrap();
        releashd::test_support::integration::workflow::append_fact_batch_for_seed(
            &store,
            &facts.into_facts(),
            1,
            id,
        )
        .unwrap();
    }
    // When / Then
    for input in [
        format!("{}/", worktree.display()),
        format!("{}/./", alias.display()),
    ] {
        let mut ids = repository
            .worktree_target_page(&input, None)
            .await
            .unwrap()
            .into_iter()
            .map(|target| target.execution_id)
            .collect::<Vec<_>>();
        ids.sort();
        assert_eq!(ids, ["session-alias", "session-path", "session-workspace"]);
    }
    let invalid = directory.path().join("symlink-loop");
    std::os::unix::fs::symlink(&invalid, &invalid).unwrap();
    assert!(repository
        .worktree_target_page(invalid.to_str().unwrap(), None)
        .await
        .is_err());
}

#[tokio::test]
pub async fn test_archive候補_履歴や定義をfoldせずページングしgcではarchive済みを除外する() {
    // Given
    let (_directory, store, repository, meta) = fixture();
    for index in 0..260 {
        let id = format!("tree-{index:03}");
        let facts = SessionExecutionTreeRootFacts::new(
            &id,
            releashd::test_support::integration::workflow::new_definition_id(),
            "/repo",
            "/repo",
            ProviderKind::Codex,
            None,
        )
        .unwrap();
        let meta = facts.meta.clone();
        let mut rows = facts
            .into_facts()
            .iter()
            .map(|(meta, fact)| {
                releashd::test_support::integration::workflow::pending_single_fact(meta, fact, 1)
                    .unwrap()
            })
            .collect::<Vec<_>>();
        rows[0].row.detail = rows[0]
            .row
            .detail
            .replace("\"definition\":{", "\"unreadableDefinition\":{");
        let mut corrupt = releashd::test_support::integration::workflow::pending_single_fact(
            &meta,
            &NodeFact::ExecutionCompleted,
            2,
        )
        .unwrap();
        corrupt.row.event_type = "process_exited".into();
        corrupt.row.detail = "broken history".into();
        rows.push(corrupt);
        releashd::test_support::integration::workflow::append_pending_rows(&store, rows)
            .await
            .unwrap();
    }
    releashd::test_support::integration::workflow::append_single_fact(
        &store,
        &meta,
        &NodeFact::ExecutionCompleted,
        2,
    )
    .await
    .unwrap();
    repository
        .archive(&ExecutionTreeId::new(&meta.tree_id).unwrap(), 3.0)
        .await
        .unwrap();
    // When
    let mut ids = Vec::new();
    let mut after = None;
    loop {
        let page = repository.candidate_page(after.as_deref()).await.unwrap();
        assert!(page.len() <= 128);
        let Some(last) = page.last() else { break };
        assert!(
            after.as_ref().is_none_or(|id| id < &last.execution_id),
            "archive cursor did not advance: {after:?} -> {}",
            last.execution_id
        );
        after = Some(last.execution_id.clone());
        ids.extend(page.into_iter().map(|target| target.execution_id));
    }
    // Then
    assert_eq!(
        ids,
        (0..260)
            .map(|index| format!("tree-{index:03}"))
            .collect::<Vec<_>>()
    );
    assert!(!ids.contains(&meta.tree_id));
    let mut count = 0;
    let mut after = None;
    loop {
        let page = repository
            .worktree_target_page("/repo", after.as_deref())
            .await
            .unwrap();
        assert!(page.len() <= 128);
        let Some(last) = page.last() else { break };
        assert!(
            after.as_ref().is_none_or(|id| id < &last.execution_id),
            "archive cursor did not advance: {after:?} -> {}",
            last.execution_id
        );
        after = Some(last.execution_id.clone());
        count += page.len();
    }
    assert_eq!(count, 261);
}

#[cfg(unix)]
#[tokio::test]
pub async fn test_worktreearchive候補_対象外の壊れたpathを解決せずページ内の対象だけを返す() {
    // Given
    let (directory, store, repository, meta) = fixture();
    let broken = directory.path().join("broken");
    std::os::unix::fs::symlink(&broken, &broken).unwrap();
    for index in 0..260 {
        let id = format!("other-{index:03}");
        let facts = SessionExecutionTreeRootFacts::new(
            &id,
            releashd::test_support::integration::workflow::new_definition_id(),
            broken.to_str().unwrap(),
            broken.to_str().unwrap(),
            ProviderKind::Codex,
            None,
        )
        .unwrap();
        releashd::test_support::integration::workflow::append_fact_batch_for_seed(
            &store,
            &facts.into_facts(),
            1,
            &id,
        )
        .unwrap();
    }
    // When / Then
    let page = repository
        .worktree_target_page("/repo", None)
        .await
        .unwrap();
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].execution_id, meta.tree_id);
    assert!(repository
        .worktree_target_page("/repo", Some(&meta.tree_id))
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
pub async fn test_repository所属の記録_追記を繰り返さず再読込後も同じ所属を返す() {
    // Given
    let (directory, store, repository, meta) = fixture();
    let before =
        releashd::test_support::integration::workflow::read_tree_records(&store, &meta.tree_id)
            .await
            .unwrap();
    // When
    repository
        .record_repository_root(&meta.tree_id, "/owner", 2.0)
        .await
        .unwrap();
    repository
        .record_repository_root(&meta.tree_id, "/owner", 3.0)
        .await
        .unwrap();
    let reader = ExecutionTreeArchiveFactRepository::from_backend(FactLogReadBackend::ReadOnly(
        releashd::test_support::integration::persistence::LocalEventReadStore::open(
            directory.path(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        )
        .unwrap(),
    ));
    // Then
    let after =
        releashd::test_support::integration::workflow::read_tree_records(&store, &meta.tree_id)
            .await
            .unwrap();
    assert_eq!(&after[..before.len()], before);
    assert_eq!(after.len(), before.len() + 1);
    assert_eq!(
        after.last().unwrap().fact,
        NodeFact::RepositoryRootObserved("/owner".into())
    );
    assert_eq!(
        reader.candidate_page(None).await.unwrap()[0]
            .repository_root
            .as_deref(),
        Some("/owner")
    );
    assert_eq!(
        reader
            .location(&meta.tree_id)
            .await
            .unwrap()
            .repository_root
            .as_deref(),
        Some("/owner")
    );
    assert!(repository
        .record_repository_root(&meta.tree_id, "/other", 4.0)
        .await
        .is_err());
    assert!(repository
        .record_repository_root("missing", "/owner", 4.0)
        .await
        .is_err());
    assert_eq!(
        releashd::test_support::integration::workflow::read_tree_records(&store, &meta.tree_id)
            .await
            .unwrap(),
        after
    );
}

#[tokio::test]
pub async fn test_repository所属の記録_読取専用では保存失敗を返す() {
    // Given
    let (directory, _store, _repository, meta) = fixture();
    let reader = ExecutionTreeArchiveFactRepository::from_backend(FactLogReadBackend::ReadOnly(
        releashd::test_support::integration::persistence::LocalEventReadStore::open(
            directory.path(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        )
        .unwrap(),
    ));
    // When / Then
    assert!(reader
        .record_repository_root(&meta.tree_id, "/owner", 2.0)
        .await
        .is_err());
    assert!(reader
        .location(&meta.tree_id)
        .await
        .unwrap()
        .repository_root
        .is_none());
}

#[tokio::test]
pub async fn test_archive読取_実経路で失敗分類を保持する() {
    use releashd::test_support::integration::persistence::ReadFailure;
    use releashd::test_support::integration::transport::classified_error;
    // Given
    let (_directory, store, repository, meta) = fixture();
    let id = ExecutionTreeId::new(meta.tree_id.clone()).unwrap();
    for (failure, expected) in ReadFailure::cases() {
        for operation in 0..4 {
            store.fail_next_read(failure.clone());
            // When
            let result = match operation {
                0 => repository.candidate_page(None).await.map(|_| ()),
                1 => repository.location(&meta.tree_id).await.map(|_| ()),
                2 => repository.archive(&id, 2.0).await,
                _ => {
                    repository
                        .append(&meta.tree_id, NodeFact::RestoreRequested, 2.0)
                        .await
                }
            };
            // Then
            assert_eq!(
                classified_error(result.unwrap_err()).code,
                expected,
                "operation {operation}"
            );
        }
    }
}

#[tokio::test]
pub async fn test_archive候補_repo補完の期限と取消を保持し次のpathへ進まない() {
    use releashd::test_support::integration::platform::Cancellation;
    use releashd::test_support::integration::platform::Deadline;
    use releashd::test_support::integration::platform::OperationContext;
    use releashd::test_support::integration::platform::OperationStopped;
    use releashd::test_support::integration::transport::ConnectFailure;
    use std::sync::atomic::AtomicUsize;
    use std::sync::atomic::Ordering;
    use std::time::Duration;
    use std::time::Instant;
    struct CountCancelled(AtomicUsize);
    impl Cancellation for CountCancelled {
        fn is_cancelled(&self) -> bool {
            self.0.fetch_add(1, Ordering::SeqCst);
            true
        }
    }
    for expire in [false, true] {
        // Given: store読取の待機中にcontextを切り替え、repo補完で初めて停止させる。
        let (_directory, store, repository, _) = fixture();
        let mut blockers = Vec::new();
        let mut releases = Vec::new();
        for index in 0..releashd::test_support::integration::persistence::READER_POOL_SIZE {
            let store = store.clone();
            let (started, ready) = tokio::sync::oneshot::channel();
            let (release, wait) = std::sync::mpsc::channel();
            blockers.push(tokio::spawn(async move {
                store
                    .submit_query(move |_| {
                        started.send(()).unwrap();
                        wait.recv()
                            .expect("archive candidate poll dropped the reader release sender");
                        Ok(())
                    })
                    .await
                    .unwrap();
            }));
            tokio::time::timeout(Duration::from_secs(2),ready).await.unwrap_or_else(|_|panic!("waiting for archive reader {index} to start its query; {} readers already blocked",releases.len())).unwrap();
            releases.push(release);
        }
        let mut page = Box::pin(repository.candidate_page(None));
        assert!(futures_util::poll!(&mut page).is_pending());
        for release in releases {
            release.send(()).unwrap();
        }
        for blocker in blockers {
            blocker.await.unwrap();
        }
        let cancellation = Arc::new(CountCancelled(AtomicUsize::new(0)));
        let context = OperationContext::new(
            expire.then(|| Deadline::new(Instant::now())),
            cancellation.clone(),
        );
        // When
        let error = releashd::test_support::integration::platform::scope(context, page)
            .await
            .unwrap_err();
        // Then
        let expected = if expire {
            OperationStopped::Expired
        } else {
            OperationStopped::Cancelled
        };
        assert!(error == WorkflowError::from(expected));
        assert_eq!(
            error.connect_code(),
            releashd::test_support::integration::platform::TechnicalFailure::from(expected)
                .connect_code()
        );
        assert_eq!(cancellation.0.load(Ordering::SeqCst), usize::from(!expire));
    }
}

#[tokio::test]
async fn test_所属不明の木_id指定は見つからず一覧は空白と壊れた所属を除く() {
    // Given
    let (directory, _store, repository, meta) = fixture();
    let id = ExecutionTreeId::new(meta.tree_id.clone()).unwrap();
    let db =
        rusqlite::Connection::open(directory.path().join("local-event-store.sqlite3")).unwrap();
    let original: String = db
        .query_row("SELECT detail FROM node_events WHERE seq=1", [], |r| {
            r.get(0)
        })
        .unwrap();
    for field in ["workspaceIdentity", "worktreePath", "malformed"] {
        let mut root: serde_json::Value = serde_json::from_str(&original).unwrap();
        root["root"][field] = "  ".into();
        let detail = if field == "malformed" {
            "{".into()
        } else {
            root.to_string()
        };
        // When
        db.execute("UPDATE node_events SET detail=?1 WHERE seq=1", [detail])
            .unwrap();
        // Then
        for error in [
            repository.location(id.as_str()).await.unwrap_err(),
            repository.archive(&id, 2.0).await.unwrap_err(),
            repository.restore(&id, 3.0).await.unwrap_err(),
            repository
                .record_repository_root(id.as_str(), "/repo", 4.0)
                .await
                .unwrap_err(),
        ] {
            assert!(
                matches!(error, WorkflowError::NotFound(ref missing) if missing == id.as_str()),
                "{error:?}"
            );
        }
        assert!(repository.candidate_page(None).await.unwrap().is_empty());
        assert!(repository
            .worktree_target_page("/repo", None)
            .await
            .unwrap()
            .is_empty());
    }
    db.execute("UPDATE node_events SET detail=?1 WHERE seq=1", [&original])
        .unwrap();
    db.execute(
        "WITH RECURSIVE ids(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM ids WHERE n<128)
        INSERT INTO node_events SELECT printf('!%03d', n), seq, node_execution_id, parent_id,
        node_name, kind, attempt, event_type, session_id, '{}', timestamp FROM node_events, ids
        WHERE tree_id=?1 AND seq=1",
        [id.as_str()],
    )
    .unwrap();
    for page in [
        repository.candidate_page(None).await.unwrap(),
        repository
            .worktree_target_page("/repo", None)
            .await
            .unwrap(),
    ] {
        assert_eq!(page.len(), 1);
        assert_eq!(page[0].execution_id, id.as_str());
    }
}
