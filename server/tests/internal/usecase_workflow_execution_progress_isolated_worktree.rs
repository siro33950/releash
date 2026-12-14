use crate::usecase_workflow_execution_progress_test_helpers::*;
use releashd::test_support::integration::platform::FailureRecordStore;
use releashd::test_support::integration::providers::ProviderExecutionTreeStopTransaction;
use releashd::test_support::integration::workflow::current_timestamp;
use releashd::test_support::integration::workflow::ManagedWorktreeService;
use releashd::test_support::integration::workflow::NodeExecutionStatus;
use releashd::test_support::integration::workflow::NodeKindName;
use releashd::test_support::integration::workflow::NodeStart;
use releashd::test_support::integration::workflow::RuntimeExecutionState;
use releashd::test_support::integration::workflow::WorkflowError;
use releashd::test_support::integration::workflow::{
    self, NodeExecutionId, WorkflowTechnicalFailure,
};
use std::sync::Arc;

use releashd::test_support::integration::workflow::NodeFact;
use releashd::test_support::integration::workflow::NodeProcessPresence;
use std::sync::atomic::Ordering;

#[tokio::test]
pub async fn test_隔離起動_commandのcwdと環境変数は生成済みworktreeを指す() {
    // Given
    let (fixture, root) = Fixture::with_repository();

    // When
    let execution_id = fixture.start_at("  main: {sequence: {children: [work]}}\n  work:\n    worktree: isolated\n    command: |\n      pwd -P\n      printf '%s\\n' \"$RELEASH_WORKTREE_PATH\"", &root).await;
    let artifact = fixture.command_artifact(&execution_id).await;

    // Then
    let path = artifact["worktree"]["path"].as_str().unwrap();
    assert_ne!(path, root);
    assert_eq!(artifact["stdout"], format!("{path}\n{path}\n"));
    assert_eq!(artifact["ok"], true);
    let repo = git2::Repository::open(path).unwrap();
    assert_eq!(
        repo.head().unwrap().shorthand().unwrap(),
        artifact["worktree"]["branch"].as_str().unwrap()
    );
    let records = releashd::test_support::integration::workflow::read_tree_records(
        &fixture.store,
        &execution_id,
    )
    .await
    .unwrap();
    let spawned = records
        .iter()
        .find_map(|record| match &record.fact {
            NodeFact::CommandSpawned(value) => Some(value),
            _ => None,
        })
        .unwrap();
    assert_eq!(spawned.shell.as_deref(), Some("/bin/sh"));
    assert_eq!(spawned.cwd.as_deref(), Some(path));
    assert_eq!(
        records
            .iter()
            .filter(|record| matches!(record.fact, NodeFact::CommandSpawned(_)))
            .count(),
        1
    );
}

#[tokio::test]
pub async fn test_隔離復旧_生成後かつ起動記録前のleafと合成子を同一attemptで起動する() {
    for nodes in [
        "  main: {worktree: isolated, session: {provider: codex, facets: {instruction: policy-confirmation}}}",
        "  main:\n    worktree: isolated\n    command: |\n      pwd -P\n      printf '%s\\n' \"$RELEASH_WORKTREE_PATH\"",
        "  main: {worktree: isolated, sequence: {children: [work]}}\n  work: {session: {provider: codex, facets: {instruction: policy-confirmation}}}",
        "  main: {worktree: isolated, fanout: {children: [work]}}\n  work: {session: {provider: codex, facets: {instruction: policy-confirmation}}}",
    ] {
        // Given
        let (fixture, root) = Fixture::with_repository();
        let started = fixture.persist_started(nodes, &root).await;
        let node = &started.node_executions[0];
        let worktree = node.inheritance.own_worktree().unwrap();
        fixture.host.isolated.ensure_created(&root, worktree).await.unwrap();
        std::fs::write(format!("{}/keep", worktree.path), "uncommitted").unwrap();
        let before = releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &started.id).await.unwrap();
        assert!(!before.iter().any(|record| matches!(record.fact, NodeFact::SessionAttached(_) | NodeFact::CommandSpawned(_))));
        let restored = fixture.restarted_host();

        // When
        reconcile_startup(&restored, &fixture.app).await.unwrap();

        // Then
        if node.kind == NodeKindName::Command {
            let artifact = fixture.command_artifact(&started.id).await;
            assert_eq!(artifact["stdout"], format!("{0}\n{0}\n", worktree.path));
        } else {
            let prepared = fixture.sessions.prepared.lock().unwrap();
            assert_eq!(prepared.len(), 1);
            assert_eq!(prepared[0].0, root);
            assert_eq!(prepared[0].1, worktree.path);
            if node.kind == NodeKindName::Session {
                assert_eq!(prepared[0].2, node.id.as_str());
            }
            assert_eq!(fixture.sessions.activated.lock().unwrap().len(), 1);
        }
        let folded = releashd::test_support::integration::workflow::fold_tree_from(
            &releashd::test_support::integration::workflow::FactLogReadBackend::Live(fixture.store.clone()),
            &started.id,
        ).await.unwrap().unwrap();
        let attempts = folded.aggregate.node_executions.iter().filter(|attempt| attempt.node_name == "main").collect::<Vec<_>>();
        assert_eq!(attempts.len(), 1);
        assert_eq!(attempts[0].id, node.id);
        assert_eq!(attempts[0].attempt, 1);
        assert_eq!(attempts[0].inheritance.own_worktree(), Some(worktree));
        assert!(attempts.iter().all(|attempt| matches!(attempt.status, NodeExecutionStatus::Running | NodeExecutionStatus::Completed)));
        assert_eq!(std::fs::read_to_string(format!("{}/keep", worktree.path)).unwrap(), "uncommitted");
    }
}

#[tokio::test]
pub async fn test_隔離起動_合成子の生成後に同じcwdとroot所属でsessionを準備する() {
    // Given
    let fixture = Fixture::new(0);

    // When
    let execution_id = fixture.start("  main: {worktree: isolated, fanout: {children: [one, two]}}\n  one: {session: {provider: codex, facets: {instruction: policy-confirmation}}}\n  two: {session: {provider: codex, facets: {instruction: policy-confirmation}}}").await;

    // Then
    {
        let generated = fixture.worktrees.calls.lock().unwrap();
        assert_eq!(generated.len(), 1);
        assert_eq!(generated[0].0, "/repo-worktrees/development");
        let prepared = fixture.sessions.prepared.lock().unwrap();
        assert_eq!(prepared.len(), 2);
        assert!(prepared.iter().all(|(workspace, cwd, _)| workspace
            == "/repo-worktrees/development"
            && cwd == &generated[0].1.path));
        assert_eq!(fixture.sessions.activated.lock().unwrap().len(), 2);
    }
    let records = releashd::test_support::integration::workflow::read_tree_records(
        &fixture.store,
        &execution_id,
    )
    .await
    .unwrap();
    assert!(records.iter().all(|record| {
        !releashd::test_support::integration::workflow::event_type(&record.fact)
            .starts_with("isolated_worktree")
    }));
}

#[tokio::test]
pub async fn test_隔離起動_生成失敗後は自動で新しいattemptだけを起動する() {
    // Given
    let fixture = Fixture::new(1);

    // When
    let execution_id = fixture.start("  main: {sequence: {children: [work]}}\n  work: {worktree: isolated, session: {provider: codex, facets: {instruction: policy-confirmation}}}").await;
    fixture.wait_startup_retries().await;

    // Then
    let snapshot = fixture
        .host
        .progress
        .test_load_execution(&execution_id)
        .await
        .unwrap();
    let attempts = snapshot
        .node_executions
        .iter()
        .filter(|node| node.node_name == "work")
        .collect::<Vec<_>>();
    let failures = releashd::test_support::integration::platform::shared_store()
        .records(attempts[0].id.as_str());
    assert!(failures
        .iter()
        .all(|failure| failure.record.operation != "workflow_node_start"));
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0].status, NodeExecutionStatus::Completed);
    assert_eq!(
        attempts[0]
            .superseded_by
            .as_ref()
            .map(NodeExecutionId::as_str),
        Some(attempts[1].id.as_str())
    );
    assert!(!attempts[0].status.is_active());
    assert_eq!(attempts[1].status, NodeExecutionStatus::Running);
    assert_eq!(attempts[1].attempt, 2);
    assert_ne!(
        attempts[0].inheritance.own_worktree(),
        attempts[1].inheritance.own_worktree()
    );
    assert_eq!(fixture.worktrees.calls.lock().unwrap().len(), 2);
    assert_eq!(fixture.sessions.prepared.lock().unwrap().len(), 1);
    assert_eq!(
        fixture.sessions.activated.lock().unwrap().as_slice(),
        &[attempts[1].id.to_string()]
    );
    let folded = releashd::test_support::integration::workflow::fold_tree_from(
        &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
            fixture.store.clone(),
        ),
        &execution_id,
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        folded
            .aggregate
            .node_execution(&attempts[0].id)
            .unwrap()
            .status,
        NodeExecutionStatus::Completed
    );
}

#[tokio::test]
pub async fn test_隔離起動_合成子の生成失敗では子を起動せず復旧専用理由を追加しない() {
    // Given
    let fixture = Fixture::new(1);

    // When
    let execution_id = fixture.start("  main: {worktree: isolated, sequence: {children: [work]}}\n  work: {session: {provider: codex, facets: {instruction: policy-confirmation}}}").await;

    // Then
    let snapshot = fixture
        .host
        .progress
        .test_load_execution(&execution_id)
        .await
        .unwrap();
    let failures = releashd::test_support::integration::platform::shared_store()
        .records(snapshot.node_executions[0].id.as_str());
    assert!(failures
        .iter()
        .all(|failure| failure.record.operation != "workflow_node_start"));
    assert_eq!(snapshot.node_executions.len(), 1);
    assert_eq!(
        snapshot.node_executions[0].status,
        NodeExecutionStatus::Running
    );
    assert!(!snapshot.can_retry_node(
        &snapshot.node_executions[0],
        NodeProcessPresence::ConfirmedAbsent
    ));
    assert!(fixture.sessions.prepared.lock().unwrap().is_empty());
    let restored = releashd::test_support::integration::workflow::fold_tree_from(
        &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
            fixture.store.clone(),
        ),
        &execution_id,
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        restored.aggregate.node_executions[0].status,
        NodeExecutionStatus::Running
    );
}

#[tokio::test]
pub async fn test_隔離合成子_子開始のappend失敗はrootと入れ子の対象だけを失敗にする() {
    for root in [true, false] {
        for composite in ["sequence: {children: [work]}", "fanout: {children: [work]}"] {
            // Given
            let fixture = Fixture::new(0);
            rusqlite::Connection::open(fixture._directory.path().join("local-event-store.sqlite3"))
                .unwrap().execute_batch("CREATE TRIGGER fail_isolated_child_start BEFORE INSERT ON node_events WHEN NEW.event_type = 'started' AND NEW.node_name = 'work' BEGIN SELECT RAISE(ABORT, 'injected child start failure'); END;").unwrap();
            let nodes = if root {
                format!("  main: {{worktree: isolated, {composite}}}\n  work: {{session: {{provider: codex, facets: {{instruction: policy-confirmation}}}}}}")
            } else {
                format!("  main: {{fanout: {{children: [isolated, other]}}}}\n  isolated: {{worktree: isolated, {composite}}}\n  other: {{session: {{provider: codex, facets: {{instruction: policy-confirmation}}}}}}\n  work: {{session: {{provider: codex, facets: {{instruction: policy-confirmation}}}}}}")
            };
            // When
            let execution_id = fixture.start(&nodes).await;
            // Then
            let folded = releashd::test_support::integration::workflow::fold_tree_from(
                &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
                    fixture.store.clone(),
                ),
                &execution_id,
            )
            .await
            .unwrap()
            .unwrap();
            let target_name = if root { "main" } else { "isolated" };
            let target = folded
                .aggregate
                .node_executions
                .iter()
                .find(|node| node.node_name == target_name)
                .unwrap();
            assert_eq!(target.status, NodeExecutionStatus::Running);
            let records = releashd::test_support::integration::workflow::read_tree_records(
                &fixture.store,
                &execution_id,
            )
            .await
            .unwrap();
            assert!(records.iter().any(|record| matches!(&record.fact, NodeFact::RuntimeFailureObserved(failure) if failure.reason.contains("isolated composite child start append failed"))));
            assert!(!folded
                .aggregate
                .node_executions
                .iter()
                .any(|node| node.node_name == "work"));
            if !root {
                let other = folded
                    .aggregate
                    .node_executions
                    .iter()
                    .find(|node| node.node_name == "other")
                    .unwrap();
                assert_eq!(other.status, NodeExecutionStatus::Running);
                assert!(fixture
                    .sessions
                    .activated
                    .lock()
                    .unwrap()
                    .contains(&other.id.to_string()));
            }
        }
    }
}

#[tokio::test]
pub async fn test_隔離合成子_子開始commitの状態通知は一度だけ送る() {
    // Given
    let fixture = Fixture::new(0);
    let snapshot = fixture.persist_started("  main: {worktree: isolated, sequence: {children: [work]}}\n  work: {session: {provider: codex}}", "/repo").await;
    let starts = fixture
        .host
        .progress
        .test_load_execution(&snapshot.id)
        .await
        .unwrap()
        .isolated_composite_start(&snapshot.node_executions[0].id)
        .unwrap();
    let mut broadcasts = record_workflow_execution_broadcasts(&fixture.app);
    // When
    let leaves = fixture
        .host
        .progress
        .test_prepare_isolated_starts(
            &snapshot.id,
            "/repo",
            vec![releashd::test_support::integration::workflow::NodePreparation::Composite(starts)],
        )
        .await
        .unwrap();
    // Then
    assert_eq!(leaves, 1);
    assert_eq!(take_workflow_execution_broadcasts(&mut broadcasts).len(), 1);
}

#[tokio::test]
pub async fn test_空の隔離fanout_liveと再読取で同じworktree成果を持ち完了する() {
    // Given
    let fixture = Fixture::new(0);
    let mut broadcasts = record_workflow_execution_broadcasts(&fixture.app);
    // When
    let id = fixture.start("  main: {worktree: isolated, fanout: {items: [], children: [work]}}\n  work: {session: {provider: codex}}").await;
    let folded = releashd::test_support::integration::workflow::fold_tree_from(
        &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
            fixture.store.clone(),
        ),
        &id,
    )
    .await
    .unwrap()
    .unwrap();
    let read = folded.aggregate.read_model();
    // Then
    assert_eq!(
        read.status,
        releashd::test_support::integration::workflow::ExecutionStatus::Completed
    );
    assert_eq!(fixture.worktrees.calls.lock().unwrap().len(), 1);
    assert!(fixture.sessions.prepared.lock().unwrap().is_empty());
    assert!(!take_workflow_execution_broadcasts(&mut broadcasts).is_empty());
    let live = fixture
        .host
        .progress
        .test_load_execution(&id)
        .await
        .unwrap();
    assert_eq!(live.state(), &RuntimeExecutionState::Completed);
    assert_eq!(live.node_executions.len(), 1);
    assert_eq!(
        live.node_executions[0].artifact.as_ref().unwrap(),
        &read.node_executions[0].artifact.as_ref().unwrap().value
    );
}

#[tokio::test]
pub async fn test_起動再試行_停止する分類では最初のattemptだけが残る() {
    for kind in [
        "session: {provider: codex, facets: {instruction: policy-confirmation}}",
        "command: 'must-not-start'",
    ] {
        let fixture = Fixture::new(0);
        fixture
            .sessions
            .preparation_fails
            .store(true, Ordering::SeqCst);
        let id = fixture
            .start(&format!("  main: {{worktree: isolated, {kind}}}"))
            .await;
        fixture.wait_startup_retries().await;
        let folded = releashd::test_support::integration::workflow::fold_tree_from(
            &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
                fixture.store.clone(),
            ),
            &id,
        )
        .await
        .unwrap()
        .unwrap();
        let attempts = folded.aggregate.node_executions();
        assert_eq!(attempts.len(), 1);
        let last = &attempts[0];
        assert_eq!(last.status, NodeExecutionStatus::Running);
        assert_eq!(last.attempt, 1);
        assert_eq!(
            folded
                .aggregate
                .can_retry_node(last, NodeProcessPresence::ConfirmedAbsent),
            matches!(last.kind, NodeKindName::Command | NodeKindName::Session)
        );
        assert_eq!(fixture.worktrees.calls.lock().unwrap().len(), 1);
        let worktrees = attempts
            .iter()
            .map(|node| node.inheritance.own_worktree().unwrap().path.clone())
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(worktrees.len(), 1);
        assert_eq!(
            fixture.sessions.prepared.lock().unwrap().len(),
            usize::from(last.kind == NodeKindName::Session)
        );
        assert!(fixture
            .host
            .node_processes
            .test_active_commands()
            .lock()
            .unwrap()
            .is_empty());
        let records =
            releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &id)
                .await
                .unwrap();
        assert_eq!(
            records
                .iter()
                .filter(|record| matches!(record.fact, NodeFact::RuntimeFailureObserved(_)))
                .count(),
            1
        );
        assert_eq!(
            records
                .iter()
                .filter(|record| matches!(record.fact, NodeFact::RetryRequested))
                .count(),
            0
        );
        let restored = fixture.restarted_host();
        reconcile_startup(&restored, &fixture.app).await.unwrap();
        let after = restored
            .progress
            .test_load_execution(&id)
            .await
            .unwrap()
            .clone();
        assert_eq!(after.node_executions(), attempts);
        assert_eq!(fixture.worktrees.calls.lock().unwrap().len(), 1);
        assert_eq!(
            releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &id)
                .await
                .unwrap(),
            records
        );
    }
}

#[tokio::test]
pub async fn test_自動再試行_archiveとshutdownは待機を終了し追加起動しない() {
    for abort in [true, false] {
        // Given
        let fixture = Fixture::new(usize::MAX);
        let tree = fixture
            .start("  main: {worktree: isolated, session: {provider: codex}}")
            .await;
        assert_eq!(fixture.host.progress.test_startup_retry_count().await, 1);
        if abort {
            fixture.archive_tree(&tree).await.unwrap();
        } else {
            releashd::test_support::integration::daemon::DaemonUsecase::test_with_repository(
                fixture.host.daemon.clone(),
            )
            .stop(releashd::test_support::integration::daemon::StopRequest::Exit { code: 23 })
            .await;
            fixture.host.runtime.shutdown_active_commands().await;
        }
        fixture.wait_startup_retries().await;
        tokio::time::pause();
        tokio::time::advance(std::time::Duration::from_secs(20)).await;
        tokio::time::resume();
        assert_eq!(fixture.worktrees.calls.lock().unwrap().len(), 1);
        assert!(
            !releashd::test_support::integration::workflow::read_tree_records(
                &fixture.store,
                &tree
            )
            .await
            .unwrap()
            .iter()
            .any(|record| matches!(record.fact, NodeFact::RetryRequested))
        );
        assert!(fixture.sessions.activated.lock().unwrap().is_empty());
    }
}

#[tokio::test]
pub async fn test_自動再試行_待機中の手動retry後に旧attemptを再起動しない() {
    let fixture = Fixture::new(0);
    fixture
        .sessions
        .preparation_fails
        .store(true, Ordering::SeqCst);
    let tree = fixture
        .start("  main: {session: {provider: codex, facets: {instruction: policy-confirmation}}}")
        .await;
    let previous = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap()
        .node_executions[0]
        .clone();
    fixture
        .sessions
        .preparation_fails
        .store(false, Ordering::SeqCst);
    fixture
        .host
        .runtime
        .retry_node(
            releashd::test_support::integration::workflow::RetryNodeCommand {
                execution_id: tree.clone(),
                node_execution_id: previous.id.to_string(),
            },
        )
        .await
        .unwrap();
    fixture.wait_startup_retries().await;
    assert_eq!(
        fixture
            .host
            .progress
            .test_load_execution(&tree)
            .await
            .unwrap()
            .node_executions
            .len(),
        2
    );
    assert_eq!(fixture.sessions.activated.lock().unwrap().len(), 1);
}

#[tokio::test]
pub async fn test_自動再試行_archiveは準備中のsession起動を取り消す() {
    // Given
    let fixture = Fixture::new(0);
    fixture
        .sessions
        .preparation_conflicts
        .store(true, Ordering::SeqCst);
    let tree = fixture
        .start("  main: {session: {provider: codex, facets: {instruction: policy-confirmation}}}")
        .await;
    fixture
        .sessions
        .block_preparation
        .store(true, Ordering::SeqCst);
    tokio::time::timeout(
        std::time::Duration::from_secs(2),
        fixture.sessions.preparation_entered.notified(),
    )
    .await
    .unwrap();
    fixture
        .sessions
        .preparation_conflicts
        .store(false, Ordering::SeqCst);
    // When / Then
    let archive = fixture.archive_tree(&tree);
    tokio::pin!(archive);
    let archived = async {
        loop {
            let records = releashd::test_support::integration::workflow::read_tree_records(
                &fixture.store,
                &tree,
            )
            .await
            .unwrap();
            if records
                .iter()
                .any(|record| matches!(record.fact, NodeFact::ArchiveRequested(_)))
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::select! {
            result = &mut archive => panic!("archive returned during preparation: {result:?}"),
            _ = archived => {}
        }
        fixture.sessions.preparation_release.notify_one();
        archive.await.unwrap();
    })
    .await
    .unwrap();
    fixture.wait_startup_retries().await;
    assert!(fixture.sessions.live_sessions.lock().unwrap().is_empty());
    assert!(fixture.sessions.activated.lock().unwrap().is_empty());
}

#[tokio::test]
pub async fn test_自動再試行_shutdownは進行中の準備の終了を待つ() {
    let fixture = Fixture::new(0);
    fixture
        .sessions
        .preparation_conflicts
        .store(true, Ordering::SeqCst);
    let tree = fixture
        .start("  main: {session: {provider: codex, facets: {instruction: policy-confirmation}}}")
        .await;
    fixture
        .sessions
        .block_preparation
        .store(true, Ordering::SeqCst);
    tokio::time::timeout(
        std::time::Duration::from_secs(2),
        fixture.sessions.preparation_entered.notified(),
    )
    .await
    .unwrap();
    releashd::test_support::integration::daemon::DaemonUsecase::test_with_repository(
        fixture.host.daemon.clone(),
    )
    .stop(releashd::test_support::integration::daemon::StopRequest::Exit { code: 23 })
    .await;
    let mut shutdown = Box::pin(fixture.host.runtime.shutdown_active_commands());
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(1), &mut shutdown)
            .await
            .is_err()
    );
    fixture.sessions.preparation_release.notify_one();
    shutdown.await;
    assert!(!fixture.host.progress.test_has_startup_retries().await);
    assert_eq!(
        fixture
            .host
            .progress
            .test_load_execution(&tree)
            .await
            .unwrap()
            .node_executions
            .len(),
        2
    );
    assert_eq!(fixture.sessions.prepared.lock().unwrap().len(), 2);
    assert!(fixture.sessions.activated.lock().unwrap().is_empty());
}

#[tokio::test]
pub async fn test_session起動_準備済みの旧attemptを除外して兄弟だけを起動する() {
    // Given
    let (fixture, root) = Fixture::with_repository();
    let snapshot = fixture.persist_started(
        "  main: {fanout: {children: [one, two]}}\n  one: {session: {provider: codex, facets: {instruction: policy-confirmation}}}\n  two: {session: {provider: codex, facets: {instruction: policy-confirmation}}}", &root,
    ).await;
    let before = fixture
        .host
        .progress
        .test_load_execution(&snapshot.id)
        .await
        .unwrap()
        .clone();
    let first = before
        .node_executions
        .iter()
        .find(|node| node.node_name == "one")
        .unwrap();
    let leaves = before
        .node_executions
        .iter()
        .filter(|node| node.kind == NodeKindName::Session)
        .map(|node| NodeStart::Leaf(before.leaf_start_for(&node.id).unwrap()))
        .collect();
    fixture
        .host
        .runtime
        .retry_node(
            releashd::test_support::integration::workflow::RetryNodeCommand {
                execution_id: snapshot.id.clone(),
                node_execution_id: first.id.to_string(),
            },
        )
        .await
        .unwrap();
    fixture
        .host
        .progress
        .test_start_nodes(&snapshot.id, &root, leaves)
        .await
        .unwrap();
    let after = fixture
        .host
        .progress
        .test_load_execution(&snapshot.id)
        .await
        .unwrap()
        .clone();
    // When / Then
    assert_eq!(after.node_executions.len(), 4);
    assert_eq!(
        after.node_execution(&first.id).unwrap().status,
        NodeExecutionStatus::Completed
    );
    assert_eq!(fixture.sessions.activated.lock().unwrap().len(), 2);
    assert!(!fixture
        .sessions
        .activated
        .lock()
        .unwrap()
        .contains(&first.id.to_string()));
    assert!(after
        .node_executions
        .iter()
        .filter(|node| node.kind == NodeKindName::Session
            && node.status == NodeExecutionStatus::Running)
        .all(|node| after.connected_session(&node.id).is_some()));
}

#[tokio::test]
pub async fn test_セッション再試行_初回起動失敗後は新しい試行で最初の指示を一度だけ送る() {
    // Given
    let fixture = Fixture::new(0);
    fixture
        .sessions
        .preparation_fails
        .store(true, Ordering::SeqCst);
    let id = fixture.start("  main: {worktree: isolated, session: {provider: codex, facets: {instruction: policy-confirmation}}}").await;
    fixture.wait_startup_retries().await;
    let tree = fixture
        .host
        .progress
        .test_load_execution(&id)
        .await
        .unwrap();
    let current = tree.node_executions.last().unwrap();
    assert_eq!(current.attempt, 1);
    assert_eq!(current.status, NodeExecutionStatus::Running);
    assert!(tree.connected_session(&current.id).is_none());
    fixture
        .sessions
        .preparation_fails
        .store(false, Ordering::SeqCst);
    // When
    fixture
        .host
        .runtime
        .retry_node(
            releashd::test_support::integration::workflow::RetryNodeCommand {
                execution_id: id.clone(),
                node_execution_id: current.id.to_string(),
            },
        )
        .await
        .unwrap();
    let executions = fixture
        .host
        .progress
        .test_load_execution(&id)
        .await
        .unwrap();
    let next = executions.node_executions.last().unwrap();
    // Then
    assert_eq!(next.attempt, 2);
    assert_eq!(next.status, NodeExecutionStatus::Running);
    assert!(executions.connected_session(&next.id).is_some());
    assert_eq!(
        fixture.sessions.initial_instructions.lock().unwrap().len(),
        1
    );
    assert!(!fixture.sessions.initial_instructions.lock().unwrap()[0].is_empty());
    assert!(fixture.sessions.recovered.lock().unwrap().is_empty());
}

#[tokio::test]
pub async fn resume_recreates_a_lost_isolated_worktree_but_recovers_an_existing_conversation_in_place(
) {
    for lost_worktree in [false, true] {
        let (fixture, root) = Fixture::with_repository();
        let id = fixture.start_at("  main: {worktree: isolated, session: {provider: codex, facets: {instruction: policy-confirmation}}}", &root).await;
        let original = fixture
            .host
            .progress
            .test_load_execution(&id)
            .await
            .unwrap();
        let previous = original.node_executions[0].clone();
        fixture.sessions.live_sessions.lock().unwrap().clear();
        if lost_worktree {
            std::fs::remove_dir_all(&previous.inheritance.own_worktree().unwrap().path).unwrap();
        }
        fixture
            .host
            .runtime
            .resume_session(
                releashd::test_support::integration::workflow::ResumeSessionCommand {
                    execution_id: id.clone(),
                    session_id: original.connected_session(&previous.id).unwrap().to_owned(),
                },
            )
            .await
            .unwrap();
        let executions = fixture
            .host
            .progress
            .test_load_execution(&id)
            .await
            .unwrap();
        let nodes = &executions.node_executions;
        let current = nodes.last().unwrap();
        assert_eq!(current.status, NodeExecutionStatus::Running);
        assert!(std::path::Path::new(&current.inheritance.own_worktree().unwrap().path).is_dir());
        if lost_worktree {
            assert_eq!(nodes.len(), 2);
            assert_eq!(current.attempt, 2);
            assert_ne!(
                current.inheritance.own_worktree(),
                previous.inheritance.own_worktree()
            );
            assert_eq!(
                fixture.sessions.initial_instructions.lock().unwrap().len(),
                2
            );
            assert!(fixture.sessions.recovered.lock().unwrap().is_empty());
        } else {
            assert_eq!(nodes.len(), 1);
            assert_eq!(current.id, previous.id);
            assert_eq!(
                executions.connected_session(&current.id),
                original.connected_session(&previous.id)
            );
            assert_eq!(
                fixture.sessions.initial_instructions.lock().unwrap().len(),
                1
            );
            assert_eq!(
                *fixture.sessions.recovered.lock().unwrap(),
                vec![previous.id.to_string()]
            );
        }
    }
}

#[tokio::test]
pub async fn session_resume_requires_confirmed_absence_and_manual_retry_is_rejected() {
    let (fixture, root) = Fixture::with_repository();
    let id = fixture
        .start_at(
            "  main: {session: {provider: codex, facets: {instruction: policy-confirmation}}}",
            &root,
        )
        .await;
    let original = fixture
        .host
        .progress
        .test_load_execution(&id)
        .await
        .unwrap();
    let previous = original.node_executions[0].clone();
    fixture
        .sessions
        .conversation_missing
        .store(true, Ordering::SeqCst);
    for unknown in [false, true] {
        fixture
            .sessions
            .presence_unknown
            .store(unknown, Ordering::SeqCst);
        assert!(fixture
            .host
            .runtime
            .resume_session(
                releashd::test_support::integration::workflow::ResumeSessionCommand {
                    execution_id: id.clone(),
                    session_id: original.connected_session(&previous.id).unwrap().to_owned()
                }
            )
            .await
            .is_err());
    }
    fixture
        .sessions
        .presence_unknown
        .store(false, Ordering::SeqCst);
    fixture.sessions.live_sessions.lock().unwrap().clear();
    assert!(fixture
        .host
        .runtime
        .retry_node(
            releashd::test_support::integration::workflow::RetryNodeCommand {
                execution_id: id.clone(),
                node_execution_id: previous.id.to_string()
            }
        )
        .await
        .is_err());
    assert_eq!(
        fixture
            .host
            .progress
            .test_load_execution(&id)
            .await
            .unwrap()
            .node_executions
            .len(),
        1
    );
    assert!(fixture.sessions.recovered.lock().unwrap().is_empty());
}

#[tokio::test]
pub async fn resume_without_a_conversation_starts_a_new_attempt_even_when_the_worktree_exists() {
    // Given
    let (fixture, root) = Fixture::with_repository();
    let id = fixture
        .start_at(
            "  main: {session: {provider: codex, facets: {instruction: policy-confirmation}}}",
            &root,
        )
        .await;
    let original = fixture
        .host
        .progress
        .test_load_execution(&id)
        .await
        .unwrap();
    let previous = original.node_executions[0].clone();
    fixture.sessions.live_sessions.lock().unwrap().clear();
    fixture
        .sessions
        .conversation_missing
        .store(true, Ordering::SeqCst);
    fixture
        .host
        .runtime
        .resume_session(
            releashd::test_support::integration::workflow::ResumeSessionCommand {
                execution_id: id.clone(),
                session_id: original.connected_session(&previous.id).unwrap().to_owned(),
            },
        )
        .await
        .unwrap();
    let executions = fixture
        .host
        .progress
        .test_load_execution(&id)
        .await
        .unwrap();
    let nodes = &executions.node_executions;
    // When / Then
    assert_eq!(nodes.len(), 2);
    assert_eq!(nodes[0].status, NodeExecutionStatus::Completed);
    assert_eq!(
        nodes[0].superseded_by.as_ref().map(NodeExecutionId::as_str),
        Some(nodes[1].id.as_str())
    );
    assert!(!nodes[0].status.is_active());
    assert_eq!(nodes[1].attempt, 2);
    assert_ne!(
        executions.connected_session(&nodes[1].id),
        original.connected_session(&previous.id)
    );
    let instructions = fixture.sessions.initial_instructions.lock().unwrap();
    assert_eq!(instructions.len(), 2);
    assert!(!instructions[1].is_empty());
    assert!(fixture.sessions.recovered.lock().unwrap().is_empty());
}

#[tokio::test]
pub async fn missing_worktree_rejects_command_retry_but_does_not_prevent_archive() {
    // Given
    let mut fixture = Fixture::new(0);
    fixture.host = crate::workflow_execution_progress_fixture::ProgressFixture::new(
        fixture._directory.path(),
        fixture.app.clone(),
        fixture.sessions.clone(),
        fixture.worktrees.clone(),
        Arc::new(CanonicalizingWorktreeResolver),
        fixture.host.node_processes.clone(),
    );
    let missing = fixture._directory.path().join("missing");
    let missing = missing.to_str().unwrap();
    let snapshot = fixture
        .persist_started("  main: {command: 'must-not-start'}", missing)
        .await;
    let id = snapshot.id.clone();
    fixture
        .host
        .progress
        .test_register_started_execution_tree(&id)
        .await
        .unwrap();
    let node = &snapshot.node_executions[0];
    // When / Then
    assert!(fixture.host.managed.resolve(missing.into()).await.is_err());
    let error = fixture
        .host
        .runtime
        .retry_node(
            releashd::test_support::integration::workflow::RetryNodeCommand {
                execution_id: id.clone(),
                node_execution_id: node.id.to_string(),
            },
        )
        .await
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("execution worktree does not exist"),
        "{error}"
    );
    fixture.archive_tree(&id).await.unwrap();
    let folded = releashd::test_support::integration::workflow::fold_tree_from(
        &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
            fixture.store.clone(),
        ),
        &id,
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        folded.aggregate.node_executions[0].status,
        NodeExecutionStatus::Running
    );
    assert!(fixture
        .host
        .node_processes
        .test_active_commands()
        .lock()
        .unwrap()
        .is_empty());
}

#[tokio::test]
pub async fn new_attempt_commit_rechecks_process_presence_before_recording_retry() {
    let fixture = Fixture::new(0);
    let id = fixture
        .start("  main: {session: {provider: codex, facets: {instruction: policy-confirmation}}}")
        .await;
    let (before, revision) = fixture
        .host
        .progress
        .test_load_execution_at(&id)
        .await
        .unwrap();
    let node_id = before.node_executions[0].id.clone();
    let mut candidate = before.clone();
    let restarted = candidate
        .restart_attempt(
            &node_id, releashd::test_support::integration::workflow::AttemptRestartGrounds::UnresumableSession {presence: NodeProcessPresence::ConfirmedAbsent,continuity:releashd::test_support::integration::workflow::ConversationContinuity::ConversationLost},
            NodeExecutionId::new("next-attempt".into()).unwrap(),
            current_timestamp(),
        )
        .unwrap();
    let result = fixture
        .host
        .progress
        .test_commit_transition(&id, revision, &before, &candidate, &restarted.facts)
        .await;
    assert!(result.is_err());
    assert_eq!(
        fixture
            .host
            .progress
            .test_load_execution(&id)
            .await
            .unwrap(),
        before
    );
    assert!(
        !releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &id)
            .await
            .unwrap()
            .iter()
            .any(|record| matches!(record.fact, NodeFact::RetryRequested))
    );
}

#[tokio::test]
pub async fn test_session再試行_fanoutの準備中は起動を待ち兄弟を取り消さない() {
    let (fixture, root) = Fixture::with_repository();
    fixture
        .sessions
        .block_preparation
        .store(true, Ordering::SeqCst);
    let mut start = Box::pin(fixture.start_at(
        "  main: {fanout: {children: [one, two]}}\n  one: {session: {provider: codex, facets: {instruction: policy-confirmation}}}\n  two: {session: {provider: codex, facets: {instruction: policy-confirmation}}}",
        &root,
    ));
    tokio::select! {
        _ = fixture.sessions.preparation_entered.notified() => {}
        _ = &mut start => panic!("preparation must wait"),
    }
    let tree_id = releashd::test_support::integration::workflow::list_tree_ids(
        &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
            fixture.store.clone(),
        ),
        None,
    )
    .await
    .unwrap()
    .remove(0);
    let before = fixture
        .host
        .progress
        .test_load_execution(&tree_id)
        .await
        .unwrap();
    let target = before
        .node_executions
        .iter()
        .find(|node| node.node_name == "one")
        .unwrap();
    let control = fixture.host.runtime.clone();
    let mut resume = Box::pin(control.retry_node(
        releashd::test_support::integration::workflow::RetryNodeCommand {
            execution_id: before.id.clone(),
            node_execution_id: target.id.to_string(),
        },
    ));
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(20), &mut resume)
            .await
            .is_err()
    );
    assert_eq!(
        fixture
            .host
            .progress
            .test_load_execution(&before.id)
            .await
            .unwrap(),
        before
    );
    fixture.sessions.preparation_release.notify_one();
    let (_, result) = tokio::join!(start, resume);
    assert!(result.is_err());
    let after = fixture
        .host
        .progress
        .test_load_execution(&before.id)
        .await
        .unwrap()
        .clone();
    assert_eq!(after.node_executions.len(), 3);
    assert!(after
        .node_executions
        .iter()
        .all(|node| node.status == NodeExecutionStatus::Running));
    assert_eq!(fixture.sessions.activated.lock().unwrap().len(), 2);
    assert!(
        !releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &before.id
        )
        .await
        .unwrap()
        .iter()
        .any(|record| matches!(record.fact, NodeFact::RetryRequested))
    );
}

struct CanonicalizingWorktreeResolver;

#[async_trait::async_trait]
impl ManagedWorktreeService for CanonicalizingWorktreeResolver {
    async fn resolve(
        &self,
        path: &str,
    ) -> Result<String, releashd::test_support::integration::workflow::WorkflowError> {
        releashd::test_support::integration::workflow::normalize_worktree_filter_path(&path)
            .map_err(releashd::test_support::integration::workflow::WorkflowError::Validation)
    }
}

#[tokio::test]
pub async fn test_command再試行_プロセス無しでフォルダがあれば新attemptを起動して完了する() {
    // Given
    let fixture = Fixture::new(0);
    let root = fixture._directory.path().to_str().unwrap();
    let snapshot = fixture
        .persist_started("  main: {command: 'printf retried'}", root)
        .await;
    let old = &snapshot.node_executions[0];
    // When
    fixture
        .host
        .runtime
        .retry_node(
            releashd::test_support::integration::workflow::RetryNodeCommand {
                execution_id: snapshot.id.clone(),
                node_execution_id: old.id.to_string(),
            },
        )
        .await
        .unwrap();
    // Then
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let current = releashd::test_support::integration::workflow::fold_tree_from(
                &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
                    fixture.store.clone(),
                ),
                &snapshot.id,
            )
            .await
            .unwrap()
            .unwrap();
            if current.aggregate.node_executions.last().unwrap().status
                == NodeExecutionStatus::Completed
            {
                assert_eq!(
                    current
                        .aggregate
                        .node_executions
                        .last()
                        .unwrap()
                        .artifact
                        .as_ref()
                        .unwrap()
                        .get("stdout")
                        .unwrap()
                        .as_str()
                        .unwrap(),
                    "retried"
                );
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let folded = releashd::test_support::integration::workflow::fold_tree_from(
        &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
            fixture.store.clone(),
        ),
        &snapshot.id,
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(folded.aggregate.node_executions.len(), 2);
    assert_eq!(
        folded.aggregate.node_executions[0].status,
        NodeExecutionStatus::Completed
    );
    let next = &folded.aggregate.node_executions[1];
    assert_ne!(next.id, old.id);
    assert_eq!(next.attempt, 2);
    assert_eq!(next.status, NodeExecutionStatus::Completed);
    assert!(
        releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &snapshot.id
        )
        .await
        .unwrap()
        .iter()
        .any(|record| record.meta.node_execution_id == next.id
            && matches!(record.fact, NodeFact::CommandSpawned(_)))
    );
}

#[tokio::test]
pub async fn test_プロセス在否_実供給元の変化が読取と通知と操作可否に反映される() {
    use releashd::test_support::integration::workflow::NodeProcessReader;
    use releashd::test_support::integration::workspace::WorkspaceNodeStatusClassification;
    use releashd::test_support::integration::workspace::{
        SqliteWorkspaceQueryService, WorkspaceIdentity, WorkspaceQueryService,
    };
    // Given
    for (kind, attached) in [
        (NodeKindName::Command, false),
        (NodeKindName::Session, true),
        (NodeKindName::Session, false),
    ] {
        let fixture = Fixture::new(0);
        let session =
            "  main: {session: {provider: codex, facets: {instruction: policy-confirmation}}}";
        let tree = if attached {
            fixture.start(session).await
        } else {
            let source = if kind == NodeKindName::Session {
                session
            } else {
                "  main: {command: 'must-not-start'}"
            };
            fixture
                .persist_started(source, "/repo-worktrees/development")
                .await
                .id
                .clone()
        };
        let current = fixture
            .host
            .progress
            .test_load_execution(&tree)
            .await
            .unwrap()
            .clone();
        let node = &current.node_executions[0];
        if attached {
            let records = releashd::test_support::integration::workflow::read_tree_records(
                &fixture.store,
                &tree,
            )
            .await
            .unwrap();
            let meta = &records
                .iter()
                .find(|record| record.meta.node_execution_id == node.id)
                .unwrap()
                .meta;
            releashd::test_support::integration::workflow::append_single_fact(
                &fixture.store,
                meta,
                &NodeFact::AgentActivityObserved(
                    releashd::test_support::integration::workflow::AgentActivityObservedFact {
                        activity: releashd::test_support::integration::workflow::AgentSessionActivity::Working,
                    },
                ),
                (current_timestamp() * 1000.0) as i64,
            )
            .await
            .unwrap();
        }
        let projection =
            releashd::test_support::integration::platform::build_workflow_services_with_gateways(
                Arc::new(FailureRecordStore::default()),
                fixture.host.managed.clone(),
                Arc::new(workflow::NoopEditorSettingsGateway),
                Arc::new(workflow::NoopEditorLauncherGateway),
                releashd::test_support::integration::workspace::ExecutionReads::new(
                    fixture.store.clone(),
                ),
                Some(fixture.host.node_processes.clone()),
                None,
            );
        let mut workspace =
            releashd::test_support::integration::workspace::SqliteWorkspaceTreeRepository::new(
                fixture.store.clone(),
                std::sync::Arc::new(FailureRecordStore::default()),
            );
        Arc::get_mut(&mut workspace).unwrap().processes = Some(fixture.host.node_processes.clone());
        let mut query = SqliteWorkspaceQueryService::new(fixture.store.clone());
        Arc::get_mut(&mut query).unwrap().processes = Some(fixture.host.node_processes.clone());
        let identity = WorkspaceIdentity::new(&current.worktree_path);
        for expected in [
            NodeProcessPresence::Live,
            NodeProcessPresence::ConfirmedAbsent,
            NodeProcessPresence::Unknown,
        ] {
            if kind == NodeKindName::Command && expected == NodeProcessPresence::Unknown {
                continue;
            }
            if kind == NodeKindName::Session
                && !attached
                && expected != NodeProcessPresence::ConfirmedAbsent
            {
                continue;
            }
            // When
            if kind == NodeKindName::Command {
                let mut commands = fixture
                    .host
                    .node_processes
                    .test_active_commands()
                    .lock()
                    .unwrap();
                if expected == NodeProcessPresence::Live {
                    commands.insert(
                        node.id.clone(),
                        releashd::test_support::integration::process::ActiveCommandHandle::for_test(
                        ),
                    );
                } else {
                    commands.remove(&node.id);
                }
            } else {
                fixture
                    .sessions
                    .presence_unknown
                    .store(expected == NodeProcessPresence::Unknown, Ordering::SeqCst);
                let mut sessions = fixture.sessions.live_sessions.lock().unwrap();
                if expected == NodeProcessPresence::Live {
                    sessions.insert(current.connected_session(&node.id).unwrap().to_owned());
                } else {
                    sessions.clear();
                }
            }
            // Then
            assert_eq!(
                fixture
                    .host
                    .node_processes
                    .presence(
                        &current.worktree_path,
                        &node.id,
                        kind,
                        current.connected_session(&node.id)
                    )
                    .unwrap(),
                expected
            );
            let retry = !attached && expected == NodeProcessPresence::ConfirmedAbsent;
            let model = projection
                .get_execution_state(&tree)
                .await
                .unwrap()
                .unwrap();
            let read = model
                .node_executions
                .iter()
                .find(|read| read.id == node.id)
                .unwrap();
            assert_eq!(read.process_presence, expected);
            assert_eq!(read.can_retry(), retry);
            let read = releashd::test_support::integration::workspace::node_for_execution(
                &*workspace,
                &identity,
                node.id.as_str(),
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(read.process_presence, expected);
            let detail = query
                .node_detail(&identity, &read.id)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(detail.capabilities.can_retry, retry);
            assert_eq!(read.can_retry, retry);
            assert_eq!(
                read.status_classification,
                if expected == NodeProcessPresence::ConfirmedAbsent
                    && (attached || kind == NodeKindName::Command)
                {
                    WorkspaceNodeStatusClassification::Attention
                } else {
                    WorkspaceNodeStatusClassification::Active
                }
            );
            let mut receiver = record_workflow_execution_broadcasts(&fixture.app);
            fixture
                .host
                .progress
                .test_broadcast_state(&current.worktree_path);
            let broadcasts = take_workflow_execution_broadcasts(&mut receiver);
            assert_eq!(
                broadcasts,
                vec![
                    releashd::test_support::integration::subscriptions::StateChangeSource::Worktree(
                        current.worktree_path.clone()
                    )
                ]
            );
        }
    }
}

#[tokio::test]
pub async fn test_空の隔離fanout_記録で完了が導出されても準備してsequenceの次を開始する() {
    // Given
    let fixture = Fixture::new(0);
    // When
    let id = fixture.start("  main: {sequence: {children: [empty, next]}}\n  empty: {worktree: isolated, fanout: {items: [], children: [work]}}\n  work: {session: {provider: codex}}\n  next: {session: {provider: codex, facets: {instruction: policy-confirmation}}}").await;
    // Then
    let execution = fixture
        .host
        .progress
        .test_load_execution(&id)
        .await
        .unwrap();
    assert_eq!(fixture.worktrees.calls.lock().unwrap().len(), 1);
    assert!(execution
        .node_executions
        .iter()
        .any(|node| node.node_name == "next" && node.status == NodeExecutionStatus::Running));
    assert_eq!(fixture.sessions.activated.lock().unwrap().len(), 1);
}

#[tokio::test]
pub async fn test_隔離合成子競合_最新記録で子開始を再評価し競合を障害にしない() {
    const CONFLICT_COUNT: usize = 5;
    for change in ["sibling", "archive", "exhausted"] {
        for kind in ["sequence", "fanout"] {
            // Given
            let fixture = Fixture::new(0);
            let snapshot = fixture.persist_started(&format!(
                "  main: {{fanout: {{children: [isolated, other]}}}}\n  isolated: {{worktree: isolated, {kind}: {{children: [work]}}}}\n  other: {{command: 'must-not-start'}}\n  work: {{session: {{provider: codex}}}}"
            ), "/repo").await;
            let target = snapshot
                .node_executions
                .iter()
                .find(|node| node.node_name == "isolated")
                .unwrap();
            let sibling = snapshot
                .node_executions
                .iter()
                .find(|node| node.node_name == "other")
                .unwrap();
            let commit_lock = fixture.host.progress.test_commit_lock(&snapshot.id).await;
            let mut guard = commit_lock.lock().await;
            let mut operation = Box::pin(
                fixture
                    .host
                    .progress
                    .test_commit_prepared_composite(&snapshot.id, &target.id),
            );
            let attempts = if change == "exhausted" {
                CONFLICT_COUNT
            } else {
                1
            };

            // When
            for attempt in 0..attempts {
                crate::usecase_workflow_execution_progress_test_helpers::poll_until_pending(
                    operation.as_mut(),
                    || Arc::strong_count(&commit_lock) > 1,
                )
                .await;
                if change == "archive" {
                    use releashd::test_support::integration::workflow::{
                        ExecutionTreeArchiveFactRepository, ExecutionTreeArchiveRepository,
                        ExecutionTreeId,
                    };
                    ExecutionTreeArchiveFactRepository::new(fixture.store.clone())
                        .archive(
                            &ExecutionTreeId::new(snapshot.id.clone()).unwrap(),
                            current_timestamp(),
                        )
                        .await
                        .unwrap();
                } else {
                    append_recorded_fact(
                        &fixture.store,
                        &snapshot.id,
                        &sibling.id,
                        NodeFact::CommandSpawned(workflow::CommandSpawnedFact {
                            display_command: format!("external-{attempt}"),
                            shell: None,
                            cwd: None,
                        }),
                    )
                    .await
                    .unwrap();
                }
                if attempt + 1 == attempts {
                    drop(guard);
                    break;
                }
                let mut next_guard = Box::pin(commit_lock.lock());
                assert!(futures_util::poll!(next_guard.as_mut()).is_pending());
                drop(guard);
                guard = tokio::select! {
                    guard = next_guard => guard,
                    _ = operation.as_mut() => panic!("operation must retry after conflict"),
                };
            }
            let result = operation.await;

            // Then
            match change {
                "archive" => assert!(result.unwrap().is_none()),
                _ => {
                    let (_, decision) = result.unwrap().unwrap();
                    assert!(matches!(decision,
                        releashd::test_support::integration::workflow::ExecutionAdvanceDecision::StartNodes(ref starts) if starts.len() == 1));
                }
            }
            let records = releashd::test_support::integration::workflow::read_tree_records(
                &fixture.store,
                &snapshot.id,
            )
            .await
            .unwrap();
            assert_eq!(
                records
                    .iter()
                    .filter(|record| record.meta.node_name == "work"
                        && matches!(record.fact, NodeFact::Started(_)))
                    .count(),
                usize::from(matches!(change, "sibling" | "exhausted"))
            );
            assert!(!records
                .iter()
                .any(|record| matches!(record.fact, NodeFact::RuntimeFailureObserved(_))));
            let execution = fixture
                .host
                .progress
                .test_load_execution(&snapshot.id)
                .await
                .unwrap();
            assert_eq!(
                execution.node_execution(&target.id).unwrap().status,
                NodeExecutionStatus::Running
            );
        }
    }
}

#[tokio::test]
pub async fn test_隔離合成子競合_上限後も兄弟と競合したchildを起動して生成失敗の自動再試行を続ける()
{
    // Given
    let fixture = Fixture::new(1);
    let snapshot = fixture.persist_started(
        "  main: {fanout: {children: [failed, other, isolated, writer]}}\n  failed: {worktree: isolated, session: {provider: codex, facets: {instruction: policy-confirmation}}}\n  other: {session: {provider: codex, facets: {instruction: policy-confirmation}}}\n  isolated: {worktree: isolated, sequence: {children: [work]}}\n  work: {session: {provider: codex, facets: {instruction: policy-confirmation}}}\n  writer: {command: must-not-start}", "/repo"
    ).await;
    let execution = fixture
        .host
        .progress
        .test_load_execution(&snapshot.id)
        .await
        .unwrap();
    let node = |name: &str| {
        execution
            .node_executions
            .iter()
            .find(|node| node.node_name == name)
            .unwrap()
            .id
            .clone()
    };
    let failed = node("failed");
    let other = node("other");
    let isolated = node("isolated");
    let writer = node("writer");
    let starts = vec![
        NodeStart::Leaf(execution.leaf_start_for(&failed).unwrap()),
        NodeStart::Leaf(execution.leaf_start_for(&other).unwrap()),
        NodeStart::PrepareComposite(execution.isolated_composite_start(&isolated).unwrap()),
    ];
    let barrier = Arc::new(std::sync::Barrier::new(2));
    *fixture.worktrees.creation_barrier.lock().unwrap() = Some(barrier.clone());
    let commit_lock = fixture.host.progress.test_commit_lock(&snapshot.id).await;
    let mut guard = commit_lock.lock().await;
    let mut operation = Box::pin(fixture.host.progress.test_start_nodes(
        &snapshot.id,
        "/repo",
        starts,
    ));
    // When
    // 2件のworktree準備が完了してからchild commitを競合させる。
    for _ in 0..2 {
        let barrier = barrier.clone();
        let preparation = tokio::task::spawn_blocking(move || barrier.wait());
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            tokio::select! {
                result = preparation => { result.unwrap(); },
                _ = operation.as_mut() => panic!("operation must wait for child commit"),
            }
        })
        .await
        .unwrap();
    }
    *fixture.worktrees.creation_barrier.lock().unwrap() = None;
    for attempt in 0..5 {
        crate::usecase_workflow_execution_progress_test_helpers::poll_until_pending(
            operation.as_mut(),
            || Arc::strong_count(&commit_lock) > 1,
        )
        .await;
        append_recorded_fact(
            &fixture.store,
            &snapshot.id,
            &writer,
            NodeFact::CommandSpawned(workflow::CommandSpawnedFact {
                display_command: format!("external-{attempt}"),
                shell: None,
                cwd: None,
            }),
        )
        .await
        .unwrap();
        if attempt + 1 == 5 {
            drop(guard);
            break;
        }
        let mut next_guard = Box::pin(commit_lock.lock());
        assert!(futures_util::poll!(next_guard.as_mut()).is_pending());
        drop(guard);
        guard = tokio::select! {
            guard = next_guard => guard,
            _ = operation.as_mut() => panic!("operation must retry after conflict"),
        };
    }
    operation.await.unwrap();
    fixture.wait_startup_retries().await;
    // Then
    let records = releashd::test_support::integration::workflow::read_tree_records(
        &fixture.store,
        &snapshot.id,
    )
    .await
    .unwrap();
    assert!(!records
        .iter()
        .any(|record| record.meta.node_execution_id == isolated
            && matches!(record.fact, NodeFact::RuntimeFailureObserved(_))));
    assert_eq!(
        records
            .iter()
            .filter(|record| record.meta.node_name == "work"
                && matches!(record.fact, NodeFact::Started(_)))
            .count(),
        1
    );
    let child = records
        .iter()
        .find(|record| record.meta.node_name == "work")
        .unwrap();
    assert!(fixture
        .sessions
        .activated
        .lock()
        .unwrap()
        .contains(&child.meta.node_execution_id.to_string()));
    assert!(!records
        .iter()
        .any(|record| record.meta.node_execution_id == isolated
            && matches!(record.fact, NodeFact::RetryRequested)));
    assert!(fixture
        .sessions
        .activated
        .lock()
        .unwrap()
        .contains(&other.to_string()));
    let execution = fixture
        .host
        .progress
        .test_load_execution(&snapshot.id)
        .await
        .unwrap();
    let retried = execution
        .node_executions
        .iter()
        .find(|node| node.node_name == "failed" && node.attempt == 2)
        .unwrap();
    assert!(fixture
        .sessions
        .activated
        .lock()
        .unwrap()
        .contains(&retried.id.to_string()));
}

#[tokio::test]
pub async fn test_session再開_完了したnodeは状態を変えずに会話だけを再開し会話が無ければ拒否する() {
    // Given
    let (fixture, root) = Fixture::with_repository();
    let id = fixture
        .start_at(
            "  main:\n    session:\n      provider: codex\n      facets:\n        instruction: policy-confirmation",
            &root,
        )
        .await;
    let original = fixture
        .host
        .progress
        .test_load_execution(&id)
        .await
        .unwrap();
    let node = original.node_executions[0].clone();
    let control = fixture.host.runtime.clone();
    control
        .submit_output(
            releashd::test_support::integration::workflow::SubmitOutputCommand {
                node_execution_id: node.id.to_string(),
                artifact: None,
            },
        )
        .await
        .unwrap();
    let recorded = control
        .commit_provider_stop(
            releashd::test_support::integration::providers::ProviderExecutionTreeStopCommand {
                agent_session_id: original.connected_session(&node.id).unwrap().to_owned(),
                tree_id: id.clone(),
                node_execution_id: node.id.to_string(),
                binding_id: "binding".into(),
            },
            Vec::new(),
        )
        .await
        .unwrap();
    recorded.await.unwrap();
    let completed = fixture
        .host
        .progress
        .test_load_execution(&id)
        .await
        .unwrap()
        .clone();
    assert_eq!(completed.state(), &RuntimeExecutionState::Completed);
    assert_eq!(
        completed.node_executions[0].status,
        NodeExecutionStatus::Completed
    );
    fixture.sessions.live_sessions.lock().unwrap().clear();
    let resume = || {
        control.resume_session(
            releashd::test_support::integration::workflow::ResumeSessionCommand {
                execution_id: id.clone(),
                session_id: original.connected_session(&node.id).unwrap().to_owned(),
            },
        )
    };

    // When
    resume().await.unwrap();

    // Then
    assert_eq!(
        *fixture.sessions.recovered.lock().unwrap(),
        vec![node.id.to_string()]
    );
    let resumed = fixture
        .host
        .progress
        .test_load_execution(&id)
        .await
        .unwrap()
        .clone();
    assert_eq!(resumed.state(), &RuntimeExecutionState::Completed);
    assert_eq!(resumed.node_executions.len(), 1);
    assert_eq!(
        resumed.node_executions[0].status,
        NodeExecutionStatus::Completed
    );

    // Given
    fixture.sessions.live_sessions.lock().unwrap().clear();
    fixture
        .sessions
        .conversation_missing
        .store(true, Ordering::SeqCst);

    // When / Then
    assert!(resume().await.is_err());
    let rejected = fixture
        .host
        .progress
        .test_load_execution(&id)
        .await
        .unwrap()
        .clone();
    assert_eq!(rejected.node_executions.len(), 1);
    assert_eq!(
        *fixture.sessions.recovered.lock().unwrap(),
        vec![node.id.to_string()]
    );
}

#[tokio::test]
pub async fn test_起動時再開_実経路でstore失敗の分類を保持する() {
    use releashd::test_support::integration::persistence::ReadFailure;
    let fixture = Fixture::new(0);
    for (failure, expected) in ReadFailure::cases() {
        fixture.store.fail_next_read(failure);
        let error = fixture
            .host
            .progress
            .test_continue_execution_tree(workflow::TREE)
            .await
            .unwrap_err();
        assert_eq!(
            releashd::test_support::integration::transport::classified_error(error).code,
            expected
        );
    }
}

#[tokio::test]
pub async fn test_node起動失敗_版競合だけは失敗として記録しない() {
    // Given
    use releashd::test_support::integration::platform::Failure;
    use releashd::test_support::integration::platform::TechnicalFailure;
    use releashd::test_support::integration::platform::TechnicalFailureNature;
    for (error, retry, version_conflict) in [
        (
            WorkflowError::Technical(WorkflowTechnicalFailure::Store(
                releashd::test_support::integration::platform::CommitBatchError::QueueBusy.into(),
            )),
            true,
            false,
        ),
        (
            WorkflowError::Technical(WorkflowTechnicalFailure::Store(
                releashd::test_support::integration::platform::CommitBatchError::AppendOutcomeUnknown.into(),
            )),
            true,
            false,
        ),
        (
            WorkflowError::Conflict("head advanced".into()),
            true,
            true,
        ),
        (
            WorkflowError::Technical(TechnicalFailure {
                nature: TechnicalFailureNature::Transient,
                message: "temporarily unavailable".into(),
            }.into()),
            true,
            false,
        ),
        (
            WorkflowError::Technical(TechnicalFailure {
                nature: TechnicalFailureNature::TimedOut,
                message: "timed out".into(),
            }.into()),
            false,
            false,
        ),
        (
            WorkflowError::Technical(TechnicalFailure {
                nature: TechnicalFailureNature::Cancelled,
                message: "cancelled".into(),
            }.into()),
            false,
            false,
        ),
        (
            WorkflowError::Technical(TechnicalFailure {
                nature: TechnicalFailureNature::Other,
                message: "start failed".into(),
            }.into()),
            false,
            false,
        ),
    ] {
        let kind = Failure::from(&error);
        for nodes in [
            "  main: {session: {provider: codex, facets: {instruction: policy-confirmation}}}",
            "  main: {command: echo done}",
            "  main: {worktree: isolated, sequence: {children: [work]}}\n  work: {command: echo done}",
        ] {
            let fixture = Fixture::new(0);
            let execution = fixture.persist_started(nodes, "/repo").await;
            let node_id = &execution.node_executions[0].id;
            let mut failed = Vec::new();
            // When
            fixture.host.progress.test_record_node_start_failure(&execution.id, node_id, &error, &mut failed).await.unwrap();
            // Then
            assert_eq!(failed.len(), usize::from(retry), "{error:?}");
            if let Some(failure) = failed.first() { assert_eq!(failure.kind, kind); assert_eq!(&failure.id, node_id); }
            let records = releashd::test_support::integration::platform::shared_store().records(node_id.as_str());
            assert!(records.iter().all(|record| record.record.operation != "workflow_node_start"));
            let facts = releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &execution.id).await.unwrap();
            assert_eq!(facts.iter().any(|record| matches!(record.fact, NodeFact::RuntimeFailureObserved(_))), !version_conflict);
        }
    }
}
